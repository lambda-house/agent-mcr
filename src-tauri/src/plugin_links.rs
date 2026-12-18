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
//! - **Lifecycle & safety.** Builds run in an isolated process group (Unix) or
//!   Job Object (Windows) that is terminated on leader exit, timeout, unlink,
//!   command edit, or manager drop. Output keeps the last 256 KiB (40 lines).
//!   Deleted or moved source folders are reported as errors and reattached
//!   automatically when recreated.

use crate::inference::Unreadable;
use crate::ui_plugins::{is_valid_plugin_id, plugins_dir};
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
const MAX_PATH: usize = 1024;
const MAX_COMMAND: usize = 1024;
pub(crate) const MAX_OUTPUT_LINES: usize = 40;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(300);
const BUILD_TIMEOUT: Duration = Duration::from_secs(120);
const RECONCILE_INTERVAL: Duration = Duration::from_secs(2);
const DROP_WAIT: Duration = Duration::from_secs(5);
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
    #[cfg(test)]
    tree_terminations: std::sync::atomic::AtomicUsize,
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
            // SAFETY: `pgid` is cleared before `wait()` reaps the leader, so this group still exists or is a zombie awaiting our own wait.
            unsafe { libc::killpg(pgid, libc::SIGKILL) };
        }
        #[cfg(windows)]
        if let Some(job) = lock_or_recover(&self.job).as_ref() {
            job.terminate();
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.terminate_tree();
    }
}

pub trait BuildRunner: Send + Sync {
    fn run(&self, link: &PluginLink, plugins_dir: &Path, cancel: &BuildCancel) -> BuildOutcome;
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

#[cfg(unix)]
fn run_shell_command_once(
    link: &PluginLink,
    plugins_dir: &Path,
    env: &[(String, String)],
    timeout: Duration,
    cancel: &BuildCancel,
) -> (Option<i32>, BuildOutcome) {
    use std::os::fd::AsRawFd;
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
    cancel.register_pgid(pid);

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
            // SAFETY: `pid` is our own process group leader, not yet reaped.
            unsafe { libc::killpg(pid, libc::SIGKILL) };
            cancel.clear_pgid();
            let _ = child.wait();
            break;
        }

        if started.elapsed() >= timeout {
            timed_out = true;
            // SAFETY: `pid` is our own process group leader, not yet reaped.
            unsafe { libc::killpg(pid, libc::SIGKILL) };
            let drain_deadline = Instant::now() + Duration::from_millis(50);
            while (stdout.is_some() || stderr.is_some()) && Instant::now() < drain_deadline {
                poll_and_drain(&mut stdout, &mut stderr, &mut tail, 10);
            }
            cancel.clear_pgid();
            let _ = child.wait();
            break;
        }

        match child.try_wait() {
            Ok(Some(s)) => {
                status = Some(s);
                // Kill any backgrounded/orphan descendants that might still hold stdout/stderr open.
                // SAFETY: `pid` is our process group id; killing remaining members closes orphan pipe ends.
                unsafe { libc::killpg(pid, libc::SIGKILL) };
                cancel.clear_pgid();
                let drain_deadline = Instant::now() + Duration::from_millis(100);
                while (stdout.is_some() || stderr.is_some()) && Instant::now() < drain_deadline {
                    poll_and_drain(&mut stdout, &mut stderr, &mut tail, 10);
                }
                break;
            }
            Ok(None) => {}
            Err(_) => {
                // SAFETY: `pid` is our process group leader.
                unsafe { libc::killpg(pid, libc::SIGKILL) };
                cancel.clear_pgid();
                let _ = child.wait();
                break;
            }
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
    timeout: Duration,
    cancel: &BuildCancel,
) -> BuildOutcome {
    use std::io::Read;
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
    fn run(&self, link: &PluginLink, plugins_dir: &Path, cancel: &BuildCancel) -> BuildOutcome {
        if cancel.is_cancelled() {
            return BuildOutcome {
                ok: false,
                error: Some("Build cancelled".to_string()),
                output: String::new(),
                duration_ms: 0,
            };
        }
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
                run_shell_command_once(link, plugins_dir, &env, self.timeout, cancel);
            if !cancel.is_cancelled() && !outcome.ok && code == Some(127) && from_cache {
                self.invalidate_cache();
                let (fresh_env, _) = self.resolved_env(true);
                return run_shell_command_once(link, plugins_dir, &fresh_env, self.timeout, cancel)
                    .1;
            }
            outcome
        }
        #[cfg(not(unix))]
        {
            run_shell_command_windows(link, plugins_dir, self.timeout, cancel)
        }
    }
}

struct PluginRuntime {
    link: PluginLink,
    canon_source: PathBuf,
    missing: bool,
    #[cfg(unix)]
    source_id: Option<(u64, u64)>,
    debounce_until: Option<Instant>,
    building: bool,
    queued: bool,
    generation: u64,
    status: LinkBuildStatus,
}

#[derive(Default)]
struct ManagerState {
    entries: BTreeMap<String, PluginRuntime>,
    active_builds: BTreeMap<String, (u64, Arc<BuildCancel>)>,
    next_generation: u64,
    load_error: Option<String>,
    watcher_error: Option<String>,
    needs_resync: bool,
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
    save_lock: Mutex<()>,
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
            save_lock: Mutex::new(()),
            state: Arc::new((Mutex::new(initial), Condvar::new())),
            watcher: Mutex::new(None),
            dispatcher: Mutex::new(None),
        });

        mgr.sync_watcher();
        let handle = spawn_dispatcher(
            Arc::downgrade(&mgr),
            Arc::clone(&mgr.state),
            Arc::clone(&mgr.runner),
            mgr.plugins_dir.clone(),
        );
        if let Ok(mut guard) = mgr.dispatcher.lock() {
            *guard = Some(handle);
        }
        mgr
    }

    pub fn has_links(&self) -> bool {
        let (lock, _) = &*self.state;
        let state = lock_or_recover(lock);
        !state.entries.is_empty()
    }

    #[cfg(test)]
    pub fn has_watcher(&self) -> bool {
        lock_or_recover(&self.watcher).is_some()
    }

    pub fn snapshot(&self) -> Result<PluginLinksSnapshot, String> {
        if let Err(Unreadable::Io(err)) = PluginLinksFile::read(&self.dir) {
            return Err(err);
        }
        self.reconcile_source_dirs();
        let (lock, _) = &*self.state;
        let state = lock_or_recover(lock);
        Ok(snapshot_from(&state))
    }

    pub fn save_links(
        &self,
        links: Vec<PluginLink>,
        rebuild_id: Option<&str>,
    ) -> Result<PluginLinksSnapshot, String> {
        let _save_guard = lock_or_recover(&self.save_lock);
        let file = PluginLinksFile { links };
        file.save(&self.dir)?;

        let mut to_cancel: Vec<Arc<BuildCancel>> = Vec::new();
        {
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
                        existing.link = link;
                        existing.canon_source = canonicalize_best_effort(Path::new(&existing.link.source_dir));
                        let exists = Path::new(&existing.link.source_dir).is_dir();
                        existing.missing = !exists;
                        #[cfg(unix)]
                        {
                            existing.source_id = dir_identity(Path::new(&existing.link.source_dir));
                        }
                        existing.generation = state.next_generation;
                        existing.debounce_until = None;
                        existing.queued = false;
                        // Keep `building` true if an old worker is still unwinding; cancel it now.
                        let still_building = if let Some((_, cancel)) = state.active_builds.get(&id) {
                            to_cancel.push(Arc::clone(cancel));
                            true
                        } else {
                            false
                        };
                        existing.building = still_building;
                        existing.status = initial_status_for(&existing.link.source_dir);
                        if still_building && rebuild_id == Some(id.as_str()) {
                            existing.status.state = BuildState::Building;
                        }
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
                if let Some((_, cancel)) = state.active_builds.get(removed_id) {
                    to_cancel.push(Arc::clone(cancel));
                }
            }

            state.entries = next_entries;

            if let Some(id) = rebuild_id {
                trigger_rebuild_locked(&mut state, id)?;
            }
            cvar.notify_all();
        }

        for cancel in to_cancel {
            cancel.cancel();
        }

        self.sync_watcher();
        self.snapshot()
    }

    pub fn rebuild(&self, id: &str) -> Result<PluginLinksSnapshot, String> {
        if !is_valid_plugin_id(id) {
            return Err(format!("Invalid plugin id {id:?}"));
        }
        self.reconcile_source_dirs();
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

    fn reconcile_source_dirs(&self) {
        #[derive(Clone)]
        struct ProbeTarget {
            id: String,
            source_dir: String,
            old_canon: PathBuf,
            #[cfg(unix)]
            old_id: Option<(u64, u64)>,
        }

        let targets: Vec<ProbeTarget> = {
            let (lock, _) = &*self.state;
            let state = lock_or_recover(lock);
            if state.stopped || state.entries.is_empty() {
                return;
            }
            state
                .entries
                .values()
                .map(|rt| ProbeTarget {
                    id: rt.link.id.clone(),
                    source_dir: rt.link.source_dir.clone(),
                    old_canon: rt.canon_source.clone(),
                    #[cfg(unix)]
                    old_id: rt.source_id,
                })
                .collect()
        };

        struct ProbeResult {
            id: String,
            exists: bool,
            canon: PathBuf,
            #[cfg(unix)]
            dir_id: Option<(u64, u64)>,
        }

        let results: Vec<ProbeResult> = targets
            .iter()
            .map(|t| {
                let path = Path::new(&t.source_dir);
                let exists = path.is_dir();
                let canon = canonicalize_best_effort(path);
                #[cfg(unix)]
                let dir_id = if exists { dir_identity(path) } else { None };
                ProbeResult {
                    id: t.id.clone(),
                    exists,
                    canon,
                    #[cfg(unix)]
                    dir_id,
                }
            })
            .collect();

        let mut resync = false;
        let mut to_cancel: Vec<Arc<BuildCancel>> = Vec::new();
        {
            let (lock, cvar) = &*self.state;
            let mut state = lock_or_recover(lock);
            if state.stopped {
                return;
            }
            state.needs_resync = false;

            for (target, res) in targets.iter().zip(results) {
                let active_cancel = state
                    .active_builds
                    .get(&res.id)
                    .map(|(_, cancel)| Arc::clone(cancel));
                let Some(rt) = state.entries.get_mut(&res.id) else {
                    continue;
                };
                if rt.link.source_dir != target.source_dir {
                    continue;
                }
                if !res.exists {
                    if !rt.missing {
                        rt.missing = true;
                        rt.debounce_until = None;
                        rt.queued = false;
                        rt.canon_source = res.canon;
                        #[cfg(unix)]
                        {
                            rt.source_id = None;
                        }
                        if let Some(cancel) = active_cancel {
                            to_cancel.push(cancel);
                        }
                        rt.status.state = BuildState::Error;
                        rt.status.error = Some(format!("Source folder not found: {}", rt.link.source_dir));
                        resync = true;
                    } else if rt.status.state == BuildState::Building && active_cancel.is_none() {
                        rt.queued = false;
                        rt.status.state = BuildState::Error;
                        rt.status.error = Some(format!("Source folder not found: {}", rt.link.source_dir));
                    }
                } else {
                    #[cfg(unix)]
                    let id_changed = target.old_id != res.dir_id;
                    #[cfg(not(unix))]
                    let id_changed = false;

                    if rt.missing || target.old_canon != res.canon || id_changed {
                        let was_missing = rt.missing;
                        rt.missing = false;
                        rt.canon_source = res.canon;
                        #[cfg(unix)]
                        {
                            rt.source_id = res.dir_id;
                        }
                        if was_missing
                            && rt.status.state == BuildState::Error
                            && rt
                                .status
                                .error
                                .as_deref()
                                .is_some_and(|e| e.starts_with("Source folder not found:") || e.starts_with("Cannot watch source folder"))
                        {
                            rt.status.state = BuildState::Idle;
                            rt.status.error = None;
                        }
                        resync = true;
                    }
                }
            }
            if resync {
                cvar.notify_all();
            }
        }

        for cancel in to_cancel {
            cancel.cancel();
        }
        if resync {
            self.sync_watcher();
        }
    }

    fn sync_watcher(&self) {
        #[derive(Clone)]
        struct WatchEntry {
            id: String,
            raw_src: PathBuf,
            canon_src: PathBuf,
            watch_target: PathBuf,
            recursive: bool,
            parent_watch: Option<PathBuf>,
        }

        let sources: Vec<WatchEntry> = {
            let (lock, _) = &*self.state;
            let state = lock_or_recover(lock);
            state
                .entries
                .values()
                .map(|rt| {
                    let raw_src = PathBuf::from(&rt.link.source_dir);
                    let canon_src = rt.canon_source.clone();
                    if canon_src.is_dir() {
                        WatchEntry {
                            id: rt.link.id.clone(),
                            raw_src: raw_src.clone(),
                            canon_src: canon_src.clone(),
                            watch_target: canon_src.clone(),
                            recursive: true,
                            parent_watch: canon_src
                                .parent()
                                .filter(|p| p.is_dir())
                                .map(Path::to_path_buf),
                        }
                    } else if raw_src.is_dir() {
                        WatchEntry {
                            id: rt.link.id.clone(),
                            raw_src: raw_src.clone(),
                            canon_src,
                            watch_target: raw_src.clone(),
                            recursive: true,
                            parent_watch: raw_src
                                .parent()
                                .filter(|p| p.is_dir())
                                .map(Path::to_path_buf),
                        }
                    } else {
                        let ancestor = nearest_existing_dir(&canon_src)
                            .or_else(|| nearest_existing_dir(&raw_src))
                            .unwrap_or_else(|| PathBuf::from("/"));
                        WatchEntry {
                            id: rt.link.id.clone(),
                            raw_src,
                            canon_src,
                            watch_target: ancestor,
                            recursive: false,
                            parent_watch: None,
                        }
                    }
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
        let canon_plugins_dir = canonicalize_best_effort(&self.plugins_dir);
        let match_sources = sources.clone();

        let watcher_res = RecommendedWatcher::new(
            move |res: notify::Result<Event>| match res {
                Err(err) => {
                    let (lock, cvar) = &*state_ref;
                    let mut state = lock_or_recover(lock);
                    if !state.stopped {
                        state.watcher_error = Some(format!("Watcher error: {err}"));
                        state.needs_resync = true;
                        cvar.notify_all();
                    }
                }
                Ok(event) => {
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
                    let mut needs_resync = false;
                    for event_path in &event.paths {
                        for entry in &match_sources {
                            let is_root_or_ancestor = event_path == &entry.raw_src
                                || event_path == &entry.canon_src
                                || entry.raw_src.starts_with(event_path)
                                || entry.canon_src.starts_with(event_path);
                            if is_root_or_ancestor {
                                needs_resync = true;
                            }
                            if !should_ignore_event_path(
                                &entry.canon_src,
                                &entry.raw_src,
                                Some(canon_plugins_dir.as_path()),
                                &raw_plugins_dir,
                                event_path,
                            ) {
                                matched_ids.insert(entry.id.clone());
                            }
                        }
                    }
                    if matched_ids.is_empty() && !needs_resync {
                        return;
                    }
                    let (lock, cvar) = &*state_ref;
                    let mut state = lock_or_recover(lock);
                    if state.stopped {
                        return;
                    }
                    if needs_resync {
                        state.needs_resync = true;
                    }
                    let deadline = Instant::now() + debounce;
                    for id in matched_ids {
                        if let Some(rt) = state.entries.get_mut(&id) {
                            if !rt.missing {
                                rt.debounce_until = Some(deadline);
                            }
                        }
                    }
                    cvar.notify_all();
                }
            },
            NotifyConfig::default(),
        );

        let mut watcher = match watcher_res {
            Ok(w) => w,
            Err(err) => {
                let (lock, _) = &*self.state;
                let mut state = lock_or_recover(lock);
                state.watcher_error = Some(format!("Cannot start plugin source watcher: {err}"));
                return;
            }
        };

        let mut watched_nonrec = BTreeSet::new();
        for entry in &sources {
            let mode = if entry.recursive {
                RecursiveMode::Recursive
            } else {
                if !watched_nonrec.insert(entry.watch_target.clone()) {
                    continue;
                }
                RecursiveMode::NonRecursive
            };
            if let Err(err) = watcher.watch(&entry.watch_target, mode) {
                let (lock, _) = &*self.state;
                let mut state = lock_or_recover(lock);
                if let Some(rt) = state.entries.get_mut(&entry.id) {
                    rt.status.state = BuildState::Error;
                    rt.status.error = Some(format!(
                        "Cannot watch source folder {}: {err}",
                        entry.raw_src.display()
                    ));
                }
            }
            if let Some(parent) = &entry.parent_watch {
                if watched_nonrec.insert(parent.clone()) {
                    let _ = watcher.watch(parent, RecursiveMode::NonRecursive);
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
        let cancels: Vec<Arc<BuildCancel>> = {
            let (lock, cvar) = &*self.state;
            let mut state = lock_or_recover(lock);
            state.stopped = true;
            let list = state
                .active_builds
                .values()
                .map(|(_, c)| Arc::clone(c))
                .collect();
            cvar.notify_all();
            list
        };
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
        while !state.active_builds.is_empty() {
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
    let source_path = Path::new(&link.source_dir);
    let canon_source = canonicalize_best_effort(source_path);
    let missing = !source_path.is_dir();
    #[cfg(unix)]
    let source_id = if missing {
        None
    } else {
        dir_identity(source_path)
    };
    let status = initial_status_for(&link.source_dir);
    PluginRuntime {
        link,
        canon_source,
        missing,
        #[cfg(unix)]
        source_id,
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

fn trigger_rebuild_locked(state: &mut ManagerState, id: &str) -> Result<(), String> {
    let rt = state
        .entries
        .get_mut(id)
        .ok_or_else(|| format!("Plugin {id:?} is not linked"))?;
    rt.debounce_until = None;
    if rt.missing {
        rt.queued = false;
        rt.status.state = BuildState::Error;
        rt.status.error = Some(format!("Source folder not found: {}", rt.link.source_dir));
        return Ok(());
    }
    rt.queued = true;
    rt.status.state = BuildState::Building;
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
        error: state.load_error.clone().or_else(|| state.watcher_error.clone()),
    }
}

fn spawn_dispatcher(
    weak_mgr: std::sync::Weak<PluginLinkManager>,
    state_ref: Arc<(Mutex<ManagerState>, Condvar)>,
    runner: Arc<dyn BuildRunner>,
    plugins_dir: PathBuf,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut last_reconcile = Instant::now();
        let (lock, cvar) = &*state_ref;
        loop {
            let mut should_reconcile = false;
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
                        should_reconcile = true;
                        break Vec::new();
                    }

                    let now = Instant::now();
                    let mut ready = Vec::new();
                    let mut next_deadline: Option<Instant> = None;

                    let active_ids: BTreeSet<String> =
                        state.active_builds.keys().cloned().collect();

                    for (id, rt) in state.entries.iter_mut() {
                        let active = active_ids.contains(id);
                        if let Some(deadline) = rt.debounce_until {
                            if deadline <= now {
                                rt.debounce_until = None;
                                if rt.missing {
                                    continue;
                                }
                                if active || rt.building {
                                    rt.queued = true;
                                } else {
                                    rt.building = true;
                                    rt.queued = false;
                                    rt.status.state = BuildState::Building;
                                    ready.push((
                                        id.clone(),
                                        rt.generation,
                                        rt.link.clone(),
                                        BuildCancel::new(),
                                    ));
                                }
                            } else {
                                next_deadline =
                                    Some(next_deadline.map_or(deadline, |cur| cur.min(deadline)));
                            }
                        } else if !active && !rt.building && rt.queued {
                            rt.queued = false;
                            if rt.missing {
                                rt.status.state = BuildState::Error;
                                rt.status.error = Some(format!(
                                    "Source folder not found: {}",
                                    rt.link.source_dir
                                ));
                                continue;
                            }
                            rt.building = true;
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
                        for (id, gen, _, cancel) in &ready {
                            state
                                .active_builds
                                .insert(id.clone(), (*gen, Arc::clone(cancel)));
                        }
                        break ready;
                    }

                    let wait_for = match next_deadline {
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

            if should_reconcile {
                let Some(mgr) = weak_mgr.upgrade() else {
                    return;
                };
                mgr.reconcile_source_dirs();
                last_reconcile = Instant::now();
                continue;
            }

            for (id, generation, link, cancel) in to_run {
                let state_clone = Arc::clone(&state_ref);
                let runner_clone = Arc::clone(&runner);
                let plugins_dir_clone = plugins_dir.clone();
                thread::spawn(move || {
                    let outcome = runner_clone.run(&link, &plugins_dir_clone, &cancel);
                    let (lock, cvar) = &*state_clone;
                    let mut state = lock_or_recover(lock);
                    if state
                        .active_builds
                        .get(&id)
                        .is_some_and(|(active_gen, _)| *active_gen == generation)
                    {
                        state.active_builds.remove(&id);
                    }
                    let has_active = state.active_builds.contains_key(&id);
                    if let Some(rt) = state.entries.get_mut(&id) {
                        if rt.generation == generation {
                            rt.building = false;
                            if !cancel.is_cancelled() && !rt.missing {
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
                        } else if !has_active {
                            // An edit occurred mid-build and cancelled this generation; release building flag
                            // so the queued/new generation can start now.
                            rt.building = false;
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
        let repo = dir.join("repo");
        let src = repo.join("plugins").join("rex-mode");
        let repo_str = repo.display().to_string();
        let src_str = src.display().to_string();

        assert_eq!(PluginLinksFile::read(dir).unwrap(), PluginLinksFile::default());

        let file = PluginLinksFile {
            links: vec![PluginLink {
                id: "rex-mode".into(),
                source_dir: src_str.clone(),
                build_command: "npm run plugin:build rex-mode".into(),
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
                id: "rex-mode".into(),
                source_dir: src_str,
                build_command: "echo hi\necho bye".into(),
                build_cwd: repo_str.clone(),
            }],
        };
        assert!(bad_cmd.validate().is_err());

        let bad_rel = PluginLinksFile {
            links: vec![PluginLink {
                id: "rex-mode".into(),
                source_dir: "relative/path".into(),
                build_command: "npm run plugin:build rex-mode".into(),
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
            let outcome = runner.run(&link, &out_dir, &BuildCancel::new());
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
        fn run(&self, link: &PluginLink, _plugins_dir: &Path, _cancel: &BuildCancel) -> BuildOutcome {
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
            fn run(&self, _link: &PluginLink, _plugins_dir: &Path, cancel: &BuildCancel) -> BuildOutcome {
                let _ = self.started.send(());
                let start = Instant::now();
                while !cancel.is_cancelled() && start.elapsed() < Duration::from_secs(5) {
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
        assert!(mgr.has_watcher());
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
            fn run(&self, link: &PluginLink, _plugins_dir: &Path, cancel: &BuildCancel) -> BuildOutcome {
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
        assert!(wait_until(Duration::from_secs(2), || marker.exists()));
        let pid: libc::pid_t = fs::read_to_string(&marker).unwrap().trim().parse().unwrap();

        let start = Instant::now();
        drop(mgr);
        assert!(start.elapsed() < Duration::from_secs(3), "Drop must cancel and return quickly");

        // Child process must be dead/reaped after Drop
        assert!(wait_until(Duration::from_secs(2), || {
            // SAFETY: kill(..., 0) only probes process existence.
            unsafe { libc::kill(pid, 0) != 0 }
        }));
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
        let orphan_out = runner.run(&orphan_link, &cfg.join("plugins"), &BuildCancel::new());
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
            fs::create_dir_all(&src).unwrap();
            let after_recreate = mgr.snapshot().unwrap();
            assert_eq!(after_recreate.links[1].status.state, BuildState::Idle);
            thread::sleep(Duration::from_millis(150));

            fs::write(src.join("index.ts"), "v2").unwrap();
            assert_eq!(started_rx.recv_timeout(Duration::from_secs(5)).unwrap(), 1);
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
            thread::sleep(Duration::from_millis(150));

            fs::write(missing_src.join("index.ts"), "v2").unwrap();
            assert_eq!(started_rx.recv_timeout(Duration::from_secs(5)).unwrap(), 1);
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

        struct OutputWritingRunner {
            count: AtomicUsize,
        }
        impl BuildRunner for OutputWritingRunner {
            fn run(&self, link: &PluginLink, plugins_dir: &Path, _cancel: &BuildCancel) -> BuildOutcome {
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
        thread::sleep(Duration::from_millis(150));

        fs::write(src.join("index.ts"), "v2").unwrap();
        assert!(wait_until(Duration::from_secs(5), || {
            mgr.snapshot().unwrap().links[0].status.state == BuildState::Ok
        }));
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
        let outcome = runner.run(&link, &out_dir, &BuildCancel::new());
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

    struct WindowsWaitTestRunner {
        timeout: Duration,
        last_cancel_flag: Mutex<Option<bool>>,
        last_terminations: AtomicUsize,
    }

    impl BuildRunner for WindowsWaitTestRunner {
        fn run(&self, link: &PluginLink, _plugins_dir: &Path, cancel: &BuildCancel) -> BuildOutcome {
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
}
