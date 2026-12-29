//! Run local Git operations with a deadline and a cap on each output stream.
//!
//! On Unix most operations here only read: plumbing, `config`, `status`,
//! `diff`, `log`. Their Git runs alone (`runs_alone`): it may start no
//! program at all, no filter driver, textconv, external diff, gpg, fsmonitor,
//! hook, alias or Git subcommand, whatever the configuration says when Git
//! reads it. So a driver written into a shared `.git/config` or
//! `info/attributes` after the guards below looked at the configuration
//! cannot run there (MCR-194).
//!
//! So do the steps of a managed worktree that write refs or the index:
//! `update-ref`, `worktree add` (without `-b` and without a checkout),
//! `read-tree` and `checkout-index` (one checkout worker). Git 2.54 runs
//! hooks registered in configuration (`hook.<name>.*`) at ref updates
//! (`reference-transaction`) and index writes (`post-index-change`), and
//! `core.hooksPath` does not reach them (MCR-204): alone, Git cannot start
//! one, and a reference transaction whose hook cannot start is refused.
//!
//! `worktree remove` runs `git status` for Git's own dirty and submodule
//! check, and `worktree add` on a Git older than 2.44 writes the new HEAD
//! through a child (`runs_alone`). They run with the `-c` and `GIT_CONFIG_*`
//! guards only, which disable the filter drivers and hooks the
//! configuration names when the guard reads it. A driver configured between
//! that read and Git's own can still run for them, at a session's end
//! (tracked on MCR-191). Git 2.54's `worktree remove` has no hook event of
//! its own, but its `git status` refreshes the index and, with optional
//! locks on, writes a stat-changed one and fires `post-index-change`: the
//! runner sets `GIT_OPTIONAL_LOCKS=0` and starts no Git without it, its
//! scans included (`capture_git`, reviews 18097 and 18100). Git before 2.54 has no hook in configuration.
//!
//! Windows confines nothing: every operation runs as with the guards only,
//! through Git for Windows' launcher (`git.exe` on PATH), as before. Its
//! confinement and the race above, for filters and hooks, are MCR-191.
//!
//! The system configuration is read as Git reads it (MCR-194: Git for Windows
//! keeps `core.autocrlf=true` there). Whoever can write it can replace Git
//! itself; the name scan sees its filters too, and on Unix the operations
//! that run alone start no program it names.
//!
//! Known limit, failing closed: on Linux, with `core.ignorecase=true` and
//! 4,000 index entries or more, Git builds its name hash with worker threads,
//! which the process limit refuses, and a confined `status` fails (the
//! worktree is kept, the pane shows an error). Tracked on MCR-191.
//!
//! No Git here has the network but one: `fetch_branch` (`git/fetch.rs`),
//! which runs in a repository of its own and never through `run` (MCR-794).

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fmt;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

mod fetch;
mod remote;
#[cfg(all(test, unix))]
pub use fetch::testing;
pub use fetch::{fetch_branch, stop_fetches, tracking, Base};
pub use remote::{origin, project};
pub(crate) use remote::remote_authority;

#[derive(Debug)]
pub enum Error {
    OutputLimit { limit: usize },
    Other(io::Error),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Other(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutputLimit { limit } => write!(f, "Git output exceeds {limit} bytes"),
            Self::Other(error) => write!(f, "Git: {error}"),
        }
    }
}

impl std::error::Error for Error {}

/// No optional lock, so no Git of the runner writes the index unasked.
/// `capture_git` checks the literal setting, not this constant.
const OPTIONAL_LOCKS: (&str, &str) = ("GIT_OPTIONAL_LOCKS", "0");

/// Settings for a Git that runs alone. Linux counts threads against the
/// process limit, and Git treats a failed worker thread as fatal: preloading
/// starts threads from 1,000 index entries, index reading by the core count.
/// Parallel checkout (`checkout.workers`) starts worker processes.
const ALONE: [&str; 6] = [
    "-c",
    "core.preloadIndex=false",
    "-c",
    "index.threads=1",
    "-c",
    "checkout.workers=1",
];

/// Whether the Git of `args` runs alone (MCR-204): on Unix every operation
/// but `worktree remove`, which runs `git status` for Git's own dirty check,
/// and `worktree add` on a Git older than 2.44, which writes the new HEAD
/// through a `git update-ref` or `git symbolic-ref` child. From 2.44 an add
/// without `-b` or a checkout starts no process of its own. Hooks
/// registered in configuration came with 2.54, and the hooks folder is off
/// (`core.hooksPath`), so an older Git runs no hook there. On Windows none.
fn runs_alone(
    args: &[impl AsRef<OsStr>],
    git: &Path,
    deadline: Instant,
) -> Result<bool, Error> {
    #[cfg(unix)]
    {
        let word = |index: usize| args.get(index).map(|word| word.as_ref());
        if word(0) != Some(OsStr::new("worktree")) {
            return Ok(true);
        }
        if word(1) == Some(OsStr::new("remove")) {
            return Ok(false);
        }
        if word(1) == Some(OsStr::new("add")) {
            return Ok(!writes_head_in_a_child(git, deadline)?);
        }
        Ok(true)
    }
    #[cfg(not(unix))]
    {
        let _ = (args, git, deadline);
        Ok(false)
    }
}

/// Whether `git` is older than 2.44, asked of `git version` run alone. A
/// version it cannot read counts as newer: the add then runs alone and fails
/// if it needs a child, rather than run one.
#[cfg(unix)]
fn writes_head_in_a_child(git: &Path, deadline: Instant) -> Result<bool, Error> {
    Ok(version_of(git, Path::new("/"), deadline)?.is_some_and(|v| v < (2, 44)))
}

/// Major and minor version of `git`, from `git version` run alone on Unix;
/// `None` when it fails or cannot be read.
fn version_of(git: &Path, cwd: &Path, deadline: Instant) -> Result<Option<(u32, u32)>, Error> {
    let mut version = local_command(git, cwd);
    version.arg("version");
    #[cfg(unix)]
    confine(&mut version);
    let found = capture_git(version, deadline, 4096)?;
    Ok(found
        .status
        .success()
        .then(|| parse_version(&String::from_utf8_lossy(&found.stdout)))
        .flatten())
}

/// The major and minor version of the Git the runner uses, read from `git
/// version` in `cwd` (an absolute directory); `None` when it cannot be read.
/// The number is the upstream release a build names: Apple's and Git for
/// Windows' builds say which upstream release they are made from
/// (`2.54.0 (Apple Git-157)`, `2.54.0.windows.1`), and a fix backported to
/// an older release counts for nothing here.
pub fn version(cwd: &Path, timeout: Duration) -> Result<Option<(u32, u32)>, Error> {
    #[cfg(test)]
    if let Some(text) = tests::VERSION.with(|version| version.borrow().clone()) {
        return Ok(parse_version(&text));
    }
    if !cwd.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "requires an absolute working directory",
        )
        .into());
    }
    #[cfg(unix)]
    may_run_alone()?;
    // One deadline for the call, taken once, as in `run_from` (MCR-243).
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| io::Error::other("the time limit is out of range"))?;
    let git = git_program(deadline)?;
    version_of(&git, cwd, deadline)
}

/// Callers supply a fixed Git subcommand followed by its arguments. Place user
/// data in operands. Check the exit status before using the output.
///
/// The guards cover the subcommands used so far: plumbing (`rev-parse`,
/// `ls-files`, `ls-tree`, `show-ref`, `merge-base`, `config`, `read-tree`,
/// `checkout-index`, `symbolic-ref`, `check-ref-format`, `update-ref`),
/// `worktree` (`add` without `-b` or a checkout, `remove`, `list`),
/// `status`, `remote -v` (which reads the configuration and runs nothing), and
/// `diff`, `show` and `log`, which also get `--no-ext-diff` and
/// `--no-textconv`. Formats must not use the `%G` signature placeholders, which
/// run the configured gpg program. `blame`, `grep --textconv` and
/// `cat-file --textconv` are not guarded: they would still run a configured
/// textconv program. Add a guard here before calling them.
///
/// On Unix every operation but those `runs_alone` names may start no child
/// process: one that needs a program, or a Git subcommand, fails. So does a
/// `worktree add -b` or one with a checkout: create the branch with
/// `update-ref` and check out with `read-tree` and `checkout-index`.
pub fn run(
    cwd: &Path,
    args: &[impl AsRef<OsStr>],
    timeout: Duration,
    max_output: usize,
) -> Result<Output, Error> {
    run_from(cwd, &[cwd], args, timeout, max_output)
}

/// As `run`, with the filters configured in each folder of `config_from`
/// disabled. For an operation that reaches into another checkout from `cwd`,
/// such as `worktree remove`, which Windows cannot run from inside the folder
/// it deletes.
pub fn run_from(
    cwd: &Path,
    config_from: &[&Path],
    args: &[impl AsRef<OsStr>],
    timeout: Duration,
    max_output: usize,
) -> Result<Output, Error> {
    #[cfg(test)]
    tests::RAN.with(|ran| {
        ran.borrow_mut().push((
            cwd.to_path_buf(),
            args.iter().map(|a| a.as_ref().to_os_string()).collect(),
        ))
    });
    if !cwd.is_absolute() || config_from.iter().any(|dir| !dir.is_absolute()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "requires an absolute working directory",
        )
        .into());
    }
    // Even the guard's own config reads run alone.
    #[cfg(unix)]
    may_run_alone()?;
    // One deadline for the whole call, taken once: the lookup of Git, its
    // check and every Git start get this instant, never a duration, and
    // `capture` checks it right before each spawn.
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| io::Error::other("the time limit is out of range"))?;
    #[cfg(test)]
    if let Some(hook) = tests::BEFORE_RESOLVE.with(|hook| hook.borrow_mut().take()) {
        hook()
    }
    // One Git program for every process of this call: the guard's scans and
    // the operation read the configuration with the same Git.
    let git = git_program(deadline)?;
    let alone = runs_alone(args, &git, deadline)?;
    let mut command = local_command(&git, cwd);
    #[cfg(unix)]
    if alone {
        confine(&mut command);
    }
    if let Some((operation, operands)) = args.split_first() {
        // Worktree checkout and even status/diff can invoke configured filters,
        // and ref and index updates hooks registered in configuration
        // (`hook.<name>.*`, Git 2.54; MCR-204), which `core.hooksPath` does
        // not reach. Inspect only their names, and disable them before
        // running the operation. One registered later still cannot start
        // where Git runs alone.
        let mut filters = BTreeSet::new();
        let mut hooks = BTreeSet::new();
        for dir in config_from {
            let mut config = local_command(&git, dir);
            config.args([
                "config",
                "--name-only",
                "--null",
                "--get-regexp",
                "^(filter|hook)\\.",
            ]);
            #[cfg(unix)]
            confine(&mut config);
            #[cfg(test)]
            if let Some(hook) = tests::BEFORE_SCAN.with(|hook| hook.borrow_mut().take()) {
                hook(deadline)
            }
            let found = capture_git(config, deadline, 64 * 1024)?;
            match found.status.code() {
                Some(0) => {
                    let names = String::from_utf8(found.stdout).map_err(io::Error::other)?;
                    // Git names a hook by what lies between `hook.` and the
                    // last dot, empty for `hook.command`: `hook.enabled`
                    // then disables it.
                    for key in names.split_terminator('\0') {
                        if let Some((name, _)) = key.rsplit_once('.') {
                            if key.starts_with("hook.") {
                                hooks.insert(name.to_owned());
                            } else {
                                filters.insert(name.to_owned());
                            }
                        }
                    }
                }
                Some(1) if found.stderr.is_empty() => {}
                _ => return Err(io::Error::other("cannot inspect Git filter configuration").into()),
            }
        }
        // Keep keys and values separate. Git's -c syntax splits on the first
        // '=' even when it belongs to a filter driver or hook name.
        let mut settings = Vec::new();
        for filter in &filters {
            for (setting, value) in [
                ("clean", ""),
                ("smudge", ""),
                ("process", ""),
                ("required", "false"),
            ] {
                settings.push((format!("{filter}.{setting}"), value));
            }
        }
        for hook in &hooks {
            settings.push((format!("{hook}.enabled"), "false"));
        }
        if !settings.is_empty() {
            for (index, (key, value)) in settings.iter().enumerate() {
                command.env(format!("GIT_CONFIG_KEY_{index}"), key);
                command.env(format!("GIT_CONFIG_VALUE_{index}"), value);
            }
            command.env("GIT_CONFIG_COUNT", settings.len().to_string());
        }
        if alone {
            command.args(ALONE);
        }
        command.arg(operation);
        let operation = operation.as_ref();
        // main_checkout distinguishes Git's "not a git repository" from an unreadable repository.
        if operation == "rev-parse" && operands.iter().any(|arg| arg.as_ref() == "--git-common-dir") {
            command.env("LC_ALL", "C");
        }
        let shows_diff = ["diff", "show", "log"]
            .iter()
            .any(|name| operation == OsStr::new(name));
        if shows_diff {
            command.args(["--no-ext-diff", "--no-textconv"]);
        }
        if shows_diff || operation == OsStr::new("status") {
            // Gitlinks still show a commit difference. Their worktree contents
            // would require a separate config inspection in each submodule.
            command.arg("--ignore-submodules=dirty");
        }
        command.args(operands);
    }
    #[cfg(test)]
    tests::C_LOCALE.with(|seen| seen.set(command.get_envs().any(|(key, value)| key == "LC_ALL" && value == Some(OsStr::new("C")))));
    #[cfg(test)]
    if let Some(mut hook) = tests::BEFORE_RUN.with(|hook| hook.borrow_mut().take()) {
        hook()
    }
    capture_git(command, deadline, max_output)
}

/// Starts a Git of the runner (`local_command`): the one place every Git
/// process starts, its scans and version reads included. It refuses one
/// whose optional locks are not off (review 18100): an unconfined Git
/// (`worktree remove`, every Git on Windows) must not write the index
/// unasked, as an unforced remove's `git status` would and so fire
/// `post-index-change` for a hook registered after the scan (MCR-204).
/// Checked against the literal setting, not the one `local_command` uses.
/// It takes the caller's deadline, the one its call took once (MCR-243),
/// and `capture` checks it right before the spawn.
fn capture_git(command: Command, deadline: Instant, max_output: usize) -> Result<Output, Error> {
    if !command
        .get_envs()
        .any(|(key, value)| key == "GIT_OPTIONAL_LOCKS" && value == Some(OsStr::new("0")))
    {
        return Err(io::Error::other("refuses to run Git with optional locks on").into());
    }
    capture(command, deadline, max_output)
}

/// Refuses credentials the process limit may not bind. Unix exempts user id
/// 0. Linux also exempts a real user id 0 and the capabilities
/// `CAP_SYS_ADMIN` and `CAP_SYS_RESOURCE`, and capabilities belong to the
/// thread: this reads the spawning thread's own status and refuses any real,
/// effective or saved user id 0 and any permitted, effective or ambient
/// capability. On Linux the child also gets `no_new_privs` (`confine`), so a
/// file capability or set-user-id bit adds none.
#[cfg(unix)]
fn may_run_alone() -> io::Result<()> {
    let refuse = |what: &str| {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refuses to run with {what}, where it cannot stop Git from starting programs"),
        ))
    };
    // SAFETY: getuid and geteuid have no preconditions.
    if unsafe { libc::getuid() == 0 || libc::geteuid() == 0 } {
        return refuse("user id 0");
    }
    #[cfg(target_os = "linux")]
    {
        // Run on the thread that spawns Git.
        let status = std::fs::read_to_string("/proc/thread-self/status")?;
        if privileged(&status) != Some(false) {
            return refuse("user id 0 or a Linux capability");
        }
    }
    Ok(())
}

/// Whether a Linux `/proc/.../status` shows a real, effective or saved user
/// id 0, or any permitted, effective or ambient capability. None when the
/// text does not say.
#[cfg(any(target_os = "linux", test))]
fn privileged(status: &str) -> Option<bool> {
    let field = |name: &str| status.lines().find_map(|line| line.strip_prefix(name));
    let ids = field("Uid:")?
        .split_whitespace()
        .take(3)
        .map(|id| id.parse::<u32>().ok())
        .collect::<Option<Vec<_>>>()?;
    if ids.len() != 3 {
        return None;
    }
    let mut capabilities = 0;
    for name in ["CapPrm:", "CapEff:", "CapAmb:"] {
        capabilities |= u64::from_str_radix(field(name)?.trim(), 16).ok()?;
    }
    Some(ids.contains(&0) || capabilities != 0)
}

/// The child may start no other process: with no process allowed for the
/// user, every fork, posix_spawn and (on Linux) thread of the child fails,
/// also after it has run Git. Exempt credentials are refused in
/// `may_run_alone`.
#[cfg(unix)]
fn confine(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: prctl and setrlimit are async-signal-safe and touch only this
    // child.
    unsafe {
        command.pre_exec(|| {
            // No file capability or set-user-id bit takes effect at exec.
            #[cfg(target_os = "linux")]
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            let none = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            if libc::setrlimit(libc::RLIMIT_NPROC, &none) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// The Git program the runner starts.
#[cfg(not(target_os = "macos"))]
fn git_program(_deadline: Instant) -> io::Result<PathBuf> {
    Ok(if cfg!(unix) && Path::new("/usr/bin/git").is_file() {
        "/usr/bin/git"
    } else if cfg!(windows) {
        "git.exe"
    } else {
        "git"
    }
    .into())
}

/// Apple's `xcode-select`, which prints the selected developer folder.
#[cfg(target_os = "macos")]
const XCODE_SELECT: &str = "/usr/bin/xcode-select";

/// The Git program the runner starts on macOS: `usr/bin/git` of the
/// developer folder `xcode-select -p` prints (Xcode's or the Command Line
/// Tools'), after `trusted_git` checked it. Never `/usr/bin/git` or xcrun.
///
/// `/usr/bin/git` is a stub that finds the real Git through xcrun, and with
/// Xcode selected and git missing from xcrun's per-user cache it starts
/// `xcodebuild`, a start the process limit refuses (MCR-194 c17662). xcrun
/// also takes that cache, `$(getconf DARWIN_USER_TEMP_DIR)xcrun_db`, at face
/// value: an entry written there chooses the program the stub and `xcrun
/// --find git` run (MCR-243, where a sandboxed Codex session could write
/// it). `xcrun --no-cache` reads no cache, but then runs `xcodebuild -find`
/// on every call, 3.5 to 4.9 s with Xcode selected (measured 5 Dec 2026), so
/// the runner asks `xcode-select -p` instead (about 20 ms): it reads the
/// root-owned `/var/db/xcode_select_link`, `DEVELOPER_DIR` or the default
/// locations, and no per-user cache. Git lives in the developer folder's
/// `usr/bin` with Xcode and with the Command Line Tools alike.
///
/// The lookup is a fixed system program run in `/`, with the runner's
/// cleaned environment; it reads no repository and no Git configuration.
/// The lookup and the check use the call's deadline, which the caller took
/// once; with none left nothing starts, the lookup included. No developer
/// folder, or a Git that fails the check, refuses the call with the
/// reason: nothing runs, alone or not, and no
/// other Git is tried (a Git from PATH, such as Homebrew's, is the user's to
/// replace). On a Mac without developer tools the runner has no Git, as
/// before: `xcode-select --install` gives it one.
#[cfg(target_os = "macos")]
fn git_program(deadline: Instant) -> io::Result<PathBuf> {
    if Instant::now() >= deadline {
        return Err(timed_out());
    }
    #[cfg(test)]
    let selected = tests::SELECTED.with(|selected| selected.borrow_mut().take());
    #[cfg(not(test))]
    let selected = None;
    let developer = match selected {
        Some(developer) => developer,
        None => selected_developer(deadline)?,
    };
    #[cfg(test)]
    let stall = tests::STALL.with(|stall| stall.borrow_mut().take());
    // The check reads the developer tools' volume, which can stall: the
    // call waits for it only until its deadline.
    in_time(deadline, &CHECKS, move || {
        #[cfg(test)]
        if let Some(stall) = stall {
            stall()
        }
        trusted_git(&developer, &Host)
    })?
    .map_err(|why| io::Error::other(format!("refuses the developer tools' Git: {why}")))
}

/// The developer folder `xcode-select -p` prints, asked before `deadline`.
#[cfg(target_os = "macos")]
fn selected_developer(deadline: Instant) -> io::Result<PathBuf> {
    use std::os::unix::process::CommandExt;
    let none = || {
        io::Error::other(
            "cannot find the developer tools' Git: no developer folder is selected (xcode-select -p failed)",
        )
    };
    let mut ask = Command::new(XCODE_SELECT);
    strip_git_env(&mut ask);
    #[cfg(test)]
    tests::TEST_ENV.with(|vars| {
        for (name, value) in vars.borrow().iter() {
            ask.env(name, value);
        }
    });
    ask.arg("-p").current_dir("/").process_group(0);
    let found = match capture(ask, deadline, 4096) {
        Ok(found) => found,
        Err(Error::Other(error)) if error.kind() == io::ErrorKind::TimedOut => {
            return Err(timed_out())
        }
        Err(_) => return Err(none()),
    };
    let text = String::from_utf8(found.stdout).map_err(|_| none())?;
    let developer = Path::new(text.strip_suffix('\n').ok_or_else(none)?);
    if !found.status.success()
        || developer.as_os_str().is_empty()
        || developer.to_string_lossy().contains('\n')
        || !developer.is_absolute()
    {
        return Err(none());
    }
    Ok(developer.to_path_buf())
}

/// How many identity checks may be outstanding in this process, finished
/// or not: a check left behind on a stalled volume keeps its place until
/// its work and its one send end, which is before the OS thread's teardown.
#[cfg(target_os = "macos")]
static CHECKS: Places = Places::new(8);

/// A count of places, taken without waiting.
#[cfg(target_os = "macos")]
struct Places {
    taken: std::sync::atomic::AtomicUsize,
    limit: usize,
}

/// One taken place, given back when dropped.
#[cfg(target_os = "macos")]
struct Place(&'static Places);

#[cfg(target_os = "macos")]
impl Places {
    const fn new(limit: usize) -> Self {
        Places {
            taken: std::sync::atomic::AtomicUsize::new(0),
            limit,
        }
    }

    /// A place, or an error when all are taken.
    fn take(&'static self) -> io::Result<Place> {
        use std::sync::atomic::Ordering::SeqCst;
        self.taken
            .try_update(SeqCst, SeqCst, |taken| (taken < self.limit).then_some(taken + 1))
            .map(|_| Place(self))
            .map_err(|_| {
                io::Error::other(
                    "too many checks of the developer tools' Git are still waiting for the file system",
                )
            })
    }
}

#[cfg(target_os = "macos")]
impl Drop for Place {
    fn drop(&mut self) {
        self.0.taken.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// `work`'s result if it comes before `deadline`, else a time-out error;
/// with no time left, nothing starts. The work runs on a thread of its own,
/// which holds a place of `places` until the work and its one send end;
/// with none free it fails at once and starts no thread (what the caller
/// ran before, such as the `xcode-select` lookup, has run). When the time
/// runs out, that thread is left to finish, holding only what `work` owns,
/// and its result is dropped: nothing keeps it for a later call.
#[cfg(target_os = "macos")]
fn in_time<T: Send + 'static>(
    deadline: Instant,
    places: &'static Places,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<T> {
    if Instant::now() >= deadline {
        return Err(timed_out());
    }
    let place = places.take()?;
    // One slot, so the late thread's send never blocks
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    // A failed spawn drops the closure, and the place with it
    thread::Builder::new().spawn(move || {
        let _place = place;
        let _ = send.send(work());
    })?;
    by_deadline(deadline, &receive)
}

/// What `receive` gives before `deadline`: it waits only for the time left
/// now, and a value it has at the deadline or later, even one queued
/// earlier, is a time-out.
#[cfg(target_os = "macos")]
fn by_deadline<T>(deadline: Instant, receive: &std::sync::mpsc::Receiver<T>) -> io::Result<T> {
    use std::sync::mpsc::RecvTimeoutError;
    let got = receive.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    if Instant::now() >= deadline {
        return Err(timed_out());
    }
    got.map_err(|error| match error {
        RecvTimeoutError::Timeout => timed_out(),
        RecvTimeoutError::Disconnected => io::Error::other("the check of Git stopped"),
    })
}

/// What `trusted_git` reads of one path, without following a link.
#[cfg(any(target_os = "macos", all(test, unix)))]
#[derive(Clone, Copy, Debug)]
struct Entry {
    kind: Kind,
    uid: u32,
    gid: u32,
    mode: u32,
    /// Any extended ACL entry, allow or deny
    acl: bool,
}

#[cfg(any(target_os = "macos", all(test, unix)))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    File,
    Folder,
    Other,
}

/// The file system as `trusted_git` sees it: the host's, or a test's.
#[cfg(any(target_os = "macos", all(test, unix)))]
trait Files {
    /// The path with every link resolved.
    fn canonical(&self, path: &Path) -> io::Result<PathBuf>;
    fn entry(&self, path: &Path) -> io::Result<Entry>;
}

/// macOS's `admin` group, which may write `/Applications`.
#[cfg(any(target_os = "macos", all(test, unix)))]
const ADMIN_GID: u32 = 80;

/// `developer`'s `usr/bin/git`, if only root can change what runs there
/// (MCR-243): with every link resolved it is still `usr/bin/git` of that
/// folder, it is a regular file, and it and every folder above it are owned
/// by root, writable by neither group nor others, and carry no ACL. One
/// exception: macOS makes `/Applications` writable by the `admin` group,
/// where Xcode lives; an admin can replace Xcode there, but a sandboxed
/// session cannot write it. Any ACL entry refuses, whatever it grants: the
/// developer folders carry none. The path returned, the canonical one, is
/// the one the runner starts, and never `/usr/bin/git`. The error is the
/// reason, with its path. This trusts the local tool installation: nothing
/// pins the file until exec, so root and an unsandboxed admin are trusted
/// through every later spawn, and the stub is known by its canonical path
/// only, not by device and inode.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn trusted_git(developer: &Path, files: &impl Files) -> Result<PathBuf, String> {
    let named = developer.join("usr/bin/git");
    let shown = |path: &Path, error: io::Error| format!("{}: {error}", path.display());
    let folder = files.canonical(developer).map_err(|e| shown(developer, e))?;
    let git = files.canonical(&named).map_err(|e| shown(&named, e))?;
    if !git.is_absolute() || git != folder.join("usr/bin/git") {
        return Err(format!(
            "{} leads to {}, not to usr/bin/git of {}",
            named.display(),
            git.display(),
            folder.display()
        ));
    }
    // Invariant: never the system's `/usr/bin/git`, Apple's stub, which
    // runs what xcrun's per-user cache names. A developer folder that
    // resolves to `/` leads there and passes every check below.
    if git == Path::new("/usr/bin/git") {
        return Err(format!(
            "{} is the system's /usr/bin/git, which finds Git through xcrun",
            named.display()
        ));
    }
    for (at, path) in git.ancestors().enumerate() {
        let entry = files.entry(path).map_err(|e| shown(path, e))?;
        let shown = path.display();
        let (kind, what) = if at == 0 {
            (Kind::File, "a regular file")
        } else {
            (Kind::Folder, "a folder")
        };
        if entry.kind != kind {
            return Err(format!("{shown} is not {what}"));
        }
        if entry.uid != 0 {
            return Err(format!("{shown} is not owned by root"));
        }
        if entry.mode & 0o002 != 0 {
            return Err(format!("{shown} is writable by others"));
        }
        if entry.mode & 0o020 != 0 && !(path == Path::new("/Applications") && entry.gid == ADMIN_GID) {
            return Err(format!("{shown} is writable by its group"));
        }
        if entry.acl {
            return Err(format!("{shown} has an access control list"));
        }
    }
    Ok(git)
}

/// The host's file system.
#[cfg(target_os = "macos")]
struct Host;

#[cfg(target_os = "macos")]
impl Files for Host {
    fn canonical(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }

    fn entry(&self, path: &Path) -> io::Result<Entry> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(path)?;
        let kind = if meta.file_type().is_file() {
            Kind::File
        } else if meta.file_type().is_dir() {
            Kind::Folder
        } else {
            Kind::Other
        };
        Ok(Entry {
            kind,
            uid: meta.uid(),
            gid: meta.gid(),
            mode: meta.mode(),
            acl: has_acl(path)?,
        })
    }
}

/// Whether `path` itself (a link is not followed) carries an extended ACL
/// entry of any kind. An error other than "no ACL" is returned, so the
/// check fails closed.
#[cfg(target_os = "macos")]
fn has_acl(path: &Path) -> io::Result<bool> {
    use std::ffi::{c_char, c_int, c_void, CString};
    use std::os::unix::ffi::OsStrExt;
    // <sys/acl.h>
    const ACL_TYPE_EXTENDED: c_int = 0x0000_0100;
    extern "C" {
        fn acl_get_link_np(path: *const c_char, kind: c_int) -> *mut c_void;
        fn acl_free(object: *mut c_void) -> c_int;
    }
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: a NUL-terminated path; the ACL returned is freed below.
    let acl = unsafe { acl_get_link_np(path.as_ptr(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        let error = io::Error::last_os_error();
        // ENOENT: the file, just read by the caller, has no ACL
        return match error.raw_os_error() {
            Some(libc::ENOENT) => Ok(false),
            _ => Err(error),
        };
    }
    // SAFETY: `acl` is a live ACL from acl_get_link_np, freed once.
    let any = unsafe { has_entry(acl) };
    // SAFETY: as above
    unsafe { acl_free(acl) };
    any
}

/// Whether the ACL `acl` has an entry.
///
/// # Safety
/// `acl` is a live ACL of the system's ACL functions.
#[cfg(target_os = "macos")]
unsafe fn has_entry(acl: *mut std::ffi::c_void) -> io::Result<bool> {
    use std::ffi::{c_int, c_void};
    // <sys/acl.h>
    const ACL_FIRST_ENTRY: c_int = 0;
    extern "C" {
        fn acl_get_entry(acl: *mut c_void, entry_id: c_int, entry: *mut *mut c_void) -> c_int;
        fn acl_valid(acl: *mut c_void) -> c_int;
    }
    let mut entry = std::ptr::null_mut();
    let got = acl_get_entry(acl, ACL_FIRST_ENTRY, &mut entry);
    let error = io::Error::last_os_error();
    // Asked only when there is no first entry, after the error was taken
    let valid = got != 0 && acl_valid(acl) == 0;
    first_entry(got, error, valid)
}

/// What `acl_get_entry(acl, ACL_FIRST_ENTRY, _)` returning `got` with
/// `error` says, `valid` being whether `acl_valid` accepts the ACL. macOS
/// fails with EINVAL both on an ACL without entries and on one that is not
/// valid: only the first is "no entry". Any other result is an error, so
/// the check fails closed.
#[cfg(target_os = "macos")]
fn first_entry(got: std::ffi::c_int, error: io::Error, valid: bool) -> io::Result<bool> {
    match got {
        0 => Ok(true),
        -1 if valid && error.raw_os_error() == Some(libc::EINVAL) => Ok(false),
        -1 => Err(error),
        _ => Err(io::Error::other(format!("acl_get_entry returned {got}"))),
    }
}

/// Major and minor version from `git version` output, such as `git version
/// 2.54.0 (Apple Git-157)` or `git version 2.54.0.windows.1`.
pub(crate) fn parse_version(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().strip_prefix("git version ")?.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// A commit id means that commit, whatever `refs/replace` puts in its place.
pub(crate) const NO_REPLACE: (&str, &str) = ("GIT_NO_REPLACE_OBJECTS", "1");

fn local_command(executable: &Path, cwd: &Path) -> Command {
    let no_hooks = if cfg!(windows) {
        "core.hooksPath=NUL"
    } else {
        "core.hooksPath=/dev/null"
    };
    let mut command = Command::new(executable);
    // Inherited Git variables can redirect an operation away from its working directory,
    // add configuration, or send traces to a file.
    strip_git_env(&mut command);
    command
        .args([
            "--no-pager",
            "-c",
            no_hooks,
            "-c",
            "core.fsmonitor=false",
            "-c",
            "credential.helper=",
            "-c",
            "diff.external=",
            "-c",
            "status.submoduleSummary=false",
            "-c",
            "submodule.recurse=false",
            // A signed commit in log or show would run the configured gpg program.
            "-c",
            "log.showSignature=false",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        // Load-bearing for MCR-204: an unforced `worktree remove` runs
        // unconfined and starts `git status`, which with optional locks on
        // refreshes and writes the index and so fires `post-index-change`.
        // Every Git start checks it (`capture_git`).
        .env(OPTIONAL_LOCKS.0, OPTIONAL_LOCKS.1)
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        // A planted refs/replace/<commit> would fill a checkout with other files while its HEAD
        // and its status look right (MCR-794).
        .env(NO_REPLACE.0, NO_REPLACE.1)
        .current_dir(cwd);
    // Last, so a test can also replace a setting above.
    #[cfg(test)]
    tests::TEST_ENV.with(|vars| {
        for (name, value) in vars.borrow().iter() {
            command.env(name, value);
        }
    });
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn strip_git_env(command: &mut Command) {
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
}

/// Runs `command` until `deadline`, an instant, not a duration: the time
/// left is read right before the spawn, so a caller held up on its way
/// here (review 18565) starts nothing once the deadline has passed. Every
/// wait after the spawn, and the kill when it runs out, is timed from the
/// same deadline.
fn capture(mut command: Command, deadline: Instant, max_output: usize) -> Result<Output, Error> {
    let budget = deadline.saturating_duration_since(Instant::now());
    if budget.is_zero() {
        return Err(timed_out().into());
    }
    #[cfg(test)]
    tests::BUDGETS.with(|budgets| budgets.borrow_mut().push((command.get_program().to_os_string(), budget)));
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Drain both pipes concurrently. Each reader keeps at most max_output + 1 bytes.
    let stdout = read_pipe(child.stdout.take().unwrap(), max_output);
    let stderr = read_pipe(child.stderr.take().unwrap(), max_output);
    let result = (|| {
        let (mut stdout, mut stderr) = (Some(stdout), Some(stderr));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        while stdout.is_some() || stderr.is_some() {
            if stdout.as_ref().is_some_and(thread::JoinHandle::is_finished) {
                out = stdout
                    .take()
                    .unwrap()
                    .join()
                    .map_err(|_| io::Error::other("stdout reader failed"))??;
            }
            if stderr.as_ref().is_some_and(thread::JoinHandle::is_finished) {
                err = stderr
                    .take()
                    .unwrap()
                    .join()
                    .map_err(|_| io::Error::other("stderr reader failed"))??;
            }
            if stdout.is_some() || stderr.is_some() {
                pause(deadline)?;
            }
        }
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Output {
                    status,
                    stdout: out,
                    stderr: err,
                });
            }
            pause(deadline)?;
        }
    })();
    if result.is_err() {
        stop(&mut child);
    }
    result
}

fn read_pipe(
    pipe: impl Read + Send + 'static,
    limit: usize,
) -> thread::JoinHandle<Result<Vec<u8>, Error>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.take((limit as u64).saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Err(Error::OutputLimit { limit });
        }
        Ok(bytes)
    })
}

fn pause(deadline: Instant) -> io::Result<()> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(timed_out());
    }
    thread::sleep(remaining.min(Duration::from_millis(5)));
    Ok(())
}

fn timed_out() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "command timed out")
}

fn stop(child: &mut Child) {
    #[cfg(unix)]
    // Git can run child processes that inherit the output pipes.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
pub mod tests {
    use super::*;

    thread_local! {
        pub static C_LOCALE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// The folder and arguments of each run on this thread.
        pub static RAN: std::cell::RefCell<Vec<(std::path::PathBuf, Vec<std::ffi::OsString>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    thread_local! {
        /// Runs once, after the guards read the configuration and before Git
        /// runs the operation.
        pub static BEFORE_RUN: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };
        /// Runs once, after the call took its deadline and before it looks
        /// up the Git program, as a thread descheduled there would.
        pub static BEFORE_RESOLVE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
        /// Runs once, right before the guard's first configuration scan,
        /// with the call's deadline, as a thread descheduled there would.
        pub static BEFORE_SCAN: std::cell::RefCell<Option<Scan>> = const { std::cell::RefCell::new(None) };
        /// Each process `capture` started on this thread, in order: its
        /// program and the time it had left, read right before its spawn.
        pub static BUDGETS: std::cell::RefCell<Vec<(std::ffi::OsString, Duration)>> = const { std::cell::RefCell::new(Vec::new()) };
        /// Variables for the runner's Git (and, on macOS, its lookup) on this
        /// thread: `GIT_CONFIG_SYSTEM` and `GIT_CONFIG_GLOBAL`, so a test does
        /// not read the person's own files, or `DEVELOPER_DIR`.
        pub static TEST_ENV: std::cell::RefCell<Vec<(&'static str, std::path::PathBuf)>> = const { std::cell::RefCell::new(Vec::new()) };
        /// `git version` output that `version` reads instead of asking Git.
        pub static VERSION: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    }

    #[cfg(target_os = "macos")]
    thread_local! {
        /// Runs once inside the identity check of this thread's next call
        /// that reaches it, before the check, as a stalled developer tools'
        /// volume would.
        pub static STALL: std::cell::RefCell<Option<Box<dyn FnOnce() + Send>>> = const { std::cell::RefCell::new(None) };
        /// The developer folder this thread's next call takes instead of
        /// asking `xcode-select`.
        pub static SELECTED: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    }

    /// A `BEFORE_SCAN` hook, given the call's deadline.
    pub type Scan = Box<dyn FnOnce(Instant)>;

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// How long a test waits for what must happen, independent of the
    /// budgets under test; a held worker also gives up after it.
    #[cfg(target_os = "macos")]
    const WATCHDOG: Duration = Duration::from_secs(60);

    /// How often a test tries a call that ran out of time before the step
    /// it tests was admitted, doubling the budget each time: a pause there
    /// of up to 2^7 times the first budget is outgrown.
    #[cfg(target_os = "macos")]
    const ATTEMPTS: u32 = 8;

    /// Git as a person would run it, outside the runner, without the
    /// person's own global or system configuration.
    pub fn raw(cwd: &Path, args: &[&str]) -> Output {
        let mut command = Command::new("git");
        strip_git_env(&mut command);
        command
            .current_dir(cwd)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(args)
            .output()
            .unwrap()
    }

    /// Git as a person would run it with `system` as the system configuration.
    fn raw_system(cwd: &Path, system: &Path, args: &[&str]) -> Output {
        let mut command = Command::new("git");
        strip_git_env(&mut command);
        command
            .current_dir(cwd)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_CONFIG_SYSTEM", system)
            .args(args)
            .output()
            .unwrap()
    }

    /// Git as a person would run it with `system` and `global` as its
    /// configuration files, and none of this process's `GIT_*` variables
    /// (`GIT_DIR`, `GIT_CONFIG_PARAMETERS` and the like), so it stays in
    /// `cwd`'s repository and its fixture's settings (review 18097).
    pub fn raw_with(cwd: &Path, system: &Path, global: &Path, args: &[&str]) -> Output {
        let mut command = Command::new("git");
        strip_git_env(&mut command);
        command
            .current_dir(cwd)
            .env("GIT_CONFIG_GLOBAL", global)
            .env("GIT_CONFIG_SYSTEM", system)
            .args(args)
            .output()
            .unwrap()
    }

    fn ok(output: Output) -> String {
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn committed(repo: &Path, files: &[(&str, &str)]) {
        ok(run(repo, &["init", "-q"], TIMEOUT, 4096).unwrap());
        for (name, text) in files {
            std::fs::write(repo.join(name), text).unwrap();
            ok(run(repo, &["add", "--", name], TIMEOUT, 4096).unwrap());
        }
        ok(raw(
            repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "-qm",
                "fixture",
            ],
        ));
    }

    /// The runner's Git on this thread reads `system` as its system
    /// configuration and `global` as its global one, until the guard drops.
    pub fn config_files(system: &Path, global: &Path) -> TestEnv {
        test_env(vec![
            ("GIT_CONFIG_SYSTEM", system.to_path_buf()),
            ("GIT_CONFIG_GLOBAL", global.to_path_buf()),
        ])
    }

    /// These variables for the runner on this thread, until the guard drops.
    pub fn test_env(vars: Vec<(&'static str, std::path::PathBuf)>) -> TestEnv {
        TEST_ENV.with(|env| *env.borrow_mut() = vars);
        TestEnv
    }

    pub struct TestEnv;

    impl Drop for TestEnv {
        fn drop(&mut self) {
            TEST_ENV.with(|env| env.borrow_mut().clear());
        }
    }

    /// MCR-194 c17662: with Xcode selected and `git` missing from xcrun's
    /// per-user cache, Apple's `/usr/bin/git` starts `xcodebuild` to find
    /// the real Git, which the process limit refuses: a confined stub exits
    /// 71 and every call failed at its filter scan. Each case starts from a
    /// new, empty cache file, the second with the cache off as well; the
    /// confined calls and an unconfined one must work. The runner starts the
    /// developer folder's Git itself (MCR-243), so no cache is involved.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_cold_xcrun_cache_does_not_stop_the_runner() {
        // A cold lookup runs xcodebuild, about 1.6 s.
        const SLOW: Duration = Duration::from_secs(30);
        for nocache in [false, true] {
            let fixture = tempfile::tempdir().unwrap();
            let db = fixture.path().join("xcrun_db");
            std::fs::write(&db, "").unwrap();
            let mut vars = vec![("xcrun_db", db)];
            if nocache {
                vars.push(("xcrun_nocache", "1".into()));
            }
            let _env = test_env(vars);
            let repo = fixture.path().join("repo");
            std::fs::create_dir(&repo).unwrap();
            let git = |args: &[&str]| run(&repo, args, SLOW, 4096).unwrap();
            ok(git(&["init", "-q"]));
            assert_eq!(ok(git(&["rev-parse", "--git-dir"])), ".git\n", "{nocache}");
            assert_eq!(ok(git(&["status", "--porcelain"])), "", "{nocache}");
            assert!(
                ok(git(&["worktree", "list", "--porcelain"])).starts_with("worktree "),
                "{nocache}"
            );
        }
    }

    /// A developer folder without Git refuses the call with the reason, the
    /// operation's included: nothing runs, neither alone nor unconfined.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_git_that_cannot_be_found_refuses_the_call() {
        let fixture = tempfile::tempdir().unwrap();
        let missing = fixture.path().join("missing");
        let _env = test_env(vec![("DEVELOPER_DIR", missing.clone())]);
        for args in [&["init", "-q"][..], &["worktree", "list"][..]] {
            let error = run(fixture.path(), args, TIMEOUT, 4096).unwrap_err().to_string();
            assert!(
                error.starts_with(&format!(
                    "Git: refuses the developer tools' Git: {}: ",
                    missing.display()
                )),
                "{args:?}: {error}"
            );
        }
        assert!(!fixture.path().join(".git").exists());
    }

    /// MCR-243: a Git in a developer folder the user can write is refused
    /// before it runs, here a program that would leave a mark.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_git_the_user_can_replace_never_runs() {
        use std::os::unix::fs::PermissionsExt;
        let fixture = tempfile::tempdir().unwrap();
        let developer = fixture.path().join("Developer");
        std::fs::create_dir_all(developer.join("usr/bin")).unwrap();
        let mark = fixture.path().join("ran");
        let git = developer.join("usr/bin/git");
        std::fs::write(&git, format!("#!/bin/sh\necho ran > '{}'\n", mark.display())).unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _env = test_env(vec![("DEVELOPER_DIR", developer)]);
        let repo = fixture.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let error = run(&repo, &["init", "-q"], TIMEOUT, 4096).unwrap_err().to_string();
        let canonical = std::fs::canonicalize(&git).unwrap();
        assert_eq!(
            error,
            format!(
                "Git: refuses the developer tools' Git: {} is not owned by root",
                canonical.display()
            )
        );
        assert!(!mark.exists() && !repo.join(".git").exists());
    }

    /// MCR-243: the runner's calls make no blocking read of xcrun's
    /// per-user cache, whose entries choose what `/usr/bin/git` and `xcrun
    /// --find` run, and leave the file in place. A lookup through xcrun,
    /// even with `--no-cache`, writes the file the `xcrun_db` variable
    /// names. Here that file is a FIFO without a writer: an open for reading
    /// without `O_NONBLOCK`, by any process, waits for one, which the test
    /// sees (it can open it for writing then), and at the end the path must
    /// still be the same FIFO. Not seen: an `O_NONBLOCK` open, a `stat`, a
    /// failed non-blocking open for writing, or a replacement undone before
    /// the end.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_runner_reads_and_writes_no_xcrun_cache() {
        use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
        let fixture = tempfile::tempdir().unwrap();
        let db = fixture.path().join("xcrun_db");
        let fifo = std::ffi::CString::new(db.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a NUL-terminated path
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let inode = std::fs::symlink_metadata(&db).unwrap().ino();
        let repo = fixture.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let (done, result) = std::sync::mpsc::channel();
        {
            let (db, repo) = (db.clone(), repo.clone());
            thread::spawn(move || {
                let _env = test_env(vec![("xcrun_db", db)]);
                let first = run(&repo, &["init", "-q"], TIMEOUT, 4096).map(ok);
                let _ = done.send((first, run(&repo, &["status", "--porcelain"], TIMEOUT, 4096).map(ok)));
            });
        }
        let start = Instant::now();
        let mut finished = None;
        while finished.is_none() && start.elapsed() < 4 * TIMEOUT {
            // Succeeds only while a reader has the FIFO open or waits for a writer
            let reader = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&db);
            assert!(reader.is_err(), "the cache was opened for reading");
            finished = result.recv_timeout(Duration::from_millis(5)).ok();
        }
        let (first, second) = finished.expect("the runner did not finish");
        first.unwrap();
        assert_eq!(second.unwrap(), "");
        let meta = std::fs::symlink_metadata(&db).unwrap();
        assert!(meta.file_type().is_fifo() && meta.ino() == inode, "the cache was replaced");
    }

    /// The selected developer tools' Git passes the check on this Mac, by
    /// its canonical path, inside the folder `xcode-select -p` prints.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_selected_developer_tools_git_is_trusted() {
        use std::os::unix::process::CommandExt;
        let git = git_program(Instant::now() + TIMEOUT).unwrap();
        let mut ask = Command::new(XCODE_SELECT);
        ask.arg("-p").process_group(0);
        let selected = capture(ask, Instant::now() + TIMEOUT, 4096).unwrap();
        assert!(selected.status.success(), "{selected:?}");
        let folder = std::fs::canonicalize(String::from_utf8(selected.stdout).unwrap().trim_end()).unwrap();
        assert_eq!(git, folder.join("usr/bin/git"));
        assert_eq!(git, std::fs::canonicalize(&git).unwrap());
    }

    /// MCR-243 reviews 18243 and 18287: the identity check reads the
    /// developer tools' volume, which can stall; the call still ends, as a
    /// time-out, while the check is held. The developer folder is given, so
    /// the call reaches the check; the check says it started and waits for
    /// the test, or for the watchdog, which it records: a call that waited
    /// for it ends only after the watchdog. A call that ran out of time
    /// before the check was admitted (a pause before admission, review
    /// 18336) is tried again with twice the budget; the assertions hold for
    /// the one that entered.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_stalled_identity_check_keeps_the_deadline() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc::{channel, RecvTimeoutError};
        use std::sync::Arc;
        let fixture = tempfile::tempdir().unwrap();
        for attempt in 0..ATTEMPTS {
            let (entered, entry) = channel();
            let (release, held) = channel::<()>();
            let gave_up = Arc::new(AtomicBool::new(false));
            let watchdog = gave_up.clone();
            SELECTED.with(|selected| *selected.borrow_mut() = Some(fixture.path().to_path_buf()));
            STALL.with(|stall| {
                *stall.borrow_mut() = Some(Box::new(move || {
                    let _ = entered.send(());
                    if let Err(RecvTimeoutError::Timeout) = held.recv_timeout(WATCHDOG) {
                        watchdog.store(true, Ordering::SeqCst);
                    }
                }))
            });
            let budget = Duration::from_millis(250) * 2u32.pow(attempt);
            let error = run(fixture.path(), &["init", "-q"], budget, 4096).unwrap_err();
            // Hooks the call did not reach go, so a check never admitted
            // drops its sender
            SELECTED.with(|selected| selected.borrow_mut().take());
            STALL.with(|stall| stall.borrow_mut().take());
            match entry.recv_timeout(WATCHDOG) {
                Ok(()) => {}
                Err(RecvTimeoutError::Disconnected) => continue,
                Err(RecvTimeoutError::Timeout) => panic!("an admitted identity check did not start"),
            }
            assert!(!gave_up.load(Ordering::SeqCst), "the call waited for the held check");
            drop(release);
            assert!(matches!(&error, Error::Other(error) if error.kind() == io::ErrorKind::TimedOut), "{error}");
            assert!(!fixture.path().join(".git").exists());
            return;
        }
        panic!("the identity check did not start");
    }

    /// MCR-243 review 18336: the call's deadline is taken once. A lookup of
    /// Git that is reached after it (the thread was descheduled, or an
    /// already-spent deadline is passed) fails as a time-out before it
    /// starts anything: neither `xcode-select` nor the identity check, so
    /// the developer folder and the stall given for the call stay unused.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_lookup_after_the_deadline_starts_nothing() {
        let fixture = tempfile::tempdir().unwrap();
        let given = || {
            SELECTED.with(|selected| *selected.borrow_mut() = Some(fixture.path().to_path_buf()));
            STALL.with(|stall| *stall.borrow_mut() = Some(Box::new(|| {})));
        };
        let untouched = || {
            let selected = SELECTED.with(|selected| selected.borrow_mut().take()).is_some();
            let stall = STALL.with(|stall| stall.borrow_mut().take()).is_some();
            selected && stall
        };
        given();
        let error = git_program(Instant::now()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(untouched(), "an expired deadline started the lookup");
        given();
        BEFORE_RESOLVE.with(|hook| *hook.borrow_mut() = Some(Box::new(|| thread::sleep(Duration::from_millis(100)))));
        let error = run(fixture.path(), &["init", "-q"], Duration::from_millis(50), 4096).unwrap_err();
        assert!(BEFORE_RESOLVE.with(|hook| hook.borrow().is_none()));
        assert!(matches!(&error, Error::Other(error) if error.kind() == io::ErrorKind::TimedOut), "{error}");
        assert!(untouched(), "the lookup got a budget of its own after the call's deadline");
        assert!(!fixture.path().join(".git").exists());
    }

    /// MCR-243 reviews 18336 and 18565: what the lookup and the check
    /// spend is gone from the rest of the call: each Git start gets only
    /// what is left of the call's one deadline. The budgets are those
    /// `capture` read right before each spawn, not what the caller meant to
    /// pass.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_lookup_leaves_the_operation_only_the_rest() {
        const SPENT: Duration = Duration::from_millis(300);
        let fixture = tempfile::tempdir().unwrap();
        BUDGETS.with(|budgets| budgets.borrow_mut().clear());
        STALL.with(|stall| *stall.borrow_mut() = Some(Box::new(|| thread::sleep(SPENT))));
        ok(run(fixture.path(), &["init", "-q"], TIMEOUT, 4096).unwrap());
        assert!(STALL.with(|stall| stall.borrow().is_none()), "the check did not run");
        let budgets = git_budgets();
        // The filter scan, then the operation
        assert_eq!(budgets.len(), 2, "{budgets:?}");
        assert!(budgets.iter().all(|&budget| budget <= TIMEOUT - SPENT), "{budgets:?}");
    }

    /// The time left that each Git start on this thread got, as `capture`
    /// read it right before the spawn, in order; taken, so the list starts
    /// empty again. The lookup's `xcode-select` is not a Git start.
    fn git_budgets() -> Vec<Duration> {
        BUDGETS
            .with(|budgets| budgets.take())
            .into_iter()
            .filter(|(program, _)| Path::new(program).file_stem() == Some(OsStr::new("git")))
            .map(|(_, budget)| budget)
            .collect()
    }

    /// MCR-243 review 18565: a call held up after it built the operation
    /// and before Git starts (the validator's case: a 1 s `git init` paused
    /// 1.5 s there) does not start the operation once its deadline has
    /// passed: `capture` records no spawn for it, only the filter scan's,
    /// the call is a time-out, and no repository is made.
    #[test]
    fn a_pause_past_the_deadline_before_the_operation_starts_no_git() {
        let fixture = tempfile::tempdir().unwrap();
        BUDGETS.with(|budgets| budgets.borrow_mut().clear());
        BEFORE_RUN.with(|hook| *hook.borrow_mut() = Some(Box::new(|| thread::sleep(Duration::from_millis(1500)))));
        let error = run(fixture.path(), &["init", "-q"], Duration::from_secs(1), 4096).unwrap_err();
        assert!(BEFORE_RUN.with(|hook| hook.borrow().is_none()), "the call ended before the operation's start");
        assert!(matches!(&error, Error::Other(error) if error.kind() == io::ErrorKind::TimedOut), "{error}");
        assert_eq!(git_budgets().len(), 1, "the operation's Git started after the deadline");
        assert!(!fixture.path().join(".git").exists(), "Git ran after the deadline");
    }

    /// A budget spent while the developer folder is asked for ends the call
    /// there, as a time-out, before any identity check.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_selector_time_out_starts_no_check() {
        let fixture = tempfile::tempdir().unwrap();
        STALL.with(|stall| *stall.borrow_mut() = Some(Box::new(|| {})));
        let error = run(fixture.path(), &["init", "-q"], Duration::from_nanos(1), 4096).unwrap_err();
        let unused = STALL.with(|stall| stall.borrow_mut().take()).is_some();
        assert!(matches!(&error, Error::Other(error) if error.kind() == io::ErrorKind::TimedOut), "{error}");
        assert!(unused, "an identity check started");
        assert!(!fixture.path().join(".git").exists());
        // The selector itself, with no time left: a time-out, not "no
        // developer folder"
        assert_eq!(selected_developer(Instant::now()).unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    /// The ACL reader sees an entry the user adds to a file of their own,
    /// and none on a plain file. The entry only allows, so the fixture
    /// goes away.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_acl_entry_is_seen() {
        let fixture = tempfile::tempdir().unwrap();
        let plain = fixture.path().join("plain");
        let listed = fixture.path().join("listed");
        std::fs::write(&plain, "").unwrap();
        std::fs::write(&listed, "").unwrap();
        use std::os::unix::process::CommandExt;
        let mut add = Command::new("/bin/chmod");
        add.args(["+a", "everyone allow read"]).arg(&listed).process_group(0);
        let added = capture(add, Instant::now() + TIMEOUT, 4096).unwrap();
        assert!(added.status.success(), "{added:?}");
        assert!(!has_acl(&plain).unwrap());
        assert!(has_acl(&listed).unwrap());
        fixture.close().unwrap();
    }

    /// MCR-243 review 18243: only a valid ACL without entries reads as no
    /// entry; any other failure of `acl_get_entry` is an error.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_acl_that_cannot_be_read_is_an_error() {
        use std::ffi::{c_int, c_void};
        extern "C" {
            fn acl_init(count: c_int) -> *mut c_void;
            fn acl_free(object: *mut c_void) -> c_int;
        }
        let einval = || io::Error::from_raw_os_error(libc::EINVAL);
        assert!(first_entry(0, einval(), false).unwrap());
        assert!(!first_entry(-1, einval(), true).unwrap());
        assert_eq!(first_entry(-1, einval(), false).unwrap_err().raw_os_error(), Some(libc::EINVAL));
        assert_eq!(first_entry(-1, io::Error::from_raw_os_error(libc::ENOMEM), true).unwrap_err().raw_os_error(), Some(libc::ENOMEM));
        assert!(first_entry(1, einval(), true).is_err());
        // This Mac's library: a new ACL is valid and has no entry
        // SAFETY: a new ACL, freed once
        unsafe {
            let empty = acl_init(1);
            assert!(!empty.is_null());
            let seen = has_entry(empty);
            acl_free(empty);
            assert!(!seen.unwrap());
        }
    }

    /// A file system for `trusted_git`: entries by canonical path, and
    /// links from a path to the canonical path it leads to.
    #[cfg(unix)]
    #[derive(Default)]
    struct Fake {
        entries: std::collections::BTreeMap<PathBuf, Entry>,
        links: std::collections::BTreeMap<PathBuf, PathBuf>,
    }

    #[cfg(unix)]
    impl Files for Fake {
        fn canonical(&self, path: &Path) -> io::Result<PathBuf> {
            // A link anywhere in the path: replace the linked prefix
            for ancestor in path.ancestors() {
                if let Some(target) = self.links.get(ancestor) {
                    let rest = path.strip_prefix(ancestor).unwrap();
                    let joined = if rest.as_os_str().is_empty() { target.clone() } else { target.join(rest) };
                    return self.canonical(&joined);
                }
            }
            if self.entries.contains_key(path) {
                Ok(path.to_path_buf())
            } else {
                Err(io::Error::from(io::ErrorKind::NotFound))
            }
        }

        fn entry(&self, path: &Path) -> io::Result<Entry> {
            self.entries.get(path).copied().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        }
    }

    #[cfg(unix)]
    const ROOT_DIR: Entry = Entry { kind: Kind::Folder, uid: 0, gid: 0, mode: 0o040755, acl: false };
    #[cfg(unix)]
    const ROOT_FILE: Entry = Entry { kind: Kind::File, uid: 0, gid: 0, mode: 0o100755, acl: false };
    #[cfg(unix)]
    const XCODE: &str = "/Applications/Xcode.app/Contents/Developer";
    #[cfg(unix)]
    const CLT: &str = "/Library/Developer/CommandLineTools";

    /// Xcode in `/Applications` (`root:admin`, 0775, as macOS makes it) and
    /// the Command Line Tools, each folder and file as on this Mac.
    #[cfg(unix)]
    fn developer_tools() -> Fake {
        let mut fake = Fake::default();
        for dev in [XCODE, CLT] {
            let git = Path::new(dev).join("usr/bin/git");
            for path in git.ancestors().skip(1) {
                fake.entries.insert(path.to_path_buf(), ROOT_DIR);
            }
            fake.entries.insert(git, ROOT_FILE);
            fake.entries.insert(Path::new(dev).join("usr/bin/xed"), ROOT_FILE);
        }
        fake.entries.insert("/Applications".into(), Entry { gid: ADMIN_GID, mode: 0o040775, ..ROOT_DIR });
        fake
    }

    #[cfg(unix)]
    fn refused(fake: &Fake, dev: &str) -> String {
        trusted_git(Path::new(dev), fake).unwrap_err()
    }

    /// MCR-243: the developer tools' Git as installed passes, by its
    /// canonical path, also through a linked developer folder.
    #[cfg(unix)]
    #[test]
    fn the_developer_tools_git_passes_the_check() {
        let mut fake = developer_tools();
        for dev in [XCODE, CLT] {
            assert_eq!(trusted_git(Path::new(dev), &fake), Ok(Path::new(dev).join("usr/bin/git")));
        }
        // xcode-select's folder may be a link, as `/Applications/Xcode.app` to a versioned Xcode
        fake.links.insert("/Applications/Xcode-beta.app".into(), "/Applications/Xcode.app".into());
        assert_eq!(
            trusted_git(Path::new("/Applications/Xcode-beta.app/Contents/Developer"), &fake),
            Ok(Path::new(XCODE).join("usr/bin/git"))
        );
    }

    /// MCR-243: a Git that leads elsewhere is refused, even to another
    /// root-owned program of the same folder (the ticket's `xed`) or a
    /// root-owned Git outside it.
    #[cfg(unix)]
    #[test]
    fn a_git_leading_out_of_its_developer_folder_is_refused() {
        let mut fake = developer_tools();
        fake.links.insert(Path::new(XCODE).join("usr/bin/git"), Path::new(XCODE).join("usr/bin/xed"));
        assert!(refused(&fake, XCODE).contains("leads to /Applications/Xcode.app/Contents/Developer/usr/bin/xed, not to usr/bin/git of"));
        let mut fake = developer_tools();
        fake.links.insert(Path::new(XCODE).join("usr/bin/git"), Path::new(CLT).join("usr/bin/git"));
        assert!(refused(&fake, XCODE).contains("not to usr/bin/git of /Applications/Xcode.app/Contents/Developer"));
        let mut fake = developer_tools();
        fake.links.insert(Path::new(XCODE).join("usr"), Path::new(CLT).join("usr"));
        assert!(refused(&fake, XCODE).contains("leads to /Library/Developer/CommandLineTools/usr/bin/git"));
        let fake = developer_tools();
        assert!(refused(&fake, "/Applications/Missing.app/Contents/Developer").starts_with("/Applications/Missing.app/Contents/Developer: "));
    }

    /// MCR-243 review 18243: a developer folder that resolves to `/` leads
    /// to the system's `/usr/bin/git`, Apple's stub, root's alone like the
    /// developer tools' Git: refused all the same, also through a link.
    #[cfg(unix)]
    #[test]
    fn the_system_git_is_never_trusted() {
        let mut fake = developer_tools();
        for path in ["/usr", "/usr/bin"] {
            fake.entries.insert(path.into(), ROOT_DIR);
        }
        fake.entries.insert("/usr/bin/git".into(), ROOT_FILE);
        fake.links.insert("/Applications/Root".into(), "/".into());
        assert_eq!(refused(&fake, "/"), "/usr/bin/git is the system's /usr/bin/git, which finds Git through xcrun");
        assert!(refused(&fake, "/Applications/Root").ends_with("is the system's /usr/bin/git, which finds Git through xcrun"));
        // The same on this Mac's own file system, reading metadata only
        #[cfg(target_os = "macos")]
        assert!(trusted_git(Path::new("/"), &Host).unwrap_err().ends_with("finds Git through xcrun"));
    }

    /// MCR-243: the file and every folder above it are root's alone; the
    /// one group exception is `/Applications` for `admin`.
    #[cfg(unix)]
    #[test]
    fn a_git_anyone_but_root_can_change_is_refused() {
        let git = Path::new(XCODE).join("usr/bin/git");
        let cases: Vec<(PathBuf, Entry, &str)> = vec![
            (git.clone(), Entry { uid: 501, ..ROOT_FILE }, "usr/bin/git is not owned by root"),
            (git.clone(), Entry { mode: 0o100775, ..ROOT_FILE }, "usr/bin/git is writable by its group"),
            (git.clone(), Entry { mode: 0o100757, ..ROOT_FILE }, "usr/bin/git is writable by others"),
            (git.clone(), Entry { acl: true, ..ROOT_FILE }, "usr/bin/git has an access control list"),
            (git.clone(), Entry { kind: Kind::Folder, ..ROOT_DIR }, "usr/bin/git is not a regular file"),
            (git.clone(), Entry { kind: Kind::Other, ..ROOT_FILE }, "usr/bin/git is not a regular file"),
            (Path::new(XCODE).join("usr/bin"), Entry { gid: ADMIN_GID, mode: 0o040775, ..ROOT_DIR }, "usr/bin is writable by its group"),
            (Path::new(XCODE).join("usr"), Entry { kind: Kind::File, ..ROOT_FILE }, "Developer/usr is not a folder"),
            ("/Applications/Xcode.app".into(), Entry { uid: 501, ..ROOT_DIR }, "/Applications/Xcode.app is not owned by root"),
            ("/Applications/Xcode.app".into(), Entry { acl: true, ..ROOT_DIR }, "/Applications/Xcode.app has an access control list"),
            ("/Applications".into(), Entry { gid: 20, mode: 0o040775, ..ROOT_DIR }, "/Applications is writable by its group"),
            ("/Applications".into(), Entry { gid: ADMIN_GID, mode: 0o040777, ..ROOT_DIR }, "/Applications is writable by others"),
            ("/Applications".into(), Entry { uid: 501, gid: ADMIN_GID, mode: 0o040775, ..ROOT_DIR }, "/Applications is not owned by root"),
            ("/".into(), Entry { mode: 0o040775, ..ROOT_DIR }, "/ is writable by its group"),
        ];
        for (path, entry, reason) in cases {
            let mut fake = developer_tools();
            fake.entries.insert(path.clone(), entry);
            let why = refused(&fake, XCODE);
            assert!(why.ends_with(reason), "{}: {why}", path.display());
        }
        // The admin exception is `/Applications`'s alone: the Command Line Tools have none
        let mut fake = developer_tools();
        fake.entries.insert("/Library/Developer".into(), Entry { gid: ADMIN_GID, mode: 0o040775, ..ROOT_DIR });
        assert!(refused(&fake, CLT).ends_with("/Library/Developer is writable by its group"));
        assert!(trusted_git(Path::new(XCODE), &fake).is_ok());
    }

    /// A filter program that records its own start with shell builtins only,
    /// so no second program stands between its start and the record. Git
    /// runs it by this relative path from the top of the checkout. Returns
    /// the record's path.
    fn probe(repo: &Path) -> std::path::PathBuf {
        std::fs::write(
            repo.join(".git/probe"),
            "#!/bin/sh\necho entered >> .git/probe-ran\nexit 1\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                repo.join(".git/probe"),
                std::fs::Permissions::from_mode(0o700),
            )
            .unwrap();
        }
        repo.join(".git/probe-ran")
    }

    /// MCR-194: Git for Windows keeps `core.autocrlf=true` in its system
    /// configuration, which the runner used to switch off
    /// (`GIT_CONFIG_NOSYSTEM`), so a clean CRLF checkout read as modified.
    #[test]
    fn a_crlf_checkout_reads_clean_under_a_system_autocrlf() {
        let fixture = tempfile::tempdir().unwrap();
        let dir = fixture.path();
        let system = dir.join("system.gitconfig");
        std::fs::write(&system, "[core]\n\tautocrlf = true\n").unwrap();
        let empty = dir.join("empty.gitconfig");
        std::fs::write(&empty, "").unwrap();
        let repo = dir.join("repo");
        std::fs::create_dir(&repo).unwrap();
        let _files = config_files(&system, &empty);
        committed(&repo, &[("a.txt", "one\ntwo\n")]);
        // What a checkout under core.autocrlf=true writes.
        std::fs::write(repo.join("a.txt"), "one\r\ntwo\r\n").unwrap();
        let git = |args: &[&str]| run(&repo, args, TIMEOUT, 4096).unwrap();
        // Read-tree drops the index's file sizes, so Git compares contents.
        let status = || {
            ok(git(&["read-tree", "HEAD"]));
            ok(git(&["status", "--porcelain"]))
        };
        assert_eq!(ok(git(&["config", "--get", "core.autocrlf"])), "true\n");
        assert_eq!(status(), "");
        assert_eq!(ok(git(&["diff", "--numstat", "HEAD"])), "");
        // A later scope decides, as for Git itself.
        ok(git(&["config", "--local", "core.autocrlf", "false"]));
        assert_eq!(status(), " M a.txt\n");
        ok(git(&["config", "--local", "--unset", "core.autocrlf"]));
        assert_eq!(status(), "");
        // Without the system setting the clean checkout reads as modified.
        let _files = config_files(&empty, &empty);
        assert_eq!(status(), " M a.txt\n");
    }

    /// The system configuration is read in full, so the name scan must see a
    /// filter it names: such a filter does not run through the runner, where
    /// plain Git runs it. On Unix the operation runs alone, so neither does
    /// one written there after the guard looked; on Windows that is the race
    /// of MCR-191.
    #[test]
    fn a_filter_named_only_in_the_system_file_does_not_run() {
        let fixture = tempfile::tempdir().unwrap();
        let dir = fixture.path();
        let system = dir.join("system.gitconfig");
        let empty = dir.join("empty.gitconfig");
        std::fs::write(&empty, "").unwrap();
        std::fs::write(&system, "").unwrap();
        let repo = dir.join("repo");
        std::fs::create_dir(&repo).unwrap();
        let files = config_files(&empty, &empty);
        committed(
            &repo,
            &[
                (".gitattributes", "file filter=sys\n"),
                ("file", "original\n"),
            ],
        );
        drop(files);
        let marker = probe(&repo);
        let driver = "[filter \"sys\"]\n\tclean = .git/probe\n";
        let _files = config_files(&system, &empty);
        let cases: &[bool] = if cfg!(unix) { &[false, true] } else { &[false] };
        for &late in cases {
            std::fs::write(&system, if late { "" } else { driver }).unwrap();
            ok(run(&repo, &["read-tree", "HEAD"], TIMEOUT, 4096).unwrap());
            std::fs::write(repo.join("file"), "changed\n").unwrap();
            if late {
                let system = system.clone();
                BEFORE_RUN.with(|slot| {
                    *slot.borrow_mut() =
                        Some(Box::new(move || std::fs::write(&system, driver).unwrap()))
                });
            }
            let output = run(&repo, &["status", "--porcelain"], TIMEOUT, 4096).unwrap();
            assert!(BEFORE_RUN.with(|slot| slot.borrow().is_none()));
            assert!(
                !marker.exists(),
                "late {late}: the system filter ran: {output:?}"
            );
            assert_eq!(ok(output), " M file\n", "late {late}");
            // Plain Git with the same system file runs it.
            ok(raw(&repo, &["read-tree", "HEAD"]));
            std::fs::write(repo.join("file"), "changed\n").unwrap();
            let _ = raw_system(&repo, &system, &["status", "--porcelain"]);
            assert!(
                marker.exists(),
                "late {late}: plain Git should run the filter"
            );
            std::fs::remove_file(&marker).unwrap();
        }
    }

    /// The runner's Git starts no program on Unix, whatever the configuration
    /// says: here a shell alias. The same alias runs under a plain Git.
    /// `worktree remove` still runs Git's own `git status`; `worktree add -b`
    /// runs alone from Git 2.44, so its `git branch` cannot start.
    #[cfg(unix)]
    #[test]
    fn the_runners_git_starts_no_program_except_to_remove_a_worktree() {
        let fixture = tempfile::tempdir().unwrap();
        let repo = fixture.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        committed(&repo, &[("a.txt", "one\n")]);
        let ran = |repo: &Path| raw(repo, &["config", "--get", "mcr.ran"]).status.success();
        ok(raw(
            &repo,
            &[
                "config",
                "--local",
                "alias.probe",
                "!git config --local mcr.ran yes",
            ],
        ));
        ok(raw(&repo, &["probe"]));
        assert!(ran(&repo), "the alias should run under a plain Git");
        ok(raw(&repo, &["config", "--local", "--unset", "mcr.ran"]));
        let output = run(&repo, &["probe"], TIMEOUT, 4096).unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(!ran(&repo), "the alias ran under the runner");
        let tree = fixture.path().join("tree");
        let tree = tree.to_str().unwrap();
        let version = parse_version(&ok(run(&repo, &["version"], TIMEOUT, 4096).unwrap()));
        let branched = run(
            &repo,
            &["worktree", "add", "--no-checkout", "-b", "side", "--", tree],
            TIMEOUT,
            4096,
        )
        .unwrap();
        if version.is_none_or(|v| v >= (2, 44)) {
            assert!(!branched.status.success(), "{branched:?}");
            assert!(!Path::new(tree).exists());
            assert!(!raw(&repo, &["rev-parse", "--verify", "--quiet", "side"]).status.success());
            ok(run(&repo, &["worktree", "add", "--no-checkout", "--detach", "--", tree], TIMEOUT, 4096).unwrap());
        } else {
            ok(branched);
        }
        // `worktree remove` runs `git status`.
        ok(run(&repo, &["worktree", "remove", "--force", "--", tree], TIMEOUT, 4096).unwrap());
    }

    /// Settles a parsed `git version` line for Git's own formats.
    /// Review 18100 P3: no Git starts, not even the guard's scan, while its
    /// optional locks are not off. `GIT_TRACE2_EVENT` shows which Git
    /// processes started; the control shows the scan is one of them.
    #[test]
    fn no_git_starts_with_optional_locks_on() {
        let dir = tempfile::tempdir().unwrap();
        // Not `\\?\` on Windows: Git cannot open a trace file at a
        // verbatim path: it writes none, and "no Git started" proves nothing
        let repo = dunce::canonicalize(dir.path()).unwrap();
        committed(&repo, &[("file", "text")]);
        let trace = repo.join("trace");
        {
            let _env = test_env(vec![("GIT_OPTIONAL_LOCKS", "1".into()), ("GIT_TRACE2_EVENT", trace.clone())]);
            for args in [&["rev-parse", "HEAD"][..], &["worktree", "remove", "--", "elsewhere"]] {
                let error = run(&repo, args, TIMEOUT, 4096).unwrap_err().to_string();
                assert!(error.contains("refuses to run Git with optional locks on"), "{args:?}: {error}");
            }
            let error = version(&repo, TIMEOUT).unwrap_err().to_string();
            assert!(error.contains("optional locks"), "{error}");
            assert!(!trace.exists(), "a Git started: {}", std::fs::read_to_string(&trace).unwrap());
        }
        let _env = test_env(vec![("GIT_TRACE2_EVENT", trace.clone())]);
        ok(run(&repo, &["rev-parse", "HEAD"], TIMEOUT, 4096).unwrap());
        let events = std::fs::read_to_string(&trace).unwrap();
        assert!(events.contains("\"event\":\"cmd_name\",") && events.contains("\"name\":\"config\""), "{events}");
    }

    /// MCR-204 with MCR-243: the guard's configuration scan takes the
    /// call's one deadline, so a scan reached after it starts no Git. The
    /// version read of a `worktree add` goes through the same start point.
    #[test]
    fn a_config_scan_after_the_deadline_starts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        // Not `\\?\` on Windows: Git cannot open a trace file at a
        // verbatim path: it writes none, and "no Git started" proves nothing
        let repo = dunce::canonicalize(dir.path()).unwrap();
        committed(&repo, &[("file", "text")]);
        let trace = repo.join("trace");
        let _env = test_env(vec![("GIT_TRACE2_EVENT", trace.clone())]);
        let late = |deadline: Instant| thread::sleep(deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(10));
        for args in [&["rev-parse", "HEAD"][..], &["worktree", "list"]] {
            BEFORE_SCAN.with(|hook| *hook.borrow_mut() = Some(Box::new(late)));
            BUDGETS.with(|budgets| budgets.borrow_mut().clear());
            let error = run(&repo, args, Duration::from_secs(2), 4096).unwrap_err();
            // No spawn of Git got past `capture`'s check (a Git killed at
            // once may write no trace).
            let started: Vec<_> = BUDGETS.with(|budgets| budgets.borrow().clone());
            assert!(
                started.iter().all(|(program, _)| Path::new(program).file_stem() != Some(OsStr::new("git"))),
                "{args:?}: {started:?}"
            );
            assert!(BEFORE_SCAN.with(|hook| hook.borrow().is_none()), "{args:?}: the scan was not reached");
            assert!(matches!(&error, Error::Other(error) if error.kind() == io::ErrorKind::TimedOut), "{args:?}: {error}");
            assert!(!trace.exists(), "{args:?}: a Git started: {}", std::fs::read_to_string(&trace).unwrap());
        }
        // The control: in time, the scan and the operation start.
        BUDGETS.with(|budgets| budgets.borrow_mut().clear());
        BEFORE_SCAN.with(|hook| *hook.borrow_mut() = Some(Box::new(|_| ())));
        ok(run(&repo, &["rev-parse", "HEAD"], TIMEOUT, 4096).unwrap());
        let events = std::fs::read_to_string(&trace).unwrap();
        assert!(events.contains("\"name\":\"config\"") && events.contains("\"name\":\"rev-parse\""), "{events}");
        let started = BUDGETS.with(|budgets| budgets.borrow().iter().filter(|(program, _)| Path::new(program).file_stem() == Some(OsStr::new("git"))).count());
        assert_eq!(started, 2, "the control's scan and operation");
    }

    #[test]
    fn git_versions_parse() {
        for (text, version) in [
            ("git version 2.54.0 (Apple Git-157)\n", Some((2, 54))),
            ("git version 2.54.0.windows.1\n", Some((2, 54))),
            ("git version 2.39.5\n", Some((2, 39))),
            ("git version 2.43.0.vfs.0.0\n", Some((2, 43))),
            ("git version 3.0.0\n", Some((3, 0))),
            ("git versions 2.54.0\n", None),
            ("git version two\n", None),
            ("", None),
        ] {
            assert_eq!(parse_version(text), version, "{text:?}");
        }
    }

    /// MCR-204 (Unix): a hook registered in configuration after the guard
    /// read it, on every event, starts at no step of a managed worktree: the
    /// steps that write a ref or the index run alone. A reference transaction
    /// whose hook cannot start is refused; an index write goes on without it.
    /// `worktree remove` runs unconfined, and its `git status` would write a
    /// stat-changed index and fire `post-index-change` with optional locks on:
    /// `GIT_OPTIONAL_LOCKS=0` keeps it from writing (review 18097).
    #[cfg(unix)]
    #[test]
    fn a_hook_registered_after_the_guard_looked_does_not_run() {
        use crate::worktrees::tests::{config_hooks, hook_config};
        let fixture = tempfile::tempdir().unwrap();
        let empty = fixture.path().join("empty.gitconfig");
        std::fs::write(&empty, "").unwrap();
        let _files = config_files(&empty, &empty);
        let repo = fixture.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        committed(&repo, &[("file", "original\n")]);
        let marker = fixture.path().join("hook-ran");
        let head = ok(raw(&repo, &["rev-parse", "HEAD"])).trim().to_owned();
        let path = |name: &str| fixture.path().join(name).to_str().unwrap().to_owned();
        ok(raw(&repo, &["update-ref", "refs/heads/existing", &head]));
        ok(raw(&repo, &["worktree", "add", "--", &path("checked"), "existing"]));
        ok(raw(&repo, &["worktree", "add", "--detach", "--", &path("removed"), &head]));
        let checked = fixture.path().join("checked");
        let config = repo.join(".git/config");
        let original = std::fs::read_to_string(&config).unwrap();
        let late = hook_config(&marker);
        // Folder, operation, whether it succeeds, and what must hold after.
        type Step<'a> = (&'a Path, Vec<String>, bool, Box<dyn Fn() -> bool + 'a>);
        let strings = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let steps: Vec<Step> = vec![
            (&repo, strings(&["update-ref", "-m", "branch: Created", "refs/heads/new", &head, ""]), false,
                Box::new(|| !raw(&repo, &["rev-parse", "--verify", "--quiet", "new"]).status.success())),
            (&repo, strings(&["worktree", "add", "--no-checkout", "--", &path("added"), "existing2"]), false,
                Box::new(|| !fixture.path().join("added").exists())),
            (&repo, strings(&["worktree", "add", "--no-checkout", "--detach", "--", &path("scratch"), &head]), false,
                Box::new(|| !fixture.path().join("scratch").exists() && !repo.join(".git/worktrees/scratch").exists())),
            (&checked, strings(&["read-tree", "HEAD"]), true, Box::new(|| true)),
            (&checked, strings(&["checkout-index", "--all", "--index"]), true,
                Box::new(|| std::fs::read(checked.join("file")).unwrap() == b"original\n")),
            (&repo, strings(&["worktree", "remove", "--", &path("removed")]), true,
                Box::new(|| !fixture.path().join("removed").exists())),
        ];
        ok(raw(&repo, &["update-ref", "refs/heads/existing2", &head]));
        for (cwd, args, succeeds, holds) in &steps {
            std::fs::write(&config, &original).unwrap();
            let _ = std::fs::remove_file(checked.join("file"));
            if args[0] == "read-tree" {
                std::fs::write(checked.join("file"), "original\n").unwrap();
            }
            if args[0] == "worktree" && args[1] == "remove" {
                // A stat change that `git status` would write back to the
                // index with optional locks on, firing `post-index-change`.
                std::fs::File::options()
                    .write(true)
                    .open(fixture.path().join("removed/file"))
                    .unwrap()
                    .set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
                    .unwrap();
            }
            let (config, late) = (config.clone(), late.clone());
            BEFORE_RUN.with(|slot| {
                *slot.borrow_mut() = Some(Box::new(move || {
                    let mut text = std::fs::read_to_string(&config).unwrap();
                    text.push_str(&late);
                    std::fs::write(&config, text).unwrap();
                }))
            });
            let output = run(cwd, args, TIMEOUT, 64 * 1024).unwrap();
            assert!(BEFORE_RUN.with(|slot| slot.borrow().is_none()), "{args:?}");
            assert!(!marker.exists(), "{args:?} started the late hook: {output:?}");
            // An older Git has no hook to refuse the transaction.
            if config_hooks(&repo) {
                assert_eq!(output.status.success(), *succeeds, "{args:?}: {output:?}");
                assert!(holds(), "{args:?}: {output:?}");
            }
        }
        if config_hooks(&repo) {
            // The same registration runs under a plain Git.
            ok(raw(&repo, &["update-ref", "refs/heads/control", &head]));
            assert!(marker.exists(), "a plain Git should run the hook");
        }
    }

    /// MCR-194 P1 (Unix): on the operations that run alone, a driver
    /// configured after the guard read the configuration, and one named by an
    /// attribute the guard never saw, does not run. The probe records its own
    /// start with shell builtins only, so no second program stands between
    /// its start and the record.
    #[cfg(unix)]
    #[test]
    fn a_filter_driver_written_after_the_guard_looked_does_not_run() {
        let fixture = tempfile::tempdir().unwrap();
        let cwd = &fixture.path().join("repo");
        std::fs::create_dir(cwd).unwrap();
        committed(
            cwd,
            &[
                (".gitattributes", "file filter=late\n"),
                ("file", "original\n"),
            ],
        );
        let marker = probe(cwd);
        type Late = (
            &'static [&'static str],
            &'static [(&'static str, &'static str)],
            bool,
        );
        // Operation, settings written late, whether `info/attributes` names
        // the driver, and what the operation itself must answer.
        let cases: [(Late, Option<&str>); 4] = [
            (
                (
                    &["status", "--porcelain"],
                    &[("filter.late.clean", ".git/probe")],
                    false,
                ),
                Some(" M file\n"),
            ),
            (
                (
                    &["diff", "--numstat", "HEAD"],
                    &[
                        ("filter.late.clean", ".git/probe"),
                        ("filter.late.required", "true"),
                    ],
                    false,
                ),
                // A required filter that cannot start fails the operation.
                None,
            ),
            (
                (
                    &["status", "--porcelain"],
                    &[("filter.later.process", ".git/probe")],
                    true,
                ),
                Some(" M file\n"),
            ),
            (
                (
                    &["diff", "--numstat", "HEAD"],
                    &[("filter.later.clean", ".git/probe")],
                    true,
                ),
                Some("1\t1\tfile\n"),
            ),
        ];
        for ((args, settings, attributes), expected) in cases {
            // Read-tree drops the index's file sizes, so Git reads the file.
            ok(run(cwd, &["read-tree", "HEAD"], TIMEOUT, 4096).unwrap());
            std::fs::write(cwd.join("file"), "changed\n").unwrap();
            let late = cwd.clone();
            BEFORE_RUN.with(|slot| {
                *slot.borrow_mut() = Some(Box::new(move || {
                    for (key, value) in settings {
                        ok(raw(&late, &["config", "--local", key, value]));
                    }
                    if attributes {
                        std::fs::write(late.join(".git/info/attributes"), "* filter=later\n")
                            .unwrap();
                    }
                }))
            });
            let output = run(cwd, args, TIMEOUT, 64 * 1024).unwrap();
            assert!(
                BEFORE_RUN.with(|slot| slot.borrow().is_none()),
                "the hook did not run"
            );
            assert!(
                !marker.exists(),
                "{args:?} started the late driver: {output:?}"
            );
            match expected {
                Some(stdout) => {
                    assert!(output.status.success(), "{args:?}: {output:?}");
                    assert_eq!(String::from_utf8_lossy(&output.stdout), stdout, "{args:?}");
                }
                None => {
                    assert!(!output.status.success(), "{args:?}: {output:?}");
                    assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
                }
            }
            // The same configuration starts the driver under a plain Git.
            ok(raw(cwd, &["read-tree", "HEAD"]));
            std::fs::write(cwd.join("file"), "changed\n").unwrap();
            let _ = raw(cwd, args);
            assert!(
                marker.exists(),
                "{args:?} should start the driver without the runner"
            );
            std::fs::remove_file(&marker).unwrap();
            for section in ["filter.late", "filter.later"] {
                let _ = raw(cwd, &["config", "--local", "--remove-section", section]);
            }
            let _ = std::fs::remove_file(cwd.join(".git/info/attributes"));
        }
    }

    /// Linux counts threads against the process limit. Git preloads the index
    /// with threads from 1,000 entries; on Unix the runner keeps it to one
    /// thread.
    #[cfg(unix)]
    #[test]
    fn a_repository_with_many_index_entries_reads_clean_alone() {
        // 1,500 files: a loaded machine can take longer than `TIMEOUT`; a
        // refused thread or process still fails at once.
        const SLOW: Duration = Duration::from_secs(30);
        let fixture = tempfile::tempdir().unwrap();
        let repo = fixture.path();
        ok(run(repo, &["init", "-q"], TIMEOUT, 4096).unwrap());
        // A system core.autocrlf=true would warn once per file while
        // staging, past the output cap.
        ok(run(
            repo,
            &["config", "--local", "core.autocrlf", "false"],
            TIMEOUT,
            4096,
        )
        .unwrap());
        for dir in 0..30 {
            let dir = repo.join(format!("d{dir:02}"));
            std::fs::create_dir(&dir).unwrap();
            for file in 0..50 {
                std::fs::write(dir.join(format!("f{file:02}")), format!("{file}\n")).unwrap();
            }
        }
        ok(run(repo, &["add", "--", "."], SLOW, 4096).unwrap());
        ok(raw(
            repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "-qm",
                "many",
            ],
        ));
        let git = |args: &[&str]| run(repo, args, SLOW, 1 << 20).unwrap();
        assert_eq!(
            ok(git(&["ls-files", "-z"])).split_terminator('\0').count(),
            1500
        );
        ok(git(&["config", "--local", "core.preloadIndex", "true"]));
        ok(git(&["config", "--local", "index.threads", "true"]));
        assert_eq!(
            ok(git(&["config", "--get", "core.preloadIndex"])),
            "false\n"
        );
        assert_eq!(ok(git(&["config", "--get", "index.threads"])), "1\n");
        // Read-tree drops the file sizes: every entry is looked at again.
        ok(git(&["read-tree", "HEAD"]));
        assert_eq!(ok(git(&["status", "--porcelain"])), "");
        assert_eq!(ok(git(&["diff", "--numstat", "HEAD"])), "");
    }

    #[test]
    fn privileged_linux_credentials_are_found() {
        let status = |uid: &str, prm: &str, eff: &str, amb: &str| {
            format!(
                "Name:\tx\nUid:\t{uid}\nGid:\t1000\t1000\t1000\t1000\n\
                 CapInh:\t0000000000000000\nCapPrm:\t{prm}\nCapEff:\t{eff}\n\
                 CapBnd:\t000001ffffffffff\nCapAmb:\t{amb}\n"
            )
        };
        let user = "1000\t1000\t1000\t1000";
        let none = "0000000000000000";
        assert_eq!(privileged(&status(user, none, none, none)), Some(false));
        // A user id 0 in the real, effective or saved place.
        for uid in [
            "0\t1000\t1000\t1000",
            "1000\t0\t1000\t1000",
            "1000\t1000\t0\t1000",
        ] {
            assert_eq!(
                privileged(&status(uid, none, none, none)),
                Some(true),
                "{uid}"
            );
        }
        // Any capability, also one that is only permitted, and not only the
        // two the limit exempts: CAP_NET_BIND_SERVICE (10).
        let one = "0000000000000400";
        assert_eq!(privileged(&status(user, one, none, none)), Some(true));
        assert_eq!(privileged(&status(user, none, one, none)), Some(true));
        assert_eq!(privileged(&status(user, none, none, one)), Some(true));
        assert_eq!(
            privileged(&status(user, "000001ffffffffff", none, none)),
            Some(true)
        );
        // Text that does not say refuses.
        assert_eq!(privileged(&status("1000\t1000", none, none, none)), None);
        assert_eq!(privileged(&status(user, "zz", none, none)), None);
        assert_eq!(
            privileged("Name:\tx\nUid:\t1000\t1000\t1000\t1000\nCapPrm:\t0\nCapEff:\t0\n"),
            None
        );
    }

    #[test]
    fn runs_git_in_the_given_folder_with_literal_operands() {
        let repo = tempfile::tempdir().unwrap();
        let output = run(repo.path(), &["init", "-q"], TIMEOUT, 4096).unwrap();
        assert!(output.status.success(), "{output:?}");
        let nested = repo.path().join("a folder & more");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("a file & more"), b"data").unwrap();
        let output = run(&nested, &["add", "--", "a file & more"], TIMEOUT, 4096).unwrap();
        assert!(output.status.success(), "{output:?}");
        let output = run(&nested, &["ls-files", "-z"], TIMEOUT, 4096).unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"a file & more\0");
        let output = run(&nested, &["rev-parse", "--verify", "HEAD"], TIMEOUT, 4096).unwrap();
        assert!(!output.status.success());
        assert!(!output.stderr.is_empty());
    }

    #[test]
    fn refuses_relative_folders() {
        assert!(run(Path::new("."), &["--version"], TIMEOUT, 4096)
            .unwrap_err()
            .to_string()
            .contains("absolute"));
    }

    #[test]
    fn rejects_oversized_output() {
        let cwd = std::env::current_dir().unwrap();
        assert!(matches!(
            run(&cwd, &["--version"], TIMEOUT, 1),
            Err(Error::OutputLimit { limit: 1 })
        ));
        assert!(matches!(
            run(&cwd, &["--mcr-unknown-option"], TIMEOUT, 1),
            Err(Error::OutputLimit { limit: 1 })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn repository_programs_are_disabled() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let repo = tempfile::tempdir().unwrap();
        let cwd = repo.path();
        let raw = |args: &[&str]| {
            Command::new("git")
                .current_dir(cwd)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args(args)
                .output()
                .unwrap()
        };
        let setup = |args: &[&str]| {
            let output = raw(args);
            assert!(output.status.success(), "{output:?}");
        };
        setup(&["init", "-q"]);
        fs::write(cwd.join(".gitattributes"), "file filter=a=b diff=probe\n").unwrap();
        fs::write(cwd.join("file"), "original\n").unwrap();
        setup(&["add", "--", ".gitattributes", "file"]);
        setup(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-qm",
            "fixture",
        ]);
        fs::write(cwd.join("file"), "changed content\n").unwrap();

        let marker = cwd.join(".git/probe-ran");
        let probe = cwd.join(".git/probe");
        fs::write(
            &probe,
            format!("#!/bin/sh\ntouch '{}'; exit 1\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&probe, fs::Permissions::from_mode(0o700)).unwrap();
        let probe_cmd = probe.to_str().unwrap();
        let hooks = cwd.join(".git/test-hooks");
        fs::create_dir(&hooks).unwrap();
        fs::copy(&probe, hooks.join("post-checkout")).unwrap();
        // A commit with a signature header (no key needed) makes log run gpg.
        let head = raw(&["cat-file", "commit", "HEAD"]).stdout;
        let head = String::from_utf8(head).unwrap();
        let (headers, message) = head.split_once("\n\n").unwrap();
        let signed = format!("{headers}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n AAAA\n -----END PGP SIGNATURE-----\n\n{message}");
        let mut hash = Command::new("git")
            .current_dir(cwd)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["hash-object", "-t", "commit", "-w", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut hash.stdin.take().unwrap(), signed.as_bytes()).unwrap();
        let hash = hash.wait_with_output().unwrap();
        assert!(hash.status.success(), "{hash:?}");
        setup(&["update-ref", "HEAD", String::from_utf8(hash.stdout).unwrap().trim()]);

        for (key, value, args) in [
            (
                "filter.a=b.clean",
                probe_cmd,
                &["diff", "--numstat", "HEAD", "--", "file"][..],
            ),
            (
                "filter.a=b.process",
                probe_cmd,
                &["diff", "--numstat", "HEAD", "--", "file"][..],
            ),
            (
                "diff.probe.textconv",
                probe_cmd,
                &["diff", "HEAD", "--", "file"][..],
            ),
            (
                "diff.external",
                probe_cmd,
                &["diff", "HEAD", "--", "file"][..],
            ),
            ("core.fsmonitor", probe_cmd, &["status", "--porcelain"][..]),
            (
                "core.hooksPath",
                ".git/test-hooks",
                &["checkout", "--", "file"][..],
            ),
            (
                "filter.a=b.smudge",
                probe_cmd,
                &["checkout-index", "--all", "--index"][..],
            ),
            ("gpg.program", probe_cmd, &["log", "-1"][..]),
            ("gpg.program", probe_cmd, &["show", "-s", "HEAD"][..]),
        ] {
            setup(&["config", "--local", key, value]);
            if key == "gpg.program" {
                setup(&["config", "--local", "log.showSignature", "true"]);
            }
            if key.starts_with("filter.") && !key.ends_with(".smudge") {
                setup(&["config", "--local", "filter.a=b.required", "true"]);
            }
            if key.ends_with(".smudge") {
                fs::remove_file(cwd.join("file")).unwrap();
            }
            let baseline = raw(args);
            assert!(
                marker.is_file(),
                "{key} should run without guards: {baseline:?}"
            );
            fs::remove_file(&marker).unwrap();
            if key.ends_with(".smudge") {
                fs::remove_file(cwd.join("file")).unwrap();
            } else {
                fs::write(cwd.join("file"), "changed content\n").unwrap();
            }
            let output = run(cwd, args, TIMEOUT, 4096).unwrap();
            assert!(output.status.success(), "{key}: {output:?}");
            assert!(!marker.exists(), "{key} ran");
            setup(&["config", "--local", "--unset", key]);
            if key == "gpg.program" {
                setup(&["config", "--local", "--unset", "log.showSignature"]);
            }
            if key.starts_with("filter.") && !key.ends_with(".smudge") {
                setup(&["config", "--local", "--unset", "filter.a=b.required"]);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn status_does_not_run_submodule_summary() {
        use std::fs;

        let fixture = tempfile::tempdir().unwrap();
        let repo = fixture.path().join("repo");
        let module = repo.join("module");
        fs::create_dir_all(&module).unwrap();
        let git = |cwd: &Path, args: &[&str]| {
            let output = run(cwd, args, TIMEOUT, 4096).unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        for cwd in [&repo, &module] {
            git(cwd, &["init", "-q"]);
            git(cwd, &["config", "--local", "user.name", "Test"]);
            git(
                cwd,
                &["config", "--local", "user.email", "test@example.invalid"],
            );
            git(cwd, &["config", "--local", "commit.gpgSign", "false"]);
        }
        git(&module, &["commit", "--allow-empty", "-qm", "first"]);
        let commit = git(&module, &["rev-parse", "HEAD"]);
        fs::write(
            repo.join(".gitmodules"),
            "[submodule \"module\"]\n  path = module\n  url = ./module\n",
        )
        .unwrap();
        git(&repo, &["add", "--", ".gitmodules"]);
        git(
            &repo,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{commit},module"),
            ],
        );
        git(&repo, &["commit", "-qm", "add gitlink"]);
        git(
            &module,
            &["commit", "--allow-empty", "-qm", "module changed"],
        );
        git(
            &repo,
            &["config", "--local", "status.submoduleSummary", "true"],
        );
        let raw = Command::new("git")
            .current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["status", "--ignore-submodules=dirty"])
            .output()
            .unwrap();
        assert!(raw.status.success());
        assert!(String::from_utf8_lossy(&raw.stdout).contains("* module "));
        let safe = run(&repo, &["status"], TIMEOUT, 4096).unwrap();
        assert!(safe.status.success());
        let status = String::from_utf8_lossy(&safe.stdout);
        assert!(status.contains("module"));
        assert!(!status.contains("* module "));
    }

    #[cfg(unix)]
    #[test]
    fn kills_a_command_on_timeout() {
        use std::os::unix::process::CommandExt;
        let mut command = Command::new("/bin/sleep");
        command.arg("10").process_group(0);
        let start = Instant::now();
        let error = capture(command, Instant::now() + Duration::from_millis(30), 4096).unwrap_err();
        assert!(matches!(error, Error::Other(error) if error.kind() == io::ErrorKind::TimedOut));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    /// MCR-243 reviews 18243 and 18565: a deadline that has passed starts
    /// no process. A program that does not exist would fail to start; the
    /// time-out comes first.
    #[test]
    fn an_exhausted_budget_starts_nothing() {
        let missing = std::env::temp_dir().join("agent-mcr-no-such-program");
        let error = capture(Command::new(missing), Instant::now(), 4096).unwrap_err();
        assert!(matches!(&error, Error::Other(error) if error.kind() == io::ErrorKind::TimedOut), "{error}");
    }

    /// With no time left the identity check does not start; a quick one
    /// gives its answer.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_check_runs_only_within_its_time() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        static PLACES: Places = Places::new(1);
        let ran = Arc::new(AtomicBool::new(false));
        let mark = ran.clone();
        let error = in_time(Instant::now(), &PLACES, move || mark.store(true, Ordering::SeqCst)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        thread::sleep(Duration::from_millis(100));
        assert!(!ran.load(Ordering::SeqCst));
        assert_eq!(in_time(Instant::now() + TIMEOUT, &PLACES, || 7).unwrap(), 7);
    }

    /// MCR-243 review 18287: an answer queued before the deadline but
    /// taken at or after it is a time-out (the validator's case: `Ok(7)`
    /// after 185 ms on a 50 ms budget); taken before, it is the answer.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_answer_taken_after_the_deadline_is_a_time_out() {
        use std::sync::mpsc::sync_channel;
        let (send, late) = sync_channel(1);
        send.send(7).unwrap();
        let deadline = Instant::now();
        assert_eq!(by_deadline(deadline, &late).unwrap_err().kind(), io::ErrorKind::TimedOut);
        let (send, early) = sync_channel(1);
        send.send(7).unwrap();
        assert_eq!(by_deadline(Instant::now() + TIMEOUT, &early).unwrap(), 7);
    }

    /// MCR-243 review 18287: checks left behind on a stalled volume are
    /// capped. With every place held by such a check the next call fails at
    /// once without running, not as a time-out; once they end, checks run
    /// again.
    #[cfg(target_os = "macos")]
    #[test]
    fn outstanding_checks_are_capped() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc::{channel, RecvTimeoutError};
        use std::sync::Arc;
        static PLACES: Places = Places::new(2);
        let mut releases = Vec::new();
        for _ in 0..2 {
            // Until a check is admitted and has entered: a call that ran out
            // of time before admission (a pause there, review 18336) took no
            // place and is tried again with twice the budget
            for attempt in 0..ATTEMPTS {
                let (entered, entry) = channel();
                let (release, held) = channel::<()>();
                let budget = Duration::from_millis(50) * 2u32.pow(attempt);
                let error = in_time(Instant::now() + budget, &PLACES, move || {
                    let _ = entered.send(());
                    let _ = held.recv_timeout(WATCHDOG);
                })
                .unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::TimedOut);
                match entry.recv_timeout(WATCHDOG) {
                    Ok(()) => {
                        releases.push(release);
                        break;
                    }
                    Err(RecvTimeoutError::Disconnected) => continue,
                    Err(RecvTimeoutError::Timeout) => panic!("an admitted check did not start"),
                }
            }
        }
        assert_eq!(releases.len(), 2, "no check was admitted");
        let ran = Arc::new(AtomicBool::new(false));
        let mark = ran.clone();
        let error = in_time(Instant::now() + TIMEOUT, &PLACES, move || mark.store(true, Ordering::SeqCst)).unwrap_err();
        assert_ne!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("too many checks"), "{error}");
        drop(releases);
        let start = Instant::now();
        while PLACES.taken.load(Ordering::SeqCst) > 0 {
            assert!(start.elapsed() < WATCHDOG, "the released checks kept their places");
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(in_time(Instant::now() + TIMEOUT, &PLACES, || 7).unwrap(), 7);
        assert!(!ran.load(Ordering::SeqCst));
    }
}
