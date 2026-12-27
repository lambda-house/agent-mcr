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
    fetch_branch(&remote.checkout, ADDRESS, branch, LIMIT)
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
    assert_eq!(fetch_branch(&linked, ADDRESS, "release/2", LIMIT).unwrap().commit, newer);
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
    let refused = fetch_branch(&remote.checkout, address, "main", LIMIT).unwrap_err();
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
    assert_eq!(fetch_branch(&remote.checkout, ADDRESS, "main", Duration::from_secs(8)).unwrap_err(), TIME);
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

#[test]
fn only_https_and_ssh_have_the_network() {
    let remote = Remote::new();
    remote.commits("main", "second");
    let old = remote.tracked("main");
    // A real repository, so that only the protocol refuses it
    for address in [format!("file://{}", remote.upstream.display()), remote.upstream.display().to_string(), format!("ext::git upload-pack {}", remote.upstream.display())] {
        assert_eq!(fetch_branch(&remote.checkout, &address, "main", LIMIT).unwrap_err(), UNREACHABLE, "{address}");
    }
    assert_eq!(remote.tracked("main"), old);

    let private = Private::new("sha1", remote.checkout.join(".git/objects"), Instant::now() + LIMIT).unwrap();
    let command = private.networked();
    let env = |name: &str| command.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| value).unwrap().to_owned();
    assert_eq!(env("GIT_ALLOW_PROTOCOL"), "https:ssh");
    assert_eq!(env("GIT_TERMINAL_PROMPT"), "0");
    assert_eq!(env("GIT_ASKPASS"), "");
    assert_eq!(env("SSH_ASKPASS_REQUIRE"), "never");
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
    assert_eq!(fetch_branch(&shallow, ADDRESS, "main", LIMIT).unwrap_err(), SHALLOW);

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
    let dir = {
        let private = Private::new("sha1", remote.checkout.join(".git/objects"), Instant::now() + LIMIT).unwrap();
        let dir = private.dir.path().to_path_buf();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(!dir.join("hooks").exists());
        dir
    };
    assert!(!dir.exists());
}
