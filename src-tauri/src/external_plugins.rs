//! Tauri boundary for external package management; all mutations use the DB lock.
use crate::{db::Db, external_packages as packages};
use std::collections::BTreeSet;
use tauri::Emitter;

fn changed(app: &tauri::AppHandle) {
    let _ = app.emit("plugins:external-changed", ());
}

fn bundled() -> BTreeSet<String> {
    crate::native_plugins::definitions()
        .into_iter()
        .map(|d| d.id)
        .collect()
}

#[tauri::command(async)]
pub fn external_plugins_inspect(path: String) -> Result<packages::Package, String> {
    packages::inspect(std::path::Path::new(&path))
}

#[tauri::command(async)]
pub fn external_plugins_install(
    app: tauri::AppHandle,
    db: tauri::State<Db>,
    path: String,
    digest: String,
) -> Result<packages::Descriptor, String> {
    let package = packages::inspect(std::path::Path::new(&path))?;
    let installed = packages::install(&db.conn(), package, &digest, &bundled())?;
    changed(&app);
    Ok(installed)
}

#[tauri::command(async)]
pub fn external_plugins_list(db: tauri::State<Db>) -> Result<packages::Catalog, String> {
    packages::catalog(&db.conn())
}

#[tauri::command(async)]
pub fn external_plugins_read(
    db: tauri::State<Db>,
    id: String,
    digest: String,
) -> Result<packages::Package, String> {
    packages::read(&db.conn(), &id, &digest)
}

#[tauri::command(async)]
pub fn external_plugins_set_enabled(
    app: tauri::AppHandle,
    runtime: tauri::State<crate::native_plugins::NativePlugins>,
    db: tauri::State<Db>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    let _transition = runtime.transition.lock().unwrap_or_else(|p| p.into_inner());
    packages::set_enabled(&db.conn(), &id, enabled, crate::plugin_lifecycle::enabled)?;
    changed(&app);
    Ok(())
}

#[tauri::command(async)]
pub fn external_plugins_uninstall(
    app: tauri::AppHandle,
    db: tauri::State<Db>,
    id: String,
) -> Result<(), String> {
    packages::uninstall(&db.conn(), &id)?;
    changed(&app);
    Ok(())
}

#[tauri::command(async)]
pub fn external_plugins_rollback(
    app: tauri::AppHandle,
    db: tauri::State<Db>,
    id: String,
) -> Result<(), String> {
    packages::rollback(&db.conn(), &id, &bundled())?;
    changed(&app);
    Ok(())
}

#[tauri::command(async)]
pub fn external_plugins_usage(
    db: tauri::State<Db>,
    id: String,
    days: i64,
) -> Result<crate::calls::UsageReport, String> {
    if !(1..=365).contains(&days) {
        return Err("Usage period must be between 1 and 365 days".into());
    }
    let conn = db.conn();
    packages::require_capability(&conn, &id, "usage.read")?;
    crate::calls::usage_on(&conn, Some(days))
}
