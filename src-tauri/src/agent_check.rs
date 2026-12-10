//! Which coding agents a session could start here (MCR-251 S2, design note
//! in Jira MCR-251 comment 17744 section 3): the welcome card's "On this Mac"
//! line. Asked by the app while the card shows, before the background
//! processes run, never by the service or the runner.
//!
//! The person's login shell runs once as a session's does (`-l -i -c`, from
//! `harness::login_argv`: zsh in place of a shell that is not POSIX, such as
//! fish), from `/`, and prints its PATH after a fresh nonce. Its startup
//! files are where installers add to PATH, so that is the PATH a session
//! sees. Everything after that happens here, without a shell: the first
//! `claude`, `codex`, `qwen` and `agy` that are executable files on that PATH, then
//! `--version` of those that are on by default (`versioned`: an optional
//! harness's program is found and never run), from which only a version number is kept. A session's line is
//! `exec <agent> …`: no shell's `exec` runs an alias, and only zsh's runs a
//! shell function (tried on 30 Nov 2026 in scratch shells: zsh 5.9, bash
//! 3.2, sh), so a function counts as found only when the shell is zsh.
//!
//! The welcome card's check reads no project folder: its run starts in `/`,
//! PATH entries that are empty or relative (the working folder) are skipped,
//! and nothing but the programs' file metadata is looked at.
//!
//! MCR-281 asks it before a session of one of these agents starts too
//! (`ready`, from the app, cached briefly). That check runs in the folder the
//! session is for, as the session's own line will a moment later, and reads
//! PATH's empty and relative entries against that folder as `exec` does
//! (`node_modules/.bin`, a version manager's per-folder PATH); on Windows it
//! looks in that folder first, as cmd.exe does. It adds what the install panel
//! needs: whether `brew`, `npm` and `curl` are on that PATH (which install
//! commands of `agent_install` can run), and an agent that is installed in a
//! known place that PATH misses, with the line to add to the shell profile.
//! On Windows the lookup is cmd.exe's: PATH and PATHEXT, without a shell.
//! `missing_agent` reads an agent session that ended at once with "command
//! not found" (127) or cmd.exe's "is not recognized" (9009).

#![cfg_attr(not(unix), allow(dead_code))]

use crate::agents::Facts;
use crate::agent_install::{Install, Needs, System};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The programs the check knows, by their launch profile ids: every adapter
/// whose line runs a program, so every agent and a hosted terminal program
/// such as Pi, never the shell (MCR-406). Every installed one is offered
pub static AGENTS: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(|| {
    crate::agents::adapters().filter(|a| !a.envelope().command.is_empty()).map(|a| a.id()).collect()
});

/// The program an agent's line runs: the first word of its adapter's
/// command. Antigravity's is `agy`, the others' is their id
pub fn program(agent: &str) -> &'static str {
    crate::agents::adapter(agent).profile().command.split(' ').next().unwrap_or_default()
}

/// Whether the check runs an agent's `--version`: only where its envelope
/// says the program answers it at once. Another program is found and never
/// run by a check (MCR-320 review, 2)
fn versioned(agent: &str) -> bool {
    crate::agents::adapter(agent).envelope().install.version
}

/// The shell's time to print its PATH: startup files can be slow (nvm, conda)
pub const SHELL_DEADLINE: Duration = Duration::from_secs(4);
/// Each `--version`'s own time; they run at once, each against its own deadline
pub const VERSION_DEADLINE: Duration = Duration::from_secs(3);
/// PATH entries looked at, at most
const MAX_ENTRIES: usize = 256;
/// The longest version shown
const MAX_VERSION: usize = 32;
/// What is read of the shell's output; startup files may print a lot
const MAX_OUTPUT: usize = 64 * 1024;
/// What is read of a `--version`
const MAX_VERSION_OUTPUT: usize = 4096;
/// How long an answer that found the agent lets a start go without asking again
pub const READY_FOR: Duration = Duration::from_secs(300);
/// An agent session that ends within this long after its start with
/// `NOT_FOUND` was never started: its program is missing
pub const MISSING_WITHIN_MS: u64 = 10_000;
/// The exit codes of "not found": POSIX shells' 127, cmd.exe's 9009
pub const NOT_FOUND: [i64; 2] = [127, 9009];
const PATH_TAG: &str = "AMCR-PATH";
const FUNCTION_TAG: &str = "AMCR-FN";

/// How the check ended
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Checked {
    /// The shell printed its PATH
    Done,
    /// The shell did not print it within `SHELL_DEADLINE`
    Timeout,
    /// The shell ended, or could not start, without printing it
    NoAnswer,
    /// Not checked on this platform
    #[cfg_attr(unix, allow(dead_code))]
    NotHere,
}

/// An agent installed in a known place that the PATH misses
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Elsewhere {
    /// The program found
    pub path: String,
    /// What puts its folder on PATH: a line for the shell profile, or on
    /// Windows a PowerShell line for the user PATH. Shown, never run
    pub line: String,
}

/// One agent as the check found it
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub id: &'static str,
    /// The program on PATH a session would run
    pub path: Option<String>,
    /// A zsh function of that name, which a session's `exec` runs first
    pub function: bool,
    /// Only the version number its `--version` printed, if one was found
    pub version: Option<String>,
    /// Not on PATH, but installed in a known place (MCR-281)
    pub elsewhere: Option<Elsewhere>,
}

impl Found {
    fn none(id: &'static str) -> Found {
        Found { id, path: None, function: false, version: None, elsewhere: None }
    }
    /// A session's line would find it
    pub fn here(&self) -> bool {
        self.path.is_some() || self.function
    }
}

/// An install command of the fixed table, and whether what it needs was found
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offer {
    #[serde(flatten)]
    pub install: &'static Install,
    pub ready: bool,
}

/// The check's answer to the page
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub checked: Checked,
    /// The login shell's name (`zsh`, `fish`), for the card's words
    pub shell: String,
    /// Whether the login shell is POSIX; if not, agents start through zsh
    pub posix: bool,
    pub agents: Vec<Found>,
    /// The shell profile where an `Elsewhere` line goes (`~/.zshrc`); empty on Windows
    pub profile: String,
    /// This system's install commands, in the table's order
    pub installs: Vec<Offer>,
    /// The login shell's PATH has an entry that is not absolute (a project's
    /// `node_modules/.bin`, or empty: the working folder): what it finds
    /// depends on the folder, so a check for no folder cannot say what a
    /// folder lacks (MCR-406 review r1). The page reads it too: Welcome takes
    /// such an answer as no answer, as the menus do (review r6, 4)
    #[serde(rename = "byFolder")]
    pub by_folder: bool,
    /// The shell ended by itself after its answer; a PATH line read before a
    /// deadline (a startup that left a process holding stdout) is `Done` for
    /// the menus but no proof for a step that stops what runs (review r4)
    #[serde(skip)]
    pub ended: bool,
    /// PATH is longer than the search reads: a miss may sit past its end, so
    /// it stops no start, in a folder or not (review r9); `by_folder` is set too
    #[serde(skip)]
    pub cut: bool,
    /// The order of the question this answers, strictly increasing in this
    /// process (0: never kept). The cache and the page keep the answer with
    /// the highest order, whatever order the answers arrive in (review r23)
    pub order: u64,
}

impl Check {
    fn unchecked(checked: Checked, shell: String, posix: bool) -> Check {
        Check { checked, shell, posix, agents: AGENTS.iter().map(|&id| Found::none(id)).collect(), profile: String::new(), installs: offers(System::here(), |_| false), by_folder: false, ended: false, cut: false, order: 0 }
    }
    /// Whether a session of `agent` should start: not when the check ran
    /// and found it nowhere a session's line looks. A check that did not
    /// finish never stops a start (the 127 backstop still catches it)
    pub fn ready(&self, agent: &str) -> bool {
        self.checked != Checked::Done || self.cut || self.agents.iter().any(|f| f.id == agent && f.here())
    }
}

/// The install offers of a system, `found` telling which programs are on PATH
pub fn offers(system: System, found: impl Fn(Needs) -> bool) -> Vec<Offer> {
    crate::agent_install::for_system(system).map(|install| Offer { install, ready: install.needs.is_none_or(&found) }).collect()
}

/// The known places an agent's installers put it (sources in `agent_install`):
/// Claude Code's native installer `~/.local/bin`, Homebrew's `bin` folders,
/// Codex's and Antigravity's standalone installers `~/.local/bin`, and
/// OpenCode's install script `~/.opencode/bin` (MCR-406 review r31). The
/// file there is the agent's program (`program`). Unix only, like the
/// two below: they build a POSIX shell profile line, which Windows never
/// shows (its line is PowerShell's, from `windows_check_in`), and their
/// paths are Unix paths (a `\` join or a drive-less HOME would spoil them)
#[cfg(unix)]
pub fn known_places(agent: &str, home: Option<&Path>) -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = Vec::new();
    if let Some(home) = home.filter(|h| h.is_absolute()) {
        places.push(home.join(".local/bin"));
        if agent == "opencode" {
            places.push(home.join(".opencode/bin"));
        }
    }
    places.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    places.into_iter().map(|dir| dir.join(program(agent))).collect()
}

/// The shell profile a session's line reads, by that line's shell: zsh
/// reads `~/.zshrc` with `-i` (Claude Code's own advice for zsh), bash as a
/// login shell `~/.bash_profile`, others `~/.profile`
#[cfg(unix)]
pub fn profile_file(line_shell: &str) -> &'static str {
    match line_shell {
        "zsh" => "~/.zshrc",
        "bash" => "~/.bash_profile",
        _ => "~/.profile",
    }
}

/// The profile line that puts `folder` on PATH: below HOME as `$HOME/…`
#[cfg(unix)]
pub fn path_line(folder: &Path, home: Option<&Path>) -> String {
    let shown = match home.filter(|h| h.is_absolute()).and_then(|h| folder.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "$HOME".to_owned(),
        Some(rest) => format!("$HOME/{}", rest.display()),
        None => folder.display().to_string(),
    };
    format!("export PATH=\"{shown}:$PATH\"")
}

/// The agents a session's line would not find, but that a known place holds
fn find_elsewhere(agents: &mut [Found], place: impl Fn(&str) -> Option<(PathBuf, String)>) {
    for found in agents.iter_mut().filter(|f| !f.here()) {
        found.elsewhere = place(found.id).map(|(path, line)| Elsewhere { path: path.display().to_string(), line });
    }
}

/// The line the shell runs: its PATH after the nonce, then which agent
/// programs are shell functions. The leading newline keeps the line apart from
/// a startup file's output that did not end its line.
pub fn script(nonce: &str) -> String {
    let names = AGENTS.iter().map(|a| program(a)).collect::<Vec<_>>().join(" ");
    format!("printf '\\n{PATH_TAG} %s %s\\n' {nonce} \"$PATH\"; for a in {names}; do typeset -f \"$a\" >/dev/null 2>&1 && printf '{FUNCTION_TAG} %s %s\\n' {nonce} \"$a\"; done; :")
}

/// What the shell said with this nonce: its PATH (the first such line) and
/// the agents whose programs are shell functions. Lines with another nonce, and
/// everything else a startup file printed, are ignored, and so is a last
/// line without its newline: output cut at a deadline or a size limit may
/// end in the middle of the PATH.
pub fn parse(out: &str, nonce: &str) -> Option<(String, Vec<&'static str>)> {
    let out = &out[..out.rfind('\n').map_or(0, |end| end + 1)];
    let tagged = |line: &str, tag: &str| -> Option<String> {
        let line = line.strip_suffix('\r').unwrap_or(line);
        line.strip_prefix(tag)?.strip_prefix(' ')?.strip_prefix(nonce)?.strip_prefix(' ').map(str::to_owned)
    };
    let path = out.lines().find_map(|line| tagged(line, PATH_TAG))?;
    let functions = AGENTS.iter().copied().filter(|agent| out.lines().any(|line| tagged(line, FUNCTION_TAG).as_deref() == Some(program(agent)))).collect();
    Some((path, functions))
}

/// The first executable file `name` in an absolute entry of `path`. With
/// `home` (the line runs in bash, whose `exec` expands it; zsh's and dash's
/// do not, tried on 30 Nov 2026), an entry `~` or `~/…` is read below that
/// folder; `~user` is skipped like any other relative entry.
pub fn search(path: &str, name: &str, home: Option<&Path>) -> Option<PathBuf> {
    search_in(path, name, home, None)
}

/// `search`, for a line that runs in `folder`: an empty entry (POSIX's
/// "the working folder") and a relative one are read below it, as the
/// shell's `exec` reads them there. A `~user` entry stays skipped.
pub fn search_in(path: &str, name: &str, home: Option<&Path>, folder: Option<&Path>) -> Option<PathBuf> {
    let home = home.filter(|h| h.is_absolute());
    let folder = folder.filter(|f| f.is_absolute());
    path.split(':')
        .take(MAX_ENTRIES)
        .filter_map(|dir| match (dir, home) {
            ("~", Some(home)) => Some(home.to_path_buf()),
            (_, Some(home)) if dir.starts_with("~/") => Some(home.join(&dir[2..])),
            _ if dir.starts_with('/') => Some(PathBuf::from(dir)),
            _ if dir.starts_with('~') => None,
            _ => folder.map(|f| if dir.is_empty() { f.to_path_buf() } else { f.join(dir) }),
        })
        .map(|dir| dir.join(name))
        .find(|file| executable(file))
}

/// A file this account may run: `access(X_OK)` asks as the launching user,
/// so a program another user keeps to itself (mode 0700) is not found
/// (review r4); a folder is never a program
#[cfg(unix)]
fn executable(file: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(file.as_os_str().as_bytes()) else { return false };
    // SAFETY: a NUL-terminated path; access only reads it
    std::fs::metadata(file).is_ok_and(|m| m.is_file()) && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
}

#[cfg(not(unix))]
fn executable(_file: &Path) -> bool {
    false
}

/// The text without escape sequences and control characters
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.next() {
                // CSI: parameters up to a final byte
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ST
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out
}

fn is_version(word: &str) -> bool {
    if word.is_empty() || word.len() > MAX_VERSION {
        return false;
    }
    let bare = word.strip_prefix('v').unwrap_or(word);
    let (core, rest) = bare.find(['-', '+']).map_or((bare, ""), |at| bare.split_at(at));
    let parts: Vec<&str> = core.split('.').collect();
    (2..=4).contains(&parts.len())
        && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && rest.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        && (rest.is_empty() || rest.len() > 1)
}

/// The version number in a `--version`'s first line that has text, or none:
/// "2.1.326 (Claude Code)" and "codex-cli 0.172.0" give the number, and
/// nothing else of the output is kept
pub fn version_of(out: &str) -> Option<String> {
    let line = out.lines().map(plain).find(|l| !l.trim().is_empty())?;
    line.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',' | ';' | ':')).find(|w| is_version(w)).map(str::to_owned)
}

/// The check with its shell line and deadlines given: `argv` runs the
/// script (the login shell, or a fake in tests), `shell` is the login
/// shell's path, as the account names it, and `home` the HOME the shell
/// inherits
#[cfg(all(unix, test))]
pub fn check_with(argv: &[String], nonce: &str, shell: &str, home: Option<&Path>, shell_deadline: Duration, version_deadline: Option<Duration>) -> Check {
    check_in(argv, nonce, shell, home, None, shell_deadline, version_deadline)
}

/// `check_with` for a session's folder (MCR-281): the shell runs there and
/// PATH's relative entries are read below it; without one, from `/` and
/// absolute entries only. What Install for me needs is looked up on the
/// absolute entries alone: an install runs in the home folder
#[cfg(unix)]
pub fn check_in(argv: &[String], nonce: &str, shell: &str, home: Option<&Path>, folder: Option<&Path>, shell_deadline: Duration, version_deadline: Option<Duration>) -> Check {
    use crate::bounded::{run, Fault};
    let folder = folder.filter(|f| f.is_absolute());
    let name = Path::new(shell).file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
    let posix = crate::harness::posix_shell(shell);
    let mut answer = Check::unchecked(Checked::NoAnswer, name, posix);
    let env: Vec<(String, String)> = crate::runner::pty_env().into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
    let said = match run(argv, Some(folder.unwrap_or(Path::new("/"))), &env, Instant::now() + shell_deadline, MAX_OUTPUT) {
        Ok(ran) => {
            answer.ended = true;
            parse(&ran.out, nonce)
        }
        // The PATH line may have come before the deadline, from a shell whose
        // startup left a process holding stdout: a whole line with this nonce counts
        Err(Fault::Timeout { out }) => match parse(&out, nonce) {
            Some(said) => Some(said),
            None => {
                answer.checked = Checked::Timeout;
                return answer;
            }
        },
        Err(Fault::NotStarted) => None,
    };
    let Some((path, functions)) = said else { return answer };
    answer.checked = Checked::Done;
    // A function runs only where the line runs in zsh, and `~` in PATH is read only by bash:
    // the agent line's shell, not the account's
    let line_shell = argv.first().and_then(|a| Path::new(a).file_name()).and_then(|n| n.to_str()).unwrap_or("");
    let zsh = line_shell == "zsh";
    // Known places are looked at with the real HOME; PATH's `~` only where bash reads it
    let real_home = home;
    let home = home.filter(|_| line_shell == "bash");
    // Read from the folder the line runs in: an entry that is not absolute (or empty), and `~` but in bash
    // A PATH longer than the search reads is no answer either: a miss may sit past its end (review r8, r9)
    answer.cut = path.split(':').count() > MAX_ENTRIES;
    answer.by_folder = answer.cut || path.split(':').any(|entry| !entry.starts_with('/') && !(line_shell == "bash" && entry.starts_with('~')));
    answer.profile = profile_file(line_shell).to_owned();
    answer.installs = offers(System::Unix, |needs| search(&path, needs.program(), home).is_some());
    let functions = &functions;
    std::thread::scope(|scope| {
        let runs: Vec<_> = answer
            .agents
            .iter_mut()
            .map(|found| {
                let program = search_in(&path, program(found.id), home, folder);
                let path = &path;
                scope.spawn(move || {
                    // Its own deadline, from its own start: one slow program holds back no other
                    let until = version_deadline.map(|d| Instant::now() + d);
                    found.function = zsh && functions.contains(&found.id);
                    if let Some(program) = program {
                        let argv = [program.display().to_string(), "--version".to_owned()];
                        let env = [("PATH".to_owned(), path.clone()), ("NO_COLOR".to_owned(), "1".to_owned())];
                        if let Some(until) = until.filter(|_| versioned(found.id)) {
                            found.version = run(&argv, Some(Path::new("/")), &env, until, MAX_VERSION_OUTPUT).ok().and_then(|ran| version_of(&ran.out));
                        }
                        found.path = Some(argv[0].clone());
                    }
                })
            })
            .collect();
        for run in runs {
            let _ = run.join();
        }
    });
    find_elsewhere(&mut answer.agents, |agent| {
        let program = known_places(agent, real_home).into_iter().find(|p| executable(p))?;
        let line = path_line(program.parent()?, real_home);
        Some((program, line))
    });
    answer
}

/// The check as the welcome card and the install panel ask it, with each
/// agent's version
pub fn check() -> Check {
    ask_and_keep(true, None)
}

#[cfg(unix)]
fn fresh(versions: bool, folder: Option<&Path>) -> Check {
    let nonce = crate::runner::random_id();
    let shell = crate::harness::login_shell();
    let argv = crate::harness::login_argv(script(&nonce));
    let home = std::env::var_os("HOME").map(PathBuf::from);
    check_in(&argv, &nonce, &shell, home.as_deref(), folder, SHELL_DEADLINE, versions.then_some(VERSION_DEADLINE))
}

/// On Windows an agent's launch is `cmd.exe /c claude …`: the lookup is
/// cmd.exe's, through this process's PATH and PATHEXT (the runner, which
/// starts sessions, was started by this app and has the same), without a shell
#[cfg(not(unix))]
fn fresh(_versions: bool, folder: Option<&Path>) -> Check {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    windows_check_in(&var("PATH"), &var("PATHEXT"), folder, |name| {
        let base = |var_name: &str| std::env::var_os(var_name).map(PathBuf::from).filter(|p| p.is_absolute());
        windows_places(name, base("USERPROFILE").as_deref(), base("APPDATA").as_deref(), base("LOCALAPPDATA").as_deref())
    }, |file| file.is_file())
}

/// The Windows check, its environment and file system given
#[cfg(any(windows, test))]
pub fn windows_check(path: &str, pathext: &str, places: impl Fn(&str) -> Vec<PathBuf>, is_file: impl Fn(&Path) -> bool + Copy) -> Check {
    windows_check_in(path, pathext, None, places, is_file)
}

/// `windows_check` for a session's folder: the agents are looked up there
/// first, as cmd.exe does; what Install for me needs is not (an install runs
/// in the home folder)
#[cfg(any(windows, test))]
pub fn windows_check_in(path: &str, pathext: &str, folder: Option<&Path>, places: impl Fn(&str) -> Vec<PathBuf>, is_file: impl Fn(&Path) -> bool + Copy) -> Check {
    let mut answer = Check::unchecked(Checked::Done, "cmd".to_owned(), true);
    // No shell runs: the answer is whole
    answer.ended = true;
    // An entry that is not a whole path (`node_modules\.bin`) is read from
    // the folder the line runs in (review r2, 3)
    answer.cut = path.split(';').count() > MAX_ENTRIES;
    answer.by_folder = answer.cut || path.split(';').map(|e| e.trim().trim_matches('"')).filter(|e| !e.is_empty()).any(|e| !windows_absolute(e));
    for found in &mut answer.agents {
        found.path = windows_search_in(path, pathext, program(found.id), folder, is_file).map(|p| p.display().to_string());
    }
    answer.installs = offers(System::Windows, |needs| windows_search(path, pathext, needs.program(), is_file).is_some());
    find_elsewhere(&mut answer.agents, |agent| {
        let program = places(agent).into_iter().find(|p| is_file(p))?;
        let folder = program.parent()?.display().to_string().replace('\'', "''");
        Some((program, format!("[Environment]::SetEnvironmentVariable('PATH', [Environment]::GetEnvironmentVariable('PATH', 'User') + ';{folder}', 'User')")))
    });
    answer
}

/// The known places on Windows: Claude Code's native installer
/// `%USERPROFILE%\.local\bin\claude.exe`; Codex's npm shim in
/// `%APPDATA%\npm` and its standalone installer's
/// `%LOCALAPPDATA%\Programs\OpenAI\Codex\bin\codex.exe`; Qwen Code's
/// npm shim in `%APPDATA%\npm`; Antigravity's installers
/// `%LOCALAPPDATA%\agy\bin\agy.exe`; OpenCode's and Pi's npm shims in
/// `%APPDATA%\npm` (MCR-406 review r27)
#[cfg(any(windows, test))]
pub fn windows_places(agent: &str, profile: Option<&Path>, appdata: Option<&Path>, local: Option<&Path>) -> Vec<PathBuf> {
    let mut places = Vec::new();
    match agent {
        "claude" => places.extend(profile.map(|p| p.join(".local").join("bin").join("claude.exe"))),
        "codex" => {
            places.extend(appdata.map(|p| p.join("npm").join("codex.cmd")));
            places.extend(local.map(|p| p.join("Programs").join("OpenAI").join("Codex").join("bin").join("codex.exe")));
        }
        "qwen" => places.extend(appdata.map(|p| p.join("npm").join("qwen.cmd"))),
        "opencode" => places.extend(appdata.map(|p| p.join("npm").join("opencode.cmd"))),
        "pi" => places.extend(appdata.map(|p| p.join("npm").join("pi.cmd"))),
        "antigravity" => places.extend(local.map(|p| p.join("agy").join("bin").join("agy.exe"))),
        _ => {}
    }
    places
}

/// cmd.exe's lookup of a bare name: each absolute PATH entry (`;`
/// separated, quotes around an entry removed) in order, and in each the
/// name with each PATHEXT extension in order (`.COM;.EXE;.BAT;.CMD` when
/// PATHEXT is empty). Relative entries and the working folder, which cmd.exe
/// would also look in, are not: the welcome card's check reads no project folder
#[cfg(any(windows, test))]
pub fn windows_search(path: &str, pathext: &str, name: &str, is_file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    windows_search_in(path, pathext, name, None, is_file)
}

/// `windows_search` for a line that runs in `folder`: cmd.exe looks there
/// first, then in PATH, a relative entry read below that folder
#[cfg(any(windows, test))]
pub fn windows_search_in(path: &str, pathext: &str, name: &str, folder: Option<&Path>, is_file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let exts: Vec<&str> = if pathext.trim().is_empty() { vec![".COM", ".EXE", ".BAT", ".CMD"] } else { pathext.split(';').map(str::trim).filter(|e| e.starts_with('.') && e.len() > 1).collect() };
    let folder = folder.filter(|f| windows_absolute(&f.display().to_string()));
    folder
        .map(Path::to_path_buf)
        .into_iter()
        .chain(path.split(';').take(MAX_ENTRIES).map(|dir| dir.trim().trim_matches('"')).filter_map(|dir| match folder {
            _ if windows_absolute(dir) => Some(PathBuf::from(dir)),
            Some(f) if !dir.is_empty() => Some(f.join(dir)),
            _ => None,
        }))
        // Windows' file names ignore case; the lower-case name is the one shown
        .flat_map(|dir| exts.iter().map(move |ext| dir.join(format!("{name}{}", ext.to_ascii_lowercase()))))
        .find(|file| is_file(file))
}

/// `C:\…` or `\\server\…`: the forms an absolute Windows folder has
#[cfg(any(windows, test))]
fn windows_absolute(dir: &str) -> bool {
    let b = dir.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || dir.starts_with("\\\\")
}

/// The last answer and the folder it was asked for (none: the welcome
/// card's, from `/`), kept for `ready`
type Kept = (Instant, Option<PathBuf>, Check);
static LAST: Mutex<Option<Kept>> = Mutex::new(None);

/// The order of the last question asked; each question takes the next (review r23)
static ASKED: AtomicU64 = AtomicU64::new(0);

/// Ask the shell now and keep the answer, numbered in the order the questions
/// were asked and timed from then. An answer to an earlier question that
/// finishes after a later one (a version read that stalled) is returned to
/// its caller but never replaces the later one: the kept answer is always the
/// newest asked (review r22). The order is strictly increasing, so two
/// questions asked in the same instant are still told apart (review r23)
fn ask_and_keep(versions: bool, folder: Option<&Path>) -> Check {
    let order = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
    let asked = Instant::now();
    remember(folder, asked, Check { order, ..fresh(versions, folder) })
}

/// Whether an answer to question `asked` replaces the kept one, to question `kept`: only a later question's does
fn replaces(kept: Option<u64>, asked: u64) -> bool {
    kept.is_none_or(|kept| kept < asked)
}

fn remember(folder: Option<&Path>, asked: Instant, check: Check) -> Check {
    if let Ok(mut last) = LAST.lock() {
        if replaces(last.as_ref().map(|(_, _, kept)| kept.order), check.order) {
            *last = Some((asked, folder.map(Path::to_path_buf), check.clone()));
        }
    }
    check
}

/// Whether a kept answer lets a start of `agent` in `folder` go without
/// asking again: it found the agent, is younger than `READY_FOR`, and was
/// asked for that folder or for none (an absolute PATH entry)
fn reusable(kept: &Kept, agent: &str, folder: Option<&Path>) -> bool {
    let (at, asked, check) = kept;
    at.elapsed() < READY_FOR && (asked.is_none() || asked.as_deref() == folder) && check.checked == Checked::Done && check.agents.iter().any(|f| f.id == agent && f.here())
}

/// The kept answer a start may rest on, if any. Never for a `fresh`
/// question: the install panel's own, after a session ended with "not
/// found" or on Check again. The program may have gone since the answer that
/// found it, and the panel would say that it is installed and hide the
/// install help (MCR-320 review r2, 2)
fn kept_for(kept: Option<Kept>, agent: &str, folder: Option<&Path>, fresh: bool) -> Option<Check> {
    kept.filter(|k| !fresh && reusable(k, agent, folder)).map(|k| k.2)
}

/// Whether `agent` is surely in `folder` now, for a step that stops what
/// runs before it starts the agent (a Supervisor moving to its role,
/// MCR-406 review r3): a fresh check there, which finished and found it. A
/// shell that did not answer, or an answer kept from before, is no proof
#[cfg_attr(test, expect(dead_code, reason = "tests answer through harness::AGENTS_MISSING; surely_found is tested"))]
pub fn found_now(agent: &str, folder: &Path) -> bool {
    let folder = Some(folder).filter(|f| f.is_absolute());
    surely_found(&ask_and_keep(false, folder), agent)
}

fn surely_found(check: &Check, agent: &str) -> bool {
    check.checked == Checked::Done && check.ended && check.agents.iter().any(|f| f.id == agent && f.here())
}

/// Whether a session of `agent` may start in `folder`, and the answer it
/// rests on. An answer that found it, younger than `READY_FOR`, is used
/// again unless a `fresh` one is asked for; any other case asks again in
/// that folder (without versions), so an install the person just made is
/// seen at once
pub fn ready(agent: &str, folder: Option<&Path>, fresh_one: bool) -> (bool, Check) {
    let folder = folder.filter(|f| f.is_absolute());
    let kept = LAST.lock().ok().and_then(|last| last.clone());
    if let Some(check) = kept_for(kept, agent, folder, fresh_one) {
        return (true, check);
    }
    let check = ask_and_keep(false, folder);
    (check.ready(agent), check)
}

/// The programs of `AGENTS` the login shell finds, from the kept answer
/// while it is younger than `READY_FOR`, else from a check without versions
/// (one login shell, at most `SHELL_DEADLINE`). None: the shell did not answer
/// None also when the PATH depends on the folder (`Check::by_folder`):
/// then every agent is offered, and the start's own check in its folder decides
pub fn installed() -> Option<Vec<&'static str>> {
    // No test runs the person's login shell
    let check = if cfg!(test) {
        kept()?
    } else {
        kept().or_else(|| Some(ask_and_keep(false, None)).filter(|c| c.checked == Checked::Done))?
    };
    offered_from(&check)
}

/// What a check for no folder says every folder's menu may offer
fn offered_from(check: &Check) -> Option<Vec<&'static str>> {
    (!check.by_folder).then(|| here(check))
}

/// The agents the kept check found, each with its version, and whether its
/// PATH reads the working folder (`Check::by_folder`): then a miss is unknown
pub type KeptFound = (Vec<(&'static str, Option<String>)>, bool);

/// What the kept answer (asked for no folder, younger than `READY_FOR`)
/// says is installed, with each version it read; never asks the shell
pub fn kept_versions() -> Option<KeptFound> {
    kept().map(|check| (check.agents.iter().filter(|f| f.here()).map(|f| (f.id, f.version.clone())).collect(), check.by_folder))
}

fn kept() -> Option<Check> {
    let kept = LAST.lock().ok().and_then(|last| last.clone());
    match kept {
        Some((at, None, check)) if at.elapsed() < READY_FOR && check.checked == Checked::Done => Some(check),
        _ => None,
    }
}

fn here(check: &Check) -> Vec<&'static str> {
    check.agents.iter().filter(|f| f.here()).map(|f| f.id).collect()
}

/// The agent whose program was missing, for a session of `profile` (its
/// adapter) that started at `started` and ended as `exit` says (the
/// runner's `{code, signal, at}`): ended by itself with "not found" within
/// `MISSING_WITHIN_MS`
pub fn missing_agent(profile: &str, started: u64, exit: &serde_json::Value) -> Option<&'static str> {
    let agent = AGENTS.iter().copied().find(|a| *a == profile)?;
    let code = exit["code"].as_i64()?;
    let at = exit["at"].as_u64()?;
    let quick = at >= started && at - started <= MISSING_WITHIN_MS;
    (exit["signal"].is_null() && NOT_FOUND.contains(&code) && quick).then_some(agent)
}

/// What a supervisor is told of a session that `missing_agent` names: the
/// result of its failed task. 127 says only that a command was not found,
/// most likely the agent itself; the terminal says which
pub fn missing_text(agent: &str, exit: &serde_json::Value) -> String {
    let name = crate::agents::adapter(agent).envelope().label;
    let program = program(agent);
    let code = exit["code"].as_i64().unwrap_or_default();
    format!("The session ended at once with exit {code}: a command was not found, most likely `{program}` itself, so {name} is probably not installed or not on the login shell's PATH. The operator can install it from the session's pane in Agent MCR; its terminal shows which command was missing.")
}

#[cfg(test)]
mod tests {
    /// Review r22: an earlier question that finishes last never replaces a later one's answer
    #[test]
    fn only_a_newer_question_replaces_the_kept_answer() {
        assert!(replaces(None, 1));
        assert!(replaces(Some(1), 2));
        assert!(!replaces(Some(2), 1), "the stalled earlier check finishes last and is not kept");
        // Review r23: questions asked in the same instant still have distinct orders; the same one never replaces itself
        assert!(!replaces(Some(2), 2));
    }

    use super::*;

    #[test]
    fn the_nonce_line_is_found_among_a_startup_files_output() {
        let out = "Last login: today\nwelcome\r\nAMCR-PATH other /evil\nnoise without end AMCR-PATH abc /x\nAMCR-PATH abc /usr/bin:/opt/homebrew/bin\nAMCR-PATH abc /later\nAMCR-FN abc codex\nAMCR-FN other claude\nAMCR-FN abc vim\n";
        let (path, functions) = parse(out, "abc").unwrap();
        assert_eq!(path, "/usr/bin:/opt/homebrew/bin");
        assert_eq!(functions, ["codex"]);
        // An empty PATH is a PATH
        assert_eq!(parse("AMCR-PATH abc \n", "abc").unwrap().0, "");
        assert_eq!(parse("AMCR-PATH abc /bin\r\n", "abc").unwrap().0, "/bin");
        assert_eq!(parse("nothing here\n", "abc"), None);
        assert_eq!(parse("AMCR-PATH abcd /bin\n", "abc"), None);
        // A last line without its newline may be a PATH cut short: it does not count
        assert_eq!(parse("AMCR-PATH abc /usr/bi", "abc"), None);
        assert_eq!(parse("AMCR-PATH abc /bin\nAMCR-FN abc claude", "abc"), Some(("/bin".to_owned(), vec![])));
        // A function is named by the program, and found for its agent (MCR-320)
        assert_eq!(parse("AMCR-PATH abc /bin\nAMCR-FN abc agy\n", "abc").unwrap().1, ["antigravity"]);
        // One named as the agent's id is not its program's
        assert_eq!(parse("AMCR-PATH abc /bin\nAMCR-FN abc antigravity\n", "abc").unwrap().1, Vec::<&str>::new());
    }

    /// MCR-320: Antigravity's program is not its id; the others' is
    #[test]
    fn an_agents_program_is_the_first_word_of_its_adapters_command() {
        assert_eq!(AGENTS.iter().map(|a| program(a)).collect::<Vec<_>>(), ["claude", "codex", "qwen", "agy", "pi", "opencode"]);
        // Each is a bare name, so the shell line and the PATH search take it as one word
        assert!(AGENTS.iter().all(|a| !program(a).is_empty() && program(a).chars().all(|c| c.is_ascii_alphanumeric())));
    }

    #[test]
    fn the_script_is_one_posix_line_naming_every_agent() {
        let s = script("0123abcd");
        assert!(s.starts_with("printf '\\nAMCR-PATH %s %s\\n' 0123abcd \"$PATH\";"), "{s}");
        assert!(s.contains("for a in claude codex qwen agy pi opencode;"), "{s}");
        assert!(!s.contains('\n') && !s.contains('\r'));
    }

    #[test]
    fn version_numbers_are_the_only_text_kept() {
        let table: &[(&str, Option<&str>)] = &[
            ("2.1.326 (Claude Code)\n", Some("2.1.326")),
            ("codex-cli 0.172.0\n", Some("0.172.0")),
            ("v1.2.3-beta.1\n", Some("v1.2.3-beta.1")),
            ("\u{1b}[1;32mcodex-cli\u{1b}[0m \u{1b}[33m0.172.0\u{1b}[0m\n", Some("0.172.0")),
            ("\u{1b}]0;title\u{7}2.0.1\n", Some("2.0.1")),
            ("\n\n  1.4 \n", Some("1.4")),
            ("", None),
            ("\n", None),
            ("Claude Code\n2.1.326\n", None),
            ("version 7\n", None),
            ("1.2.3.4.5\n", None),
            ("1.2.x\n", None),
            ("1.2.3-\n", None),
            ("1.2.3-a_b\n", None),
            ("abc\u{7}1.2.3\u{0}\n", None),
        ];
        for (out, want) in table {
            assert_eq!(version_of(out).as_deref(), *want, "{out:?}");
        }
        assert_eq!(version_of(&"x".repeat(200)), None);
        assert_eq!(version_of(&format!("1.2.3-{}\n", "a".repeat(40))), None);
    }

    #[test]
    fn windows_finds_an_agent_as_cmd_exe_would() {
        use std::collections::BTreeSet;
        let files: BTreeSet<PathBuf> = [
            Path::new("C:\\Tools").join("claude.cmd"),
            Path::new("C:\\Late").join("claude.exe"),
            Path::new("D:\\Node").join("npm.cmd"),
            Path::new("C:\\Here").join("codex.bat"),
        ].into_iter().collect();
        let is_file = |p: &Path| files.contains(p);
        // PATH order first, then PATHEXT order within a folder; quotes around an entry are removed
        let path = "relative;;\"C:\\Tools\";C:\\Late;D:\\Node";
        assert_eq!(windows_search(path, ".COM;.EXE;.BAT;.CMD", "claude", is_file), Some(Path::new("C:\\Tools").join("claude.cmd")));
        assert_eq!(windows_search("C:\\Late;C:\\Tools", ".CMD;.EXE", "claude", is_file), Some(Path::new("C:\\Late").join("claude.exe")));
        // An extension PATHEXT does not list does not run
        assert_eq!(windows_search("C:\\Here", ".EXE;.CMD", "codex", is_file), None);
        assert_eq!(windows_search("C:\\Here", "", "codex", is_file), Some(Path::new("C:\\Here").join("codex.bat")));
        // Relative entries (the working folder) are never looked in
        assert_eq!(windows_search("Here;.\\Here", ".BAT", "codex", is_file), None);
        assert!(windows_absolute("\\\\server\\share") && windows_absolute("c:/x") && !windows_absolute("C:") && !windows_absolute("/usr/bin"));

        let profile = Path::new("C:\\Users\\Ann O'Neil");
        let native = profile.join(".local").join("bin").join("claude.exe");
        let with_native: BTreeSet<PathBuf> = files.iter().cloned().chain([native.clone()]).collect();
        let places = |agent: &str| windows_places(agent, Some(profile), None, None);
        let check = windows_check("D:\\Node", ".EXE;.CMD", places, |p: &Path| with_native.contains(p));
        assert_eq!((check.checked, check.shell.as_str(), check.posix, check.profile.as_str()), (Checked::Done, "cmd", true, ""));
        assert!(check.agents.iter().all(|f| f.path.is_none()));
        // Installed by the native installer, not on PATH: the user PATH line, quoted for PowerShell
        let elsewhere = check.agents[0].elsewhere.clone().unwrap();
        assert_eq!(elsewhere.path, native.display().to_string());
        assert!(elsewhere.line.contains("+ ';C:\\Users\\Ann O''Neil"), "{}", elsewhere.line);
        assert!(check.agents[1].elsewhere.is_none());
        assert!(!check.ready("claude") && !check.ready("codex"));
        // npm is on PATH: its install can run; the script is offered to copy only
        let offer = |id: &str| check.installs.iter().find(|o| o.install.id == id).map(|o| (o.ready, o.install.runs));
        assert_eq!(offer("codex-npm-windows"), Some((true, true)));
        assert_eq!(offer("claude-windows"), Some((true, true)));
        assert_eq!(offer("codex-windows-script"), Some((true, false)));
        assert_eq!(offer("claude-native"), None);
        // A relative entry is read from the folder the line runs in: the folder-free answer cannot tell (review r2, 3)
        assert!(!windows_check("C:\\Tools;\\\\srv\\bin", ".EXE", |_| Vec::new(), |_: &Path| false).by_folder);
        let project = windows_check("C:\\Tools;node_modules\\.bin", ".EXE", |_| Vec::new(), |_: &Path| false);
        assert!(project.by_folder && offered_from(&project).is_none());
        // A PATH longer than the search reads: a miss may sit past its end (review r8)
        let long = vec!["C:\\T"; MAX_ENTRIES + 1].join(";");
        let cut = windows_check(&long, ".EXE", |_| Vec::new(), |_: &Path| false);
        assert!(cut.by_folder && cut.cut);
        // ... and a start in a folder is not stopped by such a miss either, though nothing proves the agent (review r9)
        let in_folder = windows_check_in(&long, ".EXE", Some(Path::new("C:\\w")), |_| Vec::new(), |_: &Path| false);
        assert!(in_folder.ready("codex") && !surely_found(&in_folder, "codex"));
        assert!(!windows_check(&vec!["C:\\T"; MAX_ENTRIES].join(";"), ".EXE", |_| Vec::new(), |_: &Path| false).by_folder);
        let none = windows_check("", "", |_| Vec::new(), |_: &Path| false);
        assert_eq!(none.installs.iter().find(|o| o.install.id == "codex-npm-windows").map(|o| o.ready), Some(false));
        assert_eq!(windows_places("codex", None, Some(Path::new("C:\\A")), Some(Path::new("C:\\L"))), [Path::new("C:\\A").join("npm").join("codex.cmd"), Path::new("C:\\L").join("Programs").join("OpenAI").join("Codex").join("bin").join("codex.exe")]);
        // Review r27: OpenCode's and Pi's npm shims are looked for off PATH too
        assert_eq!(windows_places("opencode", None, Some(Path::new("C:\\A")), None), [Path::new("C:\\A").join("npm").join("opencode.cmd")]);
        assert_eq!(windows_places("pi", None, Some(Path::new("C:\\A")), None), [Path::new("C:\\A").join("npm").join("pi.cmd")]);
        // MCR-320: Antigravity is looked up as `agy`, on PATH and in its installer's folder
        let agy = Path::new("C:\\L").join("agy").join("bin").join("agy.exe");
        assert_eq!(windows_places("antigravity", None, Some(Path::new("C:\\A")), Some(Path::new("C:\\L"))), std::slice::from_ref(&agy));
        let local = |agent: &str| windows_places(agent, None, None, Some(Path::new("C:\\L")));
        let off_path = windows_check("C:\\Tools", ".EXE", local, |p: &Path| p == agy);
        assert!(!off_path.ready("antigravity"));
        assert_eq!(off_path.agents[3].elsewhere.clone().unwrap().path, agy.display().to_string());
        let on_path = windows_check("C:\\Tools", ".EXE", |_| Vec::new(), |p: &Path| p == Path::new("C:\\Tools").join("agy.exe"));
        assert!(on_path.ready("antigravity") && !on_path.ready("claude"));
        // A file named as the id is not the program
        let by_id = windows_check("C:\\Tools", ".EXE", |_| Vec::new(), |p: &Path| p == Path::new("C:\\Tools").join("antigravity.exe"));
        assert!(!by_id.ready("antigravity"));
        // Nothing runs for it on Windows: the script is offered to copy only (MCR-321)
        assert_eq!(offer("antigravity-windows-script"), Some((true, false)));
        assert_eq!(offer("antigravity-brew"), None);
    }

    #[test]
    fn a_quick_not_found_from_an_agent_is_a_missing_agent() {
        let exit = |code: i64, at: u64, signal: serde_json::Value| serde_json::json!({"code": code, "signal": signal, "at": at});
        let none = serde_json::Value::Null;
        assert_eq!(missing_agent("claude", 1_000, &exit(127, 1_400, none.clone())), Some("claude"));
        assert_eq!(missing_agent("codex", 1_000, &exit(9009, 1_000 + MISSING_WITHIN_MS, none.clone())), Some("codex"));
        // MCR-320: the text names the program that was missing, `agy`
        assert_eq!(missing_agent("antigravity", 1_000, &exit(127, 1_400, none.clone())), Some("antigravity"));
        let text = missing_text("antigravity", &exit(127, 1_400, none.clone()));
        assert!(text.contains("most likely `agy` itself, so Antigravity is probably not installed"), "{text}");
        assert!(missing_text("claude", &exit(127, 1_400, none.clone())).contains("most likely `claude` itself, so Claude Code is"));
        // Later, another code, a signal, another profile, or no exit: not this
        assert_eq!(missing_agent("claude", 1_000, &exit(127, 1_001 + MISSING_WITHIN_MS, none.clone())), None);
        assert_eq!(missing_agent("claude", 1_000, &exit(1, 1_400, none.clone())), None);
        assert_eq!(missing_agent("claude", 1_000, &exit(127, 1_400, serde_json::json!("SIGHUP"))), None);
        assert_eq!(missing_agent("shell", 1_000, &exit(127, 1_400, none.clone())), None);
        assert_eq!(missing_agent("implementer@claude-opus", 1_000, &exit(127, 1_400, none.clone())), None);
        assert_eq!(missing_agent("claude", 1_000, &none), None);
        // A clock that went back is not "at once"
        assert_eq!(missing_agent("claude", 5_000, &exit(127, 1_000, none)), None);
    }

    #[test]
    fn a_check_that_did_not_finish_never_stops_a_start() {
        for checked in [Checked::Timeout, Checked::NoAnswer, Checked::NotHere] {
            assert!(Check::unchecked(checked, "zsh".into(), true).ready("claude"));
        }
        let mut done = Check::unchecked(Checked::Done, "zsh".into(), true);
        assert!(!done.ready("claude"));
        done.agents[0].function = true;
        assert!(done.ready("claude") && !done.ready("codex"));
    }

    /// Review 17904 P2-1: before a start, PATH is read as the session's
    /// `exec` reads it in its folder
    #[test]
    fn a_relative_path_entry_is_read_below_the_sessions_folder() {
        let folder = Path::new("/work/app");
        let at = |want: &'static str| move |file: &Path| file == Path::new(want);
        // Without a folder (the welcome card): absolute entries only
        assert_eq!(windows_search("node_modules\\.bin", ".CMD", "claude", at("/work/app/node_modules\\.bin/claude.cmd")), None);
        // cmd.exe looks in the working folder first, then PATH, a relative entry below that folder
        let win = Path::new("C:\\Work");
        let here = win.join("claude.cmd");
        assert_eq!(windows_search_in("C:\\Tools", ".CMD", "claude", Some(win), |f: &Path| f == here || f == Path::new("C:\\Tools").join("claude.cmd")), Some(here.clone()));
        let rel = win.join("node_modules\\.bin").join("claude.cmd");
        assert_eq!(windows_search_in("node_modules\\.bin", ".CMD", "claude", Some(win), |f: &Path| f == rel), Some(rel.clone()));
        assert_eq!(windows_search_in("node_modules\\.bin", ".CMD", "claude", Some(Path::new("Work")), |f: &Path| f == rel), None);
        let check = windows_check_in("", ".CMD", Some(win), |_| Vec::new(), |f: &Path| f == here);
        assert!(check.ready("claude") && !check.ready("codex"));
        // The positive answer kept for one folder does not let another folder's start go; the welcome card's does
        let found = { let mut c = Check::unchecked(Checked::Done, "zsh".into(), true); c.agents[0].path = Some("/x/claude".into()); c };
        let kept = |asked: Option<&str>| (Instant::now(), asked.map(PathBuf::from), found.clone());
        assert!(reusable(&kept(Some("/work/app")), "claude", Some(folder)));
        assert!(!reusable(&kept(Some("/work/other")), "claude", Some(folder)));
        assert!(reusable(&kept(None), "claude", Some(folder)));
        assert!(!reusable(&kept(None), "codex", Some(folder)));
        // The panel's own question never rests on a kept answer (MCR-320 review r2, 2)
        assert!(kept_for(Some(kept(None)), "claude", Some(folder), false).is_some_and(|c| c.ready("claude")));
        assert!(kept_for(Some(kept(None)), "claude", Some(folder), true).is_none());
        assert!(kept_for(Some(kept(Some("/work/app"))), "claude", Some(folder), true).is_none());
        assert!(kept_for(None, "claude", Some(folder), false).is_none());
        // An Instant that far back may not exist on a machine booted minutes ago (a fresh CI runner)
        if let Some(then) = Instant::now().checked_sub(READY_FOR + Duration::from_secs(1)) {
            assert!(!reusable(&(then, None, found.clone()), "claude", None));
        }
    }

    /// Unix only: on Windows these are never built (CI run 46640113150)
    #[test]
    #[cfg(unix)]
    fn the_path_line_names_home_as_home() {
        let home = Path::new("/Users/ann");
        assert_eq!(path_line(&home.join(".local/bin"), Some(home)), "export PATH=\"$HOME/.local/bin:$PATH\"");
        assert_eq!(path_line(Path::new("/opt/homebrew/bin"), Some(home)), "export PATH=\"/opt/homebrew/bin:$PATH\"");
        assert_eq!(path_line(home, Some(home)), "export PATH=\"$HOME:$PATH\"");
        assert_eq!((profile_file("zsh"), profile_file("bash"), profile_file("sh")), ("~/.zshrc", "~/.bash_profile", "~/.profile"));
        assert_eq!(known_places("claude", Some(home))[0], home.join(".local/bin/claude"));
        assert_eq!(known_places("codex", None), [PathBuf::from("/opt/homebrew/bin/codex"), PathBuf::from("/usr/local/bin/codex")]);
        // MCR-320: Antigravity's file in those folders is `agy`
        assert_eq!(known_places("antigravity", Some(home)), [home.join(".local/bin/agy"), PathBuf::from("/opt/homebrew/bin/agy"), PathBuf::from("/usr/local/bin/agy")]);
        // Review r31: OpenCode's install script puts it in ~/.opencode/bin
        assert!(known_places("opencode", Some(home)).contains(&home.join(".opencode/bin/opencode")));
        assert!(!known_places("claude", Some(home)).iter().any(|p| p.starts_with(home.join(".opencode"))));
    }

    #[cfg(unix)]
    mod runs {
        use super::super::*;
        use std::os::unix::fs::PermissionsExt;
        use std::time::Instant;

        fn script_file(dir: &Path, name: &str, body: &str) -> PathBuf {
            let file = dir.join(name);
            std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file
        }

        /// A stand-in for the login shell, called as `<shell> -l -i -c <script>`:
        /// it prints startup noise, points PATH at `path` and runs the script
        fn fake_shell(dir: &Path, path: &str, before: &str) -> Vec<String> {
            fake_shell_named(dir, "zsh", path, before, "")
        }

        /// The same, named as a shell (the agent line's shell decides functions
        /// and `~`), with commands after the script too
        fn fake_shell_named(dir: &Path, name: &str, path: &str, before: &str, after: &str) -> Vec<String> {
            let shell = script_file(dir, name, &format!("echo 'Last login: Mon'\nprintf 'no newline'\n{before}\nPATH='{path}'\nshift 3\neval \"$1\"\n{after}"));
            let nonce = "n0nce";
            vec![shell.display().to_string(), "-l".into(), "-i".into(), "-c".into(), script(nonce)]
        }

        fn ids(check: &Check) -> Vec<(&str, bool, Option<&str>)> {
            check.agents.iter().map(|f| (f.id, f.path.is_some(), f.version.as_deref())).collect()
        }

        #[test]
        fn found_agents_come_with_their_version_and_the_others_are_missing() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            script_file(&bin, "claude", "echo '2.1.326 (Claude Code)'");
            let argv = fake_shell(dir.path(), &format!("relative:{}:/usr/bin:/bin", bin.display()), "");
            let check = check_with(&argv, "n0nce", "/bin/zsh", None, Duration::from_secs(4), Some(Duration::from_secs(3)));
            assert_eq!(check.checked, Checked::Done);
            assert_eq!(ids(&check), [("claude", true, Some("2.1.326")), ("codex", false, None), ("qwen", false, None), ("antigravity", false, None), ("pi", false, None), ("opencode", false, None)]);
            assert_eq!(check.agents[0].path.as_deref(), Some(bin.join("claude").display().to_string().as_str()));
            assert_eq!((check.shell.as_str(), check.posix), ("zsh", true));
        }

        /// MCR-320: Antigravity is found by its program `agy`, never by a
        /// file named as its id. An optional harness's program is found and
        /// not run: no version, also where the others' are asked (review, 2)
        #[test]
        fn antigravity_is_found_as_agy() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            script_file(&bin, "antigravity", "echo 9.9.9");
            let argv = fake_shell(dir.path(), &format!("{}:/usr/bin:/bin", bin.display()), "");
            let check = check_with(&argv, "n0nce", "/bin/zsh", None, Duration::from_secs(4), Some(Duration::from_secs(3)));
            assert_eq!(check.checked, Checked::Done);
            assert!(!check.ready("antigravity"));
            let ran = dir.path().join("agy-ran");
            script_file(&bin, "agy", &format!("touch '{}'\necho 'agy 1.5.25'", ran.display()));
            script_file(&bin, "claude", "echo '2.1.326 (Claude Code)'");
            let check = check_with(&argv, "n0nce", "/bin/zsh", None, Duration::from_secs(4), Some(Duration::from_secs(3)));
            assert!(check.ready("antigravity"));
            assert_eq!((ids(&check)[0], ids(&check)[3]), (("claude", true, Some("2.1.326")), ("antigravity", true, None)));
            assert!(!ran.exists(), "agy was run by the check");
            assert_eq!(check.agents[3].path.as_deref(), Some(bin.join("agy").display().to_string().as_str()));
        }

        #[test]
        fn the_first_executable_file_on_path_wins() {
            let dir = tempfile::tempdir().unwrap();
            let (a, b, c) = (dir.path().join("a"), dir.path().join("b"), dir.path().join("c"));
            for d in [&a, &b, &c] {
                std::fs::create_dir(d).unwrap();
            }
            // A directory and a file that cannot run do not count
            std::fs::create_dir(a.join("claude")).unwrap();
            std::fs::write(b.join("claude"), "#!/bin/sh\necho 9.9.9\n").unwrap();
            script_file(&c, "claude", "echo 1.0.0");
            let path = format!(":.:{}:{}:{}", a.display(), b.display(), c.display());
            assert_eq!(search(&path, "claude", None), Some(c.join("claude")));
            assert_eq!(search(&path, "codex", None), None);
            assert_eq!(search("", "claude", None), None);
        }

        #[test]
        fn a_shell_that_prints_no_path_gives_no_answer() {
            let dir = tempfile::tempdir().unwrap();
            let argv = fake_shell(dir.path(), "/usr/bin", "exit 0");
            let check = check_with(&argv, "n0nce", "/bin/zsh", None, Duration::from_secs(4), Some(Duration::from_secs(3)));
            assert_eq!(check.checked, Checked::NoAnswer);
            assert_eq!(ids(&check), [("claude", false, None), ("codex", false, None), ("qwen", false, None), ("antigravity", false, None), ("pi", false, None), ("opencode", false, None)]);
            let gone = check_with(&["/nonexistent/shell".to_owned()], "n0nce", "/bin/zsh", None, Duration::from_secs(1), Some(Duration::from_secs(1)));
            assert_eq!(gone.checked, Checked::NoAnswer);
        }

        #[test]
        fn a_slow_shell_times_out_within_its_deadline() {
            let dir = tempfile::tempdir().unwrap();
            // The shell leaves a child behind in its group, then hangs itself
            let pid_file = dir.path().join("pid");
            let argv = fake_shell(dir.path(), "/usr/bin", &format!("echo $$ > '{}'\nsleep 30 &\nsleep 30", pid_file.display()));
            let started = Instant::now();
            let check = check_with(&argv, "n0nce", "/bin/zsh", None, Duration::from_millis(400), Some(Duration::from_secs(1)));
            assert_eq!(check.checked, Checked::Timeout);
            assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
            // Its whole process group is gone: the shell was the group's leader (its pid is the group's id)
            let group: libc::pid_t = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
            assert!(group_gone(group), "process group {group} still has members");
        }

        /// Whether no process of group `group` is left; one reparented to init may take a moment to be reaped
        fn group_gone(group: libc::pid_t) -> bool {
            let until = Instant::now() + Duration::from_secs(2);
            loop {
                // SAFETY: signal 0 only asks whether the group has members
                let alive = unsafe { libc::killpg(group, 0) } == 0;
                if !alive || Instant::now() > until {
                    return !alive;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        #[test]
        fn a_program_counts_only_where_this_account_may_run_it() {
            // Review r4: an execute bit for others is not this account's; access(X_OK) asks as the user
            let dir = tempfile::tempdir().unwrap();
            let mine = script_file(dir.path(), "claude", "echo 2.1.326");
            assert!(executable(&mine));
            std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o614)).unwrap();
            // SAFETY: geteuid only reads the process's id. Root may run any file with an execute bit (review r5)
            if unsafe { libc::geteuid() } != 0 {
                assert!(!executable(&mine), "only the group and others may run it, not its owner");
            }
            assert!(!executable(dir.path()), "a folder is no program");
        }

        #[test]
        fn a_path_line_read_before_the_deadline_counts() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            script_file(&bin, "claude", "echo 2.1.326");
            // The script ran and printed its line, then something keeps the shell from ending
            let argv = fake_shell_named(dir.path(), "zsh", &bin.display().to_string(), "", "/bin/sleep 30");
            let check = check_with(&argv, "n0nce", "/bin/zsh", None, Duration::from_millis(600), Some(Duration::from_secs(3)));
            assert_eq!(check.checked, Checked::Done);
            assert_eq!(ids(&check), [("claude", true, Some("2.1.326")), ("codex", false, None), ("qwen", false, None), ("antigravity", false, None), ("pi", false, None), ("opencode", false, None)]);
            // Good for the menus, but no proof for stopping a running Supervisor (review r4)
            assert!(!check.ended && check.ready("claude") && !surely_found(&check, "claude"));
        }

        #[test]
        fn a_tilde_in_path_is_read_as_home_only_where_the_line_runs_in_bash() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().join("home");
            std::fs::create_dir_all(home.join(".local/bin")).unwrap();
            script_file(&home.join(".local/bin"), "claude", "echo 2.1.326");
            script_file(&home, "codex", "echo 0.172.0");
            // As bash's exec reads them: "~/…" and "~" below HOME, "~user/…" not at all
            assert_eq!(search("~nobody/bin:~/.local/bin", "claude", Some(&home)), Some(home.join(".local/bin/claude")));
            assert_eq!(search("~", "codex", Some(&home)), Some(home.join("codex")));
            assert_eq!(search("~/.local/bin", "claude", None), None);
            assert_eq!(search("~/.local/bin", "claude", Some(Path::new("relative"))), None);
            let path = "~/.local/bin:~:/usr/bin";
            let bash = fake_shell_named(dir.path(), "bash", path, "", "");
            let check = check_with(&bash, "n0nce", "/bin/bash", Some(&home), Duration::from_secs(4), Some(Duration::from_secs(3)));
            assert_eq!(ids(&check), [("claude", true, Some("2.1.326")), ("codex", true, Some("0.172.0")), ("qwen", false, None), ("antigravity", false, None), ("pi", false, None), ("opencode", false, None)]);
            // Every entry is absolute where bash reads it: the menus offer what it found
            assert_eq!(offered_from(&check), Some(vec!["claude", "codex"]));
            // zsh's exec reads "~" in PATH as a folder named "~": nothing is found there
            let zsh = fake_shell_named(dir.path(), "zsh", path, "", "");
            let check = check_with(&zsh, "n0nce", "/bin/zsh", Some(&home), Duration::from_secs(4), Some(Duration::from_secs(3)));
            assert_eq!(ids(&check), [("claude", false, None), ("codex", false, None), ("qwen", false, None), ("antigravity", false, None), ("pi", false, None), ("opencode", false, None)]);
            // ... a folder below the one the line runs in, so the menus cannot tell
            assert!(offered_from(&check).is_none());
        }

        #[test]
        fn a_version_that_hangs_leaves_the_agent_found_without_a_number() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            script_file(&bin, "codex", "sleep 30");
            script_file(&bin, "claude", "echo 'Claude Code, no number'");
            let argv = fake_shell(dir.path(), &bin.display().to_string(), "");
            let started = Instant::now();
            let check = check_with(&argv, "n0nce", "/bin/zsh", None, Duration::from_secs(4), Some(Duration::from_millis(500)));
            assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
            assert_eq!(ids(&check), [("claude", true, None), ("codex", true, None), ("qwen", false, None), ("antigravity", false, None), ("pi", false, None), ("opencode", false, None)]);
        }

        #[test]
        fn a_function_counts_only_where_the_line_runs_in_zsh() {
            let dir = tempfile::tempdir().unwrap();
            // The fake shell prints the function line itself: /bin/sh has no typeset -f
            let argv = fake_shell(dir.path(), "/usr/bin", "printf '\\nAMCR-FN n0nce claude\\n'");
            let check = check_with(&argv, "n0nce", "/bin/zsh", None, Duration::from_secs(4), Some(Duration::from_secs(1)));
            assert!(check.agents[0].function && check.agents[0].path.is_none());
            // The same answer from a shell that is not zsh: bash's exec runs no function
            let bash = dir.path().join("bash");
            std::fs::copy(dir.path().join("zsh"), &bash).unwrap();
            let mut argv = argv;
            argv[0] = bash.display().to_string();
            let check = check_with(&argv, "n0nce", "/bin/bash", None, Duration::from_secs(4), Some(Duration::from_secs(1)));
            assert!(!check.agents[0].function);
        }

        #[test]
        fn an_agent_in_a_known_place_off_path_is_named_with_its_line() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().join("home");
            let bin = dir.path().join("bin");
            std::fs::create_dir_all(home.join(".local/bin")).unwrap();
            std::fs::create_dir(&bin).unwrap();
            script_file(&home.join(".local/bin"), "claude", "echo 2.1.326");
            script_file(&bin, "brew", "exit 0");
            let argv = fake_shell(dir.path(), &format!("{}:/usr/bin:/bin", bin.display()), "");
            let check = check_with(&argv, "n0nce", "/bin/zsh", Some(&home), Duration::from_secs(4), None);
            assert_eq!(check.checked, Checked::Done);
            let claude = &check.agents[0];
            assert!(claude.path.is_none() && claude.version.is_none());
            let elsewhere = claude.elsewhere.clone().unwrap();
            assert_eq!(elsewhere.path, home.join(".local/bin/claude").display().to_string());
            assert_eq!(elsewhere.line, "export PATH=\"$HOME/.local/bin:$PATH\"");
            assert_eq!(check.profile, "~/.zshrc");
            assert!(!check.ready("claude"));
            // brew is on PATH, npm is not: what Install for me may run follows
            let ready = |id: &str| check.installs.iter().find(|o| o.install.id == id).unwrap().ready;
            assert!(ready("claude-brew") && ready("codex-brew") && !ready("codex-npm"));
            assert!(check.installs.iter().all(|o| o.install.system == System::Unix));
            // On PATH it is found there, and nothing is said of elsewhere
            let argv = fake_shell(dir.path(), &format!("{}:/usr/bin", home.join(".local/bin").display()), "");
            let check = check_with(&argv, "n0nce", "/bin/zsh", Some(&home), Duration::from_secs(4), None);
            assert!(check.agents[0].path.is_some() && check.agents[0].elsewhere.is_none() && check.ready("claude"));
            // Without versions none is asked for
            assert!(check.agents[0].version.is_none());
        }

        /// Review 17904 P2-1: an agent found only through a relative PATH
        /// entry (a project's `node_modules/.bin`) is found by a check in the
        /// session's folder, which the shell runs in; not by the card's
        #[test]
        fn a_check_in_the_sessions_folder_finds_what_its_line_would() {
            let dir = tempfile::tempdir().unwrap();
            let project = dunce::canonicalize(dir.path()).unwrap().join("project");
            std::fs::create_dir_all(project.join("node_modules/.bin")).unwrap();
            script_file(&project.join("node_modules/.bin"), "claude", "echo 2.1.326");
            // The fake shell says where it runs: the check's own folder
            let argv = fake_shell_named(dir.path(), "zsh", "node_modules/.bin:/usr/bin:/bin", "pwd > \"$0.cwd\"", "");
            let card = check_with(&argv, "n0nce", "/bin/zsh", None, Duration::from_secs(4), None);
            assert_eq!(card.checked, Checked::Done);
            assert!(!card.ready("claude"));
            // ... so the menus' check, for no folder, does not say Claude Code is missing: it cannot tell (MCR-406 review r1)
            assert!(card.by_folder && offered_from(&card).is_none());
            // A step that stops what runs first wants proof: found, from a check that finished (review r3)
            assert!(!surely_found(&card, "claude") && !surely_found(&Check::unchecked(Checked::Timeout, "zsh".into(), true), "claude"));
            assert_eq!(std::fs::read_to_string(format!("{}.cwd", argv[0])).unwrap().trim(), "/");
            let here = check_in(&argv, "n0nce", "/bin/zsh", None, Some(&project), Duration::from_secs(4), None);
            assert!(here.ready("claude") && surely_found(&here, "claude"), "{here:?}");
            assert_eq!(here.agents[0].path.as_deref(), Some(project.join("node_modules/.bin/claude").display().to_string().as_str()));
            assert_eq!(std::fs::read_to_string(format!("{}.cwd", argv[0])).unwrap().trim(), project.display().to_string());
            // A folder that is gone gives no answer, which never stops a start
            let gone = check_in(&argv, "n0nce", "/bin/zsh", None, Some(&project.join("gone")), Duration::from_secs(4), None);
            assert!(gone.checked != Checked::Done && gone.ready("claude"));
        }

        /// The real check on this machine, by hand: it runs the account's
        /// login shell and the agents' `--version`, as the card would
        #[test]
        #[ignore]
        fn live_check_of_this_machine() {
            let started = Instant::now();
            let check = check();
            eprintln!("{check:?} in {:?}", started.elapsed());
            assert_ne!(check.checked, Checked::NotHere);
        }

        #[test]
        fn a_login_shell_that_is_not_posix_is_named_for_the_card() {
            let dir = tempfile::tempdir().unwrap();
            let argv = fake_shell(dir.path(), "/usr/bin", "");
            let check = check_with(&argv, "n0nce", "/opt/homebrew/bin/fish", None, Duration::from_secs(4), Some(Duration::from_secs(1)));
            assert_eq!((check.shell.as_str(), check.posix), ("fish", false));
            // Its agent lines go to zsh, as a session's do
            assert!(!crate::harness::posix_shell("/usr/local/bin/fish") && crate::harness::posix_shell("/bin/zsh") && crate::harness::posix_shell("/bin/bash"));
        }
    }
}
