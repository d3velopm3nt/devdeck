//! Local, self-contained UI packages. Installation never executes package code.
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path};

const PREFIX: &str = "external_plugin.v1.";
const MAX_FILE: u64 = 512 * 1024;
const MAX_PACKAGE: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    pub id: String,
    pub title: String,
    pub entry: String,
    #[serde(default = "tools")]
    pub group: String,
    #[serde(default = "order")]
    pub order: i32,
}
fn tools() -> String {
    "tools".into()
}
fn order() -> i32 {
    100
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub api_version: u32,
    pub runtime: String,
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub pages: Vec<Surface>,
    #[serde(default)]
    pub settings: Vec<Surface>,
    #[serde(default)]
    pub commands: Vec<Command>,
    pub background: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub manifest: Manifest,
    pub files: BTreeMap<String, String>,
    pub source: String,
    pub digest: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Installed {
    pub package: Package,
    pub previous: Option<Package>,
    pub enabled: bool,
}

#[derive(Serialize)]
pub struct Descriptor {
    pub manifest: Manifest,
    pub digest: String,
    pub source: String,
    pub enabled: bool,
    pub previous_version: Option<String>,
}
impl From<&Installed> for Descriptor {
    fn from(item: &Installed) -> Self {
        Self {
            manifest: item.package.manifest.clone(),
            digest: item.package.digest.clone(),
            source: item.package.source.clone(),
            enabled: item.enabled,
            previous_version: item.previous.as_ref().map(|p| p.manifest.version.clone()),
        }
    }
}

#[derive(Serialize)]
pub struct Broken {
    pub id: String,
    pub error: String,
}
#[derive(Serialize)]
pub struct Catalog {
    pub plugins: Vec<Descriptor>,
    pub broken: Vec<Broken>,
}

fn local_id(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && value.len() <= 80
}
pub fn valid_id(value: &str) -> bool {
    value.len() <= 160 && value.split('.').count() >= 2 && value.split('.').all(local_id)
}
fn version(value: &str) -> bool {
    let (core, suffix) = value
        .split_once('-')
        .map_or((value, None), |(a, b)| (a, Some(b)));
    core.split('.').count() == 3
        && core
            .split('.')
            .all(|v| !v.is_empty() && v.len() <= 9 && v.bytes().all(|b| b.is_ascii_digit()))
        && suffix.map_or(true, |s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        })
        && value.len() <= 80
}
fn text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.len() <= limit && !value.chars().any(char::is_control)
}
fn entry(value: &str, extension: &str) -> bool {
    value.len() <= 120
        && value.ends_with(extension)
        && !value.contains(['\\', ':', '\0'])
        && !value.starts_with('/')
        && !value
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == ".." || p.ends_with([' ', '.']))
        && Path::new(value)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

pub fn validate_manifest(m: &Manifest) -> Result<(), String> {
    if !valid_id(&m.id) || m.id.starts_with("devdeck.") {
        return Err("Choose a namespaced plugin ID outside the reserved devdeck namespace".into());
    }
    if !text(&m.name, 100) || !text(&m.description, 1000) || !version(&m.version) {
        return Err("Invalid plugin name, description or version".into());
    }
    if m.api_version != 1 || m.runtime != "external" {
        return Err("This package requires an unsupported plugin API or runtime".into());
    }
    if m.capabilities.len() > 1 || m.capabilities.iter().any(|c| c != "usage.read") {
        return Err("Unsupported or duplicate capability".into());
    }
    let deps: BTreeSet<_> = m.requires.iter().collect();
    if deps.len() != m.requires.len()
        || deps.len() > 16
        || deps.iter().any(|id| !valid_id(id) || **id == m.id)
    {
        return Err("Invalid plugin dependencies".into());
    }
    if m.pages.len() > 8
        || m.settings.len() > 4
        || m.commands.len() > 16
        || (m.pages.is_empty() && m.settings.is_empty() && m.commands.is_empty())
    {
        return Err(
            "Declare at least one page, setting or command within the contribution limits".into(),
        );
    }
    let mut ids = BTreeSet::new();
    let mut check = |id: &str, title: &str| -> Result<(), String> {
        let local = id.strip_prefix(&format!("{}/", m.id)).unwrap_or("");
        if !local_id(local) || !text(title, 100) || !ids.insert(id.to_owned()) {
            return Err("Invalid, duplicate or unscoped contribution".into());
        }
        Ok(())
    };
    for surface in m.pages.iter().chain(&m.settings) {
        check(&surface.id, &surface.title)?;
        if surface.order.unsigned_abs() > 10000
            || !entry(&surface.entry, ".html")
            || !["primary", "shared", "tools"].contains(&surface.group.as_str())
        {
            return Err("Invalid surface entry or menu section".into());
        }
    }
    for command in &m.commands {
        check(&command.id, &command.title)?;
    }
    if m.background.as_ref().is_some_and(|e| !entry(e, ".js"))
        || (!m.commands.is_empty() && m.background.is_none())
    {
        return Err("Commands require a local background JavaScript entry".into());
    }
    Ok(())
}

fn required_files(m: &Manifest) -> BTreeSet<String> {
    m.pages
        .iter()
        .chain(&m.settings)
        .map(|p| p.entry.clone())
        .chain(m.background.iter().cloned())
        .collect()
}
fn digest(m: &Manifest, files: &BTreeMap<String, String>) -> Result<String, String> {
    let bytes = serde_json::to_vec(&(m, files)).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}
fn validate_package(package: &Package) -> Result<(), String> {
    validate_manifest(&package.manifest)?;
    if required_files(&package.manifest) != package.files.keys().cloned().collect()
        || package.files.values().any(|v| v.len() as u64 > MAX_FILE)
        || package.files.values().map(String::len).sum::<usize>() > MAX_PACKAGE
    {
        return Err("Package entries are missing, unexpected or too large".into());
    }
    if digest(&package.manifest, &package.files)? != package.digest {
        return Err("Installed package content changed; reinstall the package".into());
    }
    Ok(())
}
fn read_file(root: &Path, name: &str, limit: u64) -> Result<String, String> {
    let joined = root.join(name);
    let mut cursor = root.to_path_buf();
    for component in Path::new(name).components() {
        cursor.push(component);
        if std::fs::symlink_metadata(&cursor)
            .map_err(|e| format!("Cannot read {name}: {e}"))?
            .file_type()
            .is_symlink()
        {
            return Err("Package entries cannot be symbolic links".into());
        }
    }
    let canonical = joined
        .canonicalize()
        .map_err(|e| format!("Cannot read {name}: {e}"))?;
    if !canonical.starts_with(root) {
        return Err("Package entry escapes its folder".into());
    }
    let file = std::fs::File::open(canonical).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Package entries must be regular files".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("Package file {name} is too large"));
    }
    String::from_utf8(bytes).map_err(|_| format!("Package file {name} must be UTF-8"))
}
pub fn inspect(path: &Path) -> Result<Package, String> {
    let root = path
        .canonicalize()
        .map_err(|e| format!("Cannot open package folder: {e}"))?;
    if !root.is_dir() {
        return Err("Select an unpacked plugin folder containing devdeck-plugin.json".into());
    }
    let manifest: Manifest =
        serde_json::from_str(&read_file(&root, "devdeck-plugin.json", 64 * 1024)?)
            .map_err(|e| format!("Invalid devdeck-plugin.json: {e}"))?;
    validate_manifest(&manifest)?;
    let mut files = BTreeMap::new();
    for entry in required_files(&manifest) {
        files.insert(entry.clone(), read_file(&root, &entry, MAX_FILE)?);
    }
    let package = Package {
        digest: digest(&manifest, &files)?,
        manifest,
        files,
        source: root.to_string_lossy().into_owned(),
    };
    validate_package(&package)?;
    Ok(package)
}

fn rows(conn: &Connection) -> Result<(BTreeMap<String, Installed>, Vec<Broken>), String> {
    let mut statement = conn
        .prepare("SELECT key,value FROM settings WHERE substr(key,1,?1)=?2 ORDER BY key")
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map(params![PREFIX.len() as i64, PREFIX], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?;
    let mut installed = BTreeMap::new();
    let mut broken = Vec::new();
    for row in rows {
        let (key, raw) = row.map_err(|e| e.to_string())?;
        let id = key.strip_prefix(PREFIX).unwrap_or_default().to_owned();
        let parsed = serde_json::from_str::<Installed>(&raw)
            .map_err(|e| e.to_string())
            .and_then(|item| {
                validate_package(&item.package)?;
                if item.package.manifest.id != id {
                    return Err("Stored plugin ID does not match its package".into());
                }
                Ok(item)
            });
        match parsed {
            Ok(item) => {
                installed.insert(id, item);
            }
            Err(error) => broken.push(Broken { id, error }),
        }
    }
    Ok((installed, broken))
}
pub fn catalog(conn: &Connection) -> Result<Catalog, String> {
    let (items, broken) = rows(conn)?;
    Ok(Catalog {
        plugins: items.values().map(Descriptor::from).collect(),
        broken,
    })
}
pub fn read(conn: &Connection, id: &str, expected: &str) -> Result<Package, String> {
    let (mut items, _) = rows(conn)?;
    let item = items
        .remove(id)
        .ok_or("Plugin is not installed or its package is invalid")?;
    if item.package.digest != expected {
        return Err("Package changed; refresh the plugin catalogue".into());
    }
    Ok(item.package)
}
fn save(conn: &Connection, item: &Installed) -> Result<(), String> {
    conn.execute("INSERT INTO settings(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![format!("{PREFIX}{}", item.package.manifest.id), serde_json::to_string(item).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?;
    Ok(())
}
fn dependencies(
    items: &BTreeMap<String, Installed>,
    bundled: &BTreeSet<String>,
    root: &str,
) -> Result<(), String> {
    fn visit(
        id: &str,
        items: &BTreeMap<String, Installed>,
        bundled: &BTreeSet<String>,
        path: &mut BTreeSet<String>,
        done: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        if bundled.contains(id) || done.contains(id) {
            return Ok(());
        }
        let item = items
            .get(id)
            .ok_or_else(|| format!("Missing required plugin: {id}"))?;
        if !path.insert(id.into()) {
            return Err("Plugin dependency cycle".into());
        }
        for dep in &item.package.manifest.requires {
            visit(dep, items, bundled, path, done)?;
        }
        path.remove(id);
        done.insert(id.into());
        Ok(())
    }
    visit(
        root,
        items,
        bundled,
        &mut BTreeSet::new(),
        &mut BTreeSet::new(),
    )
}
pub fn install(
    conn: &Connection,
    package: Package,
    expected: &str,
    bundled: &BTreeSet<String>,
) -> Result<Descriptor, String> {
    validate_package(&package)?;
    if package.digest != expected {
        return Err("Package changed after review; review it again".into());
    }
    let (mut items, _) = rows(conn)?;
    let id = package.manifest.id.clone();
    if bundled.contains(&id) {
        return Err("Cannot replace a bundled plugin".into());
    }
    let old = items.remove(&id);
    if old.as_ref().is_some_and(|old| old.enabled) {
        return Err("Disable the plugin before updating it".into());
    }
    if old.is_none() && items.len() >= 32 {
        return Err("At most 32 external plugins can be installed".into());
    }
    if old
        .as_ref()
        .is_some_and(|old| old.package.manifest.version == package.manifest.version)
    {
        return Err(
            "This version is already installed; change the package version to update it".into(),
        );
    }
    let next = Installed {
        package,
        previous: old.map(|old| old.package),
        enabled: false,
    };
    items.insert(id.clone(), next.clone());
    dependencies(&items, bundled, &id)?;
    save(conn, &next)?;
    Ok(Descriptor::from(&next))
}
pub fn allow_disable(conn: &Connection, id: &str) -> Result<(), String> {
    let (items, _) = rows(conn)?;
    if items
        .values()
        .any(|item| item.enabled && item.package.manifest.requires.iter().any(|dep| dep == id))
    {
        return Err("Disable dependent external plugins first".into());
    }
    Ok(())
}

pub fn require_capability(conn: &Connection, id: &str, capability: &str) -> Result<(), String> {
    let (items, _) = rows(conn)?;
    let item = items
        .get(id)
        .ok_or("Plugin is not installed or its package is invalid")?;
    if !item.enabled
        || !item
            .package
            .manifest
            .capabilities
            .iter()
            .any(|value| value == capability)
    {
        return Err("Plugin is disabled or lacks the requested capability".into());
    }
    Ok(())
}

pub fn set_enabled(
    conn: &Connection,
    id: &str,
    enabled: bool,
    bundled_enabled: impl Fn(&str) -> bool,
) -> Result<(), String> {
    let (mut items, _) = rows(conn)?;
    if !enabled
        && items
            .values()
            .any(|i| i.enabled && i.package.manifest.requires.iter().any(|dep| dep == id))
    {
        return Err("Disable dependent plugins first".into());
    }
    let item = items.get(id).ok_or("Plugin is not installed")?;
    if enabled {
        for dep in &item.package.manifest.requires {
            if !items
                .get(dep)
                .map_or_else(|| bundled_enabled(dep), |i| i.enabled)
            {
                return Err(format!("Enable required plugin {dep} first"));
            }
        }
    }
    let item = items.get_mut(id).unwrap();
    item.enabled = enabled;
    save(conn, item)
}
pub fn uninstall(conn: &Connection, id: &str) -> Result<(), String> {
    if !valid_id(id) || id.starts_with("devdeck.") {
        return Err("Invalid external plugin ID".into());
    }
    let (items, _) = rows(conn)?;
    if items.get(id).is_some_and(|i| i.enabled)
        || items
            .values()
            .any(|i| i.enabled && i.package.manifest.requires.iter().any(|d| d == id))
    {
        return Err("Disable the plugin and its dependents before uninstalling".into());
    }
    conn.execute(
        "DELETE FROM settings WHERE key=?1",
        [format!("{PREFIX}{id}")],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
pub fn rollback(conn: &Connection, id: &str, bundled: &BTreeSet<String>) -> Result<(), String> {
    let (mut items, _) = rows(conn)?;
    let item = items.get_mut(id).ok_or("Plugin is not installed")?;
    if item.enabled {
        return Err("Disable the plugin before rolling back".into());
    }
    let previous = item
        .previous
        .take()
        .ok_or("No previous version is available")?;
    validate_package(&previous)?;
    item.previous = Some(std::mem::replace(&mut item.package, previous));
    let next = item.clone();
    dependencies(&items, bundled, id)?;
    save(conn, &next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "devdeck-package-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(
                root.join("devdeck-plugin.json"),
                include_str!("../../examples/plugins/focus-notes/devdeck-plugin.json"),
            )
            .unwrap();
            std::fs::write(
                root.join("notes.html"),
                include_str!("../../examples/plugins/focus-notes/notes.html"),
            )
            .unwrap();
            std::fs::write(
                root.join("settings.html"),
                include_str!("../../examples/plugins/focus-notes/settings.html"),
            )
            .unwrap();
            std::fs::write(
                root.join("background.js"),
                include_str!("../../examples/plugins/focus-notes/background.js"),
            )
            .unwrap();
            Self(root)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            assert!(self.0.starts_with(std::env::temp_dir()));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL)")
            .unwrap();
        conn
    }
    fn revised(mut package: Package, version: &str) -> Package {
        package.manifest.version = version.into();
        package.digest = digest(&package.manifest, &package.files).unwrap();
        package
    }
    fn rename(mut package: Package, id: &str) -> Package {
        let old = package.manifest.id.clone();
        package.manifest.id = id.into();
        for item in package
            .manifest
            .pages
            .iter_mut()
            .chain(&mut package.manifest.settings)
        {
            item.id = item.id.replacen(&old, id, 1);
        }
        for item in &mut package.manifest.commands {
            item.id = item.id.replacen(&old, id, 1);
        }
        package.digest = digest(&package.manifest, &package.files).unwrap();
        package
    }

    #[test]
    fn installed_snapshot_survives_source_removal_and_enablement_is_durable() {
        let fixture = Fixture::new();
        let package = inspect(&fixture.0).unwrap();
        let conn = db();
        let installed = install(&conn, package.clone(), &package.digest, &BTreeSet::new()).unwrap();
        assert!(!installed.enabled);
        drop(fixture);
        set_enabled(&conn, &package.manifest.id, true, |_| false).unwrap();
        let catalog = catalog(&conn).unwrap();
        assert!(catalog.plugins[0].enabled);
        assert!(uninstall(&conn, &package.manifest.id).is_err());
        let restored = read(&conn, &package.manifest.id, &package.digest).unwrap();
        assert_eq!(restored.files, package.files);
        set_enabled(&conn, &package.manifest.id, false, |_| false).unwrap();
        uninstall(&conn, &package.manifest.id).unwrap();
        assert!(super::catalog(&conn).unwrap().plugins.is_empty());
    }

    #[test]
    fn review_fences_changed_bytes_and_failed_updates_preserve_the_previous_package() {
        let fixture = Fixture::new();
        let package = inspect(&fixture.0).unwrap();
        let conn = db();
        std::fs::write(fixture.0.join("notes.html"), "changed after review").unwrap();
        assert!(install(
            &conn,
            inspect(&fixture.0).unwrap(),
            &package.digest,
            &BTreeSet::new()
        )
        .is_err());
        install(&conn, package.clone(), &package.digest, &BTreeSet::new()).unwrap();
        let mut bad = revised(package.clone(), "2.0.0");
        bad.manifest.capabilities.push("shell.execute".into());
        bad.digest = digest(&bad.manifest, &bad.files).unwrap();
        assert!(install(&conn, bad.clone(), &bad.digest, &BTreeSet::new()).is_err());
        assert_eq!(catalog(&conn).unwrap().plugins[0].digest, package.digest);
        let next = revised(package.clone(), "2.0.0");
        install(&conn, next.clone(), &next.digest, &BTreeSet::new()).unwrap();
        assert_eq!(
            catalog(&conn).unwrap().plugins[0]
                .previous_version
                .as_deref(),
            Some("1.0.0")
        );
        rollback(&conn, &package.manifest.id, &BTreeSet::new()).unwrap();
        assert_eq!(
            read(&conn, &package.manifest.id, &package.digest)
                .unwrap()
                .manifest
                .version,
            "1.0.0"
        );
        set_enabled(&conn, &package.manifest.id, true, |_| false).unwrap();
        assert!(rollback(&conn, &package.manifest.id, &BTreeSet::new()).is_err());
        assert!(install(&conn, next.clone(), &next.digest, &BTreeSet::new()).is_err());
    }

    #[test]
    fn dependencies_are_checked_before_install_enable_disable_and_remove() {
        let fixture = Fixture::new();
        let base = inspect(&fixture.0).unwrap();
        let conn = db();
        let bundled = BTreeSet::from(["devdeck.work".into()]);
        let mut dependent = rename(base.clone(), "example.dependent");
        dependent.manifest.requires = vec![base.manifest.id.clone(), "devdeck.work".into()];
        dependent.digest = digest(&dependent.manifest, &dependent.files).unwrap();
        assert!(install(&conn, dependent.clone(), &dependent.digest, &bundled).is_err());
        install(&conn, base.clone(), &base.digest, &bundled).unwrap();
        install(&conn, dependent.clone(), &dependent.digest, &bundled).unwrap();
        assert!(set_enabled(&conn, &dependent.manifest.id, true, |_| true).is_err());
        set_enabled(&conn, &base.manifest.id, true, |_| false).unwrap();
        assert!(set_enabled(&conn, &dependent.manifest.id, true, |_| false).is_err());
        set_enabled(&conn, &dependent.manifest.id, true, |_| true).unwrap();
        assert!(allow_disable(&conn, "devdeck.work").is_err());
        assert!(set_enabled(&conn, &base.manifest.id, false, |_| true).is_err());
        assert!(uninstall(&conn, &base.manifest.id).is_err());
        set_enabled(&conn, &dependent.manifest.id, false, |_| true).unwrap();
        set_enabled(&conn, &base.manifest.id, false, |_| true).unwrap();
        let mut cyclic = revised(base.clone(), "2.0.0");
        cyclic.manifest.requires = vec![dependent.manifest.id.clone()];
        cyclic.digest = digest(&cyclic.manifest, &cyclic.files).unwrap();
        assert!(install(&conn, cyclic.clone(), &cyclic.digest, &bundled).is_err());
    }

    #[test]
    fn invalid_entries_ids_versions_and_capabilities_cannot_be_installed() {
        let fixture = Fixture::new();
        let package = inspect(&fixture.0).unwrap();
        for path in [
            "../notes.html",
            "/notes.html",
            "C:\\notes.html",
            "sub/../notes.html",
            "sub\\notes.html",
            "sub//notes.html",
        ] {
            let mut invalid = package.manifest.clone();
            invalid.pages[0].entry = path.into();
            assert!(validate_manifest(&invalid).is_err(), "{path}");
        }
        let mut invalid = package.manifest.clone();
        invalid.id = "devdeck.work".into();
        assert!(validate_manifest(&invalid).is_err());
        let mut invalid = package.manifest.clone();
        invalid.api_version = 99;
        assert!(validate_manifest(&invalid).is_err());
        let mut invalid = package.manifest.clone();
        invalid.pages[0].id = "other.plugin/page".into();
        assert!(validate_manifest(&invalid).is_err());
        let mut invalid = package.manifest.clone();
        invalid.commands[0].id = invalid.pages[0].id.clone();
        assert!(validate_manifest(&invalid).is_err());
        std::fs::write(
            fixture.0.join("notes.html"),
            vec![b'x'; MAX_FILE as usize + 1],
        )
        .unwrap();
        assert!(inspect(&fixture.0).is_err());
    }

    #[test]
    fn corrupted_packages_are_quarantined_without_hiding_healthy_plugins() {
        let fixture = Fixture::new();
        let package = inspect(&fixture.0).unwrap();
        let conn = db();
        install(&conn, package.clone(), &package.digest, &BTreeSet::new()).unwrap();
        conn.execute(
            "INSERT INTO settings(key,value) VALUES (?1,?2)",
            params![format!("{PREFIX}example.broken"), "corrupt"],
        )
        .unwrap();
        // An underscore in a SQL LIKE pattern must not admit unrelated keys.
        conn.execute(
            "INSERT INTO settings(key,value) VALUES ('externalXplugin.v1.unrelated','bad')",
            [],
        )
        .unwrap();
        let catalog = catalog(&conn).unwrap();
        assert_eq!(catalog.plugins.len(), 1);
        assert_eq!(catalog.broken.len(), 1);
        uninstall(&conn, "example.broken").unwrap();
        assert!(super::catalog(&conn).unwrap().broken.is_empty());
        let mut tampered = rows(&conn).unwrap().0.remove(&package.manifest.id).unwrap();
        tampered
            .package
            .files
            .insert("notes.html".into(), "tampered".into());
        save(&conn, &tampered).unwrap();
        assert!(read(&conn, &package.manifest.id, &package.digest).is_err());
        assert_eq!(super::catalog(&conn).unwrap().broken.len(), 1);
    }

    #[test]
    fn failed_storage_writes_do_not_acknowledge_installation() {
        let fixture = Fixture::new();
        let package = inspect(&fixture.0).unwrap();
        let conn = db();
        conn.execute_batch("CREATE TRIGGER deny_plugin BEFORE INSERT ON settings BEGIN SELECT RAISE(ABORT,'read only'); END").unwrap();
        assert!(install(&conn, package.clone(), &package.digest, &BTreeSet::new()).is_err());
        assert!(catalog(&conn).unwrap().plugins.is_empty());
    }

    #[test]
    fn usage_access_requires_a_current_enabled_package_and_a_declared_capability() {
        let fixture = Fixture::new();
        let mut package = inspect(&fixture.0).unwrap();
        let conn = db();
        assert!(require_capability(&conn, &package.manifest.id, "usage.read").is_err());
        install(&conn, package.clone(), &package.digest, &BTreeSet::new()).unwrap();
        set_enabled(&conn, &package.manifest.id, true, |_| false).unwrap();
        assert!(require_capability(&conn, &package.manifest.id, "usage.read").is_err());
        set_enabled(&conn, &package.manifest.id, false, |_| false).unwrap();
        package.manifest.version = "2.0.0".into();
        package.manifest.capabilities.push("usage.read".into());
        package.digest = digest(&package.manifest, &package.files).unwrap();
        install(&conn, package.clone(), &package.digest, &BTreeSet::new()).unwrap();
        assert!(require_capability(&conn, &package.manifest.id, "usage.read").is_err());
        set_enabled(&conn, &package.manifest.id, true, |_| false).unwrap();
        require_capability(&conn, &package.manifest.id, "usage.read").unwrap();
        set_enabled(&conn, &package.manifest.id, false, |_| false).unwrap();
        assert!(require_capability(&conn, &package.manifest.id, "usage.read").is_err());
    }
}
