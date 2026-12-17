use notify::event::ModifyKind;
use notify::{Config as NotifyConfig, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::AppError;

/// Maximum size for a single plugin file (`manifest.json`, `index.js`, `style.css`).
const MAX_PLUGIN_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// Debounce window after file activity settles before emitting `ui-plugin-changed`.
const WATCH_DEBOUNCE: Duration = Duration::from_millis(300);

pub const PLUGIN_CHANGED_EVENT: &str = "ui-plugin-changed";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UiPluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub host_api: String,
    #[serde(default)]
    pub dev: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_disabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UiPluginBundle {
    pub manifest: UiPluginManifest,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UiPluginError {
    pub id: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UiPluginsList {
    pub dir: String,
    pub plugins: Vec<UiPluginBundle>,
    pub errors: Vec<UiPluginError>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiPluginChangedPayload {
    pub id: String,
}

/// Plugin directory under Agent MCR's config directory.
pub fn plugins_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("plugins")
}

/// Validate a plugin folder id: 1..=64 ASCII lowercase alphanumeric, `-`, `_`, starting with `[a-z0-9]`.
pub fn is_valid_plugin_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
}

fn read_contained_file(
    canon_root: &Path,
    canon_plugin: &Path,
    filename: &str,
) -> Result<Option<String>, String> {
    read_contained_file_with_limit(canon_root, canon_plugin, filename, MAX_PLUGIN_FILE_BYTES)
}

fn read_contained_file_with_limit(
    canon_root: &Path,
    canon_plugin: &Path,
    filename: &str,
    max_bytes: u64,
) -> Result<Option<String>, String> {
    if filename.is_empty()
        || filename.contains('/')
        || filename.contains('\\')
        || filename == "."
        || filename == ".."
    {
        return Err(format!("invalid plugin filename: {filename}"));
    }

    let path = canon_plugin.join(filename);
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot inspect {filename}: {e}")),
    }

    let canon_file =
        dunce::canonicalize(&path).map_err(|e| format!("cannot resolve {filename}: {e}"))?;

    if !canon_file.starts_with(canon_plugin) || !canon_file.starts_with(canon_root) {
        return Err(format!("{filename} escapes plugin directory"));
    }
    if !canon_file.is_file() {
        return Err(format!("{filename} is not a regular file"));
    }

    let file =
        fs::File::open(&canon_file).map_err(|e| format!("cannot open {filename}: {e}"))?;
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("cannot read {filename}: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("{filename} exceeds {max_bytes} byte limit"));
    }

    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| format!("{filename} is not valid UTF-8: {e}"))
}

/// Load a single plugin bundle by id from `plugins_root`, ensuring strict directory containment.
pub fn load_plugin_from_dir(
    plugins_root: &Path,
    id: &str,
) -> Result<Option<UiPluginBundle>, String> {
    if !is_valid_plugin_id(id) {
        return Err(format!("invalid plugin id: {id}"));
    }

    match fs::symlink_metadata(plugins_root) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot inspect plugins folder: {e}")),
    }

    let canon_root = dunce::canonicalize(plugins_root)
        .map_err(|e| format!("cannot resolve plugins folder: {e}"))?;
    if !canon_root.is_dir() {
        return Err("plugins path is not a directory".to_string());
    }

    let raw_plugin = canon_root.join(id);
    match fs::symlink_metadata(&raw_plugin) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot inspect plugin directory: {e}")),
    }

    let canon_plugin = dunce::canonicalize(&raw_plugin)
        .map_err(|e| format!("cannot resolve plugin directory: {e}"))?;
    if !canon_plugin.starts_with(&canon_root) || canon_plugin == canon_root {
        return Err("plugin directory escapes plugins folder".to_string());
    }
    if !canon_plugin.is_dir() {
        return Err("plugin entry is not a directory".to_string());
    }

    let manifest_raw = read_contained_file(&canon_root, &canon_plugin, "manifest.json")?
        .ok_or_else(|| "missing manifest.json".to_string())?;
    let manifest: UiPluginManifest = serde_json::from_str(&manifest_raw)
        .map_err(|e| format!("invalid manifest.json: {e}"))?;

    if manifest.id != id {
        return Err(format!(
            "manifest.id ({}) does not match folder name ({id})",
            manifest.id
        ));
    }
    if manifest.name.trim().is_empty() {
        return Err("manifest.name must not be empty".to_string());
    }
    if manifest.version.trim().is_empty() {
        return Err("manifest.version must not be empty".to_string());
    }
    if manifest.host_api.trim().is_empty() {
        return Err("manifest.hostApi must not be empty".to_string());
    }

    let code = read_contained_file(&canon_root, &canon_plugin, "index.js")?
        .ok_or_else(|| "missing index.js".to_string())?;
    let css = read_contained_file(&canon_root, &canon_plugin, "style.css")?;

    Ok(Some(UiPluginBundle {
        manifest,
        code,
        css,
    }))
}

/// List and read all plugins under `plugins_root`. Failures stay scoped per plugin.
pub fn list_plugins_in_dir(plugins_root: &Path) -> UiPluginsList {
    let dir = plugins_root.display().to_string();
    let mut plugins = Vec::new();
    let mut errors = Vec::new();

    if !plugins_root.exists() {
        return UiPluginsList {
            dir,
            plugins,
            errors,
        };
    }

    let entries = match fs::read_dir(plugins_root) {
        Ok(entries) => entries,
        Err(e) => {
            errors.push(UiPluginError {
                id: "<plugins>".to_string(),
                message: format!("cannot read plugins folder: {e}"),
            });
            return UiPluginsList {
                dir,
                plugins,
                errors,
            };
        }
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false)
            || entry.path().is_dir();
        if !is_valid_plugin_id(&name) {
            if is_dir {
                errors.push(UiPluginError {
                    id: name.clone(),
                    message: format!("invalid plugin folder name: {name}"),
                });
            }
            continue;
        }
        match load_plugin_from_dir(plugins_root, &name) {
            Ok(Some(bundle)) => plugins.push(bundle),
            Ok(None) => {}
            Err(message) => errors.push(UiPluginError { id: name, message }),
        }
    }

    plugins.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    errors.sort_by(|a, b| a.id.cmp(&b.id));

    UiPluginsList {
        dir,
        plugins,
        errors,
    }
}

/// Extract the plugin id from a filesystem event path inside `plugins_root`.
pub fn extract_changed_plugin_id(
    canon_root: &Path,
    raw_root: &Path,
    event_path: &Path,
) -> Option<String> {
    let rel = event_path
        .strip_prefix(canon_root)
        .or_else(|_| event_path.strip_prefix(raw_root))
        .ok()?;
    let mut components = rel.components();
    let Component::Normal(first) = components.next()? else {
        return None;
    };
    let id = first.to_str()?;
    if !is_valid_plugin_id(id) {
        return None;
    }

    if let Some(second) = components.next() {
        if components.next().is_some() {
            return None;
        }
        let Component::Normal(file) = second else {
            return None;
        };
        let name = file.to_str()?;
        if !matches!(name, "manifest.json" | "index.js" | "style.css") {
            return None;
        }
    }

    Some(id.to_string())
}

fn is_plugins_root_event(canon_root: &Path, raw_root: &Path, event_path: &Path) -> bool {
    event_path == canon_root || event_path == raw_root
}

#[derive(Default)]
struct DebounceState {
    pending: HashMap<String, Instant>,
    needs_reattach: bool,
    stopped: bool,
}

#[derive(Clone)]
struct Debouncer {
    debounce: Duration,
    shared: Arc<(Mutex<DebounceState>, Condvar)>,
}

impl Debouncer {
    fn new(
        debounce: Duration,
        on_ready: impl Fn(String) + Send + 'static,
        on_reattach: impl Fn(&Debouncer) + Send + 'static,
    ) -> (Self, JoinHandle<()>) {
        let shared = Arc::new((Mutex::new(DebounceState::default()), Condvar::new()));
        let debouncer = Self {
            debounce,
            shared: Arc::clone(&shared),
        };
        let worker_debouncer = debouncer.clone();
        let handle = thread::spawn(move || {
            let (lock, cvar) = &*worker_debouncer.shared;
            loop {
                enum Action {
                    Reattach,
                    Ready(Vec<String>),
                }
                let action = {
                    let mut state = match lock.lock() {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    loop {
                        if state.stopped {
                            return;
                        }
                        if state.needs_reattach {
                            state.needs_reattach = false;
                            break Action::Reattach;
                        }
                        let now = Instant::now();
                        let next_deadline = state.pending.values().copied().min();
                        match next_deadline {
                            None => {
                                state = match cvar.wait(state) {
                                    Ok(guard) => guard,
                                    Err(poisoned) => poisoned.into_inner(),
                                };
                            }
                            Some(deadline) if deadline > now => {
                                let wait_for = deadline.saturating_duration_since(now);
                                let (guard, _) = match cvar.wait_timeout(state, wait_for) {
                                    Ok(res) => res,
                                    Err(poisoned) => poisoned.into_inner(),
                                };
                                state = guard;
                            }
                            Some(_) => {
                                let ready_ids: Vec<String> = state
                                    .pending
                                    .iter()
                                    .filter(|(_, d)| **d <= now)
                                    .map(|(id, _)| id.clone())
                                    .collect();
                                for id in &ready_ids {
                                    state.pending.remove(id);
                                }
                                break Action::Ready(ready_ids);
                            }
                        }
                    }
                };
                match action {
                    Action::Reattach => on_reattach(&worker_debouncer),
                    Action::Ready(due) => {
                        for id in due {
                            on_ready(id);
                        }
                    }
                }
            }
        });
        (debouncer, handle)
    }

    fn push(&self, id: String) {
        let (lock, cvar) = &*self.shared;
        let mut state = match lock.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if state.stopped {
            return;
        }
        state.pending.insert(id, Instant::now() + self.debounce);
        cvar.notify_one();
    }

    fn request_reattach(&self) {
        let (lock, cvar) = &*self.shared;
        let mut state = match lock.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if state.stopped {
            return;
        }
        state.needs_reattach = true;
        cvar.notify_one();
    }

    fn stop(&self) {
        let (lock, cvar) = &*self.shared;
        let mut state = match lock.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        state.stopped = true;
        cvar.notify_all();
    }
}

/// Watches `<config_dir>/plugins` recursively and notifies on settled changes per plugin id.
/// Also watches `<config_dir>` non-recursively so deleting and recreating `plugins/` re-attaches.
pub struct UiPluginWatcher {
    _watcher: Arc<Mutex<Option<RecommendedWatcher>>>,
    debouncer: Debouncer,
    worker: Option<JoinHandle<()>>,
}

impl UiPluginWatcher {
    pub fn start(
        plugins_root: &Path,
        on_change: impl Fn(String) + Send + 'static,
    ) -> Result<Self, String> {
        Self::start_with_debounce(plugins_root, WATCH_DEBOUNCE, on_change)
    }

    pub fn start_with_debounce(
        plugins_root: &Path,
        debounce: Duration,
        on_change: impl Fn(String) + Send + 'static,
    ) -> Result<Self, String> {
        fs::create_dir_all(plugins_root)
            .map_err(|e| format!("cannot create plugins folder: {e}"))?;
        let canon_root = dunce::canonicalize(plugins_root)
            .map_err(|e| format!("cannot resolve plugins folder: {e}"))?;
        let raw_root = plugins_root.to_path_buf();
        let canon_parent = canon_root.parent().map(Path::to_path_buf);

        let watcher_slot: Arc<Mutex<Option<RecommendedWatcher>>> = Arc::new(Mutex::new(None));
        let watcher_for_reattach = Arc::clone(&watcher_slot);
        let reattach_raw = raw_root.clone();
        let reattach_canon = canon_root.clone();

        let (debouncer, worker) = Debouncer::new(debounce, on_change, move |deb| {
            if !reattach_raw.is_dir() {
                return;
            }
            let target = dunce::canonicalize(&reattach_raw)
                .unwrap_or_else(|_| reattach_canon.clone());
            if let Ok(mut guard) = watcher_for_reattach.lock() {
                if let Some(w) = guard.as_mut() {
                    let _ = w.unwatch(&reattach_canon);
                    let _ = w.unwatch(&target);
                    let _ = w.watch(&target, RecursiveMode::Recursive);
                }
            }
            if let Ok(entries) = fs::read_dir(&target) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if is_valid_plugin_id(&name) && entry.path().is_dir() {
                        deb.push(name);
                    }
                }
            }
        });

        let push_debouncer = debouncer.clone();
        let watch_canon = canon_root.clone();
        let watch_raw = raw_root.clone();

        let mut watcher = RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                let Ok(event) = res else { return };
                let relevant_kind = match event.kind {
                    EventKind::Create(_) | EventKind::Remove(_) => true,
                    EventKind::Modify(ModifyKind::Metadata(_)) => false,
                    EventKind::Modify(_) => true,
                    _ => false,
                };
                if !relevant_kind {
                    return;
                }
                for path in &event.paths {
                    if is_plugins_root_event(&watch_canon, &watch_raw, path) {
                        push_debouncer.request_reattach();
                    } else if let Some(id) =
                        extract_changed_plugin_id(&watch_canon, &watch_raw, path)
                    {
                        push_debouncer.push(id);
                    }
                }
            },
            NotifyConfig::default(),
        )
        .map_err(|e| format!("cannot start plugin watcher: {e}"))?;

        if let Some(parent) = canon_parent.as_deref() {
            let _ = watcher.watch(parent, RecursiveMode::NonRecursive);
        }
        watcher
            .watch(&canon_root, RecursiveMode::Recursive)
            .map_err(|e| format!("cannot watch plugins folder: {e}"))?;

        if let Ok(mut guard) = watcher_slot.lock() {
            *guard = Some(watcher);
        }

        Ok(Self {
            _watcher: watcher_slot,
            debouncer,
            worker: Some(worker),
        })
    }
}

impl Drop for UiPluginWatcher {
    fn drop(&mut self) {
        self.debouncer.stop();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[tauri::command]
pub async fn ui_plugins_list() -> Result<UiPluginsList, AppError> {
    let config_dir = crate::get_config_dir()?;
    let root = plugins_dir(&config_dir);
    tokio::task::spawn_blocking(move || list_plugins_in_dir(&root))
        .await
        .map_err(|e| AppError::with_details("PLUGIN_ERROR", "Plugin scan failed", &e.to_string()))
}

#[tauri::command]
pub async fn ui_plugin_read(id: String) -> Result<Option<UiPluginBundle>, AppError> {
    let config_dir = crate::get_config_dir()?;
    let root = plugins_dir(&config_dir);
    tokio::task::spawn_blocking(move || {
        load_plugin_from_dir(&root, &id).map_err(|msg| AppError::new("PLUGIN_ERROR", &msg))
    })
    .await
    .map_err(|e| AppError::with_details("PLUGIN_ERROR", "Plugin read failed", &e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::TempDir;

    fn write_plugin(
        root: &Path,
        id: &str,
        manifest_json: &str,
        index_js: Option<&str>,
        style_css: Option<&str>,
    ) {
        let dir = root.join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("manifest.json"), manifest_json).unwrap();
        if let Some(code) = index_js {
            fs::write(dir.join("index.js"), code).unwrap();
        }
        if let Some(css) = style_css {
            fs::write(dir.join("style.css"), css).unwrap();
        }
    }

    fn valid_manifest(id: &str, dev: bool) -> String {
        serde_json::json!({
            "id": id,
            "name": format!("Plugin {id}"),
            "version": "1.0.0",
            "hostApi": "0",
            "dev": dev,
        })
        .to_string()
    }

    #[test]
    fn validates_plugin_ids_strictly() {
        assert!(is_valid_plugin_id("rex-mode"));
        assert!(is_valid_plugin_id("my_plugin_2"));
        assert!(is_valid_plugin_id("0abc"));

        for bad in [
            "",
            ".",
            "..",
            "../evil",
            "a/b",
            "a\\b",
            ".hidden",
            "-leading-dash",
            "UpperCase",
            "has space",
        ] {
            assert!(!is_valid_plugin_id(bad), "expected {bad:?} to be invalid");
        }
        assert!(!is_valid_plugin_id(&"a".repeat(65)));
        assert!(is_valid_plugin_id(&"a".repeat(64)));
    }

    #[test]
    fn loads_valid_plugin_with_and_without_css() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("plugins");
        fs::create_dir_all(&root).unwrap();

        write_plugin(
            &root,
            "alpha",
            &valid_manifest("alpha", true),
            Some("export default { id: 'alpha', name: 'Alpha', setup() {} };"),
            Some(".alpha { color: red; }"),
        );
        write_plugin(
            &root,
            "beta",
            &valid_manifest("beta", false),
            Some("export default { id: 'beta', name: 'Beta', setup() {} };"),
            None,
        );

        let alpha = load_plugin_from_dir(&root, "alpha").unwrap().unwrap();
        assert_eq!(alpha.manifest.id, "alpha");
        assert!(alpha.manifest.dev);
        assert_eq!(alpha.css.as_deref(), Some(".alpha { color: red; }"));

        let beta = load_plugin_from_dir(&root, "beta").unwrap().unwrap();
        assert_eq!(beta.manifest.id, "beta");
        assert!(!beta.manifest.dev);
        assert_eq!(beta.css, None);

        assert_eq!(load_plugin_from_dir(&root, "missing").unwrap(), None);
    }

    #[test]
    fn rejects_mismatched_manifest_id_and_invalid_bundles_while_loading_siblings() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("plugins");
        fs::create_dir_all(&root).unwrap();

        write_plugin(
            &root,
            "good",
            &valid_manifest("good", false),
            Some("export default {};"),
            None,
        );
        write_plugin(
            &root,
            "spoof",
            &valid_manifest("other-id", false),
            Some("export default {};"),
            None,
        );
        write_plugin(&root, "no-code", &valid_manifest("no-code", false), None, None);
        write_plugin(&root, "bad-json", "{not json", Some("export default {};"), None);

        let listed = list_plugins_in_dir(&root);
        assert_eq!(listed.plugins.len(), 1);
        assert_eq!(listed.plugins[0].manifest.id, "good");
        assert_eq!(listed.errors.len(), 3);
        assert!(listed
            .errors
            .iter()
            .any(|e| e.id == "spoof" && e.message.contains("does not match")));
        assert!(listed
            .errors
            .iter()
            .any(|e| e.id == "no-code" && e.message.contains("missing index.js")));
        assert!(listed
            .errors
            .iter()
            .any(|e| e.id == "bad-json" && e.message.contains("invalid manifest.json")));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_escaping_plugin_or_plugins_root() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("plugins");
        let outside_dir = tmp.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(outside_dir.join("secret.js"), "export default {};").unwrap();
        fs::write(outside_dir.join("manifest.json"), valid_manifest("escape-dir", false)).unwrap();
        fs::write(outside_dir.join("index.js"), "export default {};").unwrap();

        // 1. Plugin directory symlink pointing outside plugins root
        symlink(&outside_dir, root.join("escape-dir")).unwrap();
        let err = load_plugin_from_dir(&root, "escape-dir").unwrap_err();
        assert!(err.contains("escapes"), "unexpected err: {err}");

        // 2. File symlink pointing outside plugin directory (even into sibling or outside)
        write_plugin(
            &root,
            "escape-file",
            &valid_manifest("escape-file", false),
            None,
            None,
        );
        symlink(
            outside_dir.join("secret.js"),
            root.join("escape-file").join("index.js"),
        )
        .unwrap();
        let err = load_plugin_from_dir(&root, "escape-file").unwrap_err();
        assert!(err.contains("escapes"), "unexpected err: {err}");

        // 3. CSS symlink pointing outside plugin directory
        write_plugin(
            &root,
            "escape-css",
            &valid_manifest("escape-css", false),
            Some("export default {};"),
            None,
        );
        symlink(
            outside_dir.join("secret.js"),
            root.join("escape-css").join("style.css"),
        )
        .unwrap();
        let err = load_plugin_from_dir(&root, "escape-css").unwrap_err();
        assert!(err.contains("escapes"), "unexpected err: {err}");

        // 4. Sibling symlink inside plugins root also escapes plugin directory
        write_plugin(
            &root,
            "sibling",
            &valid_manifest("sibling", false),
            Some("export default {};"),
            None,
        );
        write_plugin(
            &root,
            "cross-link",
            &valid_manifest("cross-link", false),
            None,
            None,
        );
        symlink(
            root.join("sibling").join("index.js"),
            root.join("cross-link").join("index.js"),
        )
        .unwrap();
        let err = load_plugin_from_dir(&root, "cross-link").unwrap_err();
        assert!(err.contains("escapes"), "unexpected err: {err}");
    }

    #[test]
    fn extracts_plugin_id_and_ignores_temp_files() {
        let canon = Path::new("/private/tmp/plugins");
        let raw = Path::new("/tmp/plugins");

        assert_eq!(
            extract_changed_plugin_id(canon, raw, Path::new("/private/tmp/plugins/rex-mode/index.js")),
            Some("rex-mode".to_string())
        );
        assert_eq!(
            extract_changed_plugin_id(canon, raw, Path::new("/tmp/plugins/rex-mode/style.css")),
            Some("rex-mode".to_string())
        );
        assert_eq!(
            extract_changed_plugin_id(canon, raw, Path::new("/tmp/plugins/rex-mode/manifest.json")),
            Some("rex-mode".to_string())
        );
        assert_eq!(
            extract_changed_plugin_id(canon, raw, Path::new("/tmp/plugins/rex-mode")),
            Some("rex-mode".to_string())
        );
        assert_eq!(
            extract_changed_plugin_id(canon, raw, Path::new("/tmp/plugins/rex-mode/.index.js.tmp")),
            None
        );
        assert_eq!(
            extract_changed_plugin_id(canon, raw, Path::new("/tmp/plugins/rex-mode/notes.txt")),
            None
        );
        assert_eq!(
            extract_changed_plugin_id(canon, raw, Path::new("/tmp/plugins/.DS_Store")),
            None
        );
        assert_eq!(
            extract_changed_plugin_id(canon, raw, Path::new("/tmp/plugins/rex-mode/sub/foo.txt")),
            None
        );
        assert_eq!(
            extract_changed_plugin_id(canon, raw, Path::new("/tmp/plugins/rex-mode/sub/index.js")),
            None
        );
    }

    #[test]
    fn rejects_files_exceeding_size_limit_via_bounded_read() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("plugins");
        let plugin = root.join("bounded");
        fs::create_dir_all(&plugin).unwrap();
        let canon_root = dunce::canonicalize(&root).unwrap();
        let canon_plugin = dunce::canonicalize(&plugin).unwrap();

        fs::write(plugin.join("index.js"), "12345").unwrap();
        let ok = read_contained_file_with_limit(&canon_root, &canon_plugin, "index.js", 5)
            .unwrap()
            .unwrap();
        assert_eq!(ok, "12345");

        fs::write(plugin.join("index.js"), "123456").unwrap();
        let err = read_contained_file_with_limit(&canon_root, &canon_plugin, "index.js", 5)
            .unwrap_err();
        assert!(err.contains("exceeds"), "unexpected err: {err}");
    }

    #[test]
    fn debouncer_coalesces_rapid_changes() {
        let count = Arc::new(AtomicUsize::new(0));
        let last = Arc::new(Mutex::new(String::new()));
        let count_cb = Arc::clone(&count);
        let last_cb = Arc::clone(&last);

        let (debouncer, handle) = Debouncer::new(
            Duration::from_millis(60),
            move |id| {
                count_cb.fetch_add(1, Ordering::SeqCst);
                *last_cb.lock().unwrap() = id;
            },
            |_| {},
        );

        for _ in 0..5 {
            debouncer.push("rex-mode".to_string());
            thread::sleep(Duration::from_millis(10));
        }
        thread::sleep(Duration::from_millis(150));

        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(last.lock().unwrap().as_str(), "rex-mode");

        debouncer.stop();
        handle.join().unwrap();
    }

    #[test]
    fn watcher_emits_on_plugin_edit_and_subfolder_recreate() {
        use std::sync::mpsc;

        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("plugins");
        fs::create_dir_all(&root).unwrap();

        let (tx, rx) = mpsc::channel::<String>();
        let _watcher = UiPluginWatcher::start_with_debounce(
            &root,
            Duration::from_millis(50),
            move |id| {
                let _ = tx.send(id);
            },
        )
        .unwrap();

        // Allow FSEvents/watcher registration to settle
        thread::sleep(Duration::from_millis(150));

        write_plugin(
            &root,
            "alpha",
            &valid_manifest("alpha", true),
            Some("export const v = 1;"),
            None,
        );
        let got = rx.recv_timeout(Duration::from_secs(5)).expect("create event");
        assert_eq!(got, "alpha");
        while rx.try_recv().is_ok() {}

        fs::write(root.join("alpha").join("index.js"), "export const v = 2;").unwrap();
        let got = rx.recv_timeout(Duration::from_secs(5)).expect("edit event");
        assert_eq!(got, "alpha");
        while rx.try_recv().is_ok() {}

        fs::remove_dir_all(root.join("alpha")).unwrap();
        let got = rx.recv_timeout(Duration::from_secs(5)).expect("remove subfolder event");
        assert_eq!(got, "alpha");
        while rx.try_recv().is_ok() {}

        write_plugin(
            &root,
            "alpha",
            &valid_manifest("alpha", true),
            Some("export const v = 3;"),
            None,
        );
        let got = rx.recv_timeout(Duration::from_secs(5)).expect("recreate subfolder event");
        assert_eq!(got, "alpha");
    }

    #[test]
    fn watcher_reattaches_after_plugins_root_deleted_and_recreated() {
        use std::sync::mpsc;

        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("plugins");
        fs::create_dir_all(&root).unwrap();

        let (tx, rx) = mpsc::channel::<String>();
        let _watcher = UiPluginWatcher::start_with_debounce(
            &root,
            Duration::from_millis(50),
            move |id| {
                let _ = tx.send(id);
            },
        )
        .unwrap();

        thread::sleep(Duration::from_millis(150));

        // Delete the entire watched root directory, then recreate it with a plugin
        fs::remove_dir_all(&root).unwrap();
        thread::sleep(Duration::from_millis(150));
        while rx.try_recv().is_ok() {}

        write_plugin(
            &root,
            "beta",
            &valid_manifest("beta", true),
            Some("export const v = 1;"),
            None,
        );
        let got = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("recreate root event for beta");
        assert_eq!(got, "beta");

        // Drain any follow-up events from initial creation before testing subsequent edit
        thread::sleep(Duration::from_millis(200));
        while rx.try_recv().is_ok() {}

        // A later edit inside the recreated root must also be observed (proves recursive watch re-attached)
        fs::write(root.join("beta").join("index.js"), "export const v = 2;").unwrap();
        let got = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("edit after root recreate");
        assert_eq!(got, "beta");
    }
}
