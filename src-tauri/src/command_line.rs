//! The `codifa` subcommands that answer in the terminal and exit.
//!
//! These short-circuit before the app builds a window or a server: `--help`,
//! `--version`, and `codifa fleet connect|status`. Anything else is left to
//! `webmode` (`serve` / `hub` / `stop`) or to a normal desktop launch.

use std::path::PathBuf;

const USAGE: &str = "\
codifa — desktop coding assistant, browser server and fleet hub in one binary

USAGE:
    codifa                        open the desktop app
    codifa hub [flags]            serve this machine as the fleet hub
    codifa serve [flags]          serve the app in a browser (alias: --serve)
    codifa stop                   stop the background serve/hub process
    codifa fleet connect …        pair this machine as a work node of a hub
    codifa fleet status           show this machine's fleet pairing
    codifa --version              print the version
    codifa --help                 print this text

SERVE / HUB FLAGS:
    --host <addr>    bind address (default 127.0.0.1; 0.0.0.0 for the network)
    --port <port>    port (default 8787)
    --dist <dir>     frontend build to serve (dev/cargo runs)
    --foreground     stay attached to the terminal (required under systemd/launchd)
    --daemon         detach into the background (the default)

FLEET CONNECT:
    codifa fleet connect --hub <url> --code <code> [--name <node>] [--data-root <dir>]
        --hub <url>   hub address, e.g. http://100.64.0.2:8787 or https://hub.example.com
        --code <code> one-time pairing code from the hub (Settings -> Fleet)
        --name <node> node name on the hub (default: this machine's hostname)
";

const FLEET_USAGE: &str = "\
USAGE:
    codifa fleet connect --hub <url> --code <code> [--name <node>] [--data-root <dir>]
    codifa fleet status
";

/// Run a terminal-only subcommand. `true` means it was answered and the caller
/// must exit instead of starting the app.
pub fn run() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(first) = args.first().map(String::as_str) else {
        return false;
    };
    match first {
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            true
        }
        "-V" | "--version" => {
            println!("codifa {}", env!("CARGO_PKG_VERSION"));
            true
        }
        "fleet" => {
            fleet(&args[1..]);
            true
        }
        _ => false,
    }
}

fn fleet(sub: &[String]) {
    match sub.first().map(String::as_str) {
        Some("connect") => connect(&sub[1..]),
        Some("status") => status(),
        Some("-h") | Some("--help") | None => print_fleet_usage(),
        Some(other) => {
            eprintln!("codifa fleet: unknown command `{other}`");
            print_fleet_usage();
            std::process::exit(2);
        }
    }
}

fn print_fleet_usage() {
    println!("{FLEET_USAGE}");
}

fn connect(rest: &[String]) {
    let opts = Options::parse(rest);
    if opts.has("help") {
        print_fleet_usage();
        return;
    }
    let (Some(hub), Some(code)) = (opts.get("hub"), opts.get("code")) else {
        eprintln!("codifa fleet connect: --hub and --code are both required\n");
        print_fleet_usage();
        std::process::exit(2);
    };
    let root = match opts.get("data-root") {
        Some(dir) => PathBuf::from(dir),
        None => crate::state::data_root_headless(),
    };
    if let Err(e) = std::fs::create_dir_all(&root) {
        eprintln!("codifa fleet connect: cannot create {}: {e}", root.display());
        std::process::exit(1);
    }
    let name = opts
        .get("name")
        .unwrap_or_else(local_hostname)
        .to_string();
    let name = node_name(&name);
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("codifa fleet connect: {e}");
            std::process::exit(1);
        }
    };
    match rt.block_on(crate::fleet::worker::pair(&root, &hub, &name, &code)) {
        Ok(cfg) => {
            println!(
                "paired as `{}` with {} — saved to {}",
                cfg.name,
                cfg.hub,
                root.join(crate::fleet::worker::FILE).display()
            );
            println!("restart the app (or `codifa stop` a background server) to dial the hub");
        }
        Err(e) => {
            eprintln!("codifa fleet connect: {e}");
            std::process::exit(1);
        }
    }
}

fn status() {
    let root = crate::state::data_root_headless();
    match crate::fleet::worker::load_config(&root) {
        Some(cfg) => println!(
            "work node `{}` of {} ({})",
            cfg.name,
            cfg.hub,
            root.join(crate::fleet::worker::FILE).display()
        ),
        None => println!(
            "not paired with a hub — pair with `codifa fleet connect --hub <url> --code <code>`"
        ),
    }
}

/// `--key value` / `--key=value` flags. The value-less flags set an empty value.
#[derive(Debug, Default, PartialEq, Eq)]
struct Options(Vec<(String, String)>);

impl Options {
    fn parse(args: &[String]) -> Self {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut i = 0usize;
        while i < args.len() {
            let a = args[i].as_str();
            if let Some(flag) = a.strip_prefix("--") {
                if flag.is_empty() {
                    i += 1;
                    continue;
                }
                if let Some((key, value)) = flag.split_once('=') {
                    out.push((key.to_string(), value.to_string()));
                } else if matches!(flag, "help") {
                    out.push((flag.to_string(), String::new()));
                } else {
                    let value = args.get(i + 1).cloned().unwrap_or_default();
                    out.push((flag.to_string(), value));
                    i += 1;
                }
            } else if a == "-h" {
                out.push(("help".into(), String::new()));
            }
            i += 1;
        }
        Options(out)
    }

    fn get(&self, key: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(k, v)| k == key && !v.is_empty())
            .map(|(_, v)| v.clone())
    }

    fn has(&self, key: &str) -> bool {
        self.0.iter().any(|(k, _)| k == key)
    }
}

/// A node name the hub will accept: lower-case, no spaces or punctuation, and
/// never longer than the registry allows.
fn node_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(".local");
    let slug: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let collapsed = slug.trim_matches('-').to_string();
    let cut: String = collapsed.chars().take(64).collect();
    if cut.is_empty() {
        "node".to_string()
    } else {
        cut
    }
}

/// This machine's hostname, without the OS call that exists in `libc`: the
/// `HOSTNAME` env var when a shell set it, then `/etc/hostname` on Linux,
/// then the `hostname` binary. Falls back to `node`.
fn local_hostname() -> String {
    if let Ok(h) = std::env::var("HOSTNAME") {
        if !h.trim().is_empty() {
            return h;
        }
    }
    if let Ok(h) = std::env::var("COMPUTERNAME") {
        if !h.trim().is_empty() {
            return h;
        }
    }
    if let Ok(h) = std::fs::read_to_string("/etc/hostname") {
        let h = h.trim();
        if !h.is_empty() {
            return h.to_string();
        }
    }
    if let Ok(out) = std::process::Command::new("hostname").output() {
        let h = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !h.is_empty() {
            return h;
        }
    }
    "node".to_string()
}

#[cfg(test)]
mod tests;
