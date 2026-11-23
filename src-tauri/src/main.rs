//! Codifa — Tauri v2 shell.
//!
//! Replaces the Electron main process: owns PTY terminal sessions, the native
//! HTTP router (backend_light), and the window.coder command surface.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod agent_terminals;
mod artifacts;
mod backup;
mod browser;
mod browser_driver;
mod computer;
mod db;
mod screen;
mod trace;
mod retention;
mod scheduler;
mod telegram;
mod lsp;
mod editor_tools;
mod mcp;
mod mcp_index;
mod migrate;
mod memory;
#[path = "memory_store.rs"]
mod memory_store;
mod backend_light;
mod commands;
mod compact;
mod docs;
mod websearch;
mod git;
mod llm;
mod media;
mod ladder;
mod local_models;
mod media_gen;
mod media_edit;
mod model_windows;
mod models;
mod oauth;
mod plans;
mod plugins;
mod providers;
mod repo;
mod appstate;
mod pty;
mod prefs;
mod secrets;
mod shell_env;
mod skills;
mod skill_router;
mod social;
mod subagents;
mod hooks;
mod state;
mod store;
mod tools;
mod webapi;
mod webauth;
mod webmode;

use std::time::Duration;

use tauri::{Emitter, Listener, Manager};

/// Set right before the final close so the re-entrant CloseRequested is
/// allowed through (the native close then persists the window state).
struct Quitting(std::sync::atomic::AtomicBool);

/// Stop every child process the app owns: terminals, the shared Chromium and the
/// language servers.
///
/// Called from all three exit routes (window close, `RunEvent::Exit`, and the
/// SIGTERM/SIGINT handler below). It is IDEMPOTENT and safe to run twice — the
/// window-close path and the run-event both reach it on a normal quit — because
/// each underlying `kill` takes its children out of a registry first and a
/// second call then finds nothing to reap.
fn shutdown_children(app: &tauri::AppHandle) {
    pty::kill_all_terminal_sessions(app);
    // Agent background terminals (dev servers, watchers) deliberately SURVIVE
    // the app: they are detached group leaders whose rows are mirrored to the
    // data root, so after a relaunch `agent_terminals::list` merges them back
    // (liveness probed by pid) and the panel lists — and can stop — them. The
    // user's dev server must not die because the client restarted.
    // Chromium sessions are per-chat and outlive the panel, so they must be
    // reaped here or every visited chat leaves a browser process behind.
    browser::kill_all_sessions();
    // The local speech server holds gigabytes of model weights and spawns
    // whisper-server as a grandchild: leaking it would keep a second copy of
    // those weights resident after the app is gone.
    local_models::kill_sidecar(app);
    // Language servers are the largest off-process memory the app holds (a warm
    // tsserver/rust-analyzer keeps a whole project index resident).
    lsp::shutdown_all();
}

/// Run `shutdown_children` when the process is asked to terminate by a signal.
///
/// `WindowEvent::CloseRequested` and `RunEvent::Exit` cover the quit paths Tauri
/// controls, but a plain `SIGTERM` (the system logging out, a supervisor, or a
/// user `kill`) runs NEITHER: the process dies with the whole Chromium tree and
/// every language server still running, reparented to launchd. Measured: after
/// `kill <pid>`, four Chromium processes survived with the app gone. This closes
/// that gap for the two signals that mean "please stop".
#[cfg(unix)]
fn install_signal_teardown(app: tauri::AppHandle) {
    use std::sync::OnceLock;
    // The handler only ever needs the app handle. `OnceLock` keeps it alive for
    // the process's whole life, which is what a signal handler requires (it must
    // not touch a dropped value).
    static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
    let _ = APP.set(app);

    extern "C" fn on_signal(_sig: libc::c_int) {
        // Runs on the signal's thread: only async-signal-safe work belongs here.
        // Reaping children is a `kill(2)` loop, which is safe; the store flush is
        // deliberately skipped — a signal can land mid-write and the window-close
        // path already persists state before this point.
        if let Some(app) = APP.get() {
            shutdown_children(app);
        }
        // Restore the default action and re-raise so the exit status still
        // reports "terminated by signal" instead of a clean exit 0.
        unsafe {
            libc::signal(_sig, libc::SIG_DFL);
            libc::raise(_sig);
        }
    }

    unsafe {
        // Cast through a pointer: a direct function-item → integer cast is
        // refused by newer rustc (`function_casts_as_integer`).
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, on_signal as *const () as libc::sighandler_t);
    }
}

/// A Finder-launched .app has no usable stdout/stderr, so every `println!` /
/// `eprintln!` (router, sidecar, mcp, …) was lost. Point both at
/// ~/.codifa/rust.log (rotated at 5 MB). Release builds only: `tauri dev`
/// keeps printing to the terminal.
#[cfg(unix)]
fn redirect_logs_to_file() {
    use std::os::unix::io::AsRawFd;
    if cfg!(debug_assertions) {
        return;
    }
    let Some(home) = dirs::home_dir() else { return };
    let dir = home.join(".codifa");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("rust.log");
    rotate_log(&path, 5 * 1024 * 1024);
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        unsafe {
            libc::dup2(f.as_raw_fd(), 1);
            libc::dup2(f.as_raw_fd(), 2);
        }
    }
}

/// Rotate an append-only log at launch: past `max_bytes` it becomes `<name>.1`
/// (one generation kept — the previous log is only a debugging aid). Missing
/// files are not an error; rename failures (e.g. the old log is held open by
/// another process) leave the file in place and appending continues.
#[cfg(unix)]
fn rotate_log(path: &std::path::Path, max_bytes: u64) {
    if std::fs::metadata(path).map(|m| m.len() > max_bytes).unwrap_or(false) {
        let _ = std::fs::rename(path, path.with_extension("log.1"));
    }
}

fn main() {
    // Serve/web mode MUST be decided first: it decides whether logs go to the
    // terminal (the printed access URL is how the user connects) and whether
    // setup shows a window at all.
    if let Some(config) = webmode::from_env_and_args() {
        webmode::init(config);
    }
    // `codifa stop` — signal the daemonized server and leave. Runs before any
    // builder work: it is a pure std operation, no Tauri involved.
    if webmode::stop_daemon() {
        return;
    }
    // `codifa serve --daemon` — re-spawn detached; this parent process exits.
    if webmode::daemonize_if_requested() {
        return;
    }
    #[cfg(unix)]
    if webmode::active().is_none() {
        redirect_logs_to_file();
    }
    // panic.log is append-only in every mode, so bound it the way rust.log is
    // bounded at launch: rotate past 1 MB, one generation kept.
    #[cfg(unix)]
    if let Some(home) = dirs::home_dir() {
        rotate_log(&home.join(".codifa").join("panic.log"), 1024 * 1024);
    }
    // Serve mode keeps stdout/stderr attached: the printed `?token=` URL is
    // how the user connects, and a systemd/journald setup captures it anyway.
    // The release profile uses panic=abort and is stripped, so a panic used to
    // kill the app with no message. Record file:line + message before the abort.
    std::panic::set_hook(Box::new(|info| {
        let line = format!("[panic] {info}\n");
        eprint!("{line}");
        if let Some(home) = dirs::home_dir() {
            let path = home.join(".codifa").join("panic.log");
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                use std::io::Write;
                let _ = f.write_all(line.as_bytes());
            }
        }
    }));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        // Persist window size/position/fullscreen across restarts (parity with
        // the Electron build's saveWindowState).
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .manage(state::DataRoot::new())
        .manage(backup::BackupState::new())
        .manage(pty::TerminalState::new())
        .manage(pty::TerminalMasters::new())
        .manage(Quitting(std::sync::atomic::AtomicBool::new(false)))
        .manage(local_models::LocalModels::new())
        .invoke_handler(tauri::generate_handler![
            // store
            store::store_get,
            store::store_set,
            store::chat_get,
            // dialogs
            commands::select_folder,
            // local models sidecar (Settings → Local models)
            local_models::local_models_server_status,
            local_models::local_models_start,
            local_models::local_models_stop,
            local_models::local_models_list,
            local_models::local_models_download,
            local_models::local_models_delete,
            local_models::local_models_open_folder,
            local_models::local_models_log_tail,
            local_models::local_models_probe,
            local_models::local_models_provider_snippet,
            commands::save_media_as,
            commands::select_file,
            // files
            commands::fs_list,
            commands::fs_walk,
            commands::fs_read,
            commands::fs_write,
            commands::fs_delete,
            commands::fs_copy,
            commands::fs_rename,
            commands::search_content,
            // in-app editor: format-on-save + language-server calls
            editor_tools::editor_format,
            editor_tools::editor_lsp_status,
            editor_tools::editor_lsp_sync,
            editor_tools::editor_lsp_completion,
            editor_tools::editor_lsp_hover,
            editor_tools::editor_lsp_locations,
            editor_tools::editor_lsp_diagnostics,
            editor_tools::editor_lsp_close,
            commands::read_image,
            commands::read_pdf_base64,
            commands::normalize_image,
            // data-root files
            commands::coder_list,
            commands::coder_read,
            commands::coder_write,
            commands::coder_delete,
            // capture
            commands::capture_screen,
            commands::computer_permissions,
            commands::request_screen_recording,
            // import / clipboard / env
            commands::import_file,
            commands::copy_text,
            commands::get_env,
            // store / data path
            commands::get_data_path,
            commands::has_settings_file,
            commands::default_workspace_dir,
            commands::move_data_path,
            // backup (Settings → Storage)
            backup::create_backup,
            backup::cancel_backup,
            backup::backup_info,
            backup::restore_backup,
            commands::restart_app,
            // local backend endpoint (native router port)
            commands::sidecar_url,
            commands::sidecar_probe,
            // secrets
            commands::secrets_get_key,
            // telegram bridge (Settings → Telegram)
            telegram::commands::telegram_status,
            telegram::commands::telegram_test_token,
            telegram::commands::telegram_create_code,
            telegram::commands::telegram_unlink,
            telegram::commands::telegram_apply,
            // social support bots (Settings → Social)
            social::social_status,
            social::social_set_thread_mode,
            social::social_answer_question,
            social::social_knowledge,
            social::social_knowledge_forget,
            social::social_knowledge_edit,
            social::social_business_delete,
            // open external
            commands::open_external,
            commands::open_external_chrome,
            commands::open_file_external,
            commands::open_workspace_folder,
            commands::open_workspace_terminal,
            // oauth
            commands::google_sign_in,
            // quit flush
            commands::flush_persist_done,
            // updater
            commands::check_for_updates,
            // Multi-user: the hub screen's desk management.
            commands::users_list,
            commands::users_can_manage,
            commands::users_add,
            commands::users_remove,
            commands::users_set_pin,
            commands::users_set_password,
            commands::users_verify_pin,
            commands::current_user,
            commands::set_current_user,
            commands::start_update,
            commands::install_update,
            // window controls
            commands::window_minimize,
            commands::window_toggle_maximize,
            commands::window_close,
            // drag & drop parity
            commands::get_path_for_file,
            commands::window_under_cursor,
            // terminal
            pty::terminal_create,
            pty::terminal_list,
            pty::terminal_write,
            pty::terminal_resize,
            pty::terminal_kill,
        ])
        .setup(|app| {
            // One-shot storage migration (idempotent, marker-guarded): chats
            // and messages move into codifa.db (SQLite) — from the old
            // full-body-in-document layout AND from the intermediate
            // body-file layout — and the first user is seeded. Must run
            // BEFORE any route or command serves the store, and before the
            // window loads, so the renderer only ever sees the DB layout.
            store::migrate_to_sqlite(app.handle());
            // The pre-SQLite note file becomes business knowledge exactly once
            // (the file is renamed after a successful pass), so learned answers
            // from before the move into `business_knowledge` are not lost.
            {
                let root = state::get_data_root(app.handle());
                let moved = memory_store::migrate_legacy_data(&root);
                if moved > 0 {
                    println!("[memory] imported {moved} legacy note(s) into business knowledge");
                }
            }
            // Lazy embedding backfill: rows written before an embedding model
            // was configured get their vector in the background. Never blocks
            // boot, and keyword recall keeps working until it finishes.
            memory_store::spawn_embedding_backfill(state::get_data_root(app.handle()));
            // Catch the quit routes Tauri does not drive (SIGTERM/SIGHUP), so a
            // `kill` or a logout cannot strand the Chromium tree.
            #[cfg(unix)]
            install_signal_teardown(app.handle().clone());
            // Language servers hold their project's whole index in memory, so
            // release the ones that go unused on a timer (not only on a
            // workspace switch). Never blocks boot: it sweeps in the background.
            lsp::start_idle_reaper();
            // Retention janitor: delete stale traces/checkpoints/uploads (TTL)
            // and trim oversized trace logs, once now and then every few hours.
            // A desktop app is often left open for days, so a startup-only
            // sweep never fires for that user — which is how the trace dir grows
            // until the disk fills. Owns its thread, so boot is never blocked.
            {
                let root = state::get_data_root(app.handle());
                // Fold the two standalone stores into bundles BEFORE any reader
                // runs: every stored skill and connector becomes a bundle of its
                // own, so from here on "plugin" is the only concept the rest of
                // the app has to know about. One-shot and idempotent.
                let folded = migrate::standalone_stores_to_bundles(&root);
                if folded > 0 {
                    println!("[plugins] migrated {folded} stored skill/connector(s) into bundles");
                }
                // Take the two store folders away once their content is IN a
                // bundle. The migration copies (it must not lose the only copy on
                // a failure) and its marker stops it from ever running again, so
                // without this the stale `skills/` and `mcp/` folders outlive the
                // change for good and Settings looks like both worlds exist.
                let pruned = migrate::prune_migrated_stores(&root);
                if pruned > 0 {
                    println!("[plugins] removed {pruned} leftover store entr(ies) now in bundles");
                }
                // Two seeded bundles were renamed after they shipped. Move an
                // existing folder (and every user addition inside it) before the
                // seeder runs, or the old name and the new one both survive.
                let renamed = migrate::rename_builtin_bundles(&root);
                if renamed > 0 {
                    println!("[plugins] renamed builtin bundles / updated {renamed} reference(s)");
                }
                // Repair the heading stack the old writer left: every editor
                // save used to prepend one more `# {name}`, and installing a
                // body that carries its own title opened the file with two H1s
                // (real stores grew to 133 stacked copies on one skill). One
                // pass, idempotent, BEFORE the seeder reads the files so its
                // user-edit decisions land on the repaired shapes.
                let deduped = skills::dedupe_skill_headings(&root);
                if deduped > 0 {
                    println!("[skills] deduped stacked headings in {deduped} skill file(s)");
                }
                // Collect the shipped library into ONE bundle: the per-skill
                // folders an older seeder made are folded together when the user
                // has not touched them, so Settings shows one card for the
                // built-in skills instead of one per file.
                let moved = plugins::fold_builtin_skills_into_one(&root);
                if moved > 0 {
                    println!("[plugins] folded {moved} builtin skill(s) into one bundle");
                }
                // Recompute the library's own description even when nothing
                // moved: an earlier version filled it from whichever skill came
                // first in the folder, so the bundle described one topic while
                // other skills lived in it. Idempotent.
                plugins::refresh_builtin_bundle_view(&root);
                // A shipped skill that was RENAMED would otherwise sit beside its
                // replacement forever (the seeder only ever adds or updates), so
                // the withdrawn name is retired here — never a version the user
                // edited (the marker decides).
                let gone = plugins::retire_builtin_skills(&root);
                if !gone.is_empty() {
                    println!("[plugins] retired renamed builtin skill(s): {gone:?}");
                }
                // Prime the at-rest key while a handle still exists: the
                // scheduler and the router run on handle-free threads and must
                // still be able to decrypt provider keys from settings.json.
                secrets::prime_key(app.handle());
                // Audio converter for STT: a Telegram voice note is OGG/Opus and
                // every provider wants WAV, so the app fetches its own ffmpeg
                // once instead of depending on the user's machine. Warmed here,
                // in the background, so the first voice note never waits for it.
                media::prewarm_converter();
                // Native schedule due-check loop (migrated from the Python
                // sidecar's _start_schedule_loop): polls every 30s, runs due
                // tasks headless through the native agent, records runs.
                scheduler::start_loop(root.clone());
                // Mirror the handle for the handle-free worker threads (bot
                // bridges) BEFORE booting them: their "chat changed" events
                // must reach the renderer from the very first message.
                webmode::set_ui_app(app.handle().clone());
                // Proxies (settings.network.proxy = app-wide, with its on/off
                // toggle; settings.telegram.proxy = bots only, falling back to
                // the app-wide one): the bridge's long-polls dial
                // api.telegram.org DIRECTLY, and an ISP that strangles that
                // path left the bridge "Connecting…" forever while the
                // machine's own proxy sat idle on localhost. One resolver owns
                // both transports.
                {
                    let doc: serde_json::Value = std::fs::read_to_string(root.join("settings.json"))
                        .ok()
                        .and_then(|raw| serde_json::from_str(&raw).ok())
                        .unwrap_or(serde_json::Value::Null);
                    crate::llm::client::apply_proxy_settings(doc.get("network"), doc.get("telegram"));
                }
                // Telegram bridge: a long-poll worker that turns Telegram
                // messages into real agent turns. Started only when the user
                // left it enabled, and stoppable without an app restart.
                telegram::commands::boot(app.handle());
                // Install the built-in connector bundle (docker) that is missing
                // — a connector rides on a bundle like everything else — then drop
                // the retired browser connector from installs that were seeded
                // before the native driver replaced it.
                let seeded = plugins::seed_builtin_connectors(&root);
                if !seeded.is_empty() {
                    println!("[mcp] seeded builtin connector bundles: {}", seeded.join(", "));
                }
                let retired = plugins::retire_builtin_connector(&root);
                if !retired.is_empty() {
                    println!("[mcp] retired builtin connector bundles: {}", retired.join(", "));
                }
                // Seed/re-sync the shipped built-in skills (migrated from the
                // Python sidecar's sync_builtin_skills). The shipped markdown
                // lives with the Rust app now (src-tauri/skills, bundled as the
                // `skills/` resource) — it is NOT part of the Python backend.
                if let Some(shipped) = skills::shipped_skills_dir(app.handle()) {
                    let seeded = skills::seed_builtin_skills(&root, &shipped);
                    if !seeded.is_empty() {
                        println!("[skills] seeded builtin skills: {}", seeded.join(", "));
                    }
                }
                // Runs a sweep immediately and keeps re-running it while the
                // app is open (see `start_janitor`), so the TTLs hold for a
                // session that is never restarted.
                retention::start_janitor(root);
            }
            // Kill any headless browser a PREVIOUS run left behind (a crash or
            // a forced quit skips the shutdown hook), then keep reaping the
            // idle one on a timer: without it a Chromium outlived its last tab
            // and its window, which is what made the machine run out of memory.
            browser::start_idle_reaper();
            // Native HTTP router on the public port — the app's only backend
            // now (the Python sidecar is gone). Light endpoints (git, skills,
            // mcp, docs, oauth, system-prompts) and the agent loop are served
            // here; the renderer's sidecar_url returns THIS port.
            let router_handle = app.handle().clone();
            std::thread::spawn(move || {
                if let Err(e) = backend_light::serve(router_handle) {
                    eprintln!("[router] failed to start: {e}");
                }
            });
            // Serve mode: the router must find the app handle (the web command
            // dispatcher calls the same fns the Tauri commands wrap) and the
            // browser needs a token. Then go headless: destroy the config-
            // created window — there is no renderer to flush, and the run
            // loop below refuses the exit this would otherwise request.
            if webmode::active().is_some() {
                webmode::set_app(app.handle().clone());
                let root = state::get_data_root(app.handle());
                let token = webmode::ensure_token(&root);
                let cfg = webmode::active().unwrap();
                eprintln!(
                    "[web] Codifa server ready: http://{}:{}?token={}",
                    if cfg.host == "0.0.0.0" { "localhost".to_string() } else { cfg.host.clone() },
                    cfg.port,
                    token
                );
                eprintln!("[web] token also saved to {}", root.join("web-token").display());
                if webmode::dist_dir().is_none() {
                    eprintln!(
                        "[web] note: no frontend found (no --dist and no ./dist) — the API is \
                         up, but the UI needs `npm run build` first or a --dist flag"
                    );
                }
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.destroy();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // Second pass (flag set): let the native close proceed so the
                // window-state plugin persists size/position on real close.
                if window
                    .app_handle()
                    .state::<Quitting>()
                    .0
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    return;
                }
                // Quit-flush handshake: ask the renderer to persist state and
                // wait (bounded) for its ACK before allowing the close.
                let app = window.app_handle().clone();
                let window = window.clone();
                api.prevent_close();
                std::thread::spawn(move || {
                    let (tx, rx) = std::sync::mpsc::channel::<()>();
                    let listener_app = app.clone();
                    std::thread::spawn(move || {
                        let _ = listener_app.listen_any("flush-persist-done-ack", move |_| {
                            let _ = tx.send(());
                        });
                    });
                    let _ = window.emit("flush-persist", ());
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                    // Persist any coalesced store write before teardown.
                    store::flush_pending(&app);
                    // Stop terminals, then close for real. The flag lets the
                    // re-entrant CloseRequested through, and the native close
                    // path saves the window state.
                    shutdown_children(&app);
                    app.state::<Quitting>()
                        .0
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                    let _ = window.close();
                });
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // RunEvent fires on EVERY shutdown path — Cmd-Q, `app.exit()` and an
            // OS terminate. Those bypass WindowEvent::CloseRequested entirely, so
            // the quit-flush handshake never ran and the last coalesced store
            // write (the chat the user had just sent) was lost: "the app closed
            // suddenly and my new chats were gone". Flushing here closes that gap
            // for every exit route, not just the titlebar close button.
            match event {
                tauri::RunEvent::ExitRequested { code, api, .. } => {
                    // Startup fires this once (setup destroys the window);
                    // quiet by default — it is noise unless exit misbehaves.
                    if crate::webmode::verbose() {
                        eprintln!(
                            "[web] exit requested (code={code:?}, serve={})",
                            webmode::active().is_some()
                        );
                    }
                    // Serve mode without a code: the last window closed (setup
                    // destroyed it). The SERVER is the product now — keep the
                    // process alive. An explicit `code` is app.exit() from
                    // restart_app: allow it and run the normal teardown.
                    if code.is_none() && webmode::active().is_some() {
                        api.prevent_exit();
                        return;
                    }
                    // A restart passes RESTART_EXIT_CODE: allow the process to
                    // end after the normal teardown (the new process spawns
                    // first). Any OTHER coded exit in serve mode is treated
                    // like a desktop exit for child reaping, but the park
                    // after run() still keeps the server up.
                    if code == Some(tauri::RESTART_EXIT_CODE) {
                        webmode::allow_exit();
                    }
                    store::flush_pending(app);
                    // Cmd-Q and `app.exit()` also bypass CloseRequested, so the
                    // children must be reaped here too. Idempotent: on a normal
                    // quit the CloseRequested path already ran this.
                    shutdown_children(app);
                }
                tauri::RunEvent::Exit => {
                    store::flush_pending(app);
                    shutdown_children(app);
                }
                _ => {}
            }
        });

    // Serve mode: the event loop has exit paths that bypass ExitRequested —
    // observed twice as a clean exit-0 minutes after the last interaction,
    // with no exit request logged (tao/NSApp quirk with zero windows). The
    // server must outlive every one of them: the router runs on its own
    // thread, so parking the main thread keeps the process — and the
    // service — up. Only an explicit restart (restart_app) or a signal
    // (SIGTERM/SIGHUP teardown) ends the process from here.
    if webmode::active().is_some() && !webmode::exit_allowed() {
        eprintln!("[web] event loop ended; keeping the server alive (main thread parked)");
        loop {
            std::thread::park();
        }
    }
}
