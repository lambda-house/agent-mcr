//! The one Git of this app that has the network (MCR-794): it fetches ONE branch, the base of a
//! Work unit the operator is checking or starting. Only the app calls it.
//!
//! Every other Git here has no protocol, no credential helper and, on Unix, no child process
//! (`git::run`). A fetch needs all three, so it must not read the checkout's own configuration:
//! whoever can write in the folder can name a program there (`core.sshCommand`,
//! `credential.*.helper`, `remote.origin.uploadpack`, `hook.*.command`), and it would run as the
//! app. So the fetch runs in a private, temporary bare repository that shares only the checkout's
//! object folder. It lies where no sandboxed session can write (`place`, chosen by the caller):
//! whoever can change its configuration has a program run as well. The system's and the operator's
//! global configuration stay in effect on purpose: the operator's own credential helper, SSH setup
//! and proxy live there, and whoever can write those can run programs without this. The checkout is
//! only read and its one tracking ref moved, both by `git::run`.
//!
//! The address can hold a password, and Git's stderr repeats it: every error here is a fixed
//! sentence.
//!
//! Known limits: the address is the checkout's, so whoever can change `origin` there chooses which
//! host is asked, before the operator sees its name in the check's answer or the start's question.
//! That host learns that it was asked, and SSH or the credential helper signs in to it as they do
//! for a `git fetch` in a terminal; nothing starts without the question. A condition on the folder
//! in the global configuration (`includeIf "gitdir:…"`) sees the temporary folder, not the
//! checkout. A fetch stopped half-way can leave a `tmp_pack_*` in the checkout's object folder, as
//! one stopped in a terminal does; `git gc` removes it. Windows has no process group, so Git's
//! helpers would outlive the time limit with the operator's sign-in: the fetch is refused there
//! until a job object holds them (MCR-794).

use super::*;
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The commit a base branch has on the remote, as fetched just now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub commit: String,
    /// The committer's date, ISO 8601.
    pub date: String,
    /// Text from outside, as the commit has it: clean it before it is shown.
    pub subject: String,
    /// How many commits the checkout's local branch of that name lacks; None without that branch.
    pub behind: Option<u64>,
    /// The branch the remote calls its own, if it was asked and named one.
    pub own: Option<String>,
}

const NETWORK: &str = "https:ssh";
/// The branch's name inside the temporary repository.
const FETCHED: &str = "refs/agent-mcr/base";

/// The temporary repositories' names in their folder, and the file in each that says it is one.
const PREFIX: &str = "fetch-";
const MARK: &str = "agent-mcr-fetch";
/// One this old was left by an app that ended: a fetch takes no longer than its time limit.
const LEFT: Duration = Duration::from_secs(60 * 60);
/// What Git and its helpers have to end by themselves.
const GRACE: Duration = Duration::from_millis(500);

const WINDOWS: &str = "Work units do not start on Windows yet: the app cannot stop a Git fetch there with all it started";
const BUSY: &str = "The base branch of this repository is being fetched already. Wait for that, then check again";
const PLACE: &str = "No private folder could be made for the fetch";
const TIME: &str = "The remote did not answer in time. Check the network connection, then check again";
const MISSING: &str = "The remote has no branch of that name. Correct the base branch, then check again";
const UNREACHABLE: &str = "The remote cannot be reached, or Git is not signed in to it. Check the network connection and your sign-in to its host, then check again";
const UNREAD: &str = "Git could not read this repository";
const SHALLOW: &str = "This checkout is shallow: its history is cut off. Use a full clone for a Work unit";
const PARTIAL: &str = "This checkout is a partial clone: Git left objects out of it. Use a full clone for a Work unit";
const SYMBOLIC: &str = "The remote-tracking branch of the base points at another branch. Name the branch it points at";
const MOVED: &str = "The remote-tracking branch of the base could not be moved: another Git changed it, or it is in the way of another branch. Check again. If this stays, use a new clone for a Work unit";
const REWRITTEN: &str = "Your Git configuration rewrites the address of the remote a second time (url.<base>.insteadOf), so another one would be fetched than this checkout names. Correct that setting, then check again";

/// The full name of the checkout's remote-tracking branch for `branch`.
pub fn tracking(branch: &str) -> String {
    format!("refs/remotes/origin/{branch}")
}

/// Fetches `branch` of the remote at `address` into `checkout` and moves
/// `refs/remotes/origin/<branch>` to it; nothing else in the checkout changes. `timeout` is for
/// the whole call. The caller has checked that `address` is the project's. `place` is the folder
/// for the temporary repository, made if it is missing. With `own` the remote is asked for its own
/// branch too: a remote that does not say leaves the answer without it.
pub fn fetch_branch(checkout: &Path, address: &str, branch: &str, place: &Path, own: bool, timeout: Duration) -> Result<Base, String> {
    if cfg!(windows) {
        return Err(WINDOWS.into());
    }
    let deadline = Instant::now().checked_add(timeout).ok_or(TIME)?;
    let left = || deadline.saturating_duration_since(Instant::now());
    let read = |args: &[&str]| run(checkout, args, left(), 64 * 1024).map_err(local);
    let line = |args: &[&str]| read(args).and_then(succeeded);
    let commit_of = |name: &str| -> Result<Option<String>, String> {
        let out = read(&["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")])?;
        if out.status.success() { succeeded(out).map(Some) } else { Ok(None) }
    };

    let head = format!("refs/heads/{branch}");
    if branch.starts_with('-') || !read(&["check-ref-format", &head])?.status.success() {
        return Err(MISSING.into());
    }
    if line(&["rev-parse", "--is-shallow-repository"])? != "false" {
        return Err(SHALLOW.into());
    }
    // Its missing objects would be asked of a remote its own configuration names
    let promised = "^(extensions\\.partialclone|remote\\..*\\.(promisor|partialclonefilter))$";
    match read(&["config", "--name-only", "--get-regexp", promised])?.status.code() {
        Some(0) => return Err(PARTIAL.into()),
        Some(1) => {}
        _ => return Err(UNREAD.into()),
    }
    let tracking = tracking(branch);
    match read(&["symbolic-ref", "--quiet", &tracking])?.status.code() {
        Some(0) => return Err(SYMBOLIC.into()),
        Some(1) => {}
        _ => return Err(UNREAD.into()),
    }
    let old = commit_of(&tracking)?;
    let local_branch = commit_of(&head)?;

    let objects = PathBuf::from(line(&["rev-parse", "--path-format=absolute", "--git-path", "objects"])?);
    // The same folder for each worktree of a repository
    let _only = Only::enter(&objects).ok_or(BUSY)?;
    let private = Private::new(&line(&["rev-parse", "--show-object-format"])?, objects, place, deadline)?;
    // What the checkout has already, so that only what is new is sent
    if let Some(known) = old.as_ref().or(local_branch.as_ref()) {
        private.line(&["update-ref", FETCHED, known])?;
    }
    // `address` has the operator's `insteadOf` applied once, by the Git that read it. The one that
    // fetches applies it again, and the caller checked the first
    if private.line(&["ls-remote", "--get-url", "--", address])? != address {
        return Err(REWRITTEN.into());
    }
    if let Err(why) = private.fetch(address, &head) {
        let named = if own && why == MISSING { private.own(address) } else { None };
        return Err(named.map_or(why.clone(), |own| format!("{why}. The remote's own branch is {own}")));
    }
    // Read in the temporary repository, which has no replacement refs of the checkout
    let shown = private.line(&["log", "-1", "--no-patch", "--no-ext-diff", "--no-textconv", "--encoding=UTF-8", "--format=%H%x00%cI%x00%s", FETCHED, "--"])?;
    let mut parts = shown.splitn(3, '\0').map(str::to_owned);
    let (Some(commit), Some(date), Some(subject)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(UNREAD.into());
    };
    let behind = match &local_branch {
        Some(have) => {
            let count = private.line(&["rev-list", "--count", &format!("{have}..{commit}"), "--"])?;
            Some(count.parse().map_err(|_| UNREAD)?)
        }
        None => None,
    };

    if old.as_ref() != Some(&commit) {
        // With the old value, or none: a ref another Git moved meanwhile is not overwritten
        let args = ["update-ref", "--no-deref", "-m", "agent-mcr: fetch for a Work unit", &tracking, &commit, old.as_deref().unwrap_or("")];
        if !read(&args)?.status.success() && commit_of(&tracking)?.as_ref() != Some(&commit) {
            return Err(MOVED.into());
        }
    }
    // Last: when no time is left for it, the answer is without it
    let own = own.then(|| private.own(address)).flatten();
    Ok(Base { commit, date, subject, behind, own })
}

/// The repositories a fetch runs for, by their object folder.
static FETCHING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// The one fetch of a repository at a time.
struct Only(PathBuf);

impl Only {
    fn enter(objects: &Path) -> Option<Self> {
        let new = FETCHING.lock().unwrap_or_else(PoisonError::into_inner).insert(objects.to_owned());
        new.then(|| Self(objects.to_owned()))
    }
}

impl Drop for Only {
    fn drop(&mut self) {
        FETCHING.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.0);
    }
}

fn local(error: Error) -> String {
    match error {
        Error::Other(e) if e.kind() == io::ErrorKind::TimedOut => TIME.into(),
        _ => UNREAD.into(),
    }
}

fn succeeded(out: Output) -> Result<String, String> {
    if !out.status.success() {
        return Err(UNREAD.into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end_matches(['\n', '\r']).to_owned())
}

/// The temporary repository, removed when this is dropped.
struct Private {
    git: PathBuf,
    dir: tempfile::TempDir,
    objects: PathBuf,
    /// Settings that switch off each hook the system's or the operator's configuration registers.
    hooks: Vec<String>,
    deadline: Instant,
}

impl Private {
    fn new(format: &str, objects: PathBuf, place: &Path, deadline: Instant) -> Result<Self, String> {
        let git = git_program(deadline).map_err(|e| local(e.into()))?;
        crate::session_tmp::private_folder(place).map_err(|_| PLACE)?;
        sweep(place);
        let mut builder = tempfile::Builder::new();
        builder.prefix(PREFIX);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = builder.tempdir_in(place).map_err(|_| PLACE)?;
        std::fs::write(dir.path().join(MARK), "").map_err(|_| PLACE)?;
        let mut private = Self { git, dir, objects, hooks: Vec::new(), deadline };
        // Before the first Git that writes a ref, which `init` does for HEAD
        private.hooks = private.registered_hooks()?;
        let mut init = local_command(&private.git, private.dir.path());
        private.quiet(&mut init);
        init.args(["init", "--quiet", "--bare", "--template=", &format!("--object-format={format}")]);
        private.alone(init)?;
        Ok(private)
    }

    /// Such a hook is for the operator's own repositories (Git 2.54; `core.hooksPath` does not
    /// reach it), and a confined Git that cannot start it refuses to write a ref.
    fn registered_hooks(&self) -> Result<Vec<String>, String> {
        let mut scan = local_command(&self.git, self.dir.path());
        self.point(&mut scan);
        scan.args(["config", "--name-only", "--null", "--get-regexp", "^hook\\."]);
        #[cfg(unix)]
        confine(&mut scan);
        let found = capture_git(scan, self.deadline, 64 * 1024).map_err(local)?;
        let names = match found.status.code() {
            Some(0) => String::from_utf8(found.stdout).map_err(|_| UNREAD)?,
            Some(1) => String::new(),
            _ => return Err(UNREAD.into()),
        };
        let hooks: BTreeSet<&str> = names.split_terminator('\0').filter_map(|key| key.rsplit_once('.')).map(|(name, _)| name).collect();
        Ok(hooks.iter().map(|hook| format!("{hook}.enabled")).collect())
    }

    /// A Git here without the network, confined as `git::run` confines its own.
    fn line(&self, args: &[&str]) -> Result<String, String> {
        let mut command = local_command(&self.git, self.dir.path());
        self.point(&mut command);
        command.args(args);
        self.alone(command)
    }

    #[cfg_attr(not(unix), allow(unused_mut))] // confined on Unix only
    fn alone(&self, mut command: Command) -> Result<String, String> {
        #[cfg(unix)]
        {
            may_run_alone().map_err(|e| local(e.into()))?;
            confine(&mut command);
        }
        capture_git(command, self.deadline, 1024 * 1024).map_err(local).and_then(succeeded)
    }

    /// Named, not found: `safe.bareRepository=explicit` refuses a bare repository Git finds itself.
    fn point(&self, command: &mut Command) {
        command.env("GIT_DIR", self.dir.path()).env("GIT_OBJECT_DIRECTORY", &self.objects);
        self.quiet(command);
    }

    fn quiet(&self, command: &mut Command) {
        for (index, hook) in self.hooks.iter().enumerate() {
            command.env(format!("GIT_CONFIG_KEY_{index}"), hook).env(format!("GIT_CONFIG_VALUE_{index}"), "false");
        }
        if !self.hooks.is_empty() {
            command.env("GIT_CONFIG_COUNT", self.hooks.len().to_string());
        }
    }

    fn fetch(&self, address: &str, head: &str) -> Result<(), String> {
        let mut command = self.networked();
        command.args(["fetch", "--quiet", "--no-tags", "--no-recurse-submodules", "--no-auto-maintenance", "--no-write-fetch-head", "--"]);
        command.arg(address).arg(format!("+{head}:{FETCHED}"));
        let (fetched, _, said) = to_the_end(command, self.deadline, &RUNNING).map_err(|e| match e.kind() {
            io::ErrorKind::TimedOut => TIME,
            _ => UNREACHABLE,
        })?;
        if fetched {
            return Ok(());
        }
        // Git's own words under LC_ALL=C; what a remote says is prefixed "remote: "
        let missing = said.split(|b| *b == b'\n').any(|line| line.starts_with(b"fatal: couldn't find remote ref "));
        Err(if missing { MISSING } else { UNREACHABLE }.into())
    }

    /// The branch the remote's HEAD names. The checkout's `refs/remotes/origin/HEAD` is from its clone.
    fn own(&self, address: &str) -> Option<String> {
        let mut command = self.networked();
        command.args(["ls-remote", "--quiet", "--symref", "--", address, "HEAD"]);
        let (true, listed, _) = to_the_end(command, self.deadline, &RUNNING).ok()? else { return None };
        let listed = String::from_utf8(listed).ok()?;
        let name = listed.lines().find_map(|line| line.strip_prefix("ref: refs/heads/")?.strip_suffix("\tHEAD"))?;
        // Text from outside: only what the form takes as a base is repeated
        let plain = name.len() <= 200 && !name.starts_with('-') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b));
        plain.then(|| name.to_owned())
    }

    /// Not `local_command`: that one turns off the credential helper and every protocol.
    fn networked(&self) -> Command {
        let mut command = Command::new(&self.git);
        strip_git_env(&mut command);
        self.point(&mut command);
        command
            .arg("--no-pager")
            .args(["-c", if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" }])
            .args(["-c", "core.fsmonitor=false", "-c", "submodule.recurse=false", "-c", "fetch.writeCommitGraph=false"])
            .args(["-c", "gc.auto=0", "-c", "maintenance.auto=false", "-c", "credential.interactive=false"])
            .env("GIT_ALLOW_PROTOCOL", NETWORK)
            // Nobody is there to answer: Git, SSH and Git Credential Manager ask nothing. Another
            // helper of the operator's, or the system's keychain, can still open a window of its own
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env(NO_REPLACE.0, NO_REPLACE.1)
            .env(OPTIONAL_LOCKS.0, OPTIONAL_LOCKS.1)
            // `fetch` reads one of Git's messages
            .env("LC_ALL", "C")
            .env_remove("LANGUAGE")
            .current_dir(self.dir.path());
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
}

/// Removes what an app that ended during a fetch left in `place`: only folders named and
/// marked as `Private` does it, long past any time limit.
fn sweep(place: &Path) {
    for entry in std::fs::read_dir(place).into_iter().flatten().flatten() {
        let ours = entry.file_name().to_str().is_some_and(|name| name.starts_with(PREFIX));
        // Of the entry itself: a link is not followed
        let old = entry.metadata().is_ok_and(|m| m.is_dir() && m.modified().is_ok_and(|at| at.elapsed().is_ok_and(|age| age > LEFT)));
        let marked = || std::fs::symlink_metadata(entry.path().join(MARK)).is_ok_and(|m| m.is_file());
        if ours && old && marked() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The process groups of the networked Git that runs, so that they end with the app.
struct Running(Mutex<Groups>);

struct Groups {
    ids: Vec<u32>,
    quitting: bool,
}

static RUNNING: Running = Running::new();

/// Called as the app quits: stops each fetch with its helpers and lets none start.
pub fn stop_fetches() {
    RUNNING.quit();
}

impl Running {
    const fn new() -> Self {
        Self(Mutex::new(Groups { ids: Vec::new(), quitting: false }))
    }

    fn groups(&self) -> MutexGuard<'_, Groups> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn spawn(&self, command: &mut Command) -> io::Result<Child> {
        let mut groups = self.groups();
        if groups.quitting {
            return Err(io::Error::other("the app is quitting"));
        }
        let child = command.spawn()?;
        groups.ids.push(child.id());
        Ok(child)
    }

    /// Asks the child's group to end, so that Git can remove its unfinished files, then stops what
    /// is left of it. Its exit is not collected yet on Unix, so the group's number is still its own.
    fn end(&self, child: &mut Child) {
        #[cfg(unix)]
        {
            signal(child.id(), libc::SIGTERM);
            let until = Instant::now() + GRACE;
            while signal(child.id(), 0) && Instant::now() < until {
                thread::sleep(Duration::from_millis(5));
            }
        }
        // `quit` signals only a number that is on the list, and `stop` frees this one
        let mut groups = self.groups();
        groups.ids.retain(|id| *id != child.id());
        stop(child);
    }

    fn quit(&self) {
        let mut groups = self.groups();
        groups.quitting = true;
        #[cfg(unix)]
        for id in &groups.ids {
            signal(*id, libc::SIGTERM);
        }
        drop(groups);
        let until = Instant::now() + GRACE;
        while !self.groups().ids.is_empty() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        #[cfg(unix)]
        for id in &self.groups().ids {
            signal(*id, libc::SIGKILL);
        }
    }
}

/// Whether `signal` reached a process of the group `id`. macOS does not count one that has ended
/// and is not collected; Linux does, so there `end` waits its time out.
#[cfg(unix)]
fn signal(id: u32, signal: i32) -> bool {
    // SAFETY: the group is the caller's own child's, whose exit is not collected.
    unsafe { libc::kill(-(id as i32), signal) == 0 }
}

/// Runs `command` until it ends or `deadline`, and stops its whole process group either way: a
/// helper it left behind has the network and the operator's sign-in. Whether it succeeded, and
/// the start of its stdout and of its stderr. `capture` waits for the pipes to close and leaves the
/// group be.
fn to_the_end(mut command: Command, deadline: Instant, running: &Running) -> io::Result<(bool, Vec<u8>, Vec<u8>)> {
    if deadline.saturating_duration_since(Instant::now()).is_zero() {
        return Err(timed_out());
    }
    let mut child = running.spawn(command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()))?;
    let (out, said) = (start_of(child.stdout.take().unwrap()), start_of(child.stderr.take().unwrap()));
    let ended = loop {
        match ended(&mut child) {
            Ok(true) => break Ok(()),
            Ok(false) => {}
            Err(e) => break Err(e),
        }
        if let Err(e) = pause(deadline) {
            break Err(e);
        }
    };
    running.end(&mut child);
    ended?;
    let status = child.wait()?;
    // A program that left the group can hold a pipe: its words are not worth waiting for
    let words = |pipe: Receiver<Vec<u8>>| pipe.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    Ok((status.success(), words(out), words(said)))
}

/// The start of what comes through `pipe`, sent once it is closed.
fn start_of(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (send, start) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut first = Vec::new();
        let _ = pipe.by_ref().take(64 * 1024).read_to_end(&mut first);
        // Read on, so that a full pipe does not hold Git up
        let _ = io::copy(&mut pipe, &mut io::sink());
        let _ = send.send(first);
    });
    start
}

/// Whether the child has ended, without collecting it: a collected process id can be reused,
/// and its group is still to be stopped.
#[cfg(unix)]
fn ended(child: &mut Child) -> io::Result<bool> {
    // SAFETY: an all-zero siginfo_t is a valid value, and waitid writes only to it.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    // SAFETY: as above; the child is this process's own.
    if unsafe { libc::waitid(libc::P_PID, child.id() as libc::id_t, &mut info, flags) } != 0 {
        let error = io::Error::last_os_error();
        return if error.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(error) };
    }
    Ok(info.si_signo != 0)
}

#[cfg(not(unix))]
fn ended(child: &mut Child) -> io::Result<bool> {
    Ok(child.try_wait()?.is_some())
}

#[cfg(all(test, unix))]
pub mod testing;
