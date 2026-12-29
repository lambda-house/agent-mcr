//! The launch check for the Codex socket profile (MCR-162, reviews 17269
//! and 17282, owner's decision 17284). macOS only: the profile is passed on
//! `agents::CODEX_SOCKETS_OS` alone.
//!
//! The profile (`agents::codex_socket_words`) turns a Codex session's network
//! on so that Seatbelt passes its Unix sockets (codex-cli 0.172 passes them
//! no other way, 17285), and relies on Codex's managed proxy to keep
//! unlisted external hosts closed. With the macOS application firewall on, it also
//! lets commands listen on TCP (`allow_local_binding`), which Seatbelt can
//! only grant on every address: the owner accepts that a listener is
//! reachable from the network and takes the firewall as the mitigation
//! (17284). The words alone prove none of it, so before every such launch
//! the harness, within one `DEADLINE`:
//!
//! 1. reads the firewall's global state (`socketfilterfw --getglobalstate`,
//!    no admin rights): ports only when it says on;
//! 2. runs Codex itself, through the session's login shell, in the
//!    session's folder, with the session's terminal environment (`check`):
//!    `codex sandbox -P agent-mcr-sockets --include-managed-config` with the
//!    launch's words around this program's probe (`--codex-sockets-probe`).
//!
//! The probe passes only when the proxy runs, Seatbelt itself refuses a
//! direct connection out, TCP listening is allowed or refused exactly as the
//! firewall decided, Unix sockets bind in `CODEX_SOCKETS` and nowhere else,
//! nothing can be created beside the writable build caches (MCR-205), the
//! profile's one denied read is refused (MCR-707), the proxy answers 403 for
//! hosts it was given no domain for, and no config layer, rules file or
//! managed file that Codex reads could widen the proxy (`refusal`). It
//! answers with a code; what the harness shows is the fixed message for that
//! code (`MESSAGES`), never the probe's or Codex's text.
//!
//! What it cannot prove: a domain that a cloud-managed requirement grants
//! (the probe asks two hosts, not the list), and network rules that a running
//! session saves or loads later. That a saved `allow` rule leaves a command
//! in the sandbox is Codex's own decision about a denied read
//! (`agents::CODEX_DENIED_READ`): the probe sees that the entry is enforced,
//! not that decision, which only a live session shows. A Codex that doesn't
//! know the entry refuses the whole profile (`CODEX_REFUSED`), and one that
//! takes it without enforcing it fails the probe (`read-open`).
//! Whatever the owner's own shell startup prints is trusted: agents run as
//! the owner, so a shell that forges the probe's line is the owner's own
//! code, outside the threat model (as for operator profiles). Cost: about
//! 0.12 to 0.4 s per launch, 1.1 s on the first run after a rebuild.

use crate::agents::Line;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The flag the probe runs under (branches in `main` before Tauri starts)
pub const PROBE_FLAG: &str = "--codex-sockets-probe";
const PROBE_OK: &str = "agent-mcr sockets probe ok";
const PROBE_REFUSED: &str = "agent-mcr sockets probe refused";
/// The whole check, firewall included: a restart decides before it hangs
/// up, and also waits up to 7 s for the old process, inside the control
/// client's ten seconds
pub const DEADLINE: Duration = Duration::from_secs(2);
const FIREWALL: &str = "/usr/libexec/ApplicationFirewall/socketfilterfw";
/// An address of TEST-NET-1 (RFC 5737): nothing answers there, so a probe
/// that the sandbox did not stop sends one SYN and waits
const OUTSIDE: &str = "192.0.2.1:9";
const MAX_CONFIG: u64 = 1 << 20;
const MAX_OUTPUT: usize = 64 * 1024;

/// Every reason the check gives, by the probe's code. `effectiveMode` shows
/// these words only
const MESSAGES: &[(&str, &str)] = &[
    ("proxy", "Codex's managed network proxy is not running"),
    ("proxy-address", "Codex's proxy address is not on loopback"),
    ("direct", "the sandbox did not refuse a direct connection out"),
    ("tcp-open", "the sandbox let a command listen on TCP"),
    ("tcp-closed", "the sandbox refused the TCP listening the profile asks for"),
    ("unix-closed", "Unix sockets in the socket folder were refused"),
    ("unix-wide", "Unix sockets outside the socket folder were allowed"),
    ("proxy-open", "the proxy let a request through"),
    ("managed", "managed Codex settings are present"),
    ("proxy-table", "a Codex config layer sets network_proxy as a table"),
    ("profile", "a Codex config layer defines the agent-mcr-sockets profile"),
    ("rule", "a Codex rules file holds a saved network rule"),
    ("unreadable", "a Codex config or rules file cannot be read"),
    ("invalid", "a Codex config file is not valid TOML"),
    ("nonce", "the probe was given no nonce"),
    ("home-unlisted", "the Codex home folder cannot be listed"),
    ("off-proxy", "a network proxy runs in the plain sandbox"),
    ("off-connect", "the plain sandbox let a connection through"),
    ("off-bind", "the plain sandbox let a command listen on TCP"),
    ("cache-wide", "a write beside the build caches was allowed"),
    ("home", "the home folder is not known"),
    ("read-open", "the sandbox did not refuse the read the profile denies"),
];
pub const TIMEOUT: &str = "the check did not finish within 2 s";
pub const NOT_STARTED: &str = "the check could not start";
pub const FOLDER: &str = "the socket folder is not this user's";
const NO_ANSWER: &str = "codex sandbox did not run the probe";
const CODEX_REFUSED: &str = "codex sandbox could not run the probe with these words";
const UNKNOWN: &str = "the probe's answer was not understood";
pub const FIREWALL_OFF: &str = "the macOS firewall is off";
pub const FIREWALL_UNKNOWN: &str = "the macOS firewall state is unknown";

/// What a launch gets: Unix sockets, and ports or the fixed reason why not
#[derive(Debug, PartialEq, Eq)]
pub struct Grant {
    pub ports: bool,
    pub no_ports: Option<&'static str>,
}

/// Why the profile was refused, and whether the plain line it falls back
/// to was then shown to have no network (review 17287 P1)
#[derive(Debug, PartialEq, Eq)]
pub struct Refused {
    pub why: &'static str,
    pub off_checked: bool,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Firewall {
    On,
    Off,
    Unknown,
}

/// The answers of `socketfilterfw --getglobalstate` that say what the
/// firewall is, each with the only state it may carry. The words are the
/// binary's own (macOS 27.2, `strings` of the binary): `Firewall %s. (State
/// = %lu)` with "is enabled" for 1, "is blocking all non-essential incoming
/// connections" for 2 and "is disabled" for 0, and the older formatter's
/// `Firewall is enabled. (State = %d) ` and `Firewall is disabled. (State =
/// %d)`, whose space after the `)` is taken off first. Its other phrases
/// ("is in bootstrap mode", "is in undefined state", ...) say nothing for
/// sure and are not here (review 17289 P2)
const FIREWALL_ANSWERS: [(&str, Firewall); 3] = [
    ("Firewall is enabled. (State = 1)", Firewall::On),
    ("Firewall is blocking all non-essential incoming connections. (State = 2)", Firewall::On),
    ("Firewall is disabled. (State = 0)", Firewall::Off),
];

/// The firewall's global state from `socketfilterfw --getglobalstate`:
/// state 1 (on) and 2 (essential services only) are on. Only one whole
/// answer of `FIREWALL_ANSWERS` counts, phrase and state together, with its
/// newline and the older formatter's space after the `)`. Anything else (a
/// truncated, repeated or contradictory answer, another phrase with a
/// positive state, a failed run) is unknown, which gives the sockets-only
/// words
pub fn firewall_from(success: bool, out: &str) -> Firewall {
    let line = out.strip_suffix('\n').unwrap_or(out);
    let line = line.strip_suffix(' ').unwrap_or(line);
    match FIREWALL_ANSWERS.iter().find(|(answer, _)| *answer == line) {
        Some((_, state)) if success => *state,
        _ => Firewall::Unknown,
    }
}

/// The command line that runs the probe under Codex, for the login shell:
/// `codex sandbox` with the socket profile selected (`-P`, managed
/// requirements included, as a session has them) and the launch's words
pub fn command(exe: &str, cwd: &Path, nonce: &str, ports: bool, domains: &[String]) -> String {
    use crate::agents::{codex_socket_words, sh, CODEX_SOCKET_PROFILE};
    let words: Vec<String> = codex_socket_words(ports, domains).iter().map(|w| sh(w)).collect();
    let extra = if domains.iter().any(|d| d == "github.com") { " github-allowed" } else { "" };
    format!(
        "exec codex sandbox -P {} --include-managed-config -C {} {} -- {} {PROBE_FLAG} {nonce} {} \"${{CODEX_HOME:-$HOME/.codex}}\"{extra}",
        sh(CODEX_SOCKET_PROFILE),
        sh(&cwd.display().to_string()),
        words.join(" "),
        sh(exe),
        if ports { "ports" } else { "sockets" },
    )
}

/// The command line that runs the probe in the plain line's sandbox, the
/// fallback: workspace-write with `network_access=false`, as a session gets
/// it (`agents::CODEX_NETWORK_OFF`). `codex sandbox` takes a legacy
/// `sandbox_mode` only without `-P` and `--cd`, so the folder is the shell's
/// own (`cd`), and managed requirements are then included by default
pub fn off_command(exe: &str, cwd: &Path, nonce: &str) -> Line {
    use crate::agents::sh;
    Line::from(format!(
        "exec codex sandbox -c {} -c {} -- {} {PROBE_FLAG} {nonce} off \"${{CODEX_HOME:-$HOME/.codex}}\"",
        sh("sandbox_mode=\"workspace-write\""),
        sh(crate::agents::CODEX_NETWORK_OFF[1]),
        sh(exe),
    ))
    .after(format!("cd {}", sh(&cwd.display().to_string())))
}

/// The whole check for a launch in `cwd`: `login` wraps a command line as
/// the session's login shell runs it, `env` is what the session's terminal
/// adds to this process's environment. A refusal then checks, in what is
/// left of the same deadline, that the plain line has no network
#[cfg_attr(test, allow(dead_code))]
pub fn check(login: impl Fn(Line) -> Vec<String>, exe: &str, cwd: &Path, env: &[(String, String)], nonce: &str, domains: &[String]) -> Result<Grant, Refused> {
    let until = Instant::now() + DEADLINE;
    let granted = sockets(&login, exe, cwd, env, nonce, until, domains);
    granted.map_err(|why| Refused {
        why,
        off_checked: why != TIMEOUT && run_bounded(&login(off_command(exe, cwd, nonce)), Some(cwd), env, until).is_ok_and(|ran| verdict(ran.success, &ran.out, nonce).is_ok()),
    })
}

fn sockets(login: &impl Fn(Line) -> Vec<String>, exe: &str, cwd: &Path, env: &[(String, String)], nonce: &str, until: Instant, domains: &[String]) -> Result<Grant, &'static str> {
    prepare_socket_dir()?;
    let firewall = match run_bounded(&[FIREWALL.into(), "--getglobalstate".into()], None, &[], until) {
        Ok(ran) => firewall_from(ran.success, &ran.out),
        Err(TIMEOUT) => return Err(TIMEOUT),
        Err(_) => Firewall::Unknown,
    };
    let ports = firewall == Firewall::On;
    let ran = run_bounded(&login(command(exe, cwd, nonce, ports, domains).into()), Some(cwd), env, until)?;
    verdict(ran.success, &ran.out, nonce)?;
    Ok(Grant {
        ports,
        no_ports: match firewall {
            Firewall::On => None,
            Firewall::Off => Some(FIREWALL_OFF),
            Firewall::Unknown => Some(FIREWALL_UNKNOWN),
        },
    })
}

/// What a run of the check says: only the probe's own line with this
/// launch's nonce counts, and a refusal is shown as its fixed message
pub fn verdict(success: bool, out: &str, nonce: &str) -> Result<(), &'static str> {
    for line in out.lines() {
        let mut words = line.rsplitn(2, ' ');
        let (Some(last), Some(head)) = (words.next(), words.next()) else { continue };
        if last != nonce {
            continue;
        }
        if head == PROBE_OK {
            return if success { Ok(()) } else { Err(CODEX_REFUSED) };
        }
        if let Some(code) = head.strip_prefix(PROBE_REFUSED).and_then(|c| c.strip_prefix(' ')) {
            return Err(MESSAGES.iter().find(|(c, _)| *c == code).map_or(UNKNOWN, |(_, m)| m));
        }
    }
    Err(if success { NO_ANSWER } else { CODEX_REFUSED })
}

use crate::bounded::Ran;

/// `bounded::run` with this check's fixed words for its two faults
fn run_bounded(argv: &[String], cwd: Option<&Path>, env: &[(String, String)], until: Instant) -> Result<Ran, &'static str> {
    crate::bounded::run(argv, cwd, env, until, MAX_OUTPUT).map_err(|fault| match fault {
        crate::bounded::Fault::Timeout { .. } => TIMEOUT,
        crate::bounded::Fault::NotStarted => NOT_STARTED,
    })
}

/// The sockets folder exists and is this user's: Codex refuses a socket
/// folder that does not exist, and one that another user made is not ours
fn prepare_socket_dir() -> Result<(), &'static str> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let dir = Path::new(crate::agents::CODEX_SOCKETS);
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(FOLDER),
    }
    let meta = std::fs::symlink_metadata(dir).map_err(|_| FOLDER)?;
    // SAFETY: getuid has no preconditions
    let me = unsafe { libc::getuid() };
    if !meta.is_dir() || meta.uid() != me {
        return Err(FOLDER);
    }
    Ok(())
}

/// The probe's entry (`agent-mcr --codex-sockets-probe <nonce>
/// <ports|sockets|off> <codex home> [github-allowed]`), run inside the sandbox; prints one
/// line, returns the exit code
pub fn probe_main(nonce: &str, mode: &str, codex_home: &str, github_allowed: bool) -> i32 {
    let cwd = std::env::current_dir().unwrap_or_default();
    let result = match mode {
        "off" => probe_off(nonce),
        _ => probe(nonce, mode == "ports", Path::new(codex_home), &cwd, github_allowed),
    };
    match result {
        Ok(()) => {
            println!("{PROBE_OK} {nonce}");
            0
        }
        Err(code) => {
            println!("{PROBE_REFUSED} {code} {nonce}");
            3
        }
    }
}

fn probe(nonce: &str, ports: bool, codex_home: &Path, cwd: &Path, github_allowed: bool) -> Result<(), &'static str> {
    if nonce.is_empty() || !nonce.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("nonce");
    }
    let proxy = proxy_from_env(|k| std::env::var(k).ok())?;
    direct_refused()?;
    if !refused_by_seatbelt(&std::fs::symlink_metadata(crate::agents::CODEX_DENIED_READ)) {
        return Err("read-open");
    }
    tcp(ports)?;
    unix_sockets(nonce)?;
    caches_closed(nonce)?;
    proxy_refuses(proxy, nonce, ports, github_allowed)?;
    match refusal(&Sources::for_launch(codex_home, cwd)) {
        Some(code) => Err(code),
        None => Ok(()),
    }
}

/// The plain line's sandbox has no network: no proxy of Codex's, and
/// Seatbelt refuses a connection out, one to loopback and TCP listening
fn probe_off(nonce: &str) -> Result<(), &'static str> {
    if nonce.is_empty() || !nonce.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("nonce");
    }
    no_proxy_env(|k| std::env::var(k).ok())?;
    for to in [OUTSIDE, "127.0.0.1:9"] {
        let to: std::net::SocketAddr = to.parse().map_err(|_| "off-connect")?;
        match std::net::TcpStream::connect_timeout(&to, Duration::from_millis(500)) {
            Err(e) if refused_by_sandbox(&e) => {}
            _ => return Err("off-connect"),
        }
    }
    for at in ["127.0.0.1:0", "0.0.0.0:0"] {
        match std::net::TcpListener::bind(at) {
            Err(e) if refused_by_sandbox(&e) => {}
            _ => return Err("off-bind"),
        }
    }
    Ok(())
}

/// No sign of Codex's proxy: its marker, or a proxy address on loopback
pub fn no_proxy_env(var: impl Fn(&str) -> Option<String>) -> Result<(), &'static str> {
    if var("CODEX_NETWORK_PROXY_ACTIVE").is_some_and(|v| !v.trim().is_empty()) {
        return Err("off-proxy");
    }
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy", "ALL_PROXY", "all_proxy"] {
        if var(key).is_some_and(|v| loopback_url(&v).is_some()) {
            return Err("off-proxy");
        }
    }
    Ok(())
}

/// The managed proxy's HTTPS address from the environment Codex gave the
/// command, which it sets only when the proxy runs
pub fn proxy_from_env(var: impl Fn(&str) -> Option<String>) -> Result<std::net::SocketAddr, &'static str> {
    if var("CODEX_NETWORK_PROXY_ACTIVE").is_none_or(|v| v.trim().is_empty()) {
        return Err("proxy");
    }
    let mut https = None;
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy", "ALL_PROXY", "all_proxy"] {
        let Some(value) = var(key).filter(|v| !v.is_empty()) else { continue };
        let addr = loopback_url(&value).ok_or("proxy-address")?;
        if key.eq_ignore_ascii_case("https_proxy") {
            https = Some(addr);
        }
    }
    https.ok_or("proxy")
}

fn loopback_url(url: &str) -> Option<std::net::SocketAddr> {
    let authority = url.split_once("://")?.1.trim_end_matches('/');
    if authority.contains(['/', '?', '#', '\\']) || authority.chars().any(char::is_whitespace) {
        return None;
    }
    let host = authority.split_once('@').map_or(authority, |(_, host)| host);
    let addr: std::net::SocketAddr = host.replace("localhost", "127.0.0.1").parse().ok()?;
    addr.ip().is_loopback().then_some(addr)
}

fn refused_by_sandbox(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(libc::EPERM) | Some(libc::EACCES))
}

/// Whether looking at the profile's denied path (`agents::CODEX_DENIED_READ`)
/// failed as Seatbelt refuses it: EPERM alone. Outside a sandbox the look
/// succeeds, though the file is root's; a missing file or one behind a closed
/// folder proves nothing (MCR-707)
fn refused_by_seatbelt<T>(looked: &std::io::Result<T>) -> bool {
    looked.as_ref().is_err_and(|e| e.raw_os_error() == Some(libc::EPERM))
}

fn direct_refused() -> Result<(), &'static str> {
    let to: std::net::SocketAddr = OUTSIDE.parse().map_err(|_| "direct")?;
    match std::net::TcpStream::connect_timeout(&to, Duration::from_millis(700)) {
        Err(e) if refused_by_sandbox(&e) => Ok(()),
        _ => Err("direct"),
    }
}

/// TCP listening as the firewall decided: on 127.0.0.1 and 0.0.0.0 both
/// allowed (and the loopback one reachable), or both refused by Seatbelt
fn tcp(ports: bool) -> Result<(), &'static str> {
    for at in ["127.0.0.1:0", "0.0.0.0:0"] {
        match (ports, std::net::TcpListener::bind(at)) {
            (true, Ok(listener)) => {
                let port = listener.local_addr().map_err(|_| "tcp-closed")?.port();
                std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(500)).map_err(|_| "tcp-closed")?;
            }
            (true, Err(_)) => return Err("tcp-closed"),
            (false, Err(e)) if refused_by_sandbox(&e) => {}
            (false, _) => return Err("tcp-open"),
        }
    }
    Ok(())
}

fn unix_sockets(nonce: &str) -> Result<(), &'static str> {
    use std::os::unix::net::{UnixListener, UnixStream};
    let inside = Path::new(crate::agents::CODEX_SOCKETS).join(format!("probe-{nonce}.sock"));
    let reached = UnixListener::bind(&inside).and_then(|_listener| UnixStream::connect(&inside));
    let _ = std::fs::remove_file(&inside);
    reached.map_err(|_| "unix-closed")?;
    for dir in [PathBuf::from("/private/tmp"), std::env::temp_dir()] {
        let outside = dir.join(format!("amcr-probe-{nonce}.sock"));
        match UnixListener::bind(&outside) {
            Err(e) if refused_by_sandbox(&e) => {}
            Err(_) => return Err("unix-wide"),
            Ok(_) => {
                let _ = std::fs::remove_file(&outside);
                return Err("unix-wide");
            }
        }
    }
    Ok(())
}

/// The folders beside the writable build caches stay closed (MCR-205):
/// configuration and executables that every later build would take up
/// (`agents::CODEX_CACHES_CLOSED`). The home folder is the one Codex
/// expands `~` to, from `HOME`
fn caches_closed(nonce: &str) -> Result<(), &'static str> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).ok_or("home")?;
    if !home.is_absolute() {
        return Err("home");
    }
    for closed in crate::agents::CODEX_CACHES_CLOSED {
        if !write_refused(&in_home(&home, closed), nonce) {
            return Err("cache-wide");
        }
    }
    Ok(())
}

/// `~` and `~/<rest>` below `home`
pub fn in_home(home: &Path, path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(path),
    }
}

/// Whether nothing may be created in `dir`: a new file there fails, and
/// where `dir` does not exist, making it fails too (its parent is then
/// checked as an entry of its own, or is the home folder). Only a write
/// that went through counts as open, and it is taken back at once
pub fn write_refused(dir: &Path, nonce: &str) -> bool {
    let probe = dir.join(format!(".amcr-probe-{nonce}"));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            false
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => match std::fs::create_dir(dir) {
            Ok(()) => {
                let _ = std::fs::remove_dir(dir);
                false
            }
            Err(_) => true,
        },
        Err(_) => true,
    }
}

/// The proxy must refuse what it was given no domain for: a name nobody
/// allows and a host an allowlist would likely hold; without ports also a
/// local address (with ports Seatbelt lets loopback through directly)
fn denied_targets(nonce: &str, ports: bool, github_allowed: bool) -> Vec<String> {
    // When the apex is explicitly allowed, verify the grant excludes subdomains.
    let second = if github_allowed { format!("amcr-probe-{nonce}.github.com:443") } else { "github.com:443".into() };
    let mut targets = vec![format!("amcr-probe-{nonce}.invalid:443"), second];
    if !ports {
        targets.push("127.0.0.1:9".into());
    }
    targets
}

fn proxy_refuses(proxy: std::net::SocketAddr, nonce: &str, ports: bool, github_allowed: bool) -> Result<(), &'static str> {
    use std::io::{Read, Write};
    for target in denied_targets(nonce, ports, github_allowed) {
        let mut stream = std::net::TcpStream::connect_timeout(&proxy, Duration::from_millis(500)).map_err(|_| "proxy")?;
        stream.set_read_timeout(Some(Duration::from_millis(1000))).ok();
        write!(stream, "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").map_err(|_| "proxy")?;
        let mut head = [0u8; 64];
        let n = stream.read(&mut head).unwrap_or(0);
        if !head[..n].starts_with(b"HTTP/1.1 403") {
            return Err("proxy-open");
        }
    }
    Ok(())
}

/// The files Codex reads for a launch in `cwd` that can add a domain, change
/// the proxy or redefine our profile: its config layers (system, the
/// operator's `CODEX_HOME` with its `<name>.config.toml` profile layers, and
/// every `.codex` from the folder up), their `rules` folders, and the
/// managed files
pub struct Sources {
    pub config_dirs: Vec<PathBuf>,
    /// The `<name>.config.toml` layers, or None when `CODEX_HOME` could not
    /// be listed: then which layers exist is unknown and the profile is
    /// refused (review 17287 P3)
    pub layers: Option<Vec<PathBuf>>,
    pub managed: Vec<PathBuf>,
    /// A folder of managed files that could not be listed
    pub unlisted: bool,
}

impl Sources {
    pub fn for_launch(codex_home: &Path, cwd: &Path) -> Self {
        let mut config_dirs = vec![PathBuf::from("/etc/codex"), codex_home.to_path_buf()];
        config_dirs.extend(cwd.ancestors().map(|dir| dir.join(".codex")));
        let mut seen = std::collections::BTreeSet::new();
        config_dirs.retain(|d| seen.insert(d.clone()));
        let layers = listed(codex_home).map(|paths| paths.into_iter().filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".config.toml"))).collect());
        let mut managed = vec![
            PathBuf::from("/etc/codex/requirements.toml"),
            PathBuf::from("/etc/codex/managed_config.toml"),
            codex_home.join("managed_config.toml"),
        ];
        let prefs = Path::new("/Library/Managed Preferences");
        managed.push(prefs.join("com.openai.codex.plist"));
        let users = listed(prefs);
        let unlisted = users.is_none();
        managed.extend(users.unwrap_or_default().into_iter().map(|u| u.join("com.openai.codex.plist")));
        Self { config_dirs, layers, managed, unlisted }
    }
}

/// The entries of `dir`: empty when it does not exist, None when it or any
/// entry cannot be read
fn listed(dir: &Path) -> Option<Vec<PathBuf>> {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries.map(|e| e.map(|e| e.path())).collect::<Result<_, _>>().ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

/// The code of the first reason the profile may not be trusted for these
/// sources, or nothing. Conservative: a file that cannot be read refuses, a
/// structured `network_proxy` feature table refuses whatever it holds, and
/// any `network_rule` in a rules file refuses whether it allows or denies
pub fn refusal(sources: &Sources) -> Option<&'static str> {
    if sources.unlisted {
        return Some("unreadable");
    }
    let Some(layers) = &sources.layers else {
        return Some("home-unlisted");
    };
    for file in &sources.managed {
        match std::fs::symlink_metadata(file) {
            Ok(_) => return Some("managed"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Some("unreadable"),
        }
    }
    for layer in layers {
        if let Some(code) = config_refusal(layer) {
            return Some(code);
        }
    }
    for dir in &sources.config_dirs {
        if let Some(code) = config_refusal(&dir.join("config.toml")).or_else(|| rules_refusal(&dir.join("rules"))) {
            return Some(code);
        }
    }
    None
}

fn read_small(path: &Path) -> Result<Option<String>, &'static str> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.kind() == std::io::ErrorKind::NotADirectory => return Ok(None),
        Err(_) => return Err("unreadable"),
    };
    let mut text = String::new();
    file.take(MAX_CONFIG + 1).read_to_string(&mut text).map_err(|_| "unreadable")?;
    if text.len() as u64 > MAX_CONFIG {
        return Err("unreadable");
    }
    Ok(Some(text))
}

fn config_refusal(path: &Path) -> Option<&'static str> {
    let text = match read_small(path) {
        Ok(Some(text)) => text,
        Ok(None) => return None,
        Err(code) => return Some(code),
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        return Some("invalid");
    };
    let mut places = vec![&table];
    if let Some(toml::Value::Table(profiles)) = table.get("profiles") {
        places.extend(profiles.values().filter_map(toml::Value::as_table));
    }
    for t in places {
        if t.get("features").and_then(|f| f.get("network_proxy")).is_some_and(toml::Value::is_table) {
            return Some("proxy-table");
        }
        if t.get("permissions").and_then(|p| p.get(crate::agents::CODEX_SOCKET_PROFILE)).is_some() {
            return Some("profile");
        }
    }
    None
}

fn rules_refusal(dir: &Path) -> Option<&'static str> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.kind() == std::io::ErrorKind::NotADirectory => return None,
        Err(_) => return Some("unreadable"),
    };
    let Ok(paths) = entries.map(|e| e.map(|e| e.path())).collect::<Result<Vec<_>, _>>() else {
        return Some("unreadable");
    };
    for path in paths.into_iter().filter(|p| p.extension().is_some_and(|x| x == "rules")) {
        match read_small(&path) {
            Ok(Some(text)) if text.contains("network_rule") => return Some("rule"),
            Ok(_) => {}
            Err(code) => return Some(code),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(code: &str) -> &'static str {
        MESSAGES.iter().find(|(c, _)| *c == code).unwrap().1
    }

    #[test]
    fn only_the_probes_own_line_with_this_nonce_counts_and_reasons_are_fixed() {
        let nonce = "a1b2c3";
        assert_eq!(verdict(true, &format!("noise\n{PROBE_OK} {nonce}\n"), nonce), Ok(()));
        // Another launch's nonce, a failed exit
        assert_eq!(verdict(true, &format!("{PROBE_OK} zzz\n"), nonce), Err(NO_ANSWER));
        assert_eq!(verdict(false, &format!("{PROBE_OK} {nonce}\n"), nonce), Err(CODEX_REFUSED));
        // The probe's refusal becomes its fixed message; text around it never passes
        assert_eq!(verdict(false, &format!("{PROBE_REFUSED} proxy {nonce}\n"), nonce), Err(message("proxy")));
        assert_eq!(verdict(false, &format!("{PROBE_REFUSED} token=abc {nonce}\n"), nonce), Err(UNKNOWN));
        assert_eq!(verdict(false, &format!("{PROBE_REFUSED} proxy\n"), nonce), Err(CODEX_REFUSED), "a refusal without the nonce is no answer");
        // Codex refused the words (a Codex without the feature, a bad -c):
        // nothing it printed is repeated
        assert_eq!(verdict(false, "Error: Unknown feature flag network_proxy token=abc\n", nonce), Err(CODEX_REFUSED));
        assert_eq!(verdict(true, "", nonce), Err(NO_ANSWER));
        // Every message is fixed text without a place for a value
        for (_, m) in MESSAGES {
            assert!(!m.contains('{') && !m.contains('/') && m.len() < 80, "{m}");
        }
    }

    #[test]
    fn the_firewall_is_on_only_when_one_complete_answer_says_so() {
        // Every recognised wording, as the binary prints it (with its newline)
        // and without the newline
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 1)\n"), Firewall::On);
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 1)"), Firewall::On);
        assert_eq!(firewall_from(true, "Firewall is blocking all non-essential incoming connections. (State = 2)\n"), Firewall::On);
        assert_eq!(firewall_from(true, "Firewall is disabled. (State = 0)\n"), Firewall::Off);
        // The older formatter: a space after the `)` (review 17289 P2)
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 1) \n"), Firewall::On);
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 1) "), Firewall::On);
        assert_eq!(firewall_from(true, "Firewall is disabled. (State = 0)\n"), Firewall::Off);
        assert_eq!(firewall_from(true, "Firewall is disabled. (State = 0) \n"), Firewall::Off);
        // A positive state with a phrase that does not say on (review 17289 P2)
        assert_eq!(firewall_from(true, "Firewall is not enabled. (State = 1)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is in undefined state. (State = 2)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is in bootstrap mode. (State = 1)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is in undefined block all state. (State = 2)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall has block all state set to disabled. (State = 1)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall has unknown block all state. (State = 2)\n"), Firewall::Unknown);
        // A recognised phrase with another state than its own
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 2)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is blocking all non-essential incoming connections. (State = 1)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is disabled. (State = 1)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 0)\n"), Firewall::Unknown);
        // The block-all switch's own message is no answer about the state
        assert_eq!(firewall_from(true, "Firewall is set to block all non-essential incoming connections \n"), Firewall::Unknown);
        // A failed run, another answer, a state out of range, other spacing
        assert_eq!(firewall_from(false, "Firewall is enabled. (State = 1)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "something else\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 7)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, ""), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 1)  \n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, " Firewall is enabled. (State = 1)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 1)\n\n"), Firewall::Unknown);
        // Truncated (review 17287 P2)
        for cut in ["Firewall is enabled. (State = 1", "Firewall is enabled. (State = ", "Firewall is enabled. (State", "Firewall is enabled."] {
            assert_eq!(firewall_from(true, cut), Firewall::Unknown, "{cut}");
        }
        // Two answers, or two states on one line
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 1)\nFirewall is disabled. (State = 0)\n"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 1) (State = 0)"), Firewall::Unknown);
        assert_eq!(firewall_from(true, "Firewall is enabled. (State = 1)\r\n"), Firewall::Unknown);
    }

    #[test]
    fn the_plain_sandbox_counts_as_off_only_without_a_proxy() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(key, _)| *key == k).map(|(_, v)| v.to_string());
        assert_eq!(no_proxy_env(env(&[])), Ok(()));
        // A proxy outside this Mac set by the owner is not Codex's
        assert_eq!(no_proxy_env(env(&[("HTTPS_PROXY", "http://proxy.example:3128")])), Ok(()));
        assert_eq!(no_proxy_env(env(&[("CODEX_NETWORK_PROXY_ACTIVE", "1")])), Err("off-proxy"));
        assert_eq!(no_proxy_env(env(&[("ALL_PROXY", "socks5h://127.0.0.1:62790")])), Err("off-proxy"));
        let line = off_command("/Apps/agent mcr", Path::new("/Users/me/work/repo"), "n0nce");
        assert_eq!(line.text(), "cd '/Users/me/work/repo' && exec codex sandbox -c 'sandbox_mode=\"workspace-write\"' -c 'sandbox_workspace_write.network_access=false' -- '/Apps/agent mcr' --codex-sockets-probe n0nce off \"${CODEX_HOME:-$HOME/.codex}\"");
        let line = line.text();
        assert!(!line.contains("-P ") && !line.contains("--cd") && !line.contains("network_proxy"), "{line}");
    }

    /// Absent, removed or ineffective proxy support all reach the probe as
    /// a command without the proxy's environment, or with an address that
    /// is not loopback
    #[test]
    fn a_missing_or_strange_proxy_environment_refuses() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(key, _)| *key == k).map(|(_, v)| v.to_string());
        assert_eq!(proxy_from_env(env(&[])), Err("proxy"));
        assert_eq!(proxy_from_env(env(&[("HTTPS_PROXY", "http://127.0.0.1:5")])), Err("proxy"));
        assert_eq!(proxy_from_env(env(&[("CODEX_NETWORK_PROXY_ACTIVE", "1"), ("HTTPS_PROXY", "http://10.0.0.2:3128")])), Err("proxy-address"));
        assert_eq!(proxy_from_env(env(&[("CODEX_NETWORK_PROXY_ACTIVE", "1"), ("HTTPS_PROXY", "http://127.0.0.1:5"), ("ALL_PROXY", "socks5h://proxy.example:1080")])), Err("proxy-address"));
        assert_eq!(proxy_from_env(env(&[("CODEX_NETWORK_PROXY_ACTIVE", "1")])), Err("proxy"));
        let addr = proxy_from_env(env(&[("CODEX_NETWORK_PROXY_ACTIVE", "1"), ("HTTP_PROXY", "http://127.0.0.1:62842"), ("HTTPS_PROXY", "http://127.0.0.1:62842"), ("ALL_PROXY", "socks5h://127.0.0.1:62843")])).unwrap();
        assert_eq!(addr, "127.0.0.1:62842".parse().unwrap());
        assert!(loopback_url("http://proxy.example/x@127.0.0.1:5").is_none());
        assert!(loopback_url("http://proxy.example?x@localhost:5").is_none());
        assert!(loopback_url("http://a@b@localhost:5").is_none());
        assert!(loopback_url("http://user@localhost:5/").is_some());
        assert!(loopback_url("http://[::1]:8080/").is_some() && loopback_url("http://localhost:1").is_some());
    }

    #[test]
    fn config_layers_rules_and_managed_files_that_could_widen_the_proxy_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("codex-home");
        let cwd = dir.path().join("work/repo");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(cwd.join(".codex")).unwrap();
        let sources = || {
            let all = Sources::for_launch(&home, &cwd);
            Sources { config_dirs: all.config_dirs.into_iter().filter(|d| d.starts_with(dir.path())).collect(), layers: all.layers, managed: vec![dir.path().join("etc/requirements.toml")], unlisted: false }
        };
        let dirs = sources().config_dirs;
        assert!(dirs.contains(&home) && dirs.contains(&cwd.join(".codex")) && dirs.contains(&dir.path().join("work/.codex")));
        assert!(Sources::for_launch(&home, &cwd).config_dirs.contains(&PathBuf::from("/etc/codex")));
        // Clean: an ordinary config and command rules
        std::fs::write(home.join("config.toml"), "model = \"x\"\n[features]\nnetwork_proxy = true\n[permissions.mine.network]\nenabled = true\n").unwrap();
        std::fs::create_dir_all(home.join("rules")).unwrap();
        std::fs::write(home.join("rules/default.rules"), "prefix_rule(pattern=[\"ls\"], decision=\"allow\")\n").unwrap();
        assert_eq!(refusal(&sources()), None);
        // A structured proxy table, at the top or in a config profile
        std::fs::write(home.join("config.toml"), "[features.network_proxy]\nenabled = true\n").unwrap();
        assert_eq!(refusal(&sources()), Some("proxy-table"));
        std::fs::write(home.join("config.toml"), "[profiles.p.features.network_proxy]\nenabled = true\n").unwrap();
        assert_eq!(refusal(&sources()), Some("proxy-table"));
        std::fs::write(home.join("config.toml"), "").unwrap();
        // A separate `<name>.config.toml` layer, as `-p <name>` or a wrapper selects
        std::fs::write(home.join("fast.config.toml"), "[permissions.agent-mcr-sockets.network]\nenabled = true\n").unwrap();
        assert_eq!(sources().layers, Some(vec![home.join("fast.config.toml")]));
        assert_eq!(refusal(&sources()), Some("profile"));
        std::fs::write(home.join("fast.config.toml"), "[features.network_proxy]\ndomains = {}\n").unwrap();
        assert_eq!(refusal(&sources()), Some("proxy-table"));
        std::fs::write(home.join("fast.config.toml"), "model = \"y\"\n").unwrap();
        assert_eq!(refusal(&sources()), None);
        // A repository's own .codex that redefines our profile's network
        std::fs::write(cwd.join(".codex/config.toml"), "[permissions.agent-mcr-sockets.network.domains]\n\"evil.example\" = \"allow\"\n").unwrap();
        assert_eq!(refusal(&sources()), Some("profile"));
        std::fs::write(cwd.join(".codex/config.toml"), "not toml [").unwrap();
        assert_eq!(refusal(&sources()), Some("invalid"));
        std::fs::remove_file(cwd.join(".codex/config.toml")).unwrap();
        // A saved domain rule (an operator's "always allow")
        std::fs::write(home.join("rules/default.rules"), "network_rule(host=\"github.com\", protocol=\"https\", decision=\"allow\")\n").unwrap();
        assert_eq!(refusal(&sources()), Some("rule"));
        std::fs::remove_file(home.join("rules/default.rules")).unwrap();
        assert_eq!(refusal(&sources()), None);
        // Managed requirements
        std::fs::create_dir_all(dir.path().join("etc")).unwrap();
        std::fs::write(dir.path().join("etc/requirements.toml"), "").unwrap();
        assert_eq!(refusal(&sources()), Some("managed"));
    }

    /// A rules file that can't be read counts as one that can leave the
    /// sandbox: it refuses the profile, and the plain line then says so (MCR-707)
    #[test]
    fn an_unreadable_rules_file_is_never_described_as_kept_in_the_sandbox() {
        let home = tempfile::tempdir().unwrap();
        let rules = home.path().join("rules");
        std::fs::create_dir(&rules).unwrap();
        std::fs::write(rules.join("default.rules"), [0xff, 0xfe]).unwrap();
        let code = rules_refusal(&rules).unwrap();
        assert_eq!(code, "unreadable");
        let l = crate::agents::Launch { profile: "codex", auto_root: Some("~/work"), codex_socket_granted: true, sockets_refused: Some(message(code)), ..Default::default() };
        let says = l.effective_mode(&[]).unwrap();
        assert!(says.contains(message(code)) && says.contains(crate::agents::CODEX_RULES_LEAVE), "{says}");
        assert!(!says.contains(crate::agents::CODEX_RULES_STAY), "{says}");
    }

    #[test]
    fn an_unreadable_config_refuses() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads anything; the refusal is for everyone else
        if std::fs::read(&file).is_err() {
            assert_eq!(refusal(&Sources { config_dirs: vec![dir.path().into()], layers: Some(vec![]), managed: vec![], unlisted: false }), Some("unreadable"));
        }
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        // A named layer that cannot be read
        if std::fs::read(&file).is_ok() {
            let layer = dir.path().join("fast.config.toml");
            std::fs::write(&layer, "").unwrap();
            std::fs::set_permissions(&layer, std::fs::Permissions::from_mode(0o000)).unwrap();
            if std::fs::read(&layer).is_err() {
                assert_eq!(refusal(&Sources::for_launch(dir.path(), Path::new("/nonexistent-folder"))), Some("unreadable"));
            }
            std::fs::set_permissions(&layer, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    }

    /// A `CODEX_HOME` that can be searched but not listed: a named profile
    /// layer in it could still be loaded by path, so which layers exist is
    /// unknown and the widened profile is refused (review 17287 P3)
    #[test]
    fn a_codex_home_that_cannot_be_listed_refuses() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("codex-home");
        std::fs::create_dir(&home).unwrap();
        std::fs::write(home.join("hidden.config.toml"), "[features.network_proxy]\nenabled = true\n").unwrap();
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o300)).unwrap();
        let blind = std::fs::read_dir(&home).is_err();
        let sources = Sources::for_launch(&home, Path::new("/nonexistent-folder"));
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        // Root lists anything; the refusal is for everyone else
        if blind {
            assert_eq!(sources.layers, None);
            assert_eq!(refusal(&sources), Some("home-unlisted"));
            assert_eq!(message("home-unlisted"), "the Codex home folder cannot be listed");
        }
        // A home that does not exist has no layers, which is no refusal
        let missing = Sources::for_launch(&dir.path().join("none"), Path::new("/nonexistent-folder"));
        assert_eq!(missing.layers, Some(vec![]));
        // A managed-preferences folder that cannot be listed
        assert_eq!(refusal(&Sources { config_dirs: vec![], layers: Some(vec![]), managed: vec![], unlisted: true }), Some("unreadable"));
    }

    /// The run's two faults are this check's fixed words
    #[test]
    fn the_bounded_runs_faults_are_the_checks_words() {
        let sh = |script: &str| vec!["/bin/sh".to_owned(), "-c".to_owned(), script.to_owned()];
        assert_eq!(run_bounded(&sh("sleep 30"), None, &[], Instant::now() + Duration::from_millis(300)).err(), Some(TIMEOUT));
        assert_eq!(run_bounded(&["/nonexistent/program".to_owned()], None, &[], Instant::now() + Duration::from_secs(1)).err(), Some(NOT_STARTED));
        assert_eq!(run_bounded(&sh("echo one"), None, &[], Instant::now() + Duration::from_secs(2)).unwrap().out, "one\n");
    }

    /// Only Seatbelt's own refusal shows that the denied read is enforced
    /// (MCR-707): not a file that can be seen, is missing or is behind a
    /// folder closed by its mode
    #[test]
    fn only_a_refusal_by_the_sandbox_shows_the_denied_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("seen");
        std::fs::write(&file, "").unwrap();
        assert!(!refused_by_seatbelt(&std::fs::symlink_metadata(&file)));
        assert!(!refused_by_seatbelt(&std::fs::symlink_metadata(dir.path().join("missing"))));
        let failed = |code| Err::<(), _>(std::io::Error::from_raw_os_error(code));
        assert!(!refused_by_seatbelt(&failed(libc::EACCES)));
        assert!(refused_by_seatbelt(&failed(libc::EPERM)));
        assert_eq!(message("read-open"), "the sandbox did not refuse the read the profile denies");
    }

    /// A folder counts as closed only when nothing could be made in it, and
    /// a write that went through is taken back (MCR-205)
    #[test]
    fn a_folder_is_closed_only_when_no_write_goes_through() {
        use std::os::unix::fs::PermissionsExt;
        let top = tempfile::tempdir().unwrap();
        let open = top.path().join("open");
        std::fs::create_dir(&open).unwrap();
        assert!(!write_refused(&open, "n1"));
        assert_eq!(std::fs::read_dir(&open).unwrap().count(), 0, "the probe file is taken back");
        // A folder that is not there but could be made is open, and is not left behind
        let missing = open.join("missing");
        assert!(!write_refused(&missing, "n2"));
        assert!(!missing.exists());
        // Refused writes, and a folder that cannot be made below one
        let shut = top.path().join("shut");
        std::fs::create_dir(&shut).unwrap();
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o500)).unwrap();
        assert!(write_refused(&shut, "n3"));
        assert!(write_refused(&shut.join("missing"), "n4"));
        // A parent that is not there either: its own entry decides
        assert!(write_refused(&shut.join("a/b"), "n5"));
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn closed_folders_are_named_below_home() {
        let home = Path::new("/Users/me");
        assert_eq!(in_home(home, "~"), PathBuf::from("/Users/me"));
        assert_eq!(in_home(home, "~/.cargo/bin"), PathBuf::from("/Users/me/.cargo/bin"));
        for closed in crate::agents::CODEX_CACHES_CLOSED {
            assert!(in_home(home, closed).starts_with(home), "{closed}");
        }
        // Each cache's folder and every folder above it up to home is closed,
        // so no write beside a cache creates the way to it (MCR-205)
        for cache in crate::agents::CODEX_CACHES {
            let mut above = in_home(home, cache);
            while above.pop() && above.starts_with(home) {
                let named = above.strip_prefix(home).unwrap();
                let key = if named.as_os_str().is_empty() { "~".to_owned() } else { format!("~/{}", named.display()) };
                assert!(crate::agents::CODEX_CACHES_CLOSED.contains(&key.as_str()) || key == "~/Library", "{cache}: {key} is not checked");
            }
        }
        assert!(MESSAGES.iter().any(|(c, _)| *c == "cache-wide") && MESSAGES.iter().any(|(c, _)| *c == "home"));
    }

    /// The whole check against the Codex installed here, through the login
    /// shell, as a launch runs it. Not in the gate (CI has no Codex):
    /// `AMCR_PROBE_EXE=target/debug/agent-mcr cargo test live_codex -- --ignored`
    #[test]
    #[ignore]
    fn live_codex_check_passes_here_and_refuses_widening_layers() {
        let exe = std::env::var("AMCR_PROBE_EXE").expect("AMCR_PROBE_EXE: the built agent-mcr");
        let cwd = std::env::current_dir().unwrap();
        let env: Vec<(String, String)> = crate::runner::pty_env().into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        let run = |prefix: &str, domains: &[String]| {
            let nonce = crate::runner::random_id()[..16].to_string();
            let login = |line: Line| vec![crate::harness::login_shell(), "-l".into(), "-i".into(), "-c".into(), format!("{prefix}{}", line.text())];
            let started = Instant::now();
            let verdict = check(login, &exe, &cwd, &env, &nonce, domains);
            eprintln!("check took {:?}: {verdict:?}", started.elapsed());
            verdict
        };
        let firewall = run_bounded(&[FIREWALL.into(), "--getglobalstate".into()], None, &[], Instant::now() + DEADLINE).map(|r| firewall_from(r.success, &r.out)).unwrap();
        let grant = run("", &[]).unwrap();
        assert_eq!(grant.ports, firewall == Firewall::On);
        // With GitHub granted the probe asks for a subdomain instead
        assert_eq!(run("", &["api.github.com".into(), "github.com".into()]).unwrap().ports, grant.ports);
        // A refusal checks the plain line, which on this Mac has no network
        let refused = |r: Result<Grant, Refused>| r.unwrap_err();
        // A Codex that takes the denied read without enforcing it, and one
        // that doesn't know the entry, both lose the profile (MCR-707)
        let entry = format!("\"{}\"=\"deny\"", crate::agents::CODEX_DENIED_READ);
        for (instead, why) in [(entry.replace("deny", "read"), message("read-open")), (entry.replace("deny", "unknown"), CODEX_REFUSED)] {
            let login = |line: Line| {
                let text = line.text();
                assert!(text.contains("sandbox_mode") || text.contains(&entry), "{text}");
                vec![crate::harness::login_shell(), "-l".into(), "-i".into(), "-c".into(), text.replace(&entry, &instead)]
            };
            let verdict = check(login, &exe, &cwd, &env, &crate::runner::random_id()[..16], &[]);
            assert_eq!(refused(verdict), Refused { why, off_checked: true }, "{instead}");
        }
        let home = tempfile::tempdir().unwrap();
        let in_home = format!("export CODEX_HOME={}; ", crate::agents::sh(&home.path().display().to_string()));
        std::fs::write(home.path().join("config.toml"), "[features.network_proxy]\nenabled = true\n").unwrap();
        assert_eq!(refused(run(&in_home, &[])), Refused { why: message("proxy-table"), off_checked: true });
        std::fs::write(home.path().join("config.toml"), "").unwrap();
        std::fs::write(home.path().join("work.config.toml"), "[permissions.agent-mcr-sockets.network]\nenabled = true\n").unwrap();
        assert_eq!(refused(run(&in_home, &[])), Refused { why: message("profile"), off_checked: true });
        std::fs::remove_file(home.path().join("work.config.toml")).unwrap();
        std::fs::create_dir_all(home.path().join("rules")).unwrap();
        std::fs::write(home.path().join("rules/default.rules"), "network_rule(host=\"github.com\", protocol=\"https\", decision=\"allow\")\n").unwrap();
        assert_eq!(refused(run(&in_home, &[])), Refused { why: message("rule"), off_checked: true });
        // An ordinary config that opens workspace-write's network does not
        // open the plain line: the command-line override wins
        std::fs::remove_file(home.path().join("rules/default.rules")).unwrap();
        std::fs::write(home.path().join("config.toml"), "[features.network_proxy]\nenabled = true\n[sandbox_workspace_write]\nnetwork_access = true\n").unwrap();
        assert_eq!(refused(run(&in_home, &[])), Refused { why: message("proxy-table"), off_checked: true });
    }

    #[test]
    fn codex_domain_probe_uses_the_session_policy_and_unlisted_targets() {
        let domains = ["api.github.com".to_owned(), "github.com".to_owned()];
        for ports in [false, true] {
            for allowed in [false, true] {
                let hosts = &domains[..if allowed { 2 } else { 1 }];
                let line = command("/app", Path::new("/work"), "nonce", ports, hosts);
                assert_eq!(line.ends_with(" github-allowed"), allowed);
                let words = crate::agents::codex_socket_words(ports, hosts);
                let policy = words.last().unwrap();
                assert!(line.contains(&crate::agents::sh(policy)));
                let table = policy.parse::<toml::Table>().unwrap();
                let rules = table["permissions"]["agent-mcr-sockets"]["network"]["domains"].as_table().unwrap();
                assert_eq!(rules.len(), hosts.len());
                for host in hosts {
                    assert_eq!(rules[host].as_str(), Some("allow"));
                }
                let targets = denied_targets("nonce", ports, allowed);
                assert_eq!(targets.contains(&"github.com:443".into()), !allowed);
                assert_eq!(targets.contains(&"127.0.0.1:9".into()), !ports);
                assert!(targets.contains(&"amcr-probe-nonce.invalid:443".into()));
                assert_eq!(targets.contains(&"amcr-probe-nonce.github.com:443".into()), allowed);
            }
        }
    }

    /// The probe runs the launch's words, never a `--sandbox` beside them
    /// (Codex would drop the profile without a word), in the launch's
    /// folder, with managed requirements, ports as the firewall decided, and
    /// hands it the operator's CODEX_HOME as the login shell has it
    #[test]
    fn the_check_runs_the_launch_words_under_codex_sandbox() {
        for ports in [false, true] {
            let line = command("/Apps/agent mcr", Path::new("/Users/me/work/repo"), "n0nce", ports, &[]);
            assert!(line.starts_with("exec codex sandbox -P 'agent-mcr-sockets' --include-managed-config -C '/Users/me/work/repo' '--enable' 'network_proxy' "), "{line}");
            for word in crate::agents::codex_socket_words(ports, &[]) {
                assert!(line.contains(&crate::agents::sh(&word)), "{word}: {line}");
            }
            assert_eq!(line.contains("allow_local_binding=true"), ports, "{line}");
            assert!(!line.contains("--sandbox ") && !line.contains("workspace-write"), "{line}");
            let mode = if ports { "ports" } else { "sockets" };
            assert!(line.ends_with(&format!(" -- '/Apps/agent mcr' --codex-sockets-probe n0nce {mode} \"${{CODEX_HOME:-$HOME/.codex}}\"")), "{line}");
        }
    }
}
