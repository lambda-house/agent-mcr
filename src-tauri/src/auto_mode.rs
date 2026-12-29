//! Operator-owned roots and the Claude Code workspace trust record (MCR-152).
//! An eligible Codex session under a root gets automatic approval review and,
//! on macOS, Unix sockets in one folder (MCR-162).

use serde::Deserialize;
use serde_json::value::{to_raw_value, RawValue};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub(crate) const CONFIG: &str = "auto-mode.json";
const ACCEPTED: &str = "hasTrustDialogAccepted";

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    pub roots: Vec<String>,
    /// MCP servers a Claude session under a root may use without asking
    /// (MCR-25). None by default: a rule goes by the name alone, whoever
    /// configured the server, so each name is the operator's to write
    #[serde(rename = "allowedMcpServers")]
    pub allowed_servers: Vec<String>,
    #[serde(rename = "codexAllowedDomains")]
    pub codex_domains: Vec<String>,
}

const MAX_SERVERS: usize = 32;
const MAX_SERVER_NAME: usize = 64;

/// Why the operator's list of servers is refused, for the service's log: the
/// entry's place and never its text. One bad entry refuses the whole file, as
/// a relative root does: a launch without the list would still run in auto
fn refused_servers(names: &[String]) -> Option<String> {
    if names.len() > MAX_SERVERS {
        return Some(format!("more than {MAX_SERVERS} names"));
    }
    names.iter().enumerate().find_map(|(i, name)| refused_server(name).map(|why| format!("name {}: {why}", i + 1)))
}

/// `mcp__<name>` must be one whole server to Claude Code, which reads `__` as
/// the separator before a tool and any other character as `_`. An underscore
/// at either end would join a separator
fn refused_server(name: &str) -> Option<&'static str> {
    let own = |server: &str| name.eq_ignore_ascii_case(server);
    if name.is_empty() || name.len() > MAX_SERVER_NAME {
        Some("empty or too long")
    } else if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        Some("a character that is not a letter, a digit, - or _")
    } else if name.contains("__") || name.starts_with('_') || name.ends_with('_') {
        Some("__ within it, or _ at an end")
    } else if name.to_ascii_lowercase().contains(crate::harness::SUPERVISOR_SERVER) {
        // `terminal_write` asks at each call (MCR-76). Any name with the word:
        // an outside agent has the same tools as `agent-mcr-supervisor`
        Some("the Supervisor's tools")
    } else if own(crate::harness::AGENT_SERVER) || own(crate::memory::SERVER) {
        // Allowed by the launch itself, the memory server only while it is on (MCR-246)
        Some("a server of Agent MCR's own")
    } else {
        None
    }
}

/// The file as every launch reads it, and as the app reads it before it
/// writes (`auto_roots`, MCR-703): one parser, so the app never writes what a
/// launch would refuse
pub(crate) fn parse(bytes: &[u8]) -> Result<Settings, String> {
    // serde would take a list as well, its items as the parts in their order
    if bytes.trim_ascii_start().first() != Some(&b'{') {
        return Err(told(INVALID, &"not an object"));
    }
    let mut settings: Settings = serde_json::from_slice(bytes).map_err(|e| told(INVALID, &e))?;
    if let Some(why) = refused_servers(&settings.allowed_servers) {
        return Err(told(INVALID_SERVER, &why));
    }
    if settings.codex_domains.len() > 32 {
        return Err(INVALID_DOMAINS.into());
    }
    for domain in &mut settings.codex_domains {
        domain.make_ascii_lowercase();
        if !exact_domain(domain) {
            return Err(INVALID_DOMAINS.into());
        }
    }
    settings.codex_domains.sort();
    settings.codex_domains.dedup();
    Ok(settings)
}

// Exact DNS names only. Numeric and hexadecimal address forms, local
// names and the reserved suffix used by the launch probe are out of scope.
fn exact_domain(domain: &str) -> bool {
    let Some((_, suffix)) = domain.rsplit_once('.') else { return false };
    domain.len() <= 253
        && !matches!(suffix, "localhost" | "local" | "invalid")
        && suffix.starts_with(|c: char| c.is_ascii_alphabetic())
        && domain.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-') && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// What one entry of `roots` is worth to a launch now
#[derive(Debug, PartialEq)]
pub(crate) enum RootState {
    /// Used, for sessions in this resolved folder and below it
    Used(PathBuf),
    Missing,
    NotAFolder,
    Ignored(&'static str),
}

/// An entry as a path: absolute, or below the home folder with `~/`
pub(crate) fn expand(home: &Path, root: &str) -> Result<PathBuf, String> {
    let as_path = Path::new(root);
    match as_path.strip_prefix("~") {
        Ok(rest) if rest.as_os_str().is_empty() => Ok(home.to_path_buf()),
        Ok(rest) => Ok(home.join(rest)),
        Err(_) if as_path.is_absolute() => Ok(as_path.to_path_buf()),
        Err(_) => Err(told(RELATIVE_ROOT, &"a root that is neither absolute nor ~/")),
    }
}

/// `canonical_home` and `canonical_config` are resolved by the caller, once
/// for all entries
pub(crate) fn root_state(home: &Path, canonical_home: &Path, canonical_config: &Path, root: &str) -> Result<RootState, String> {
    let path = match dunce::canonicalize(expand(home, root)?) {
        Ok(path) if path.is_dir() => path,
        Ok(_) => return Ok(RootState::NotAFolder),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(RootState::Missing),
        Err(e) => return Err(told(UNRESOLVED_ROOT, &e)),
    };
    Ok(judged(path, canonical_home, canonical_config))
}

fn judged(path: PathBuf, canonical_home: &Path, canonical_config: &Path) -> RootState {
    if canonical_home.starts_with(&path) {
        RootState::Ignored("it is the home folder or an ancestor")
    } else if canonical_config.starts_with(&path) {
        RootState::Ignored("it contains the Agent MCR config directory")
    } else if path.starts_with(canonical_config) {
        // Sessions there would work on Agent MCR's own state (MCR-703)
        RootState::Ignored("it is inside the Agent MCR config directory")
    } else {
        RootState::Used(path)
    }
}

/// Whether `root`, which leads nowhere now, will lead to `new` once that folder is made: by its own name, or as a link
/// to it. Where the file system may ignore case so does this: better a check that says too much than a launch that
/// gets more than the check said
fn will_be(root: PathBuf, new: &Path) -> bool {
    let mut root = root;
    for _ in 0..16 {
        let (Some(name), Some(Ok(parent))) = (root.file_name(), root.parent().map(dunce::canonicalize)) else { return false };
        let same = new.file_name().is_some_and(|new| if cfg!(target_os = "linux") { new == name } else { new.eq_ignore_ascii_case(name) });
        if same && new.parent() == Some(&parent) {
            return true;
        }
        let Ok(target) = fs::read_link(parent.join(name)) else { return false };
        root = parent.join(target);
    }
    false
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RootMatch {
    pub root: Option<String>,
    /// The matched root's own folder, resolved
    pub folder: Option<PathBuf>,
    pub rejected: Vec<String>,
    /// The operator's `allowedMcpServers`, only with a matched root
    pub allowed_servers: Vec<String>,
    pub codex_domains: Vec<String>,
}

impl RootMatch {
    /// This match held to what a check found before: another root, or a server it did not name, is not used
    pub fn within(mut self, shown: &RootMatch) -> Self {
        if self.root.is_some() && (&self.root, &self.folder) != (&shown.root, &shown.folder) {
            let note = format!("auto-mode root {:?} not used: the start of this unit did not show it. A new run can use it", self.root.take().unwrap_or_default());
            eprintln!("harness: {note}");
            self.rejected.push(note);
            (self.folder, self.allowed_servers) = (None, Vec::new());
        }
        self.codex_domains.retain(|name| self.root.is_some() && shown.codex_domains.contains(name));
        self.allowed_servers.retain(|name| shown.allowed_servers.contains(name));
        self
    }
}

/// `cwd` is the canonical path given to the runner. Keep the operator's
/// spelling and record rejected roots even if another root matches. Claude
/// and Codex sessions match (what a match does is the adapter's, in
/// `agents::Launch`); the root Supervisor and other agents never do.
pub fn matching_root(
    config_dir: &Path,
    home: &Path,
    cwd: &Path,
    adapter: &str,
    supervisor: bool,
) -> Result<RootMatch, String> {
    matching(config_dir, home, cwd, adapter, supervisor, None)
}

/// What `matching_root` finds for a Claude session in or below `folder` once that is made, asked before it is: a root
/// that names a folder still missing is skipped otherwise, and counts at the launch that makes it (MCR-669). `folder`
/// is the canonical path it will have. It makes nothing
pub fn prospective_root(config_dir: &Path, home: &Path, folder: &Path) -> Result<RootMatch, String> {
    matching(config_dir, home, folder, "claude", false, Some(folder))
}

fn matching(config_dir: &Path, home: &Path, cwd: &Path, adapter: &str, supervisor: bool, new: Option<&Path>) -> Result<RootMatch, String> {
    let mut matched = RootMatch::default();
    // Only an agent whose envelope says what a root does to it (MCR-405):
    // a rung it promotes (MCR-407) or its sandbox
    let surface = crate::agents::adapter(adapter).envelope().surface;
    if !surface.uses_auto_root() || supervisor {
        return Ok(matched);
    }
    let path = config_dir.join(CONFIG);
    // What goes back is fixed text (MCR-162 review 17282): a launch's error
    // and a session's effectiveMode never repeat the file. The details go to
    // the service's own log
    let Some(bytes) = read_config(&path).map_err(|e| told(CANNOT_READ, &e))? else {
        return Ok(matched);
    };
    let settings = parse(&bytes)?;
    if settings.roots.is_empty() {
        return Ok(matched);
    }
    let canonical_home = dunce::canonicalize(home).map_err(|e| format!("Cannot resolve home for auto-mode roots: {e}"))?;
    let canonical_config = dunce::canonicalize(config_dir).map_err(|e| format!("Cannot resolve Agent MCR config directory for auto-mode roots: {e}"))?;
    for root in settings.roots {
        let mut state = root_state(home, &canonical_home, &canonical_config, &root)?;
        if let Some(new) = new.filter(|_| state == RootState::Missing) {
            if will_be(expand(home, &root)?, new) {
                state = judged(new.to_path_buf(), &canonical_home, &canonical_config);
            }
        }
        match state {
            RootState::Used(path) if matched.root.is_none() && cwd.starts_with(&path) => {
                (matched.root, matched.folder) = (Some(root), Some(path));
            }
            RootState::Used(_) | RootState::Missing | RootState::NotAFolder => {}
            RootState::Ignored(reason) => {
                let note = format!("ignored auto-mode root {root:?} because {reason}");
                eprintln!("harness: {note}");
                matched.rejected.push(note);
            }
        }
    }
    if matched.root.is_some() {
        matched.allowed_servers = settings.allowed_servers;
        if surface.under_root == crate::agents::envelope::UnderRoot::Sockets {
            matched.codex_domains = settings.codex_domains;
        }
    }
    Ok(matched)
}

pub const CANNOT_READ: &str = "Cannot read auto-mode.json";
pub const INVALID: &str = "Invalid auto-mode.json: it must be {\"roots\": [paths], \"allowedMcpServers\": [names], \"codexAllowedDomains\": [hosts]}, each part optional";
pub const INVALID_DOMAINS: &str = "Invalid codexAllowedDomains in auto-mode.json. Use up to 32 exact ASCII hostnames such as api.github.com, without wildcards, URLs, IP addresses or ports.";
pub const INVALID_SERVER: &str = "Invalid allowedMcpServers in auto-mode.json: at most 32 names, each of at most 64 letters, digits, - and _, without __ or an _ at an end, none of them a server of Agent MCR's own or a name with \"supervisor\" in it";
pub const RELATIVE_ROOT: &str = "Invalid root in auto-mode.json: use an absolute path or ~/";
pub const UNRESOLVED_ROOT: &str = "Cannot resolve a root in auto-mode.json";

pub(crate) fn told(message: &str, detail: &dyn std::fmt::Display) -> String {
    eprintln!("harness: {message} ({detail})");
    message.to_string()
}

pub fn claude_config(home: &Path, config_dir: Option<&Path>) -> Result<PathBuf, String> {
    match config_dir {
        Some(dir) if dir.is_absolute() => Ok(dir.join(".claude.json")),
        Some(_) => Err("CLAUDE_CONFIG_DIR must be absolute for auto-mode folder trust".into()),
        None => Ok(home.join(".claude.json")),
    }
}

/// Every folder in one write: all of them are recorded, or none
pub fn trust_cwd(config: &Path, folders: &[&Path]) -> Result<(), String> {
    let mut keys = Vec::new();
    for folder in folders {
        let key = folder.to_str().ok_or("Claude workspace path is not UTF-8")?;
        // Claude uses slash-separated project keys on Windows.
        keys.push(if cfg!(windows) { key.replace('\\', "/") } else { key.to_owned() });
    }
    update_trust(config, &keys).map_err(|e| format!("Cannot record Claude folder trust in {}: {e}", config.display()))
}

// Windows refuses a file or folder for a moment while another handle holds it
// (MCR-166): MoveFileEx will not replace a target that any handle has open,
// FILE_SHARE_DELETE or not; a name that is delete-pending (the lock folder
// being removed while a handle is still open on it) answers ERROR_ACCESS_DENIED
// to every open and to mkdir; and a handle without the share flags we need
// answers ERROR_SHARING_VIOLATION. Antivirus scans and Claude Code reading
// or replacing .claude.json hold such handles. A refusal of that kind is
// tried again for at most SHARING_PATIENCE; elsewhere a refusal is final.
pub(crate) const SHARING_PATIENCE: Duration = Duration::from_secs(1);
pub(crate) const SHARING_STEP: Duration = Duration::from_millis(20);
const ERROR_SHARING_VIOLATION: i32 = 32;

pub(crate) fn transient(e: &io::Error) -> bool {
    cfg!(windows)
        && (e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

fn patiently<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let deadline = Instant::now() + SHARING_PATIENCE;
    loop {
        match op() {
            Err(e) if transient(&e) && Instant::now() < deadline => std::thread::sleep(SHARING_STEP),
            done => return done,
        }
    }
}

// Claude Code acquires <config>.lock with mkdir, then reloads the config
// under the lock. Share that protocol across MCR launches and Claude writers.
// Never steal a lock: a busy writer can finish and the launch can be retried.
struct ConfigLock {
    path: PathBuf,
    modified: SystemTime,
    since: Instant,
}

impl ConfigLock {
    fn acquire(config: &Path) -> io::Result<Self> {
        let mut name = config.as_os_str().to_owned();
        name.push(".lock");
        let path = PathBuf::from(name);
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match fs::create_dir(&path) {
                Ok(()) => {
                    let since = Instant::now();
                    let modified = fs::symlink_metadata(&path).and_then(|m| m.modified()).inspect_err(|_| {
                        let _ = fs::remove_dir(&path);
                    })?;
                    return Ok(Self { path, modified, since });
                }
                // On Windows a lock folder that its holder is removing is
                // delete-pending for a moment, and mkdir is refused: busy too.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists || transient(&e) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        if transient(&e) {
                            return Err(e);
                        }
                        return Err(io::Error::new(io::ErrorKind::TimedOut, "Claude config lock was busy for 2 seconds"));
                    }
                    std::thread::sleep(remaining.min(Duration::from_millis(25)));
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn still_held(&self) -> bool {
        // Keep the write well inside Claude's stale-lock interval.
        self.since.elapsed() < Duration::from_secs(5)
            && fs::symlink_metadata(&self.path)
                .is_ok_and(|m| m.is_dir() && m.modified().is_ok_and(|t| t == self.modified))
    }
}

impl Drop for ConfigLock {
    fn drop(&mut self) {
        if self.still_held() {
            let _ = patiently(|| fs::remove_dir(&self.path));
        }
    }
}

const KNOWN_ACCOUNT: &str = "auto-mode.json";

fn file_digest(config_dir: &Path) -> Result<Option<String>, String> {
    let bytes = read_config(&config_dir.join(CONFIG)).map_err(|e| told(CANNOT_READ, &e))?;
    Ok(bytes.map(|b| crate::profiles::digest(&b)))
}

/// The service, on the app's word after a change in Settings or the
/// operator's "it is mine": the digest of the file as it is now, in the store
/// that holds the one of roles.yaml (`roles::mark_known`). A notice only
pub fn mark_known(config_dir: &Path, vault: &dyn crate::vault::Vault) -> Result<(), String> {
    match file_digest(config_dir)? {
        Some(d) => vault.set(KNOWN_ACCOUNT, &d),
        None => vault.delete(KNOWN_ACCOUNT),
    }
    .map_err(|why| format!("Not kept: {}", why.0))
}

/// Whether the file differs from what Settings last wrote: `{"changed": bool,
/// "first": bool}`, `first` when nothing was kept yet, or `{"unknown": why}`
pub fn changed(config_dir: &Path, vault: &dyn crate::vault::Vault) -> serde_json::Value {
    let now = match file_digest(config_dir) {
        Ok(now) => now,
        Err(why) => return serde_json::json!({ "unknown": why }),
    };
    match vault.get(KNOWN_ACCOUNT) {
        Ok(known) => serde_json::json!({ "changed": known != now, "first": known.is_none() }),
        Err(why) => serde_json::json!({ "unknown": why.0 }),
    }
}

pub(crate) fn read_config(config: &Path) -> io::Result<Option<Vec<u8>>> {
    patiently(|| match fs::symlink_metadata(config) {
        Ok(meta) if meta.is_file() => fs::read(config).map(Some),
        Ok(_) => Err(io::Error::other("expected a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    })
}

fn update_trust(config: &Path, keys: &[String]) -> io::Result<()> {
    // An atomic read is enough when each exact folder is already trusted.
    // A new entry still requires a fresh read under Claude's lock.
    if read_config(config).is_ok_and(|bytes| with_trust(bytes.as_deref(), keys).is_ok_and(|new| new.is_none())) {
        return Ok(());
    }
    let lock = ConfigLock::acquire(config)?;
    let before = read_config(config)?;
    let Some(all) = with_trust(before.as_deref(), keys)? else { return Ok(()) };

    let parent = config.parent().ok_or_else(|| io::Error::other("missing config directory"))?;
    let mut tmp = tempfile::Builder::new().prefix(".claude-trust-").tempfile_in(parent)?;
    serde_json::to_writer_pretty(tmp.as_file_mut(), &all)?;
    tmp.write_all(b"\n")?;
    tmp.as_file().sync_all()?;
    let deadline = Instant::now() + SHARING_PATIENCE;
    loop {
        // Also catch changes by a writer that does not follow Claude's lock,
        // again before each try: the handle that refused us may be its write.
        if read_config(config)? != before || !lock.still_held() {
            return Err(io::Error::other("config changed during the write, retry the launch"));
        }
        let kept = if before.is_some() { tmp.persist(config) } else { tmp.persist_noclobber(config) };
        match kept {
            Ok(_) => return Ok(()),
            Err(e) if transient(&e.error) && Instant::now() < deadline => {
                tmp = e.file;
                std::thread::sleep(SHARING_STEP);
            }
            Err(e) => return Err(e.error),
        }
    }
}

type Fields = BTreeMap<String, Box<RawValue>>;

/// The config with each of `keys` trusted. None when it says so already
fn with_trust(bytes: Option<&[u8]>, keys: &[String]) -> serde_json::Result<Option<Fields>> {
    // Raw values preserve unknown fields and large numbers from Claude.
    let mut all: Fields = serde_json::from_slice(bytes.unwrap_or(b"{}"))?;
    let mut projects = fields(&all, "projects")?;
    let mut changed = false;
    for key in keys {
        let mut project = fields(&projects, key)?;
        if !trust_is_set(&project) {
            project.insert(ACCEPTED.into(), to_raw_value(&true)?);
            projects.insert(key.clone(), to_raw_value(&project)?);
            changed = true;
        }
    }
    all.insert("projects".into(), to_raw_value(&projects)?);
    Ok(changed.then_some(all))
}

fn trust_is_set(project: &Fields) -> bool {
    project.get(ACCEPTED).is_some_and(|raw| raw.get() == "true")
}

fn fields(parent: &Fields, name: &str) -> serde_json::Result<Fields> {
    parent.get(name).map_or_else(|| Ok(Fields::new()), |raw| serde_json::from_str(raw.get()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_domains_are_exact_bounded_and_opt_in() {
        assert!(parse(b"{}").unwrap().codex_domains.is_empty());
        let parse_domains = |names: Vec<&str>| parse(&serde_json::to_vec(&serde_json::json!({"codexAllowedDomains":names})).unwrap());
        assert_eq!(parse_domains(vec!["GitHub.com", "api.github.com", "github.com"]).unwrap().codex_domains, ["api.github.com", "github.com"]);
        assert!(parse_domains(vec!["one.example"; 33]).is_err());
        for bad in ["", "*", "**.github.com", ".example.org", "a..org", "a.org.", "a-.org", "-a.org", "host:80", "https://github.com", "github.com/path", "a.org\n", "a.b'c", "a.b\"c", "a.local", "a.invalid", "127.0.0.1", "127.0x1", "::1", "localhost", "é.org", &format!("{}.org", "x".repeat(64))] {
            assert_eq!(parse_domains(vec!["github.com", bad]).err().as_deref(), Some(INVALID_DOMAINS), "{bad:?}");
        }
    }

    #[test]
    fn roots_are_off_by_default_and_canonicalized_on_both_sides() {
        let home = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(home.path()).unwrap();
        fs::create_dir(home.join("config")).unwrap();
        let cwd = home.join("work/wt/new");
        let outside = home.join("workshop");
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir(&outside).unwrap();
        let root = |cwd: &Path| matching_root(&home.join("config"), &home, cwd, "claude", false).unwrap().root;
        assert_eq!(root(&cwd), None);

        let settings = home.join("config").join(CONFIG);
        fs::write(&settings, br#"{"roots":[]}"#).unwrap();
        assert_eq!(root(&cwd), None);
        fs::write(&settings, br#"{"roots":["~/missing","~/work"]}"#).unwrap();
        assert_eq!(root(&cwd).as_deref(), Some("~/work"));
        assert_eq!(root(&home.join("work")).as_deref(), Some("~/work"));
        assert_eq!(root(&outside), None);
        assert_eq!(matching_root(&home.join("config"), &home, &cwd, "claude", true).unwrap().root, None);
        assert_eq!(matching_root(&home.join("config"), &home, &cwd, "codex", false).unwrap().root.as_deref(), Some("~/work"));
        assert_eq!(matching_root(&home.join("config"), &home, &cwd, "codex", true).unwrap().root, None);
        assert_eq!(matching_root(&home.join("config"), &home, &cwd, "shell", false).unwrap().root, None);
        assert_eq!(matching_root(&home.join("config"), &home, &cwd, "antigravity", false).unwrap().root, None);

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.join("work"), home.join("root-link")).unwrap();
            std::os::unix::fs::symlink(outside, home.join("work/escape")).unwrap();
            fs::write(&settings, br#"{"roots":["~/root-link"]}"#).unwrap();
            assert_eq!(root(&cwd).as_deref(), Some("~/root-link"));
            assert_eq!(root(&dunce::canonicalize(home.join("work/escape")).unwrap()), None);
        }
    }

    /// MCR-669: a unit's check comes before the folder of its checkouts is there, and says what a launch finds after
    #[test]
    fn a_root_that_will_be_the_new_folder_counts_before_it_is_made() {
        let home = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(home.path()).unwrap();
        let config = home.join("config");
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(home.join("track/repo")).unwrap();
        let wt = home.join("track/wt");
        let plain = [("~/track/wt", true), ("~/track/wt/", true), ("~/track", true), ("~/track/w", false), ("~/track/wt/one", false), ("~/gone/wt", false), ("~/track/repo", false)];
        let links: &[(&str, bool)] = if cfg!(unix) { &[("~/by-parent/wt", true), ("~/by-link", true), ("~/by-two", true)] } else { &[] };
        let cases: Vec<_> = plain.iter().chain(links).copied().collect();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(home.join("track"), home.join("by-parent")).unwrap();
            symlink("track/wt", home.join("by-link")).unwrap();
            symlink("by-link", home.join("by-two")).unwrap();
            symlink("loop", home.join("loop")).unwrap();
        }
        let set = |root: &str| fs::write(config.join(CONFIG), serde_json::json!({"roots":[root],"allowedMcpServers":["atlassian"]}).to_string()).unwrap();
        let before: Vec<_> = cases.iter().map(|(root, covers)| {
            set(root);
            let found = prospective_root(&config, &home, &wt).unwrap();
            assert_eq!((found.root.as_deref(), found.allowed_servers.len()), (covers.then_some(*root), *covers as usize), "{root}");
            // Only this question looks ahead
            assert_eq!(matching_root(&config, &home, &wt, "claude", false).unwrap().root.is_some(), *root == "~/track", "{root}");
            found
        }).collect();
        assert!(!wt.exists(), "it makes nothing");
        fs::create_dir(&wt).unwrap();
        for ((root, _), before) in cases.iter().zip(before) {
            set(root);
            assert_eq!(prospective_root(&config, &home, &wt).unwrap(), before, "{root}");
            assert_eq!(matching_root(&config, &home, &wt.join("new"), "claude", false).unwrap(), before, "{root}");
        }
        // A launch gets no more than a check before it showed
        let found = |root: &str, servers: &[&str]| RootMatch {
            root: Some(root.into()), folder: Some(wt.clone()), allowed_servers: servers.iter().map(|s| s.to_string()).collect(), ..Default::default()
        };
        let (one, two) = (found("~/track/wt", &["a"]), found("~/track/wt", &["a", "b"]));
        assert_eq!((two.clone().within(&one), one.clone().within(&two)), (one.clone(), one.clone()));
        for shown in [RootMatch::default(), found("~/by-link", &["a"]), RootMatch { folder: Some(home.join("track")), ..one.clone() }] {
            let left = one.clone().within(&shown);
            assert!(left.root.is_none() && left.folder.is_none() && left.allowed_servers.is_empty() && left.rejected.len() == 1, "{left:?}");
        }
        // The normal checks hold for it too
        fs::write(config.join(CONFIG), br#"{"roots":["~/config/wt"]}"#).unwrap();
        let found = prospective_root(&config, &home, &config.join("wt")).unwrap();
        assert!(found.root.is_none() && found.rejected[0].contains("inside the Agent MCR config directory"), "{found:?}");
    }

    #[test]
    fn rejects_home_its_ancestors_and_the_config_directory_tree() {
        let fixture = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(fixture.path()).unwrap();
        let home = base.join("home");
        let work = home.join("work");
        let config_parent = home.join("config");
        let config_dir = config_parent.join("agent-mcr");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir_all(config_dir.join("units")).unwrap();
        let settings = config_dir.join(CONFIG);
        fs::write(&settings, serde_json::json!({"roots": ["~", base, "~/config", "~/config/agent-mcr", "~/config/agent-mcr/units"]}).to_string()).unwrap();
        let matching = matching_root(&config_dir, &home, &work, "claude", false).unwrap();
        assert_eq!(matching.root, None);
        assert_eq!(matching.rejected.len(), 5);
        assert!(matching.rejected[..2].iter().all(|reason| reason.contains("the home folder or an ancestor")));
        assert!(matching.rejected[2..4].iter().all(|reason| reason.contains("contains the Agent MCR config directory")));
        // Also for a session that works right there (MCR-703, condition 20)
        assert!(matching.rejected[4].contains("inside the Agent MCR config directory"));
        assert_eq!(matching_root(&config_dir, &home, &config_dir.join("units"), "claude", false).unwrap().root, None);

        fs::write(&settings, br#"{"roots":["~/work","~/config"]}"#).unwrap();
        let matching = matching_root(&config_dir, &home, &work, "claude", false).unwrap();
        assert_eq!(matching.root.as_deref(), Some("~/work"));
        assert_eq!(matching.rejected.len(), 1);

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&home, home.join("home-link")).unwrap();
            fs::write(&settings, br#"{"roots":["~/home-link"]}"#).unwrap();
            let matching = matching_root(&config_dir, &home, &work, "claude", false).unwrap();
            assert_eq!(matching.root, None);
            assert!(matching.rejected[0].contains("the home folder or an ancestor"));
        }
    }

    #[test]
    fn windows_launch_uses_the_same_mode_and_tool_rules() {
        use crate::agents::{windows_args, Launch};
        let fixture = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(fixture.path()).unwrap();
        fs::create_dir(home.join("config")).unwrap();
        let worktree = home.join("work/wt/new");
        let outside = home.join("workshop");
        fs::create_dir_all(&worktree).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(home.join("config").join(CONFIG), br#"{"roots":["~/work"],"allowedMcpServers":["atlassian","Home-2_b"]}"#).unwrap();

        // The seed has no SRE role (MCR-25); this person saved theirs
        crate::roles::save(&home, crate::roles::SAVED_BEFORE).unwrap();
        let lead = crate::profiles::choose(&home, "lead@claude-opus").unwrap();
        let implementer = crate::profiles::choose(&home, "implementer@claude-opus").unwrap();
        let (executor, _) = crate::profiles::lower_of(&implementer, &lead.profile).unwrap();
        let validator = crate::profiles::choose(&home, "validator@claude-opus").unwrap();
        let (validator, _) = crate::profiles::lower_of(&validator, &lead.profile).unwrap();
        let sre = crate::profiles::choose(&home, "sre@claude-sonnet").unwrap();
        let backlog = crate::profiles::choose(&home, "backlog@claude-opus").unwrap();
        let custom = |mode| crate::profiles::parse(&format!("id = \"custom@mode\"\nversion = 1\nrole = \"custom\"\nadapter = \"claude\"\n[permissions]\nmode = \"{mode}\""), crate::profiles::Origin::Operator).unwrap();
        let custom_plan = custom("plan");
        let custom_edit = custom("acceptEdits");
        for (profile, cwd, mode, expect_delivery) in [
            (Some(&lead.profile), &worktree, "auto", true),
            (Some(&executor.profile), &worktree, "auto", false),
            (None, &worktree, "auto", false),
            (Some(&lead.profile), &outside, "acceptEdits", true),
            (Some(&validator.profile), &worktree, "auto", false),
            (Some(&sre.profile), &worktree, "auto", false),
            (Some(&sre.profile), &outside, "manual", false),
            (Some(&backlog.profile), &worktree, "auto", false),
            (Some(&backlog.profile), &outside, "manual", false),
            (Some(&custom_plan), &worktree, "plan", false),
            (Some(&custom_edit), &worktree, "auto", false),
        ] {
            let matched = matching_root(&home.join("config"), &home, cwd, "claude", false).unwrap();
            assert_eq!(matched.root.is_some(), cwd == &worktree);
            let launch = Launch { profile: "claude", agent: profile, auto_root: matched.root.as_deref(), allowed_servers: &matched.allowed_servers, settings: "claude-hooks.json", memory: true, ..Default::default() };
            let args = windows_args(&launch).unwrap();
            assert_eq!(&args[1..3], ["--permission-mode", mode]);
            let reason = match mode {
                "auto" => "root ~/work",
                "plan" => "profile mode kept under root ~/work",
                _ => "profile",
            };
            assert_eq!(launch.effective_mode(&[]).unwrap(), format!("{mode} ({reason})"));
            assert_eq!(args.iter().filter(|arg| *arg == "--permission-mode").count(), 1);
            let allowed: Vec<_> = args.iter().skip_while(|arg| *arg != "--allowedTools").skip(1)
                .take_while(|arg| !arg.starts_with("--")).map(String::as_str).collect();
            let mut expected = Vec::new();
            if expect_delivery {
                expected.extend(["Bash(git push origin *)", "Bash(gh pr merge --merge -- *)"]);
                assert!(args.iter().any(|arg| arg == "Bash(git push * --exec*)"));
            }
            // The harness rules on every launch (MCR-414), the operator's servers after them
            expected.extend(["mcp__mcr", "mcp__mcr-memory"]);
            if mode == "auto" {
                expected.extend(["mcp__atlassian", "mcp__Home-2_b"]);
            }
            assert_eq!(allowed, expected);
            if let Some(profile) = profile {
                assert!(profile.tools.deny.iter().all(|rule| args.contains(rule)));
            }
            // While memory is off its server is not allowed either (MCR-246)
            let off = windows_args(&Launch { memory: false, ..launch }).unwrap();
            assert!(!off.iter().any(|a| a.contains("mcr-memory")), "{off:?}");
        }
    }

    /// MCR-25: the code trusts no server by name. Without the key, or with an
    /// empty list, a launch under a root allows the harness's own and no other
    #[test]
    fn a_root_alone_allows_only_the_harness_servers() {
        use crate::agents::{command_line, windows_args, Launch};
        let fixture = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(fixture.path()).unwrap();
        fs::create_dir(home.join("config")).unwrap();
        let work = home.join("work");
        fs::create_dir(&work).unwrap();
        let loaded = crate::profiles::load(&home);
        let agents: Vec<_> = std::iter::once(None)
            .chain(loaded.profiles.iter().map(|e| &e.profile).filter(|p| p.adapter == "claude" && p.role != crate::profiles::Role::Supervisor).map(Some))
            .collect();
        assert!(agents.len() > 3);
        for settings in [r#"{"roots":["~/work"]}"#, r#"{"roots":["~/work"],"allowedMcpServers":[]}"#] {
            fs::write(home.join("config").join(CONFIG), settings).unwrap();
            let matched = matching_root(&home.join("config"), &home, &work, "claude", false).unwrap();
            assert!(matched.root.is_some() && matched.allowed_servers.is_empty());
            for agent in &agents {
                let launch = Launch { profile: "claude", agent: *agent, auto_root: matched.root.as_deref(), allowed_servers: &matched.allowed_servers, settings: "/cfg/claude-hooks.json", memory: true, ..Default::default() };
                assert!(launch.claude_uses_auto());
                let args = windows_args(&launch).unwrap();
                assert_eq!(args.iter().filter(|a| a.starts_with("mcp__")).collect::<Vec<_>>(), ["mcp__mcr", "mcp__mcr-memory"]);
                let line = command_line(&launch).unwrap();
                assert!(line.matches("mcp__").count() == 2 && line.contains(" 'mcp__mcr' 'mcp__mcr-memory' "), "{line}");
            }
        }
    }

    /// The operator's servers go to a Claude launch under a root and nowhere
    /// else: not outside a root, not to the root Supervisor, no other agent
    #[test]
    fn allowed_servers_reach_only_a_claude_launch_under_a_root() {
        use crate::agents::{command_line, windows_args, Launch};
        let fixture = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(fixture.path()).unwrap();
        fs::create_dir(home.join("config")).unwrap();
        let (work, outside) = (home.join("work"), home.join("workshop"));
        fs::create_dir(&work).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(home.join("config").join(CONFIG), br#"{"roots":["~/work"],"allowedMcpServers":["atlassian"]}"#).unwrap();
        let allowed = |cwd: &Path, supervisor| matching_root(&home.join("config"), &home, cwd, "claude", supervisor).unwrap().allowed_servers;
        assert_eq!(allowed(&work, false), ["atlassian"]);
        assert!(allowed(&outside, false).is_empty() && allowed(&work, true).is_empty());
        // Nor with a root that is refused, or none
        for settings in [r#"{"roots":["~"],"allowedMcpServers":["atlassian"]}"#, r#"{"allowedMcpServers":["atlassian"]}"#] {
            fs::write(home.join("config").join(CONFIG), settings).unwrap();
            assert!(allowed(&work, false).is_empty(), "{settings}");
        }
        let servers = ["atlassian".to_string()];
        let mut others = 0;
        for id in crate::agents::profiles().iter().map(|p| p.id) {
            for root in [None, Some("~/work")] {
                let plain = Launch { profile: id, exe: "/x/mcr", auto_root: root, settings: "/cfg/claude-hooks.json", mcp: "/cfg/claude-mcp.json", ..Default::default() };
                let given = Launch { allowed_servers: &servers, ..plain };
                let takes = id == "claude" && root.is_some();
                others += usize::from(!takes);
                assert_eq!(command_line(&given) != command_line(&plain), takes, "{id} {root:?}");
                assert_eq!(windows_args(&given) != windows_args(&plain), takes, "{id} {root:?}");
            }
        }
        assert!(others > 5);
    }

    /// A name that is not one whole server of somebody else's refuses the
    /// file, whatever the folder, in fixed words. The Supervisor's tools can
    /// type into a terminal, so no spelling of its server passes (MCR-76)
    #[test]
    fn a_bad_server_name_refuses_the_file() {
        let fixture = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(fixture.path()).unwrap();
        fs::create_dir(home.join("config")).unwrap();
        let work = home.join("work");
        fs::create_dir(&work).unwrap();
        let read = |roots: serde_json::Value, servers: serde_json::Value, agent: &str| {
            fs::write(home.join("config").join(CONFIG), serde_json::json!({"roots": roots, "allowedMcpServers": servers}).to_string()).unwrap();
            matching_root(&home.join("config"), &home, &work, agent, false)
        };
        let refused = |servers: serde_json::Value| {
            for (roots, agent) in [(serde_json::json!(["~/work"]), "claude"), (serde_json::json!(["~/work"]), "codex"), (serde_json::json!([]), "claude")] {
                assert_eq!(read(roots, servers.clone(), agent).err().as_deref(), Some(INVALID_SERVER), "{servers}");
            }
        };
        let longest = "a".repeat(MAX_SERVER_NAME);
        let many: Vec<String> = (0..=MAX_SERVERS).map(|i| format!("s{i}")).collect();
        for name in [
            "", "*", "atl*", "a b", "a.b", "a:b", "a/b", "a,b", "a(b)", "a'b", "a\"b", "a%b", "a\nb", "é",
            "atlassian__getJiraIssue", "mcp__atlassian", "_a", "a_", "_", &format!("{longest}a"),
            "supervisor", "Supervisor", "SUPERVISOR", "agent-mcr-supervisor", "Agent_MCR_Supervisor", "supervisor__terminal_write", "plugin_x_supervisor",
            crate::harness::SUPERVISOR_SERVER, "mcr", "MCR", crate::harness::AGENT_SERVER, "mcr-memory", "Mcr-Memory", crate::memory::SERVER,
        ] {
            // One bad name among good ones is enough
            refused(serde_json::json!([name]));
            refused(serde_json::json!(["atlassian", name]));
        }
        refused(serde_json::json!(many));
        for wrong in [serde_json::json!("atlassian"), serde_json::json!(null), serde_json::json!([1])] {
            assert_eq!(read(serde_json::json!(["~/work"]), wrong, "claude").err().as_deref(), Some(INVALID));
        }
        // The operator's text names every limit, with the numbers the check uses
        for limit in [format!("at most {MAX_SERVERS} names"), format!("at most {MAX_SERVER_NAME} letters"), format!("\"{}\"", crate::harness::SUPERVISOR_SERVER)] {
            assert!(INVALID_SERVER.contains(&limit), "{limit}");
        }
        // The service's log names the place, never the text
        let told = refused_servers(&["atlassian".into(), "private name".into()]).unwrap();
        assert_eq!(told, "name 2: a character that is not a letter, a digit, - or _");

        for good in [serde_json::json!(["atlassian", "claude_ai_Home", "home-assistant", "mcr-docs", "s3"]), serde_json::json!([longest]), serde_json::json!(many[1..])] {
            assert_eq!(serde_json::json!(read(serde_json::json!(["~/work"]), good.clone(), "claude").unwrap().allowed_servers), good);
        }
    }

    /// MCR-318: with plan first the session starts in plan whatever its
    /// mode, and gets the rules of the mode that follows: a root's allow
    /// list, a lead's delivery. Without it every line is as before
    #[test]
    fn plan_first_starts_in_plan_with_the_rules_of_the_mode_that_follows() {
        use crate::agents::{command_line, windows_args, Launch};
        let home = tempfile::tempdir().unwrap();
        let lead = crate::profiles::choose(home.path(), "lead@claude-opus").unwrap();
        assert!(lead.profile.plans_first());
        assert_eq!(lead.profile.permissions.mode.as_deref(), Some("acceptEdits"));
        let delivery = ["Bash(git push origin *)", "Bash(gh pr merge --merge -- *)"];
        let harness = ["mcp__mcr", "mcp__mcr-memory"];
        let servers = ["atlassian".to_string()];
        let root_rules = ["mcp__atlassian"];
        for (agent, root, reason, expected) in [
            (None, None, "at start, adapter default", harness.to_vec()),
            (None, Some("~/work"), "at start, root ~/work", [harness.as_slice(), root_rules.as_slice()].concat()),
            (Some(&lead.profile), None, "at start, profile", [delivery.as_slice(), harness.as_slice()].concat()),
            (Some(&lead.profile), Some("~/work"), "at start, root ~/work", [delivery.as_slice(), harness.as_slice(), root_rules.as_slice()].concat()),
        ] {
            let launch = Launch { profile: "claude", agent, auto_root: root, allowed_servers: if root.is_some() { &servers } else { &[] }, plan_first: true, settings: "claude-hooks.json", memory: true, ..Default::default() };
            let args = windows_args(&launch).unwrap();
            assert_eq!(&args[1..3], ["--permission-mode", "plan"]);
            assert_eq!(args.iter().filter(|arg| *arg == "--permission-mode").count(), 1);
            assert_eq!(launch.effective_mode(&[]).unwrap(), format!("plan ({reason})"));
            let allowed: Vec<_> = args.iter().skip_while(|arg| *arg != "--allowedTools").skip(1).take_while(|arg| !arg.starts_with("--")).map(String::as_str).collect();
            assert_eq!(allowed, expected, "{reason}");
            // A root still applies: the folder trust is recorded for the mode that follows
            assert_eq!(launch.claude_uses_auto(), root.is_some());
            let line = command_line(&launch).unwrap();
            assert!(line.starts_with("exec claude '--permission-mode' 'plan' "), "{line}");
            assert_eq!(line.matches("--permission-mode").count(), 1, "{line}");
            // Without it: the line of before
            let plain = Launch { plan_first: false, ..launch };
            let mode = if root.is_some() { "auto" } else { "acceptEdits" };
            assert_eq!(&windows_args(&plain).unwrap()[1..3], ["--permission-mode", mode]);
            // What the session's plan bit begins as
            assert!(launch.starts_in_plan() && !plain.starts_in_plan());
        }
        // A profile whose mode is plan already says nothing new
        let custom = crate::profiles::parse("id = \"custom@mode\"\nversion = 1\nrole = \"custom\"\nadapter = \"claude\"\n[permissions]\nmode = \"plan\"\nstart = \"plan\"", crate::profiles::Origin::Operator).unwrap();
        let launch = Launch { profile: "claude", agent: Some(&custom), auto_root: Some("~/work"), plan_first: true, settings: "claude-hooks.json", ..Default::default() };
        assert!(!launch.claude_uses_auto());
        assert_eq!(launch.effective_mode(&[]).unwrap(), "plan (at start, profile mode kept under root ~/work)");
        // Its mode alone starts it in plan, and the plan bit says so from
        // the start (review of 4e6c87d, 2); another agent never is
        let by_mode = Launch { plan_first: false, ..launch };
        assert!(by_mode.starts_in_plan() && windows_args(&by_mode).unwrap()[1..3] == ["--permission-mode", "plan"]);
        assert!(!Launch { profile: "codex", plan_first: true, ..Default::default() }.starts_in_plan());
    }

    #[test]
    fn trust_merges_after_a_claude_writer_and_keeps_other_fields() {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join(".claude.json");
        let lock = ConfigLock::acquire(&config).unwrap();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| update_trust(&config, &["/work/lead".into()]).unwrap());
            let second = scope.spawn(|| update_trust(&config, &["/work/executor".into()]).unwrap());
            fs::write(&config, br#"{"other":123456789012345678901234567890,"projects":{"/work/executor":{"hasTrustDialogAccepted":false,"someFutureField":[1,2]},"/other":{"existing":true}}}"#).unwrap();
            drop(lock);
            first.join().unwrap();
            second.join().unwrap();
        });
        let bytes = fs::read(&config).unwrap();
        let all: Fields = serde_json::from_slice(&bytes).unwrap();
        let projects = fields(&all, "projects").unwrap();
        let executor = fields(&projects, "/work/executor").unwrap();
        assert_eq!(all["other"].get(), "123456789012345678901234567890");
        assert_eq!(projects["/other"].get(), r#"{"existing":true}"#);
        assert_eq!(executor["someFutureField"].get(), "[1,2]");
        assert_eq!(executor[ACCEPTED].get(), "true");
        assert_eq!(fields(&projects, "/work/lead").unwrap()[ACCEPTED].get(), "true");
        let lock = ConfigLock::acquire(&config).unwrap();
        update_trust(&config, &["/work/executor".into()]).unwrap();
        assert_eq!(fs::read(&config).unwrap(), bytes);
        drop(lock);
        // Two folders are one write: with either unreadable, neither is recorded
        update_trust(&config, &["/work/one".into(), "/work/two".into()]).unwrap();
        let read = |name: &str| fields(&fields(&serde_json::from_slice(&fs::read(&config).unwrap()).unwrap(), "projects").unwrap(), name).unwrap();
        assert!(trust_is_set(&read("/work/one")) && trust_is_set(&read("/work/two")));
        fs::write(&config, r#"{"projects":{"/work/two":false}}"#).unwrap();
        assert!(update_trust(&config, &["/work/one".into(), "/work/two".into()]).is_err());
        assert_eq!(fs::read_to_string(&config).unwrap(), r#"{"projects":{"/work/two":false}}"#);
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
    }

    #[test]
    fn only_windows_waits_out_a_refusal_and_never_another_error() {
        let refused = || io::Error::from(io::ErrorKind::PermissionDenied);
        let mut calls = 0;
        let after_two = patiently(|| {
            calls += 1;
            if calls < 3 { Err(refused()) } else { Ok(calls) }
        });
        if cfg!(windows) {
            assert_eq!(after_two.unwrap(), 3);
        } else {
            assert_eq!(after_two.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(calls, 1);
        }
        let mut calls = 0;
        let missing = patiently::<()>(|| {
            calls += 1;
            Err(io::Error::from(io::ErrorKind::NotFound))
        });
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(calls, 1);
        let started = Instant::now();
        let lasting = patiently::<()>(|| Err(refused()));
        assert_eq!(lasting.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(started.elapsed() < SHARING_PATIENCE + Duration::from_secs(5));
    }

    #[test]
    fn trust_leaves_an_unreadable_shape_in_place_and_creates_a_missing_config() {
        let home = tempfile::tempdir().unwrap();
        let config = claude_config(home.path(), None).unwrap();
        update_trust(&config, &["/work".into()]).unwrap();
        let contents: serde_json::Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
        assert_eq!(contents, serde_json::json!({"projects":{"/work":{ACCEPTED:true}}}));
        for damaged in [r#"{"projects":["new-format"]}"#, r#"{"projects":{"/work":false}}"#, "{truncated", "[]"] {
            fs::write(&config, damaged).unwrap();
            assert!(update_trust(&config, &["/work".into()]).is_err(), "{damaged}");
            assert_eq!(fs::read_to_string(&config).unwrap(), damaged);
            assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
        }
    }

    /// MCR-703, condition 18: a notice and nothing more
    #[test]
    fn a_change_made_outside_settings_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(CONFIG);
        let vault = crate::vault::Held::default();
        let is = |changed: bool, first: bool| serde_json::json!({"changed": changed, "first": first});
        assert_eq!(changed(dir.path(), &vault), is(false, true));
        // Written by hand before Settings ever wrote it: told once, as such
        fs::write(&file, br#"{"roots":["~/work"]}"#).unwrap();
        assert_eq!(changed(dir.path(), &vault), is(true, true));
        mark_known(dir.path(), &vault).unwrap();
        assert_eq!(changed(dir.path(), &vault), is(false, false));
        fs::write(&file, br#"{"roots":["~/work","~/more"]}"#).unwrap();
        assert_eq!(changed(dir.path(), &vault), is(true, false));
        fs::remove_file(&file).unwrap();
        assert_eq!(changed(dir.path(), &vault), is(true, false));
        mark_known(dir.path(), &vault).unwrap();
        assert_eq!(changed(dir.path(), &vault), is(false, true));
        // What cannot be read, or a store that does not answer, is never "unchanged"
        vault.refuse(Some(crate::vault::KEYCHAIN_REFUSED));
        assert_eq!(changed(dir.path(), &vault), serde_json::json!({"unknown": crate::vault::KEYCHAIN_REFUSED.0}));
        assert!(mark_known(dir.path(), &vault).is_err());
        vault.refuse(None);
        fs::create_dir(&file).unwrap();
        assert_eq!(changed(dir.path(), &vault), serde_json::json!({"unknown": CANNOT_READ}));
        assert!(mark_known(dir.path(), &vault).is_err());
    }
}
