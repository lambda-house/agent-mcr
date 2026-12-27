//! The one Git of this app that has the network (MCR-794): it fetches ONE branch, the base of a
//! Work unit the operator is checking or starting. Only the app calls it.
//!
//! Every other Git here has no protocol, no credential helper and, on Unix, no child process
//! (`git::run`). A fetch needs all three, so it must not read the checkout's own configuration:
//! whoever can write in the folder can name a program there (`core.sshCommand`,
//! `credential.*.helper`, `remote.origin.uploadpack`, `hook.*.command`), and it would run as the
//! app. So the fetch runs in a private, temporary bare repository that shares only the checkout's
//! object folder. The system's and the operator's global configuration stay in effect on purpose:
//! the operator's own credential helper, SSH setup and proxy live there, and whoever can write
//! those can run programs without this. The checkout is only read and its one tracking ref moved,
//! both by `git::run`.
//!
//! The address can hold a password, and Git's stderr repeats it: every error here is a fixed
//! sentence.
//!
//! Known limits: a condition on the folder in the global configuration (`includeIf "gitdir:…"`)
//! sees the temporary folder, not the checkout. A fetch stopped half-way can leave a `tmp_pack_*`
//! in the checkout's object folder, as one stopped in a terminal does; `git gc` removes it.
//! Windows has no process group here: at the end only Git itself is stopped, not its helpers.

use super::*;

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
}

const NETWORK: &str = "https:ssh";
/// The branch's name inside the temporary repository.
const FETCHED: &str = "refs/agent-mcr/base";

const TIME: &str = "The remote did not answer in time. Check the network connection, then check again";
const MISSING: &str = "The remote has no branch of that name. Correct the base branch, then check again";
const UNREACHABLE: &str = "The remote cannot be reached, or Git is not signed in to it. Run git fetch origin in Terminal in this folder to see why, then check again";
const UNREAD: &str = "Git could not read this repository";
const SHALLOW: &str = "This checkout is shallow: its history is cut off. Run git fetch --unshallow origin in Terminal in this folder, then check again";
const PARTIAL: &str = "This checkout is a partial clone: Git left objects out of it. Use a full clone for a Work unit";
const SYMBOLIC: &str = "The remote-tracking branch of the base points at another branch. Name the branch it points at";
const MOVED: &str = "The remote-tracking branch of the base could not be moved: another Git changed it, or it is in the way of another branch. Run git fetch --prune origin in Terminal in this folder, then check again";

/// The full name of the checkout's remote-tracking branch for `branch`.
pub fn tracking(branch: &str) -> String {
    format!("refs/remotes/origin/{branch}")
}

/// Fetches `branch` of the remote at `address` into `checkout` and moves
/// `refs/remotes/origin/<branch>` to it; nothing else in the checkout changes. `timeout` is for
/// the whole call. The caller has checked that `address` is the project's.
pub fn fetch_branch(checkout: &Path, address: &str, branch: &str, timeout: Duration) -> Result<Base, String> {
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

    let private = Private::new(
        &line(&["rev-parse", "--show-object-format"])?,
        line(&["rev-parse", "--path-format=absolute", "--git-path", "objects"])?.into(),
        deadline,
    )?;
    // What the checkout has already, so that only what is new is sent
    if let Some(known) = old.as_ref().or(local_branch.as_ref()) {
        private.line(&["update-ref", FETCHED, known])?;
    }
    private.fetch(address, &head)?;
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
    drop(private);

    if old.as_ref() != Some(&commit) {
        // With the old value, or none: a ref another Git moved meanwhile is not overwritten
        let args = ["update-ref", "--no-deref", "-m", "agent-mcr: fetch for a Work unit", &tracking, &commit, old.as_deref().unwrap_or("")];
        if !read(&args)?.status.success() && commit_of(&tracking)?.as_ref() != Some(&commit) {
            return Err(MOVED.into());
        }
    }
    Ok(Base { commit, date, subject, behind })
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
    fn new(format: &str, objects: PathBuf, deadline: Instant) -> Result<Self, String> {
        let git = git_program(deadline).map_err(|e| local(e.into()))?;
        let mut builder = tempfile::Builder::new();
        builder.prefix("agent-mcr-fetch-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = builder.tempdir().map_err(|_| "No temporary folder could be made for the fetch")?;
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
        let (fetched, said) = to_the_end(command, self.deadline).map_err(|e| match e.kind() {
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

    /// Not `local_command`: that one turns off the credential helper and every protocol.
    fn networked(&self) -> Command {
        let mut command = Command::new(&self.git);
        strip_git_env(&mut command);
        self.point(&mut command);
        command
            .arg("--no-pager")
            .args(["-c", if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" }])
            .args(["-c", "core.fsmonitor=false", "-c", "submodule.recurse=false", "-c", "fetch.writeCommitGraph=false"])
            .args(["-c", "gc.auto=0", "-c", "maintenance.auto=false"])
            .env("GIT_ALLOW_PROTOCOL", NETWORK)
            // Nobody is there to answer: no prompt in a terminal or a window
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env("GIT_NO_LAZY_FETCH", "1")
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

/// Runs `command` until it ends or `deadline`, and stops its whole process group either way: a
/// helper it left behind has the network and the operator's sign-in. Whether it succeeded, and
/// the start of its stderr. `capture` waits for the pipes to close and leaves the group be.
fn to_the_end(mut command: Command, deadline: Instant) -> io::Result<(bool, Vec<u8>)> {
    if deadline.saturating_duration_since(Instant::now()).is_zero() {
        return Err(timed_out());
    }
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    let mut pipe = child.stderr.take().unwrap();
    let (send, said) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut start = Vec::new();
        let _ = pipe.by_ref().take(64 * 1024).read_to_end(&mut start);
        // Read on, so that a full pipe does not hold Git up
        let _ = io::copy(&mut pipe, &mut io::sink());
        let _ = send.send(start);
    });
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
    // Git's exit is not collected yet on Unix, so the group's number is still its own
    stop(&mut child);
    ended?;
    let status = child.wait()?;
    // A program that left the group can hold the pipe: its words are not worth waiting for
    let said = said.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    Ok((status.success(), said))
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
