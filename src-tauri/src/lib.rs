//! DevDeck backend: modular, event-driven, entirely local.
//!
//! Modules own one concern each and communicate with the frontend via
//! typed Tauri commands (request/response) and events (push):
//!   db       — SQLite hierarchy/commands/services/profiles/layouts/settings
//!   pty      — interactive terminal sessions (ConPTY)
//!   services — managed long-running processes + central log bus
//!   monitor  — process stats feed (CPU/mem/uptime/ports)
//!   legacy   — one-time import of term-widget config
//!
//! New capability areas (git, docker, ssh, plugins…) slot in as new
//! modules with their own commands/events without touching existing ones.

// Design choices rather than mistakes: Tauri commands take many injected
// arguments, database rows are read into tuples once, and a scheduler job
// is built rarely enough that its size does not matter.
#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::large_enum_variant
)]

mod activity;
mod agent_library;
mod team_builder;
mod aiw;
mod asks;
mod botcatalog;
mod botmind;
mod bots;
mod business;
mod business_clear;
mod business_code;
mod business_team;
mod calendar;
mod calls;
mod cli_setup;
mod cli_setup_model;
mod community;
mod community_index;
mod companion;
mod companion_protocol;
mod conn;
mod connector_model;
mod connector_policy;
mod github_transport;
mod connectors;
mod feed_reader;
mod coordination;
mod creds;
mod db;
mod deck;
mod eventlog;
mod notifications;
mod plugin_lifecycle;
mod plugin_process;
mod native_plugins;
mod external_packages;
mod external_plugins;
mod events;
mod execution_policy;
mod files;
mod focus;
mod folder_workflows;
mod gauth;
mod git;
mod github;
mod github_issue_read;
mod inbox;
mod installed;
mod issue_monitor;
mod repository_monitor;
mod native_workflow;
mod issue_monitor_model;
mod legacy;
mod library;
mod design_system_model;
mod design_systems;
mod machine;
mod mail;
mod mail_mcp_diagnostics;
mod mail_sync;
mod mailfiles;
mod manager_team;
mod managers;
mod mcp;
mod monitor;
mod personal_library;
mod product_github;
mod provider_defaults;
mod pty;
mod runners;
mod scan;
mod schedule;
mod seed;
mod services;
mod setup;
mod shots;
mod spaces;
mod stash;
mod subscription_diagnostic;
mod subscription_model;
mod subscription_process;
mod team;
mod team_library_model;
mod team_package;
mod work_records;
mod sales;
mod business_sessions;
mod work_conversations;
mod github_completion;
mod threads;
mod chat_contract;
mod vault;
mod visibility;
mod visibility_model;
mod workers;
mod workflow_model;

use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Emitter;
use tauri::Manager;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// Show + focus the quick-access widget window (positioning it near the
/// top-right of the primary monitor the first time).
fn show_widget(app: &tauri::AppHandle) {
    // Snapshot where the keyboard was *before* we take it, so ⇧⏎ in the
    // widget can paste back into that window. Must happen first: once our
    // window is up, the app you came from is no longer the foreground one.
    stash::remember_target();
    if let Some(win) = app.get_webview_window("widget") {
        // Preserve the user's drag/dock position. Only rescue a window whose
        // saved position is no longer on the available display (unplugged
        // monitor), or one which has never been placed.
        if let Some(monitor) = win
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| win.primary_monitor().ok().flatten())
        {
            let scale = monitor.scale_factor();
            let bounds = monitor.size().to_logical::<f64>(scale);
            let origin = monitor.position().to_logical::<f64>(scale);
            if let (Ok(w), Ok(pos)) = (win.outer_size(), win.outer_position()) {
                let w = w.to_logical::<f64>(scale);
                let pos = pos.to_logical::<f64>(scale);
                let offscreen = pos.x + w.width < origin.x
                    || pos.x > origin.x + bounds.width
                    || pos.y + w.height < origin.y
                    || pos.y > origin.y + bounds.height;
                if offscreen || (pos.x == 0.0 && pos.y == 0.0) {
                    let x = origin.x + (bounds.width - w.width - 24.0).max(0.0);
                    let y = origin.y + (bounds.height - w.height - 64.0).max(0.0);
                    let _ = win.set_position(tauri::LogicalPosition::new(x, y));
                }
            }
        }
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// Bring the widget into view *without* taking the keyboard, and hide it
/// again after a moment. Something you started elsewhere shouldn't yank focus
/// out of whatever you're typing in — that's the whole point of a peek.
///
/// A crash always peeks; a healthy start peeks only until it looks fine.
pub(crate) fn widget_peek(app: &tauri::AppHandle, sticky: bool) {
    let Some(win) = app.get_webview_window("widget") else {
        return;
    };
    // Already up and being used — leave it alone rather than resize or
    // re-place a window you're mid-interaction with.
    if win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false) {
        return;
    }
    // A peek also respects the user's dock and free position.
    stash::show_window_without_focus(&win);

    if sticky {
        return;
    }
    // Auto-collapse: a healthy start is worth a glance, not a window that
    // stays in your way. A crash passes sticky = true and stays put.
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(6));
        if let Some(win) = app.get_webview_window("widget") {
            // Don't snatch it away if you started interacting with it.
            if !win.is_focused().unwrap_or(false) {
                stash::hide_window(&win);
            }
        }
    });
}

#[tauri::command]
fn widget_peek_cmd(app: tauri::AppHandle, sticky: bool) {
    widget_peek(&app, sticky);
}

fn toggle_widget(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("widget") {
        let visible = win.is_visible().unwrap_or(false);
        let minimized = win.is_minimized().unwrap_or(false);
        if visible && !minimized {
            let _ = win.hide();
        } else {
            show_widget(app);
        }
    }
}

/// Show the main window, once.
///
/// The window is created hidden (`visible: false` in `tauri.conf.json`) so
/// nobody watches an empty frame paint itself grey, then white, then finally
/// the app. The cost of that is a promise: *something* has to show it, and if
/// nothing does the app is running with no way to reach it. So there are two
/// somethings — the frontend calls `app_ready` when it has painted, and a
/// timer shows the window anyway if that call never comes. A slow start is a
/// worse first impression than a broken one is a mystery.
fn reveal_main(app: &tauri::AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    if win.is_visible().unwrap_or(false) {
        return;
    }
    let _ = win.show();
    let _ = win.set_focus();
}

#[tauri::command]
fn app_ready(app: tauri::AppHandle) {
    reveal_main(&app);
}

#[tauri::command]
fn widget_toggle(app: tauri::AppHandle) {
    toggle_widget(&app);
}

#[tauri::command]
fn widget_show(app: tauri::AppHandle) {
    show_widget(&app);
}

#[tauri::command]
fn widget_hide(app: tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("widget") {
        let _ = win.hide();
    }
}

/// Park the capture toast just above the tray, at the bottom-right of the
/// primary monitor, and show it *without* stealing focus — it appears while
/// you're typing in another app.
#[tauri::command]
fn toast_show(app: tauri::AppHandle, width: f64, height: f64) {
    place_and_show_toast(&app, width, height);
}

/// The toast's default size. Kept next to the placement so the Rust side can
/// raise the window itself on capture rather than waiting for the hidden
/// webview to ask -- a window that only appears once its JS happens to be
/// subscribed is a toast you can't rely on.
pub(crate) const TOAST_SIZE: (f64, f64) = (340.0, 92.0);

pub(crate) fn place_and_show_toast(app: &tauri::AppHandle, width: f64, height: f64) {
    let Some(win) = app.get_webview_window("toast") else {
        return;
    };
    let _ = win.set_size(tauri::LogicalSize::new(width, height));
    if let Ok(Some(monitor)) = win.primary_monitor() {
        let scale = monitor.scale_factor();
        let size = monitor.size().to_logical::<f64>(scale);
        let x = (size.width - width - 18.0).max(0.0);
        // 64px clears a standard taskbar without needing the work-area rect.
        let y = (size.height - height - 64.0).max(0.0);
        let _ = win.set_position(tauri::LogicalPosition::new(x, y));
    }
    stash::show_window_without_focus(&win);
}

#[tauri::command]
fn toast_hide(app: tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("toast") {
        stash::hide_window(&win);
    }
}

/// Take focus — only once you've clicked into the toast to configure a clip,
/// which is the one moment you do want it focused.
#[tauri::command]
fn toast_focus(app: tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("toast") {
        let _ = win.set_focus();
    }
}

/// Bring the main IDE window to the front (used when the widget opens a
/// terminal, which renders in the main window's dock).
#[tauri::command]
fn focus_main(app: tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// Resize the widget window (used by collapse-to-launcher and density).
#[tauri::command]
fn widget_resize(app: tauri::AppHandle, width: f64, height: f64) {
    if let Some(win) = app.get_webview_window("widget") {
        let _ = win.set_size(tauri::LogicalSize::new(width, height));
    }
}

#[tauri::command]
fn hotkey_apply(app: tauri::AppHandle, spec: String) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    if spec.trim().is_empty() {
        return Ok(());
    }
    // The global shortcut summons the quick-access widget.
    gs.on_shortcut(spec.as_str(), |app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            toggle_widget(app);
        }
    })
    .map_err(|e| e.to_string())
}

/// Open a folder in the system file manager.
#[tauri::command]
fn reveal_in_explorer(path: String) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("This project has no folder path".into());
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Open a URL in the system default browser (e.g. a service's localhost).
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Only http(s) URLs can be opened".into());
    }
    // `explorer.exe <url>` used to be enough here and quietly is not. It works
    // for a plain link, which is all this command was ever given, but hand it a
    // long URL carrying a dozen `&`-separated parameters and it parses it as
    // something other than a URL, shrugs, and opens the Documents folder. No
    // error, no browser. Google's consent URL is exactly that shape. Both
    // callers now go through one implementation that asks Windows properly and
    // checks what it answered.
    crate::gauth::open_in_browser(url)
}

/// Say once, at boot, whether this build can offer Google sign-in.
///
/// Without this the only symptom of a missing or unread client id is a button
/// that never appears, which looks the same as a bug in the button.
fn report_google_client() {
    match crate::gauth::client() {
        Some(c) => {
            // The id is not a secret and is visible in every consent URL, but
            // there is no reason to print all of it; enough to tell two
            // projects apart is enough.
            let head: String = c.id.chars().take(12).collect();
            eprintln!(
                "[gauth] Google sign-in available (client {head}..., secret {})",
                if c.secret.is_empty() { "none" } else { "set" }
            );
        }
        None => eprintln!(
            "[gauth] no Google client configured - set DEVDECK_GOOGLE_CLIENT_ID to offer sign-in"
        ),
    }
}

// ---- self-update ----

#[derive(serde::Serialize)]
struct UpdateInfo {
    current: String,
    latest: String,
    available: bool,
    via_scoop: bool,
    scoop_available: bool,
    /// True only when we actually read a version from the manifest. A failed
    /// check (offline, DNS, timeout, 404) must NOT be reported as "up to
    /// date" — the UI shows "couldn't check" instead.
    ok: bool,
}

fn scoop_present() -> bool {
    dirs::home_dir()
        .map(|h| {
            let shims = h.join("scoop").join("shims");
            shims.join("scoop.cmd").exists() || shims.join("scoop.ps1").exists()
        })
        .unwrap_or(false)
}

fn ps_capture(script: &str) -> Option<String> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// True when a > b, comparing dot-separated numeric version parts.
fn ver_gt(a: &str, b: &str) -> bool {
    let pa: Vec<u32> = a.split('.').filter_map(|x| x.trim().parse().ok()).collect();
    let pb: Vec<u32> = b.split('.').filter_map(|x| x.trim().parse().ok()).collect();
    for i in 0..pa.len().max(pb.len()) {
        let (x, y) = (
            pa.get(i).copied().unwrap_or(0),
            pb.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return x > y;
        }
    }
    false
}

fn devdeck_via_scoop() -> bool {
    dirs::home_dir()
        .map(|h| h.join("scoop").join("apps").join("devdeck").exists())
        .unwrap_or(false)
}

/// Check for the latest release and compare to the running version. Reads the
/// updater manifest (latest.json) from the release download URL — a plain CDN
/// URL that isn't subject to GitHub's REST API rate limit — rather than the API.
#[tauri::command(async)]
fn app_update_info() -> UpdateInfo {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let latest = ps_capture(
        "(Invoke-RestMethod -Uri 'https://github.com/d3velopm3nt/devdeck/releases/latest/download/latest.json' -Headers @{'User-Agent'='devdeck'} -TimeoutSec 10).version",
    )
    .map(|s| s.trim().trim_start_matches('v').trim().to_string())
    .unwrap_or_default();
    // A version string is the only proof the check actually reached the
    // manifest; anything else (offline, timeout, 404, garbage) is "unknown".
    let ok = latest.chars().next().is_some_and(|c| c.is_ascii_digit());
    let available = ok && ver_gt(&latest, &current);
    UpdateInfo {
        current,
        latest,
        available,
        via_scoop: devdeck_via_scoop(),
        scoop_available: scoop_present(),
        ok,
    }
}

/// Log id the update bar listens on (see UpdateBar/App.tsx).
use crate::services::UPDATE_LOG_ID;

/// Run a child process, streaming both pipes to the update log. Returns
/// whether it exited successfully.
fn stream_update_cmd(app: &tauri::AppHandle, mut cmd: std::process::Command) -> bool {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match cmd.spawn() {
        Ok(mut child) => {
            // stderr on its own thread so a chatty pipe can't deadlock the other.
            let err_thread = child.stderr.take().map(|e| {
                let app = app.clone();
                std::thread::spawn(move || {
                    for l in BufReader::new(e).lines().map_while(Result::ok) {
                        if !l.trim().is_empty() {
                            services::push_log(&app, UPDATE_LOG_ID, "devdeck update", "stderr", l);
                        }
                    }
                })
            });
            if let Some(out) = child.stdout.take() {
                for l in BufReader::new(out).lines().map_while(Result::ok) {
                    if !l.trim().is_empty() {
                        services::push_log(app, UPDATE_LOG_ID, "devdeck update", "stdout", l);
                    }
                }
            }
            let ok = child.wait().map(|s| s.success()).unwrap_or(false);
            if let Some(t) = err_thread {
                let _ = t.join();
            }
            ok
        }
        Err(e) => {
            services::push_log(
                &app.clone(),
                UPDATE_LOG_ID,
                "devdeck update",
                "stderr",
                format!("failed to launch: {e}"),
            );
            false
        }
    }
}

/// Download the latest release installer and run it silently. This is the
/// path for every install that scoop doesn't manage -- the NSIS installer is
/// per-user and needs no admin, so DevDeck can update itself in place rather
/// than sending you to a browser to do it by hand.
fn update_via_installer(app: tauri::AppHandle) {
    let script = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
try {
  $h = @{ 'User-Agent' = 'devdeck' }
  $rel = Invoke-RestMethod -Uri 'https://api.github.com/repos/d3velopm3nt/devdeck/releases/latest' -Headers $h -TimeoutSec 20
  $asset = $rel.assets | Where-Object { $_.name -like '*-setup.exe' } | Select-Object -First 1
  if (-not $asset) { throw "the $($rel.tag_name) release has no installer asset" }
  $dst = Join-Path $env:TEMP $asset.name
  Write-Output "downloading $($asset.name) ($([math]::Round($asset.size/1MB,1)) MB) ..."
  Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $dst -Headers $h -TimeoutSec 600
  Write-Output 'running the installer (per-user, silent, no admin) ...'
  $p = Start-Process -FilePath $dst -ArgumentList '/S' -Wait -PassThru
  if ($p.ExitCode -ne 0) { throw "the installer exited with code $($p.ExitCode)" }
  Remove-Item $dst -ErrorAction SilentlyContinue
  Write-Output 'update finished - restart DevDeck to apply.'
} catch {
  Write-Output "update failed: $_"
  exit 1
}
"#;
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    no_update_window(&mut cmd);
    // The script reports its own outcome (the UI keys off "finished"/"failed"),
    // so only add a line when it died without saying anything.
    if !stream_update_cmd(&app, cmd) {
        services::push_log(
            &app,
            UPDATE_LOG_ID,
            "devdeck update",
            "system",
            "update failed - see log above.".into(),
        );
    }
}

/// Update via scoop, which owns the install when DevDeck came from the bucket.
fn update_via_scoop(app: tauri::AppHandle) {
    services::push_log(
        &app,
        UPDATE_LOG_ID,
        "devdeck update",
        "system",
        "running: scoop update devdeck".into(),
    );
    let mut cmd = std::process::Command::new("cmd");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg("/C");
        cmd.raw_arg("\"scoop update devdeck\"");
    }
    no_update_window(&mut cmd);
    let ok = stream_update_cmd(&app, cmd);
    services::push_log(
        &app,
        UPDATE_LOG_ID,
        "devdeck update",
        "system",
        if ok {
            "update finished - restart DevDeck to apply.".into()
        } else {
            "update failed - see log above.".to_string()
        },
    );
}

fn no_update_window(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Update DevDeck in place: `scoop update` when scoop owns the install,
/// otherwise download the latest release installer and run it silently.
/// Both paths stream to the log bus so the update bar can show progress.
#[tauri::command]
fn app_update(app: tauri::AppHandle) -> Result<(), String> {
    let via_scoop = devdeck_via_scoop();
    std::thread::spawn(move || {
        if via_scoop {
            update_via_scoop(app);
        } else {
            update_via_installer(app);
        }
    });
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Before anything else: answer as an asker if we were spawned as one.
    //
    // The asker is its own binary now (`devdeck-ask`), because a run that held
    // this executable open stopped `cargo` from replacing it — so editing
    // anything under `src-tauri` either failed the build or restarted the app
    // underneath a live worker. This path stays for one reason: a run started
    // by an older build has `devdeck.exe --ask-server <run>` written into its
    // MCP config, and taking that away would leave that worker unable to ask
    // anyone anything. Five lines is a cheap way not to break a run in flight.
    //
    // It has to answer on stdin/stdout with no window, no database and no Tauri
    // runtime, so the check comes first and the process ends when the pipe
    // closes.
    let argv: Vec<String> = std::env::args().collect();
    if let Some(i) = argv.iter().position(|a| a == "--ask-server") {
        let run = argv.get(i + 1).cloned().unwrap_or_default();
        asks::serve(&run);
        return;
    }

    // Open SQLite and read the startup settings *before* building the app, so
    // every piece of state can be handed to `Builder::manage` instead of to
    // `setup`.
    //
    // This ordering is load-bearing, not tidiness. Tauri's own setup creates
    // each configured window -- and its webview -- BEFORE it calls ours
    // (tauri::app::setup → WebviewWindowBuilder::from_config → then the user
    // hook), and wry pumps the Windows message loop while every WebView2
    // controller is created (webview2_com::wait_with_pump runs a full
    // GetMessage/DispatchMessage loop). So while the widget and toast webviews
    // are being built, the main window's very first `invoke` can already be
    // dispatched into the backend -- with our setup hook not yet run.
    //
    // Anything managed inside that hook does not exist yet at that moment, and
    // Tauri answers `tree_list` / `commands_list` / `pty_list` / ... with
    // "state not managed". The frontend's startup load then fails and DevDeck
    // paints an empty deck over a database that still holds every workspace.
    // The window is widest on the first launch after an upgrade: the binary is
    // cold, the WAL left by the killed old process has to be replayed, and the
    // schema migrations below run for real.
    //
    // State registered on the builder is in the AppManager before any window
    // exists (tauri::app::Builder::build passes `self.state` into
    // AppManager::with_handlers), which closes the race outright.
    let conn = db::open();
    let native_plugins = native_plugins::NativePlugins::load(&conn);
    legacy::import_if_needed(&conn);

    // Re-register the saved global hotkey on startup.
    let hotkey = db::setting_get_conn(&conn, "hotkey")
        .ok()
        .flatten()
        .unwrap_or_else(|| "ctrl+shift+Space".into());

    // First run (no completed tour) → show the widget with its guided
    // setup tour.
    let first_run = db::setting_get_conn(&conn, "widget_tour_done")
        .ok()
        .flatten()
        .is_none();

    // Stash: capture and the capture toast are on unless turned off;
    // auto-paste is off until you opt in.
    let flag = |key: &str, default: bool| {
        db::setting_get_conn(&conn, key)
            .ok()
            .flatten()
            .map(|v| v != "0")
            .unwrap_or(default)
    };
    let stash_on = flag("stash_capture", true);
    let stash_toast = flag("stash_toast", true);
    let stash_auto_paste = flag("stash_auto_paste", false);
    let stash_retention = db::setting_get_conn(&conn, "stash_retention_days")
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(stash::DEFAULT_RETENTION_DAYS);

    let stash_state = Arc::new(stash::StashState::default());
    {
        use std::sync::atomic::Ordering::Relaxed;
        stash_state.enabled.store(stash_on, Relaxed);
        stash_state.toast.store(stash_toast, Relaxed);
        stash_state.auto_paste.store(stash_auto_paste, Relaxed);
        stash_state.retention_days.store(stash_retention, Relaxed);
    }

    // One workspace for the process. The bus is attached to the AppHandle in
    // setup() so events also reach the UI; it works fully without that, which
    // is what lets the whole thing be tested headless.
    let aiw_workspace = std::sync::Arc::new(aiw::state::Workspace::new());
    // Subscribers can only be installed once the workspace is shared.
    aiw::state::Workspace::install_handlers(&aiw_workspace);
    // Teach it how to make a bot. `aiw` knows nothing about this database — a
    // heartbeat is a schedules row — so the app hands it the one operation it
    // cannot do for itself, and a build that never does this simply cannot
    // make bots rather than half-making them.
    {
        let app = aiw_workspace.clone();
        let _ = &app;
        aiw_workspace.set_bot_maker(Box::new(move |d: aiw::state::BotDraft| {
            let node_id: i64 = d
                .project_id
                .parse()
                .map_err(|_| format!("'{}' is not a space in your vault", d.project_id))?;
            // Its own connection rather than the shared one: this runs on an
            // agent's thread, and reaching for a mutex another command may be
            // holding is exactly the shape that has frozen this app before.
            let conn = crate::db::open();
            let bot = bots::create_into(
                &conn,
                node_id,
                "blank",
                &d.name,
                &d.goal,
                &d.every,
                d.at_min,
                "",
                false,
            )?;
            Ok(format!(
                "{} is in {} — it wakes on its own heartbeat and watches. It has no team and                  no agent, so it reports and does nothing else until you give it someone.",
                bot.name, bot.node_name
            ))
        }));
    }
    // And how to turn a sentence into a routine, for the same reason: a
    // routine is a clock row and a line in a file, and neither of those is
    // something `aiw` can reach.
    {
        aiw_workspace.set_routine_maker(Box::new(move |d: aiw::state::RoutineDraft| {
            let node_id: i64 = d
                .project_id
                .parse()
                .map_err(|_| format!("'{}' is not a space in your vault", d.project_id))?;
            let conn = crate::db::open();
            bots::set_routine(&conn, node_id, &d.what, &d.every, d.at_min, &d.on)
        }));
    }
    let manager_bus = aiw_workspace.bus.clone();
    aiw_workspace.set_manager_messenger(Box::new(move |handle, text| {
        let conn = crate::db::open();
        manager_team::deliver_reply(&conn, handle, text, &manager_bus)
    }));
    // Re-register whatever this install was pointed at last time. Without this
    // the project list is lost on every restart, which looks exactly like the
    // projects themselves being gone.
    {
        // Projects come from the node tree, not from a list of our own. There
        // is nothing to "restore": the Explorer's projects ARE the AI
        // Workspace's projects, so every one of them is AI-capable from the
        // first launch without anything to opt into.
        let n = aiw::commands::sync_projects_from_tree(&aiw_workspace, &conn);
        if n > 0 {
            eprintln!("[aiw] {n} project(s) picked up from the tree");
        }
        // Re-register configured providers. Keys are not here -- each provider
        // looks its own up in Credential Manager when it needs it.
        for cfg in aiw::commands::saved_provider_configs(&conn) {
            let kind = cfg.kind.clone();
            if let Err(e) = aiw_workspace.configure_provider(cfg) {
                eprintln!("[aiw] could not restore provider '{kind}': {e}");
            }
        }
        // After the agents exist, so saved grants land on the current default
        // set rather than being applied to nothing.
        // Agents come from disk now. Before the saved grants, so a
        // permission you set lands on the team you actually have.
        match aiw_workspace.load_agents() {
            Ok(n) if n > 0 => eprintln!("[aiw] {n} agent(s) loaded"),
            Ok(_) => eprintln!("[aiw] no agents on disk"),
            Err(e) => eprintln!("[aiw] could not load agents: {e}"),
        }
        aiw_workspace.restore_permissions(&aiw::commands::saved_permissions(&conn));

        // Which provider an agent uses lives in the agent's own file. It used
        // to live in a settings row as well, re-applied at every launch --
        // which meant a provider chosen on an agent's card was silently put
        // back at the next start. Fold the row in once, then delete it, so
        // there is one record and it is the one the interface writes to.
        let old_row = aiw::commands::saved_agent_providers(&conn);
        if !old_row.is_empty() {
            let moved = aiw_workspace.migrate_agent_providers(&old_row);
            let _ = db::setting_delete_conn(&conn, aiw::commands::AGENT_PROVIDERS_KEY);
            eprintln!("[aiw] agent providers now live in the agent files ({moved} carried over)");
        }
    }
    let aiw_for_setup = aiw_workspace.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        // Managed here, not in `setup` — see the note at the top of `run`.
        .manage(db::Db(Mutex::new(conn)))
        .manage(native_plugins)
        .manage(Arc::new(pty::PtyManager::default()))
        .manage(Arc::new(services::ServiceManager::default()))
        .manage(stash_state)
        // The AI Workspace. Registered here with the rest of the state so the
        // first invoke from a webview cannot arrive before it exists.
        .manage(aiw_workspace)
        .manage(companion::Companion::default())
        .setup(move |app| {
            {
                let handle = app.handle().clone();
                let ws = app.state::<Arc<aiw::state::Workspace>>();
                let policy_handle = handle.clone();
                let guard: connector_policy::Guard = Arc::new(move |key, capability, agent, project| {
                    let db = policy_handle.state::<db::Db>();
                    let conn = db.conn();
                    connector_policy::check(&conn, key, capability, agent, project)
                });
                connector_policy::install(guard.clone());
                ws.providers.lock().unwrap().set_connector_guard(guard);
                ws.set_feed_consumer(Arc::new(move |id, agent, project| {
                    let _native = plugin_lifecycle::enter("devdeck.connectors")?;
                    let db = handle.state::<db::Db>();
                    let conn = db.conn();
                    connector_model::read_cached(&conn, id, agent, project)
                }));
            }
            // MCP servers installed from Community, made reachable before any
            // agent asks. Without this an installed server would only wake up
            // after somebody happened to open the Community page, which is a
            // strange thing for a grant to depend on.
            // Off the path the window is waiting on: it takes the DB lock and
            // reads installed servers from disk.
            {
                let h = app.handle().clone();
                plugin_lifecycle::spawn("devdeck.community", move |lease| {
                    if lease.cancelled() { return; }
                    match (
                        h.try_state::<db::Db>(),
                        h.try_state::<Arc<aiw::state::Workspace>>(),
                    ) {
                        (Some(db), Some(ws)) => match community::sync_servers(&db, &ws) {
                            // Say how many, because zero is the interesting number and
                            // it used to be indistinguishable from not having looked.
                            Ok(()) => eprintln!("[community] {} MCP server(s) registered", ws.mcp_servers().len()),
                            Err(e) => eprintln!("[community] could not read installed servers: {e}"),
                        },
                        // The silent no-op that was here is exactly the failure this
                        // project has a rule about: if the state is missing, nothing
                        // happened and nothing said so.
                        _ => eprintln!("[community] MCP servers not registered: app state missing at setup"),
                    }
                    while !lease.wait_cancelled(std::time::Duration::from_secs(3600)) {}
                });
            }

            report_google_client();

            // The clock. One pass at startup, which is what makes catching up
            // possible at all — while the app runs a schedule fires because its
            // moment arrived; at launch it fires because its moment passed
            // while nothing was watching.
            {
                let h = app.handle().clone();
                plugin_lifecycle::spawn("devdeck.work", move |lease| {
                    if lease.wait_cancelled(std::time::Duration::from_secs(4)) { return; }
                    // Managers move out of their folders. Once, ever, and it
                    // does its file writing on this thread rather than on the
                    // path the window is waiting on.
                    {
                        let moved = match h.try_state::<db::Db>() {
                            Some(db) => {
                                let conn = db.conn();
                                let moved = managers::migrate_from_bots(&conn);
                                // The first migration predated `home`, so
                                // give it back to anyone missing it.
                                managers::backfill_home(&conn);
                                moved
                            }
                            None => Vec::new(),
                        };
                        if !moved.is_empty() {
                            activity::record(
                                &h,
                                "setup",
                                format!("{} manager(s) moved out of their folders", moved.len()),
                                format!(
                                    "{} — now in .devdeck/team, and the features they managed say who owns them.",
                                    moved.join(", ")
                                ),
                                true,
                                None,
                            );
                        }
                    }

                    // Failures that happened while nothing was telling you
                    // about them. Once, ever, before the first tick can add
                    // any of its own.
                    calls::tell_the_missed_failures(&h);
                    schedule::tick(&h, true, "devdeck.work");
                    while !lease.wait_cancelled(std::time::Duration::from_secs(30)) {
                        schedule::tick(&h, false, "devdeck.work");
                    }
                });
            }
            {
                let h = app.handle().clone();
                plugin_lifecycle::spawn("devdeck.calendar", move |lease| {
                    if lease.wait_cancelled(std::time::Duration::from_secs(4)) { return; }
                    schedule::tick(&h, true, "devdeck.calendar");
                    calendar::check_deadlines(&h);
                    while !lease.wait_cancelled(std::time::Duration::from_secs(30)) {
                        schedule::tick(&h, false, "devdeck.calendar");
                        calendar::check_deadlines(&h);
                    }
                });
            }

            // A run is a child of this process, so one still marked running
            // is one that did not survive the last stop. Said plainly at
            // startup rather than left spinning on the page for ever.
            if let Some(db) = app.try_state::<db::Db>() {
                {
        let conn = db.conn();
                    let _ = eventlog::trim(&conn);
                }
            }

            // The log's own connection, on its own thread. Started before the
            // sink is attached, so the first event of the run is kept too.
            eventlog::start_writer(app.handle().clone());

            {
                let h = app.handle().clone();
                let said = match workers::close_orphans(&h) {
                    Ok(0) => None,
                    Ok(n) => Some((
                        "stdout",
                        format!("closed {n} run(s) that did not survive the last stop"),
                    )),
                    Err(e) => Some(("stderr", format!("could not close interrupted runs: {e}"))),
                };
                if let Some((stream, line)) = said {
                    services::push_log(&h, services::RUNNER_LOG_ID, "workers", stream, line);
                }
            }

            // The safety net behind `app_ready`. If the frontend throws before
            // it can call in — a bad import, a bad migration — the window must
            // still appear, because an app you cannot see is an app you cannot
            // even close.
            {
                let h = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(8));
                    reveal_main(&h);
                });
            }

            // Where every model call is written down. Installed here rather
            // than above because it needs the app handle, and the handle only
            // exists once setup runs.
            {
                let log = app.handle().clone();
                aiw_for_setup.set_call_log(Box::new(move |rec| calls::record(&log, rec)));
            }

            // And where a delegated session's running commentary goes, so work
            // happening in another process is watchable in Logs rather than
            // only landing as a transcript after the fact.
            {
                let log = app.handle().clone();
                aiw_for_setup.set_log_sink(Box::new(move |name, stream, line| {
                    calls::runner_line(&log, name, stream, line)
                }));
            }

            {
                let handle = app.handle().clone();
                aiw_for_setup.set_workflow_handler(Box::new(move |node, action, args| {
                    folder_workflows::assistant_action(&handle, node, action, args)
                }));
            }
            aiw_for_setup.set_library_handler(Box::new(|action, args| {
                let text = |key: &str| -> Result<String, String> {
                    args.get(key).and_then(serde_json::Value::as_str)
                        .map(str::to_string).ok_or_else(|| format!("Missing library field: {key}"))
                };
                let value = match action {
                    "list" => serde_json::json!({"items": library::library_list()?, "reference_only": true}),
                    "read" => serde_json::json!({"body": library::library_read(text("id")?, text("kind")?)?, "reference_only": true}),
                    "create" => serde_json::json!({
                        "item": personal_library::save_item(text("id")?, text("kind")?, text("name")?, text("what")?, text("body")?, None)?,
                        "active": false,
                        "next": "Saved for reuse. Configure an agent in the agent editor to use this definition. No tools or permissions were granted."
                    }),
                    _ => return Err("Unknown library action".into()),
                };
                serde_json::to_string(&value).map_err(|e| e.to_string())
            }));
            folder_workflows::install(app.handle());
            issue_monitor::install(app.handle());

            // Give the AI Workspace bus a way out to the UI. The closure lives
            // here, in the shell, so the bus itself stays free of Tauri — which
            // is both cleaner layering and what keeps the test binary linkable.
            let emit_handle = app.handle().clone();
            aiw_for_setup
                .bus
                .attach_sink(move |ev| {
                    let _ = emit_handle.emit("aiw:event", ev.clone());

                    // Nothing below this line may touch the database on this
                    // thread. The sink runs wherever the event was published,
                    // and a publisher is usually a command already holding the
                    // database lock — so a lock here is a deadlock, and a
                    // `try_lock` here is a routine that silently never fires.
                    //
                    // And kept, so the answer to "what did it do on Tuesday"
                    // is not "the app has been restarted since".
                    eventlog::post(ev);

                    // A routine can be a rhythm or a thing that happens.
                    // Tests failing on master is the example everyone gives,
                    // and it is not a time of day.
                    if crate::schedule::TRIGGERS.contains(&ev.kind.as_str())
                        && (plugin_lifecycle::enabled("devdeck.work") || plugin_lifecycle::enabled("devdeck.calendar")) {
                        let h = emit_handle.clone();
                        let kind = ev.kind.clone();
                        let project = ev.scope.project_id.clone();
                        std::thread::spawn(move || {
                            crate::schedule::on_event(&h, &kind, project.as_deref());
                        });
                    }
                });

            monitor::spawn(app.handle().clone());
            stash::spawn(app.handle().clone());
            shots::spawn(app.handle().clone());

            // Apply retention once on launch, so an app that's been closed for
            // a month still tidies up the moment it opens -- and re-check
            // stored screenshot text against the image guardrail, which
            // shipped after the OCR that filled those rows.
            // On a background thread: the OCR pass runs a regex over every
            // stored screenshot's text, and the window should not wait for it.
            {
                let h = app.handle().clone();
                plugin_lifecycle::spawn("devdeck.stash", move |lease| {
                    if lease.cancelled() { return; }
                    let Some(db) = h.try_state::<db::Db>() else { return };
                    let conn = db.conn();
                    let _ = stash::prune(&conn, stash_retention);
                    let redacted = stash::redact_stored_ocr(&conn);
                    drop(conn);
                    if let Ok(n) = redacted {
                        if n > 0 {
                            services::push_log(
                                &h,
                                services::STASH_LOG_ID,
                                "stash",
                                "system",
                                format!("redacted text read out of {n} screenshot(s) that may show credentials"),
                            );
                        }
                    }
                    while !lease.wait_cancelled(std::time::Duration::from_secs(3600)) {}
                });
            }

            let handle = app.handle().clone();
            // Map legacy "ctrl+shift+Space" spec to the plugin's format.
            let spec = hotkey.replace(' ', "");
            let _ = hotkey_apply(handle, spec);

            // System tray. Closing the window hides DevDeck to the tray (so
            // managed services keep running under supervision); the app only
            // really exits via "Quit DevDeck" here, which first stops every
            // running service so none are left orphaned.
            let open_i = MenuItem::with_id(app, "tray_open", "Open DevDeck", true, None::<&str>)?;
            let widget_i =
                MenuItem::with_id(app, "tray_widget", "Show / hide widget", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit_i = MenuItem::with_id(app, "tray_quit", "Quit DevDeck", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_i, &widget_i, &sep, &quit_i])?;
            let icon = app
                .default_window_icon()
                .cloned()
                .ok_or_else(|| "no default window icon".to_string())?;
            TrayIconBuilder::with_id("devdeck-tray")
                .icon(icon)
                .tooltip("DevDeck")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "tray_open" => focus_main(app.clone()),
                    "tray_widget" => toggle_widget(app),
                    "tray_quit" => {
                        if let Some(mgr) = app.try_state::<Arc<services::ServiceManager>>() {
                            services::stop_all_running(&mgr);
                        }
                        // app.exit does not drop managed state, so the SQLite
                        // connection never gets its close-time checkpoint.
                        // Fold the WAL into devdeck.sqlite ourselves first.
                        db::checkpoint_state(app);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    // Left-click restores the main window.
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        focus_main(tray.app_handle().clone());
                    }
                })
                .build(app)?;

            if first_run {
                show_widget(app.handle());
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            // Intercept the main window's close: hide to tray instead of
            // exiting, so services and terminals keep running.
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                    // Closing to the tray is the usual "I'm done" moment, and
                    // the app may be killed from there (PC restart, Task
                    // Manager) without ever reaching Quit. Persist now.
                    db::checkpoint_state(window.app_handle());
                }
            }
        })
        .invoke_handler(native_plugins::guarded(tauri::generate_handler![
            external_plugins::external_plugins_inspect,
            external_plugins::external_plugins_install,
            external_plugins::external_plugins_list,
            external_plugins::external_plugins_read,
            external_plugins::external_plugins_usage,
            external_plugins::external_plugins_set_enabled,
            external_plugins::external_plugins_uninstall,
            external_plugins::external_plugins_rollback,
            native_plugins::native_plugins_bootstrap,
            native_plugins::native_plugins_status,
            native_plugins::native_plugins_set_enabled,
            app_ready,
            hotkey_apply,
            widget_toggle,
            widget_show,
            widget_hide,
            widget_resize,
            deck::deck_poll,
            widget_peek_cmd,
            focus_main,
            reveal_in_explorer,
            open_url,
            app_update_info,
            app_update,
            scan::scan_project,
            seed::seed_example,
            seed::example_exists,
            legacy::shells_detect,
            db::tree_list,
            db::node_create,
            db::node_rename,
            db::node_set_label,
            vault::vault_root,
            vault::vault_default_root,
            vault::vault_legacy,
            vault::vault_set_root,
            vault::vault_scan,
            vault::vault_create,
            spaces::space_starters,
            spaces::space_create,
            vault::vault_rename,
            vault::vault_set_meta,
            vault::vault_meta,
            vault::vault_delete,
            vault::vault_dir,
            schedule::schedules_list,
            schedule::schedule_save,
            schedule::schedule_enable,
            schedule::schedule_delete,
            schedule::schedule_run_now,
            focus::focus_current,
            focus::focus_start,
            focus::focus_end,
            focus::focus_recent,
            manager_team::manager_turn,
            manager_team::manager_conversation,
            manager_team::manager_team,
            manager_team::manager_profile_save,
            manager_team::manager_messages,
            manager_team::manager_message_send,
            manager_team::message_board,
            bots::bots_list,
            bots::bots_standing,
            bots::bot_get,
            bots::bot_for_node,
            bots::bot_save,
            bots::bot_delete,
            bots::bot_set_worker,
            eventlog::events_history,
            notifications::notifications_list,
            notifications::notification_read,
            notifications::notification_test,
            notifications::notification_popup_push,
            notifications::notification_popup_list,
            notifications::notification_popup_dismiss,
            notifications::notification_popup_layout,
            eventlog::events_count,
            bots::work_agree,
            bots::work_decline,
            bots::bot_create,
            bots::bot_plan,
            bots::bot_adopt,
            bots::bot_plan_proposal,
            bots::bot_work,
            bots::bot_work_save,
            bots::bot_work_delete,
            bots::bot_interview,
            bots::bot_answer,
            bots::bot_interview_reset,
            bots::bot_beliefs,
            bots::bot_belief_add,
            bots::bot_belief_correct,
            bots::bot_belief_pin,
            bots::bot_belief_drop,
            bots::bot_belief_drop_stale,
            bots::bot_tools,
            bots::bot_tool_decide,
            bots::bot_suggestions,
            bots::bot_suggestion_answer,
            botcatalog::bot_catalog,
            vault::vault_move,
            vault::vault_switch,
            vault::vault_switch_cost,
            db::node_update,
            db::node_delete,
            db::commands_list,
            db::command_save,
            db::command_delete,
            db::services_list,
            db::service_save,
            db::service_delete,
            db::profiles_list,
            db::profile_save,
            db::profile_delete,
            db::layouts_list,
            db::layout_save,
            db::layout_delete,
            db::setting_get,
            db::setting_set,
            db::recent_bump,
            db::recents_list,
            pty::pty_create,
            cli_setup::cli_setup_status,
            cli_setup::cli_setup_plan,
            pty::pty_write,
            pty::pty_resize,
            pty::pty_kill,
            pty::pty_scrollback,
            pty::pty_list,
            services::svc_start,
            services::svc_stop,
            services::svc_restart,
            services::run_background,
            services::svc_states,
            services::logs_recent,
            services::logs_clear,
            services::logs_export,
            machine::machine_status,
            machine::machine_install,
            machine::machine_install_scoop,
            machine::machine_snapshot,
            machine::machine_export,
            machine::machine_import,
            machine::machine_show,
            machine::machine_install_preview,
            machine::machine_packages_list,
            machine::machine_packages_seed,
            machine::machine_package_save,
            machine::machine_package_delete,
            setup::detect_project_setup,
            setup::refresh_path,
            setup::suggest_install,
            setup::run_project_setup,
            setup::clone_repo,
            git::git_info,
            git::git_fetch,
            git::git_pull,
            community::community_catalog,
            community::community_installed,
            community::community_install,
            community::community_library_import,
            community::community_uninstall,
            community::community_grant,
            community::community_servers,
            community::community_stop_server,
            community::community_index,
            community::community_refresh_index,
            community::community_arrange,
            community::community_repo,
            community::community_bundles,
            community::community_install_bundle,
            runners::community_runners,
            git::git_changes,
            git::git_commit,
            git::git_push,
            stash::stash_list,
            stash::stash_get,
            stash::stash_counts,
            stash::stash_update,
            stash::stash_create_note,
            stash::stash_tags_list,
            stash::stash_tag_add,
            stash::stash_tag_remove,
            stash::stash_tag_delete,
            stash::stash_pin,
            stash::stash_delete,
            stash::stash_mark_used,
            stash::stash_set_context,
            stash::stash_status,
            stash::stash_set_enabled,
            stash::stash_set_option,
            stash::stash_copy,
            stash::stash_paste,
            stash::stash_remember_target,
            stash::stash_prune,
            stash::stash_set_retention,
            stash::stash_open_file,
            stash::stash_image,
            connectors::connectors_provider_bindings,
            connectors::connectors_dependencies,
            connectors::connectors_controls,
            connectors::connectors_owner_checks,
            connectors::connectors_control_save,
            connectors::connectors_check_owner,
            connectors::connectors_feeds,
            connectors::connectors_add_feed,
            connectors::connectors_feed_action,
            connectors::connectors_feed_access,
            connectors::connectors_test_feed,
            conn::conn_list,
            conn::conn_save,
            conn::conn_delete,
            conn::conn_set_password,
            conn::conn_clear_password,
            conn::conn_test,
            conn::conn_run,
            conn::conn_queries_list,
            conn::conn_query_save,
            conn::conn_query_delete,
            conn::conn_runs_list,
            mail::mail_accounts_list,
            mail_mcp_diagnostics::mail_mcp_diagnostics,
            mail::mail_account_save,
            mail::mail_account_delete,
            mail::mail_account_set_password,
            mail::mail_account_clear_password,
            mail::mail_extract,
            mail::mail_attachment_text,
            mail::mail_correspondents,
            mail::mail_contact_messages,
            mail::mail_attachments_default,
            mail::mail_labels,
            mail::mail_sync_label,
            // The learn run: the estimate is local, the run is the one place
            // mail leaves the machine, and the rest decide what it found.
            aiw::learn::learn_estimate,
            aiw::learn::learn_people,
            aiw::learn::learn_run,
            aiw::learn::learn_run_live,
            aiw::learn::learn_decide_person,
            aiw::learn::learn_review,
            aiw::learn::learn_summarise,
            aiw::learn::learn_life_proposals,
            business::business_list,
            business::business_pipeline,
            business::business_stage_set,
            library::library_list,
            design_systems::design_systems_list,
            design_systems::design_system_assignment,
            design_systems::design_system_assign,
            agent_library::library_agents,
            agent_library::library_manager_save,
            team_builder::team_builder_create,
            team_package::team_package_inspect,
            team_package::team_package_create,
            team_package::team_package_save_template,
            team_package::team_package_templates,
            work_records::work_records_list,
            sales::sales_get,
            sales::sales_save,
            sales::sales_prepare,
            business_sessions::business_observed_sessions,
            work_records::work_record_save,
            work_records::work_record_complete,
            work_records::work_record_sync,
            work_records::work_record_attach,
            personal_library::library_save_custom,
            personal_library::reusable_teams_list,
            personal_library::reusable_team_save,
            library::library_read,
            library::library_look,
            library::library_install,
            library::library_install_kit,
            library::library_kits,
            installed::machine_installed,
            installed::machine_take,
            library::library_remove,
            workers::workers_list,
            workers::worker_asks,
            workers::worker_answer,
            workers::worker_save,
            workers::worker_delete,
            workers::worker_starters,
            workers::worker_plan,
            workers::worker_start,
            issue_monitor::issue_monitor_get,
            issue_monitor::issue_monitor_save,
            issue_monitor::issue_monitor_refresh,
            issue_monitor::issue_monitor_retry,
            issue_monitor::repository_briefing_read,
            folder_workflows::folder_workflow_route,
            folder_workflows::folder_workflow_list,
            folder_workflows::folder_workflow_parse,
            folder_workflows::folder_workflow_team_draft,
            folder_workflows::folder_workflow_get,
            folder_workflows::folder_workflow_save,
            folder_workflows::folder_workflow_start,
            folder_workflows::folder_workflow_review,
            folder_workflows::folder_workflow_checkpoint,
            workers::worker_stop,
            workers::runs_list,
            workers::run_get,
            workers::run_decide,
            workers::work_merge,
            workers::work_accept,
            business::business_get,
            business::business_create,
            business::business_save,
            business::business_read_site,
            business::business_commit_items,
            business_clear::business_clear_preview,
            business_clear::business_clear,
            business_code::business_repos,
            github::github_state_repos,
            business_code::business_clone_folder,
            business_code::business_link_repo,
            business_team::business_team,
            business_team::business_make_team,
            business_team::business_space,
            aiw::learn::learn_stop,
            aiw::learn::learn_note_save,
            aiw::learn::learn_notes,
            aiw::learn::learn_runs,
            aiw::learn::learn_facts,
            aiw::learn::learn_keep,
            aiw::learn::learn_decline,
            mail::mail_google_available,
            mail::mail_google_sign_in,
            mail::mail_google_connect,
            mail::mail_google_sign_out,
            mail::mail_account_test,
            mail::mail_sync,
            mail::mail_list,
            mail::mail_counts,
            mail::mail_account_boxes,
            mail::mail_body,
            mail::mail_mark_read,
            mail::mail_set_flag,
            mail::mail_archive,
            mail::mail_delete,
            mail::mail_link_node,
            mail::mail_send,
            mail::mail_contacts_list,
            mail::mail_contact_save,
            mail::mail_contact_delete,
            mail::mail_contact_link,
            mail::mail_assistant_list,
            mail::mail_assistant_add,
            mail::mail_assistant_status,
            activity::activity_list,
            activity::activity_for,
            calls::calls_list,
            inbox::inbox_requests,
            inbox::inbox_request_resolve,
            inbox::inbox_marks,
            inbox::inbox_mark,
            inbox::inbox_floor,
            inbox::inbox_floor_seed,
            calls::calls_usage,
            calls::calls_clear,
            activity::activity_clear,
            activity::service_runs,
            toast_show,
            toast_hide,
            toast_focus,
            aiw::commands::aiw_projects,
            aiw::commands::aiw_features,
            aiw::commands::aiw_create_feature,
            aiw::commands::aiw_work_items,
            aiw::commands::aiw_all_work,
            aiw::commands::aiw_context,
            aiw::commands::aiw_context_raw,
            aiw::commands::aiw_context_compare,
            aiw::commands::aiw_agents,
            aiw::commands::aiw_sessions,
            aiw::commands::aiw_session,
            aiw::commands::aiw_claims,
            aiw::commands::aiw_start_agent,
            aiw::commands::aiw_conflicts,
            aiw::commands::aiw_resolve_conflict,
            aiw::commands::aiw_decisions,
            aiw::commands::aiw_activity,
            aiw::commands::aiw_event_chain,
            aiw::commands::aiw_git_history,
            aiw::commands::aiw_tools,
            aiw::commands::aiw_permissions,
            aiw::commands::aiw_set_permission,
            aiw::commands::aiw_grants,
            aiw::commands::aiw_grant_add,
            aiw::commands::aiw_grant_revoke,
            aiw::commands::aiw_grant_revoke_all,
            aiw::commands::aiw_grant_forget,
            aiw::commands::aiw_providers,
            aiw::commands::aiw_test_runs,
            aiw::commands::aiw_export_context,
            aiw::commands::aiw_agent_files,
            aiw::commands::aiw_knowledge_tree,
            aiw::commands::aiw_read_file,
            aiw::commands::aiw_write_file,
            aiw::commands::aiw_run_demo,
            aiw::commands::aiw_models,
            aiw::commands::aiw_configure_provider,
            aiw::commands::aiw_provider_setups,
            aiw::commands::aiw_provider_test,
            aiw::commands::aiw_model_check,
            calls::model_checks,
            calendar::calendar_range,
            events::event_entry,
            events::event_entry_save,
            events::event_history,
            aiw::commands::aiw_provider_forget_key,
            aiw::commands::aiw_provider_remove,
            aiw::commands::aiw_set_agent_provider,
            aiw::commands::aiw_app_status,
            aiw::commands::aiw_changed_since,
            setup::github_user,
            github::github_oauth_configured,
            github::github_device_start,
            github::github_device_poll,
            github::github_token_stored,
            github::github_token_paste,
            github::github_sign_out,
            aiw::commands::aiw_sync_projects,
            aiw::commands::aiw_conversations,
            aiw::commands::aiw_conversation,
            aiw::commands::aiw_new_conversation,
            aiw::commands::aiw_delete_conversation,
            aiw::commands::aiw_focus_conversation,
            aiw::commands::aiw_send_message,
            aiw::commands::aiw_team_planner_send,
            files::node_files,
            files::file_text,
            files::vault_files,
            files::vault_file_text,
            team::team_board,
            visibility::visibility_snapshot,
            visibility::visibility_products_save,
            visibility::visibility_github_issues,
            product_github::product_github_projects,
            product_github::product_github_create_project,
            product_github::product_github_create_repo,
            product_github::product_github_connect,
            provider_defaults::aiw_provider_defaults,
            provider_defaults::aiw_default_provider_set,
            provider_defaults::aiw_agent_use_default,
            chat_contract::chat_settings,
            chat_contract::chat_select_model,
            chat_contract::chat_send_input,
            chat_contract::chat_open_manager,
            threads::thread_wake,
            threads::thread_context,
            threads::thread_context_set,
            threads::thread_context_edit,
            threads::node_thread,
            threads::node_thread_send,
            companion::companion_start,
            companion::companion_pair,
            companion::companion_stop,
            aiw::commands::aiw_personal_root,
            aiw::commands::aiw_profile,
            aiw::commands::aiw_save_profile,
            aiw::commands::aiw_voices,
            aiw::commands::aiw_meet,
            aiw::commands::aiw_remember,
            aiw::commands::aiw_people,
            aiw::commands::aiw_person_save,
            aiw::commands::aiw_person_forget,
            aiw::commands::aiw_memories,
            aiw::commands::aiw_forget_memory,
            aiw::commands::aiw_assistant_context,
            aiw::commands::aiw_agent_file,
            aiw::commands::aiw_save_agent,
            aiw::commands::aiw_delete_agent,
            aiw::commands::aiw_skills,
            aiw::commands::aiw_save_skill,
            aiw::commands::aiw_delete_skill,
            aiw::commands::aiw_pending_approvals,
            aiw::commands::aiw_resolve_approval,
            aiw::commands::aiw_reset,
        ]))
        .run(tauri::generate_context!())
        .expect("error while running DevDeck");
}
