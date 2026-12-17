//! Linked plugin sources rebuilt by the harness service (MCR-610).
//!
//! - **The file.** `plugin-links.json` in the config dir, written atomically
//!   only from the app through the service's `plugin_links` op (never exposed
//!   to MCP/agent tools). Each link stores `{ id, sourceDir, buildCommand,
//!   buildCwd }`.
//! - **Watch & build.** The `--harness` service owns the recursive `notify`
//!   watcher (300 ms debounce per plugin id), ignoring `node_modules`, `dist`,
//!   `.git`, temp files, and the output `plugins/` directory. Builds run in the
//!   operator's login-shell environment with `MCR_PLUGINS_DIR` pointing at
//!   `<config_dir>/plugins`. At most one build runs per plugin at a time, and
//!   edits during an active build queue at most one follow-up build.

use crate::inference::Unreadable;
use crate::ui_plugins::{is_valid_plugin_id, plugins_dir};
use notify::event::ModifyKind;
use notify::{Config as NotifyConfig, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) const FILE: &str = "plugin-links.json";
const MAX_FILE: u64 = 256 * 1024;
const MAX_LINKS: usize = 32;
const MAX_PATH: usize = 1024;
const MAX_COMMAND: usize = 1024;
pub(crate) const MAX_OUTPUT_LINES: usize = 40;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(300);
const BUILD_TIMEOUT: Duration = Duration::from_secs(120);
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
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LinkSnapshot {
    #[serde(flatten)]
    pub link: PluginLink,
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

pub trait BuildRunner: Send + Sync {
    fn run(&self, link: &PluginLink, plugins_dir: &Path) -> BuildOutcome;
}

impl PluginLinksFile {
    pub fn validate(&self) -> Result<(), String> {
        if self.links.len() > MAX_LINKS {
            return Err(format!("At most {MAX_LINKS} linked plugin sources"));
        }
        let mut seen_ids = BTreeSet::new();
        for link in &self.links {
            if !is_valid_plugin_id(&link.id) {
                return Err(format!("Invalid plugin id {:?}", link.id));
            }
            if !seen_ids.insert(link.id.as_str()) {
                return Err(format!("Plugin {:?} is linked twice", link.id));
            }
            validate_abs_path("Source folder", &link.source_dir)?;
            validate_abs_path("Working folder", &link.build_cwd)?;
            let cmd = link.build_command.trim();
            if cmd.is_empty()
                || link.build_command.len() > MAX_COMMAND
                || link.build_command.chars().any(char::is_control)
            {
                return Err(format!(
                    "Plugin {:?}: build command must be 1..={MAX_COMMAND} single-line characters",
                    link.id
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
        serde_json::from_slice::<Self>(&bytes)
            .map_err(|e| e.to_string())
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

fn validate_abs_path(label: &str, value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > MAX_PATH
        || value.chars().any(char::is_control)
        || !Path::new(value).is_absolute()
    {
        return Err(format!(
            "{label} {value:?}: an absolute path of at most {MAX_PATH} characters"
        ));
    }
    Ok(())
}

/// Resolve initial id and build command defaults from a picked plugin source folder.
pub fn resolve_link_defaults(source_dir: &Path) -> LinkDefaults {
    let canon_source = dunce::canonicalize(source_dir).unwrap_or_else(|_| source_dir.to_path_buf());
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

/// Returns `true` when a filesystem event path should not trigger a rebuild.
pub fn should_ignore_event_path(
    canon_source: &Path,
    raw_source: &Path,
    canon_plugins_dir: Option<&Path>,
    raw_plugins_dir: &Path,
    event_path: &Path,
) -> bool {
    if event_path.starts_with(raw_plugins_dir)
        || canon_plugins_dir.is_some_and(|p| event_path.starts_with(p))
    {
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

#[derive(Default)]
pub struct ShellBuildRunner {
    #[cfg(unix)]
    env_cache: Mutex<EnvCache>,
}

impl ShellBuildRunner {
    #[cfg(unix)]
    fn resolved_env(&self, force_refresh: bool) -> (Vec<(String, String)>, bool) {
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
fn run_shell_command_once(
    link: &PluginLink,
    plugins_dir: &Path,
    env: &[(String, String)],
) -> (Option<i32>, BuildOutcome) {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let started = Instant::now();
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(&link.build_command)
        .current_dir(&link.build_cwd)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .env("MCR_PLUGINS_DIR", plugins_dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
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
    let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let out_reader = child
        .stdout
        .take()
        .map(|pipe| spawn_pipe_reader(pipe, Arc::clone(&buf)));
    let err_reader = child
        .stderr
        .take()
        .map(|pipe| spawn_pipe_reader(pipe, Arc::clone(&buf)));

    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() >= BUILD_TIMEOUT {
                    timed_out = true;
                    // SAFETY: `pid` is the leader of process group `pid` created via `process_group(0)` and not yet reaped.
                    unsafe { libc::killpg(pid, libc::SIGKILL) };
                    break child.wait().ok();
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break None,
        }
    };

    if let Some(h) = out_reader {
        let _ = h.join();
    }
    if let Some(h) = err_reader {
        let _ = h.join();
    }

    let raw = buf
        .lock()
        .map(|guard| String::from_utf8_lossy(&guard).into_owned())
        .unwrap_or_default();
    let output = strip_ansi_and_tail_lines(&raw, MAX_OUTPUT_LINES);
    let duration_ms = started.elapsed().as_millis() as u64;

    if timed_out {
        return (
            None,
            BuildOutcome {
                ok: false,
                error: Some(format!("Build timed out after {}s", BUILD_TIMEOUT.as_secs())),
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

#[cfg(not(unix))]
fn run_shell_command_windows(link: &PluginLink, plugins_dir: &Path) -> BuildOutcome {
    use std::process::{Command, Stdio};

    let started = Instant::now();
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/d", "/v:off", "/c", &link.build_command])
        .current_dir(&link.build_cwd)
        .env("MCR_PLUGINS_DIR", plugins_dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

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

    let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let out_reader = child
        .stdout
        .take()
        .map(|pipe| spawn_pipe_reader(pipe, Arc::clone(&buf)));
    let err_reader = child
        .stderr
        .take()
        .map(|pipe| spawn_pipe_reader(pipe, Arc::clone(&buf)));

    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() >= BUILD_TIMEOUT {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait().ok();
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break None,
        }
    };

    if let Some(h) = out_reader {
        let _ = h.join();
    }
    if let Some(h) = err_reader {
        let _ = h.join();
    }

    let raw = buf
        .lock()
        .map(|guard| String::from_utf8_lossy(&guard).into_owned())
        .unwrap_or_default();
    let output = strip_ansi_and_tail_lines(&raw, MAX_OUTPUT_LINES);
    let duration_ms = started.elapsed().as_millis() as u64;

    if timed_out {
        BuildOutcome {
            ok: false,
            error: Some(format!("Build timed out after {}s", BUILD_TIMEOUT.as_secs())),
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

fn spawn_pipe_reader<R: Read + Send + 'static>(
    mut pipe: R,
    buf: Arc<Mutex<Vec<u8>>>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut guard = match buf.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    if guard.len() < MAX_OUTPUT_BYTES {
                        let take = (MAX_OUTPUT_BYTES - guard.len()).min(n);
                        guard.extend_from_slice(&chunk[..take]);
                    }
                }
            }
        }
    })
}

impl BuildRunner for ShellBuildRunner {
    fn run(&self, link: &PluginLink, plugins_dir: &Path) -> BuildOutcome {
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
            let (code, outcome) = run_shell_command_once(link, plugins_dir, &env);
            if !outcome.ok && code == Some(127) && from_cache {
                self.invalidate_cache();
                let (fresh_env, _) = self.resolved_env(true);
                return run_shell_command_once(link, plugins_dir, &fresh_env).1;
            }
            outcome
        }
        #[cfg(not(unix))]
        {
            run_shell_command_windows(link, plugins_dir)
        }
    }
}

struct PluginRuntime {
    link: PluginLink,
    canon_source: PathBuf,
    debounce_until: Option<Instant>,
    building: bool,
    queued: bool,
    generation: u64,
    status: LinkBuildStatus,
}

#[derive(Default)]
struct ManagerState {
    entries: BTreeMap<String, PluginRuntime>,
    next_generation: u64,
    load_error: Option<String>,
    stopped: bool,
}

/// Long-lived manager owned by the `--harness` service: watches linked source
/// folders, debounces edits, serializes builds per plugin with one queued
/// follow-up, and serves status snapshots to the app.
pub struct PluginLinkManager {
    dir: PathBuf,
    plugins_dir: PathBuf,
    debounce: Duration,
    runner: Arc<dyn BuildRunner>,
    state: Arc<(Mutex<ManagerState>, Condvar)>,
    watcher: Mutex<Option<RecommendedWatcher>>,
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
        let mut initial = ManagerState::default();
        match PluginLinksFile::read(dir) {
            Ok(file) => {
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

        let mgr = Arc::new(Self {
            dir: dir.to_path_buf(),
            plugins_dir: plugins_dir(dir),
            debounce,
            runner,
            state: Arc::new((Mutex::new(initial), Condvar::new())),
            watcher: Mutex::new(None),
            dispatcher: Mutex::new(None),
        });

        let handle = spawn_dispatcher(
            Arc::clone(&mgr.state),
            Arc::clone(&mgr.runner),
            mgr.plugins_dir.clone(),
        );
        if let Ok(mut guard) = mgr.dispatcher.lock() {
            *guard = Some(handle);
        }
        mgr.sync_watcher();
        mgr
    }

    pub fn has_links(&self) -> bool {
        let (lock, _) = &*self.state;
        let state = lock_or_recover(lock);
        !state.entries.is_empty()
    }

    pub fn snapshot(&self) -> Result<PluginLinksSnapshot, String> {
        if let Err(Unreadable::Io(err)) = PluginLinksFile::read(&self.dir) {
            return Err(err);
        }
        let (lock, _) = &*self.state;
        let state = lock_or_recover(lock);
        Ok(snapshot_from(&state))
    }

    pub fn save_links(
        &self,
        links: Vec<PluginLink>,
        rebuild_id: Option<&str>,
    ) -> Result<PluginLinksSnapshot, String> {
        let file = PluginLinksFile { links };
        file.save(&self.dir)?;

        {
            let (lock, cvar) = &*self.state;
            let mut state = lock_or_recover(lock);
            state.load_error = None;
            let mut next_entries = BTreeMap::new();

            for link in file.links {
                let id = link.id.clone();
                if let Some(mut existing) = state.entries.remove(&id) {
                    if existing.link == link {
                        next_entries.insert(id, existing);
                    } else {
                        state.next_generation += 1;
                        existing.link = link;
                        existing.canon_source = canonical_or_raw(&existing.link.source_dir);
                        existing.generation = state.next_generation;
                        existing.debounce_until = None;
                        existing.queued = false;
                        existing.building = false;
                        existing.status = initial_status_for(&existing.link.source_dir);
                        next_entries.insert(id, existing);
                    }
                } else {
                    state.next_generation += 1;
                    let runtime = new_runtime(link, state.next_generation);
                    next_entries.insert(id, runtime);
                }
            }
            state.entries = next_entries;

            if let Some(id) = rebuild_id {
                trigger_rebuild_locked(&mut state, id)?;
            }
            cvar.notify_all();
        }

        self.sync_watcher();
        self.snapshot()
    }

    pub fn rebuild(&self, id: &str) -> Result<PluginLinksSnapshot, String> {
        if !is_valid_plugin_id(id) {
            return Err(format!("Invalid plugin id {id:?}"));
        }
        {
            let (lock, cvar) = &*self.state;
            let mut state = lock_or_recover(lock);
            trigger_rebuild_locked(&mut state, id)?;
            cvar.notify_all();
        }
        self.snapshot()
    }

    #[cfg(test)]
    pub fn notify_change(&self, id: &str) {
        let (lock, cvar) = &*self.state;
        let mut state = lock_or_recover(lock);
        if state.stopped {
            return;
        }
        if let Some(rt) = state.entries.get_mut(id) {
            rt.debounce_until = Some(Instant::now() + self.debounce);
            cvar.notify_all();
        }
    }

    fn sync_watcher(&self) {
        let sources: Vec<(String, PathBuf, PathBuf)> = {
            let (lock, _) = &*self.state;
            let state = lock_or_recover(lock);
            state
                .entries
                .values()
                .map(|rt| {
                    (
                        rt.link.id.clone(),
                        PathBuf::from(&rt.link.source_dir),
                        rt.canon_source.clone(),
                    )
                })
                .collect()
        };

        let mut watcher_guard = lock_or_recover(&self.watcher);
        // Drop previous watcher before creating a new one (and skip spawning any watcher when there are no links).
        *watcher_guard = None;
        if sources.is_empty() {
            return;
        }

        let state_ref = Arc::clone(&self.state);
        let debounce = self.debounce;
        let raw_plugins_dir = self.plugins_dir.clone();
        let canon_plugins_dir = dunce::canonicalize(&self.plugins_dir).ok();
        let match_sources = sources.clone();

        let Ok(mut watcher) = RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                let Ok(event) = res else { return };
                let relevant = match event.kind {
                    EventKind::Create(_) | EventKind::Remove(_) => true,
                    EventKind::Modify(ModifyKind::Metadata(_)) => false,
                    EventKind::Modify(_) => true,
                    _ => false,
                };
                if !relevant {
                    return;
                }
                let mut matched_ids = BTreeSet::new();
                for event_path in &event.paths {
                    for (id, raw_src, canon_src) in &match_sources {
                        if !should_ignore_event_path(
                            canon_src,
                            raw_src,
                            canon_plugins_dir.as_deref(),
                            &raw_plugins_dir,
                            event_path,
                        ) {
                            matched_ids.insert(id.clone());
                        }
                    }
                }
                if matched_ids.is_empty() {
                    return;
                }
                let (lock, cvar) = &*state_ref;
                let mut state = lock_or_recover(lock);
                if state.stopped {
                    return;
                }
                let deadline = Instant::now() + debounce;
                for id in matched_ids {
                    if let Some(rt) = state.entries.get_mut(&id) {
                        rt.debounce_until = Some(deadline);
                    }
                }
                cvar.notify_all();
            },
            NotifyConfig::default(),
        ) else {
            return;
        };

        for (id, raw_src, canon_src) in &sources {
            let target = if canon_src.is_dir() {
                canon_src.as_path()
            } else {
                raw_src.as_path()
            };
            if let Err(err) = watcher.watch(target, RecursiveMode::Recursive) {
                let (lock, _) = &*self.state;
                let mut state = lock_or_recover(lock);
                if let Some(rt) = state.entries.get_mut(id) {
                    rt.status.state = BuildState::Error;
                    rt.status.error = Some(format!(
                        "Cannot watch source folder {}: {err}",
                        raw_src.display()
                    ));
                }
            }
        }

        *watcher_guard = Some(watcher);
    }
}

impl Drop for PluginLinkManager {
    fn drop(&mut self) {
        if let Ok(mut w) = self.watcher.lock() {
            *w = None;
        }
        {
            let (lock, cvar) = &*self.state;
            let mut state = lock_or_recover(lock);
            state.stopped = true;
            cvar.notify_all();
        }
        if let Ok(mut guard) = self.dispatcher.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

fn new_runtime(link: PluginLink, generation: u64) -> PluginRuntime {
    let canon_source = canonical_or_raw(&link.source_dir);
    let status = initial_status_for(&link.source_dir);
    PluginRuntime {
        link,
        canon_source,
        debounce_until: None,
        building: false,
        queued: false,
        generation,
        status,
    }
}

fn initial_status_for(source_dir: &str) -> LinkBuildStatus {
    if Path::new(source_dir).is_dir() {
        LinkBuildStatus::default()
    } else {
        LinkBuildStatus {
            state: BuildState::Error,
            error: Some(format!("Source folder not found: {source_dir}")),
            ..LinkBuildStatus::default()
        }
    }
}

fn canonical_or_raw(path: &str) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path))
}

fn trigger_rebuild_locked(state: &mut ManagerState, id: &str) -> Result<(), String> {
    let rt = state
        .entries
        .get_mut(id)
        .ok_or_else(|| format!("Plugin {id:?} is not linked"))?;
    rt.debounce_until = None;
    rt.queued = true;
    Ok(())
}

fn snapshot_from(state: &ManagerState) -> PluginLinksSnapshot {
    PluginLinksSnapshot {
        links: state
            .entries
            .values()
            .map(|rt| LinkSnapshot {
                link: rt.link.clone(),
                status: rt.status.clone(),
            })
            .collect(),
        error: state.load_error.clone(),
    }
}

fn spawn_dispatcher(
    state_ref: Arc<(Mutex<ManagerState>, Condvar)>,
    runner: Arc<dyn BuildRunner>,
    plugins_dir: PathBuf,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let (lock, cvar) = &*state_ref;
        loop {
            let to_run: Vec<(String, u64, PluginLink)> = {
                let mut state = lock_or_recover(lock);
                loop {
                    if state.stopped {
                        return;
                    }
                    let now = Instant::now();
                    let mut ready = Vec::new();
                    let mut next_deadline: Option<Instant> = None;

                    for (id, rt) in state.entries.iter_mut() {
                        if let Some(deadline) = rt.debounce_until {
                            if deadline <= now {
                                rt.debounce_until = None;
                                if rt.building {
                                    rt.queued = true;
                                } else {
                                    rt.building = true;
                                    rt.queued = false;
                                    rt.status.state = BuildState::Building;
                                    ready.push((id.clone(), rt.generation, rt.link.clone()));
                                }
                            } else {
                                next_deadline =
                                    Some(next_deadline.map_or(deadline, |cur| cur.min(deadline)));
                            }
                        } else if !rt.building && rt.queued {
                            rt.queued = false;
                            rt.building = true;
                            rt.status.state = BuildState::Building;
                            ready.push((id.clone(), rt.generation, rt.link.clone()));
                        }
                    }

                    if !ready.is_empty() {
                        break ready;
                    }

                    match next_deadline {
                        None => {
                            state = match cvar.wait(state) {
                                Ok(g) => g,
                                Err(p) => p.into_inner(),
                            };
                        }
                        Some(deadline) => {
                            let wait_for = deadline.saturating_duration_since(Instant::now());
                            if !wait_for.is_zero() {
                                let (g, _) = match cvar.wait_timeout(state, wait_for) {
                                    Ok(res) => res,
                                    Err(p) => p.into_inner(),
                                };
                                state = g;
                            }
                        }
                    }
                }
            };

            for (id, generation, link) in to_run {
                let state_clone = Arc::clone(&state_ref);
                let runner_clone = Arc::clone(&runner);
                let plugins_dir_clone = plugins_dir.clone();
                thread::spawn(move || {
                    let outcome = runner_clone.run(&link, &plugins_dir_clone);
                    let (lock, cvar) = &*state_clone;
                    let mut state = lock_or_recover(lock);
                    if let Some(rt) = state.entries.get_mut(&id) {
                        if rt.generation == generation {
                            rt.building = false;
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
                            };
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use tempfile::TempDir;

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

    #[test]
    fn store_roundtrip_atomic_and_rejects_invalid_or_unreadable() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();

        assert_eq!(PluginLinksFile::read(dir).unwrap(), PluginLinksFile::default());

        let file = PluginLinksFile {
            links: vec![PluginLink {
                id: "rex-mode".into(),
                source_dir: "/tmp/repo/plugins/rex-mode".into(),
                build_command: "npm run plugin:build rex-mode".into(),
                build_cwd: "/tmp/repo".into(),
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
                id: "rex-mode".into(),
                source_dir: "/tmp/repo/plugins/rex-mode".into(),
                build_command: "echo hi\necho bye".into(),
                build_cwd: "/tmp/repo".into(),
            }],
        };
        assert!(bad_cmd.validate().is_err());

        let bad_rel = PluginLinksFile {
            links: vec![PluginLink {
                id: "rex-mode".into(),
                source_dir: "relative/path".into(),
                build_command: "npm run plugin:build rex-mode".into(),
                build_cwd: "/tmp/repo".into(),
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
        let plugin = repo.join("plugins").join("custom-ui");
        fs::create_dir_all(&plugin).unwrap();

        fs::write(
            repo.join("package.json"),
            r#"{"name":"app","scripts":{"plugin:build":"node scripts/build-plugin.mjs build"}}"#,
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
    fn ignores_generated_and_temp_paths_and_tails_ansi_output() {
        let canon_src = Path::new("/private/tmp/repo/plugins/rex-mode");
        let raw_src = Path::new("/tmp/repo/plugins/rex-mode");
        let canon_out = Path::new("/private/tmp/cfg/plugins");
        let raw_out = Path::new("/tmp/cfg/plugins");

        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/rex-mode/node_modules/pkg/index.js")
        ));
        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/rex-mode/dist/index.js")
        ));
        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/rex-mode/.git/index")
        ));
        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/rex-mode/.index.css.tmp")
        ));
        assert!(should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/cfg/plugins/rex-mode/index.js")
        ));
        assert!(!should_ignore_event_path(
            canon_src,
            raw_src,
            Some(canon_out),
            raw_out,
            Path::new("/tmp/repo/plugins/rex-mode/rex-mode.css")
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

    struct BlockingTestRunner {
        started: mpsc::Sender<usize>,
        release: Mutex<Option<mpsc::Receiver<()>>>,
        count: AtomicUsize,
        fail_after: Option<usize>,
    }

    impl BuildRunner for BlockingTestRunner {
        fn run(&self, link: &PluginLink, _plugins_dir: &Path) -> BuildOutcome {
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

        let mgr = PluginLinkManager::open_with_runner(
            &cfg,
            Duration::from_millis(50),
            runner.clone(),
        );
        assert!(mgr.has_links());
        // Let FSEvents settle
        thread::sleep(Duration::from_millis(150));

        // Ignored file must not trigger a build
        fs::create_dir_all(src.join("node_modules")).unwrap();
        fs::write(src.join("node_modules").join("x.js"), "ignored").unwrap();
        thread::sleep(Duration::from_millis(180));
        assert_eq!(runner.count.load(Ordering::SeqCst), 0);

        // Real edit triggers watcher -> debouncer -> build
        fs::write(src.join("index.ts"), "export const v = 2;").unwrap();
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(5)).unwrap(), 1);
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
}
