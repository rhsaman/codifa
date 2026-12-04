//! Machine-aware build parallelism for the commands the agent runs.
//!
//! `cargo`, `make`, `cmake`, `go` and `gradle` all default their worker count to
//! the core count. On this project's 8-core / 8 GB host that meant eight rustc
//! processes at once, multi-GB swap, and macOS killing processes — the "Codifa
//! ate 12 GB while testing" report. Nothing here is language-specific: the cap
//! is derived from PHYSICAL memory, and the per-toolchain environment names live
//! in `data/build-limits.json`, so adding a language is a data row, not a code
//! change.

use serde_json::Value;
use std::sync::OnceLock;

/// Shipped template; the data root's copy (when present) wins, so a toolchain
/// can be added without a rebuild — the same rule as `knowledge-synonyms.json`.
const TEMPLATE: &str = include_str!("../../data/build-limits.json");
const FILE: &str = "build-limits.json";

/// The limits document: the shop's own file when it exists, the shipped template
/// otherwise.
///
/// Cached for the process: `apply` and the memory guard both call it, and a
/// per-tick `read_to_string` plus parse would put disk I/O inside the guard
/// loop. An edit therefore takes effect at the next launch.
fn doc() -> &'static Value {
    static DOC: OnceLock<Value> = OnceLock::new();
    DOC.get_or_init(|| {
        let template = || serde_json::from_str::<Value>(TEMPLATE).unwrap_or(Value::Null);
        let Some(root) = crate::state::current_data_root() else {
            return template();
        };
        let path = root.join(FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|_| template()),
            Err(_) => {
                // Seed the editable copy once; a read failure must never stop a
                // build.
                let _ = std::fs::create_dir_all(&root);
                let _ = std::fs::write(&path, TEMPLATE);
                template()
            }
        }
    })
}

fn num(doc: &Value, key: &str, fallback: u64) -> u64 {
    doc.get(key).and_then(Value::as_u64).unwrap_or(fallback)
}

/// Physical memory in MB, `0` when it cannot be determined.
///
/// Cached: it cannot change while the process runs, and the guard below would
/// otherwise shell out to `sysctl` on every tick.
pub(crate) fn physical_ram_mb() -> u64 {
    static RAM: OnceLock<u64> = OnceLock::new();
    *RAM.get_or_init(|| {
        #[cfg(unix)]
        {
            // SAFETY: sysconf with valid names; a non-positive return means the
            // limit is unsupported, which the platform probes below handle.
            let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
            let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
            if pages > 0 && page > 0 {
                return (pages as u64 * page as u64) / (1024 * 1024);
            }
        }
        #[cfg(target_os = "linux")]
        if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
            if let Some(kb) = text
                .lines()
                .find_map(|l| l.strip_prefix("MemTotal:"))
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(|n| n.parse::<u64>().ok())
            {
                return kb / 1024;
            }
        }
        0
    })
}

fn cores() -> u64 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u64)
        .unwrap_or(2)
}

/// Worker count for a compiler fan-out: memory first, cores as the ceiling.
///
/// Memory is the real constraint — one rustc on this crate graph holds over a
/// gigabyte of IR, so "one per core" is how the host swapped itself to death.
fn jobs_for(ram_mb: u64, cores: u64, doc: &Value) -> u64 {
    let floor = num(doc, "minJobs", 1).max(1);
    let cores = cores.max(1);
    if ram_mb == 0 {
        return floor.min(cores);
    }
    let divisor = num(doc, "jobsDivisor", 3).max(1);
    (ram_mb / 1024 / divisor).clamp(floor, cores)
}

pub(crate) fn jobs() -> u64 {
    jobs_for(physical_ram_mb(), cores(), doc())
}

/// Node's old-space ceiling in MB.
fn node_heap_for(ram_mb: u64, doc: &Value) -> u64 {
    let floor = num(doc, "nodeHeapFloorMb", 1024);
    let ceiling = num(doc, "nodeHeapCeilingMb", 8192).max(floor);
    if ram_mb == 0 {
        return floor;
    }
    let divisor = num(doc, "nodeHeapDivisor", 4).max(1);
    (ram_mb / divisor).clamp(floor, ceiling)
}

/// The token one `kind` renders, or `None` for an unknown kind — a row the data
/// file names but this build has no rule for is skipped, never guessed.
fn token_for(kind: &str, jobs: u64, heap_mb: u64) -> Option<String> {
    match kind {
        "jobs" => Some(jobs.to_string()),
        "makeJobs" => Some(format!("-j{jobs}")),
        "goJobs" => Some(format!("-p={jobs}")),
        "gradleWorkers" => Some(format!("-Dorg.gradle.workers.max={jobs}")),
        "nodeHeap" => Some(format!("--max-old-space-size={heap_mb}")),
        _ => None,
    }
}

/// Whether `existing` already carries this kind's flag — a user's own `-j8`
/// must never become `-j8 -j2`.
fn already_set(kind: &str, existing: &str) -> bool {
    match kind {
        "makeJobs" => existing.split_whitespace().any(|w| w.starts_with("-j")),
        "goJobs" => existing.split_whitespace().any(|w| w.starts_with("-p")),
        "gradleWorkers" => existing.contains("org.gradle.workers.max"),
        "nodeHeap" => existing.contains("--max-old-space-size"),
        _ => false,
    }
}

/// The `(name, value)` pairs to set on a child process, given the limits
/// document and the environment it would otherwise inherit.
///
/// Split from [`apply`] so the whole rule is testable without mutating this
/// process's environment (every test thread shares one).
fn plan_env(
    doc: &Value,
    inherited: &dyn Fn(&str) -> Option<String>,
    jobs: u64,
    heap_mb: u64,
) -> Vec<(String, String)> {
    let Some(rows) = doc.get("env").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for row in rows {
        let (Some(name), Some(kind)) = (row["name"].as_str(), row["kind"].as_str()) else {
            continue;
        };
        let Some(tok) = token_for(kind, jobs, heap_mb) else {
            continue;
        };
        let existing = inherited(name).unwrap_or_default();
        if existing.trim().is_empty() {
            out.push((name.to_string(), tok));
            continue;
        }
        // `append` rows (`GOFLAGS`, `GRADLE_OPTS`, `NODE_OPTIONS`) carry the
        // user's other flags, so the token joins them instead of replacing them;
        // a bare row never touches a value the user set.
        if row["append"].as_bool().unwrap_or(false) && !already_set(kind, &existing) {
            out.push((name.to_string(), format!("{existing} {tok}")));
        }
    }
    out
}

/// Cap the fan-out of every known toolchain on `cmd`.
///
/// A value already present in this process's environment ALWAYS wins.
pub(crate) fn apply(cmd: &mut std::process::Command) {
    let doc = doc();
    let jobs = jobs_for(physical_ram_mb(), cores(), doc);
    let heap = node_heap_for(physical_ram_mb(), doc);
    let inherited = |name: &str| std::env::var(name).ok();
    for (name, value) in plan_env(doc, &inherited, jobs, heap) {
        cmd.env(name, value);
    }
}

/// Total RSS of process group `pgid`, in MB; `0` when it cannot be read.
///
/// A process group is the one unit every toolchain shares: cargo, npm, go and
/// make all fork into the group `sh` leads, so no per-language knowledge is
/// needed to measure them.
pub(crate) fn group_rss_mb(pgid: u32) -> u64 {
    let Ok(out) = std::process::Command::new("ps")
        .args(["-axo", "rss=,pgid="])
        .output()
    else {
        return 0;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut total = 0u64;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(rss), Some(group)) = (it.next(), it.next()) else {
            continue;
        };
        if group.parse::<u32>().ok() == Some(pgid) {
            total += rss.parse::<u64>().unwrap_or(0);
        }
    }
    total / 1024
}

fn budget_for(ram_mb: u64, doc: &Value) -> u64 {
    if ram_mb == 0 {
        return 0;
    }
    let pct = num(doc, "memoryBudgetPercent", 60).min(100);
    ram_mb * pct / 100
}

/// The RSS a command's process tree may reach before it is stopped (`0` = no
/// limit).
pub(crate) fn memory_budget_mb() -> u64 {
    budget_for(physical_ram_mb(), doc())
}

/// How often the guard measures the tree; `0` disables the guard entirely.
pub(crate) fn guard_interval_secs() -> u64 {
    num(doc(), "guardIntervalSecs", 2)
}

#[cfg(test)]
mod tests;
