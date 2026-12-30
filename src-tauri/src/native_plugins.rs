//! Desktop adapter for native plugin lifecycle and durable enablement.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::Manager;

use crate::plugin_lifecycle::{self, Registry, Snapshot};

const KEY: &str = "native_plugins.v1";

fn read_saved(conn: &rusqlite::Connection) -> (BTreeMap<String, bool>, bool, Option<String>) {
    let mut initialized = false;
    let mut error = None;
    let mut desired: BTreeMap<String, bool> =
        definitions().into_iter().map(|d| (d.id, false)).collect();
    match crate::db::setting_get_conn(conn, KEY) {
        Ok(Some(raw)) => {
            initialized = true;
            match serde_json::from_str::<BTreeMap<String, bool>>(&raw) {
                Ok(saved) => for (id, enabled) in &mut desired { *enabled = saved.get(id).copied().unwrap_or(false); },
                Err(_) => error = Some("Native plugin preferences are invalid. All native services were left stopped; enable plugins individually to repair them.".into()),
            }
        }
        Ok(None) => {}
        Err(e) => {
            initialized = true;
            error = Some(format!("Could not read native plugin preferences: {e}"));
        }
    }
    (desired, initialized, error)
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Definition {
    pub id: String,
    pub services: Vec<String>,
}

pub fn definitions() -> Vec<Definition> {
    serde_json::from_str(include_str!("../../src/plugins/native-services.json"))
        .expect("built-in native plugin manifest must be valid")
}

pub struct NativePlugins {
    registry: Arc<Registry>,
    desired: Mutex<BTreeMap<String, bool>>,
    pub(crate) transition: Mutex<()>,
    initialized: Mutex<bool>,
    error: Mutex<Option<String>>,
}

impl NativePlugins {
    /// Called before Builder creates any windows. Missing/corrupt state never
    /// starts a service: first-run UI preferences are migrated by bootstrap.
    pub fn load(conn: &rusqlite::Connection) -> Self {
        let (desired, initialized, error) = read_saved(conn);
        let registry = Arc::new(Registry::new(desired.clone()));
        plugin_lifecycle::install(registry.clone()).expect("install native plugin registry once");
        Self {
            registry,
            desired: Mutex::new(desired),
            transition: Mutex::new(()),
            initialized: Mutex::new(initialized),
            error: Mutex::new(error),
        }
    }

    fn save(&self, app: &tauri::AppHandle, desired: &BTreeMap<String, bool>) -> Result<(), String> {
        let db = app.state::<crate::db::Db>();
        let conn = db.conn();
        let previous = self.desired.lock().unwrap_or_else(|p| p.into_inner());
        for (id, enabled) in desired {
            if !enabled && previous.get(id).copied().unwrap_or(false) {
                crate::external_packages::allow_disable(&conn, id)?;
            }
        }
        drop(previous);
        crate::db::setting_set_conn(
            &conn,
            KEY,
            &serde_json::to_string(desired).map_err(|e| e.to_string())?,
        )
    }
}

#[derive(Serialize)]
pub struct Bootstrap {
    pub states: Vec<Snapshot>,
    pub definitions: Vec<Definition>,
    pub error: Option<String>,
}

#[tauri::command(async)]
pub fn native_plugins_bootstrap(
    app: tauri::AppHandle,
    legacy: BTreeMap<String, bool>,
) -> Result<Bootstrap, String> {
    let runtime = app.state::<NativePlugins>();
    let _transition = runtime.transition.lock().unwrap_or_else(|p| p.into_inner());
    let mut initialized = runtime
        .initialized
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if !*initialized {
        let next: BTreeMap<String, bool> = definitions()
            .into_iter()
            .map(|d| {
                let enabled = legacy.get(&d.id).copied().unwrap_or(false);
                (d.id, enabled)
            })
            .collect();
        runtime.save(&app, &next)?;
        *runtime.desired.lock().unwrap_or_else(|p| p.into_inner()) = next.clone();
        for (id, enabled) in next {
            if enabled {
                runtime.registry.enable(&id)?;
            }
        }
        *initialized = true;
    }
    let states = runtime.registry.snapshots();
    let error = runtime
        .error
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    Ok(Bootstrap {
        states,
        definitions: definitions(),
        error,
    })
}

#[tauri::command(async)]
pub fn native_plugins_status(runtime: tauri::State<NativePlugins>) -> Vec<Snapshot> {
    runtime.registry.snapshots()
}

#[tauri::command(async)]
pub fn native_plugins_set_enabled(
    app: tauri::AppHandle,
    id: String,
    enabled: bool,
) -> Result<Snapshot, String> {
    let runtime = app.state::<NativePlugins>();
    let _transition = runtime.transition.lock().unwrap_or_else(|p| p.into_inner());
    let previous = runtime.registry.snapshot(&id)?;
    if enabled && previous.status == "stopping" {
        return Err(format!(
            "{id} is still stopping; wait for its native work to finish"
        ));
    }
    if previous.enabled == enabled && previous.status != "failed" && previous.status != "stopping" {
        return Ok(previous);
    }
    let mut next = runtime
        .desired
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    next.insert(id.clone(), enabled);
    // A failed durable write must not silently change runtime admission.
    runtime.save(&app, &next)?;
    *runtime.desired.lock().unwrap_or_else(|p| p.into_inner()) = next;
    *runtime
        .initialized
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = true;
    *runtime.error.lock().unwrap_or_else(|p| p.into_inner()) = None;
    if enabled {
        return runtime.registry.enable(&id);
    }
    // Count cancellation/child cleanup too. Existing leases keep Stopping true
    // until the actual process/operation, not merely its caller, has finished.
    let cleanup = if previous.enabled {
        runtime.registry.enter(&id).ok()
    } else {
        None
    };
    runtime.registry.close(&id)?;
    if previous.enabled || previous.active > 0 {
        let handle = app.clone();
        let owner = id.clone();
        std::thread::spawn(move || {
            let _cleanup = cleanup;
            match owner.as_str() {
                "devdeck.spaces" => {
                    handle.state::<Arc<crate::pty::PtyManager>>().stop_all();
                }
                "devdeck.operations" => crate::services::stop_all_running(
                    &handle.state::<Arc<crate::services::ServiceManager>>(),
                ),
                "devdeck.work" => crate::workers::stop_all(),
                "devdeck.chat" => crate::companion::stop_native(&handle),
                "devdeck.community" => handle
                    .state::<Arc<crate::aiw::state::Workspace>>()
                    .mcp
                    .stop_all(),
                _ => {}
            }
        });
    }
    runtime
        .registry
        .wait_stopped(&id, Duration::from_millis(350))
}

/// Fence heavy frontend entry points even when reached through an old window.
/// Actual jobs also hold leases internally, covering agent/internal callers.
pub fn command_owner(command: &str) -> Option<&'static str> {
    match command {
        "pty_create" | "pty_write" | "run_project_setup" | "clone_repo" => Some("devdeck.spaces"),
        "svc_start" | "svc_restart" | "command_run" => Some("devdeck.operations"),
        "worker_start" | "folder_workflow_run" | "folder_workflow_resume" => Some("devdeck.work"),
        "aiw_send_message" | "companion_start" | "companion_pair" => Some("devdeck.chat"),
        "aiw_team_planner_send" => Some("devdeck.agents"),
        "mail_sync"
        | "mail_sync_label"
        | "mail_send"
        | "mail_extract"
        | "mail_account_test"
        | "mail_google_connect"
        | "mail_google_sign_in"
        | "mail_mcp_diagnostics" => Some("devdeck.mail"),
        "issue_monitor_refresh"
        | "issue_monitor_retry"
        | "repository_briefing_read"
        | "git_fetch"
        | "git_pull"
        | "git_commit"
        | "git_push" => Some("devdeck.github"),
        "conn_query" | "conn_test" => Some("devdeck.databases"),
        "machine_install" | "machine_install_scoop" | "machine_search" | "machine_show" => {
            Some("devdeck.machine")
        }
        "connectors_test_feed" => Some("devdeck.connectors"),
        _ => None,
    }
}

pub fn guarded<R: tauri::Runtime>(
    handler: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        if let Some(owner) = command_owner(invoke.message.command()) {
            if !plugin_lifecycle::enabled(owner) {
                invoke.resolver.reject(format!(
                    "Plugin {owner} is stopped, stopping or unavailable"
                ));
                return true;
            }
        }
        handler(invoke)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_enablement_is_authoritative_and_unknown_ids_are_ignored() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
            .unwrap();
        let (flags, initialized, error) = read_saved(&conn);
        assert!(!initialized && error.is_none());
        assert!(flags.values().all(|enabled| !enabled));
        crate::db::setting_set_conn(
            &conn,
            KEY,
            r#"{"devdeck.stash":true,"devdeck.work":false,"unknown":true}"#,
        )
        .unwrap();
        let (flags, initialized, error) = read_saved(&conn);
        assert!(initialized && error.is_none());
        assert!(flags["devdeck.stash"]);
        assert!(!flags["devdeck.work"] && !flags["devdeck.mail"]);
        assert!(!flags.contains_key("unknown"));
        crate::db::setting_set_conn(&conn, KEY, "corrupt").unwrap();
        let (flags, initialized, error) = read_saved(&conn);
        assert!(initialized && error.is_some());
        assert!(flags.values().all(|enabled| !enabled));
    }

    #[test]
    fn storage_read_failure_cannot_start_native_work() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let (flags, initialized, error) = read_saved(&conn);
        assert!(initialized && error.is_some());
        assert!(flags.values().all(|enabled| !enabled));
    }
}
