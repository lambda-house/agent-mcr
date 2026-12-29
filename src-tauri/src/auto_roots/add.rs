//! Adding a root (MCR-703 part 2): which folders are refused, what the native
//! dialog says, and the write after the person's yes. macOS only; the picker
//! and the dialog themselves are in `harness_commands::auto_roots_add`.

use super::{lock, plain, read, replace, CONFIG};
use crate::auto_mode::{self, RootState};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The dialog's own words. Three buttons on purpose: measured with NSAlert on
/// macOS 27.3, Return and Enter press the first one and Escape the one called
/// Cancel, so no key that was typed ahead adds a folder. With two, Return
/// adds, or Escape does nothing
pub const TITLE: &str = "Let agents work in this folder without asking?";
pub const ADD: &str = "Add folder";
pub const DONT: &str = "Don\u{2019}t Add";
pub const CANCEL: &str = "Cancel";

/// As much of a path as the dialog shows whole
const MAX_SHOWN: usize = 200;
const COUNT_FOR: Duration = Duration::from_secs(2);

/// Folders where the system, its programs or other people's files are. `/` and
/// `/Users` are above the home folder, which is refused by itself
const SYSTEM: &[&str] = &[
    "/System", "/Library", "/Applications", "/usr", "/bin", "/sbin", "/opt", "/etc", "/private", "/var", "/dev", "/cores", "/Network", "/nix", "/Users/Shared",
];
const TEMPORARY: &[&str] = &["/tmp", "/private/tmp", "/var/tmp", "/private/var/tmp", "/private/var/folders"];

/// What the refusals go by, apart from the folder itself
pub struct Around {
    pub home: PathBuf,
    pub config: PathBuf,
    /// Where `CLAUDE_CONFIG_DIR` and `CODEX_HOME` point, by the app's own
    /// environment and the login shell's, which the sessions have
    pub agent_homes: Vec<PathBuf>,
    pub temporary: Vec<PathBuf>,
    pub system: Vec<PathBuf>,
}

impl Around {
    pub fn this_mac(config: &Path, home: &Path) -> Result<Self, String> {
        let vars = login_vars()?;
        Ok(Self {
            home: home.to_path_buf(),
            config: config.to_path_buf(),
            agent_homes: agent_homes(AGENT_HOMES.iter().filter_map(|v| std::env::var(v).ok()).chain(vars))?,
            temporary: TEMPORARY.iter().map(PathBuf::from).chain([std::env::temp_dir()]).collect(),
            system: SYSTEM.iter().map(PathBuf::from).collect(),
        })
    }
}

const AGENT_HOMES: [&str; 2] = ["CLAUDE_CONFIG_DIR", "CODEX_HOME"];

fn agent_homes(values: impl Iterator<Item = String>) -> Result<Vec<PathBuf>, String> {
    values
        .filter(|v| !v.is_empty())
        .map(|v| {
            let path = PathBuf::from(v);
            if path.is_absolute() { Ok(path) } else { Err("Not added: CLAUDE_CONFIG_DIR or CODEX_HOME is not an absolute path, so the folder can't be checked against it".to_string()) }
        })
        .collect()
}

/// The two variables as the login shell sets them: the app itself, started
/// from the Finder, does not have them. No answer refuses the folder
fn login_vars() -> Result<Vec<String>, String> {
    let nonce = crate::runner::random_id();
    let argv = crate::harness::login_argv(vars_script(&nonce));
    let out = match crate::bounded::run(&argv, Some(Path::new("/")), &[], Instant::now() + Duration::from_secs(10), 256 * 1024) {
        Ok(ran) => ran.out,
        Err(crate::bounded::Fault::Timeout { out }) => out,
        Err(crate::bounded::Fault::NotStarted) => String::new(),
    };
    vars_said(&out, &nonce).ok_or_else(|| "Not added: your login shell did not say where Claude Code and Codex keep their settings. Try again.".into())
}

fn vars_script(nonce: &str) -> String {
    format!("printf '\\n%s\\0%s\\0%s\\0%s\\0' 'AMCR-HOMES-{nonce}' \"$CLAUDE_CONFIG_DIR\" \"$CODEX_HOME\" 'END-{nonce}'")
}

fn vars_said(out: &str, nonce: &str) -> Option<Vec<String>> {
    let body = out.split_once(&format!("AMCR-HOMES-{nonce}\0"))?.1;
    let body = body.split_once(&format!("\0END-{nonce}\0"))?.0;
    let vars: Vec<String> = body.split('\0').map(str::to_owned).collect();
    (vars.len() == AGENT_HOMES.len()).then_some(vars)
}

/// A place with the identity (device and inode) of itself and of every folder
/// above it, so a comparison holds also where one folder has two spellings
struct Spot {
    path: PathBuf,
    /// The place itself; none when it is not there
    id: Option<(u64, u64)>,
    chain: Vec<(u64, u64)>,
}

/// A place that need not be there: what exists of it is resolved
fn spot(path: &Path) -> Result<Spot, String> {
    let unknown = |e: std::io::Error| format!("Not added: {} can't be checked ({e})", path.display());
    let mut rest = Vec::new();
    let mut at = path.to_path_buf();
    let real = loop {
        match dunce::canonicalize(&at) {
            Ok(real) => break real,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let (Some(name), Some(up)) = (at.file_name().map(|n| n.to_owned()), at.parent().map(Path::to_path_buf)) else { return Err(unknown(e)) };
                rest.push(name);
                at = up;
            }
            Err(e) => return Err(unknown(e)),
        }
    };
    let chain = real
        .ancestors()
        .map(|p| std::fs::metadata(p).map(|m| (m.dev(), m.ino())))
        .collect::<Result<Vec<_>, _>>()
        .map_err(unknown)?;
    let id = if rest.is_empty() { chain.first().copied() } else { None };
    let path = rest.iter().rev().fold(real, |p, name| p.join(name));
    Ok(Spot { path, id, chain })
}

impl Spot {
    /// It is `other`, or a folder above it
    fn holds(&self, other: &Spot) -> bool {
        other.path.starts_with(&self.path) || self.id.is_some_and(|id| other.chain.contains(&id))
    }
}

/// The folder as it was resolved: the same three after the click, or no write
#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub path: String,
    dev: u64,
    ino: u64,
}

/// Whether the dialog can show this path so that the person reads what it is.
/// Refused, never cleaned: a cleaned one would name another folder
fn readable(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or("Not added: the folder's path holds characters that are not text")?;
    if text.chars().count() > MAX_SHOWN {
        return Err(format!("Not added: the folder's path is longer than {MAX_SHOWN} characters, too long to show whole"));
    }
    if let Some(c) = text.chars().find(|c| !plain(*c)) {
        return Err(format!("Not added: the folder's path holds a character that can't be shown safely (U+{:04X})", c as u32));
    }
    if text.contains("  ") || text.split('/').any(|part| part != part.trim()) {
        return Err("Not added: a name in the folder's path starts or ends with a space, or holds two in a row".into());
    }
    Ok(text.to_owned())
}

/// The folder that was picked, resolved, or why it can't be a root
pub fn judge(around: &Around, picked: &Path) -> Result<Folder, String> {
    let no = |why: &str| Err(format!("Not added: {why}"));
    let folder = spot(picked)?;
    let path = readable(&folder.path)?;
    let Some((dev, ino)) = folder.id else { return no("the folder is not there any more") };
    if !std::fs::metadata(&folder.path).is_ok_and(|m| m.is_dir()) {
        return no("that is not a folder");
    }
    let home = spot(&around.home)?;
    if folder.holds(&home) {
        return no("it is your home folder or a folder above it");
    }
    let apart = |place: &Path, why: &str| -> Result<(), String> {
        let place = spot(place)?;
        if folder.holds(&place) || place.holds(&folder) { Err(format!("Not added: {why}")) } else { Ok(()) }
    };
    apart(&around.config, "it holds Agent MCR's own settings, or is inside them")?;
    for place in &around.agent_homes {
        apart(place, "it holds the settings of Claude Code or Codex, or is inside them")?;
    }
    apart(&around.home.join("Library"), "it is in your Library folder")?;
    // Every folder of the home folder whose name starts with a dot, where a
    // link leads too: .claude, .codex, .ssh, .aws, .kube, .config, .gnupg and any other
    if folder.path.strip_prefix(&home.path).is_ok_and(|rest| rest.to_string_lossy().starts_with('.')) {
        return no("it is a hidden folder of your home folder, where programs keep settings and keys");
    }
    let entries = std::fs::read_dir(&home.path).and_then(|all| all.collect::<Result<Vec<_>, _>>()).map_err(|e| format!("Not added: your home folder can't be read ({e})"))?;
    for entry in entries.iter().filter(|e| e.file_name().to_string_lossy().starts_with('.') && e.path().is_dir()) {
        apart(&entry.path(), "it holds a hidden folder of your home folder, where programs keep settings and keys, or is inside one")?;
    }
    for cache in crate::agents::CODEX_CACHES {
        apart(&auto_mode::expand(&around.home, cache)?, "it holds a shared build cache, or is inside one")?;
    }
    for place in &around.temporary {
        apart(place, "it is a temporary folder")?;
    }
    if folder.path.starts_with("/Volumes") {
        return no("it is on another volume");
    }
    for place in &around.system {
        apart(place, "it is a folder of the system")?;
    }
    own_volume(&folder.path)?;
    // Whoever can write a folder on the way can put another in this one's place
    let inside = home.holds(&folder);
    for (n, at) in folder.path.ancestors().enumerate() {
        if inside && n > 1 && at == home.path.parent().unwrap_or(Path::new("/")) {
            break;
        }
        let meta = std::fs::metadata(at).map_err(|e| format!("Not added: {} can't be checked ({e})", at.display()))?;
        // SAFETY: geteuid has no preconditions
        let me = unsafe { libc::geteuid() };
        guarded(meta.uid(), meta.mode(), me, n > 1)?;
        if others_by_list(at)? {
            return no("an access list on it, or on a folder above it, lets others change it");
        }
    }
    Ok(Folder { path, dev, ino })
}

/// The owner and the permission bits of the folder (`above` false: it or the
/// one that holds it) or of a folder further up, which may be the system's
fn guarded(owner: u32, mode: u32, me: u32, above: bool) -> Result<(), String> {
    if owner != me && !(above && owner == 0) {
        return Err("Not added: it, or a folder above it, does not belong to you".into());
    }
    if mode & 0o022 != 0 {
        return Err("Not added: others can write to it, or to a folder above it. In a terminal, chmod go-w takes that away.".into());
    }
    Ok(())
}

/// Not a network or removable volume: only the Mac's own system and data ones
#[cfg(target_os = "macos")]
fn own_volume(path: &Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let unknown = || "Not added: the volume it is on can't be told".to_string();
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| unknown())?;
    let mut fs = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: a terminated path, and room for one statfs that the call fills
    if unsafe { libc::statfs(path.as_ptr(), fs.as_mut_ptr()) } != 0 {
        return Err(unknown());
    }
    // SAFETY: the call succeeded, so it is filled, and its name is terminated
    let mount = unsafe { std::ffi::CStr::from_ptr(fs.assume_init_ref().f_mntonname.as_ptr()) };
    mac_volume(&mount.to_string_lossy())
}

#[cfg(not(target_os = "macos"))]
fn own_volume(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn mac_volume(mount: &str) -> Result<(), String> {
    if matches!(mount, "/" | "/System/Volumes/Data") { Ok(()) } else { Err("Not added: it is on a network, removable or other volume".into()) }
}

/// Whether an access list grants a write: the permission bits do not show it.
/// Any grant counts, whoever it names. The denials macOS itself sets on the
/// home folder and its known folders do not
#[cfg(target_os = "macos")]
fn others_by_list(path: &Path) -> Result<bool, String> {
    use std::os::raw::{c_char, c_int, c_void};
    use std::os::unix::ffi::OsStrExt;
    const EXTENDED: c_int = 0x100;
    const FIRST: c_int = 0;
    const NEXT: c_int = -1;
    const ALLOW: c_int = 1;
    // sys/acl.h: write or add a file, delete, append or add a folder, delete a
    // child, write attributes, extended attributes and security, take ownership
    const WRITES: u64 = 1 << 2 | 1 << 4 | 1 << 5 | 1 << 6 | 1 << 8 | 1 << 10 | 1 << 12 | 1 << 13;
    extern "C" {
        fn acl_get_file(path: *const c_char, kind: c_int) -> *mut c_void;
        fn acl_get_entry(acl: *mut c_void, which: c_int, entry: *mut *mut c_void) -> c_int;
        fn acl_get_tag_type(entry: *mut c_void, tag: *mut c_int) -> c_int;
        fn acl_get_permset_mask_np(entry: *mut c_void, mask: *mut u64) -> c_int;
        fn acl_free(acl: *mut c_void) -> c_int;
    }
    let unknown = || "Not added: who can write to it can't be told".to_string();
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| unknown())?;
    // SAFETY: a terminated path; the list is used only below and freed once
    let acl = unsafe { acl_get_file(path.as_ptr(), EXTENDED) };
    if acl.is_null() {
        // No list at all is ENOENT, for a folder that is there
        return if std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) { Ok(false) } else { Err(unknown()) };
    }
    let mut found = Ok(false);
    let mut which = FIRST;
    loop {
        let mut entry = std::ptr::null_mut();
        // SAFETY: `acl` is live; an entry points into it and is not kept
        if unsafe { acl_get_entry(acl, which, &mut entry) } != 0 {
            break;
        }
        which = NEXT;
        let (mut tag, mut mask) = (0, 0);
        // SAFETY: `entry` came from the call above, both results are ours
        if unsafe { acl_get_tag_type(entry, &mut tag) != 0 || acl_get_permset_mask_np(entry, &mut mask) != 0 } {
            found = Err(unknown());
            break;
        }
        if tag == ALLOW && mask & WRITES != 0 {
            found = Ok(true);
            break;
        }
    }
    // SAFETY: from acl_get_file, freed once
    unsafe { acl_free(acl) };
    found
}

#[cfg(not(target_os = "macos"))]
fn others_by_list(_path: &Path) -> Result<bool, String> {
    Ok(false)
}

/// How many Git checkouts are in the folder; none when the time was up first
fn repositories(path: &Path, wait: Duration) -> Option<usize> {
    let (done, answer) = std::sync::mpsc::channel();
    let path = path.to_path_buf();
    let until = Instant::now() + wait;
    // Apart, so that a folder that never answers holds up nothing but this count
    std::thread::Builder::new().name("auto-roots-count".into()).spawn(move || { let _ = done.send(counted(path, until)); }).ok()?;
    answer.recv_timeout(wait).ok().flatten()
}

fn counted(path: PathBuf, until: Instant) -> Option<usize> {
    let mut left = vec![path];
    let mut found = 0;
    while let Some(folder) = left.pop() {
        // One that can't be read makes the number a guess
        for entry in std::fs::read_dir(folder).ok()? {
            if Instant::now() >= until {
                return None;
            }
            let entry = entry.ok()?;
            if entry.file_name() == ".git" {
                found += 1;
            } else if entry.file_type().ok()?.is_dir() {
                left.push(entry.path());
            }
        }
    }
    Some(found)
}

/// Everything a yes gives. The path comes first and whole
fn question(path: &str, repositories: Option<usize>, servers: &[String], domains: &[String]) -> String {
    let wide = match repositories {
        Some(0) => "No Git repository is in it now.".to_string(),
        Some(1) => "1 Git repository is in it now.".to_string(),
        Some(n) => format!("{n} Git repositories are in it now."),
        None => "The Git repositories in it were not counted.".to_string(),
    };
    let network = if domains.is_empty() { String::new() } else {
        format!("Codex commands using the socket profile may send data to {} without a network prompt.\n\n", domains.join(", "))
    };
    let servers = if servers.is_empty() { "None is named in allowedMcpServers.".to_string() } else { format!("From allowedMcpServers: {}.", servers.join(", ")) };
    format!(
        "{path}\n\n{wide} This covers every project, clone and worktree in it, now and later.\n\n\
        Claude Code sessions there start in auto mode, also with a profile set to manual: those you start, with or without a profile, those that agents start, and every restart, resume and fork. Only Claude\u{2019}s own classifier then limits commands such as kubectl.\n\n\
        Claude Code trusts each folder it starts in: a repository\u{2019}s own settings, hooks and MCP servers load without asking. That trust stays after you remove the folder here.\n\n\
        MCP servers used without asking: Agent MCR\u{2019}s own. {servers}\n\n\
        Codex\u{2019}s own reviewer answers for Codex sessions that qualify. They may use Unix sockets in {sockets}, and network ports if the firewall is on when they start. A port can listen on every address, and stays open if the firewall goes off.\n\n\
        {network}They may also write to the shared build caches of cargo, sbt, Ivy and Coursier. Later builds outside a sandbox run what is in them.",
        sockets = crate::agents::CODEX_SOCKETS,
    )
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Added(String),
    /// A root covers it already: nothing was asked or written
    Covered { path: String, by: String },
    Cancelled,
}

/// From the picked folder to the write. `ask` shows the native dialog with the
/// text it is given and answers whether the person pressed Add folder
pub fn add(around: &Around, picked: &Path, ask: impl FnOnce(&str) -> bool) -> Result<Outcome, String> {
    let folder = judge(around, picked)?;
    let held = read(&around.config, &around.home)?;
    let resolve = |p: &Path| dunce::canonicalize(p).map_err(|e| format!("Not added: {} can't be resolved ({e})", p.display()));
    let (home, config) = (resolve(&around.home)?, resolve(&around.config)?);
    for root in &held.settings.roots {
        // One that can't be resolved covers nothing now; the list says so
        if let Ok(RootState::Used(over)) = auto_mode::root_state(&around.home, &home, &config, root) {
            if spot(&over)?.holds(&spot(picked)?) {
                return Ok(Outcome::Covered { path: folder.path, by: super::shown(root) });
            }
        }
    }
    let text = question(&folder.path, repositories(Path::new(&folder.path), COUNT_FOR), &held.settings.allowed_servers, &held.settings.codex_domains);
    if !ask(&text) {
        return Ok(Outcome::Cancelled);
    }
    // The dialog may have stood for hours. What was picked and what was shown
    // must both still be that folder
    for path in [picked, Path::new(&folder.path)] {
        if judge(around, path)? != folder {
            return Err("Not added: the folder changed while you were asked. Choose it again.".into());
        }
    }
    let lock = lock(&around.config)?;
    let mut roots = held.settings.roots.clone();
    roots.push(folder.path.clone());
    replace(&around.config, &around.home, &held, &roots, &lock).map_err(|e| format!("Not added: {e}"))?;
    eprintln!("auto-mode: the operator added a root to {CONFIG}");
    Ok(Outcome::Added(folder.path))
}

#[cfg(test)]
mod tests {
    use super::super::{tests::fixture, CHANGED};
    use super::*;
    use serde_json::{json, Value};
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    struct Rig {
        dir: tempfile::TempDir,
        around: Around,
        work: PathBuf,
    }

    /// Below a temporary folder of its own, so neither list has the real ones
    fn rig() -> Rig {
        let (dir, home, config) = fixture();
        for path in [&home, &home.join("work")] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::create_dir(home.join("Library")).unwrap();
        let work = home.join("work");
        Rig { dir, around: Around { home, config, agent_homes: vec![], temporary: vec![], system: vec![] }, work }
    }

    fn refused(rig: &Rig, picked: &Path, why: &str) {
        let said = add(&rig.around, picked, |_| panic!("asked about {}", picked.display())).unwrap_err();
        assert!(said.starts_with("Not added: ") && said.contains(why), "{}: {said}", picked.display());
        assert!(!rig.around.config.join(CONFIG).exists());
    }

    fn made(path: PathBuf) -> PathBuf {
        fs::create_dir_all(&path).unwrap();
        for at in path.ancestors().take(2) {
            fs::set_permissions(at, fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    fn roots(rig: &Rig) -> Value {
        serde_json::from_slice::<Value>(&fs::read(rig.around.config.join(CONFIG)).unwrap()).unwrap()["roots"].clone()
    }

    #[test]
    fn a_yes_writes_the_resolved_folder_and_the_launch_uses_it() {
        let rig = rig();
        let link = rig.around.home.join("to-work");
        symlink(&rig.work, &link).unwrap();
        let path = rig.work.display().to_string();
        let done = add(&rig.around, &link, |text| { assert!(text.starts_with(&format!("{path}\n\n"))); true }).unwrap();
        assert_eq!(done, Outcome::Added(path.clone()));
        let file = rig.around.config.join(CONFIG);
        assert_eq!(roots(&rig), json!([path]));
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let matched = auto_mode::matching_root(&rig.around.config, &rig.around.home, &rig.work, "claude", false).unwrap();
        assert_eq!(matched.root.as_deref(), Some(path.as_str()));
        // Covered already: said, not asked, not written
        let before = fs::read(&file).unwrap();
        let below = made(rig.work.join("repo"));
        for covered in [&rig.work, &below, &link] {
            assert!(matches!(add(&rig.around, covered, |_| panic!("asked")).unwrap(), Outcome::Covered { by, .. } if by == path));
        }
        assert_eq!(fs::read(&file).unwrap(), before);
        // Another folder joins it, and the servers stay
        fs::write(&file, json!({"roots": [path], "allowedMcpServers": ["atlassian"]}).to_string()).unwrap();
        let other = made(rig.around.home.join("other"));
        add(&rig.around, &other, |text| { assert!(text.contains("From allowedMcpServers: atlassian.")); true }).unwrap();
        assert_eq!(roots(&rig), json!([path, other.display().to_string()]));
        assert!(fs::read_to_string(&file).unwrap().contains("atlassian"));
    }

    #[test]
    fn a_no_writes_nothing() {
        let rig = rig();
        assert_eq!(add(&rig.around, &rig.work, |_| false).unwrap(), Outcome::Cancelled);
        assert!(!rig.around.config.join(CONFIG).exists());
    }

    #[test]
    fn home_the_settings_and_every_hidden_folder_are_refused_above_and_inside() {
        let mut rig = rig();
        let home = rig.around.home.clone();
        refused(&rig, &home, "home folder or a folder above");
        refused(&rig, home.parent().unwrap(), "home folder or a folder above");
        refused(&rig, Path::new("/"), "home folder or a folder above");
        symlink(&home, rig.work.join("up")).unwrap();
        refused(&rig, &rig.work.join("up"), "home folder or a folder above");
        refused(&rig, &home.join("state"), "Agent MCR's own settings");
        refused(&rig, &rig.around.config.clone(), "Agent MCR's own settings");
        refused(&rig, &made(rig.around.config.join("units")), "Agent MCR's own settings");
        for name in [".claude", ".codex", ".ssh", ".aws", ".kube", ".config", ".gnupg", ".anything"] {
            refused(&rig, &made(home.join(name)), "hidden folder");
            refused(&rig, &made(home.join(name).join("in/it")), "hidden folder");
        }
        refused(&rig, &home.join("Library"), "Library");
        refused(&rig, &made(home.join("Library/Caches/x")), "Library");
        // A hidden folder that is a link: where it leads counts, above and inside
        let kept = made(home.join("dotfiles/config"));
        symlink(&kept, home.join(".linked")).unwrap();
        refused(&rig, &home.join("dotfiles"), "hidden folder");
        refused(&rig, &made(kept.join("deep")), "hidden folder");
        // Where the variables point, there or not
        let claude = made(home.join("own/claude"));
        rig.around.agent_homes = vec![claude.clone(), home.join("later/codex")];
        for at in [home.join("own"), claude.clone(), made(claude.join("projects")), made(home.join("later"))] {
            refused(&rig, &at, "Claude Code or Codex");
        }
        // A hidden folder further down is the project's own
        assert!(judge(&rig.around, &made(rig.work.join(".github"))).is_ok());
    }

    #[test]
    fn a_build_cache_a_temporary_and_a_system_folder_are_refused() {
        let mut rig = rig();
        let home = rig.around.home.clone();
        let moved = made(home.join("caches/ivy"));
        made(home.join(".ivy2"));
        symlink(&moved, home.join(".ivy2/cache")).unwrap();
        refused(&rig, &home.join("caches"), "build cache");
        refused(&rig, &moved, "build cache");
        rig.around.temporary = vec![made(home.join("t/tmp"))];
        rig.around.system = vec![made(home.join("s/sys"))];
        for (at, why) in [("t", "temporary"), ("t/tmp", "temporary"), ("t/tmp/x", "temporary"), ("s", "of the system"), ("s/sys", "of the system"), ("s/sys/x", "of the system")] {
            refused(&rig, &made(home.join(at)), why);
        }
        // What the app itself goes by, on the real places, read only
        rig.around.temporary = TEMPORARY.iter().map(PathBuf::from).chain([std::env::temp_dir()]).collect();
        rig.around.system = SYSTEM.iter().map(PathBuf::from).collect();
        refused(&rig, &std::env::temp_dir(), "home folder or a folder above");
        refused(&rig, &rig.work.clone(), "temporary");
        for at in ["/usr/local", "/etc", "/opt", "/usr/bin"] {
            if Path::new(at).is_dir() { refused(&rig, Path::new(at), "of the system"); }
        }
        #[cfg(target_os = "macos")]
        for at in ["/System/Library", "/Library", "/Applications", "/private/etc", "/Users/Shared"] {
            refused(&rig, Path::new(at), "of the system");
        }
        #[cfg(target_os = "macos")]
        refused(&rig, Path::new("/Volumes"), "another volume");
    }

    #[test]
    fn a_network_or_removable_volume_is_refused() {
        assert!(mac_volume("/").is_ok() && mac_volume("/System/Volumes/Data").is_ok());
        for mount in ["/Volumes/USB", "/Volumes/share", "/Users/me/mounted", "/System/Volumes/Preboot", ""] {
            assert!(mac_volume(mount).is_err(), "{mount}");
        }
        #[cfg(target_os = "macos")]
        assert!(own_volume(Path::new("/dev")).is_err() && own_volume(&rig().work).is_ok());
    }

    #[test]
    fn a_folder_others_can_write_or_own_is_refused() {
        let rig = rig();
        let deep = made(rig.work.join("a/b"));
        for (at, mode) in [(&deep, 0o775), (&deep, 0o757), (&rig.work.join("a"), 0o775), (&rig.work, 0o777), (&rig.around.home, 0o775)] {
            fs::set_permissions(at, fs::Permissions::from_mode(mode)).unwrap();
            refused(&rig, &deep, "others can write");
            fs::set_permissions(at, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(judge(&rig.around, &deep).is_ok());
        assert!(guarded(501, 0o755, 501, false).is_ok() && guarded(0, 0o755, 501, true).is_ok());
        for (owner, above) in [(0, false), (502, false), (502, true)] {
            assert!(guarded(owner, 0o755, 501, above).unwrap_err().contains("belong to you"));
        }
    }

    /// An access list grants what the permission bits do not show
    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_with_an_access_list_that_grants_a_write_is_refused() {
        let rig = rig();
        let deep = made(rig.work.join("a/b"));
        let chmod = |args: &[&str], at: &Path| assert!(std::process::Command::new("/bin/chmod").args(args).arg(at).status().unwrap().success());
        chmod(&["+a", "everyone deny delete"], &rig.work);
        chmod(&["+a", "everyone allow list,search,readattr"], &deep);
        assert!(judge(&rig.around, &deep).is_ok());
        for at in [&deep, &rig.work] {
            chmod(&["+a", "everyone allow add_file"], at);
            refused(&rig, &deep, "access list");
            chmod(&["-a", "everyone allow add_file"], at);
        }
        assert!(judge(&rig.around, &deep).is_ok());
    }

    #[test]
    fn a_path_that_cannot_be_shown_as_it_is_is_refused() {
        let rig = rig();
        for name in ["a\nb", "a\tb", "a\u{1b}[2Jb", "a\u{202e}b", "a\u{2066}b", "a\u{200b}b", "a\u{feff}b", "a\u{ad}b", "a\u{3164}b", "a\u{e000}b", "a\u{e0041}b", "e\u{301}", "\u{5d0}\u{5d1}", "\u{627}", "a  b", " a", "a ", "a\u{a0}b"] {
            let at = rig.work.join(name);
            assert!(readable(&at).is_err(), "{name:?}");
            refused(&rig, &made(at), "");
        }
        for name in ["My project", "caf\u{e9}", "\u{65e5}\u{672c}", "a-b_c.d (2)"] {
            assert!(judge(&rig.around, &made(rig.work.join(name))).is_ok(), "{name}");
        }
        assert!(readable(Path::new(&format!("/{}", "a".repeat(MAX_SHOWN - 1)))).is_ok());
        assert!(readable(Path::new(&format!("/{}", "a".repeat(MAX_SHOWN)))).unwrap_err().contains("too long"));
        use std::os::unix::ffi::OsStrExt;
        assert!(readable(Path::new(std::ffi::OsStr::from_bytes(b"/a\xff"))).unwrap_err().contains("not text"));
    }

    #[test]
    fn a_folder_or_file_that_changed_while_the_person_was_asked_is_not_written() {
        let rig = rig();
        let file = rig.around.config.join(CONFIG);
        let changed = "the folder changed";
        // Another folder in its place
        let swap = || { fs::rename(&rig.work, rig.around.home.join("was")).unwrap(); made(rig.work.clone()); true };
        assert!(add(&rig.around, &rig.work, |_| swap()).unwrap_err().contains(changed));
        // The link that was picked leads elsewhere
        let (link, other) = (rig.around.home.join("link"), made(rig.around.home.join("other")));
        symlink(&rig.work, &link).unwrap();
        assert!(add(&rig.around, &link, |_| { fs::remove_file(&link).unwrap(); symlink(&other, &link).unwrap(); true }).unwrap_err().contains(changed));
        // The folder that was shown became a link
        assert!(add(&rig.around, &other, |_| { fs::rename(&other, rig.around.home.join("moved")).unwrap(); symlink(&rig.work, &other).unwrap(); true }).unwrap_err().contains(changed));
        // It went, or others may write to it now
        let gone = made(rig.work.join("gone"));
        assert!(add(&rig.around, &gone, |_| { fs::remove_dir(&gone).unwrap(); true }).is_err());
        assert!(add(&rig.around, &rig.work, |_| { fs::set_permissions(&rig.work, fs::Permissions::from_mode(0o777)).unwrap(); true }).unwrap_err().contains("others can write"));
        fs::set_permissions(&rig.work, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!file.exists());
        // The file came, changed or went meanwhile
        assert!(add(&rig.around, &rig.work, |_| { fs::write(&file, b"{}").unwrap(); true }).unwrap_err().contains(CHANGED));
        assert!(add(&rig.around, &rig.work, |_| { fs::write(&file, br#"{"allowedMcpServers":["other"]}"#).unwrap(); true }).unwrap_err().contains(CHANGED));
        assert_eq!(fs::read(&file).unwrap(), br#"{"allowedMcpServers":["other"]}"#);
        assert!(add(&rig.around, &rig.work, |_| { fs::remove_file(&file).unwrap(); true }).unwrap_err().contains(CHANGED));
        assert!(!file.exists());
    }

    #[test]
    fn a_file_a_launch_would_refuse_stops_before_the_question() {
        let rig = rig();
        let file = rig.around.config.join(CONFIG);
        for (bad, why) in [
            (&br#"{"roots":["#[..], auto_mode::INVALID),
            (br#"{"other":1}"#, auto_mode::INVALID),
            (br#"{"roots":1}"#, auto_mode::INVALID),
            (br#"{"allowedMcpServers":["mcr"]}"#, auto_mode::INVALID_SERVER),
            (br#"{"roots":["here"]}"#, auto_mode::RELATIVE_ROOT),
        ] {
            fs::write(&file, bad).unwrap();
            assert_eq!(add(&rig.around, &rig.work, |_| panic!("asked")).unwrap_err(), why);
            assert_eq!(fs::read(&file).unwrap(), bad);
        }
        fs::remove_file(&file).unwrap();
        symlink(rig.dir.path().join("elsewhere"), &file).unwrap();
        assert_eq!(add(&rig.around, &rig.work, |_| panic!("asked")).unwrap_err(), auto_mode::CANNOT_READ);
    }

    /// Each grant is named (condition 9 of the review)
    #[test]
    fn the_question_names_every_grant() {
        let text = question("/w", None, &["atlassian".into(), "grafana".into()], &["api.github.com".into()]);
        for part in [
            "/w\n\n", "api.github.com without a network prompt", "not counted", "every project, clone and worktree", "now and later", "with or without a profile", "agents start", "restart, resume and fork", "set to manual",
            "classifier", "kubectl", "settings, hooks and MCP servers", "trust stays after you remove", "atlassian, grafana", "Codex\u{2019}s own reviewer",
            "Unix sockets in /private/tmp/agent-mcr-sockets", "listen on every address", "stays open if the firewall goes off", "shared build caches", "Later builds outside a sandbox",
        ] {
            assert!(text.contains(part), "{part}");
        }
        assert!(question("/w", Some(0), &[], &[]).contains("No Git repository") && question("/w", Some(1), &[], &[]).contains("1 Git repository is"));
        assert!(question("/w", Some(7), &[], &[]).contains("7 Git repositories"));
    }

    #[test]
    fn the_repositories_are_counted_within_the_time() {
        let rig = rig();
        made(rig.work.join("a/.git"));
        made(rig.work.join("b/c/.git"));
        made(rig.work.join("wt"));
        fs::write(rig.work.join("wt/.git"), b"gitdir: x").unwrap();
        symlink(rig.work.join("a"), rig.work.join("again")).unwrap();
        assert_eq!(repositories(&rig.work, Duration::from_secs(20)), Some(3));
        assert_eq!(counted(rig.work.clone(), Instant::now()), None);
    }

    #[test]
    fn the_login_shells_variables_are_read_whole_or_not_at_all() {
        let ran = std::process::Command::new("/bin/sh").args(["-c", &format!("echo noise; {}", vars_script("n1"))]).env("CLAUDE_CONFIG_DIR", "/a b/c").env_remove("CODEX_HOME").output().unwrap();
        let out = String::from_utf8(ran.stdout).unwrap();
        let vars = vars_said(&out, "n1").unwrap();
        assert_eq!(vars, ["/a b/c", ""]);
        assert_eq!(agent_homes(vars.into_iter()).unwrap(), [PathBuf::from("/a b/c")]);
        assert_eq!(vars_said(&out, "n2"), None);
        assert_eq!(vars_said(&out[..out.len() - 2], "n1"), None);
        assert!(agent_homes(["rel/ative".to_string()].into_iter()).is_err());
    }
}
