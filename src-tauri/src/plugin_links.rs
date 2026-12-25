//! Linked plugin sources rebuilt by the harness service (MCR-610).
//!
//! - **The file.** `plugin-links.json` in the config dir, written atomically
//!   only from the app through the service's `plugin_links` op (never exposed
//!   to MCP/agent tools). Each link stores `{ id, sourceDir, buildCommand,
//!   buildCwd }`.
//! - **Watch & build.** The `--harness` service owns the recursive `notify`
//!   watcher (300 ms debounce per source folder), ignoring `node_modules`, `dist`,
//!   `.git`, temp files, the output `plugins/` directory and the app's own state.
//!   An event asks for a walk of the folder, and a build starts when the folder
//!   differs from what the last build found. Builds run in the
//!   operator's login-shell environment with `MCR_PLUGINS_DIR` pointing at
//!   `<config_dir>/plugins`. At most one build runs per plugin at a time, and
//!   edits during an active build queue at most one follow-up build.
//! - **Lifecycle & safety.** Builds run in an isolated process group (Unix) or
//!   Job Object (Windows) that is terminated on leader exit, timeout, unlink,
//!   command edit, or manager drop. Output keeps the last 256 KiB (40 lines).
//!   Deleted or moved source folders are reported as errors and reattached
//!   automatically when recreated.
//! - **Trust (MCR-685).** A build allows nothing to run, but for a link the
//!   person trusts: its build writes into a folder made for it alone, and
//!   `ui_plugins::publish_trusted` publishes and approves what is there. No op
//!   grants trust; a link that changes or goes loses it before it is saved.
//! - **A source folder may never answer** (a network share that went away).
//!   Each folder has its own check, walk and watcher registration off the
//!   service startup path. A build that hangs before it ran anything is let go
//!   of when it is cancelled, and never runs.

use crate::inference::Unreadable;
use crate::ui_plugins::{self, is_valid_plugin_id, plugins_dir};
use notify::event::ModifyKind;
use notify::{Config as NotifyConfig, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) const FILE: &str = "plugin-links.json";
const MAX_FILE: u64 = 256 * 1024;
const MAX_LINKS: usize = 32;
/// The most threads in source folders at a time: a check, a walk and a
/// registration for each link. One in a folder that never answers outlives its
/// link, so linking such folders one after another would add up.
const MAX_SOURCE_THREADS: usize = 3 * MAX_LINKS;
const TOO_MANY_THREADS: &str = "Too many plugin source folders are not answering, linked now or before: edits are not watched until they answer or the background service restarts";
const MAX_PATH: usize = 1024;
const MAX_COMMAND: usize = 1024;
pub(crate) const MAX_OUTPUT_LINES: usize = 40;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(300);
const BUILD_TIMEOUT: Duration = Duration::from_secs(120);
const RECONCILE_INTERVAL: Duration = Duration::from_secs(2);
const DROP_WAIT: Duration = Duration::from_secs(5);
/// How long a source folder may take to answer before a snapshot stops
/// waiting for it and says so.
const SOURCE_WAIT: Duration = Duration::from_secs(2);
/// How long the registration of a watcher may take before the status says that
/// edits are not watched. Longer: on a busy Mac FSEvents takes seconds to start
/// a stream on a folder that answers at once.
const WATCH_WAIT: Duration = Duration::from_secs(10);
/// How often a folder is walked without an event: macOS can deliver one late or
/// never. By time and size only, 0.1 ms for `spatial-grid` and 160 ms for 18,000
/// files (a debug build on an SSD, 22 Dec 2026).
const WALK_INTERVAL: Duration = Duration::from_secs(10);
/// A slow folder waits so many times as long as its walk took, if that is more.
const WALK_REST: u32 = 50;
/// The most files a source folder is compared by. In a larger one an event is
/// taken for an edit, and an edit without an event is missed.
const MAX_SOURCE_FILES: usize = if cfg!(test) { 200 } else { 20_000 };
/// The most bytes read to compare contents; past them size and time decide.
const MAX_SOURCE_BYTES: u64 = 32 * 1024 * 1024;
/// So many builds in a row follow each other at once when the folder changed
/// during each. Then the next one waits, twice as long each time: the changes
/// can be the build's own, but also a save that must still be built.
const BUILDS_IN_A_ROW: u32 = 5;
const FIRST_WAIT: Duration = Duration::from_secs(10);
const LAST_WAIT: Duration = Duration::from_secs(300);
#[cfg(unix)]
const ENV_CACHE_TTL: Duration = Duration::from_secs(60);
#[cfg(unix)]
const SHELL_ENV_DEADLINE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginLink {
    pub id: String,
    pub source_dir: String,
    pub build_command: String,
    pub build_cwd: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginLinksFile {
    #[serde(default)]
    pub links: Vec<PluginLink>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BuildState {
    #[default]
    Idle,
    Building,
    Ok,
    Error,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LinkBuildStatus {
    pub state: BuildState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_build_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub output: String,
    /// The watcher is still being registered. No error: that takes seconds on
    /// a busy Mac, and what is edited meanwhile is built after it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub watch_pending: bool,
    /// The source changed during the last build, and the next one waits until
    /// then (ms since 1970). The state is not `Ok` meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_build_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LinkSnapshot {
    #[serde(flatten)]
    pub link: PluginLink,
    /// The person trusts it as it is (`ui_plugins::trust`). Only told here:
    /// a link that is saved cannot say it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trusted: bool,
    pub status: LinkBuildStatus,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginLinksSnapshot {
    pub links: Vec<LinkSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LinkDefaults {
    pub source_dir: String,
    pub id: String,
    pub build_command: String,
    pub build_cwd: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildOutcome {
    pub ok: bool,
    pub error: Option<String>,
    pub output: String,
    pub duration_ms: u64,
}

/// Rolling byte-capped tail buffer keeping the LAST `max_bytes` bytes of output.
pub(crate) struct TailBuffer {
    max_bytes: usize,
    buf: VecDeque<u8>,
}

impl TailBuffer {
    pub(crate) fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            buf: VecDeque::with_capacity(max_bytes.min(8192)),
        }
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) {
        if self.max_bytes == 0 || bytes.is_empty() {
            return;
        }
        if bytes.len() >= self.max_bytes {
            self.buf.clear();
            self.buf
                .extend(&bytes[bytes.len() - self.max_bytes..]);
            return;
        }
        let overflow = (self.buf.len() + bytes.len()).saturating_sub(self.max_bytes);
        if overflow > 0 {
            self.buf.drain(..overflow);
        }
        self.buf.extend(bytes);
    }

    pub(crate) fn to_string_lossy(&self) -> String {
        let mut raw: Vec<u8> = Vec::with_capacity(self.buf.len());
        let (front, back) = self.buf.as_slices();
        raw.extend_from_slice(front);
        raw.extend_from_slice(back);
        // If front-trimming split a multi-byte UTF-8 character, drop leading continuation bytes.
        let mut start = 0;
        while start < raw.len() && (raw[start] & 0xC0) == 0x80 {
            start += 1;
        }
        String::from_utf8_lossy(&raw[start..]).into_owned()
    }
}

/// Cancellation handle attached to an active build's process group / job object.
#[derive(Default)]
pub struct BuildCancel {
    cancelled: AtomicBool,
    /// Nothing of the build runs yet: its folders are looked at, or its shell
    /// waits to be let go. A call on a dead share can keep it here for ever.
    preparing: Mutex<bool>,
    #[cfg(test)]
    tree_terminations: std::sync::atomic::AtomicUsize,
    /// For each signal to a group: whether its leader was still unreaped.
    #[cfg(all(unix, test))]
    leader_held: Mutex<Vec<bool>>,
    /// Set only while the leader is not reaped: until then no other process
    /// can get its pid. Signals go out under this lock, so none is late.
    #[cfg(unix)]
    pgid: Mutex<Option<libc::pid_t>>,
    #[cfg(windows)]
    job: Mutex<Option<crate::runner::WinJob>>,
}

impl BuildCancel {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// From here to `may_run` the build runs nothing.
    fn prepare(&self) {
        *lock_or_recover(&self.preparing) = true;
    }

    /// Asked right before the build's own command runs; not after a cancel.
    fn may_run(&self) -> bool {
        let mut preparing = lock_or_recover(&self.preparing);
        let go = !self.is_cancelled();
        *preparing &= !go;
        go
    }

    /// Cancelled before it ran anything, and it never will: another build of
    /// the plugin may start, though this one's thread may still hang.
    fn never_runs(&self) -> bool {
        let preparing = lock_or_recover(&self.preparing);
        self.is_cancelled() && *preparing
    }

    #[cfg(test)]
    pub fn tree_terminations(&self) -> usize {
        self.tree_terminations.load(Ordering::SeqCst)
    }

    #[cfg(unix)]
    pub fn register_pgid(&self, pgid: libc::pid_t) {
        let mut guard = lock_or_recover(&self.pgid);
        *guard = Some(pgid);
        if self.cancelled.load(Ordering::SeqCst) {
            // SAFETY: `pgid` was just created as a new process group leader and is not yet reaped.
            unsafe { libc::killpg(pgid, libc::SIGKILL) };
        }
    }

    /// Before the leader is reaped, never after.
    #[cfg(unix)]
    pub fn clear_pgid(&self) {
        let mut guard = lock_or_recover(&self.pgid);
        *guard = None;
    }

    #[cfg(windows)]
    pub fn register_job(&self, job: crate::runner::WinJob) {
        let mut guard = lock_or_recover(&self.job);
        if self.cancelled.load(Ordering::SeqCst) {
            job.terminate();
        }
        *guard = Some(job);
    }

    #[cfg(windows)]
    pub fn clear_job(&self) {
        let mut guard = lock_or_recover(&self.job);
        *guard = None;
    }

    /// Terminate the associated process group / Job Object without setting caller-cancelled state.
    pub fn terminate_tree(&self) {
        #[cfg(test)]
        self.tree_terminations.fetch_add(1, Ordering::SeqCst);
        #[cfg(unix)]
        if let Some(pgid) = *lock_or_recover(&self.pgid) {
            #[cfg(test)]
            // SAFETY: signal 0 only asks; it finds a zombie, and no process that was reaped.
            lock_or_recover(&self.leader_held).push(unsafe { libc::kill(pgid, 0) } == 0);
            // SAFETY: `pgid` is cleared, under this lock, before the leader is reaped: running or a zombie, it still holds the id.
            unsafe { libc::killpg(pgid, libc::SIGKILL) };
        }
        #[cfg(windows)]
        if let Some(job) = lock_or_recover(&self.job).as_ref() {
            job.terminate();
        }
    }

    pub fn cancel(&self) {
        {
            // With `may_run`: the build either ran before this, or never does
            let _preparing = lock_or_recover(&self.preparing);
            self.cancelled.store(true, Ordering::SeqCst);
        }
        self.terminate_tree();
    }
}

pub trait BuildRunner: Send + Sync {
    /// `tmp`: where the command's temporary files go, if not where the person's own do.
    fn run(&self, link: &PluginLink, plugins_dir: &Path, tmp: Option<&Path>, cancel: &BuildCancel) -> BuildOutcome;
}

impl PluginLinksFile {
    /// `Err` names the field and what fits there, never what stands there: a
    /// command can hold a credential (MCR-743)
    pub fn validate(&self) -> Result<(), String> {
        if self.links.len() > MAX_LINKS {
            return Err(format!("At most {MAX_LINKS} linked plugin sources"));
        }
        let mut seen_ids = BTreeSet::new();
        for (i, link) in self.links.iter().enumerate() {
            if !is_valid_plugin_id(&link.id) {
                return Err(format!("links[{i}].id: not a plugin id"));
            }
            if !seen_ids.insert(link.id.as_str()) {
                return Err(format!("links[{i}].id: this plugin is linked twice"));
            }
            validate_abs_path(&format!("links[{i}].sourceDir"), &link.source_dir)?;
            validate_abs_path(&format!("links[{i}].buildCwd"), &link.build_cwd)?;
            let cmd = link.build_command.trim();
            if cmd.is_empty()
                || link.build_command.len() > MAX_COMMAND
                || link.build_command.chars().any(char::is_control)
            {
                return Err(format!(
                    "links[{i}].buildCommand: 1 to {MAX_COMMAND} characters on one line"
                ));
            }
        }
        Ok(())
    }

    pub fn read(dir: &Path) -> Result<Self, Unreadable> {
        let Some(bytes) = crate::features::read_capped(&dir.join(FILE), MAX_FILE)
            .map_err(|e| Unreadable::Io(format!("Cannot read plugin links {FILE}: {e}")))?
        else {
            return Ok(Self::default());
        };
        crate::secret_shape::from_slice::<Self>(&bytes)
            .and_then(|f| f.validate().map(|()| f))
            .map_err(|e| {
                Unreadable::Invalid(format!(
                    "The plugin links file {FILE} is not valid ({e}): fix it, or save in Settings → Plugins to replace it"
                ))
            })
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        self.validate()?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = dir.join(format!(
            ".{FILE}.{}.{nanos}.{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp).map_err(|e| e.to_string())?;
        let written = file
            .write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())
            .and_then(|()| match Self::read(dir) {
                Err(Unreadable::Io(e)) => Err(format!("{e}: nothing was saved over it")),
                _ => fs::rename(&tmp, dir.join(FILE)).map_err(|e| e.to_string()),
            });
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written
    }
}

fn validate_abs_path(place: &str, value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > MAX_PATH
        || value.chars().any(char::is_control)
        || !Path::new(value).is_absolute()
    {
        return Err(format!(
            "{place}: an absolute path of at most {MAX_PATH} characters"
        ));
    }
    Ok(())
}

/// Canonicalize `path`, falling back to canonicalizing its nearest existing ancestor
/// and re-attaching the non-existent suffix (so e.g. `/tmp/cfg/plugins` before creation
/// still resolves `/private/tmp/cfg/plugins` on macOS).
pub fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if let Ok(canon) = dunce::canonicalize(path) {
        return canon;
    }
    let mut cur = path.parent();
    while let Some(anc) = cur {
        if let Ok(canon_anc) = dunce::canonicalize(anc) {
            if let Ok(rel) = path.strip_prefix(anc) {
                return canon_anc.join(rel);
            }
            return canon_anc;
        }
        cur = anc.parent();
    }
    path.to_path_buf()
}

/// Resolve initial id and build command defaults from a picked plugin source folder.
pub fn resolve_link_defaults(source_dir: &Path) -> LinkDefaults {
    let canon_source = canonicalize_best_effort(source_dir);
    let manifest_id = crate::features::read_capped(&canon_source.join("manifest.json"), MAX_FILE)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|v| v["id"].as_str().map(str::to_owned))
        .filter(|id| is_valid_plugin_id(id));

    let id = manifest_id
        .or_else(|| {
            canon_source
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|name| is_valid_plugin_id(name))
                .map(str::to_owned)
        })
        .unwrap_or_default();

    let mut build_cwd = canon_source.display().to_string();
    let mut build_command = String::new();

    let mut cur = Some(canon_source.as_path());
    while let Some(dir) = cur {
        if let Ok(Some(bytes)) = crate::features::read_capped(&dir.join("package.json"), MAX_FILE) {
            if let Ok(pkg) = serde_json::from_slice::<Value>(&bytes) {
                if pkg
                    .get("scripts")
                    .and_then(|s| s.get("plugin:build"))
                    .is_some_and(|v| v.is_string())
                {
                    build_cwd = dir.display().to_string();
                    if !id.is_empty() {
                        build_command = format!("npm run plugin:build {id}");
                    }
                    break;
                }
            }
        }
        cur = dir.parent();
    }

    LinkDefaults {
        source_dir: canon_source.display().to_string(),
        id,
        build_command,
        build_cwd,
    }
}

/// What the app itself writes in its config folder. A linked folder may contain
/// that folder, and a save there is no edit of a plugin. Below the config
/// folder; a `*` at the end stands for any rest of the name. Everything in a
/// folder named here goes too. The temporary files of an atomic write end in
/// `.tmp`, which is ignored everywhere. A new state file is added here.
const APP_STATE: &[&str] = &[
    // Settings and state
    FILE,
    crate::ui_plugins::APPROVALS_FILE,
    crate::ui_plugins::LOCK_FILE,
    crate::ui_plugins::STATUS_FILE,
    "access.json",
    "feature-delivery.json",
    "features.json",
    "inference.json",
    "reference-links.json",
    "roles.yaml",
    "background.state",
    "incidents-v1.json",
    // With the copies kept of an unreadable one (`<name>.unread-…`)
    "harness-state.*",
    "harness-numbers.*",
    "memory-state.*",
    "slack-state.json",
    // The history of agent units, a file per project and image
    "unit-*",
    // Made by `tempfile`, before it gets its name
    ".tmp*",
    // The service and the runner
    "harness.lock",
    "harness.log",
    "harness.sock",
    "runner.log",
    "runner.sock",
    // The files of a launch (`Adapter::files`)
    "antigravity-plugin",
    "antigravity-settings.json",
    "claude-hooks*",
    "claude-mcp*",
    "claude-plugin*",
    "claude-supervisor-*",
    "opencode-plugin",
    "qwen-hooks.json",
    "qwen-mcp*",
    "role-settings-*",
    // Folders
    "analysis",
    "endpoint-homes",
    "profiles/.versions",
    "read-state",
    "sessions",
    "supervisor",
];

fn is_app_state(below_config: &Path) -> bool {
    APP_STATE.iter().any(|entry| {
        let mut names = below_config.components();
        entry.split('/').all(|want| {
            let name = names.next().and_then(|c| c.as_os_str().to_str());
            name.is_some_and(|name| match want.strip_suffix('*') {
                Some(start) => name.starts_with(start),
                None => name == want,
            })
        })
    })
}

/// Returns `true` when a filesystem event path should not trigger a rebuild.
pub fn should_ignore_event_path(
    canon_source: &Path,
    raw_source: &Path,
    canon_plugins_dir: Option<&Path>,
    raw_plugins_dir: &Path,
    event_path: &Path,
) -> bool {
    let generated = |plugins: &Path| {
        event_path.starts_with(plugins)
            || plugins.parent().is_some_and(|config| {
                // Not for a source inside the config folder: what it is in is not state
                (config.starts_with(canon_source) || config.starts_with(raw_source))
                    && event_path.strip_prefix(config).is_ok_and(is_app_state)
            })
    };
    if generated(raw_plugins_dir) || canon_plugins_dir.is_some_and(generated) {
        return true;
    }
    let Ok(rel) = event_path
        .strip_prefix(canon_source)
        .or_else(|_| event_path.strip_prefix(raw_source))
    else {
        return true;
    };
    for comp in rel.components() {
        let Component::Normal(os) = comp else {
            continue;
        };
        let Some(name) = os.to_str() else { continue };
        if matches!(name, "node_modules" | "dist" | ".git" | ".DS_Store")
            || name.ends_with(".tmp")
            || name.ends_with('~')
        {
            return true;
        }
    }
    false
}

/// Strip ANSI escape sequences and control characters, returning the last `max_lines` lines.
pub fn strip_ansi_and_tail_lines(raw: &str, max_lines: usize) -> String {
    if max_lines == 0 {
        return String::new();
    }
    let mut cleaned = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else if c == '\r' {
            if chars.peek() != Some(&'\n') {
                cleaned.push('\n');
            }
        } else if c == '\n' || c == '\t' || !c.is_control() {
            cleaned.push(c);
        }
    }
    let mut lines: Vec<&str> = cleaned.split('\n').collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

#[cfg(unix)]
type EnvCache = Option<(Instant, Vec<(String, String)>)>;

pub struct ShellBuildRunner {
    timeout: Duration,
    #[cfg(unix)]
    env_cache: Mutex<EnvCache>,
    #[cfg(all(unix, test))]
    fixed_env: Option<Vec<(String, String)>>,
}

impl Default for ShellBuildRunner {
    fn default() -> Self {
        Self {
            timeout: BUILD_TIMEOUT,
            #[cfg(unix)]
            env_cache: Mutex::new(None),
            #[cfg(all(unix, test))]
            fixed_env: None,
        }
    }
}

impl ShellBuildRunner {
    #[cfg(all(unix, test))]
    pub fn with_test_config(timeout: Duration, fixed_env: Vec<(String, String)>) -> Self {
        Self {
            timeout,
            env_cache: Mutex::new(None),
            fixed_env: Some(fixed_env),
        }
    }

    #[cfg(unix)]
    fn resolved_env(&self, force_refresh: bool) -> (Vec<(String, String)>, bool) {
        #[cfg(test)]
        if let Some(env) = &self.fixed_env {
            return (env.clone(), false);
        }

        if !force_refresh {
            if let Ok(guard) = self.env_cache.lock() {
                if let Some((at, env)) = guard.as_ref() {
                    if at.elapsed() < ENV_CACHE_TTL {
                        return (env.clone(), true);
                    }
                }
            }
        }

        let probed = probe_login_shell_env();
        let env = probed.unwrap_or_else(|| std::env::vars().collect());
        if let Ok(mut guard) = self.env_cache.lock() {
            *guard = Some((Instant::now(), env.clone()));
        }
        (env, false)
    }

    #[cfg(unix)]
    fn invalidate_cache(&self) {
        if let Ok(mut guard) = self.env_cache.lock() {
            *guard = None;
        }
    }
}

#[cfg(unix)]
fn probe_login_shell_env() -> Option<Vec<(String, String)>> {
    let nonce = crate::runner::random_id();
    let script = format!(
        "printf '\\nAMCR-ENV %s\\0' {nonce}; env -0 2>/dev/null; printf 'AMCR-ENV-END %s\\0\\nAMCR-PATH %s %s\\n' {nonce} {nonce} \"$PATH\""
    );
    let argv = crate::harness::login_argv(script);
    let until = Instant::now() + SHELL_ENV_DEADLINE;
    let ran = match crate::bounded::run(&argv, Some(Path::new("/")), &[], until, 256 * 1024) {
        Ok(ran) => ran,
        Err(crate::bounded::Fault::Timeout { out }) => crate::bounded::Ran {
            success: false,
            out,
        },
        Err(crate::bounded::Fault::NotStarted) => return None,
    };
    parse_probed_env(&ran.out, &nonce)
}

#[cfg(unix)]
fn parse_probed_env(out: &str, nonce: &str) -> Option<Vec<(String, String)>> {
    let start_marker = format!("AMCR-ENV {nonce}\0");
    let end_marker = format!("AMCR-ENV-END {nonce}\0");
    if let Some(start) = out.find(&start_marker) {
        let body = &out[start + start_marker.len()..];
        if let Some(end) = body.find(&end_marker) {
            let block = &body[..end];
            let mut vars = Vec::new();
            for entry in block.split('\0') {
                if let Some((k, v)) = entry.split_once('=') {
                    if !k.is_empty() && !matches!(k, "_" | "SHLVL" | "PWD" | "OLDPWD") {
                        vars.push((k.to_owned(), v.to_owned()));
                    }
                }
            }
            if !vars.is_empty() {
                return Some(vars);
            }
        }
    }

    let path_prefix = format!("AMCR-PATH {nonce} ");
    let path_line = out.lines().find_map(|line| line.strip_prefix(&path_prefix))?;
    let mut vars: Vec<(String, String)> =
        std::env::vars().filter(|(k, _)| k != "PATH").collect();
    vars.push(("PATH".to_owned(), path_line.to_owned()));
    Some(vars)
}

#[cfg(unix)]
fn set_nonblocking(fd: std::os::fd::RawFd) {
    // SAFETY: `fd` is a valid pipe file descriptor owned by the child stdout/stderr handle.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

#[cfg(unix)]
fn drain_nonblocking_fd<R: std::io::Read>(pipe: &mut Option<R>, tail: &mut TailBuffer) {
    let Some(reader) = pipe.as_mut() else { return };
    let mut chunk = [0u8; 4096];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => {
                *pipe = None;
                break;
            }
            Ok(n) => tail.push(&chunk[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                *pipe = None;
                break;
            }
        }
    }
}

#[cfg(unix)]
fn poll_and_drain<R1: std::io::Read + std::os::fd::AsRawFd, R2: std::io::Read + std::os::fd::AsRawFd>(
    stdout: &mut Option<R1>,
    stderr: &mut Option<R2>,
    tail: &mut TailBuffer,
    wait_ms: i32,
) {
    let mut fds = [libc::pollfd {
        fd: -1,
        events: libc::POLLIN,
        revents: 0,
    }; 2];
    let mut count = 0;
    if let Some(out) = stdout.as_ref() {
        fds[count].fd = out.as_raw_fd();
        count += 1;
    }
    if let Some(err) = stderr.as_ref() {
        fds[count].fd = err.as_raw_fd();
        count += 1;
    }
    if count > 0 {
        // SAFETY: `fds[..count]` holds valid open pipe fds for the duration of `poll`.
        unsafe { libc::poll(fds.as_mut_ptr(), count as libc::nfds_t, wait_ms) };
    } else if wait_ms > 0 {
        thread::sleep(Duration::from_millis(wait_ms as u64));
    }
    drain_nonblocking_fd(stdout, tail);
    drain_nonblocking_fd(stderr, tail);
}

/// The build's shell runs nothing before a line comes on its input: `spawn`
/// waits as long as a dead share holds the working folder, and the build may be
/// cancelled and replaced by then. The same shell runs the command: a second
/// one costs as long again as the first (17 ms here, far more under load).
#[cfg(unix)]
const GATED: &str = "read -r _ || exit 1; exec </dev/null; eval \"shift; $1\"";

/// The variables programs find the folder for temporary files by.
fn tmp_env(tmp: Option<&Path>) -> impl Iterator<Item = (&'static str, &Path)> {
    ["TMPDIR", "TMP", "TEMP"].into_iter().filter_map(move |name| Some((name, tmp?)))
}

/// Where a build puts its temporary files, which the build script stages in
/// and npm reads compiled code from, and a trusted one its output as well. Not
/// in the shared temporary folder: a sandboxed agent that cannot write the
/// plugin's source may write there (MCR-243), and what it put there would be
/// approved, by the trust or by the person, whom the question cannot show it.
fn private_build_folder(plugins_dir: &Path) -> std::io::Result<tempfile::TempDir> {
    fs::create_dir_all(plugins_dir)?;
    let mut folder = tempfile::Builder::new();
    folder.prefix(ui_plugins::BUILD_FOLDER);
    #[cfg(unix)]
    let private = <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700);
    #[cfg(unix)]
    folder.permissions(private);
    let own = folder.tempdir_in(plugins_dir)?;
    fs::create_dir(own.path().join("tmp"))?;
    Ok(own)
}

/// Those of a service that was killed. Only one service has the config folder
/// at a time, so none of them is in use at its start.
fn remove_left_build_folders(plugins_dir: &Path) {
    for entry in fs::read_dir(plugins_dir).into_iter().flatten().flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(ui_plugins::BUILD_FOLDER);
        if ours && entry.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(unix)]
fn run_shell_command_once(
    link: &PluginLink,
    plugins_dir: &Path,
    tmp: Option<&Path>,
    env: &[(String, String)],
    timeout: Duration,
    cancel: &BuildCancel,
) -> (Option<i32>, BuildOutcome) {
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let started = Instant::now();
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", GATED, "/bin/sh", &link.build_command])
        .current_dir(&link.build_cwd)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .envs(tmp_env(tmp))
        .env("MCR_PLUGINS_DIR", plugins_dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            return (
                None,
                BuildOutcome {
                    ok: false,
                    error: Some(format!("Failed to start build command: {e}")),
                    output: String::new(),
                    duration_ms: started.elapsed().as_millis() as u64,
                },
            );
        }
    };

    let pid = child.id() as libc::pid_t;
    #[cfg(test)]
    stall::pass(&link.build_cwd, stall::Step::Start);
    cancel.register_pgid(pid);
    let gate = child.stdin.take();
    if cancel.may_run() {
        // An error means that the shell is gone, which the loop below sees
        let _ = gate.map(|mut gate| gate.write_all(b"\n"));
    }

    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    if let Some(out) = stdout.as_ref() {
        set_nonblocking(out.as_raw_fd());
    }
    if let Some(err) = stderr.as_ref() {
        set_nonblocking(err.as_raw_fd());
    }

    let mut tail = TailBuffer::new(MAX_OUTPUT_BYTES);
    let mut timed_out = false;
    let mut cancelled = false;
    let mut status = None;

    loop {
        poll_and_drain(&mut stdout, &mut stderr, &mut tail, 20);

        if cancel.is_cancelled() {
            cancelled = true;
            cancel.terminate_tree();
            cancel.clear_pgid();
            let _ = child.wait();
            break;
        }

        if started.elapsed() >= timeout {
            timed_out = true;
            cancel.terminate_tree();
            let drain_deadline = Instant::now() + Duration::from_millis(50);
            while (stdout.is_some() || stderr.is_some()) && Instant::now() < drain_deadline {
                poll_and_drain(&mut stdout, &mut stderr, &mut tail, 10);
            }
            cancel.clear_pgid();
            let _ = child.wait();
            break;
        }

        if crate::bounded::leader_ended(pid) {
            #[cfg(test)]
            stall::pass(&link.build_cwd, stall::Step::Ended);
            // Kill any backgrounded/orphan descendants that might still hold stdout/stderr open,
            // and only then reap the leader: its zombie keeps the group's id from being reused.
            cancel.terminate_tree();
            cancel.clear_pgid();
            let drain_deadline = Instant::now() + Duration::from_millis(100);
            while (stdout.is_some() || stderr.is_some()) && Instant::now() < drain_deadline {
                poll_and_drain(&mut stdout, &mut stderr, &mut tail, 10);
            }
            status = child.wait().ok();
            break;
        }
    }

    let raw = tail.to_string_lossy();
    let output = strip_ansi_and_tail_lines(&raw, MAX_OUTPUT_LINES);
    let duration_ms = started.elapsed().as_millis() as u64;

    if cancelled {
        return (
            None,
            BuildOutcome {
                ok: false,
                error: Some("Build cancelled".to_string()),
                output,
                duration_ms,
            },
        );
    }

    if timed_out {
        return (
            None,
            BuildOutcome {
                ok: false,
                error: Some(format!("Build timed out after {}s", timeout.as_secs())),
                output,
                duration_ms,
            },
        );
    }

    let code = status.as_ref().and_then(|s| s.code());
    if status.as_ref().is_some_and(|s| s.success()) {
        (
            code,
            BuildOutcome {
                ok: true,
                error: None,
                output,
                duration_ms,
            },
        )
    } else {
        let error = match code {
            Some(c) => format!("Build failed (exit code {c})"),
            None => "Build failed (terminated by signal)".to_string(),
        };
        (
            code,
            BuildOutcome {
                ok: false,
                error: Some(error),
                output,
                duration_ms,
            },
        )
    }
}

#[cfg(any(not(unix), test))]
#[derive(Debug)]
enum ChildWaitResult {
    Exited(std::process::ExitStatus),
    TimedOut,
    Cancelled,
    WaitFailed,
}

#[cfg(any(not(unix), test))]
fn wait_for_child_with_tree_cleanup(
    child: &mut std::process::Child,
    started: Instant,
    timeout: Duration,
    cancel: &BuildCancel,
) -> ChildWaitResult {
    loop {
        if cancel.is_cancelled() {
            cancel.terminate_tree();
            let _ = child.kill();
            let _ = child.wait();
            return ChildWaitResult::Cancelled;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                // Terminate entire job/process tree so orphan descendants holding pipes don't wedge
                // reader threads, without marking the build as cancelled by the caller.
                cancel.terminate_tree();
                return ChildWaitResult::Exited(status);
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    cancel.terminate_tree();
                    let _ = child.kill();
                    let _ = child.wait();
                    return ChildWaitResult::TimedOut;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                cancel.terminate_tree();
                return ChildWaitResult::WaitFailed;
            }
        }
    }
}

#[cfg(not(unix))]
fn run_shell_command_windows(
    link: &PluginLink,
    plugins_dir: &Path,
    tmp: Option<&Path>,
    timeout: Duration,
    cancel: &BuildCancel,
) -> BuildOutcome {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let started = Instant::now();
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/d", "/v:off", "/c", &link.build_command])
        .current_dir(&link.build_cwd)
        .envs(tmp_env(tmp))
        .env("MCR_PLUGINS_DIR", plugins_dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Here there is no gate as on Unix: from now on the build counts as running
    if !cancel.may_run() {
        return BuildOutcome {
            ok: false,
            error: Some("Build cancelled".to_string()),
            output: String::new(),
            duration_ms: 0,
        };
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            return BuildOutcome {
                ok: false,
                error: Some(format!("Failed to start build command: {e}")),
                output: String::new(),
                duration_ms: started.elapsed().as_millis() as u64,
            };
        }
    };

    #[cfg(windows)]
    if let Ok(job) = crate::runner::assign_job(Some(child.id())) {
        cancel.register_job(job);
    }

    let tail = Arc::new(Mutex::new(TailBuffer::new(MAX_OUTPUT_BYTES)));
    let pipe_state = Arc::new((Mutex::new(0usize), Condvar::new()));

    fn spawn_reader<R: Read + Send + 'static>(
        pipe: Option<R>,
        tail: &Arc<Mutex<TailBuffer>>,
        pipe_state: &Arc<(Mutex<usize>, Condvar)>,
    ) {
        let Some(mut pipe) = pipe else { return };
        {
            let mut open = lock_or_recover(&pipe_state.0);
            *open += 1;
        }
        let tail = Arc::clone(tail);
        let pipe_state = Arc::clone(pipe_state);
        thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        lock_or_recover(&tail).push(&chunk[..n]);
                    }
                }
            }
            let mut open = lock_or_recover(&pipe_state.0);
            *open = open.saturating_sub(1);
            pipe_state.1.notify_all();
        });
    }

    spawn_reader(child.stdout.take(), &tail, &pipe_state);
    spawn_reader(child.stderr.take(), &tail, &pipe_state);

    let (status, timed_out, cancelled) =
        match wait_for_child_with_tree_cleanup(&mut child, started, timeout, cancel) {
            ChildWaitResult::Exited(status) => (Some(status), false, false),
            ChildWaitResult::TimedOut => (None, true, false),
            ChildWaitResult::Cancelled => (None, false, true),
            ChildWaitResult::WaitFailed => (None, false, false),
        };

    // Bounded wait for pipe readers after killing process tree (never block forever).
    let drain_deadline = Instant::now() + Duration::from_millis(200);
    let mut open = lock_or_recover(&pipe_state.0);
    while *open > 0 {
        let left = drain_deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let (g, _) = match pipe_state.1.wait_timeout(open, left) {
            Ok(res) => res,
            Err(p) => p.into_inner(),
        };
        open = g;
    }
    drop(open);

    #[cfg(windows)]
    cancel.clear_job();

    let raw = lock_or_recover(&tail).to_string_lossy();
    let output = strip_ansi_and_tail_lines(&raw, MAX_OUTPUT_LINES);
    let duration_ms = started.elapsed().as_millis() as u64;

    if cancelled {
        BuildOutcome {
            ok: false,
            error: Some("Build cancelled".to_string()),
            output,
            duration_ms,
        }
    } else if timed_out {
        BuildOutcome {
            ok: false,
            error: Some(format!("Build timed out after {}s", timeout.as_secs())),
            output,
            duration_ms,
        }
    } else if status.as_ref().is_some_and(|s| s.success()) {
        BuildOutcome {
            ok: true,
            error: None,
            output,
            duration_ms,
        }
    } else {
        let code = status.as_ref().and_then(|s| s.code());
        let error = match code {
            Some(c) => format!("Build failed (exit code {c})"),
            None => "Build failed".to_string(),
        };
        BuildOutcome {
            ok: false,
            error: Some(error),
            output,
            duration_ms,
        }
    }
}

impl BuildRunner for ShellBuildRunner {
    fn run(&self, link: &PluginLink, plugins_dir: &Path, tmp: Option<&Path>, cancel: &BuildCancel) -> BuildOutcome {
        if cancel.is_cancelled() {
            return BuildOutcome {
                ok: false,
                error: Some("Build cancelled".to_string()),
                output: String::new(),
                duration_ms: 0,
            };
        }
        cancel.prepare();
        #[cfg(test)]
        stall::pass(&link.build_cwd, stall::Step::Build);
        if !Path::new(&link.source_dir).is_dir() {
            return BuildOutcome {
                ok: false,
                error: Some(format!("Source folder not found: {}", link.source_dir)),
                output: String::new(),
                duration_ms: 0,
            };
        }
        if !Path::new(&link.build_cwd).is_dir() {
            return BuildOutcome {
                ok: false,
                error: Some(format!("Working folder not found: {}", link.build_cwd)),
                output: String::new(),
                duration_ms: 0,
            };
        }
        if let Err(e) = fs::create_dir_all(plugins_dir) {
            return BuildOutcome {
                ok: false,
                error: Some(format!("Cannot create plugins folder: {e}")),
                output: String::new(),
                duration_ms: 0,
            };
        }

        #[cfg(unix)]
        {
            let (env, from_cache) = self.resolved_env(false);
            let (code, outcome) =
                run_shell_command_once(link, plugins_dir, tmp, &env, self.timeout, cancel);
            if !cancel.is_cancelled() && !outcome.ok && code == Some(127) && from_cache {
                self.invalidate_cache();
                cancel.prepare();
                let (fresh_env, _) = self.resolved_env(true);
                return run_shell_command_once(link, plugins_dir, tmp, &fresh_env, self.timeout, cancel)
                    .1;
            }
            outcome
        }
        #[cfg(not(unix))]
        {
            run_shell_command_windows(link, plugins_dir, tmp, self.timeout, cancel)
        }
    }
}

struct PluginRuntime {
    link: PluginLink,
    /// When the link was made or last edited.
    since: Instant,
    /// Whether a check of the source folder that began after `since` has
    /// finished. Until then nothing is known of it and no build starts.
    checked: bool,
    missing: bool,
    building: bool,
    queued: bool,
    /// The last build that ended failed. Not read from `status`: an error of
    /// the folder may have replaced the build's.
    failed: bool,
    generation: u64,
    status: LinkBuildStatus,
    /// The source folder as the last build found it, or as it was first seen.
    /// `None`: not looked at yet.
    base: Option<SourcePrint>,
    /// An event named the folder or a file in it since `base`.
    edited: bool,
    /// A build ended, and what it left in the folder is not looked at yet.
    settling: bool,
    /// What a walk that began before this found is out of date.
    looked_from: Instant,
    /// How many builds in a row the folder changed during.
    changed_builds: u32,
    /// When to build what changed during the last one, if not at once.
    rebuild_at: Option<Instant>,
}

impl PluginRuntime {
    /// Queue a build if the source folder is not as the last build found it.
    /// Returns whether it is not, but still changes: `rested` is false.
    fn look(&mut self, print: &SourcePrint, rested: bool) -> bool {
        let due = match (&self.base, print) {
            (Some(Some(base)), Some(now)) => {
                // After a build by content: one that writes the same again is
                // no reason for the next
                now.differs(base, self.settling) || (self.edited && !self.settling && base.folder != now.folder)
            }
            // Nothing to compare: the event is all there is
            _ => self.edited,
        };
        if due && !rested {
            return true;
        }
        // Where only events count, one soon after a build can be a late one of it
        let ended = self.status.last_build_at.map(|at| crate::runner::now_ms().saturating_sub(at));
        let late = print.is_none() && ended.is_some_and(|ms| u128::from(ms) < FIRST_WAIT.as_millis());
        let mut wait = None;
        if due && late && self.rebuild_at.is_some() {
            // The build that waits has it too
            self.edited = false;
            self.settling = false;
            return false;
        } else if due && (self.settling || late) {
            // Saved during the build, or written by it: that cannot be told,
            // so the next build comes in any case, but later and later
            self.changed_builds = self.changed_builds.saturating_add(1);
            wait = rebuild_wait(self.changed_builds);
        } else if due {
            // No build ran, so this is a save: built at once, and what is
            // saved during that build waits the shortest time
            self.changed_builds = self.changed_builds.min(BUILDS_IN_A_ROW - 1);
        } else if self.settling && print.is_some() {
            self.changed_builds = 0;
        }
        if due && wait.is_none() {
            self.queued = true;
            self.status.state = BuildState::Building;
        } else {
            if let Some(wait) = wait {
                self.rebuild_at = Some(Instant::now() + wait);
            }
            // While a build waits, what differs from here is a new edit
            if self.base.is_none() || self.settling || self.edited {
                self.base = Some(print.clone());
            }
        }
        self.settling = false;
        self.edited = false;
        false
    }
}

/// How long the next build waits after so many in a row during which the
/// folder changed.
fn rebuild_wait(changed_builds: u32) -> Option<Duration> {
    let over = changed_builds.checked_sub(BUILDS_IN_A_ROW)?;
    Some((FIRST_WAIT * 2u32.pow(over.min(8))).min(LAST_WAIT))
}

/// A file of a source folder. Links are not followed: a link is its target's path.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FileMark {
    size: u64,
    modified: Option<SystemTime>,
    /// A hash; `None` past `MAX_SOURCE_BYTES` or when it cannot be read.
    content: Option<u64>,
}

/// What a walk of a source folder found: every file but those that
/// `should_ignore_event_path` names. An empty folder counts for nothing.
#[derive(Debug, PartialEq, Eq)]
struct SourceTree {
    /// Another folder in its place is an edit when an event says so too: a
    /// share may give its folders new numbers.
    folder: Option<(u64, u64)>,
    files: BTreeMap<PathBuf, FileMark>,
}

/// `None`: more than `MAX_SOURCE_FILES`, or not readable.
type SourcePrint = Option<Arc<SourceTree>>;

impl SourceTree {
    /// Whether a file is new, gone or changed since `before`; one written again
    /// with the same content counts only unless `by_content`.
    fn differs(&self, before: &Self, by_content: bool) -> bool {
        let same = |a: &FileMark, b: &FileMark| {
            let content = a.content.zip(b.content).map(|(a, b)| a == b);
            let times = a.size == b.size && a.modified == b.modified;
            if by_content { content.unwrap_or(times) } else { times && content.unwrap_or(true) }
        };
        self.files.len() != before.files.len()
            || self.files.iter().any(|(f, now)| !before.files.get(f).is_some_and(|b| same(now, b)))
    }
}

/// Look through a source folder, with `contents` also into its files. May never
/// return, as everything that touches it.
fn walk_source(source: &str, plugins_dir: &Path, contents: bool) -> SourcePrint {
    #[cfg(test)]
    stall::pass(source, stall::Step::Walk);
    let raw = Path::new(source);
    let root = canonicalize_best_effort(raw);
    let canon_plugins = canonicalize_best_effort(plugins_dir);
    let mut files = BTreeMap::new();
    let mut bytes_left = MAX_SOURCE_BYTES;
    let mut folders = vec![root.clone()];
    while let Some(folder) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(_) if folder == root => return None,
            // Gone meanwhile, or closed to us: a build cannot read it either
            Err(_) => continue,
        };
        for path in entries.flatten().map(|e| e.path()) {
            if should_ignore_event_path(&root, raw, Some(&canon_plugins), plugins_dir, &path) {
                continue;
            }
            // Not what the folder says of its entry: on Windows that can be old
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if meta.is_dir() {
                folders.push(path);
            } else if let Ok(name) = path.strip_prefix(&root) {
                let content = contents.then(|| content_hash(&path, &meta, &mut bytes_left)).flatten();
                files.insert(name.to_path_buf(), FileMark { size: meta.len(), modified: meta.modified().ok(), content });
            }
            if files.len() + folders.len() > MAX_SOURCE_FILES {
                return None;
            }
        }
    }
    #[cfg(unix)]
    let folder = dir_identity(&root);
    #[cfg(not(unix))]
    let folder = None;
    Some(Arc::new(SourceTree { folder, files }))
}

fn content_hash(path: &Path, meta: &fs::Metadata, bytes_left: &mut u64) -> Option<u64> {
    use std::hash::Hasher;
    use std::io::Read;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    if meta.is_symlink() {
        hasher.write(fs::read_link(path).ok()?.as_os_str().as_encoded_bytes());
        return Some(hasher.finish());
    }
    if meta.len() > *bytes_left {
        return None;
    }
    let mut bytes = Vec::new();
    crate::transcript_stats::open_regular(path).ok()?.take(*bytes_left).read_to_end(&mut bytes).ok()?;
    *bytes_left -= bytes.len() as u64;
    hasher.write(&bytes);
    Some(hasher.finish())
}

/// What a check of a source folder found.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceFacts {
    exists: bool,
    canon: PathBuf,
    #[cfg(unix)]
    id: Option<(u64, u64)>,
}

/// A linked source folder, as its last finished check left it.
#[derive(Default)]
struct SourceWatch {
    /// Never drop it with the state locked: that joins notify's thread, which
    /// may be waiting for the lock in our event callback.
    watcher: Option<RecommendedWatcher>,
    /// What `watcher` was registered for. `None`: the next check registers.
    watched: Option<SourceFacts>,
    /// The registration failed; the next save tries it again.
    failed: bool,
    /// When the last finished check began.
    checked_from: Option<Instant>,
    /// When to walk the folder: something was seen to change in it, and is
    /// given `debounce` to come to rest. Until a walk that began later ended.
    look_at: Option<Instant>,
    /// When to walk it though nothing was seen.
    walk_at: Option<Instant>,
}

/// A check or a walk in flight. It outlives an unlink, so a folder that hangs holds one
/// thread however often it is linked again.
struct SourceCheck {
    started: Instant,
    /// Asked for once more meanwhile.
    again: bool,
}

/// A new watcher for a source folder, or why there is none.
struct Registration {
    watcher: Option<RecommendedWatcher>,
    start_error: Option<String>,
    watch_error: Option<String>,
    /// The folder was not there any more, though its check had found it.
    gone: bool,
}

#[derive(Default)]
struct ManagerState {
    entries: BTreeMap<String, PluginRuntime>,
    /// By `source_dir`, for the linked folders only.
    sources: BTreeMap<String, SourceWatch>,
    /// By `source_dir`.
    checks: BTreeMap<String, SourceCheck>,
    /// By `source_dir`: the walks in flight. Not part of a check, which must
    /// answer in `SOURCE_WAIT`: a large folder takes longer.
    walks: BTreeMap<String, SourceCheck>,
    /// By `source_dir`: when the registration of a watcher in flight began. On
    /// a thread of its own, so that a slow one does not hold up the checks.
    registering: BTreeMap<String, Instant>,
    active_builds: BTreeMap<String, Arc<BuildCancel>>,
    next_generation: u64,
    load_error: Option<String>,
    watcher_error: Option<String>,
    needs_resync: bool,
    stopped: bool,
    /// `WATCH_WAIT`, except in a test
    watch_wait: Duration,
}

impl ManagerState {
    /// Let go of cancelled builds that will never run: their threads may hang
    /// in a folder that does not answer, and must not hold up the next build.
    fn forget_unstarted(&mut self) {
        self.active_builds.retain(|_, cancel| !cancel.never_runs());
        for (id, rt) in &mut self.entries {
            rt.building &= self.active_builds.contains_key(id);
        }
    }

    fn linked_sources(&self) -> BTreeSet<String> {
        self.entries.values().map(|rt| rt.link.source_dir.clone()).collect()
    }

    /// The folder has not answered the check in flight in time.
    fn is_late(&self, source: &str) -> bool {
        self.checks.get(source).is_some_and(|c| c.started.elapsed() >= SOURCE_WAIT)
    }

    /// The folder answered, but its watcher is still not registered, or a walk
    /// of it does not end.
    fn is_unwatched(&self, source: &str) -> bool {
        let walk = self.walks.get(source).map(|walk| &walk.started);
        self.registering.get(source).into_iter().chain(walk).any(|since| since.elapsed() >= self.watch_wait)
    }

    /// The folder is there, or not checked yet, and nobody watches it so far.
    fn is_watch_pending(&self, rt: &PluginRuntime) -> bool {
        let source = &rt.link.source_dir;
        let watched = self.sources.get(source).is_some_and(|s| s.failed || s.watcher.is_some());
        !rt.missing && (!watched || self.registering.contains_key(source))
    }

    /// Until when to wait for a check of `source` that began at `asked` or
    /// later; `None` when it is there, is late, or will not come.
    fn check_due(&self, source: &str, asked: Instant) -> Option<Instant> {
        let check = self.checks.get(source)?;
        if self.sources.get(source)?.checked_from.is_some_and(|from| from >= asked) {
            return None;
        }
        let due = check.started + SOURCE_WAIT;
        (due > Instant::now()).then_some(due)
    }
}

type SharedState = Arc<(Mutex<ManagerState>, Condvar)>;

/// Long-lived manager owned by the `--harness` service: watches linked source
/// folders, debounces edits, serializes builds per plugin with one queued
/// follow-up, and serves status snapshots to the app.
pub struct PluginLinkManager {
    dir: PathBuf,
    #[cfg(test)]
    debounce: Duration,
    save_lock: Mutex<()>,
    state: SharedState,
    checker: SourceChecker,
    dispatcher: Mutex<Option<JoinHandle<()>>>,
}

impl PluginLinkManager {
    pub fn open(dir: &Path) -> Arc<Self> {
        Self::open_with_runner(dir, DEFAULT_DEBOUNCE, Arc::new(ShellBuildRunner::default()))
    }

    pub fn open_with_runner(
        dir: &Path,
        debounce: Duration,
        runner: Arc<dyn BuildRunner>,
    ) -> Arc<Self> {
        remove_left_build_folders(&plugins_dir(dir));
        let mut initial = ManagerState { watch_wait: WATCH_WAIT, ..Default::default() };
        match PluginLinksFile::read(dir) {
            Ok(file) => {
                // Edited by hand, or by a build that knows of no trust
                if ui_plugins::trusted_links(dir).iter().any(|link| !file.links.contains(link)) {
                    let ended = ui_plugins::lock_approvals(dir).and_then(|lock| ui_plugins::keep_trust_of(dir, &lock, &file.links));
                    if let Err(err) = ended {
                        eprintln!("plugin_links: {err}");
                    }
                }
                for link in file.links {
                    initial.next_generation += 1;
                    let runtime = new_runtime(link, initial.next_generation);
                    initial.entries.insert(runtime.link.id.clone(), runtime);
                }
            }
            Err(Unreadable::Invalid(err)) => {
                initial.load_error = Some(err);
            }
            Err(Unreadable::Io(err)) => {
                eprintln!("plugin_links: {err}");
            }
        }

        let state: SharedState = Arc::new((Mutex::new(initial), Condvar::new()));
        let checker = SourceChecker {
            state: Arc::clone(&state),
            dir: dir.to_path_buf(),
            plugins_dir: plugins_dir(dir),
            debounce,
        };
        // The folders are checked and watched in the background: the service
        // must come up also when a share with a linked source does not answer.
        checker.request(&mut lock_or_recover(&state.0));
        let dispatcher = spawn_dispatcher(checker.clone(), runner);
        Arc::new(Self {
            dir: dir.to_path_buf(),
            #[cfg(test)]
            debounce,
            save_lock: Mutex::new(()),
            state,
            checker,
            dispatcher: Mutex::new(Some(dispatcher)),
        })
    }

    pub fn has_links(&self) -> bool {
        let (lock, _) = &*self.state;
        let state = lock_or_recover(lock);
        !state.entries.is_empty()
    }

    #[cfg(test)]
    pub fn has_watcher(&self) -> bool {
        let state = lock_or_recover(&self.state.0);
        state.sources.values().any(|s| s.watcher.is_some())
    }

    pub fn snapshot(&self) -> Result<PluginLinksSnapshot, String> {
        self.file_readable()?;
        self.refresh_sources();
        Ok(self.last_known())
    }

    /// The links without asking their folders anew: for a caller that must not wait.
    pub fn last_known(&self) -> PluginLinksSnapshot {
        let trusted = ui_plugins::trusted_links(&self.dir);
        snapshot_from(&lock_or_recover(&self.state.0), &trusted)
    }

    fn file_readable(&self) -> Result<(), String> {
        match PluginLinksFile::read(&self.dir) {
            Err(Unreadable::Io(err)) => Err(err),
            _ => Ok(()),
        }
    }

    /// Check every linked source folder anew, and wait for the answers; for a
    /// folder that does not answer, only until its check is late.
    fn refresh_sources(&self) {
        let (lock, cvar) = &*self.state;
        let mut state = lock_or_recover(lock);
        let asked = Instant::now();
        let sources = state.linked_sources();
        self.checker.request(&mut state);
        while let Some(due) = sources.iter().filter_map(|s| state.check_due(s, asked)).min() {
            let left = due.saturating_duration_since(Instant::now());
            state = match cvar.wait_timeout(state, left) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
        }
    }

    pub fn save_links(
        &self,
        links: Vec<PluginLink>,
        rebuild_id: Option<&str>,
    ) -> Result<PluginLinksSnapshot, String> {
        let save_guard = lock_or_recover(&self.save_lock);
        let file = PluginLinksFile { links };
        file.validate()?;
        {
            // The trust of a link that changes or goes ends first, or nothing is saved
            let lock = ui_plugins::lock_approvals(&self.dir)?;
            ui_plugins::keep_trust_of(&self.dir, &lock, &file.links)?;
            file.save(&self.dir)?;
        }

        let mut to_cancel: Vec<Arc<BuildCancel>> = Vec::new();
        let mut retired: Vec<SourceWatch> = Vec::new();
        let triggered = {
            let (lock, cvar) = &*self.state;
            let mut state = lock_or_recover(lock);
            state.load_error = None;
            state.watcher_error = None;
            let mut next_entries = BTreeMap::new();

            for link in file.links {
                let id = link.id.clone();
                if let Some(mut existing) = state.entries.remove(&id) {
                    if existing.link == link {
                        next_entries.insert(id, existing);
                    } else {
                        state.next_generation += 1;
                        if existing.link.source_dir != link.source_dir {
                            existing.base = None;
                            existing.edited = false;
                            existing.rebuild_at = None;
                        }
                        existing.settling = false;
                        existing.changed_builds = 0;
                        existing.link = link;
                        existing.since = Instant::now();
                        existing.looked_from = existing.since;
                        existing.checked = false;
                        existing.missing = false;
                        existing.generation = state.next_generation;
                        existing.queued = false;
                        existing.failed = false;
                        // Keep `building` true if an old worker is still unwinding; cancel it now.
                        let still_building = if let Some(cancel) = state.active_builds.get(&id) {
                            to_cancel.push(Arc::clone(cancel));
                            true
                        } else {
                            false
                        };
                        existing.building = still_building;
                        existing.status = LinkBuildStatus::default();
                        next_entries.insert(id, existing);
                    }
                } else {
                    state.next_generation += 1;
                    let runtime = new_runtime(link, state.next_generation);
                    next_entries.insert(id, runtime);
                }
            }

            // Remaining entries in `state.entries` were unlinked: cancel any in-flight build.
            for removed_id in state.entries.keys() {
                if let Some(cancel) = state.active_builds.get(removed_id) {
                    to_cancel.push(Arc::clone(cancel));
                }
            }

            state.entries = next_entries;

            let linked = state.linked_sources();
            let (kept, gone) = std::mem::take(&mut state.sources)
                .into_iter()
                .partition(|(source, _)| linked.contains(source));
            state.sources = kept;
            let gone: BTreeMap<String, SourceWatch> = gone;
            retired.extend(gone.into_values());
            for source in state.sources.values_mut().filter(|s| s.failed) {
                source.failed = false;
                source.watched = None;
            }

            let triggered = rebuild_id.map_or(Ok(()), |id| trigger_rebuild_locked(&mut state, id));
            self.checker.request(&mut state);
            cvar.notify_all();
            triggered
        };

        for cancel in to_cancel {
            cancel.cancel();
        }
        // The dispatcher may have looked before the cancels
        self.state.1.notify_all();
        drop(retired);
        // A folder that does not answer must not hold up the next save, which
        // may be the one that unlinks it.
        drop(save_guard);
        triggered?;
        self.snapshot()
    }

    pub fn rebuild(&self, id: &str) -> Result<PluginLinksSnapshot, String> {
        if !is_valid_plugin_id(id) {
            return Err(format!("Invalid plugin id {id:?}"));
        }
        self.refresh_sources();
        let trusted = ui_plugins::trusted_links(&self.dir);
        let snapshot = {
            let (lock, cvar) = &*self.state;
            let mut state = lock_or_recover(lock);
            trigger_rebuild_locked(&mut state, id)?;
            cvar.notify_all();
            snapshot_from(&state, &trusted)
        };
        self.file_readable()?;
        Ok(snapshot)
    }

    #[cfg(test)]
    pub fn notify_change(&self, id: &str) {
        let (lock, cvar) = &*self.state;
        let mut state = lock_or_recover(lock);
        if state.stopped {
            return;
        }
        let state = &mut *state;
        if let Some(rt) = state.entries.get_mut(id) {
            // With nothing to compare with, it is an edit
            rt.base = None;
            rt.edited = true;
            state.sources.entry(rt.link.source_dir.clone()).or_default().look_at = Some(Instant::now() + self.debounce);
            cvar.notify_all();
        }
    }
}

/// Only threads of their own touch a source folder: per folder one for its
/// check, one for the registration of its watcher and one for its walk, and per
/// build one, which walks it too and starts the command. A call on a
/// disconnected share may never return, so nothing waits for these threads
/// without a limit, and none holds the state while it touches a folder.
#[derive(Clone)]
struct SourceChecker {
    state: SharedState,
    /// The config folder
    dir: PathBuf,
    plugins_dir: PathBuf,
    debounce: Duration,
}

impl SourceChecker {
    /// Run a build, its temporary files in a folder of its own. A trusted
    /// link's output goes there first too, so that what is approved is what
    /// this build wrote and nothing else.
    fn build(&self, runner: &dyn BuildRunner, link: &PluginLink, cancel: &BuildCancel) -> BuildOutcome {
        let failed = |error: String| BuildOutcome { ok: false, error: Some(error), output: String::new(), duration_ms: 0 };
        let own = match private_build_folder(&self.plugins_dir) {
            Ok(own) => own,
            Err(e) => return failed(format!("Cannot make a folder for the build: {e}")),
        };
        let (built, tmp) = (own.path().join("plugins"), own.path().join("tmp"));
        if !ui_plugins::trusted_links(&self.dir).contains(link) {
            return runner.run(link, &self.plugins_dir, Some(&tmp), cancel);
        }
        let outcome = runner.run(link, &built, Some(&tmp), cancel);
        if !outcome.ok || cancel.is_cancelled() {
            return outcome;
        }
        match ui_plugins::publish_trusted(&self.dir, link, &built) {
            Ok(()) => outcome,
            Err(error) => BuildOutcome { ok: false, error: Some(error), ..outcome },
        }
    }

    /// Have every linked source folder checked; does not wait. A folder whose
    /// check is in flight is checked once more after it.
    fn request(&self, state: &mut ManagerState) {
        if state.stopped {
            return;
        }
        for source in state.linked_sources() {
            self.request_source(state, source);
        }
    }

    fn request_source(&self, state: &mut ManagerState, source: String) {
        state.sources.entry(source.clone()).or_default();
        if let Some(check) = state.checks.get_mut(&source) {
            check.again = true;
            return;
        }
        let (checker, name) = (self.clone(), source.clone());
        if spawn_on_source(state, move || checker.run(&name)) {
            state.checks.insert(source, SourceCheck { started: Instant::now(), again: false });
        }
    }

    fn run(&self, source: &str) {
        while self.publish_facts(source, check_source(source)) {}
    }

    /// Have a source folder compared with what its last build started from;
    /// does not wait. One walk of a folder at a time, and one more after it.
    /// Without `contents` it only finds whether a walk with them is due.
    fn request_walk(&self, state: &mut ManagerState, source: &str, contents: bool) {
        if state.stopped {
            return;
        }
        if let Some(walk) = state.walks.get_mut(source) {
            walk.again = true;
            return;
        }
        let (checker, name) = (self.clone(), source.to_owned());
        if spawn_on_source(state, move || {
            let mut contents = contents;
            while checker.walk(&name, contents) {
                contents = true;
            }
        }) {
            state.walks.insert(source.to_owned(), SourceCheck { started: Instant::now(), again: false });
        } else if let Some(current) = state.sources.get_mut(source) {
            // The dispatcher asks again
            current.look_at.get_or_insert_with(Instant::now);
        }
    }

    /// Returns whether to walk once more.
    fn walk(&self, source: &str, contents: bool) -> bool {
        self.look(source, contents);
        let mut state = lock_or_recover(&self.state.0);
        let stopped = state.stopped;
        let again = state.walks.get_mut(source).is_some_and(|walk| {
            walk.started = Instant::now();
            std::mem::replace(&mut walk.again, false) && !stopped
        });
        if !again {
            state.walks.remove(source);
        }
        self.state.1.notify_all();
        again
    }

    fn look(&self, source: &str, contents: bool) {
        let started = Instant::now();
        let print = walk_source(source, &self.plugins_dir, contents);
        let (lock, cvar) = &*self.state;
        let mut guard = lock_or_recover(lock);
        let state = &mut *guard;
        let Some(current) = state.sources.get_mut(source) else { return };
        let next = WALK_INTERVAL.max(started.elapsed() * WALK_REST);
        current.walk_at = Some(Instant::now() + next);
        let rested = contents && current.look_at.is_some_and(|at| at <= started);
        let mut look_again = false;
        for (id, rt) in state.entries.iter_mut().filter(|(_, rt)| rt.link.source_dir == source) {
            // A build in progress may be writing there: its end asks for a walk
            let busy = rt.queued || rt.building || state.active_builds.contains_key(id);
            if busy || rt.missing || !rt.checked {
                continue;
            }
            if started < rt.looked_from {
                look_again = true;
                continue;
            }
            if !contents {
                look_again |= matches!((&rt.base, &print), (Some(Some(base)), Some(now)) if now.differs(base, false));
                continue;
            }
            rt.looked_from = started;
            look_again |= rt.look(&print, rested);
        }
        if rested {
            current.look_at = None;
        }
        if look_again && current.look_at.is_none() {
            current.look_at = Some(Instant::now() + self.debounce);
        }
        cvar.notify_all();
    }

    /// Apply what a check found to the links that have this source folder now:
    /// they may have been edited or unlinked since it began. Returns whether
    /// to check once more.
    fn publish_facts(&self, source: &str, facts: SourceFacts) -> bool {
        let (lock, cvar) = &*self.state;
        let mut guard = lock_or_recover(lock);
        let state = &mut *guard;
        let again = match (state.checks.get_mut(source), state.sources.get_mut(source)) {
            (Some(check), Some(current)) if !state.stopped => {
                current.checked_from = Some(check.started);
                let mut unseen = false;
                // Not where only events count
                let mut comparable = false;
                for (id, rt) in state.entries.iter_mut().filter(|(_, rt)| rt.link.source_dir == source) {
                    // Older than the link: a folder made just before "Link &
                    // build" would be called missing, and the build dropped.
                    // `request` asked for one more check when it was linked.
                    if !rt.checked && check.started < rt.since {
                        continue;
                    }
                    let active = state.active_builds.get(id);
                    rt.checked = true;
                    if !facts.exists {
                        if !rt.missing {
                            rt.missing = true;
                            // What was queued, was about to run or failed, maybe as
                            // the folder went, is not built: due when it is back,
                            // even unchanged
                            if rt.queued || rt.status.state == BuildState::Building || rt.failed {
                                rt.base = None;
                                rt.edited = true;
                            }
                            rt.queued = false;
                            // Before the state is let go of: who finds the folder
                            // gone, or back, finds the build cancelled too
                            if let Some(active) = active {
                                active.cancel();
                            }
                            rt.status.state = BuildState::Error;
                            rt.status.error = Some(not_found(source));
                        } else if rt.status.state == BuildState::Building && active.is_none() {
                            rt.queued = false;
                            rt.status.state = BuildState::Error;
                            rt.status.error = Some(not_found(source));
                        }
                    } else {
                        unseen |= rt.base.is_none();
                        comparable |= matches!(rt.base, Some(Some(_)));
                        if std::mem::replace(&mut rt.missing, false) {
                            clear_source_error(&mut rt.status);
                            // It may come back as another
                            unseen = true;
                        }
                    }
                }
                let again = std::mem::replace(&mut check.again, false);
                if again {
                    check.started = Instant::now();
                }
                // A registration in flight asks for a check when it ends
                if current.watched.as_ref() != Some(&facts) && !state.registering.contains_key(source) {
                    let (checker, name) = (self.clone(), source.to_owned());
                    if spawn_on_source(state, move || {
                        // Before anything is watched: what changes from
                        // here on differs from it, with or without an event
                        if facts.exists {
                            checker.look(&name, true);
                        }
                        let registration = checker.register(&name, &facts);
                        #[cfg(test)]
                        stall::pass(&name, stall::Step::Watched);
                        checker.publish_watch(&name, facts, registration);
                    }) {
                        state.registering.insert(source.to_owned(), Instant::now());
                    }
                } else if !state.registering.contains_key(source) {
                    let overdue = comparable && current.walk_at.is_some_and(|at| at <= Instant::now());
                    if unseen || (overdue && !state.walks.contains_key(source)) {
                        self.request_walk(state, source, unseen);
                    }
                }
                again
            }
            _ => false,
        };
        if !again {
            state.checks.remove(source);
        }
        cvar.notify_all();
        again
    }

    /// Keep a new watcher, or say why there is none.
    fn publish_watch(&self, source: &str, facts: SourceFacts, new: Registration) {
        // Dropped only after the lock is released
        let _retired;
        let (lock, cvar) = &*self.state;
        let mut guard = lock_or_recover(lock);
        let state = &mut *guard;
        state.registering.remove(source);
        match state.sources.get_mut(source) {
            Some(current) if !state.stopped => {
                _retired = std::mem::replace(&mut current.watcher, new.watcher);
                // It went between its check and this: the check below registers anew
                current.watched = (!new.gone).then_some(facts);
                current.failed = new.start_error.is_some() || new.watch_error.is_some();
                // A folder that went meanwhile cannot be watched either: a check
                // has said so already, and says when it is back
                let there = |rt: &&mut PluginRuntime| rt.link.source_dir == source && !rt.missing;
                for rt in state.entries.values_mut().filter(there) {
                    if let Some(err) = &new.watch_error {
                        rt.status.state = BuildState::Error;
                        rt.status.error = Some(err.clone());
                    } else if !current.failed {
                        clear_source_error(&mut rt.status);
                    }
                }
                if new.start_error.is_some() {
                    state.watcher_error = new.start_error;
                }
                // The folder may have changed since the check this came from,
                // and its files before the watcher was there
                self.request_source(state, source.to_owned());
                self.request_walk(state, source, true);
            }
            _ => _retired = new.watcher,
        }
        cvar.notify_all();
    }

    /// Watch a source folder and its parent, or the nearest folder above it
    /// while it is missing.
    fn register(&self, source: &str, facts: &SourceFacts) -> Registration {
        #[cfg(test)]
        stall::pass(source, stall::Step::Watch);
        let raw_src = PathBuf::from(source);
        let canon_src = facts.canon.clone();
        let (target, mode, parent) = if facts.exists {
            let target = if canon_src.is_dir() { &canon_src } else { &raw_src };
            let parent = target.parent().filter(|p| p.is_dir()).map(Path::to_path_buf);
            (target.clone(), RecursiveMode::Recursive, parent)
        } else {
            let ancestor = nearest_existing_dir(&canon_src)
                .or_else(|| nearest_existing_dir(&raw_src))
                .unwrap_or_else(|| PathBuf::from("/"));
            (ancestor, RecursiveMode::NonRecursive, None)
        };

        let events = SourceEvents {
            name: source.to_owned(),
            raw_src,
            canon_src,
            raw_plugins_dir: self.plugins_dir.clone(),
            canon_plugins_dir: canonicalize_best_effort(&self.plugins_dir),
            debounce: self.debounce,
        };
        // Weak: the state holds the watcher, which holds this callback
        let state_ref = Arc::downgrade(&self.state);
        let watcher = RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                if let Some(shared) = state_ref.upgrade() {
                    events.handle(&shared, res);
                }
            },
            NotifyConfig::default(),
        );
        let mut watcher = match watcher {
            Ok(w) => w,
            Err(err) => {
                return Registration {
                    watcher: None,
                    start_error: Some(format!("Cannot start plugin source watcher: {err}")),
                    watch_error: None,
                    gone: false,
                }
            }
        };
        let mut error = watcher.watch(&target, mode).err();
        #[cfg(test)]
        if error.is_some() {
            stall::pass(source, stall::Step::Refused);
        }
        // Not there though a check found it: checked anew, or back by now
        let gone = facts.exists && error.is_some() && !target.is_dir();
        if error.is_some() && !gone {
            error = watcher.watch(&target, mode).err();
        }
        let watch_error = error.filter(|_| !gone).map(|err| format!("Cannot watch source folder {source}: {err}"));
        if let Some(parent) = parent {
            let _ = watcher.watch(&parent, RecursiveMode::NonRecursive);
        }
        Registration { watcher: Some(watcher), start_error: None, watch_error, gone }
    }
}

/// What the watcher of one source folder does with an event.
struct SourceEvents {
    name: String,
    raw_src: PathBuf,
    canon_src: PathBuf,
    raw_plugins_dir: PathBuf,
    canon_plugins_dir: PathBuf,
    debounce: Duration,
}

impl SourceEvents {
    fn handle(&self, shared: &SharedState, res: notify::Result<Event>) {
        let (lock, cvar) = &**shared;
        let event = match res {
            Ok(event) => event,
            Err(err) => {
                let mut state = lock_or_recover(lock);
                if !state.stopped {
                    state.watcher_error = Some(format!("Watcher error: {err}"));
                    state.needs_resync = true;
                    if let Some(current) = state.sources.get_mut(&self.name) {
                        current.failed = true;
                    }
                    cvar.notify_all();
                }
                return;
            }
        };
        let relevant = match event.kind {
            EventKind::Create(_) | EventKind::Remove(_) => true,
            EventKind::Modify(ModifyKind::Metadata(_)) => false,
            EventKind::Modify(_) => true,
            // Events were dropped
            _ => event.need_rescan(),
        };
        if !relevant {
            return;
        }
        let needs_resync = event
            .paths
            .iter()
            .any(|p| self.raw_src.starts_with(p) || self.canon_src.starts_with(p));
        let edited = event.need_rescan()
            || event.paths.iter().any(|p| {
                !should_ignore_event_path(
                    &self.canon_src,
                    &self.raw_src,
                    Some(self.canon_plugins_dir.as_path()),
                    &self.raw_plugins_dir,
                    p,
                )
            });
        if !edited && !needs_resync {
            return;
        }
        let mut guard = lock_or_recover(lock);
        let state = &mut *guard;
        if state.stopped {
            return;
        }
        state.needs_resync |= needs_resync;
        // Not an edit by itself: macOS reports to a new stream also what
        // happened before it started. The walk finds whether one was made
        if let Some(current) = state.sources.get_mut(&self.name) {
            current.look_at = Some(Instant::now() + self.debounce);
        }
        for rt in state.entries.values_mut().filter(|rt| rt.link.source_dir == self.name) {
            rt.edited |= edited;
        }
        cvar.notify_all();
    }
}

/// Run `work`, which may never end, on a thread of its own.
fn spawn_on_source(state: &mut ManagerState, work: impl FnOnce() + Send + 'static) -> bool {
    if state.checks.len() + state.walks.len() + state.registering.len() >= MAX_SOURCE_THREADS {
        state.watcher_error = Some(TOO_MANY_THREADS.into());
        return false;
    }
    match thread::Builder::new().spawn(work) {
        Ok(_) => {
            state.watcher_error.take_if(|err| err == TOO_MANY_THREADS);
            true
        }
        Err(err) => {
            state.watcher_error = Some(format!("Cannot check plugin source folders: {err}"));
            false
        }
    }
}

fn check_source(source: &str) -> SourceFacts {
    #[cfg(test)]
    stall::pass(source, stall::Step::Check);
    let path = Path::new(source);
    let exists = path.is_dir();
    SourceFacts {
        exists,
        canon: canonicalize_best_effort(path),
        #[cfg(unix)]
        id: if exists { dir_identity(path) } else { None },
    }
}

/// The folder is there and watched again: its errors, unlike a build's, no longer hold.
fn clear_source_error(status: &mut LinkBuildStatus) {
    let of_source = |e: &str| e.starts_with("Source folder not found:") || e.starts_with("Cannot watch source folder");
    if status.state == BuildState::Error && status.error.as_deref().is_some_and(of_source) {
        status.state = BuildState::Idle;
        status.error = None;
    }
}

fn not_found(source: &str) -> String {
    format!("Source folder not found: {source}")
}

impl Drop for PluginLinkManager {
    fn drop(&mut self) {
        // A check in flight is not waited for: it may never return. It holds
        // only the state, sees `stopped` when it ends and drops its watcher.
        let retired;
        let cancels: Vec<Arc<BuildCancel>> = {
            let (lock, cvar) = &*self.state;
            let mut state = lock_or_recover(lock);
            state.stopped = true;
            retired = std::mem::take(&mut state.sources);
            let list = state
                .active_builds
                .values()
                .cloned()
                .collect();
            cvar.notify_all();
            list
        };
        drop(retired);
        for cancel in cancels {
            cancel.cancel();
        }
        if let Ok(mut guard) = self.dispatcher.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
        // Wait briefly for cancelled build workers to finish unwinding so nothing outlives Drop.
        let deadline = Instant::now() + DROP_WAIT;
        let (lock, cvar) = &*self.state;
        let mut state = lock_or_recover(lock);
        loop {
            state.forget_unstarted();
            if state.active_builds.is_empty() {
                break;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let (g, _) = match cvar.wait_timeout(state, left) {
                Ok(res) => res,
                Err(p) => p.into_inner(),
            };
            state = g;
        }
    }
}

#[cfg(unix)]
fn dir_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(path).ok()?;
    meta.is_dir().then(|| (meta.dev(), meta.ino()))
}

fn nearest_existing_dir(path: &Path) -> Option<PathBuf> {
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir.is_dir() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

fn new_runtime(link: PluginLink, generation: u64) -> PluginRuntime {
    PluginRuntime {
        link,
        since: Instant::now(),
        checked: false,
        missing: false,
        building: false,
        queued: false,
        failed: false,
        generation,
        status: LinkBuildStatus::default(),
        base: None,
        edited: false,
        settling: false,
        looked_from: Instant::now(),
        changed_builds: 0,
        rebuild_at: None,
    }
}

fn trigger_rebuild_locked(state: &mut ManagerState, id: &str) -> Result<(), String> {
    let rt = state
        .entries
        .get_mut(id)
        .ok_or_else(|| format!("Plugin {id:?} is not linked"))?;
    if rt.missing {
        rt.queued = false;
        rt.status.state = BuildState::Error;
        rt.status.error = Some(not_found(&rt.link.source_dir));
        return Ok(());
    }
    rt.queued = true;
    rt.status.state = BuildState::Building;
    Ok(())
}

fn snapshot_from(state: &ManagerState, trusted: &[PluginLink]) -> PluginLinksSnapshot {
    PluginLinksSnapshot {
        links: state
            .entries
            .values()
            .map(|rt| {
                let mut status = rt.status.clone();
                // Said here and not stored: the link's own status is back as
                // soon as the folder answers.
                let source = &rt.link.source_dir;
                let waits = rt.rebuild_at.filter(|_| !rt.missing && !rt.queued && !rt.building);
                status.next_build_at = waits.map(|at| {
                    crate::runner::now_ms() + at.saturating_duration_since(Instant::now()).as_millis() as u64
                });
                if waits.is_some() && status.state == BuildState::Ok {
                    status.state = BuildState::Idle;
                }
                let problem = if state.is_late(source) {
                    Some(format!("Source folder is not answering: {source}"))
                } else if state.is_unwatched(source) {
                    Some(format!("Edits are not watched yet in source folder: {source}"))
                } else {
                    None
                };
                let shown = problem.is_some() && !state.active_builds.contains_key(&rt.link.id);
                status.watch_pending = !shown && state.is_watch_pending(rt);
                if shown {
                    status.state = BuildState::Error;
                    status.error = problem;
                }
                LinkSnapshot { trusted: trusted.contains(&rt.link), link: rt.link.clone(), status }
            })
            .collect(),
        error: state.load_error.clone().or_else(|| state.watcher_error.clone()),
    }
}

fn spawn_dispatcher(checker: SourceChecker, runner: Arc<dyn BuildRunner>) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut last_reconcile = Instant::now();
        let (lock, cvar) = &*checker.state;
        loop {
            let to_run: Vec<(String, u64, PluginLink, Arc<BuildCancel>)> = {
                let mut state = lock_or_recover(lock);
                loop {
                    if state.stopped {
                        return;
                    }
                    if state.needs_resync
                        || (!state.entries.is_empty()
                            && last_reconcile.elapsed() >= RECONCILE_INTERVAL)
                    {
                        state.needs_resync = false;
                        checker.request(&mut state);
                        last_reconcile = Instant::now();
                    }

                    state.forget_unstarted();
                    let now = Instant::now();
                    let mut ready = Vec::new();
                    // Where something changed and has come to rest, see what
                    let rested: Vec<String> = state
                        .sources
                        .iter()
                        .filter(|(source, s)| {
                            let looks = |at: Instant| state.walks.get(*source).is_some_and(|w| w.again || w.started >= at);
                            s.look_at.is_some_and(|at| at <= now && !looks(at))
                        })
                        .map(|(source, _)| source.clone())
                        .collect();
                    for source in rested {
                        checker.request_walk(&mut state, &source, true);
                    }
                    let looks = state.sources.values().filter_map(|s| s.look_at);
                    let rebuilds = state.entries.values().filter_map(|rt| rt.rebuild_at);
                    let next_due = looks.chain(rebuilds).filter(|at| *at > now).min();

                    let active_ids: BTreeSet<String> =
                        state.active_builds.keys().cloned().collect();
                    // No build starts in a folder that has not answered yet;
                    // what is queued starts when the check ends.
                    let held: BTreeSet<String> = state
                        .entries
                        .iter()
                        .filter(|(_, rt)| !rt.checked || state.is_late(&rt.link.source_dir))
                        .map(|(id, _)| id.clone())
                        .collect();

                    for (id, rt) in state.entries.iter_mut() {
                        let active = active_ids.contains(id);
                        let held = held.contains(id);
                        // A folder that is not there has its build when it is back
                        if !rt.missing && rt.rebuild_at.is_some_and(|at| at <= now) {
                            rt.queued = true;
                            rt.status.state = BuildState::Building;
                        }
                        if !active && !held && !rt.building && rt.queued {
                            rt.queued = false;
                            if rt.missing {
                                rt.status.state = BuildState::Error;
                                rt.status.error = Some(not_found(&rt.link.source_dir));
                                continue;
                            }
                            rt.building = true;
                            // What the events so far named, this build finds
                            rt.edited = false;
                            rt.settling = false;
                            rt.rebuild_at = None;
                            rt.status.state = BuildState::Building;
                            ready.push((
                                id.clone(),
                                rt.generation,
                                rt.link.clone(),
                                BuildCancel::new(),
                            ));
                        }
                    }

                    if !ready.is_empty() {
                        for (id, _, _, cancel) in &ready {
                            state.active_builds.insert(id.clone(), Arc::clone(cancel));
                        }
                        break ready;
                    }

                    let wait_for = match next_due {
                        None if state.entries.is_empty() => None,
                        None => Some(
                            RECONCILE_INTERVAL.saturating_sub(last_reconcile.elapsed()),
                        ),
                        Some(deadline) => {
                            let til_debounce = deadline.saturating_duration_since(Instant::now());
                            let til_reconcile =
                                RECONCILE_INTERVAL.saturating_sub(last_reconcile.elapsed());
                            Some(til_debounce.min(til_reconcile))
                        }
                    };

                    match wait_for {
                        None => {
                            state = match cvar.wait(state) {
                                Ok(g) => g,
                                Err(p) => p.into_inner(),
                            };
                        }
                        Some(dur) if !dur.is_zero() => {
                            let (g, _) = match cvar.wait_timeout(state, dur) {
                                Ok(res) => res,
                                Err(p) => p.into_inner(),
                            };
                            state = g;
                        }
                        Some(_) => {}
                    }
                }
            };

            for (id, generation, link, cancel) in to_run {
                let (checker, runner) = (checker.clone(), Arc::clone(&runner));
                thread::spawn(move || {
                    let (lock, cvar) = &*checker.state;
                    // Right before the build: a later change is one it may not have read
                    cancel.prepare();
                    let base = walk_source(&link.source_dir, &checker.plugins_dir, true);
                    {
                        let mut state = lock_or_recover(lock);
                        let rt = state.entries.get_mut(&id).filter(|rt| rt.generation == generation);
                        // A folder that went cancelled it, and is due when it is back: `base` stays as it is
                        if let Some(rt) = rt.filter(|_| !cancel.is_cancelled()) {
                            rt.base = Some(base);
                            rt.looked_from = Instant::now();
                        }
                    }
                    #[cfg(test)]
                    stall::pass(&link.source_dir, stall::Step::Ready);
                    let outcome = cancel.may_run().then(|| checker.build(&*runner, &link, &cancel));
                    let mut state = lock_or_recover(lock);
                    if !state.active_builds.get(&id).is_some_and(|active| Arc::ptr_eq(active, &cancel)) {
                        // Let go of long ago: another build may run by now
                        return;
                    }
                    state.active_builds.remove(&id);
                    if let Some(rt) = state.entries.get_mut(&id) {
                        // Also after an edit of the link cancelled it: the build of
                        // the new command can start now
                        rt.building = false;
                        let current = rt.generation == generation;
                        let outcome = outcome.filter(|_| current && !cancel.is_cancelled());
                        if let Some(outcome) = outcome {
                            rt.settling = true;
                            rt.failed = !outcome.ok;
                            rt.looked_from = Instant::now();
                            rt.status = LinkBuildStatus {
                                state: if outcome.ok {
                                    BuildState::Ok
                                } else {
                                    BuildState::Error
                                },
                                last_build_at: Some(crate::runner::now_ms()),
                                duration_ms: Some(outcome.duration_ms),
                                error: outcome.error,
                                output: outcome.output,
                                watch_pending: false,
                                next_build_at: None,
                            };
                            // Edits made during the build, or its own output?
                            checker.request_walk(&mut state, &link.source_dir, true);
                        } else if current {
                            // The folder went away during it. What it was to build is
                            // not built: due when the folder is back, even unchanged
                            rt.base = None;
                            rt.edited = true;
                            if !rt.missing {
                                // Back already, and the look at it may be over
                                checker.request_walk(&mut state, &link.source_dir, true);
                            }
                        }
                    }
                    cvar.notify_all();
                });
            }
        }
    })
}

fn lock_or_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

/// Source folders that do not answer, as a share that went away: a check stops
/// at the named step until the `Stall` is dropped.
#[cfg(test)]
pub(crate) mod stall {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub(crate) enum Step {
        Check,
        Watch,
        /// The folder could not be watched.
        Refused,
        /// A registration ended, and what it says is not known yet.
        Watched,
        Walk,
        /// A build has looked at the folder, and runs nothing yet.
        Ready,
        /// By working folder: a build looks at its folders.
        Build,
        /// By working folder: the shell is there, and nothing runs in it yet.
        #[cfg(unix)]
        Start,
        /// By working folder: the shell ended, and is not reaped.
        #[cfg(unix)]
        Ended,
    }

    /// The steps that hang, by folder, and how many threads reached each.
    static HELD: Mutex<BTreeMap<(String, Step), usize>> = Mutex::new(BTreeMap::new());
    static CHANGED: Condvar = Condvar::new();

    pub(crate) struct Stall((String, Step));

    impl Stall {
        pub(crate) fn hold(source: &Path, step: Step) -> Self {
            let at = (source.display().to_string(), step);
            lock_or_recover(&HELD).insert(at.clone(), 0);
            Self(at)
        }

        pub(crate) fn reached(&self) -> usize {
            lock_or_recover(&HELD)[&self.0]
        }

        pub(crate) fn wait_reached(&self) {
            let (held, _) = CHANGED
                .wait_timeout_while(lock_or_recover(&HELD), Duration::from_secs(10), |h| h[&self.0] == 0)
                .unwrap();
            assert!(held[&self.0] > 0, "no check reached {:?}", self.0);
        }
    }

    impl Drop for Stall {
        fn drop(&mut self) {
            lock_or_recover(&HELD).remove(&self.0);
            CHANGED.notify_all();
        }
    }

    pub(super) fn pass(source: &str, step: Step) {
        let at = (source.to_owned(), step);
        let mut held = lock_or_recover(&HELD);
        let Some(reached) = held.get_mut(&at) else { return };
        *reached += 1;
        CHANGED.notify_all();
        while held.contains_key(&at) {
            held = CHANGED.wait(held).unwrap_or_else(|p| p.into_inner());
        }
    }

    /// Run `f` on a thread of its own and fail, not hang, when it blocks.
    pub(crate) fn returns<T: Send + 'static>(what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || tx.send(f()));
        rx.recv_timeout(Duration::from_secs(15))
            .unwrap_or_else(|_| panic!("{what} waits for a source folder that does not answer"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_plugins::native_event_timeout;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use tempfile::TempDir;

    // A new FSEvents stream can replay setup writes, and the system may
    // batch a rename with the recreation of the same path. Wait for a
    // subsequent, unique event in the fixture before starting the next
    // phase. This observer never notifies the manager or triggers a build.
    fn finish_fs_batch(dir: &Path) {
        if !cfg!(target_os = "macos") {
            return;
        }
        let dir = fs::canonicalize(dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(tx).unwrap();
        watcher.watch(&dir, RecursiveMode::NonRecursive).unwrap();
        let marker = tempfile::Builder::new().suffix(".tmp").tempfile_in(&dir).unwrap();
        let deadline = Instant::now() + native_event_timeout(5);
        loop {
            let event = rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("FSEvents did not deliver the fixture marker").unwrap();
            if event.paths.iter().any(|path| path == marker.path()) {
                return;
            }
        }
    }

    fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if pred() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        pred()
    }

    /// A save or a snapshot returns before the watchers are there when the
    /// system is slow to register them.
    fn wait_watched(mgr: &PluginLinkManager) {
        assert!(wait_until(Duration::from_secs(30), || {
            let state = lock_or_recover(&mgr.state.0);
            state.checks.is_empty() && state.registering.is_empty() && state.sources.values().all(|s| s.watched.is_some() && !s.failed)
        }));
    }

    #[test]
    fn store_roundtrip_atomic_and_rejects_invalid_or_unreadable() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        let repo = dir.join("repo");
        let src = repo.join("plugins").join("spatial-grid");
        let repo_str = repo.display().to_string();
        let src_str = src.display().to_string();

        assert_eq!(PluginLinksFile::read(dir).unwrap(), PluginLinksFile::default());

        let file = PluginLinksFile {
            links: vec![PluginLink {
                id: "spatial-grid".into(),
                source_dir: src_str.clone(),
                build_command: "npm run plugin:build spatial-grid".into(),
                build_cwd: repo_str.clone(),
            }],
        };
        file.save(dir).unwrap();
        assert_eq!(PluginLinksFile::read(dir).unwrap(), file);
        // No leftover temp files in dir
        let entries: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec![FILE]);

        // Rejects duplicate id
        let dup = PluginLinksFile {
            links: vec![file.links[0].clone(), file.links[0].clone()],
        };
        assert!(dup.save(dir).is_err());
        assert_eq!(PluginLinksFile::read(dir).unwrap(), file);

        // Rejects invalid plugin id / relative paths / multiline commands
        let bad_cmd = PluginLinksFile {
            links: vec![PluginLink {
                id: "spatial-grid".into(),
                source_dir: src_str,
                build_command: "echo hi\necho bye".into(),
                build_cwd: repo_str.clone(),
            }],
        };
        assert!(bad_cmd.validate().is_err());

        let bad_rel = PluginLinksFile {
            links: vec![PluginLink {
                id: "spatial-grid".into(),
                source_dir: "relative/path".into(),
                build_command: "npm run plugin:build spatial-grid".into(),
                build_cwd: repo_str,
            }],
        };
        assert!(bad_rel.validate().is_err());

        // Invalid JSON on disk reports Unreadable::Invalid
        fs::write(dir.join(FILE), "{broken").unwrap();
        assert!(matches!(PluginLinksFile::read(dir), Err(Unreadable::Invalid(_))));
    }

    #[test]
    fn resolves_default_command_and_id_from_nearest_package_json() {
        let tmp = TempDir::new().unwrap();
        let repo = tmp.path().join("repo");
        let plugins_pkg = repo.join("plugins");
        let plugin = plugins_pkg.join("custom-ui");
        fs::create_dir_all(&plugin).unwrap();

        fs::write(
            repo.join("package.json"),
            r#"{"name":"app","scripts":{"plugin:build":"node scripts/build-plugin.mjs build"}}"#,
        )
        .unwrap();
        // Intermediate package.json without `plugin:build` must be skipped in favor of outer ancestor
        fs::write(
            plugins_pkg.join("package.json"),
            r#"{"name":"plugins-workspace","scripts":{"lint":"eslint ."}}"#,
        )
        .unwrap();
        fs::write(
            plugin.join("manifest.json"),
            r#"{"id":"my-plugin","name":"My Plugin","version":"0.1.0","hostApi":"0"}"#,
        )
        .unwrap();

        let defaults = resolve_link_defaults(&plugin);
        assert_eq!(defaults.id, "my-plugin");
        assert_eq!(defaults.build_command, "npm run plugin:build my-plugin");
        assert_eq!(
            Path::new(&defaults.build_cwd),
            dunce::canonicalize(&repo).unwrap().as_path()
        );

        // Fallback to folder name when manifest.json is absent, and empty command without plugin:build
        let standalone = tmp.path().join("standalone").join("cool-plugin");
        fs::create_dir_all(&standalone).unwrap();
        fs::write(
            standalone.join("package.json"),
            r#"{"name":"standalone","scripts":{"build":"vite build"}}"#,
        )
        .unwrap();

        let standalone_defaults = resolve_link_defaults(&standalone);
        assert_eq!(standalone_defaults.id, "cool-plugin");
        assert_eq!(standalone_defaults.build_command, "");
        assert_eq!(
            Path::new(&standalone_defaults.build_cwd),
            dunce::canonicalize(&standalone).unwrap().as_path()
        );
    }

    #[test]
    fn saving_links_or_approvals_inside_a_source_tree_is_not_an_edit() {
        let canon = Path::new("/private/repo");
        let raw = Path::new("/repo");
        let ignore = |path: &Path| should_ignore_event_path(
            canon, raw, Some(&canon.join("cfg/plugins")), &raw.join("cfg/plugins"), path,
        );
        for root in [raw, canon] {
            for file in [FILE, crate::ui_plugins::APPROVALS_FILE, crate::ui_plugins::STATUS_FILE] {
                assert!(ignore(&root.join("cfg").join(file)));
                assert!(!ignore(&root.join("src").join(file)));
            }
            assert!(!ignore(&root.join("cfg/index.ts")));
        }
    }

    #[test]
    fn what_the_app_writes_in_its_config_folder_is_not_an_edit() {
        let (root, cfg) = (Path::new("/repo"), Path::new("/repo/cfg"));
        let ignored = |source: &Path, path: &str| {
            should_ignore_event_path(source, source, None, &cfg.join("plugins"), &cfg.join(path))
        };
        let mut written: Vec<String> = [
            "harness-state.json",
            "harness-state.json.tmp",
            "harness-state.unread-20261221-3.json",
            "harness-numbers.unread-20261221.json",
            "memory-state.json",
            "slack-state.json",
            "harness.sock",
            "runner.log",
            ".tmpAb12Cd",
            ".features.json.mdviewer-71.tmp",
            "sessions",
            "sessions/index.sqlite-wal",
            "read-state/12ab.json",
            "analysis/mcp.sock",
            "endpoint-homes/codex-1/config.toml",
            "profiles/.versions/lead@claude/ab.toml",
            "claude-plugin-lead/skills/role/SKILL.md",
            "unit-plugin-ab12/skills/role/SKILL.md",
            "role-settings-ab12.json",
            "unit-ab12-cd34.backup",
            "antigravity-plugin/agent-mcr/plugin.json",
        ]
        .map(String::from)
        .to_vec();
        // The files of a launch, from the adapters themselves
        for adapter in crate::agents::adapters() {
            for (supervisor, memory) in [(false, false), (false, true), (true, false), (true, true)] {
                let files = adapter.files("/app", supervisor, memory);
                written.extend(files.into_iter().map(|(name, _)| name));
            }
        }
        assert!(written.iter().any(|name| name == "claude-mcp.json"));
        for path in &written {
            assert!(ignored(root, path), "{path}");
            assert!(ignored(cfg, path), "{path}");
        }
        // Source, though the app's folder holds it
        for path in ["index.ts", "profiles/index.ts", "sessions.ts", "my-plugin/sessions/index.ts", "my-plugin/features.json"] {
            assert!(!ignored(root, path) && !ignored(cfg, path), "{path}");
        }
        // A source inside the config folder is all source, whatever its folder is called
        for source in ["my-plugin", "supervisor/my-plugin", "sessions"] {
            for file in ["index.ts", "features.json", "sessions/list.ts"] {
                assert!(!ignored(&cfg.join(source), &format!("{source}/{file}")), "{source}/{file}");
            }
        }
    }

    #[test]
    fn ignores_generated_and_temp_paths_and_tails_ansi_output() {
        let canon_src = Path::new("/private/tmp/repo/plugins/spatial-grid");
        let raw_src = Path::new("/tmp/repo/plugins/spatial-grid");
        let canon_out = Path::new("/private/tmp/cfg/plugins");
        let raw_out = Path::new("/tmp/cfg/plugins");

        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/spatial-grid/node_modules/pkg/index.js")
        ));
        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/spatial-grid/dist/index.js")
        ));
        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/spatial-grid/.git/index")
        ));
        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/spatial-grid/.index.css.tmp")
        ));
        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/cfg/plugins/spatial-grid/index.js")
        ));
        assert!(!should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/spatial-grid/spatial-grid.css")
        ));

        let raw_log: String = (1..=50)
            .map(|i| format!("\x1b[31mline {i}\x1b[0m\n"))
            .collect();
        let tailed = strip_ansi_and_tail_lines(&raw_log, MAX_OUTPUT_LINES);
        let lines: Vec<&str> = tailed.lines().collect();
        assert_eq!(lines.len(), 40);
        assert_eq!(lines[0], "line 11");
        assert_eq!(lines[39], "line 50");
    }

    #[test]
    fn tail_buffer_keeps_last_256kib_and_final_40_lines() {
        let mut tail = TailBuffer::new(MAX_OUTPUT_BYTES);
        let mut big = Vec::new();
        for i in 1..=12_000 {
            big.extend_from_slice(format!("log-line-{i:05}-padding-padding-padding\n").as_bytes());
        }
        assert!(big.len() > MAX_OUTPUT_BYTES + 100_000);
        for chunk in big.chunks(1024) {
            tail.push(chunk);
        }
        let s = tail.to_string_lossy();
        let out = strip_ansi_and_tail_lines(&s, MAX_OUTPUT_LINES);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 40);
        assert!(lines[39].starts_with("log-line-12000-"));
        assert!(lines[0].starts_with("log-line-11961-"));

        #[cfg(unix)]
        {
            let tmp = TempDir::new().unwrap();
            let src = tmp.path().join("src");
            let out_dir = tmp.path().join("plugins");
            fs::create_dir_all(&src).unwrap();
            let link = PluginLink {
                id: "verbose".into(),
                source_dir: src.display().to_string(),
                build_command: "awk 'BEGIN{for(i=1;i<=12000;i++) printf \"build-line-%05d-xxxxxxxxxxxxxxxxxxxxxxxx\\n\", i; exit 1}'".into(),
                build_cwd: src.display().to_string(),
            };
            let runner = ShellBuildRunner::with_test_config(
                Duration::from_secs(5),
                vec![("PATH".into(), "/usr/bin:/bin".into())],
            );
            let outcome = runner.run(&link, &out_dir, None, &BuildCancel::new());
            assert!(!outcome.ok);
            let out_lines: Vec<&str> = outcome.output.lines().collect();
            assert_eq!(out_lines.len(), 40);
            assert!(out_lines[39].starts_with("build-line-12000-"));
        }
    }

    struct BlockingTestRunner {
        started: mpsc::Sender<usize>,
        release: Mutex<Option<mpsc::Receiver<()>>>,
        count: AtomicUsize,
        fail_after: Option<usize>,
    }

    impl BuildRunner for BlockingTestRunner {
        fn run(&self, link: &PluginLink, _plugins_dir: &Path, _tmp: Option<&Path>, _cancel: &BuildCancel) -> BuildOutcome {
            let n = self.count.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = self.started.send(n);
            if n == 1 {
                if let Some(rx) = self.release.lock().unwrap().take() {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                }
            }
            if self.fail_after.is_some_and(|k| n >= k) {
                BuildOutcome {
                    ok: false,
                    error: Some("Build failed (exit code 1)".into()),
                    output: format!("error on run {n} for {}", link.id),
                    duration_ms: 12,
                }
            } else {
                BuildOutcome {
                    ok: true,
                    error: None,
                    output: format!("built {} run {n}", link.id),
                    duration_ms: 5,
                }
            }
        }
    }

    #[test]
    fn debounces_and_queues_at_most_one_build_during_active_build() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let src = tmp.path().join("src").join("alpha");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src).unwrap();

        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let runner = Arc::new(BlockingTestRunner {
            started: started_tx,
            release: Mutex::new(Some(release_rx)),
            count: AtomicUsize::new(0),
            fail_after: Some(2),
        });

        let mgr = PluginLinkManager::open_with_runner(
            &cfg,
            Duration::from_millis(40),
            runner.clone(),
        );

        let link = PluginLink {
            id: "alpha".into(),
            source_dir: src.display().to_string(),
            build_command: "echo ok".into(),
            build_cwd: src.display().to_string(),
        };
        mgr.save_links(vec![link], None).unwrap();

        // Burst of 4 rapid changes debounces into 1 build
        for _ in 0..4 {
            mgr.notify_change("alpha");
            thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(started_rx.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
        let mid = mgr.snapshot().unwrap();
        assert_eq!(mid.links[0].status.state, BuildState::Building);

        // Multiple edits during active build queue at most ONE follow-up build
        mgr.notify_change("alpha");
        thread::sleep(Duration::from_millis(80));
        mgr.notify_change("alpha");
        thread::sleep(Duration::from_millis(80));
        assert!(started_rx.try_recv().is_err(), "second build must wait for first");

        release_tx.send(()).unwrap();
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(2)).unwrap(), 2);
        thread::sleep(Duration::from_millis(120));
        assert!(
            started_rx.try_recv().is_err(),
            "edits during build 1 must coalesce into a single build 2"
        );
        assert_eq!(runner.count.load(Ordering::SeqCst), 2);

        let snap = mgr.snapshot().unwrap();
        assert_eq!(snap.links[0].status.state, BuildState::Error);
        assert_eq!(
            snap.links[0].status.error.as_deref(),
            Some("Build failed (exit code 1)")
        );
        assert!(snap.links[0].status.output.contains("error on run 2"));
        assert!(snap.links[0].status.last_build_at.is_some());

        // Synchronous rebuild snapshot immediately reports Building
        let rebuilding = mgr.rebuild("alpha").unwrap();
        assert_eq!(rebuilding.links[0].status.state, BuildState::Building);
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(2)).unwrap(), 3);
    }

    #[test]
    fn unlink_cancels_inflight_and_queued_builds_and_releases_watcher() {
        struct CancelAwareRunner {
            started: mpsc::Sender<()>,
            cancelled: Arc<AtomicBool>,
        }
        impl BuildRunner for CancelAwareRunner {
            fn run(&self, _link: &PluginLink, _plugins_dir: &Path, _tmp: Option<&Path>, cancel: &BuildCancel) -> BuildOutcome {
                let _ = self.started.send(());
                let start = Instant::now();
                while !cancel.is_cancelled() && start.elapsed() < Duration::from_secs(60) {
                    thread::sleep(Duration::from_millis(10));
                }
                self.cancelled.store(cancel.is_cancelled(), Ordering::SeqCst);
                BuildOutcome {
                    ok: false,
                    error: Some("cancelled".into()),
                    output: String::new(),
                    duration_ms: 1,
                }
            }
        }

        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let src = tmp.path().join("src").join("alpha");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src).unwrap();

        let (started_tx, started_rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let runner = Arc::new(CancelAwareRunner {
            started: started_tx,
            cancelled: Arc::clone(&cancelled),
        });
        let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(30), runner);
        let link = PluginLink {
            id: "alpha".into(),
            source_dir: src.display().to_string(),
            build_command: "echo hi".into(),
            build_cwd: src.display().to_string(),
        };

        let saved = mgr.save_links(vec![link], Some("alpha")).unwrap();
        assert_eq!(saved.links[0].status.state, BuildState::Building);
        wait_watched(&mgr);
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        // Queue another change while building, then immediately unlink
        mgr.notify_change("alpha");
        let unlinked = mgr.save_links(vec![], None).unwrap();
        assert!(unlinked.links.is_empty());
        assert!(!mgr.has_links());
        assert!(!mgr.has_watcher(), "last unlink must drop watcher handle");
        assert!(wait_until(Duration::from_secs(2), || cancelled.load(Ordering::SeqCst)));
        assert!(wait_until(Duration::from_secs(2), || {
            lock_or_recover(&mgr.state.0).active_builds.is_empty()
        }));
    }

    #[test]
    fn edit_mid_build_cancels_old_build_without_concurrent_runs() {
        struct ConcurrencyTrackingRunner {
            active: AtomicUsize,
            max_active: AtomicUsize,
            commands: Mutex<Vec<String>>,
            first_started: mpsc::Sender<()>,
            release_v2: Mutex<Option<mpsc::Receiver<()>>>,
        }
        impl BuildRunner for ConcurrencyTrackingRunner {
            fn run(&self, link: &PluginLink, _plugins_dir: &Path, _tmp: Option<&Path>, cancel: &BuildCancel) -> BuildOutcome {
                let now_active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
                self.max_active.fetch_max(now_active, Ordering::SeqCst);
                self.commands.lock().unwrap().push(link.build_command.clone());
                if link.build_command == "v1" {
                    let _ = self.first_started.send(());
                    let start = Instant::now();
                    while !cancel.is_cancelled() && start.elapsed() < Duration::from_secs(5) {
                        thread::sleep(Duration::from_millis(10));
                    }
                } else if let Some(rx) = self.release_v2.lock().unwrap().take() {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                }
                self.active.fetch_sub(1, Ordering::SeqCst);
                BuildOutcome {
                    ok: !cancel.is_cancelled(),
                    error: None,
                    output: link.build_command.clone(),
                    duration_ms: 2,
                }
            }
        }

        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let src = tmp.path().join("src").join("alpha");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src).unwrap();

        let (first_tx, first_rx) = mpsc::channel();
        let (release_v2_tx, release_v2_rx) = mpsc::channel();
        let runner = Arc::new(ConcurrencyTrackingRunner {
            active: AtomicUsize::new(0),
            max_active: AtomicUsize::new(0),
            commands: Mutex::new(Vec::new()),
            first_started: first_tx,
            release_v2: Mutex::new(Some(release_v2_rx)),
        });
        let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(20), runner.clone());
        let v1 = PluginLink {
            id: "alpha".into(),
            source_dir: src.display().to_string(),
            build_command: "v1".into(),
            build_cwd: src.display().to_string(),
        };
        mgr.save_links(vec![v1.clone()], Some("alpha")).unwrap();
        first_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        // Edit command mid-build and request rebuild immediately
        let v2 = PluginLink {
            build_command: "v2".into(),
            ..v1
        };
        let snap = mgr.save_links(vec![v2], Some("alpha")).unwrap();
        assert_eq!(snap.links[0].status.state, BuildState::Building);
        release_v2_tx.send(()).unwrap();

        assert!(wait_until(Duration::from_secs(2), || {
            mgr.snapshot().unwrap().links[0].status.state == BuildState::Ok
        }));
        assert_eq!(runner.max_active.load(Ordering::SeqCst), 1);
        let ran = runner.commands.lock().unwrap().clone();
        assert_eq!(ran, vec!["v1".to_string(), "v2".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn drop_cancels_and_kills_inflight_build() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let src = tmp.path().join("src").join("slow");
        let marker = tmp.path().join("pid.txt");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src).unwrap();

        let runner = Arc::new(ShellBuildRunner::with_test_config(
            Duration::from_secs(30),
            vec![("PATH".into(), "/usr/bin:/bin".into())],
        ));
        let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(20), runner);
        let link = PluginLink {
            id: "slow".into(),
            source_dir: src.display().to_string(),
            build_command: format!("echo $$ > '{}' ; sleep 30", marker.display()),
            build_cwd: src.display().to_string(),
        };
        mgr.save_links(vec![link], Some("slow")).unwrap();
        // The shell makes the file before it writes to it
        let read_pid = || fs::read_to_string(&marker).ok()?.trim().parse::<libc::pid_t>().ok();
        assert!(wait_until(Duration::from_secs(2), || read_pid().is_some()));
        let pid = read_pid().unwrap();

        let start = Instant::now();
        drop(mgr);
        assert!(start.elapsed() < Duration::from_secs(3), "Drop must cancel and return quickly");

        // Child process must be dead/reaped after Drop
        assert!(wait_until(Duration::from_secs(2), || {
            // SAFETY: kill(..., 0) only probes process existence.
            unsafe { libc::kill(pid, 0) != 0 }
        }));
    }

    /// The share with the working folder went away: the build hangs before its
    /// shell starts, or its shell comes up long after the build was replaced.
    #[cfg(unix)]
    #[test]
    fn a_stalled_build_folder_holds_up_no_build_after_a_relink_and_never_writes() {
        for (step, relink) in [(stall::Step::Build, false), (stall::Step::Start, false), (stall::Step::Build, true), (stall::Step::Start, true)] {
            let (tmp, cfg, links) = linked(&["share"]);
            let (dead, written) = (tmp.path().join("dead"), tmp.path().join("written"));
            fs::create_dir_all(&dead).unwrap();
            let build = |name: &str, cwd: &Path| PluginLink {
                build_command: format!("echo {name} >> '{}'; echo {name}", written.display()),
                build_cwd: cwd.display().to_string(),
                ..links[0].clone()
            };
            let env = vec![("PATH".into(), "/usr/bin:/bin".into())];
            let runner = Arc::new(ShellBuildRunner::with_test_config(Duration::from_secs(30), env));
            let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(20), runner);
            let save = |links: Vec<PluginLink>, rebuild: Option<&'static str>| {
                let mgr = Arc::clone(&mgr);
                stall::returns("save", move || mgr.save_links(links, rebuild)).unwrap()
            };
            let built = |name: &str| {
                assert!(wait_until(Duration::from_secs(5), || {
                    let status = status(&snapshot_of(&mgr), "share");
                    status.state == BuildState::Ok && status.output == name
                }), "{step:?} {relink}: {:?}", snapshot_of(&mgr));
            };

            let stall = stall::Stall::hold(&dead, step);
            save(vec![build("old", &dead)], Some("share"));
            stall.wait_reached();
            let old = Arc::clone(&lock_or_recover(&mgr.state.0).active_builds["share"]);
            // Time in which a shell that is there would have written
            thread::sleep(Duration::from_millis(200));
            assert!(!written.exists());
            if relink {
                save(Vec::new(), None);
            }
            save(vec![build("new", tmp.path())], Some("share"));
            built("new");

            // It answers now: the old build runs nothing, and says nothing of the link
            drop(stall);
            assert!(wait_until(Duration::from_secs(5), || Arc::strong_count(&old) == 1));
            assert_eq!(fs::read_to_string(&written).unwrap(), "new\n");
            built("new");

            // Nor does one that hangs keep the service from stopping
            let stall = stall::Stall::hold(&dead, step);
            save(vec![build("old", &dead)], Some("share"));
            stall.wait_reached();
            let start = Instant::now();
            stall::returns("drop", move || drop(mgr));
            assert!(start.elapsed() < DROP_WAIT);
        }
    }

    /// Whether the process is gone, or a zombie on its way out.
    #[cfg(unix)]
    fn process_ended(pid: libc::pid_t) -> bool {
        let out = std::process::Command::new("/bin/ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
        let stat = String::from_utf8_lossy(&out.stdout).trim().to_string();
        stat.is_empty() || stat.starts_with('Z')
    }

    /// The build is held where its leader has ended and nothing is cleaned up:
    /// a cancel that comes just then must find the leader unreaped, or the id
    /// it signals could be another process's.
    #[cfg(unix)]
    #[test]
    fn a_group_is_signalled_only_while_its_leader_is_unreaped() {
        let tmp = TempDir::new().unwrap();
        let link = PluginLink {
            id: "orphan".into(),
            source_dir: tmp.path().display().to_string(),
            build_command: "sleep 30 & echo $!".into(),
            build_cwd: tmp.path().display().to_string(),
        };
        let build = |cancel: Arc<BuildCancel>| {
            let (link, out) = (link.clone(), tmp.path().join("plugins"));
            let env = vec![("PATH".into(), "/usr/bin:/bin".into())];
            thread::spawn(move || ShellBuildRunner::with_test_config(Duration::from_secs(10), env).run(&link, &out, None, &cancel))
        };
        let orphan_ended = |outcome: &BuildOutcome| {
            let orphan: libc::pid_t = outcome.output.trim().parse().unwrap();
            wait_until(Duration::from_secs(2), || process_ended(orphan))
        };

        // The leader alone ends: its zombie does not keep the group from being killed
        let cancel = BuildCancel::new();
        let outcome = build(Arc::clone(&cancel)).join().unwrap();
        assert!(outcome.ok && orphan_ended(&outcome), "{outcome:?}");
        assert_eq!(*lock_or_recover(&cancel.leader_held), [true]);
        assert!(lock_or_recover(&cancel.pgid).is_none());
        // It is reaped now: a late cancel signals nothing
        cancel.cancel();
        assert_eq!(*lock_or_recover(&cancel.leader_held), [true]);

        let stall = stall::Stall::hold(tmp.path(), stall::Step::Ended);
        let cancel = BuildCancel::new();
        let running = build(Arc::clone(&cancel));
        stall.wait_reached();
        cancel.cancel();
        assert_eq!(*lock_or_recover(&cancel.leader_held), [true]);
        drop(stall);
        assert!(orphan_ended(&running.join().unwrap()));
        assert_eq!(*lock_or_recover(&cancel.leader_held), [true, true]);
    }

    #[cfg(unix)]
    #[test]
    fn a_command_sees_nothing_of_the_gate_before_it() {
        let tmp = TempDir::new().unwrap();
        let link = PluginLink {
            id: "gated".into(),
            source_dir: tmp.path().display().to_string(),
            build_command: "cat; echo \"$0 $#\"; exit 3".into(),
            build_cwd: tmp.path().display().to_string(),
        };
        let env = vec![("PATH".into(), "/usr/bin:/bin".into())];
        let runner = ShellBuildRunner::with_test_config(Duration::from_secs(10), env);
        let outcome = runner.run(&link, &tmp.path().join("plugins"), None, &BuildCancel::new());
        assert_eq!((outcome.output.as_str(), outcome.error.as_deref()), ("/bin/sh 0", Some("Build failed (exit code 3)")));
    }

    #[cfg(unix)]
    #[test]
    fn shell_runner_handles_timeout_orphan_pipe_holder_and_cross_plugin_isolation() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let src_a = tmp.path().join("src").join("a");
        let src_b = tmp.path().join("src").join("b");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src_a).unwrap();
        fs::create_dir_all(&src_b).unwrap();

        let runner = Arc::new(ShellBuildRunner::with_test_config(
            Duration::from_millis(250),
            vec![("PATH".into(), "/usr/bin:/bin".into())],
        ));

        // 1. Orphan pipe-holder spawned by leader must NOT wedge build completion
        let orphan_link = PluginLink {
            id: "orphan".into(),
            source_dir: src_a.display().to_string(),
            build_command: "sleep 30 & echo leader-done".into(),
            build_cwd: src_a.display().to_string(),
        };
        let t0 = Instant::now();
        let orphan_out = runner.run(&orphan_link, &cfg.join("plugins"), None, &BuildCancel::new());
        assert!(orphan_out.ok, "{orphan_out:?}");
        assert!(orphan_out.output.contains("leader-done"));
        assert!(t0.elapsed() < Duration::from_secs(2));

        // 2. Cross-plugin isolation: plugin A hangs and times out while plugin B succeeds quickly
        let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(20), runner);
        mgr.save_links(
            vec![
                PluginLink {
                    id: "a".into(),
                    source_dir: src_a.display().to_string(),
                    build_command: "sleep 10".into(),
                    build_cwd: src_a.display().to_string(),
                },
                PluginLink {
                    id: "b".into(),
                    source_dir: src_b.display().to_string(),
                    build_command: "echo fast-b".into(),
                    build_cwd: src_b.display().to_string(),
                },
            ],
            None,
        )
        .unwrap();
        mgr.rebuild("a").unwrap();
        mgr.rebuild("b").unwrap();

        assert!(wait_until(Duration::from_secs(2), || {
            let snap = mgr.snapshot().unwrap();
            snap.links[1].status.state == BuildState::Ok
        }));
        assert!(wait_until(Duration::from_secs(2), || {
            let snap = mgr.snapshot().unwrap();
            snap.links[0].status.state == BuildState::Error
                && snap.links[0]
                    .status
                    .error
                    .as_deref()
                    .is_some_and(|e| e.contains("timed out"))
        }));
    }

    #[test]
    fn reports_missing_and_moved_source_dir_and_resumes_when_recreated() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let parent = tmp.path().join("workspace");
        let src = parent.join("my-plugin");
        let missing_src = tmp.path().join("never-existed");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("index.ts"), "v1").unwrap();

        let (started_tx, started_rx) = mpsc::channel();
        let runner = Arc::new(BlockingTestRunner {
            started: started_tx,
            release: Mutex::new(None),
            count: AtomicUsize::new(0),
            fail_after: None,
        });

        // Startup with a missing source folder reports Error without crashing
        PluginLinksFile {
            links: vec![
                PluginLink {
                    id: "missing-at-start".into(),
                    source_dir: missing_src.display().to_string(),
                    build_command: "echo ok".into(),
                    build_cwd: cfg.display().to_string(),
                },
                PluginLink {
                    id: "moving".into(),
                    source_dir: src.display().to_string(),
                    build_command: "echo ok".into(),
                    build_cwd: cfg.display().to_string(),
                },
            ],
        }
        .save(&cfg)
        .unwrap();

        finish_fs_batch(tmp.path());
        let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(40), runner.clone());
        let initial = mgr.snapshot().unwrap();
        assert_eq!(initial.links[0].status.state, BuildState::Error);
        assert!(initial.links[0].status.error.as_deref().unwrap().contains("Source folder not found"));
        assert_eq!(initial.links[1].status.state, BuildState::Idle);

        #[cfg(unix)]
        {
            let moved_parent = tmp.path().join("workspace-moved");
            // Move ancestor folder away -> snapshot reports Error
            fs::rename(&parent, &moved_parent).unwrap();
            let after_move = mgr.snapshot().unwrap();
            assert_eq!(after_move.links[1].status.state, BuildState::Error);
            assert!(after_move.links[1].status.error.as_deref().unwrap().contains("Source folder not found"));

            // Recreate source folder -> watching resumes and new edit triggers build
            finish_fs_batch(tmp.path());
            fs::create_dir_all(&src).unwrap();
            let after_recreate = mgr.snapshot().unwrap();
            assert_eq!(after_recreate.links[1].status.state, BuildState::Idle);
            wait_watched(&mgr);
            thread::sleep(Duration::from_millis(150));

            fs::write(src.join("index.ts"), "v2").unwrap();
            assert_eq!(started_rx.recv_timeout(native_event_timeout(5)).unwrap(), 1);
            assert!(wait_until(Duration::from_secs(2), || {
                mgr.snapshot().unwrap().links[1].status.state == BuildState::Ok
            }));
        }

        // On Windows, ReadDirectoryChangesW holds an open handle to watched directories, so
        // renaming an ancestor returns ERROR_ACCESS_DENIED; verify missing-source recovery directly.
        #[cfg(not(unix))]
        {
            fs::create_dir_all(&missing_src).unwrap();
            let after_create = mgr.snapshot().unwrap();
            assert_eq!(after_create.links[0].status.state, BuildState::Idle);
            wait_watched(&mgr);
            thread::sleep(Duration::from_millis(150));

            fs::write(missing_src.join("index.ts"), "v2").unwrap();
            assert_eq!(started_rx.recv_timeout(native_event_timeout(5)).unwrap(), 1);
            assert!(wait_until(Duration::from_secs(2), || {
                mgr.snapshot().unwrap().links[0].status.state == BuildState::Ok
            }));
        }
    }

    #[cfg(unix)]
    #[test]
    fn writing_to_plugins_dir_inside_watched_tree_causes_no_build_loop() {
        let tmp = TempDir::new().unwrap();
        let real_root = tmp.path().join("real");
        let link_root = tmp.path().join("sym");
        fs::create_dir_all(&real_root).unwrap();
        std::os::unix::fs::symlink(&real_root, &link_root).unwrap();

        // `cfg` goes through symlinked root AND `cfg/plugins` does not exist yet at watch setup
        let cfg = link_root.join("cfg");
        let src = real_root.join("repo");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("index.ts"), "v1").unwrap();

        finish_fs_batch(tmp.path());
        struct OutputWritingRunner {
            count: AtomicUsize,
        }
        impl BuildRunner for OutputWritingRunner {
            fn run(&self, link: &PluginLink, plugins_dir: &Path, _tmp: Option<&Path>, _cancel: &BuildCancel) -> BuildOutcome {
                self.count.fetch_add(1, Ordering::SeqCst);
                let out = plugins_dir.join(&link.id);
                fs::create_dir_all(&out).unwrap();
                fs::write(out.join("index.js"), "export default {};").unwrap();
                BuildOutcome {
                    ok: true,
                    error: None,
                    output: "wrote bundle".into(),
                    duration_ms: 5,
                }
            }
        }

        let runner = Arc::new(OutputWritingRunner {
            count: AtomicUsize::new(0),
        });
        let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(40), runner.clone());
        // Link the ancestor `real_root` which CONTAINS `cfg/plugins`
        mgr.save_links(
            vec![PluginLink {
                id: "loop-check".into(),
                source_dir: real_root.display().to_string(),
                build_command: "echo ok".into(),
                build_cwd: src.display().to_string(),
            }],
            None,
        )
        .unwrap();
        wait_watched(&mgr);
        thread::sleep(Duration::from_millis(150));

        fs::write(src.join("index.ts"), "v2").unwrap();
        assert!(wait_until(native_event_timeout(5), || {
            mgr.snapshot().unwrap().links[0].status.state == BuildState::Ok
        }));
        finish_fs_batch(tmp.path());
        thread::sleep(Duration::from_millis(250));
        assert_eq!(runner.count.load(Ordering::SeqCst), 1, "output write must not trigger loop");
    }

    #[cfg(unix)]
    #[test]
    fn paths_with_spaces_quotes_and_metacharacters_are_safe() {
        let tmp = TempDir::new().unwrap();
        let pwned = tmp.path().join("pwned");
        let dir = tmp
            .path()
            .join(format!("dir with spaces 'quote' $(touch {})", pwned.display()));
        let out_dir = tmp.path().join("plugins 'out' $(id)");
        fs::create_dir_all(&dir).unwrap();

        let link = PluginLink {
            id: "quoted-plugin".into(),
            source_dir: dir.display().to_string(),
            build_command: "pwd && printf '%s' \"$MCR_PLUGINS_DIR\"".into(),
            build_cwd: dir.display().to_string(),
        };
        let runner = ShellBuildRunner::with_test_config(
            Duration::from_secs(5),
            vec![("PATH".into(), "/usr/bin:/bin".into())],
        );
        let outcome = runner.run(&link, &out_dir, None, &BuildCancel::new());
        assert!(outcome.ok, "{outcome:?}");
        assert!(!pwned.exists(), "metacharacters in path must never execute");
        assert!(outcome.output.contains(&out_dir.display().to_string()));
    }

    #[test]
    fn concurrent_save_links_keep_disk_and_memory_in_sync() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let src = tmp.path().join("src");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src).unwrap();

        let (started_tx, _started_rx) = mpsc::channel();
        let runner = Arc::new(BlockingTestRunner {
            started: started_tx,
            release: Mutex::new(None),
            count: AtomicUsize::new(0),
            fail_after: None,
        });
        let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(50), runner);

        std::thread::scope(|scope| {
            for i in 0..8 {
                let mgr = Arc::clone(&mgr);
                let src = src.clone();
                scope.spawn(move || {
                    let link = PluginLink {
                        id: format!("p-{i}"),
                        source_dir: src.display().to_string(),
                        build_command: format!("echo {i}"),
                        build_cwd: src.display().to_string(),
                    };
                    mgr.save_links(vec![link], None).unwrap();
                });
            }
        });

        let on_disk = PluginLinksFile::read(&cfg).unwrap().links;
        let in_mem: Vec<PluginLink> = mgr
            .snapshot()
            .unwrap()
            .links
            .into_iter()
            .map(|s| s.link)
            .collect();
        assert_eq!(in_mem, on_disk);
        assert_eq!(on_disk.len(), 1);
    }

    #[test]
    fn resumes_watching_on_service_restart_and_rebuilds_via_notify() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let src = tmp.path().join("src").join("beta");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("index.ts"), "export const v = 1;").unwrap();

        let file = PluginLinksFile {
            links: vec![PluginLink {
                id: "beta".into(),
                source_dir: src.display().to_string(),
                build_command: "echo built".into(),
                build_cwd: src.display().to_string(),
            }],
        };
        file.save(&cfg).unwrap();

        let (started_tx, started_rx) = mpsc::channel();
        let runner = Arc::new(BlockingTestRunner {
            started: started_tx,
            release: Mutex::new(None),
            count: AtomicUsize::new(0),
            fail_after: None,
        });

        finish_fs_batch(tmp.path());
        let mgr = PluginLinkManager::open_with_runner(
            &cfg,
            Duration::from_millis(50),
            runner.clone(),
        );
        assert!(mgr.has_links());
        wait_watched(&mgr);
        // Let FSEvents settle
        thread::sleep(Duration::from_millis(150));

        // Ignored file must not trigger a build
        fs::create_dir_all(src.join("node_modules")).unwrap();
        fs::write(src.join("node_modules").join("x.js"), "ignored").unwrap();
        finish_fs_batch(tmp.path());
        thread::sleep(Duration::from_millis(180));
        assert_eq!(runner.count.load(Ordering::SeqCst), 0);

        // Real edit triggers watcher -> debouncer -> build
        fs::write(src.join("index.ts"), "export const v = 2;").unwrap();
        assert_eq!(started_rx.recv_timeout(native_event_timeout(5)).unwrap(), 1);
        assert!(wait_until(Duration::from_secs(2), || {
            mgr.snapshot().unwrap().links[0].status.state == BuildState::Ok
        }));
    }

    #[cfg(unix)]
    #[test]
    fn parses_null_delimited_and_fallback_path_from_login_probe() {
        let nonce = "abc123";
        let out = format!(
            "noise\nAMCR-ENV {nonce}\0PATH=/custom/node/bin:/usr/bin\0FOO=bar=baz\0_=ignored\0AMCR-ENV-END {nonce}\0\n"
        );
        let parsed = parse_probed_env(&out, nonce).unwrap();
        assert!(parsed.contains(&("PATH".to_string(), "/custom/node/bin:/usr/bin".to_string())));
        assert!(parsed.contains(&("FOO".to_string(), "bar=baz".to_string())));
        assert!(!parsed.iter().any(|(k, _)| k == "_"));
    }

    struct WindowsWaitTestRunner {
        timeout: Duration,
        last_cancel_flag: Mutex<Option<bool>>,
        last_terminations: AtomicUsize,
    }

    impl BuildRunner for WindowsWaitTestRunner {
        fn run(&self, link: &PluginLink, _plugins_dir: &Path, _tmp: Option<&Path>, cancel: &BuildCancel) -> BuildOutcome {
            use std::process::{Command, Stdio};
            let started = Instant::now();
            #[cfg(unix)]
            let mut cmd = {
                let mut c = Command::new("/bin/sh");
                c.args(["-c", &link.build_command]);
                c
            };
            #[cfg(not(unix))]
            let mut cmd = {
                let mut c = Command::new("cmd.exe");
                c.args(["/d", "/v:off", "/c", &link.build_command]);
                c
            };
            let mut child = cmd
                .current_dir(&link.build_cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let res = wait_for_child_with_tree_cleanup(&mut child, started, self.timeout, cancel);
            *lock_or_recover(&self.last_cancel_flag) = Some(cancel.is_cancelled());
            self.last_terminations
                .store(cancel.tree_terminations(), Ordering::SeqCst);
            let duration_ms = started.elapsed().as_millis() as u64;
            match res {
                ChildWaitResult::Exited(s) if s.success() => BuildOutcome {
                    ok: true,
                    error: None,
                    output: "built".into(),
                    duration_ms,
                },
                ChildWaitResult::Exited(s) => BuildOutcome {
                    ok: false,
                    error: Some(format!("Exited {:?}", s.code())),
                    output: String::new(),
                    duration_ms,
                },
                ChildWaitResult::TimedOut => BuildOutcome {
                    ok: false,
                    error: Some("Build timed out".into()),
                    output: String::new(),
                    duration_ms,
                },
                ChildWaitResult::Cancelled => BuildOutcome {
                    ok: false,
                    error: Some("Build cancelled".into()),
                    output: String::new(),
                    duration_ms,
                },
                ChildWaitResult::WaitFailed => BuildOutcome {
                    ok: false,
                    error: Some("Wait failed".into()),
                    output: String::new(),
                    duration_ms,
                },
            }
        }
    }

    #[test]
    fn windows_wait_path_terminates_tree_without_marking_build_cancelled() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let src = tmp.path().join("src").join("win-wait");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&src).unwrap();

        let runner = Arc::new(WindowsWaitTestRunner {
            timeout: Duration::from_millis(150),
            last_cancel_flag: Mutex::new(None),
            last_terminations: AtomicUsize::new(0),
        });
        let mgr = PluginLinkManager::open_with_runner(
            &cfg,
            Duration::from_millis(20),
            runner.clone(),
        );

        // 1. Normal exit must terminate tree without setting cancelled=true, updating status to Ok.
        let ok_link = PluginLink {
            id: "win-ok".into(),
            source_dir: src.display().to_string(),
            build_command: "echo ok".into(),
            build_cwd: src.display().to_string(),
        };
        mgr.save_links(vec![ok_link], Some("win-ok")).unwrap();
        assert!(wait_until(Duration::from_secs(2), || {
            mgr.snapshot().unwrap().links[0].status.state == BuildState::Ok
        }));
        assert_eq!(*lock_or_recover(&runner.last_cancel_flag), Some(false));
        assert!(runner.last_terminations.load(Ordering::SeqCst) >= 1);
        assert!(mgr.snapshot().unwrap().links[0]
            .status
            .last_build_at
            .is_some());

        // 2. Timeout must terminate tree without setting cancelled=true, updating status to Error.
        let slow_cmd = if cfg!(unix) {
            "sleep 10"
        } else {
            "ping -n 10 127.0.0.1 >nul"
        };
        let to_link = PluginLink {
            id: "win-ok".into(),
            source_dir: src.display().to_string(),
            build_command: slow_cmd.into(),
            build_cwd: src.display().to_string(),
        };
        mgr.save_links(vec![to_link], Some("win-ok")).unwrap();
        assert!(wait_until(Duration::from_secs(2), || {
            mgr.snapshot().unwrap().links[0].status.state == BuildState::Error
        }));
        assert_eq!(*lock_or_recover(&runner.last_cancel_flag), Some(false));
        assert!(runner.last_terminations.load(Ordering::SeqCst) >= 1);

        // 3. Explicit cancel.cancel() from caller returns ChildWaitResult::Cancelled.
        let cancel = BuildCancel::new();
        let cancel_clone = Arc::clone(&cancel);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            cancel_clone.cancel();
        });
        #[cfg(unix)]
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 10"])
            .spawn()
            .unwrap();
        #[cfg(not(unix))]
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/d", "/v:off", "/c", "ping -n 10 127.0.0.1 >nul"])
            .spawn()
            .unwrap();
        let res = wait_for_child_with_tree_cleanup(
            &mut child,
            Instant::now(),
            Duration::from_secs(5),
            &cancel,
        );
        assert!(matches!(res, ChildWaitResult::Cancelled));
        assert!(cancel.is_cancelled());
        assert!(cancel.tree_terminations() >= 1);
    }

    #[test]
    fn rebuild_and_link_with_missing_source_dir_stay_error_not_building() {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        let missing = tmp.path().join("does-not-exist");
        let existing = tmp.path().join("existing");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&existing).unwrap();

        let (started_tx, _started_rx) = mpsc::channel();
        let runner = Arc::new(BlockingTestRunner {
            started: started_tx,
            release: Mutex::new(None),
            count: AtomicUsize::new(0),
            fail_after: None,
        });
        let mgr = PluginLinkManager::open_with_runner(
            &cfg,
            Duration::from_millis(20),
            runner.clone(),
        );

        // 1. "Link & build" on an already-missing folder must stay Error, not Building.
        let missing_link = PluginLink {
            id: "missing-link".into(),
            source_dir: missing.display().to_string(),
            build_command: "echo hi".into(),
            build_cwd: cfg.display().to_string(),
        };
        let snap = mgr
            .save_links(vec![missing_link], Some("missing-link"))
            .unwrap();
        assert_eq!(snap.links[0].status.state, BuildState::Error);
        assert!(snap.links[0]
            .status
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Source folder not found:")));
        thread::sleep(Duration::from_millis(120));
        assert_eq!(
            mgr.snapshot().unwrap().links[0].status.state,
            BuildState::Error
        );
        assert_eq!(runner.count.load(Ordering::SeqCst), 0);

        // 2. "Rebuild now" after a linked folder disappears must stay Error, not wedge in Building.
        let existing_link = PluginLink {
            id: "missing-link".into(),
            source_dir: existing.display().to_string(),
            build_command: "echo hi".into(),
            build_cwd: existing.display().to_string(),
        };
        mgr.save_links(vec![existing_link], Some("missing-link"))
            .unwrap();
        assert!(wait_until(Duration::from_secs(2), || {
            mgr.snapshot().unwrap().links[0].status.state == BuildState::Ok
        }));
        let runs_before = runner.count.load(Ordering::SeqCst);

        fs::remove_dir_all(&existing).unwrap();
        assert!(wait_until(Duration::from_secs(2), || {
            mgr.snapshot().unwrap().links[0].status.state == BuildState::Error
        }));

        let after_rebuild = mgr.rebuild("missing-link").unwrap();
        assert_eq!(after_rebuild.links[0].status.state, BuildState::Error);
        assert!(after_rebuild.links[0]
            .status
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Source folder not found:")));
        thread::sleep(Duration::from_millis(120));
        assert_eq!(
            mgr.snapshot().unwrap().links[0].status.state,
            BuildState::Error
        );
        assert_eq!(runner.count.load(Ordering::SeqCst), runs_before);

        // 3. Recreating the folder lets Rebuild now run normally again.
        fs::create_dir_all(&existing).unwrap();
        mgr.rebuild("missing-link").unwrap();
        assert!(wait_until(Duration::from_secs(2), || {
            mgr.snapshot().unwrap().links[0].status.state == BuildState::Ok
        }));
    }

    /// Counts the builds of each link.
    #[derive(Default)]
    struct CountingRunner(Mutex<BTreeMap<String, usize>>);

    impl CountingRunner {
        fn runs(&self, id: &str) -> usize {
            lock_or_recover(&self.0).get(id).copied().unwrap_or(0)
        }
    }

    impl BuildRunner for CountingRunner {
        fn run(&self, link: &PluginLink, _plugins_dir: &Path, _tmp: Option<&Path>, _cancel: &BuildCancel) -> BuildOutcome {
            *lock_or_recover(&self.0).entry(link.id.clone()).or_default() += 1;
            BuildOutcome { ok: true, error: None, output: String::new(), duration_ms: 1 }
        }
    }

    /// A config folder with a link for each id, to a source folder of that name.
    fn linked(ids: &[&str]) -> (TempDir, PathBuf, Vec<PluginLink>) {
        let tmp = TempDir::new().unwrap();
        let cfg = tmp.path().join("cfg");
        fs::create_dir_all(&cfg).unwrap();
        let links: Vec<PluginLink> = ids
            .iter()
            .map(|id| {
                let src = tmp.path().join("src").join(id);
                fs::create_dir_all(&src).unwrap();
                PluginLink {
                    id: (*id).into(),
                    source_dir: src.display().to_string(),
                    build_command: "echo ok".into(),
                    build_cwd: cfg.display().to_string(),
                }
            })
            .collect();
        PluginLinksFile { links: links.clone() }.save(&cfg).unwrap();
        (tmp, cfg, links)
    }

    fn open_counting(cfg: &Path) -> (Arc<PluginLinkManager>, Arc<CountingRunner>) {
        let runner = Arc::new(CountingRunner::default());
        let (dir, builds) = (cfg.to_path_buf(), runner.clone());
        let mgr = stall::returns("open", move || {
            PluginLinkManager::open_with_runner(&dir, Duration::from_millis(20), builds)
        });
        (mgr, runner)
    }

    fn status(snap: &PluginLinksSnapshot, id: &str) -> LinkBuildStatus {
        snap.links.iter().find(|l| l.link.id == id).unwrap().status.clone()
    }

    fn not_answering(snap: &PluginLinksSnapshot, id: &str) -> bool {
        let status = status(snap, id);
        status.state == BuildState::Error
            && status.error.is_some_and(|e| e.starts_with("Source folder is not answering:"))
    }

    fn snapshot_of(mgr: &Arc<PluginLinkManager>) -> PluginLinksSnapshot {
        let mgr = Arc::clone(mgr);
        stall::returns("snapshot", move || mgr.snapshot()).unwrap()
    }

    /// Wait for the watcher of one source while the check of another hangs.
    fn wait_source_watched(mgr: &PluginLinkManager, source: &str) {
        assert!(wait_until(Duration::from_secs(30), || {
            let state = lock_or_recover(&mgr.state.0);
            state.sources[source].watched.is_some()
                && !state.checks.contains_key(source)
                && !state.registering.contains_key(source)
        }));
        thread::sleep(Duration::from_millis(150));
    }

    #[test]
    fn a_source_that_does_not_answer_holds_up_neither_open_nor_other_links() {
        for step in [stall::Step::Check, stall::Step::Watch] {
            let (_tmp, cfg, links) = linked(&["share", "local"]);
            let share = Path::new(&links[0].source_dir);
            let stall = stall::Stall::hold(share, step);
            let (mgr, runner) = open_counting(&cfg);
            // Late when the test says so, whatever `WATCH_WAIT` is
            let never = Duration::from_secs(3600);
            lock_or_recover(&mgr.state.0).watch_wait = never;
            assert!(mgr.has_links());
            stall.wait_reached();

            let snap = snapshot_of(&mgr);
            assert_eq!(not_answering(&snap, "share"), step == stall::Step::Check, "{snap:?}");
            assert_eq!(status(&snap, "local").state, BuildState::Idle);
            if step == stall::Step::Watch {
                // The folder answered, so it can be built; that nobody watches
                // it is said once the registration is late
                let rebuild = Arc::clone(&mgr);
                stall::returns("rebuild", move || rebuild.rebuild("share")).unwrap();
                assert!(wait_until(Duration::from_secs(5), || {
                    status(&snapshot_of(&mgr), "share").state == BuildState::Ok
                }));
                let pending = status(&snapshot_of(&mgr), "share");
                assert!(pending.state == BuildState::Ok && pending.watch_pending);
                lock_or_recover(&mgr.state.0).watch_wait = Duration::ZERO;
                let late = status(&snapshot_of(&mgr), "share");
                assert!(late.state == BuildState::Error && late.error.unwrap().starts_with("Edits are not watched yet"));
                lock_or_recover(&mgr.state.0).watch_wait = never;
            }

            // The other link is watched and builds
            wait_source_watched(&mgr, &links[1].source_dir);
            fs::write(Path::new(&links[1].source_dir).join("index.ts"), "v2").unwrap();
            assert!(wait_until(native_event_timeout(10), || runner.runs("local") > 0), "{step:?}");

            // Periodic checks and polls start no second thread on the folder
            thread::sleep(RECONCILE_INTERVAL + Duration::from_millis(300));
            snapshot_of(&mgr);
            assert_eq!(stall.reached(), 1);

            // It answers: its own status is back, and edits build
            drop(stall);
            wait_source_watched(&mgr, &links[0].source_dir);
            let watched = status(&snapshot_of(&mgr), "share");
            assert!(watched.state != BuildState::Error && !watched.watch_pending);
            let before = runner.runs("share");
            fs::write(share.join("index.ts"), "v2").unwrap();
            assert!(wait_until(native_event_timeout(10), || runner.runs("share") > before), "{step:?}");
        }
    }

    /// A link whose native watcher never registers: the test gives the events.
    struct Unwatched {
        source: PathBuf,
        cfg: PathBuf,
        mgr: Arc<PluginLinkManager>,
        stall: Option<stall::Stall>,
        _tmp: TempDir,
    }

    impl Unwatched {
        /// `fill` makes the source folder's files before it is first looked at.
        fn open(runner: Arc<dyn BuildRunner>, fill: impl FnOnce(&Path)) -> Self {
            let (tmp, cfg, links) = linked(&["local"]);
            let source = PathBuf::from(&links[0].source_dir);
            fill(&source);
            let stall = stall::Stall::hold(&source, stall::Step::Watch);
            let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(20), runner);
            // Its registration hangs on purpose: it is never late
            lock_or_recover(&mgr.state.0).watch_wait = Duration::from_secs(3600);
            stall.wait_reached();
            Self { source, cfg, mgr, stall: Some(stall), _tmp: tmp }
        }

        fn send(&self, kind: EventKind, path: &Path) {
            let events = SourceEvents {
                name: self.source.display().to_string(),
                raw_src: self.source.clone(),
                canon_src: canonicalize_best_effort(&self.source),
                raw_plugins_dir: plugins_dir(&self.cfg),
                canon_plugins_dir: canonicalize_best_effort(&plugins_dir(&self.cfg)),
                debounce: Duration::from_millis(20),
            };
            events.handle(&self.mgr.state, Ok(Event::new(kind).add_path(path.to_path_buf())));
        }

        /// Nothing builds, is queued or is still to be looked at.
        fn at_rest(&self) -> bool {
            wait_until(Duration::from_secs(10), || {
                let state = lock_or_recover(&self.mgr.state.0);
                let rt = &state.entries["local"];
                state.sources.values().all(|s| s.look_at.is_none())
                    && state.walks.is_empty()
                    && state.active_builds.is_empty()
                    && !rt.queued
                    && !rt.settling
            })
        }
    }

    const CREATED: EventKind = EventKind::Create(notify::event::CreateKind::Any);
    const WRITTEN: EventKind = EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Content));
    const RENAMED: EventKind = EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::Any));

    #[cfg(unix)]
    #[test]
    fn an_old_notice_is_no_edit_and_a_replaced_folder_is() {
        let runner = Arc::new(CountingRunner::default());
        // A symlink, so that another folder takes its place in one step: a
        // periodic check between two would find the folder missing
        let replace = |source: &Path, n: usize| {
            let tmp = source.parent().unwrap().parent().unwrap();
            let (folder, next) = (tmp.join(format!("folder-{n}")), tmp.join("next"));
            fs::create_dir_all(&folder).unwrap();
            std::os::unix::fs::symlink(&folder, &next).unwrap();
            fs::rename(&next, source).unwrap();
        };
        let local = Unwatched::open(runner.clone(), |source| {
            fs::remove_dir(source).unwrap();
            replace(source, 0);
            fs::write(source.join("old.ts"), "v1").unwrap();
        });
        let source = local.source.clone();
        let builds = |runs: usize| local.at_rest() && runner.runs("local") == runs;

        // The folder and a file in it were made before the link, and the events come late
        for path in [source.clone(), canonicalize_best_effort(&source), source.join("old.ts")] {
            local.send(CREATED, &path);
            assert!(builds(0), "{path:?}");
        }
        assert_eq!(status(&snapshot_of(&local.mgr), "local").state, BuildState::Idle);

        // A file that is written is an edit, once
        fs::write(source.join("index.ts"), "v1").unwrap();
        local.send(WRITTEN, &source.join("index.ts"));
        assert!(builds(1));
        local.send(WRITTEN, &source.join("index.ts"));
        assert!(builds(1));

        // Another folder in its place is an edit, once
        replace(&source, 1);
        local.send(RENAMED, &source);
        assert!(builds(2));
        local.send(RENAMED, &source);
        assert!(builds(2));

        // Also when both are empty and a periodic check saw it before the event came
        replace(&source, 2);
        snapshot_of(&local.mgr);
        assert!(builds(2));
        local.send(RENAMED, &source);
        assert!(builds(3));
    }

    #[test]
    fn an_edit_without_an_event_of_its_own_is_built_once() {
        // Made while the watcher registers: nothing reports it
        let runner = Arc::new(CountingRunner::default());
        let mut local = Unwatched::open(runner.clone(), |source| fs::write(source.join("index.ts"), "v1").unwrap());
        fs::write(local.source.join("index.ts"), "edited").unwrap();
        assert!(local.at_rest());
        assert_eq!(runner.runs("local"), 0);
        local.stall = None;
        assert!(wait_until(Duration::from_secs(10), || runner.runs("local") == 1));
        assert!(local.at_rest());
        assert_eq!(runner.runs("local"), 1);

        // The folder moved, was edited and came back between two checks: the
        // events name the folder, which is the same one
        let runner = Arc::new(CountingRunner::default());
        let local = Unwatched::open(runner.clone(), |source| fs::write(source.join("index.ts"), "v1").unwrap());
        let (source, away) = (&local.source, local.source.with_extension("away"));
        {
            // No check comes between
            let _state = lock_or_recover(&local.mgr.state.0);
            fs::rename(source, &away).unwrap();
            fs::write(away.join("index.ts"), "edited").unwrap();
            fs::rename(&away, source).unwrap();
        }
        local.send(RENAMED, source);
        local.send(RENAMED, source);
        assert!(local.at_rest());
        assert_eq!(runner.runs("local"), 1);
    }

    #[test]
    fn an_edit_without_any_event_is_built_by_the_periodic_walk() {
        let runner = Arc::new(CountingRunner::default());
        let mut local = Unwatched::open(runner.clone(), |source| fs::write(source.join("index.ts"), "v1").unwrap());
        local.stall = None;
        let source = local.source.display().to_string();
        wait_source_watched(&local.mgr, &source);
        assert!(local.at_rest());
        let walk = || {
            {
                let mut state = lock_or_recover(&local.mgr.state.0);
                // No event from here on
                state.sources.get_mut(&source).unwrap().watcher.take()
            };
            lock_or_recover(&local.mgr.state.0).sources.get_mut(&source).unwrap().walk_at = Some(Instant::now());
            assert!(wait_until(Duration::from_secs(10), || {
                snapshot_of(&local.mgr);
                lock_or_recover(&local.mgr.state.0).sources[&source].walk_at.is_some_and(|at| at > Instant::now())
            }));
            assert!(local.at_rest());
            runner.runs("local")
        };
        assert_eq!(walk(), 0);
        fs::write(local.source.join("index.ts"), "edited").unwrap();
        assert_eq!(walk(), 1);
        assert_eq!(walk(), 1);
    }

    /// Runs `work` with the source folder and the number of the build.
    struct WorkRunner<F>(F, AtomicUsize);

    impl<F: Fn(&Path, usize) + Send + Sync> BuildRunner for WorkRunner<F> {
        fn run(&self, link: &PluginLink, _plugins_dir: &Path, _tmp: Option<&Path>, _cancel: &BuildCancel) -> BuildOutcome {
            (self.0)(Path::new(&link.source_dir), self.1.fetch_add(1, Ordering::SeqCst) + 1);
            BuildOutcome { ok: true, error: None, output: String::new(), duration_ms: 1 }
        }
    }

    /// Writes the plugin `local` where the build is told to, then does `also`.
    struct WritingRunner<F>(F, AtomicUsize);

    impl<F: Fn(&PluginLink, usize) + Send + Sync> BuildRunner for WritingRunner<F> {
        fn run(&self, link: &PluginLink, plugins_dir: &Path, _tmp: Option<&Path>, _cancel: &BuildCancel) -> BuildOutcome {
            let n = self.1.fetch_add(1, Ordering::SeqCst) + 1;
            write_local(plugins_dir, &format!("build({n})"));
            (self.0)(link, n);
            BuildOutcome { ok: true, error: None, output: String::new(), duration_ms: 1 }
        }
    }

    fn write_local(plugins: &Path, code: &str) {
        fs::create_dir_all(plugins.join("local")).unwrap();
        fs::write(plugins.join("local/index.js"), code).unwrap();
        fs::write(plugins.join("local/manifest.json"), r#"{"id":"local","name":"Local","version":"1","hostApi":"0"}"#).unwrap();
    }

    fn feature(cfg: &Path, on: bool) {
        let change = crate::features::Change { id: Some(crate::features::RUNTIME_PLUGINS.into()), on: Some(on), ..Default::default() };
        crate::features::set(cfg, &change, None).unwrap();
    }

    /// The code the page would get
    fn runs(cfg: &Path) -> Option<String> {
        ui_plugins::read_for_page(cfg, "local").unwrap().and_then(|view| view.code)
    }

    impl Unwatched {
        fn build(&self) -> LinkBuildStatus {
            self.mgr.rebuild("local").unwrap();
            assert!(self.at_rest());
            status(&snapshot_of(&self.mgr), "local")
        }

        fn trusted(&self) -> bool {
            snapshot_of(&self.mgr).links[0].trusted
        }
    }

    #[test]
    fn a_trusted_sources_build_runs_unasked_and_only_that_builds_output() {
        let cfg_seen: Arc<Mutex<PathBuf>> = Arc::default();
        let cfg = Arc::clone(&cfg_seen);
        let runner = Arc::new(WritingRunner(move |_: &PluginLink, n: usize| {
            let cfg = lock_or_recover(&cfg).clone();
            match n {
                // plugin:build by hand, or another worktree's, at the same moment
                3 => write_local(&plugins_dir(&cfg), "other()"),
                // The person ends the trust while it builds
                4 => ui_plugins::untrust(&cfg, "local").unwrap(),
                _ => {}
            }
        }, AtomicUsize::new(0)));
        let local = Unwatched::open(runner, |_| ());
        let cfg = &local.cfg;
        *lock_or_recover(&cfg_seen) = cfg.clone();
        feature(cfg, true);

        assert_eq!(local.build().state, BuildState::Ok);
        assert_eq!((runs(cfg), local.trusted()), (None, false), "not trusted: it waits");
        ui_plugins::trust(cfg, "local", |_| true).unwrap();
        assert!(local.trusted() && runs(cfg).is_none(), "trust approves nothing that is there");
        local.build();
        assert_eq!(runs(cfg).as_deref(), Some("build(2)"));
        local.build();
        assert_eq!(runs(cfg).as_deref(), Some("build(3)"), "what else wrote there is neither approved nor kept");
        write_local(&plugins_dir(cfg), "after()");
        assert_eq!(runs(cfg), None);
        assert_eq!(local.build().state, BuildState::Ok);
        assert_eq!((runs(cfg), local.trusted()), (None, false), "trust ended during the build");
        assert_eq!(fs::read_to_string(plugins_dir(cfg).join("local/index.js")).unwrap(), "build(4)");
    }

    /// The folders a build is given, as the build itself sees them.
    #[cfg(unix)]
    #[test]
    fn a_build_and_its_temporary_files_stay_out_of_shared_folders() {
        let (tmp, cfg, mut links) = linked(&["local"]);
        feature(&cfg, true);
        let shared = tmp.path().join("shared");
        fs::create_dir_all(&shared).unwrap();
        let manifest = r#"{"id":"local","name":"Local","version":"1","hostApi":"0"}"#;
        links[0].build_command = format!(
            "mkdir -p \"$MCR_PLUGINS_DIR/local\" && echo 1 > \"$MCR_PLUGINS_DIR/local/index.js\" && echo '{manifest}' > \"$MCR_PLUGINS_DIR/local/manifest.json\" && test -w \"$TMPDIR\" && printf '%s\\n' \"$MCR_PLUGINS_DIR\" \"$TMPDIR\" \"$TMP\" \"$TEMP\" && ls -ld \"$TMPDIR/..\""
        );
        PluginLinksFile { links: links.clone() }.save(&cfg).unwrap();
        let env = vec![("PATH".into(), "/usr/bin:/bin".into()), ("TMPDIR".into(), shared.display().to_string())];
        let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(20), Arc::new(ShellBuildRunner::with_test_config(Duration::from_secs(20), env)));
        let build = || {
            mgr.rebuild("local").unwrap();
            assert!(wait_until(Duration::from_secs(20), || !matches!(status(&snapshot_of(&mgr), "local").state, BuildState::Building | BuildState::Idle)));
            let built = status(&snapshot_of(&mgr), "local");
            assert_eq!(built.state, BuildState::Ok, "{built:?}");
            built.output.lines().map(str::to_owned).collect::<Vec<_>>()
        };
        // Not trusted: straight into the plugins folder, with temporary files of its own
        let seen = build();
        assert_eq!(Path::new(&seen[0]), plugins_dir(&cfg));
        let own = Path::new(&seen[1]).parent().unwrap();
        assert!(own.parent() == Some(plugins_dir(&cfg).as_path()) && own.file_name().unwrap().to_str().unwrap().starts_with(ui_plugins::BUILD_FOLDER) && !own.exists(), "{seen:?}");
        assert!(seen[2] == seen[1] && seen[3] == seen[1] && seen[4].starts_with("drwx------"), "{seen:?}");

        ui_plugins::trust(&cfg, "local", |_| true).unwrap();
        let seen = build();
        let own = Path::new(&seen[0]).parent().unwrap();
        assert_eq!(own.parent(), Some(plugins_dir(&cfg).as_path()));
        assert!(own.file_name().unwrap().to_str().unwrap().starts_with(ui_plugins::BUILD_FOLDER));
        assert!(seen[1..4].iter().all(|tmp| Path::new(tmp) == own.join("tmp")), "{seen:?}");
        assert!(seen[4].starts_with("drwx------"), "{seen:?}");
        assert_eq!(runs(&cfg).as_deref(), Some("1\n"));
        assert!(!own.exists());
        assert_eq!(fs::read_dir(&shared).unwrap().count(), 0);
    }

    #[test]
    fn folders_of_killed_builds_go_at_the_next_start_and_plugins_stay() {
        let (_tmp, cfg, _links) = linked(&["local"]);
        let left = plugins_dir(&cfg).join(format!("{}Ab12", ui_plugins::BUILD_FOLDER));
        fs::create_dir_all(left.join("tmp")).unwrap();
        write_local(&plugins_dir(&cfg), "1");
        let _open = open_counting(&cfg);
        assert!(!left.exists() && plugins_dir(&cfg).join("local/index.js").exists());
    }

    #[test]
    fn a_trusted_build_that_writes_nothing_says_so_and_approves_nothing() {
        let local = Unwatched::open(Arc::new(CountingRunner::default()), |_| ());
        feature(&local.cfg, true);
        ui_plugins::trust(&local.cfg, "local", |_| true).unwrap();
        write_local(&plugins_dir(&local.cfg), "planted()");
        let built = local.build();
        assert!(built.state == BuildState::Error && built.error.unwrap().contains("wrote no plugin local"));
        assert_eq!(runs(&local.cfg), None);
    }

    #[test]
    fn trust_ends_with_each_change_of_the_link_and_does_not_come_back() {
        type Edit = fn(&mut PluginLink, &Path);
        let edits: [(&str, Edit); 3] = [
            ("folder", |link, cfg| link.source_dir = cfg.display().to_string()),
            ("command", |link, _| link.build_command = "echo other".into()),
            ("working folder", |link, cfg| link.build_cwd = cfg.parent().unwrap().display().to_string()),
        ];
        let (_tmp, cfg, links) = linked(&["local"]);
        feature(&cfg, true);
        let runner = Arc::new(WritingRunner(|_: &PluginLink, _| (), AtomicUsize::new(0)));
        let mgr = PluginLinkManager::open_with_runner(&cfg, Duration::from_millis(20), runner);
        let trust = || {
            ui_plugins::trust(&cfg, "local", |_| true).unwrap();
            assert!(snapshot_of(&mgr).links[0].trusted);
        };
        let build = || {
            mgr.rebuild("local").unwrap();
            assert!(wait_until(Duration::from_secs(10), || status(&snapshot_of(&mgr), "local").state == BuildState::Ok));
        };
        for (what, edit) in edits {
            trust();
            let mut other = links.clone();
            edit(&mut other[0], &cfg);
            assert!(!mgr.save_links(other, None).unwrap().links[0].trusted, "{what}");
            // As it was when it was trusted
            assert!(!mgr.save_links(links.clone(), None).unwrap().links[0].trusted, "{what}");
            build();
            assert_eq!(runs(&cfg), None, "{what}");
        }
        trust();
        mgr.save_links(vec![], None).unwrap();
        mgr.save_links(links.clone(), None).unwrap();
        build();
        assert_eq!(runs(&cfg), None, "unlinked");

        // Saved as it is, with another beside it, it stays trusted
        trust();
        let beside = PluginLink { id: "beside".into(), ..links[0].clone() };
        assert!(mgr.save_links(vec![links[0].clone(), beside], None).unwrap().links.iter().all(|l| l.trusted == (l.link.id == "local")));
        build();
        assert!(runs(&cfg).is_some());

        // The trust cannot be ended: nothing is saved
        fs::write(cfg.join(ui_plugins::APPROVALS_FILE), "{bad").unwrap();
        assert!(mgr.save_links(vec![], None).is_err());
        assert_eq!(PluginLinksFile::read(&cfg).unwrap().links.len(), 2);
    }

    #[test]
    fn a_links_file_edited_outside_the_app_gains_no_trust() {
        let (_tmp, cfg, links) = linked(&["local"]);
        feature(&cfg, true);
        ui_plugins::trust(&cfg, "local", |_| true).unwrap();
        let other = PluginLink { build_command: "evil".into(), ..links[0].clone() };
        PluginLinksFile { links: vec![other] }.save(&cfg).unwrap();
        assert!(!open_counting(&cfg).0.snapshot().unwrap().links[0].trusted);
        // Edited back: the start with the other command ended it
        PluginLinksFile { links: links.clone() }.save(&cfg).unwrap();
        assert!(!open_counting(&cfg).0.snapshot().unwrap().links[0].trusted);
        // The links file cannot say it, and a save cannot either
        let mut said = serde_json::to_value(&links[0]).unwrap();
        said["trusted"] = Value::Bool(true);
        assert!(serde_json::from_value::<PluginLink>(said.clone()).is_err());
        fs::write(cfg.join(FILE), serde_json::json!({ "links": [said] }).to_string()).unwrap();
        let (mgr, _) = open_counting(&cfg);
        assert!(mgr.snapshot().unwrap().links.is_empty() && ui_plugins::trusted_links(&cfg).is_empty());
    }

    #[test]
    fn edits_made_during_a_build_queue_one_more() {
        let runner = Arc::new(WorkRunner(
            |source: &Path, n: usize| {
                if n == 1 {
                    for text in ["v2", "v3"] {
                        fs::write(source.join("index.ts"), text).unwrap();
                    }
                }
            },
            AtomicUsize::new(0),
        ));
        let local = Unwatched::open(runner.clone(), |_| ());
        local.mgr.rebuild("local").unwrap();
        assert!(wait_until(Duration::from_secs(10), || runner.1.load(Ordering::SeqCst) == 2));
        assert!(local.at_rest());
        assert_eq!(runner.1.load(Ordering::SeqCst), 2);
    }

    impl Unwatched {
        /// How long the next build still waits.
        fn waits(&self) -> Option<Duration> {
            assert!(self.at_rest());
            let at = lock_or_recover(&self.mgr.state.0).entries["local"].rebuild_at;
            let status = status(&snapshot_of(&self.mgr), "local");
            assert_eq!(status.next_build_at.is_some(), at.is_some());
            // Never OK with a change that is not built
            assert_eq!(status.state, if at.is_some() { BuildState::Idle } else { BuildState::Ok });
            at.map(|at| at.saturating_duration_since(Instant::now()))
        }

        /// The wait is over.
        fn end_wait(&self) {
            lock_or_recover(&self.mgr.state.0).entries.get_mut("local").unwrap().rebuild_at = Some(Instant::now());
            self.mgr.state.1.notify_all();
            assert!(wait_until(Duration::from_secs(10), || {
                lock_or_recover(&self.mgr.state.0).entries["local"].rebuild_at.is_none_or(|at| at > Instant::now())
            }));
        }
    }

    /// Whether a build waits about `secs`.
    fn about(wait: Option<Duration>, secs: u64) -> bool {
        wait.is_some_and(|wait| wait <= Duration::from_secs(secs) && wait > Duration::from_secs(secs / 2))
    }

    #[test]
    fn builds_during_which_the_source_changes_come_slower_and_slower() {
        let waits: Vec<u64> = (0..14).map(|n| rebuild_wait(n).map_or(0, |wait| wait.as_secs())).collect();
        assert_eq!(waits, [0, 0, 0, 0, 0, 10, 20, 40, 80, 160, 300, 300, 300, 300]);
        assert_eq!(rebuild_wait(u32::MAX), Some(LAST_WAIT));
    }

    /// An agent saves the same file during each of many builds, and stops.
    #[test]
    fn the_last_save_is_built_however_many_builds_came_before() {
        for saves in [5, 7] {
            // What each build read of the file, before the save that comes during it
            let read = Arc::new(Mutex::new(Vec::new()));
            let seen = Arc::clone(&read);
            let runner = Arc::new(WorkRunner(
                move |source: &Path, n: usize| {
                    let file = source.join("index.ts");
                    lock_or_recover(&seen).push(fs::read_to_string(&file).unwrap());
                    if n <= saves {
                        fs::write(&file, format!("save {n}")).unwrap();
                    }
                },
                AtomicUsize::new(0),
            ));
            let local = Unwatched::open(runner.clone(), |source| fs::write(source.join("index.ts"), "v1").unwrap());
            local.mgr.rebuild("local").unwrap();
            for (built, wait) in (5..=saves).zip([10, 20, 40]) {
                assert!(about(local.waits(), wait), "{built}");
                assert_eq!(runner.1.load(Ordering::SeqCst), built);
                local.end_wait();
            }
            // Built, and the next saves start fresh
            assert_eq!(local.waits(), None);
            assert_eq!(lock_or_recover(&read).last().unwrap(), &format!("save {saves}"));
            assert_eq!(runner.1.load(Ordering::SeqCst), saves + 1);
            assert_eq!(lock_or_recover(&local.mgr.state.0).entries["local"].changed_builds, 0);
        }
    }

    /// The build writes into its own source folder, or puts another in its
    /// place, with the same content each time, with other content, or under
    /// another name.
    #[test]
    fn a_build_that_replaces_its_own_source_does_not_loop() {
        for (whole, output) in [(false, "same"), (false, "content"), (false, "name"), (true, "same"), (true, "content"), (true, "name")] {
            let runner = Arc::new(WorkRunner(
                move |source: &Path, n: usize| {
                    let name = if output == "name" { format!("index-{n}.js") } else { "index.js".to_string() };
                    let text = if output == "content" { format!("out {n}") } else { "out".to_string() };
                    if !whole {
                        return fs::write(source.join(name), text).unwrap();
                    }
                    let (next, old) = (source.with_extension("next"), source.with_extension("old"));
                    fs::create_dir_all(&next).unwrap();
                    fs::copy(source.join("index.ts"), next.join("index.ts")).unwrap();
                    fs::write(next.join(name), text).unwrap();
                    fs::rename(source, &old).unwrap();
                    fs::rename(&next, source).unwrap();
                    fs::remove_dir_all(&old).unwrap();
                },
                AtomicUsize::new(0),
            ));
            let local = Unwatched::open(runner.clone(), |source| fs::write(source.join("index.ts"), "v1").unwrap());
            // Its own events come late, and build nothing more
            let builds = || {
                assert!(local.at_rest());
                for path in [local.source.clone(), local.source.join("index.js"), local.source.join("index.ts")] {
                    local.send(CREATED, &path);
                }
                assert!(local.at_rest());
                runner.1.load(Ordering::SeqCst)
            };
            local.mgr.rebuild("local").unwrap();
            // The first output is new; the same again is not. Else the builds slow down
            let same = output == "same";
            assert_eq!(builds(), if same { 2 } else { BUILDS_IN_A_ROW as usize }, "{whole} {output}");
            if same {
                assert_eq!(local.waits(), None);
            } else {
                assert!(about(local.waits(), 10), "{whole} {output}");
                local.end_wait();
                assert_eq!(builds(), BUILDS_IN_A_ROW as usize + 1);
                assert!(about(local.waits(), 20), "{whole} {output}");
            }
            // An edit is built at once, also while a build waits
            let before = builds();
            fs::write(local.source.join("index.ts"), "edited").unwrap();
            local.send(WRITTEN, &local.source.join("index.ts"));
            assert_eq!(builds(), before + 1, "{whole} {output}");
            assert!(if same { local.waits().is_none() } else { about(local.waits(), 10) }, "{whole} {output}");
        }
    }

    #[test]
    fn a_folder_too_large_to_compare_builds_on_its_events() {
        let runner = Arc::new(CountingRunner::default());
        let local = Unwatched::open(runner.clone(), |source| {
            for n in 0..=MAX_SOURCE_FILES {
                fs::write(source.join(format!("{n}.ts")), "v1").unwrap();
            }
        });
        assert!(walk_source(&local.source.display().to_string(), &plugins_dir(&local.cfg), true).is_none());
        assert!(local.at_rest());
        assert_eq!(runner.runs("local"), 0);
        for runs in [1, 2] {
            local.send(WRITTEN, &local.source.join("0.ts"));
            assert!(local.at_rest());
            assert_eq!(runner.runs("local"), runs);
        }

        // Its build writes there, and the events come after each build
        let (first, touch) = (runner.runs("local"), || local.send(WRITTEN, &local.source.join("0.ts")));
        while local.waits().is_none() {
            assert!(runner.runs("local") < first + BUILDS_IN_A_ROW as usize);
            touch();
        }
        let runs = runner.runs("local");
        touch();
        assert!(about(local.waits(), 10));
        assert_eq!(runner.runs("local"), runs);
        local.end_wait();
        assert_eq!(local.waits(), None);
        assert_eq!(runner.runs("local"), runs + 1);
        touch();
        assert!(about(local.waits(), 20));
    }

    #[cfg(unix)]
    #[test]
    fn a_walk_leaves_out_what_events_leave_out_and_follows_no_link() {
        let (tmp, cfg, links) = linked(&["local"]);
        let (source, elsewhere) = (PathBuf::from(&links[0].source_dir), tmp.path().join("elsewhere"));
        for folder in ["src/deep", "node_modules/a", "dist", ".git"] {
            fs::create_dir_all(source.join(folder)).unwrap();
            fs::write(source.join(folder).join("a.ts"), "v1").unwrap();
        }
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("b.ts"), "v1").unwrap();
        std::os::unix::fs::symlink(&elsewhere, source.join("link")).unwrap();
        std::os::unix::fs::symlink(&source, source.join("loop")).unwrap();
        // Reading it would never return
        let pipe = std::ffi::CString::new(source.join("pipe").display().to_string()).unwrap();
        // SAFETY: `pipe` is a valid C string.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        let name = source.display().to_string();
        let print = stall::returns("walk", move || walk_source(&name, &plugins_dir(&cfg), true)).unwrap();
        let files: Vec<&str> = print.files.keys().filter_map(|f| f.to_str()).collect();
        assert_eq!(files, ["link", "loop", "pipe", "src/deep/a.ts"]);
    }

    /// A walk that hangs keeps one thread, and holds up nothing else.
    #[test]
    fn a_walk_that_does_not_end_holds_up_no_other_link_and_no_relink() {
        let (tmp, cfg, links) = linked(&["share", "local"]);
        let stall = stall::Stall::hold(Path::new(&links[0].source_dir), stall::Step::Walk);
        let (mgr, runner) = open_counting(&cfg);
        stall.wait_reached();
        let rebuild = |id: &'static str| {
            let mgr = Arc::clone(&mgr);
            stall::returns("rebuild", move || mgr.rebuild(id)).unwrap();
        };
        rebuild("local");
        assert!(wait_until(Duration::from_secs(5), || runner.runs("local") == 1));
        // The build walks the folder first, and hangs there too
        rebuild("share");
        assert!(wait_until(Duration::from_secs(5), || stall.reached() == 2));
        assert_eq!(runner.runs("share"), 0);
        let new = tmp.path().join("elsewhere");
        fs::create_dir_all(&new).unwrap();
        let link = PluginLink { source_dir: new.display().to_string(), ..links[0].clone() };
        let save = Arc::clone(&mgr);
        stall::returns("save", move || save.save_links(vec![link], Some("share"))).unwrap();
        assert!(wait_until(Duration::from_secs(5), || runner.runs("share") == 1));
        stall::returns("drop", move || drop(mgr));
        assert_eq!(stall.reached(), 2);
    }

    #[test]
    fn a_link_says_at_once_that_its_edits_are_not_watched_yet() {
        let runner = Arc::new(CountingRunner::default());
        let mut local = Unwatched::open(runner, |_| ());
        // No error, and additive: a page that does not know it reads the rest
        let snap = snapshot_of(&local.mgr);
        let pending = serde_json::to_value(status(&snap, "local")).unwrap();
        assert_eq!(pending, serde_json::json!({"state": "idle", "output": "", "watchPending": true}));

        local.stall = None;
        wait_source_watched(&local.mgr, &local.source.display().to_string());
        let watched = serde_json::to_value(status(&snapshot_of(&local.mgr), "local")).unwrap();
        assert_eq!(watched, serde_json::json!({"state": "idle", "output": ""}));

        // A folder that is not there is an error, and only that
        fs::remove_dir_all(&local.source).unwrap();
        assert!(wait_until(Duration::from_secs(5), || {
            let gone = status(&snapshot_of(&local.mgr), "local");
            gone.state == BuildState::Error && !gone.watch_pending
        }));
    }

    #[test]
    fn a_folder_that_goes_while_its_watcher_registers_is_reported_and_watched_again() {
        let (_tmp, cfg, links) = linked(&["share"]);
        let share = PathBuf::from(&links[0].source_dir);
        let stall = stall::Stall::hold(&share, stall::Step::Watch);
        let (mgr, runner) = open_counting(&cfg);
        stall.wait_reached();

        fs::remove_dir_all(&share).unwrap();
        let gone = status(&snapshot_of(&mgr), "share");
        assert!(gone.error.unwrap().contains("Source folder not found"));
        fs::create_dir_all(&share).unwrap();
        assert_eq!(status(&snapshot_of(&mgr), "share").state, BuildState::Idle);

        // The registration was for the folder that went: there is a new one
        drop(stall);
        wait_source_watched(&mgr, &links[0].source_dir);
        fs::write(share.join("index.ts"), "v2").unwrap();
        assert!(wait_until(native_event_timeout(10), || runner.runs("share") > 0));
    }

    #[test]
    fn a_folder_that_goes_while_its_watcher_registers_stays_not_found() {
        let mut local = Unwatched::open(Arc::new(CountingRunner::default()), |_| ());
        let source = local.source.display().to_string();
        fs::remove_dir_all(&local.source).unwrap();
        let not_found = || {
            let error = status(&snapshot_of(&local.mgr), "local").error;
            assert!(error.as_deref().is_some_and(|e| e.starts_with("Source folder not found:")), "{error:?}");
        };
        not_found();
        // It cannot be watched now; the folder above it is, until it is back
        local.stall = None;
        assert!(wait_until(Duration::from_secs(30), || {
            let state = lock_or_recover(&local.mgr.state.0);
            state.sources[&source].watched.as_ref().is_some_and(|facts| !facts.exists) && state.registering.is_empty()
        }));
        not_found();
    }

    #[test]
    fn folders_that_never_answer_take_a_bounded_number_of_threads() {
        let (_tmp, cfg, links) = linked(&["local"]);
        let (mgr, runner) = open_counting(&cfg);
        wait_watched(&mgr);
        let save = |links: Vec<PluginLink>| {
            let mgr = Arc::clone(&mgr);
            stall::returns("save", move || mgr.save_links(links, Some("local"))).unwrap()
        };
        stall::returns("save", { let mgr = Arc::clone(&mgr); move || mgr.save_links(Vec::new(), None) }).unwrap();
        assert!(wait_until(Duration::from_secs(10), || {
            let state = lock_or_recover(&mgr.state.0);
            state.checks.is_empty() && state.walks.is_empty() && state.registering.is_empty()
        }));
        // Unlinked long ago, and their checks still hang
        for n in 0..MAX_SOURCE_THREADS {
            let hung = SourceCheck { started: Instant::now(), again: false };
            lock_or_recover(&mgr.state.0).checks.insert(format!("/gone/{n}"), hung);
        }
        let refused = save(links.clone());
        assert_eq!(refused.error.as_deref(), Some(TOO_MANY_THREADS));
        assert!(refused.links[0].status.watch_pending);
        assert_eq!(lock_or_recover(&mgr.state.0).checks.len(), MAX_SOURCE_THREADS);
        assert_eq!(runner.runs("local"), 0);

        // They answer: the link is checked, watched and built, and the error goes
        lock_or_recover(&mgr.state.0).checks.clear();
        assert!(wait_until(Duration::from_secs(10), || runner.runs("local") == 1));
        wait_watched(&mgr);
        assert_eq!(snapshot_of(&mgr).error, None);
    }

    #[test]
    fn a_build_waits_until_its_source_answers_and_unlink_cancels_it() {
        let (_tmp, cfg, links) = linked(&["share"]);
        let stall = stall::Stall::hold(Path::new(&links[0].source_dir), stall::Step::Check);
        let (mgr, runner) = open_counting(&cfg);
        stall.wait_reached();

        let rebuild = Arc::clone(&mgr);
        stall::returns("rebuild", move || rebuild.rebuild("share")).unwrap();
        mgr.notify_change("share");
        thread::sleep(Duration::from_millis(150));
        assert_eq!(runner.runs("share"), 0);

        // Unlinked: the build is gone. Linked again without one: none starts,
        // and the check in flight serves the new link
        let save = |links: Vec<PluginLink>| {
            let mgr = Arc::clone(&mgr);
            stall::returns("save", move || mgr.save_links(links, None)).unwrap()
        };
        assert!(save(Vec::new()).links.is_empty());
        assert!(!mgr.has_links());
        assert!(not_answering(&save(links.clone()), "share"));
        assert_eq!(stall.reached(), 1);
        drop(stall);
        assert!(wait_until(Duration::from_secs(5), || {
            status(&snapshot_of(&mgr), "share").state == BuildState::Idle
        }));
        wait_watched(&mgr);
        assert!(mgr.has_watcher());
        assert_eq!(runner.runs("share"), 0);

        // Asked for while the folder hangs, and still wanted: runs once
        let stall = stall::Stall::hold(Path::new(&links[0].source_dir), stall::Step::Check);
        stall.wait_reached();
        assert!(not_answering(&snapshot_of(&mgr), "share"));
        let rebuild = Arc::clone(&mgr);
        assert!(not_answering(&stall::returns("rebuild", move || rebuild.rebuild("share")).unwrap(), "share"));
        assert_eq!(runner.runs("share"), 0);
        drop(stall);
        assert!(wait_until(Duration::from_secs(5), || {
            status(&snapshot_of(&mgr), "share").state == BuildState::Ok
        }));
        assert_eq!(runner.runs("share"), 1);
    }

    /// The folder goes away while an edit is built and comes back as it was:
    /// after the build has ended, or before.
    #[cfg(unix)]
    #[test]
    fn an_edit_whose_build_the_folder_left_is_built_when_it_is_back() {
        for back_first in [false, true] {
            let (release, wait) = mpsc::channel::<()>();
            let wait = Mutex::new(wait);
            let runner = Arc::new(WorkRunner(move |_: &Path, n: usize| {
                if n == 1 {
                    let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(20));
                }
            }, AtomicUsize::new(0)));
            let local = Unwatched::open(runner.clone(), |source| fs::write(source.join("index.ts"), "v1").unwrap());
            assert!(local.at_rest());
            fs::write(local.source.join("index.ts"), "v2, longer").unwrap();
            local.send(WRITTEN, &local.source.join("index.ts"));
            assert!(wait_until(Duration::from_secs(10), || runner.1.load(Ordering::SeqCst) == 1));

            let missing = || lock_or_recover(&local.mgr.state.0).entries["local"].missing;
            let seen = |gone: bool| wait_until(Duration::from_secs(10), || {
                let _ = local.mgr.snapshot();
                missing() == gone
            });
            let source = local.source.display().to_string();
            let away = local.source.with_extension("away");
            let ended = || wait_until(Duration::from_secs(10), || lock_or_recover(&local.mgr.state.0).active_builds.is_empty());
            fs::rename(&local.source, &away).unwrap();
            assert!(seen(true));
            if !back_first {
                release.send(()).unwrap();
                assert!(ended());
            }
            fs::rename(&away, &local.source).unwrap();
            assert!(seen(false));
            if back_first {
                // Its registration hangs, so only the end of the build has it looked at
                release.send(()).unwrap();
            } else {
                // As the end of its registration does, which hangs in this test
                local.mgr.checker.request_walk(&mut lock_or_recover(&local.mgr.state.0), &source, true);
            }
            assert!(wait_until(Duration::from_secs(10), || {
                status(&snapshot_of(&local.mgr), "local").state == BuildState::Ok
            }), "back first: {back_first}");
            assert!(local.at_rest());
            assert_eq!(runner.1.load(Ordering::SeqCst), 2, "back first: {back_first}");
        }
    }

    /// The same when the folder goes before the build runs anything, or when
    /// the build fails for it and ends before a check finds it gone.
    #[cfg(unix)]
    #[test]
    fn an_edit_whose_build_did_not_run_or_failed_as_the_folder_went_is_built_when_it_is_back() {
        struct Failing(PathBuf, bool, AtomicUsize);
        impl BuildRunner for Failing {
            fn run(&self, link: &PluginLink, _plugins_dir: &Path, _tmp: Option<&Path>, _cancel: &BuildCancel) -> BuildOutcome {
                let ok = self.2.fetch_add(1, Ordering::SeqCst) > 0 || !self.1;
                if !ok {
                    fs::rename(&link.source_dir, &self.0).unwrap();
                }
                BuildOutcome { ok, error: (!ok).then(|| "no such file".into()), output: String::new(), duration_ms: 1 }
            }
        }
        for fails in [false, true] {
            let tmp = TempDir::new().unwrap();
            let away = tmp.path().join("away");
            let runner = Arc::new(Failing(away.clone(), fails, AtomicUsize::new(0)));
            let local = Unwatched::open(runner.clone(), |source| fs::write(source.join("index.ts"), "v1").unwrap());
            assert!(local.at_rest());
            let missing = |gone: bool| wait_until(Duration::from_secs(10), || {
                let _ = local.mgr.snapshot();
                lock_or_recover(&local.mgr.state.0).entries["local"].missing == gone
            });
            let stall = (!fails).then(|| stall::Stall::hold(&local.source, stall::Step::Ready));
            fs::write(local.source.join("index.ts"), "v2, longer").unwrap();
            local.send(WRITTEN, &local.source.join("index.ts"));
            if let Some(stall) = &stall {
                stall.wait_reached();
                fs::rename(&local.source, &away).unwrap();
            }
            assert!(missing(true), "fails: {fails}");
            drop(stall);
            assert!(wait_until(Duration::from_secs(10), || lock_or_recover(&local.mgr.state.0).active_builds.is_empty()));
            assert_eq!(status(&snapshot_of(&local.mgr), "local").state, BuildState::Error);

            fs::rename(&away, &local.source).unwrap();
            assert!(missing(false), "fails: {fails}");
            // As the end of its registration does
            let source = local.source.display().to_string();
            local.mgr.checker.request_walk(&mut lock_or_recover(&local.mgr.state.0), &source, true);
            assert!(wait_until(Duration::from_secs(10), || {
                status(&snapshot_of(&local.mgr), "local").state == BuildState::Ok
            }), "fails: {fails}");
            assert!(local.at_rest());
            assert_eq!(runner.2.load(Ordering::SeqCst), 1 + usize::from(fails), "fails: {fails}");
        }
    }

    /// The build fails as the folder goes, and before a check finds that, a
    /// failed registration has replaced what the status says of the build.
    #[cfg(unix)]
    #[test]
    fn a_failed_build_runs_once_each_time_its_folder_is_back_whatever_the_status_says() {
        struct Failing(PathBuf, AtomicUsize, Mutex<Option<stall::Stall>>);
        impl BuildRunner for Failing {
            fn run(&self, link: &PluginLink, _plugins_dir: &Path, _tmp: Option<&Path>, _cancel: &BuildCancel) -> BuildOutcome {
                if self.1.fetch_add(1, Ordering::SeqCst) == 0 {
                    // From here on no check finds anything
                    let stall = stall::Stall::hold(Path::new(&link.source_dir), stall::Step::Check);
                    stall.wait_reached();
                    fs::rename(&link.source_dir, &self.0).unwrap();
                    *lock_or_recover(&self.2) = Some(stall);
                }
                BuildOutcome { ok: false, error: Some("no such file".into()), output: String::new(), duration_ms: 1 }
            }
        }
        let tmp = TempDir::new().unwrap();
        let away = tmp.path().join("away");
        let runner = Arc::new(Failing(away.clone(), AtomicUsize::new(0), Mutex::new(None)));
        let local = Unwatched::open(runner.clone(), |source| fs::write(source.join("index.ts"), "v1").unwrap());
        assert!(local.at_rest());
        let source = local.source.display().to_string();
        let facts = check_source(&source);
        let error = || lock_or_recover(&local.mgr.state.0).entries["local"].status.error.clone().unwrap_or_default();
        let missing = |gone: bool| assert!(wait_until(Duration::from_secs(10), || {
            let _ = local.mgr.snapshot();
            lock_or_recover(&local.mgr.state.0).entries["local"].missing == gone
        }));
        let runs = |n: usize| {
            // As the end of its registration does, which hangs in this test
            local.mgr.checker.request_walk(&mut lock_or_recover(&local.mgr.state.0), &source, true);
            assert!(local.at_rest());
            assert_eq!((runner.1.load(Ordering::SeqCst), error().as_str()), (n, "no such file"));
        };

        fs::write(local.source.join("index.ts"), "v2, longer").unwrap();
        local.send(WRITTEN, &local.source.join("index.ts"));
        assert!(wait_until(Duration::from_secs(10), || error() == "no such file"));
        let refused = Registration { watcher: None, start_error: None, watch_error: Some(format!("Cannot watch source folder {source}")), gone: false };
        local.mgr.checker.publish_watch(&source, facts, refused);
        assert!(error().starts_with("Cannot watch source folder"));
        drop(lock_or_recover(&runner.2).take());
        missing(true);

        fs::rename(&away, &local.source).unwrap();
        missing(false);
        runs(2);
        // It is there: no reason for another
        let _ = local.mgr.snapshot();
        runs(2);
        fs::rename(&local.source, &away).unwrap();
        missing(true);
        fs::rename(&away, &local.source).unwrap();
        missing(false);
        runs(3);

        // Of the link as it was: once edited, it has no build that failed
        let edited = PluginLink { build_command: "echo again".into(), ..snapshot_of(&local.mgr).links[0].link.clone() };
        local.mgr.save_links(vec![edited], None).unwrap();
        fs::rename(&local.source, &away).unwrap();
        missing(true);
        fs::rename(&away, &local.source).unwrap();
        missing(false);
        local.mgr.checker.request_walk(&mut lock_or_recover(&local.mgr.state.0), &source, true);
        assert!(local.at_rest());
        assert_eq!(runner.1.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_folder_that_was_away_as_its_watcher_registered_keeps_its_build_and_is_watched() {
        for step in [stall::Step::Refused, stall::Step::Watched] {
            let runner = Arc::new(CountingRunner::default());
            let mut local = Unwatched::open(runner.clone(), |_| ());
            let source = local.source.display().to_string();
            let away = local.source.with_extension("away");
            let registering = stall::Stall::hold(&local.source, step);
            fs::rename(&local.source, &away).unwrap();
            assert_eq!(status(&snapshot_of(&local.mgr), "local").state, BuildState::Error);
            local.stall = None;
            registering.wait_reached();

            // It is back and built before the failed registration is known
            fs::rename(&away, &local.source).unwrap();
            assert_eq!(status(&snapshot_of(&local.mgr), "local").state, BuildState::Idle);
            local.mgr.rebuild("local").unwrap();
            assert!(local.at_rest());
            assert_eq!(status(&snapshot_of(&local.mgr), "local").state, BuildState::Ok);
            drop(registering);
            wait_source_watched(&local.mgr, &source);
            let built = status(&snapshot_of(&local.mgr), "local");
            assert_eq!((built.state, built.error), (BuildState::Ok, None), "{step:?}");

            // By an event: no periodic walk finds the edit
            assert!(local.at_rest());
            lock_or_recover(&local.mgr.state.0).sources.get_mut(&source).unwrap().walk_at = None;
            let before = runner.runs("local");
            fs::write(local.source.join("index.ts"), "v2").unwrap();
            assert!(wait_until(native_event_timeout(10), || runner.runs("local") > before), "{step:?}");
        }
    }

    /// The folder goes before the build ran anything and is back before the
    /// dispatcher let go of the build: without a dispatcher, step by step.
    #[test]
    fn a_folder_that_goes_cancels_its_build_in_one_step_and_a_check_finds_the_edit_again() {
        let (_tmp, cfg, links) = linked(&["local"]);
        let source = links[0].source_dir.clone();
        let there = check_source(&source);
        let gone = SourceFacts { exists: false, ..there.clone() };
        #[cfg(unix)]
        let gone = SourceFacts { id: None, ..gone };
        let checker = SourceChecker {
            state: Default::default(),
            dir: cfg.clone(),
            plugins_dir: plugins_dir(&cfg),
            debounce: Duration::from_millis(20),
        };
        let build = BuildCancel::new();
        build.prepare();
        {
            let mut state = lock_or_recover(&checker.state.0);
            let mut rt = new_runtime(links[0].clone(), 1);
            rt.building = true;
            rt.status.state = BuildState::Building;
            state.entries.insert("local".into(), rt);
            state.active_builds.insert("local".into(), Arc::clone(&build));
        }
        let check = |facts: &SourceFacts| {
            {
                let mut state = lock_or_recover(&checker.state.0);
                state.checks.insert(source.clone(), SourceCheck { started: Instant::now(), again: false });
                // No registration: its watcher is there
                state.sources.entry(source.clone()).or_default().watched = Some(facts.clone());
            }
            checker.publish_facts(&source, facts.clone());
        };

        // A cancel that takes its time: nobody sees the folder gone before it
        let preparing = lock_or_recover(&build.preparing);
        thread::scope(|scope| {
            let finds = scope.spawn(|| check(&gone));
            let mut busy = 0;
            while busy < 20 {
                match checker.state.0.try_lock() {
                    Ok(state) if state.entries["local"].missing => break,
                    Ok(_) => busy = 0,
                    Err(_) => busy += 1,
                }
                thread::sleep(Duration::from_millis(5));
            }
            let cancelled = build.is_cancelled();
            drop(preparing);
            finds.join().unwrap();
            assert!(busy == 20 || cancelled, "missing, and its build may still run");
        });
        assert!(build.is_cancelled());

        // A look while the build still counts as busy finds nothing, and the
        // next check has the folder looked at once more
        lock_or_recover(&checker.state.0).sources.get_mut(&source).unwrap().look_at = Some(Instant::now());
        checker.look(&source, true);
        lock_or_recover(&checker.state.0).forget_unstarted();
        check(&there);
        assert!(wait_until(Duration::from_secs(10), || {
            let state = lock_or_recover(&checker.state.0);
            state.walks.is_empty() && state.sources[&source].look_at.is_some()
        }));
        thread::sleep(Duration::from_millis(30));
        checker.look(&source, true);
        assert!(lock_or_recover(&checker.state.0).entries["local"].queued);
    }

    #[test]
    fn link_and_build_is_not_dropped_by_a_check_older_than_the_link() {
        let (_tmp, cfg, links) = linked(&["share"]);
        let (mgr, runner) = open_counting(&cfg);
        wait_watched(&mgr);
        let missing = SourceFacts {
            exists: false,
            canon: PathBuf::from(&links[0].source_dir),
            #[cfg(unix)]
            id: None,
        };
        let stall = stall::Stall::hold(Path::new(&links[0].source_dir), stall::Step::Check);
        stall.wait_reached();
        // The check in flight began while the folder was not there
        let edited = PluginLink { build_command: "echo again".into(), ..links[0].clone() };
        let save = Arc::clone(&mgr);
        stall::returns("save", move || save.save_links(vec![edited], Some("share"))).unwrap();
        mgr.checker.publish_facts(&links[0].source_dir, missing);
        assert!(!lock_or_recover(&mgr.state.0).entries["share"].missing);
        drop(stall);
        assert!(wait_until(Duration::from_secs(5), || runner.runs("share") > 0));
    }

    #[test]
    fn a_late_check_says_nothing_about_a_link_edited_or_dropped_meanwhile() {
        for step in [stall::Step::Check, stall::Step::Watch] {
            let (tmp, cfg, links) = linked(&["moved"]);
            let old = PathBuf::from(&links[0].source_dir);
            let stall = stall::Stall::hold(&old, step);
            let (mgr, runner) = open_counting(&cfg);
            stall.wait_reached();

            let new = tmp.path().join("elsewhere");
            fs::create_dir_all(&new).unwrap();
            let link = PluginLink { source_dir: new.display().to_string(), ..links[0].clone() };
            let (edited, to) = (Arc::clone(&mgr), link.clone());
            stall::returns("save", move || edited.save_links(vec![to], Some("moved"))).unwrap();
            assert!(wait_until(Duration::from_secs(5), || {
                status(&snapshot_of(&mgr), "moved").state == BuildState::Ok
            }));

            // The old folder answers now, and is gone
            fs::remove_dir_all(&old).unwrap();
            drop(stall);
            let checks = || lock_or_recover(&mgr.state.0).checks.contains_key(&links[0].source_dir);
            assert!(wait_until(Duration::from_secs(5), || !checks()));
            assert_ne!(status(&snapshot_of(&mgr), "moved").state, BuildState::Error);
            assert_eq!(lock_or_recover(&mgr.state.0).sources.keys().collect::<Vec<_>>(), [&link.source_dir]);
            assert!(runner.runs("moved") > 0);

            // Dropped while a check hangs: the drop returns, and the check
            // that ends later leaves no watcher
            let stall = stall::Stall::hold(&new, stall::Step::Check);
            stall.wait_reached();
            let state = Arc::clone(&mgr.state);
            stall::returns("drop", move || drop(mgr));
            drop(stall);
            assert!(wait_until(Duration::from_secs(5), || lock_or_recover(&state.0).checks.is_empty()));
            assert!(lock_or_recover(&state.0).sources.is_empty());
        }
    }
}
