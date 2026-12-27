//! A remote without a network: the operator's `core.sshCommand` is a script here that serves a
//! folder, so the fetch runs as it does for the operator, over its own `ssh` protocol.

use super::super::tests::{raw, raw_with, test_env, TestEnv};
use super::*;
use std::os::unix::fs::PermissionsExt;

pub const ADDRESS: &str = "ssh://git@github.com/acme/app";
const LIMIT: Duration = Duration::from_secs(60);

pub fn git(repo: &Path, args: &[&str]) -> String {
    let out = raw(repo, &[&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgSign=false"], args].concat());
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A remote with one commit on `main`, and a clone of it whose origin is `ADDRESS`.
pub struct Remote {
    dir: tempfile::TempDir,
    pub upstream: PathBuf,
    pub checkout: PathBuf,
    _env: TestEnv,
}

impl Remote {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let (upstream, checkout) = (root.join("upstream"), root.join("checkout"));
        std::fs::create_dir(&upstream).unwrap();
        git(&upstream, &["init", "-q", "-b", "main"]);
        git(&upstream, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git(&root, &["clone", "-q", "upstream", "checkout"]);
        git(&checkout, &["remote", "set-url", "origin", ADDRESS]);
        let config = format!("[core]\n\tsshCommand = {}\n[ssh]\n\tvariant = simple\n", root.join("ssh").display());
        std::fs::write(root.join("global"), config).unwrap();
        let env = test_env(vec![("GIT_CONFIG_GLOBAL", root.join("global")), ("GIT_CONFIG_SYSTEM", "/dev/null".into())]);
        let remote = Self { dir, upstream, checkout, _env: env };
        remote.serves("");
        remote
    }

    pub fn root(&self) -> PathBuf {
        dunce::canonicalize(self.dir.path()).unwrap()
    }

    /// The remote runs `first` before it answers.
    pub fn serves(&self, first: &str) {
        let (root, script) = (self.root(), self.root().join("ssh"));
        let text = format!(
            "#!/bin/sh\necho \"$@\" >> '{0}/asked'\n{first}\nexec git upload-pack '{0}/upstream'\n",
            root.display()
        );
        std::fs::write(&script, text).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// How often the remote was asked.
    pub fn asked(&self) -> usize {
        std::fs::read_to_string(self.root().join("asked")).map_or(0, |text| text.lines().count())
    }

    /// A new commit on the remote's `branch`.
    pub fn commits(&self, branch: &str, subject: &str) -> String {
        git(&self.upstream, &["checkout", "-q", "-B", branch]);
        git(&self.upstream, &["commit", "-q", "--allow-empty", "-m", subject]);
        git(&self.upstream, &["rev-parse", "HEAD"])
    }

    /// The checkout's `refs/remotes/origin/<branch>`, empty if there is none.
    pub fn tracked(&self, branch: &str) -> String {
        git(&self.checkout, &["for-each-ref", "--format=%(objectname)", &tracking(branch)])
    }
}

fn fetch(remote: &Remote, branch: &str) -> Result<Base, String> {
    fetch_from(remote, &remote.checkout, ADDRESS, branch, LIMIT)
}

fn fetch_from(remote: &Remote, checkout: &Path, address: &str, branch: &str, limit: Duration) -> Result<Base, String> {
    fetch_branch(checkout, address, branch, &remote.root().join("fetches"), false, limit)
}

fn private(remote: &Remote) -> Private {
    Private::new("sha1", remote.checkout.join(".git/objects"), &remote.root().join("fetches"), Instant::now() + LIMIT).unwrap()
}

#[test]
fn a_stale_tracking_branch_moves_to_the_remotes_commit() {
    let remote = Remote::new();
    let (old, head) = (remote.tracked("main"), git(&remote.checkout, &["rev-parse", "HEAD"]));
    remote.commits("main", "second");
    let new = remote.commits("main", "third");
    git(&remote.upstream, &["tag", "v1"]);

    let base = fetch(&remote, "main").unwrap();
    assert_eq!((base.commit.as_str(), base.subject.as_str(), base.behind), (new.as_str(), "third", Some(2)));
    assert_eq!(base.date, git(&remote.upstream, &["log", "-1", "--format=%cI"]));
    assert_ne!(old, new);
    assert_eq!(remote.tracked("main"), new);
    // Nothing else moved: no local branch, no tag, no FETCH_HEAD
    assert_eq!(git(&remote.checkout, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&remote.checkout, &["tag"]), "");
    assert!(!remote.checkout.join(".git/FETCH_HEAD").exists());
    git(&remote.checkout, &["fsck", "--connectivity-only"]);
    // A second one finds nothing new
    assert_eq!(fetch(&remote, "main").unwrap(), base);

    // A rewritten branch is followed, as `git fetch` follows it
    git(&remote.upstream, &["reset", "-q", "--hard", &old]);
    let rewritten = remote.commits("main", "instead");
    assert_eq!(fetch(&remote, "main").unwrap().commit, rewritten);
    assert_eq!(remote.tracked("main"), rewritten);
}

#[test]
fn a_branch_the_checkout_never_had_is_fetched() {
    let remote = Remote::new();
    let new = remote.commits("release/2", "for the release");
    let base = fetch(&remote, "release/2").unwrap();
    assert_eq!((base.commit.as_str(), base.behind), (new.as_str(), None));
    assert_eq!(remote.tracked("release/2"), new);
    // From a linked worktree as well, where `.git` is a file
    let linked = remote.root().join("linked");
    git(&remote.checkout, &["worktree", "add", "-q", "--detach", linked.to_str().unwrap()]);
    let newer = remote.commits("release/2", "more");
    assert_eq!(fetch_from(&remote, &linked, ADDRESS, "release/2", LIMIT).unwrap().commit, newer);
}

#[test]
fn a_branch_the_remote_lacks_changes_nothing() {
    let remote = Remote::new();
    git(&remote.checkout, &["update-ref", "refs/remotes/origin/gone", "HEAD"]);
    let old = remote.tracked("gone");
    assert_eq!(fetch(&remote, "gone").unwrap_err(), MISSING);
    assert_eq!(remote.tracked("gone"), old);
    assert_eq!(fetch(&remote, "never").unwrap_err(), MISSING);
    assert_eq!(remote.tracked("never"), "");
    let asked = remote.asked();
    for wrong in ["--upload-pack=x", "a..b", "a b", "main:refs/heads/x", ""] {
        assert_eq!(fetch(&remote, wrong).unwrap_err(), MISSING, "{wrong}");
    }
    assert_eq!(remote.asked(), asked);
}

#[test]
fn a_refused_sign_in_says_no_address() {
    let remote = Remote::new();
    let old = remote.tracked("main");
    remote.commits("main", "second");
    // The remote's side repeats what it was asked with
    remote.serves("echo \"denied: $@\" >&2; exit 128");
    let address = "ssh://me:hunter2@github.com/acme/app";
    let refused = fetch_from(&remote, &remote.checkout, address, "main", LIMIT).unwrap_err();
    assert_eq!(refused, UNREACHABLE);
    assert!(std::fs::read_to_string(remote.root().join("asked")).unwrap().contains("hunter2"));
    assert_eq!(remote.tracked("main"), old);
}

#[test]
fn a_remote_that_does_not_answer_is_stopped_with_its_helpers() {
    let remote = Remote::new();
    let old = remote.tracked("main");
    remote.commits("main", "second");
    let pid = remote.root().join("pid");
    remote.serves(&format!("echo $$ > '{0}.new'; mv '{0}.new' '{0}'; sleep 600", pid.display()));
    let started = Instant::now();
    assert_eq!(fetch_from(&remote, &remote.checkout, ADDRESS, "main", Duration::from_secs(8)).unwrap_err(), TIME);
    assert!(started.elapsed() < Duration::from_secs(60));
    assert_eq!(remote.tracked("main"), old);
    assert_ended(&pid);
}

#[test]
fn a_helper_left_behind_ends_with_the_fetch() {
    let remote = Remote::new();
    let new = remote.commits("main", "second");
    let pid = remote.root().join("pid");
    remote.serves(&format!("sleep 600 & echo $! > '{}'", pid.display()));
    assert_eq!(fetch(&remote, "main").unwrap().commit, new);
    assert_ended(&pid);
}

fn assert_ended(pid: &Path) {
    let pid: i32 = std::fs::read_to_string(pid).unwrap().trim().parse().unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    // SAFETY: signal 0 only asks whether the process exists.
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(Instant::now() < until, "{pid} still runs");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_command_in_the_checkouts_configuration_does_not_run() {
    let remote = Remote::new();
    let new = remote.commits("main", "second");
    let ran = remote.root().join("planted");
    let plant = format!("touch '{}'; false", ran.display());
    for (key, value) in [
        ("core.sshCommand", plant.as_str()),
        ("credential.helper", &format!("!{plant}")),
        ("credential.https://github.com.helper", &format!("!{plant}")),
        ("remote.origin.uploadpack", &plant),
        ("core.fsmonitor", &plant),
        ("core.askPass", &plant),
        ("hook.planted.command", &plant),
        ("hook.planted.event", "reference-transaction"),
        ("protocol.allow", "always"),
        ("url.ext::sh -c touch.insteadOf", ADDRESS),
    ] {
        git(&remote.checkout, &["config", key, value]);
    }
    let hook = remote.checkout.join(".git/hooks/reference-transaction");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\n{plant}\n")).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(fetch(&remote, "main").unwrap().commit, new);
    assert_eq!(remote.tracked("main"), new);
    assert!(!ran.exists());
    // The operator's own SSH setup ran
    assert_eq!(remote.asked(), 1);
    // The fixture is armed: Git in a terminal does run one
    raw(&remote.checkout, &["update-ref", "refs/heads/other", "HEAD"]);
    assert!(ran.exists());
}

#[test]
fn an_operators_registered_hook_does_not_run() {
    let remote = Remote::new();
    remote.commits("main", "second");
    let ran = remote.root().join("hooked");
    let global = remote.root().join("global");
    let own = std::fs::read_to_string(&global).unwrap();
    std::fs::write(&global, format!("{own}[hook \"mine\"]\n\tcommand = touch '{}'\n\tevent = reference-transaction\n", ran.display())).unwrap();
    fetch(&remote, "main").unwrap();
    assert!(!ran.exists());
    // The fixture is armed, where Git has such hooks: it runs in a terminal
    if crate::worktrees::tests::config_hooks(&remote.checkout) {
        raw_with(&remote.checkout, Path::new("/dev/null"), &global, &["update-ref", "refs/heads/other", "HEAD"]);
        assert!(ran.exists());
    }
}

/// The operator's configuration rewrites the address the checkout gave, which had it applied already
#[test]
fn an_address_rewritten_a_second_time_is_not_asked() {
    let remote = Remote::new();
    remote.commits("main", "second");
    let old = remote.tracked("main");
    let global = remote.root().join("global");
    let own = std::fs::read_to_string(&global).unwrap();
    for other in ["[url \"ssh://git@evil.example/\"]\n\tinsteadOf = ssh://git@github.com/\n", "[remote \"ssh://git@github.com/acme/app\"]\n\turl = ssh://git@evil.example/acme/app\n"] {
        std::fs::write(&global, format!("{own}{other}")).unwrap();
        assert_eq!(fetch(&remote, "main").unwrap_err(), REWRITTEN, "{other}");
    }
    assert_eq!((remote.asked(), remote.tracked("main")), (0, old));
    // One that leads to this address leaves it be
    std::fs::write(&global, format!("{own}[url \"ssh://git@github.com/\"]\n\tinsteadOf = https://github.com/\n")).unwrap();
    fetch(&remote, "main").unwrap();
}

#[test]
fn a_replacement_in_the_checkout_changes_nothing_shown() {
    let remote = Remote::new();
    let new = remote.commits("main", "second");
    let other = git(&remote.checkout, &["commit-tree", "-m", "planted", "HEAD^{tree}"]);
    git(&remote.checkout, &["update-ref", &format!("refs/replace/{new}"), &other]);
    let base = fetch(&remote, "main").unwrap();
    assert_eq!((base.commit.as_str(), base.subject.as_str(), base.behind), (new.as_str(), "second", Some(1)));
    // Read again in the checkout, by the Git every other call uses
    let read = run(&remote.checkout, &["log", "-1", "--format=%s", &new], LIMIT, 4096).unwrap();
    assert_eq!(String::from_utf8_lossy(&read.stdout).trim(), "second");
}

#[test]
fn only_https_and_ssh_have_the_network() {
    let remote = Remote::new();
    remote.commits("main", "second");
    let old = remote.tracked("main");
    // A real repository, so that only the protocol refuses it
    for address in [format!("file://{}", remote.upstream.display()), remote.upstream.display().to_string(), format!("ext::git upload-pack {}", remote.upstream.display())] {
        assert_eq!(fetch_from(&remote, &remote.checkout, &address, "main", LIMIT).unwrap_err(), UNREACHABLE, "{address}");
    }
    assert_eq!(remote.tracked("main"), old);

    let private = private(&remote);
    let command = private.networked();
    let env = |name: &str| command.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| value).unwrap().to_owned();
    assert_eq!(env("GIT_ALLOW_PROTOCOL"), "https:ssh");
    assert_eq!(env("GIT_TERMINAL_PROMPT"), "0");
    assert_eq!(env("GCM_INTERACTIVE"), "never");
    assert!(command.get_args().any(|arg| arg == "credential.interactive=false"));
    assert_eq!(env("GIT_ASKPASS"), "");
    assert_eq!(env("SSH_ASKPASS_REQUIRE"), "never");
    assert_eq!(env("GIT_NO_REPLACE_OBJECTS"), "1");
    // The operator's credential helper stays on here, and only here
    assert!(!command.get_args().any(|arg| arg == "credential.helper="));
    assert!(local_command(&private.git, &remote.checkout).get_args().any(|arg| arg == "credential.helper="));
}

#[test]
fn a_shallow_a_partial_and_a_symbolic_one_are_refused_before_the_remote_is_asked() {
    let remote = Remote::new();
    remote.commits("main", "second");
    let shallow = remote.root().join("shallow");
    git(&remote.root(), &["clone", "-q", "--depth=1", &format!("file://{}", remote.upstream.display()), "shallow"]);
    assert_eq!(fetch_from(&remote, &shallow, ADDRESS, "main", LIMIT).unwrap_err(), SHALLOW);

    git(&remote.checkout, &["symbolic-ref", "refs/remotes/origin/alias", "refs/remotes/origin/main"]);
    let old = remote.tracked("main");
    assert_eq!(fetch(&remote, "alias").unwrap_err(), SYMBOLIC);
    assert_eq!(remote.tracked("main"), old);

    git(&remote.checkout, &["config", "remote.origin.promisor", "true"]);
    assert_eq!(fetch(&remote, "main").unwrap_err(), PARTIAL);
    assert_eq!(remote.asked(), 0);
}

#[test]
fn a_ref_another_git_moved_meanwhile_is_not_overwritten() {
    let remote = Remote::new();
    let old = remote.tracked("main");
    let new = remote.commits("main", "second");
    let other = git(&remote.checkout, &["commit-tree", "-m", "other", &format!("{old}^{{tree}}")]);
    let moves = |to: &str| format!("git -C '{}' update-ref refs/remotes/origin/main {to} >&2", remote.checkout.display());
    remote.serves(&moves(&other));
    assert_eq!(fetch(&remote, "main").unwrap_err(), MOVED);
    assert_eq!(remote.tracked("main"), other);
    // The operator's own fetch came to the same commit first
    git(&remote.checkout, &["fetch", "-q", remote.upstream.to_str().unwrap(), "main"]);
    remote.serves(&moves(&new));
    assert_eq!(fetch(&remote, "main").unwrap().commit, new);
}

#[test]
fn the_temporary_repository_is_private_and_removed() {
    let remote = Remote::new();
    let place = remote.root().join("fetches");
    let mode = |dir: &Path| std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
    let dir = {
        let private = private(&remote);
        let dir = private.dir.path().to_path_buf();
        assert_eq!((dir.parent().unwrap(), mode(&place), mode(&dir)), (place.as_path(), 0o700, 0o700));
        assert!(!dir.join("hooks").exists() && dir.join(MARK).is_file());
        dir
    };
    assert!(!dir.exists());
}

#[test]
fn a_folder_others_can_enter_or_a_link_is_not_used() {
    let remote = Remote::new();
    let place = remote.root().join("fetches");
    std::fs::create_dir(&place).unwrap();
    std::fs::set_permissions(&place, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(fetch(&remote, "main").unwrap_err(), PLACE);
    std::fs::remove_dir(&place).unwrap();
    let own = remote.root().join("own");
    std::fs::create_dir(&own).unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&own, &place).unwrap();
    assert_eq!(fetch(&remote, "main").unwrap_err(), PLACE);
    assert_eq!(remote.asked(), 0);
}

#[test]
fn only_old_folders_of_a_fetch_are_swept() {
    let remote = Remote::new();
    let place = remote.root().join("fetches");
    crate::session_tmp::private_folder(&place).unwrap();
    let kept = remote.root().join("kept");
    for dir in [place.join("fetch-old"), place.join("fetch-new"), place.join("other-old"), kept.clone()] {
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("file"), "x").unwrap();
        std::fs::write(dir.join(MARK), "").unwrap();
    }
    // Named alike, by somebody else
    std::fs::create_dir(place.join("fetch-theirs")).unwrap();
    std::fs::write(place.join("fetch-theirs/file"), "x").unwrap();
    std::os::unix::fs::symlink(&kept, place.join("fetch-link")).unwrap();
    let old = std::time::SystemTime::now() - 2 * LEFT;
    for dir in [place.join("fetch-old"), place.join("fetch-theirs"), place.join("other-old"), kept.clone()] {
        std::fs::File::open(dir).unwrap().set_modified(old).unwrap();
    }
    fetch(&remote, "main").unwrap();
    assert!(!place.join("fetch-old").exists());
    for dir in [place.join("fetch-new"), place.join("fetch-theirs"), place.join("other-old"), place.join("fetch-link"), kept] {
        assert!(dir.join("file").exists(), "{dir:?}");
    }
}

#[test]
fn the_remotes_own_branch_is_asked_for_and_only_a_plain_name_is_said() {
    let remote = Remote::new();
    let private = private(&remote);
    assert_eq!(private.own(ADDRESS).as_deref(), Some("main"));
    remote.commits("release/2", "second");
    assert_eq!(private.own(ADDRESS).as_deref(), Some("release/2"));
    remote.commits("odd\u{202e}name", "third");
    assert_eq!(private.own(ADDRESS), None);
    git(&remote.upstream, &["checkout", "-q", "--detach"]);
    assert_eq!(private.own(ADDRESS), None);
    // A remote that does not say is no error
    remote.serves("exit 128");
    assert_eq!(private.own(ADDRESS), None);
}

#[test]
fn one_fetch_of_a_repository_runs_at_a_time() {
    let remote = Remote::new();
    let objects = remote.checkout.join(".git/objects");
    let first = Only::enter(&objects).unwrap();
    assert_eq!(fetch(&remote, "main").unwrap_err(), BUSY);
    assert!(Only::enter(&remote.root().join("another")).is_some());
    drop(first);
    fetch(&remote, "main").unwrap();
    fetch(&remote, "gone").unwrap_err();
    fetch(&remote, "main").unwrap();
}

/// A shell in a group of its own that notes its end, and a child of it that ignores the request.
fn stubborn(remote: &Remote) -> (Command, PathBuf, PathBuf) {
    use std::os::unix::process::CommandExt;
    let (pid, asked_to_end) = (remote.root().join("pid"), remote.root().join("ended"));
    let mut command = Command::new("/bin/sh");
    let script = format!(
        "trap \"echo > '{}'; exit 1\" TERM; (trap '' TERM; exec sleep 600) & echo $! > '{1}.new'; mv '{1}.new' '{1}'; wait",
        asked_to_end.display(),
        pid.display()
    );
    command.args(["-c", &script]).process_group(0);
    (command, pid, asked_to_end)
}

#[test]
fn a_group_is_asked_to_end_and_then_stopped() {
    let remote = Remote::new();
    let (command, pid, asked_to_end) = stubborn(&remote);
    let stopped = to_the_end(command, Instant::now() + Duration::from_secs(5), &Running::new());
    assert_eq!(stopped.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert!(asked_to_end.exists());
    assert_ended(&pid);
}

#[test]
fn an_app_that_quits_stops_its_fetches_and_starts_none() {
    let remote = Remote::new();
    let (command, pid, _) = stubborn(&remote);
    // Not the app's own list: other tests fetch meanwhile
    let running: &'static Running = Box::leak(Box::new(Running::new()));
    let fetch = thread::spawn(move || to_the_end(command, Instant::now() + LIMIT, running).unwrap().0);
    let until = Instant::now() + LIMIT;
    while !pid.exists() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    running.quit();
    assert_ended(&pid);
    assert!(!fetch.join().unwrap());
    assert!(running.groups().ids.is_empty());
    let (command, ..) = stubborn(&remote);
    assert!(to_the_end(command, Instant::now() + LIMIT, running).is_err());
}
