//! Plugin sub-agents: the `agents/*.md` half of a Claude Code bundle.
//!
//! A plugin ships `agents/<name>.md` with YAML frontmatter (`name`,
//! `description`, `tools`) plus the prompt body. Codifa renders each one as a
//! delegable sub-agent: the prompt body becomes the sub-agent's system prompt
//! and `tools` is the exact set it may call — `Bash`/`Edit`/`Write` included
//! (canonicalized to Codifa's `run_terminal`/`edit_file`/`write_file`). The
//! owning plugin rides along, so the bundle's skills and connectors are active
//! for its agent.
//!
//! The MODEL is deliberately NOT taken from the file. Every plugin sub-agent
//! runs on the same slot the built-in `explore` agent uses — the "Explore" row of
//! Settings → Tools and its fallback chain — so a bundle cannot smuggle in a
//! model, a provider or a price of its own.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

/// Folder inside a plugin holding its sub-agent profiles.
pub(crate) const AGENTS: &str = "agents";

/// Stable tool-name slug of a sub-agent profile name.
///
/// The delegation tool is `agent__<slug>`, so this is the ONE spelling both the
/// schema builder and the dispatcher must agree on: a profile named
/// "Code Reviewer" is advertised as `agent__code_reviewer`, and resolving that
/// call must find the same profile. Lowercase, ASCII alphanumerics/`_`/`-` kept,
/// whitespace becomes `_`, everything else is dropped.
pub(crate) fn agent_slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(c.to_ascii_lowercase());
        } else if c.is_whitespace() {
            out.push('_');
        }
    }
    out
}

/// Cap on the sub-agents one bundle may ship, so a runaway repo cannot flood the
/// tool list the main agent sees on every round.
pub(crate) const MAX_AGENTS: usize = 16;
/// Cap on a profile's prompt body. A sub-agent prompt is a role description the
/// model carries on every round, not a document library.
pub(crate) const MAX_PROMPT_CHARS: usize = 8000;

/// Ids Codifa itself owns: `browser`/`computer` are driven by the browser and
/// desktop sub-agents, `explore` is the builtin research agent and
/// `test-runner` the builtin test executor. A user row may never take one — the
/// delegation table would carry two tools of the same name and providers reject
/// the request.
const RESERVED_AGENT_IDS: [&str; 4] = ["browser", "computer", "explore", "test-runner"];

/// The personal settings key the user's own rows live under.
const CUSTOM_AGENTS_KEY: &str = "customSubagents";

/// The rows of the user's own list — the ones the Settings form and
/// `manage_subagent` both edit. A fresh read from disk on every call, because
/// the list is shared with an open Settings panel.
///
/// `desk` is the desk the rows belong to. `None` keeps the desktop fallback
/// (the signed-in desk); serve mode MUST pass the session's desk, or one
/// browser would read another person's sub-agents.
pub fn custom_rows(data_root: &Path, desk: Option<&str>) -> Vec<Value> {
    crate::store::merged_settings(data_root, desk)
        .get(CUSTOM_AGENTS_KEY)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn row_text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn row_id(row: &Value) -> String {
    let id = row_text(row, "id");
    if id.is_empty() {
        agent_slug(&row_text(row, "name"))
    } else {
        id
    }
}

/// `tools` arrives either as a real array or as the comma list the model wrote
/// out of habit — both mean the same narrowing.
fn row_tools(args: &Value) -> Vec<String> {
    let split = |raw: &str| -> Vec<String> {
        raw.split([',', '،'])
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect()
    };
    match args.get("tools") {
        Some(Value::Array(items)) => split(
            &items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<&str>>()
                .join(","),
        ),
        Some(Value::String(raw)) => split(raw),
        _ => Vec::new(),
    }
}

/// A row runs on the research tool set unless the caller names one of the two
/// driven kinds — a row cannot invent a third.
fn row_kind(args: &Value) -> &'static str {
    match args.get("kind").and_then(Value::as_str).unwrap_or("") {
        "browser" => "browser",
        "computer" => "computer",
        _ => "research",
    }
}

/// `plugins` arrives either as a real array or as the comma list the model
/// wrote out of habit — both name the bundles this row carries. Slugs are
/// folded to lowercase because the store's folder slugs already are (`plugin`
/// tool, `pluginSlug` in the UI), and a case-mismatched slug would silently
/// match nothing in the catalog filter.
fn row_plugins(args: &Value) -> Vec<String> {
    let split = |raw: &str| -> Vec<String> {
        raw.split([',', '،'])
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect()
    };
    match args.get("plugins") {
        Some(Value::Array(items)) => split(
            &items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<&str>>()
                .join(","),
        ),
        Some(Value::String(raw)) => split(raw),
        _ => Vec::new(),
    }
}

/// Every slug a create/update NAMES must be a CONNECTED (enabled) plugin.
///
/// The sub-agent catalog is restricted to a row's own plugins, so a typo here
/// would produce an agent whose toolbox is empty and whose catalog names
/// nothing — better refused at the door. `store_root` is the desk-scoped
/// plugin store (`AgentRequest::store_root`), the same root the catalog reads.
fn validate_plugins(store_root: &Path, wanted: &[String]) -> Result<(), String> {
    if wanted.is_empty() {
        return Ok(());
    }
    let connected: Vec<String> = crate::plugins::enabled_plugins(store_root)
        .into_iter()
        .map(|(slug, _)| slug)
        .collect();
    let unknown: Vec<&String> = wanted
        .iter()
        .filter(|s| !connected.iter().any(|c| c.eq_ignore_ascii_case(s)))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let list = if connected.is_empty() {
        "(none — no plugin is enabled)".to_string()
    } else {
        connected.join(", ")
    };
    Err(format!(
        "plugin(s) {} are not connected — a sub-agent can only carry plugins that are \
         installed AND enabled. Connected plugins: {list}.",
        unknown
            .iter()
            .map(|s| format!("`{s}`"))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// Every rule a row must satisfy. `self_index` is the row being edited, so an
/// update may keep its own id.
fn validate_row(rows: &[Value], row: &Value, self_index: Option<usize>) -> Result<(), String> {
    let name = row_text(row, "name");
    if name.is_empty() {
        return Err("a sub-agent needs a name — give it one (`name`).".into());
    }
    let prompt = row_text(row, "prompt");
    if prompt.is_empty() {
        return Err(format!(
            "`{name}` needs a prompt: the standing role it plays every round."
        ));
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(format!(
            "that prompt is longer than {MAX_PROMPT_CHARS} characters — it rides on \
             every round, so shorten it."
        ));
    }
    let id = row_id(row);
    if id.is_empty() {
        return Err("that name has no usable characters for an id — use letters or digits.".into());
    }
    if RESERVED_AGENT_IDS.contains(&id.as_str()) {
        return Err(format!(
            "`{id}` is reserved: it belongs to a built-in sub-agent ({}). Pick another name.",
            RESERVED_AGENT_IDS.join(", ")
        ));
    }
    if rows
        .iter()
        .enumerate()
        .any(|(i, r)| Some(i) != self_index && row_id(r) == id)
    {
        return Err(format!(
            "a sub-agent with the id `{id}` already exists — use `action: update` to change it."
        ));
    }
    Ok(())
}

/// Index of the row an update/delete names, by id and — as a fallback — by name.
fn locate_row(rows: &[Value], id: &str, name: &str) -> Result<usize, String> {
    let wanted = agent_slug(if id.is_empty() { name } else { id });
    if wanted.is_empty() {
        return Err("say which sub-agent: pass its `id` (or its name).".into());
    }
    rows.iter()
        .position(|r| row_id(r) == wanted || agent_slug(&row_text(r, "name")) == wanted)
        .ok_or_else(|| {
            let known: Vec<String> = rows.iter().map(|r| format!("`{}`", row_id(r))).collect();
            let known = if known.is_empty() {
                "none".to_string()
            } else {
                known.join(", ")
            };
            format!("no sub-agent matches `{wanted}`. Known ids: {known}.")
        })
}

/// Pure half of `manage_subagent`: the next rows for one action, or the reason
/// it cannot happen. No disk, no store — which is what makes the caps and the
/// reserved ids testable.
pub fn apply_admin(action: &str, args: &Value, mut rows: Vec<Value>) -> Result<Vec<Value>, String> {
    let action = action.trim().to_ascii_lowercase();
    let id = row_text(args, "id");
    let name = row_text(args, "name");
    match action.as_str() {
        "list" => Ok(rows),
        "create" | "add" => {
            if rows.len() >= MAX_AGENTS {
                return Err(format!(
                    "there are already {MAX_AGENTS} sub-agents — delete one before creating another."
                ));
            }
            let slug = agent_slug(if id.is_empty() { &name } else { &id });
            let row = json!({
                "id": slug,
                "name": name,
                "description": row_text(args, "description"),
                "prompt": row_text(args, "prompt"),
                "tools": row_tools(args),
                "plugins": row_plugins(args),
                "kind": row_kind(args),
            });
            validate_row(&rows, &row, None)?;
            rows.push(row);
            Ok(rows)
        }
        "update" | "edit" => {
            let index = locate_row(&rows, &id, &name)?;
            if RESERVED_AGENT_IDS.contains(&row_id(&rows[index]).as_str()) {
                return Err(format!(
                    "`{}` is a built-in sub-agent — it cannot be edited.",
                    row_id(&rows[index])
                ));
            }
            let mut row = rows[index].clone();
            let patch = args.as_object().cloned().unwrap_or_default();
            for (key, value) in patch {
                match key.as_str() {
                    // The id is the delegation tool name: an update never renames
                    // it, or a chat that already called `agent__<id>` breaks.
                    "id" | "action" => {}
                    "tools" => row["tools"] = json!(row_tools(args)),
                    "plugins" => row["plugins"] = json!(row_plugins(args)),
                    "kind" => row["kind"] = json!(row_kind(args)),
                    "name" | "description" | "prompt" => {
                        if let Some(v) = value.as_str().map(str::trim).filter(|v| !v.is_empty()) {
                            row[key.as_str()] = json!(v);
                        }
                    }
                    _ => {}
                }
            }
            validate_row(&rows, &row, Some(index))?;
            rows[index] = row;
            Ok(rows)
        }
        "delete" | "remove" => {
            let index = locate_row(&rows, &id, &name)?;
            if RESERVED_AGENT_IDS.contains(&row_id(&rows[index]).as_str()) {
                return Err(format!(
                    "`{}` is a built-in sub-agent — it cannot be deleted.",
                    row_id(&rows[index])
                ));
            }
            rows.remove(index);
            Ok(rows)
        }
        other => Err(format!(
            "unknown action `{other}` — use list, create, update or delete."
        )),
    }
}

/// The list as the model (or the chat transcript) reads it.
pub fn describe_rows(rows: &[Value]) -> String {
    if rows.is_empty() {
        return "No sub-agents are defined yet.".into();
    }
    let lines: Vec<String> = rows
        .iter()
        .map(|r| {
            let id = row_id(r);
            let reserved = if RESERVED_AGENT_IDS.contains(&id.as_str()) {
                " (builtin)"
            } else {
                ""
            };
            let when = row_text(r, "description");
            let plugins: Vec<&str> = r["plugins"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let plugins = if plugins.is_empty() {
                String::new()
            } else {
                format!(" [plugins: {}]", plugins.join(", "))
            };
            if when.is_empty() {
                format!("- `{id}`{reserved} — {}{plugins}", row_text(r, "name"))
            } else {
                format!(
                    "- `{id}`{reserved} — {}: {when}{plugins}",
                    row_text(r, "name")
                )
            }
        })
        .collect();
    format!(
        "{}\n\n{}/{MAX_AGENTS} used.",
        lines.join("\n"),
        rows.len()
    )
}

fn persist_rows(data_root: &Path, desk: Option<&str>, rows: &[Value]) -> Result<(), String> {
    // The writer must be the SAME desk the read selected. `default_user_id`
    // silently wrote every `manage_subagent` call into the install owner.
    let user = match desk.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => d.to_string(),
        None => crate::db::default_user_id(data_root)?,
    };
    let mut incoming = serde_json::Map::new();
    incoming.insert(CUSTOM_AGENTS_KEY.to_string(), Value::Array(rows.to_vec()));
    crate::db::merge_user_doc(data_root, &user, &incoming)
}

/// One `manage_subagent` call: read, validate, persist, and hand back the rows
/// so the renderer can replace its list without a reload.
///
/// `store_root` is the desk-scoped PLUGIN store, used only to check that the
/// plugins a create/update names are actually connected — the settings store
/// (`data_root`) has no opinion about plugins.
pub fn manage(
    data_root: &Path,
    store_root: &Path,
    desk: Option<&str>,
    action: &str,
    args: &Value,
) -> Result<(Value, String), String> {
    let action = action.trim().to_ascii_lowercase();
    let current = custom_rows(data_root, desk);
    if action.is_empty() || action == "list" {
        return Ok((
            Value::Array(current.clone()),
            describe_rows(&current),
        ));
    }
    // The gate runs BEFORE the row is built: a refused slug never reaches the
    // store, and the error names the plugins that ARE connected.
    validate_plugins(store_root, &row_plugins(args))?;
    let id_text = row_text(args, "id");
    let name_text = row_text(args, "name");
    let target = agent_slug(if id_text.is_empty() { &name_text } else { &id_text });
    let next = apply_admin(&action, args, current)?;
    persist_rows(data_root, desk, &next)?;
    let done = match action.as_str() {
        "create" | "add" => {
            let row = next.last().cloned().unwrap_or(Value::Null);
            let id = row_id(&row);
            format!(
                "Created `{id}` ({}). It is delegable as `agent__{id}` from the next message on.",
                row_text(&row, "name")
            )
        }
        "update" | "edit" => format!("Updated the sub-agent `{target}`."),
        _ => format!("Deleted `{target}`. {} sub-agent(s) left.", next.len()),
    };
    Ok((Value::Array(next.clone()), format!("{done}\n\n{}", describe_rows(&next))))
}


/// Split `---…---` frontmatter from the body. Returns `(yaml, body)`.
fn split_frontmatter(raw: &str) -> (String, String) {
    let Some(rest) = raw.strip_prefix("---") else {
        return (String::new(), raw.trim().to_string());
    };
    match rest.find("\n---") {
        Some(end) => {
            let yaml = rest[..end].to_string();
            let body = rest[end + 4..].trim_start_matches(['\r', '\n']).to_string();
            (yaml, body.trim().to_string())
        }
        None => (String::new(), raw.trim().to_string()),
    }
}

/// One frontmatter value, unquoted and trimmed.
fn scalar(yaml: &str, key: &str) -> String {
    for line in yaml.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        if !k.trim().eq_ignore_ascii_case(key) {
            continue;
        }
        return v
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .trim()
            .to_string();
    }
    String::new()
}

/// Allowed tools from `tools:` — a comma list (`tools: read, grep`) or a
/// YAML block list (`tools:\n  - read`). Empty means "no narrowing".
fn tool_list(yaml: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut in_tools = false;
    for line in yaml.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.trim().eq_ignore_ascii_case("tools") {
                in_tools = true;
                for item in v.split([',', '،', ' ']) {
                    let item = item.trim().trim_matches(['[', ']', '"', '\'']);
                    if !item.is_empty() {
                        out.push(item.to_ascii_lowercase());
                    }
                }
                continue;
            }
            // Any other top-level key ends the block.
            if !trimmed.starts_with('-') {
                in_tools = false;
            }
        }
        if in_tools {
            let item = trimmed.trim_start_matches('-').trim();
            let item = item.trim_matches(['"', '\'']);
            if !item.is_empty() {
                out.push(item.to_ascii_lowercase());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Parse one `agents/<file>.md` into the profile shape the agent loop uses.
///
/// `fallback_name` is the file stem, used when the frontmatter names nothing —
/// a profile must still be addressable to be delegable.
pub fn parse_profile(raw: &str, fallback_name: &str) -> Value {
    let (yaml, body) = split_frontmatter(raw);
    let mut name = scalar(&yaml, "name");
    if name.trim().is_empty() {
        name = fallback_name.trim().to_string();
    }
    let prompt: String = body.chars().take(MAX_PROMPT_CHARS).collect();
    json!({
        "name": name,
        "description": scalar(&yaml, "description"),
        "tools": tool_list(&yaml),
        "prompt": prompt,
    })
}

/// Every sub-agent profile a plugin folder holds, sorted by name.
///
/// Read from disk on each call — the folder stays the only source of truth, the
/// same rule the skills and scripts of a bundle follow.
pub fn read_agents(plugin_dir: &Path) -> Vec<Value> {
    let base = plugin_dir.join(AGENTS);
    let Ok(entries) = fs::read_dir(&base) else {
        return Vec::new();
    };
    let mut out: Vec<Value> = Vec::new();
    for entry in entries.flatten() {
        if out.len() >= MAX_AGENTS {
            break;
        }
        let path = entry.path();
        if !path.is_file() || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
            continue;
        }
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let mut profile = parse_profile(&raw, &stem);
        if !profile["prompt"].as_str().is_some_and(|p| !p.trim().is_empty()) {
            // A profile with no prompt has nothing to say: skip rather than
            // register an agent that would answer as the parent.
            continue;
        }
        profile["file"] = json!(path.file_name().map(|s| s.to_string_lossy().to_string()));
        out.push(profile);
    }
    out.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    out
}

/// One profile by name (case-insensitive), from a plugin folder.
///
/// The caller passes the SLUG the model called (`agent__<slug>` → `<slug>`), so
/// matching uses the same [`agent_slug`] the schema was built from — a profile
/// named "Code Reviewer" resolves from `code_reviewer`. Exact name matching
/// stays as a fallback for non-ASCII names, whose slug is empty.
pub fn find_agent(plugin_dir: &Path, name: &str) -> Option<Value> {
    let want = name.trim().to_lowercase();
    let want_slug = agent_slug(name);
    read_agents(plugin_dir).into_iter().find(|row| {
        let row_name = row["name"].as_str().unwrap_or("");
        row_name.to_lowercase() == want
            || (!want_slug.is_empty() && agent_slug(row_name) == want_slug)
    })
}

#[cfg(test)]
mod tests;
