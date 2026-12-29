//! The harness creates linked worktrees and only removes ones it can identify as its own.

use crate::git;
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, Instant};

const OWNER_FILE: &str = "agent-mcr-owner";
const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;

/// What a `worktree` that is no `Request` is refused with
pub const NOT_A_REQUEST: &str = "worktree must be {repo, branch, base} or {repo, commit}, with string values";

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Request {
    Branch(Branch),
    Scratch(Scratch),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    repo: PathBuf,
    branch: String,
    base: String,
    /// The full commit a new branch starts at, where `base` may move meanwhile (MCR-794). `base` stays the name the
    /// clean-up asks whether the branch is merged into
    #[serde(default)]
    start: Option<String>,
    #[serde(default)]
    disposable: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scratch {
    repo: PathBuf,
    commit: String,
    #[serde(default)]
    disposable: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Managed {
    pub path: PathBuf,
    repo: PathBuf,
    admin: PathBuf,
    owner: String,
    checkout: Checkout,
    /// Relative paths below the worktree whose ignored files may go with it,
    /// besides any `target`, `node_modules` or `dist` folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    disposable: Vec<String>,
}

/// Why a look at a checkout stopped. `unread`: what was asked could not be
/// had, so it says nothing about the checkout's content: its folder is
/// missing or cannot be read (a volume that went away), a file in it cannot
/// be read, or Git did not start or answer. Any other is a finding: changes,
/// unpushed commits, another owner, Git's own refusal (MCR-233 review, P3 1).
/// `gone`: the finding that the folder was removed while its repository
/// stayed, so there is no checkout to keep.
#[derive(Debug)]
pub struct Fault {
    pub why: String,
    pub unread: bool,
    pub gone: bool,
}

impl Fault {
    fn unread(why: impl Into<String>) -> Self {
        Self { why: why.into(), unread: true, gone: false }
    }
}

impl From<String> for Fault {
    fn from(why: String) -> Self {
        Self { why, unread: false, gone: false }
    }
}

impl From<&str> for Fault {
    fn from(why: &str) -> Self {
        why.to_string().into()
    }
}

impl From<Fault> for String {
    fn from(fault: Fault) -> Self {
        fault.why
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// An error of a file-system read: a missing file is a finding (`missing`),
/// any other error says only that it could not be read
fn read_fault(e: &io::Error, missing: impl FnOnce() -> String) -> Fault {
    if e.kind() == io::ErrorKind::NotFound {
        missing().into()
    } else {
        Fault::unread(e.to_string())
    }
}

const MAX_DISPOSABLE: usize = 32;

/// Exact relative paths under the worktree root, written with `/`: no
/// absolute path, drive, backslash, empty, `.` or `..` part, and no `.git`.
fn disposable_paths(paths: &[String]) -> Result<Vec<String>, String> {
    if paths.len() > MAX_DISPOSABLE {
        return Err(format!("worktree.disposable takes at most {MAX_DISPOSABLE} paths"));
    }
    paths
        .iter()
        .map(|path| {
            let fine = !path.is_empty()
                && path.len() <= 256
                && !path.chars().any(|c| c.is_control() || c == '\\' || c == ':')
                && path
                    .split('/')
                    .all(|part| !matches!(part, "" | "." | ".." | ".git"));
            if fine {
                Ok(path.clone())
            } else {
                Err(format!("worktree.disposable: {path:?} must be a relative path below the worktree, with / between names and no empty, ., .. or .git part"))
            }
        })
        .collect()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
enum Checkout {
    Branch { branch: String, base: String },
    Scratch { commit: String },
}

pub fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Managed>, D::Error> {
    Ok(serde_json::Value::deserialize(d)
        .ok()
        .and_then(|v| serde_json::from_value(v).ok()))
}

/// After launch fails before spawning, try to undo the checkout, provided it
/// still contains exactly the starting commit and has no changes.
pub struct Pending {
    managed: Option<Managed>,
    head: String,
    /// The note for a branch `create` made for this checkout, which stays
    /// when the checkout is undone (`kept_branch_note`)
    created: Option<String>,
}

impl Pending {
    /// A Unit reserves a new branch or one exact detached commit. A tag
    /// that peels to some other object is not the head the operator named.
    pub fn matches_unit(&self, repository: &Path, head: Option<&str>) -> bool {
        self.worktree().repo == repository
            && match (&self.worktree().checkout, head) {
                (Checkout::Scratch { commit }, Some(id)) => commit == id,
                (Checkout::Branch { .. }, None) => self.created.is_some(),
                _ => false,
            }
    }

    pub fn worktree(&self) -> &Managed {
        self.managed.as_ref().expect("pending worktree")
    }

    /// The checkout is still on its branch, or detached, at the commit it was made at: asked right before a Unit's
    /// member starts in it (MCR-794)
    pub fn still_at_head(&self) -> Result<(), String> {
        let head = self.worktree().check_checkout(Instant::now() + Duration::from_secs(8))?;
        if head != self.head {
            return Err("The new checkout is no longer at the commit it was made at".into());
        }
        Ok(())
    }

    /// What a launch that fails after `create` adds to its refusal when
    /// `create` made the branch: a drop undoes the checkout, never the
    /// branch (MCR-233 review, P3). None for a branch that existed
    pub fn created_branch(&self) -> Option<&str> {
        self.created.as_deref()
    }

    pub fn keep(mut self) -> Managed {
        self.managed.take().expect("pending worktree")
    }
}

impl Pending {
    /// Undoes the checkout now, as a drop would, and when it cannot, says
    /// what stays and why (review 18100). Its own deadline, as a drop's: the
    /// caller's may be spent. A command that removes the checkout is given
    /// only for one still verified as the harness's with nothing in its
    /// folder or index; any other is left for inspection (review 18322).
    fn roll_back(mut self) -> Result<(), String> {
        let tree = self.managed.take().expect("pending worktree");
        let deadline = Instant::now() + ROLLBACK;
        let Err(Fault { why: reason, .. }) = tree.remove(deadline, Some(&self.head)) else {
            return Ok(());
        };
        let deadline = Instant::now() + ROLLBACK;
        let state = tree.kept_state(deadline);
        let symbolic = match &tree.checkout {
            Checkout::Branch { branch, .. } => run(
                &tree.repo,
                &["symbolic-ref", "-q", &format!("refs/heads/{branch}")],
                deadline,
            )
            .is_ok_and(|out| out.status.success())
            .then_some(branch.as_str()),
            Checkout::Scratch { .. } => None,
        };
        Err(kept_note(&tree, &reason, &state, symbolic))
    }
}

/// What a checkout the rollback could not remove holds (review 18322).
enum Kept {
    /// No longer verified as the checkout the harness made, with why.
    Unverified(String),
    /// Verified, but its folder or index holds something, or could not be read.
    Work(String),
    /// Verified, nothing in its folder but `.git` and nothing in its index.
    Empty,
}

/// The recovery note for a kept checkout. Paths appear only in its text,
/// commands only as templates. Only `Kept::Empty` gets a removal command:
/// a forced removal of an unverified folder can delete another checkout,
/// and of a dirty one its work, staged content included (review 18322).
fn kept_note(tree: &Managed, reason: &str, state: &Kept, symbolic: Option<&str>) -> String {
    let (path, admin, repo) = (tree.path.display(), tree.admin.display(), tree.repo.display());
    let mut note = match state {
        Kept::Unverified(why) => format!(
            ". The worktree is left for you to inspect, because {reason}, and the harness can no longer confirm it is the checkout it made: {why}. It was last known in the folder {path}, registered with Git in {admin}, of the repository {repo}. The harness gives no command to remove it: what is there now may be another checkout or someone's work"
        ),
        Kept::Work(why) => format!(
            ". The worktree is left for you to inspect, because {reason}, and {why}, which may be work: the harness gives no command to remove it. It stays in the folder {path}, registered with Git in {admin}, of the repository {repo}"
        ),
        Kept::Empty => format!(
            ". The worktree is kept, because {reason}: the harness removes only the checkout it made as asked. It holds nothing but its `.git` file, and its index is empty. It stays in the folder {path} and is registered with Git in {admin}. While both are still so, `git -C <repository> worktree remove --force -- <folder>` with the repository {repo} and that folder removes it"
        ),
    };
    if let Some(branch) = symbolic {
        note.push_str(&format!(
            ". The branch name {branch} is a symbolic ref now, and a retry with it is refused: retry with a different branch that is a branch of its own, or first settle which branch {branch} should be, so that it is a branch of its own again, and then retry"
        ));
    }
    note
}

const ROLLBACK: Duration = Duration::from_secs(3);

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(tree) = self.managed.take() {
            let deadline = Instant::now() + ROLLBACK;
            if let Err(reason) = tree.remove(deadline, Some(&self.head)) {
                eprintln!(
                    "Could not roll back worktree {}: {reason}",
                    tree.path.display()
                );
            }
        }
    }
}

/// What `create` says of a `repo` that is a folder inside a checkout: the
/// app says it in the operator's words (MCR-233). A bare repository is
/// refused before it, with Git's own text (`rev-parse --show-toplevel`
/// fails there).
pub const NOT_A_ROOT: &str = "worktree.repo must be the root of a Git checkout";

/// The operator's request from the New agent dialog (MCR-233), in the shape
/// `create` takes from an agent. `repo` is the folder the app checked, never
/// a path the page names. The branch and the base are the page's text: they
/// get the checks an agent's get, here before anything is asked of the
/// service and in `create` again, with Git's own. No base: what the folder
/// has checked out.
pub fn operator_request(repo: &Path, branch: &str, base: Option<&str>) -> Result<serde_json::Value, String> {
    let branch = branch.trim();
    if branch.is_empty() {
        return Err("Name the branch to work on".into());
    }
    plain_branch(branch)?;
    let base = base.map(str::trim).filter(|base| !base.is_empty()).unwrap_or("HEAD");
    plain_revision(base)?;
    let repo = repo.to_str().ok_or("The folder's path is not valid UTF-8")?;
    Ok(serde_json::json!({"repo": repo, "branch": branch, "base": base}))
}

/// A worktree's repository, Git folder or track stays in `within`, when one
/// is given, or below it. Compares paths only
pub fn allowed(path: &Path, within: Option<&Path>, home: &Path) -> Result<(), String> {
    if let Some(within) = within {
        if !path.starts_with(within)
            || (path != within && crate::agent::guarded(path, Some(home)))
        {
            return Err(format!(
                "Refused: Git worktrees must stay in your folder ({}) or below it",
                within.display()
            ));
        }
    }
    Ok(())
}

/// The path of a session's folder as the runner gets it. One that is not text
/// is refused: its text names another folder (MCR-447)
pub fn folder_text(dir: &Path) -> Result<&str, String> {
    dir.to_str().ok_or_else(|| format!("{} has a name that is not text, so no session is started there", dir.display()))
}

/// The folder whose `wt` holds a repository's worktrees where their request names no track
fn beside(repo: &Path, common: &Path) -> Result<PathBuf, String> {
    let main = common.parent().filter(|_| common.file_name() == Some(OsStr::new(".git"))).unwrap_or(repo);
    Ok(main.parent().ok_or("The repository has no parent folder for worktrees")?.to_path_buf())
}

/// Where `create` puts the worktrees of `repo`, with every link resolved. It makes nothing: the
/// folder may not be there yet. It asks Git, so never with the store locked
pub fn checkouts(repo: &Path) -> Result<PathBuf, String> {
    let repo = canonical(repo)?;
    let common = git_path(&repo, "--git-common-dir", Instant::now() + Duration::from_secs(8))?;
    Ok(beside(&repo, &common)?.join("wt"))
}

/// Display only. Unlike Managed this never gives the harness a checkout to remove.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct LiveTree {
    path: PathBuf,
    repo: PathBuf,
    branch: Option<String>,
}

pub fn saved_tree<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<LiveTree>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).ok())
}

impl Managed {
    pub fn live_tree(&self) -> LiveTree {
        let branch = match &self.checkout {
            Checkout::Branch { branch, .. } => Some(branch.clone()),
            Checkout::Scratch { .. } => None,
        };
        // create verified admin as <common>/worktrees/<id>. The source repo
        // may itself be linked. Keep it unchanged for ownership and removal.
        let repo = self.admin.parent().and_then(Path::parent)
            .filter(|common| common.file_name() == Some(OsStr::new(".git")))
            .and_then(Path::parent).unwrap_or(&self.repo);
        LiveTree { path: self.path.clone(), repo: repo.to_owned(), branch }
    }
}

/// Missing metadata can be all that remains of a removed worktree. Only
/// positive evidence of a different checkout supersedes the saved location.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveFolder {
    NoGit,
    Checkout(Option<LiveTree>),
}

pub fn live_tree(dir: &Path) -> Result<LiveFolder, String> {
    if !dir.is_absolute() {
        return Ok(LiveFolder::NoGit);
    }
    let mut linked = false;
    for folder in dir.ancestors() {
        match fs::metadata(folder.join(".git")) {
            Ok(meta) => {
                if folder == dir && meta.is_dir() {
                    return Ok(LiveFolder::Checkout(None));
                }
                linked = meta.is_file();
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    if !linked {
        return Ok(LiveFolder::NoGit);
    }
    let MainCheckout::At(repo) = main_checkout(dir)? else { return Ok(LiveFolder::Checkout(None)) };
    let deadline = Instant::now() + Duration::from_secs(8);
    let path = git_path(dir, "--show-toplevel", deadline)?;
    if path == repo {
        return Ok(LiveFolder::Checkout(None));
    }
    let head = run(dir, &["symbolic-ref", "-q", "HEAD"], deadline)?;
    let branch = match head.status.code() {
        Some(0) => Some(line(&head.stdout)?.strip_prefix("refs/heads/").ok_or("Unexpected HEAD")?.to_owned()),
        Some(1) => None,
        _ => return Err("Cannot read the worktree branch".into()),
    };
    Ok(LiveFolder::Checkout(Some(LiveTree { path, repo, branch })))
}

/// Recheck the runner's folder on a start. Display metadata alone grants nothing.
pub fn registered_main(cwd: &Path) -> Option<PathBuf> {
    let cwd = canonical(cwd).ok()?;
    let MainCheckout::At(main) = main_checkout(&cwd).ok()? else { return None };
    let top = git_path(&cwd, "--show-toplevel", Instant::now() + Duration::from_secs(8)).ok()?;
    let common = main.join(".git");
    (top != main && cwd.starts_with(&top) && crate::changes::registered(&common, &top)).then_some(main)
}

/// What Git says of the main checkout around a folder
#[derive(Debug, PartialEq, Eq)]
pub enum MainCheckout {
    /// Its top folder
    At(PathBuf),
    /// A bare repository, a submodule or metadata kept elsewhere
    Without,
    /// No repository holds the folder
    NoRepository,
}

/// The main checkout's top folder of the repository around `dir`, where Claude Code keeps the trust of each of its
/// worktrees (MCR-669). Any answer of Git but a path or its plain "not a repository" is an error: a repository it
/// refuses to read is still one. It asks Git, so never with the store locked
pub fn main_checkout(dir: &Path) -> Result<MainCheckout, String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let common = match git_path(dir, "--git-common-dir", deadline) {
        Ok(common) => common,
        // A `.git` that leads nowhere has other words after the colon. One that Git skips as damaged is looked for here
        Err(fault) => {
            let none = |up: &Path| fs::symlink_metadata(up.join(".git")).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
            let outside = fault.why.contains("not a git repository (or any") && dir.ancestors().all(none);
            return if outside { Ok(MainCheckout::NoRepository) } else { Err(fault.why) };
        }
    };
    let Some(main) = common.parent().filter(|_| common.file_name() == Some(OsStr::new(".git"))) else { return Ok(MainCheckout::Without) };
    // Git's own word that it is one: a bare repository may be named .git too, and settings may name another folder
    Ok(match git_path(main, "--show-toplevel", deadline) {
        Ok(top) if top == main => MainCheckout::At(top),
        _ => MainCheckout::Without,
    })
}

pub fn create(
    request: Request,
    track: Option<&Path>,
    within: Option<&Path>,
    home: &Path,
    owner: &str,
) -> Result<Pending, String> {
    let (repo, disposable) = match &request {
        Request::Branch(branch) => (&branch.repo, &branch.disposable),
        Request::Scratch(scratch) => (&scratch.repo, &scratch.disposable),
    };
    let disposable = disposable_paths(disposable)?;
    if !repo.is_absolute() {
        return Err("worktree.repo must be an absolute path".into());
    }
    let repo = canonical(repo)?;
    let allowed = |path: &Path| allowed(path, within, home);
    allowed(&repo)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    if git_path(&repo, "--show-toplevel", deadline)? != repo {
        return Err(NOT_A_ROOT.into());
    }
    let common = git_path(&repo, "--git-common-dir", deadline)?;
    allowed(&common)?;
    let track = match track {
        Some(track) => canonical(track)?,
        None => beside(&repo, &common)?,
    };
    allowed(&track)?;
    // Before the branch and the checkout are made: the rollback reads Git's
    // answers as text, so it could not undo a checkout there
    folder_text(&track)?;
    let root = track.join("wt");
    allowed(&root)?;
    if root.starts_with(&common) {
        return Err("The worktree folder must be outside Git metadata".into());
    }
    let (checkout, name, add, start) = match request {
        Request::Branch(Branch { branch, base, start, .. }) => {
            let name = branch_folder(&repo, &branch, deadline)?;
            let full = format!("refs/heads/{branch}");
            if let Some(start) = &start {
                if commit(&repo, start, deadline)? != *start {
                    return Err("worktree.start must be a full commit id".into());
                }
            }
            let (base, new_head) = match start {
                // The commit is all a named start needs: a fetch may have pruned the remote's branch since (MCR-794).
                // The clean-up still asks for it by this name, and a missing one holds nothing
                Some(start) if base.starts_with("refs/remotes/") => {
                    checked(&repo, &["check-ref-format", &base], deadline)?;
                    (base, start)
                }
                start => {
                    let base_head = commit(&repo, &base, deadline)?;
                    let base_ref = checked(
                        &repo,
                        &["rev-parse", "--symbolic-full-name", "--verify", "--end-of-options", &base],
                        deadline,
                    )?;
                    let base = match line(&base_ref.stdout)? {
                        r if r == full => return Err("The worktree branch cannot also be its base".into()),
                        r if r.starts_with("refs/heads/") || r.starts_with("refs/remotes/") => r.to_owned(),
                        _ => base_head.clone(),
                    };
                    (base, start.unwrap_or(base_head))
                }
            };
            // A symbolic branch name (MCR-204 review 18097) would send the
            // checkout, or a new branch, to the ref it names. This refuses
            // only a name symbolic now: one made symbolic after this and
            // before the add is followed by Git's add, and the identity check
            // after it refuses the checkout and names the worktree it keeps
            // (review 18100).
            let symbolic = run(&repo, &["symbolic-ref", "-q", &full], deadline)?;
            match symbolic.status.code() {
                Some(1) => {}
                Some(0) => return Err(format!("The worktree branch {branch} is a symbolic ref: refused")),
                _ => return Err(failure(&symbolic)),
            }
            let exists = run(&repo, &["show-ref", "--verify", "--quiet", &full], deadline)?;
            let (add, start) = match exists.status.code() {
                Some(0) => (
                    Add::Existing(branch.clone()),
                    commit(&repo, &full, deadline)?,
                ),
                Some(1) => {
                    let version = git::version(&repo, deadline.saturating_duration_since(Instant::now()))
                        .map_err(|e| e.to_string())?;
                    may_create_branch(version)?;
                    (Add::Branch(branch.clone()), new_head)
                }
                _ => return Err(failure(&exists)),
            };
            (Checkout::Branch { branch, base }, name, add, start)
        }
        Request::Scratch(Scratch {
            commit: revision, ..
        }) => {
            let head = commit(&repo, &revision, deadline)?;
            (
                Checkout::Scratch {
                    commit: head.clone(),
                },
                format!("scratch-{owner}"),
                Add::Scratch,
                head,
            )
        }
    };
    match fs::create_dir(&root) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("Cannot create {}: {e}", root.display())),
    }
    if !fs::symlink_metadata(&root).is_ok_and(|m| m.is_dir()) || canonical(&root)? != root {
        return Err(format!(
            "Worktree directory {} must be a real directory",
            root.display()
        ));
    }

    let path = root.join(name);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        _ => {
            return Err(format!(
                "Worktree path already exists or cannot be checked: {}",
                path.display()
            ))
        }
    }
    let operand = path.as_os_str();
    // A new branch is created here, not by `worktree add -b`, which runs
    // `git branch` as a child: so every step that updates a ref or the index
    // runs alone on Unix and starts no hook registered in configuration
    // (MCR-204). The empty old value refuses a branch that exists by now, and
    // `--no-deref` a symbolic ref there, dangling or not, instead of writing
    // the ref it names.
    let kept = match &add {
        Add::Branch(branch) => {
            let full = format!("refs/heads/{branch}");
            let message = format!("branch: Created from {start}");
            checked(
                &repo,
                &["update-ref", "--no-deref", "-m", &message, &full, &start, ""],
                deadline,
            )
            .map_err(|reason| format!("Cannot create branch {branch}: {reason}"))?;
            // Never deleted again here: once created, another checkout can
            // take the branch before the add, and no Git command deletes it
            // only if nobody else has (review 18097). A failure names it.
            Some(kept_branch_note(branch, &start))
        }
        _ => None,
    };
    let add_args: Vec<&OsStr> = match &add {
        Add::Branch(branch) | Add::Existing(branch) => vec![
            "worktree".as_ref(),
            "add".as_ref(),
            "--no-checkout".as_ref(),
            "--no-guess-remote".as_ref(),
            "--".as_ref(),
            operand,
            branch.as_ref(),
        ],
        Add::Scratch => vec![
            "worktree".as_ref(),
            "add".as_ref(),
            "--no-checkout".as_ref(),
            "--detach".as_ref(),
            "--".as_ref(),
            operand,
            start.as_ref(),
        ],
    };
    let result = (|| -> Result<Pending, String> {
        checked(&repo, &add_args, deadline)?;
        let admin = git_path(&path, "--absolute-git-dir", deadline)?;
        if git_path(&path, "--git-common-dir", deadline)? != common
            || admin.parent() != Some(common.join("worktrees").as_path())
        {
            return Err("Git did not create a linked worktree for this repository".into());
        }
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(admin.join(OWNER_FILE))
            .and_then(|mut f| f.write_all(owner.as_bytes()))
            .map_err(|e| format!("Cannot record worktree ownership: {e}"))?;
        let pending = Pending {
            managed: Some(Managed {
                path: path.clone(),
                repo,
                admin,
                owner: owner.to_owned(),
                checkout,
                disposable,
            }),
            head: start.clone(),
            created: kept.clone(),
        };
        let checkout = (|| -> Result<(), String> {
            pending.worktree().check_checkout(deadline)?;
            // Read filter settings from the new checkout, where onbranch and gitdir
            // includes can differ from the source. Checkout-index never overwrites
            // files that have appeared since the worktree was reserved.
            checked(&path, &["read-tree", "HEAD"], deadline)?;
            checked(&path, &["checkout-index", "--all", "--index"], deadline)?;
            Ok(())
        })();
        match checkout {
            Ok(()) => Ok(pending),
            Err(reason) => Err(match pending.roll_back() {
                Ok(()) => reason,
                Err(kept) => format!("{reason}{kept}"),
            }),
        }
    })();
    result.map_err(|reason| {
        format!(
            "Cannot prepare worktree {}: {reason}{}",
            path.display(),
            kept.as_deref().unwrap_or("")
        )
    })
}

/// The note for a branch the harness created and keeps: the name only in its
/// text, the command a template (review 18100).
fn kept_branch_note(branch: &str, start: &str) -> String {
    format!(
        ". The branch {branch} was created at {start} and is kept: a retry with the same branch checks it out as an existing branch, and `git branch -d -- <branch>` with that branch deletes it while no checkout uses it"
    )
}

enum Add {
    Existing(String),
    Branch(String),
    Scratch,
}

/// The first Git whose create-only `update-ref --no-deref` refuses a dangling
/// symbolic ref instead of replacing it: upstream 450fc2bace ("refs: do not
/// clobber dangling symrefs"), first released in v2.52.0, in no 2.51.x
/// (review 18100).
const REFUSES_DANGLING: (u32, u32) = (2, 52);

/// Whether the harness may create a new branch with a Git of `version`. An
/// unreadable version fails closed; the request can name a branch that
/// exists instead.
fn may_create_branch(version: Option<(u32, u32)>) -> Result<(), String> {
    match version {
        Some(version) if version >= REFUSES_DANGLING => Ok(()),
        found => Err(format!(
            "Creating a new worktree branch needs Git {}.{} or later, whose branch creation never replaces a symbolic ref; found {}. Create the branch yourself and ask for it as an existing branch",
            REFUSES_DANGLING.0,
            REFUSES_DANGLING.1,
            found.map_or("a version that cannot be read".into(), |(major, minor)| format!("Git {major}.{minor}"))
        )),
    }
}

/// What no branch name is, asked before Git's own `check-ref-format`.
fn plain_branch(branch: &str) -> Result<(), String> {
    if branch.is_empty() || branch.starts_with('-') || branch == "HEAD" || branch.len() > 200 {
        return Err("Invalid worktree branch name".into());
    }
    Ok(())
}

/// What no revision is, asked before Git resolves it.
fn plain_revision(revision: &str) -> Result<(), String> {
    if revision.is_empty()
        || revision.starts_with('-')
        || revision.len() > 1024
        || revision.chars().any(char::is_control)
    {
        return Err("Invalid worktree revision".into());
    }
    Ok(())
}

fn branch_folder(repo: &Path, branch: &str, deadline: Instant) -> Result<String, String> {
    plain_branch(branch)?;
    let full = format!("refs/heads/{branch}");
    if !run(repo, &["check-ref-format", &full], deadline)?
        .status
        .success()
    {
        return Err("Invalid worktree branch name".into());
    }
    let mut folder = String::new();
    for byte in branch.bytes() {
        if byte.is_ascii_alphanumeric() || b".-_".contains(&byte) {
            folder.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            write!(folder, "%{byte:02X}").unwrap();
        }
    }
    if folder.len() > 200 {
        return Err("Worktree branch name is too long for a folder".into());
    }
    Ok(folder)
}

impl Managed {
    /// Removes the checkout when it is clean and merged or pushed; otherwise
    /// says why it stays, and whether that is a finding about its content or
    /// only that something could not be read (`Fault::unread`)
    pub fn cleanup(&self, deadline: Instant) -> Result<u64, Fault> {
        self.remove(deadline, None)
    }

    /// Whether Git itself has no entry for this checkout any more, as after
    /// `git worktree remove`. A folder that is only away (its volume is not
    /// there, or somebody deleted it) leaves the entry in the repository
    pub fn unregistered(&self) -> bool {
        fs::symlink_metadata(&self.repo).is_ok_and(|m| m.is_dir())
            && fs::symlink_metadata(&self.admin).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    }

    fn remove(&self, deadline: Instant, rollback_head: Option<&str>) -> Result<u64, Fault> {
        self.verify_owner(deadline)?;
        let head = self.check_checkout(deadline)?;
        if let Some(original) = rollback_head {
            if original != head {
                return Err("the checkout moved after creation".into());
            }
        } else if let Checkout::Branch { branch, base } = &self.checkout {
            let remote = format!("refs/remotes/origin/{branch}");
            if !contains(&self.path, &remote, &head, deadline)?
                && !contains(&self.path, base, &head, deadline)?
            {
                return Err(format!("branch {branch} has an unpushed or unmerged HEAD (checked local {remote} and base {base})").into());
            }
        }
        let status = checked(
            &self.path,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
            deadline,
        )?;
        if !status.stdout.is_empty() {
            return Err("the worktree has uncommitted or untracked changes".into());
        }
        // Ignore rules often cover local configuration as well as build output.
        // Only the generated directories named here, and the paths the request
        // named as disposable, may go away with the checkout.
        let ignored = checked(
            &self.path,
            &[
                "ls-files",
                "-o",
                "-i",
                "--exclude-standard",
                "--directory",
                "-z",
            ],
            deadline,
        )?;
        let outside = |path: &[u8]| {
            let directory = path
                .iter()
                .rposition(|b| *b == b'/')
                .map_or(&b""[..], |last| &path[..last]);
            let entry = path.strip_suffix(b"/").unwrap_or(path);
            let disposable = self.disposable.iter().any(|d| {
                entry.strip_prefix(d.as_bytes()).is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/"))
            });
            !disposable
                && !directory
                    .split(|b| *b == b'/')
                    .any(|part| matches!(part, b"target" | b"node_modules" | b"dist"))
        };
        let mut stray = false;
        let mut parents = Vec::new();
        for path in ignored.stdout.split(|b| *b == 0).filter(|path| !path.is_empty()) {
            if !outside(path) {
                continue;
            }
            // Git names a directory alone when everything in it is ignored, also
            // when only a deeper path in it is disposable: look inside such a one.
            let entry = path.strip_suffix(b"/").unwrap_or(path);
            let parent = path.ends_with(b"/").then(|| {
                self.disposable.iter().find(|d| {
                    d.as_bytes()
                        .strip_prefix(entry)
                        .is_some_and(|rest| rest.starts_with(b"/"))
                })
            });
            match parent.flatten() {
                Some(d) => parents.push(d[..entry.len()].to_string()),
                None => {
                    stray = true;
                    break;
                }
            }
        }
        for parent in &parents {
            if stray {
                break;
            }
            let mut args = vec![
                "ls-files".to_string(),
                "-o".into(),
                "-i".into(),
                "--exclude-standard".into(),
                "-z".into(),
                "--".into(),
                format!(":(literal){parent}/"),
            ];
            // Excluding the disposable paths only keeps the listing short: every
            // file listed still goes through `outside`.
            args.extend(
                self.disposable
                    .iter()
                    .filter(|d| d.starts_with(&format!("{parent}/")))
                    .map(|d| format!(":(exclude,literal){d}")),
            );
            let inside = checked(&self.path, &args, deadline)?;
            stray = inside
                .stdout
                .split(|b| *b == 0)
                .filter(|path| !path.is_empty())
                .any(outside);
        }
        if stray {
            return Err(if self.disposable.is_empty() {
                "the worktree has ignored files outside target, node_modules, or dist (name generated paths in worktree.disposable)".into()
            } else {
                "the worktree has ignored files outside target, node_modules, dist and its disposable paths".into()
            });
        }
        let index = checked(&self.path, &["ls-files", "-v", "-z"], deadline)?;
        if index
            .stdout
            .split(|b| *b == 0)
            .filter_map(|entry| entry.first())
            .any(|tag| tag.is_ascii_lowercase() || *tag == b'S')
        {
            return Err("the worktree index hides tracked files from the status check".into());
        }
        let bytes = disk_bytes(&self.path, deadline)?;
        self.verify_owner(deadline)?;
        // Git rechecks the worktree's contents and rejects locked trees. Never force removal.
        // Run it from the main checkout: Windows does not delete a process's
        // current directory. The worktree's own scoped filter settings are disabled too.
        let removed = git::run_from(
            &self.repo,
            &[&self.path, &self.repo],
            &[
                "worktree".as_ref(),
                "remove".as_ref(),
                "--".as_ref(),
                self.path.as_os_str(),
            ],
            deadline.saturating_duration_since(Instant::now()),
            OUTPUT_LIMIT,
        )
        .map_err(|e| Fault::unread(e.to_string()))?;
        if !removed.status.success() {
            return Err(failure(&removed).into());
        }
        Ok(bytes)
    }

    /// Whether a checkout the rollback kept is still the harness's and holds
    /// nothing: no entry in its folder but `.git`, and none in its index.
    /// Anything it cannot read counts as work.
    fn kept_state(&self, deadline: Instant) -> Kept {
        if let Err(why) = self.verify_owner(deadline) {
            return Kept::Unverified(why.into());
        }
        let names = fs::read_dir(&self.path)
            .and_then(|entries| entries.map(|e| e.map(|e| e.file_name())).collect::<io::Result<Vec<_>>>());
        match names {
            Ok(names) if names == [OsStr::new(".git")] => {}
            Ok(_) => return Kept::Work("its folder holds more than its `.git` file".into()),
            Err(e) => return Kept::Work(format!("its folder cannot be read ({e})")),
        }
        match checked(&self.path, &["ls-files", "--stage", "-z"], deadline) {
            Ok(index) if index.stdout.is_empty() => Kept::Empty,
            Ok(_) => Kept::Work("its index has entries, staged content perhaps among them".into()),
            Err(e) => Kept::Work(format!("its index cannot be read ({e})")),
        }
    }

    fn check_checkout(&self, deadline: Instant) -> Result<String, Fault> {
        let head = commit(&self.path, "HEAD", deadline)?;
        let symbolic = run(&self.path, &["symbolic-ref", "-q", "HEAD"], deadline)?;
        match &self.checkout {
            Checkout::Branch { branch, .. }
                if symbolic.status.success()
                    && line(&symbolic.stdout)? == format!("refs/heads/{branch}") =>
            {
                Ok(head)
            }
            Checkout::Scratch { commit }
                if symbolic.status.code() == Some(1) && *commit == head =>
            {
                Ok(head)
            }
            _ => Err("the worktree branch or detached commit changed".into()),
        }
    }

    /// Whether the checkout is still the one the harness made. A folder that
    /// is gone while its repository is there was removed (a finding); one
    /// gone with its repository, or a file that cannot be read, is `unread`
    fn verify_owner(&self, deadline: Instant) -> Result<(), Fault> {
        let missing = || "the path is no longer the harness-owned worktree".to_string();
        let path = match canonical(&self.path) {
            Err(fault) if fs::symlink_metadata(&self.path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
                && fs::symlink_metadata(&self.repo).is_ok_and(|m| m.is_dir()) =>
            {
                return Err(Fault { why: format!("the worktree folder is gone ({fault})"), unread: false, gone: true });
            }
            path => path?,
        };
        if path != self.path {
            return Err(missing().into());
        }
        let git_file = fs::symlink_metadata(self.path.join(".git")).map_err(|e| read_fault(&e, missing))?;
        if !git_file.is_file()
            || git_path(&self.path, "--absolute-git-dir", deadline)? != self.admin
            || git_path(&self.path, "--show-toplevel", deadline)? != self.path
            || git_path(&self.path, "--git-common-dir", deadline)?
                != git_path(&self.repo, "--git-common-dir", deadline)?
        {
            return Err(missing().into());
        }
        let marker = self.admin.join(OWNER_FILE);
        let meta = fs::symlink_metadata(&marker).map_err(|e| read_fault(&e, missing))?;
        if !(meta.is_file() && meta.len() == self.owner.len() as u64)
            || fs::read(&marker).map_err(|e| read_fault(&e, missing))? != self.owner.as_bytes()
        {
            return Err(missing().into());
        }
        Ok(())
    }
}

fn contains(repo: &Path, reference: &str, head: &str, deadline: Instant) -> Result<bool, Fault> {
    let out = run(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ],
        deadline,
    )?;
    if out.status.code() == Some(1) {
        return Ok(false);
    }
    if !out.status.success() {
        return Err(failure(&out).into());
    }
    let tip = object_id(&out.stdout)?;
    let relation = run(repo, &["merge-base", "--is-ancestor", head, &tip], deadline)?;
    match relation.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failure(&relation).into()),
    }
}

fn commit(repo: &Path, revision: &str, deadline: Instant) -> Result<String, Fault> {
    plain_revision(revision)?;
    let out = checked(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{revision}^{{commit}}"),
        ],
        deadline,
    )?;
    Ok(object_id(&out.stdout)?)
}

fn object_id(bytes: &[u8]) -> Result<String, String> {
    let id = line(bytes)?;
    if !matches!(id.len(), 40 | 64) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Git did not return a commit id".into());
    }
    Ok(id.to_owned())
}

fn line(bytes: &[u8]) -> Result<&str, String> {
    let value = std::str::from_utf8(bytes).map_err(|_| "Git returned non-UTF-8 text")?;
    Ok(value.trim_end_matches(['\r', '\n']))
}

fn git_path(cwd: &Path, flag: &str, deadline: Instant) -> Result<PathBuf, Fault> {
    let out = checked(
        cwd,
        &["rev-parse", "--path-format=absolute", flag],
        deadline,
    )?;
    let path = Path::new(line(&out.stdout)?);
    if !path.is_absolute() {
        return Err("Git did not return an absolute path".into());
    }
    canonical(path)
}

/// A path with every link resolved; one that cannot be had is `unread`
fn canonical(path: &Path) -> Result<PathBuf, Fault> {
    dunce::canonicalize(path).map_err(|e| Fault::unread(format!("{}: {e}", path.display())))
}

/// Git's answer, whatever its status; a Git that did not start or answer
/// (in time, within the output limit) is `unread`
fn run(repo: &Path, args: &[impl AsRef<OsStr>], deadline: Instant) -> Result<Output, Fault> {
    git::run(
        repo,
        args,
        deadline.saturating_duration_since(Instant::now()),
        OUTPUT_LIMIT,
    )
    .map_err(|e| Fault::unread(e.to_string()))
}

/// Git's answer when it succeeded; its refusal is a finding
fn checked(repo: &Path, args: &[impl AsRef<OsStr>], deadline: Instant) -> Result<Output, Fault> {
    let out = run(repo, args, deadline)?;
    if out.status.success() {
        Ok(out)
    } else {
        Err(failure(&out).into())
    }
}

fn failure(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let why = stderr
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(500)
        .collect::<String>();
    if why.is_empty() {
        format!("Git failed ({})", out.status)
    } else {
        format!("Git: {why}")
    }
}

/// The checkout's size on disk, or what in it keeps it. A file it cannot
/// read, and the time running out, are `unread`
fn disk_bytes(path: &Path, deadline: Instant) -> Result<u64, Fault> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let unread = |e: io::Error| Fault::unread(e.to_string());
    #[cfg(unix)]
    let device = fs::symlink_metadata(path).map_err(unread)?.dev();
    let mut dirs = vec![fs::read_dir(path).map_err(unread)?];
    let mut total = 0u64;
    while let Some(dir) = dirs.last_mut() {
        let Some(entry) = dir.next() else {
            dirs.pop();
            continue;
        };
        if Instant::now() >= deadline {
            return Err(Fault::unread("timed out measuring worktree size"));
        }
        let entry = entry.map_err(unread)?;
        if entry.file_name() == ".git" && entry.path().parent() != Some(path) {
            return Err("the worktree contains a nested Git checkout".into());
        }
        let meta = fs::symlink_metadata(entry.path()).map_err(unread)?;
        // Git lists no named pipe, socket or device, so neither its status nor
        // its list of ignored files can vouch for one: keep the checkout.
        let kind = meta.file_type();
        if !(kind.is_file() || kind.is_dir() || kind.is_symlink()) {
            #[cfg(unix)]
            let what = {
                use std::os::unix::fs::FileTypeExt;
                if kind.is_fifo() {
                    "a named pipe"
                } else if kind.is_socket() {
                    "a socket"
                } else if kind.is_block_device() {
                    "a block device"
                } else if kind.is_char_device() {
                    "a character device"
                } else {
                    "a special file"
                }
            };
            #[cfg(not(unix))]
            let what = "a special file";
            return Err(format!("the worktree contains {what}").into());
        }
        #[cfg(unix)]
        if meta.dev() != device {
            return Err("the worktree contains a mounted filesystem".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            if meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err("the worktree contains a directory reparse point".into());
            }
        }
        #[cfg(unix)]
        let size = if meta.is_dir() || meta.nlink() == 1 {
            meta.blocks().saturating_mul(512)
        } else {
            0
        };
        #[cfg(not(unix))]
        let size = meta.len();
        total = total.saturating_add(size);
        if meta.is_dir() {
            dirs.push(fs::read_dir(entry.path()).map_err(unread)?);
        }
    }
    Ok(total)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::{json, Value};

    pub fn git(cwd: &Path, args: &[&str]) -> String {
        let out = checked(cwd, args, deadline()).unwrap();
        line(&out.stdout).unwrap().to_owned()
    }

    #[test]
    fn the_main_checkout_is_gits_own_and_never_a_bare_repository_or_a_submodule() {
        let tmp = tempfile::tempdir().unwrap();
        let top = dunce::canonicalize(tmp.path()).unwrap();
        let repo = top.join("repo");
        init(&repo);
        fs::create_dir(repo.join("inside")).unwrap();
        let tree = top.join("tree");
        git(&repo, &["worktree", "add", "-q", "--no-checkout", "--detach", tree.to_str().unwrap()]);
        for dir in [&repo, &repo.join("inside"), &tree] {
            assert_eq!(main_checkout(dir).unwrap(), MainCheckout::At(repo.clone()), "{}", dir.display());
        }
        assert_eq!(live_tree(&repo.join("inside")).unwrap(), LiveFolder::NoGit);
        assert_eq!(live_tree(&tree).unwrap(), LiveFolder::Checkout(Some(LiveTree { path: tree, repo: repo.clone(), branch: None })));
        // Bare, also under the name of a checkout's own metadata
        for name in ["bare.git", "bare/.git"] {
            let bare = top.join(name);
            fs::create_dir_all(&bare).unwrap();
            git(&bare, &["init", "--bare", "-q"]);
            assert_eq!(main_checkout(&bare).unwrap(), MainCheckout::Without, "{name}");
        }
        // A submodule's metadata lies in its superproject's: as Git leaves it, without its network rules
        let module = repo.join("module");
        fs::create_dir_all(repo.join(".git/modules")).unwrap();
        git(&top, &["init", "-q", "--separate-git-dir", repo.join(".git/modules/module").to_str().unwrap(), module.to_str().unwrap()]);
        assert_eq!(main_checkout(&module).unwrap(), MainCheckout::Without);
        // Only a folder that no repository holds is outside Git: one Git cannot read is not
        {
            let _locale = git::tests::test_env(vec![("LC_ALL", "fr_FR.UTF-8".into())]);
            assert_eq!(main_checkout(&top).unwrap(), MainCheckout::NoRepository);
            assert!(git::tests::C_LOCALE.with(|seen| seen.get()));
        }
        assert!(main_checkout(&top.join("gone")).is_err());
        for (name, file) in [("lost", Some("gitdir: /nowhere/at/all")), ("damaged", None)] {
            let dir = top.join(name);
            fs::create_dir_all(dir.join("inside")).unwrap();
            match file {
                Some(text) => fs::write(dir.join(".git"), text).unwrap(),
                None => fs::create_dir(dir.join(".git")).unwrap(),
            }
            assert!(main_checkout(&dir).is_err() && main_checkout(&dir.join("inside")).is_err(), "{name}");
        }
    }

    pub fn init(repo: &Path) -> String {
        fs::create_dir_all(repo).unwrap();
        git(repo, &["init", "--initial-branch=main", "-q"]);
        git(repo, &["config", "--local", "user.name", "Agent MCR Test"]);
        git(
            repo,
            &["config", "--local", "user.email", "test@example.invalid"],
        );
        git(repo, &["config", "--local", "commit.gpgSign", "false"]);
        fs::write(
            repo.join(".gitignore"),
            "target/\nnode_modules/\ndist/\n.env\nsrc-tauri/gen/schemas/\n",
        )
        .unwrap();
        fs::write(repo.join("tracked"), "original").unwrap();
        git(repo, &["add", "--", ".gitignore", "tracked"]);
        git(repo, &["commit", "-qm", "initial"]);
        git(repo, &["rev-parse", "HEAD"])
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    /// The folders `worktree remove` ran in on this thread so far. Windows
    /// cannot delete a process's current directory, so it must not run inside
    /// the worktree it removes.
    fn removed_from() -> Vec<PathBuf> {
        git::tests::RAN.with(|ran| {
            ran.borrow()
                .iter()
                .filter(|(_, args)| args.len() > 1 && args[0] == "worktree" && args[1] == "remove")
                .map(|(cwd, _)| cwd.clone())
                .collect()
        })
    }

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let repo = canonical(root.path()).unwrap().join("repo space");
        init(&repo);
        (root, repo)
    }

    fn make(repo: &Path, request: Value) -> Pending {
        let track = repo.parent().unwrap();
        create(
            serde_json::from_value(request).unwrap(),
            None,
            Some(track),
            track,
            "test",
        )
        .unwrap()
    }

    #[test]
    fn live_sections_use_the_main_checkout_even_for_an_existing_nested_record() {
        let (_root, repo) = fixture();
        let lead = make(&repo, json!({"repo": repo, "branch": "lead", "base": "main"})).keep();
        let nested = make(&repo, json!({"repo": lead.path, "branch": "feature/b", "base": "HEAD"})).keep();
        let saved: Managed = serde_json::from_value(json!(nested)).unwrap();
        assert_eq!(saved.repo, lead.path);
        assert_eq!(saved.live_tree().repo, repo);
    }

    #[test]
    fn creates_branch_at_base_and_removes_build_output_after_base_merges() {
        let (_root, repo) = fixture();
        let managed = make(
            &repo,
            json!({"repo": repo, "branch": "feature/one", "base": "main"}),
        )
        .keep();
        assert_eq!(
            managed.path,
            repo.parent().unwrap().join("wt/feature%2Fone")
        );
        assert_eq!(
            git(&managed.path, &["symbolic-ref", "HEAD"]),
            "refs/heads/feature/one"
        );
        assert_eq!(
            git(&managed.path, &["rev-parse", "HEAD"]),
            git(&repo, &["rev-parse", "main"])
        );
        fs::write(managed.path.join("tracked"), "next change").unwrap();
        git(&managed.path, &["commit", "-qam", "work"]);
        git(&repo, &["merge", "--ff-only", "feature/one"]);
        fs::create_dir(managed.path.join("target")).unwrap();
        fs::write(managed.path.join("target/object"), vec![1; 32 * 1024]).unwrap();
        let bytes = managed.cleanup(deadline()).unwrap();
        assert!(bytes >= 32 * 1024);
        assert!(!managed.path.exists());
        assert_eq!(removed_from(), std::slice::from_ref(&repo));
        assert!(repo.join("tracked").exists());
        assert!(!git(&repo, &["rev-parse", "--verify", "refs/heads/feature/one"]).is_empty());
    }

    /// MCR-794: the branch starts at the named commit wherever `base` is by then, `base` stays what the clean-up asks
    /// about, and a checkout that left its commit is said before a member starts in it
    #[test]
    fn a_branch_can_start_at_a_named_commit_while_its_base_moves() {
        let (_root, repo) = fixture();
        let first = git(&repo, &["rev-parse", "main"]);
        fs::write(repo.join("tracked"), "later").unwrap();
        git(&repo, &["commit", "-qam", "later"]);
        for bad in [&first[..12], "main", ""] {
            let request = serde_json::from_value(json!({"repo": repo, "branch": "unit", "base": "main", "start": bad})).unwrap();
            assert!(create(request, None, None, Path::new("/none"), "test").is_err(), "{bad}");
        }
        let pending = make(&repo, json!({"repo": repo, "branch": "unit", "base": "main", "start": first}));
        let path = pending.worktree().path.clone();
        assert_eq!(git(&path, &["rev-parse", "HEAD"]), first);
        assert!(matches!(&pending.worktree().checkout, Checkout::Branch { base, .. } if base == "refs/heads/main"));
        pending.still_at_head().unwrap();
        git(&path, &["reset", "-q", "--hard", "main"]);
        assert!(pending.still_at_head().unwrap_err().contains("no longer at the commit"));
        git(&path, &["reset", "-q", "--hard", &first]);
        pending.still_at_head().unwrap();
        // Merged into the base: the clean-up takes it
        pending.keep().cleanup(deadline()).unwrap();
        assert!(!path.exists());

        // A remote's branch that was pruned: the commit is enough, and the clean-up keeps what it can't find merged
        let pruned = "refs/remotes/origin/release/2";
        for (base, start) in [(pruned, None), (pruned, Some("0".repeat(40))), ("refs/remotes/origin/a..b", Some(first.clone())), ("release/2", Some(first.clone()))] {
            let mut request = json!({"repo": repo, "branch": "late", "base": base});
            if let Some(start) = &start {
                request["start"] = json!(start);
            }
            assert!(create(serde_json::from_value(request).unwrap(), None, None, Path::new("/none"), "test").is_err(), "{base} {start:?}");
        }
        let late = make(&repo, json!({"repo": repo, "branch": "late", "base": pruned, "start": first})).keep();
        assert_eq!(git(&late.path, &["rev-parse", "HEAD"]), first);
        assert!(matches!(&late.checkout, Checkout::Branch { base, .. } if base == pruned));
        assert!(late.cleanup(deadline()).unwrap_err().why.contains("unpushed or unmerged"));
        git(&repo, &["update-ref", pruned, "main"]);
        late.cleanup(deadline()).unwrap();
    }

    #[test]
    fn ignored_files_under_a_disposable_path_go_with_the_checkout() {
        let (_root, repo) = fixture();
        // As in agent-mcr: src-tauri is tracked, its gen/schemas ignored
        fs::create_dir(repo.join("src-tauri")).unwrap();
        fs::write(repo.join("src-tauri/build.rs"), "fn main() {}").unwrap();
        git(&repo, &["add", "--", "src-tauri/build.rs"]);
        git(&repo, &["commit", "-qm", "src-tauri"]);
        let generated = |path: &Path| {
            fs::create_dir_all(path.join("src-tauri/gen/schemas")).unwrap();
            fs::write(path.join("src-tauri/gen/schemas/acl.json"), "{}").unwrap();
        };
        let kept = make(&repo, json!({"repo": repo, "branch": "kept", "base": "main"})).keep();
        generated(&kept.path);
        assert!(kept.cleanup(deadline()).unwrap_err().why.contains("worktree.disposable"));
        assert!(kept.path.join("src-tauri/gen/schemas/acl.json").is_file());
        let listed = make(
            &repo,
            json!({"repo": repo, "branch": "listed", "base": "main", "disposable": ["src-tauri/gen"]}),
        )
        .keep();
        generated(&listed.path);
        // A name that only starts like a disposable path is not below it
        fs::create_dir_all(listed.path.join("src-tauri/generated")).unwrap();
        fs::write(listed.path.join("src-tauri/generated/.env"), "secret").unwrap();
        assert!(listed.cleanup(deadline()).unwrap_err().why.contains("disposable paths"));
        fs::remove_dir_all(listed.path.join("src-tauri/generated")).unwrap();
        listed.cleanup(deadline()).unwrap();
        assert!(!listed.path.exists());
        // The record keeps the list across a store round trip
        let stored: Managed = serde_json::from_value(serde_json::to_value(&kept).unwrap()).unwrap();
        assert!(stored.disposable.is_empty());
    }

    #[test]
    fn a_parent_git_names_for_a_deeper_disposable_path_is_looked_into() {
        let (_root, repo) = fixture();
        // Only src-tauri/gen/schemas is disposable, but Git names src-tauri/gen/
        // when everything in it is ignored
        fs::create_dir(repo.join("src-tauri")).unwrap();
        fs::write(repo.join("src-tauri/build.rs"), "fn main() {}").unwrap();
        let mut ignore = fs::read_to_string(repo.join(".gitignore")).unwrap();
        ignore.push_str("src-tauri/gen/other.json\n");
        fs::write(repo.join(".gitignore"), ignore).unwrap();
        git(&repo, &["add", "--", ".gitignore", "src-tauri/build.rs"]);
        git(&repo, &["commit", "-qm", "src-tauri"]);
        let request = |branch: &str| {
            json!({"repo": repo, "branch": branch, "base": "main", "disposable": ["src-tauri/gen/schemas"]})
        };
        let generated = |path: &Path| {
            fs::create_dir_all(path.join("src-tauri/gen/schemas")).unwrap();
            fs::write(path.join("src-tauri/gen/schemas/acl.json"), "{}").unwrap();
        };
        let removed = make(&repo, request("removed")).keep();
        generated(&removed.path);
        removed.cleanup(deadline()).unwrap();
        assert!(!removed.path.exists());
        // An ignored sibling of the disposable path keeps the checkout
        let kept = make(&repo, request("kept")).keep();
        generated(&kept.path);
        fs::write(kept.path.join("src-tauri/gen/other.json"), "{}").unwrap();
        assert!(kept.cleanup(deadline()).unwrap_err().why.contains("disposable paths"));
        assert!(kept.path.join("src-tauri/gen/other.json").is_file());
        assert!(kept.path.join("src-tauri/gen/schemas/acl.json").is_file());
    }

    #[cfg(unix)]
    fn fifo(path: &Path) {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "mkfifo {}", path.display());
    }

    #[cfg(unix)]
    #[test]
    fn an_ignored_named_pipe_beside_a_disposable_path_keeps_the_checkout() {
        let (_root, repo) = fixture();
        // Review 17412: Git lists no named pipe, so the walk must refuse it
        fs::create_dir(repo.join("src-tauri")).unwrap();
        fs::write(repo.join("src-tauri/build.rs"), "fn main() {}").unwrap();
        let mut ignore = fs::read_to_string(repo.join(".gitignore")).unwrap();
        ignore.push_str("*.log\n");
        fs::write(repo.join(".gitignore"), ignore).unwrap();
        git(&repo, &["add", "--", ".gitignore", "src-tauri/build.rs"]);
        git(&repo, &["commit", "-qm", "src-tauri"]);
        let kept = make(
            &repo,
            json!({"repo": repo, "branch": "kept", "base": "main", "disposable": ["src-tauri/gen/schemas"]}),
        )
        .keep();
        fs::create_dir_all(kept.path.join("src-tauri/gen/schemas")).unwrap();
        fs::write(kept.path.join("src-tauri/gen/schemas/acl.json"), "{}").unwrap();
        let pipe = kept.path.join("src-tauri/gen/ipc.log");
        fifo(&pipe);
        let error = kept.cleanup(deadline()).unwrap_err().why;
        assert!(error.contains("named pipe"), "{error}");
        assert!(fs::symlink_metadata(&pipe).is_ok());
        assert!(kept.path.join("src-tauri/gen/schemas/acl.json").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_named_pipe_in_build_output_keeps_the_checkout() {
        let (_root, repo) = fixture();
        let kept = make(&repo, json!({"repo": repo, "branch": "kept", "base": "main"})).keep();
        fs::create_dir(kept.path.join("target")).unwrap();
        fs::write(kept.path.join("target/object"), "built").unwrap();
        let pipe = kept.path.join("target/server.pipe");
        fifo(&pipe);
        let error = kept.cleanup(deadline()).unwrap_err().why;
        assert!(error.contains("named pipe"), "{error}");
        assert!(fs::symlink_metadata(&pipe).is_ok());
        assert!(kept.path.join("target/object").is_file());
    }

    #[test]
    fn refuses_disposable_paths_that_leave_the_worktree() {
        let (_root, repo) = fixture();
        for bad in ["", "/abs", "../up", "a/../b", "a//b", "./a", "a/", "a\\b", "C:/x", ".git", "a/.git/hooks"] {
            let request = serde_json::from_value(
                json!({"repo": repo, "branch": "feature", "base": "main", "disposable": [bad]}),
            )
            .unwrap();
            let track = repo.parent().unwrap();
            let error = create(request, None, Some(track), track, "test").err().unwrap();
            assert!(error.contains("worktree.disposable"), "{bad:?}: {error}");
        }
        assert!(serde_json::from_value::<Request>(
            json!({"repo": repo, "commit": "HEAD", "disposable": "src-tauri/gen"})
        )
        .is_err());
        assert!(!repo.parent().unwrap().join("wt").exists());
    }

    #[test]
    fn keeps_an_unpushed_head_until_local_origin_contains_it() {
        let (_root, repo) = fixture();
        let managed = make(
            &repo,
            json!({"repo": repo, "branch": "feature", "base": "main"}),
        )
        .keep();
        let previous = git(&managed.path, &["rev-parse", "HEAD"]);
        fs::write(managed.path.join("tracked"), "next change").unwrap();
        git(&managed.path, &["commit", "-qam", "work"]);
        let head = git(&managed.path, &["rev-parse", "HEAD"]);
        git(
            &repo,
            &["update-ref", "refs/remotes/origin/feature", &previous],
        );
        assert!(managed
            .cleanup(deadline())
            .unwrap_err().why
            .contains("unpushed"));
        assert!(managed.path.is_dir());
        git(&repo, &["update-ref", "refs/remotes/origin/feature", &head]);
        assert!(managed.cleanup(deadline()).is_ok());
        assert!(!managed.path.exists());
    }

    #[test]
    fn checks_out_existing_branch_and_keeps_local_changes_and_ignored_config() {
        let (_root, repo) = fixture();
        git(&repo, &["branch", "existing"]);
        let managed = make(
            &repo,
            json!({"repo": repo, "branch": "existing", "base": "main"}),
        )
        .keep();
        assert_eq!(
            git(&managed.path, &["symbolic-ref", "HEAD"]),
            "refs/heads/existing"
        );
        fs::write(managed.path.join("tracked"), "modified").unwrap();
        assert!(managed
            .cleanup(deadline())
            .unwrap_err().why
            .contains("uncommitted"));
        git(&managed.path, &["restore", "--", "tracked"]);
        fs::write(managed.path.join("untracked"), "new").unwrap();
        assert!(managed
            .cleanup(deadline())
            .unwrap_err().why
            .contains("untracked"));
        fs::remove_file(managed.path.join("untracked")).unwrap();
        fs::write(managed.path.join(".env"), "fixture").unwrap();
        assert!(managed
            .cleanup(deadline())
            .unwrap_err().why
            .contains("ignored files"));
        assert_eq!(fs::read(managed.path.join(".env")).unwrap(), b"fixture");
    }

    #[test]
    fn a_scratch_worktree_is_detached_at_the_requested_commit() {
        let (_root, repo) = fixture();
        let head = git(&repo, &["rev-parse", "HEAD"]);
        let request = json!({"repo": repo, "commit": head});
        let pending = make(&repo, request.clone());
        let path = pending.worktree().path.clone();
        assert_eq!(git(&path, &["rev-parse", "HEAD"]), head);
        assert!(git(&path, &["branch", "--show-current"]).is_empty());
        drop(pending);
        assert!(
            !path.exists(),
            "a launch that never spawned rolls back its scratch checkout"
        );
        assert_eq!(removed_from(), std::slice::from_ref(&repo), "the rollback runs from the main checkout");
        let managed = make(&repo, request).keep();
        fs::write(managed.path.join("tracked"), "change").unwrap();
        git(&managed.path, &["commit", "-qam", "detached work"]);
        assert!(managed
            .cleanup(deadline())
            .unwrap_err().why
            .contains("commit changed"));
        assert!(managed.path.is_dir());
    }

    #[test]
    fn a_worktree_replaced_at_the_same_path_is_kept() {
        let (_root, repo) = fixture();
        let managed = make(
            &repo,
            json!({"repo": repo, "branch": "feature", "base": "main"}),
        )
        .keep();
        let path = managed.path.to_str().unwrap();
        git(&repo, &["worktree", "remove", "--", path]);
        // The runner's `worktree add` runs alone: Git's checkout child cannot start.
        git(&repo, &["worktree", "add", "--no-checkout", "--", path, "feature"]);
        assert!(managed
            .cleanup(deadline())
            .unwrap_err().why
            .contains("no longer the harness-owned worktree"));
        assert!(managed.path.exists());
    }

    /// MCR-233 review, P3 1: a cleanup that could not read the checkout says
    /// so (`unread`), so Close session keeps its record and can be asked
    /// again; a finding about its content does not, and neither does a folder
    /// that is gone while its repository is there.
    #[test]
    fn a_checkout_that_cannot_be_read_is_no_finding() {
        let (_root, repo) = fixture();
        let parent = repo.parent().unwrap().to_path_buf();
        // Gone with its repository, as when a volume goes away: nothing was found
        let away = make(&repo, json!({"repo": repo, "branch": "away", "base": "main"})).keep();
        let (moved_repo, moved_wt) = (parent.join("moved repo"), parent.join("moved wt"));
        fs::rename(&repo, &moved_repo).unwrap();
        fs::rename(parent.join("wt"), &moved_wt).unwrap();
        let fault = away.cleanup(deadline()).unwrap_err();
        assert!(fault.unread && !fault.gone, "{fault}");
        fs::rename(&moved_repo, &repo).unwrap();
        fs::rename(&moved_wt, parent.join("wt")).unwrap();
        // A folder that cannot be read: nothing was found either, and once it can, it is checked
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let locked = make(&repo, json!({"repo": repo, "branch": "locked", "base": "main"})).keep();
            fs::set_permissions(&locked.path, fs::Permissions::from_mode(0o000)).unwrap();
            let fault = locked.cleanup(deadline()).unwrap_err();
            fs::set_permissions(&locked.path, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(fault.unread, "{fault}");
            assert!(locked.cleanup(deadline()).is_ok());
            assert!(!locked.path.exists());
        }
        away.cleanup(deadline()).unwrap();
        // Findings: changes in it, and a folder removed while its repository stays
        let dirty = make(&repo, json!({"repo": repo, "branch": "dirty", "base": "main"})).keep();
        fs::write(dirty.path.join("untracked"), "work").unwrap();
        let fault = dirty.cleanup(deadline()).unwrap_err();
        assert!(!fault.unread && !fault.gone && fault.why.contains("untracked"), "{fault}");
        fs::remove_dir_all(&dirty.path).unwrap();
        let fault = dirty.cleanup(deadline()).unwrap_err();
        assert!(!fault.unread && fault.gone && fault.why.contains("the worktree folder is gone"), "{fault}");
    }

    /// Every hook event Git 2.54 knows (githooks(5)), so a lifecycle step
    /// that fires one nobody expected is caught too.
    const HOOK_EVENTS: &[&str] = &[
        "applypatch-msg", "pre-applypatch", "post-applypatch", "pre-commit",
        "pre-merge-commit", "prepare-commit-msg", "commit-msg", "post-commit",
        "pre-rebase", "post-checkout", "post-merge", "pre-push", "pre-receive",
        "update", "proc-receive", "post-receive", "post-update",
        "reference-transaction", "push-to-checkout", "pre-auto-gc",
        "post-rewrite", "sendemail-validate", "fsmonitor-watchman",
        "p4-changelist", "p4-prepare-changelist", "p4-post-changelist",
        "p4-pre-submit", "post-index-change",
    ];

    /// A hook registered in configuration (`hook.<name>.*`, Git 2.54) on
    /// every event, which records its start with shell builtins only.
    pub fn hook_config(marker: &Path) -> String {
        let mut text = String::from("[hook \"mcr-probe\"]\n");
        for event in HOOK_EVENTS {
            text.push_str(&format!("\tevent = {event}\n"));
        }
        // Git runs it through the shell: Git for Windows' sh takes `/`.
        let marker = marker.to_string_lossy().replace('\\', "/");
        text.push_str(&format!("\tcommand = echo ran >> '{marker}'\n"));
        text
    }

    /// Whether this Git has hooks registered in configuration (2.54).
    pub fn config_hooks(cwd: &Path) -> bool {
        git::parse_version(&git(cwd, &["version"])).is_none_or(|v| v >= (2, 54))
    }

    fn append(path: &Path, text: &str) {
        let mut file = fs::OpenOptions::new().append(true).create(true).open(path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    /// MCR-204: a hook registered in configuration, wherever it sits, runs at
    /// no step of the lifecycle: a new branch, an existing branch, a scratch
    /// checkout (each with its `read-tree` and `checkout-index`), the
    /// rollback of a launch that never spawned, and cleanup. The same
    /// registration runs under a plain Git, where Git has such hooks.
    #[test]
    fn a_hook_registered_in_configuration_runs_at_no_lifecycle_step() {
        for place in ["local", "include", "onbranch", "worktree", "global", "system"] {
            let (root, repo) = fixture();
            let marker = root.path().join("hook-ran");
            let file = root.path().join("hooks.gitconfig");
            let empty = root.path().join("empty.gitconfig");
            fs::write(&empty, "").unwrap();
            // Parallel checkout would start workers, which a lone Git cannot.
            git(&repo, &["config", "--local", "checkout.workers", "4"]);
            git(&repo, &["config", "--local", "checkout.thresholdForParallelism", "0"]);
            let head = git(&repo, &["rev-parse", "HEAD"]);
            git(&repo, &["update-ref", "refs/heads/existing", &head]);
            let local = repo.join(".git/config");
            let (mut system, mut global) = (empty.clone(), empty.clone());
            match place {
                "local" => append(&local, &hook_config(&marker)),
                "include" | "onbranch" => {
                    fs::write(&file, hook_config(&marker)).unwrap();
                    // Only the new branch's checkout reads the onbranch one.
                    let section = if place == "include" { "[include]" } else { "[includeIf \"onbranch:feature/**\"]" };
                    append(&local, &format!("{section}\n\tpath = {}\n", file.to_string_lossy().replace('\\', "/")));
                }
                "worktree" => {
                    git(&repo, &["config", "--local", "core.repositoryFormatVersion", "1"]);
                    git(&repo, &["config", "--local", "extensions.worktreeConfig", "true"]);
                    fs::write(repo.join(".git/config.worktree"), hook_config(&marker)).unwrap();
                }
                "global" => {
                    fs::write(&file, hook_config(&marker)).unwrap();
                    global = file.clone();
                }
                _ => {
                    fs::write(&file, hook_config(&marker)).unwrap();
                    system = file.clone();
                }
            }
            let _env = git::tests::config_files(&system, &global);
            let fresh = make(&repo, json!({"repo": repo, "branch": "feature/new", "base": "main"})).keep();
            let existing = make(&repo, json!({"repo": repo, "branch": "existing", "base": "main"})).keep();
            let scratch = make(&repo, json!({"repo": repo, "commit": head}));
            assert!(!marker.exists(), "{place}: a hook ran while creating");
            for tree in [&fresh, &existing, scratch.worktree()] {
                assert_eq!(fs::read(tree.path.join("tracked")).unwrap(), b"original", "{place}");
            }
            assert_eq!(git(&fresh.path, &["symbolic-ref", "HEAD"]), "refs/heads/feature/new");
            assert_eq!(git(&fresh.path, &["rev-parse", "HEAD"]), head);
            // A branch the harness creates has no upstream, as with --no-track.
            assert!(!run(&repo, &["config", "--get-regexp", "^branch\\."], deadline())
                .unwrap()
                .status
                .success());
            let path = scratch.worktree().path.clone();
            drop(scratch);
            assert!(!path.exists(), "{place}: the rollback removes the scratch checkout");
            fresh.cleanup(deadline()).unwrap();
            existing.cleanup(deadline()).unwrap();
            assert!(!fresh.path.exists() && !existing.path.exists(), "{place}");
            assert!(!marker.exists(), "{place}: a hook ran in the lifecycle");
            assert_eq!(git(&repo, &["rev-parse", "refs/heads/feature/new"]), head, "Git keeps the branch");
            if !config_hooks(&repo) {
                continue;
            }
            // A plain Git with the same files runs the hook (on the new branch,
            // for onbranch).
            git(&repo, &["symbolic-ref", "HEAD", "refs/heads/feature/new"]);
            assert!(!marker.exists(), "{place}");
            let output = git::tests::raw_with(&repo, &system, &global, &["update-ref", "refs/heads/control", &head]);
            assert!(output.status.success(), "{place}: {output:?}");
            assert!(marker.exists(), "{place}: a plain Git should run the hook");
        }
    }

    /// Runs `action` once, just before the runner's next Git whose arguments
    /// start with `operation` on this thread; the seam is cleared when the
    /// guard drops.
    fn before(operation: &'static [&'static str], action: impl FnOnce() + 'static) -> Seam {
        type Action = std::rc::Rc<std::cell::RefCell<Option<Box<dyn FnOnce()>>>>;
        fn arm(operation: &'static [&'static str], action: Action) {
            git::tests::BEFORE_RUN.with(|slot| {
                *slot.borrow_mut() = Some(Box::new(move || {
                    let next = git::tests::RAN.with(|ran| {
                        ran.borrow().last().is_some_and(|(_, args)| {
                            args.len() >= operation.len() && args.iter().zip(operation).all(|(a, b)| a == b)
                        })
                    });
                    match next {
                        true => {
                            if let Some(action) = action.borrow_mut().take() {
                                action()
                            }
                        }
                        false => arm(operation, action.clone()),
                    }
                }))
            });
        }
        arm(operation, std::rc::Rc::new(std::cell::RefCell::new(Some(Box::new(action)))));
        Seam
    }

    struct Seam;

    impl Drop for Seam {
        fn drop(&mut self) {
            git::tests::BEFORE_RUN.with(|slot| slot.borrow_mut().take());
        }
    }

    fn plain(cwd: &Path, args: &[&str]) -> String {
        let output = git::tests::raw(cwd, args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        line(&output.stdout).unwrap().to_owned()
    }

    fn branch_at(repo: &Path, branch: &str) -> Option<String> {
        let out = run(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")], deadline()).unwrap();
        out.status.success().then(|| line(&out.stdout).unwrap().to_owned())
    }

    fn attempt(repo: &Path, branch: &str) -> String {
        let track = repo.parent().unwrap();
        let request = serde_json::from_value(json!({"repo": repo, "branch": branch, "base": "main"})).unwrap();
        create(request, None, Some(track), track, "test").err().unwrap()
    }

    /// Review 18097 P2: a creation that fails after the harness made the
    /// branch keeps the branch, says so with its start, and says what a retry
    /// does. A branch that was there before gets no such note.
    #[test]
    fn a_failed_creation_keeps_the_new_branch_and_names_it() {
        let (_root, repo) = fixture();
        let head = git(&repo, &["rev-parse", "HEAD"]);
        git(&repo, &["update-ref", "refs/heads/existing", &head]);
        // Git cannot make the worktree's folder under a file.
        fs::write(repo.join(".git/worktrees"), "").unwrap();
        let error = attempt(&repo, "fresh");
        assert!(error.starts_with("Cannot prepare worktree"), "{error}");
        assert!(
            error.contains(&format!("The branch fresh was created at {head} and is kept")),
            "{error}"
        );
        assert!(error.contains("a retry with the same branch checks it out as an existing branch"), "{error}");
        assert_eq!(branch_at(&repo, "fresh").as_deref(), Some(head.as_str()));
        let error = attempt(&repo, "existing");
        assert!(!error.contains("was created"), "{error}");
        assert_eq!(branch_at(&repo, "existing").as_deref(), Some(head.as_str()));
        let track = repo.parent().unwrap();
        assert!(!track.join("wt/fresh").exists() && !track.join("wt/existing").exists());
        // Without the file, the retry checks out the kept branch.
        fs::remove_file(repo.join(".git/worktrees")).unwrap();
        let managed = make(&repo, json!({"repo": repo, "branch": "fresh", "base": "main"})).keep();
        assert_eq!(git(&managed.path, &["rev-parse", "HEAD"]), head);
        assert_eq!(
            git(&repo, &["reflog", "-1", "--format=%gs", "refs/heads/fresh"]),
            format!("branch: Created from {head}")
        );
    }

    /// Review 18097 P1: another checkout that takes the new branch between
    /// its creation and the harness's add makes the add fail; the branch
    /// stays for that checkout, at its tip whether or not it moved on.
    #[test]
    fn a_new_branch_another_checkout_took_is_kept() {
        for advanced in [false, true] {
            let (root, repo) = fixture();
            let head = git(&repo, &["rev-parse", "HEAD"]);
            let other = root.path().join("other");
            let (from, to) = (repo.clone(), other.clone());
            let _seam = before(&["worktree", "add"], move || {
                plain(&from, &["worktree", "add", "--", to.to_str().unwrap(), "review"]);
                if advanced {
                    fs::write(to.join("tracked"), "theirs").unwrap();
                    plain(&to, &["-c", "user.name=Other", "-c", "user.email=other@example.invalid", "commit", "-qam", "theirs"]);
                }
            });
            let error = attempt(&repo, "review");
            assert!(other.is_dir(), "advanced {advanced}: the seam did not run");
            assert!(error.contains("The branch review was created at"), "advanced {advanced}: {error}");
            let tip = plain(&other, &["rev-parse", "--verify", "HEAD"]);
            assert_eq!(branch_at(&repo, "review"), Some(tip.clone()), "advanced {advanced}");
            assert_eq!(tip != head, advanced);
            assert_eq!(plain(&other, &["symbolic-ref", "HEAD"]), "refs/heads/review");
        }
    }

    /// Review 18097 P1: a branch name that is a symbolic ref, dangling or
    /// not, is refused, and neither it nor the ref it names changes; one made
    /// symbolic between the check and the creation is refused by Git
    /// (`--no-deref` with an empty old value).
    #[test]
    fn a_symbolic_branch_name_is_refused() {
        let (_root, repo) = fixture();
        let head = git(&repo, &["rev-parse", "HEAD"]);
        plain(&repo, &["symbolic-ref", "refs/heads/alias", "refs/heads/main"]);
        plain(&repo, &["symbolic-ref", "refs/heads/dangling", "refs/heads/missing"]);
        for name in ["alias", "dangling"] {
            let error = attempt(&repo, name);
            assert!(error.contains("is a symbolic ref"), "{name}: {error}");
        }
        let (from, raced) = (repo.clone(), "refs/heads/elsewhere");
        let _seam = before(&["update-ref"], move || {
            plain(&from, &["symbolic-ref", "refs/heads/raced", raced]);
        });
        let error = attempt(&repo, "raced");
        assert!(error.contains("Cannot create branch raced"), "{error}");
        assert_eq!(plain(&repo, &["symbolic-ref", "refs/heads/raced"]), raced);
        assert_eq!(branch_at(&repo, "elsewhere"), None, "the ref a symbolic name points at is not created");
        assert_eq!(branch_at(&repo, "missing"), None);
        assert_eq!(branch_at(&repo, "main"), Some(head));
        assert_eq!(plain(&repo, &["symbolic-ref", "refs/heads/alias"]), "refs/heads/main");
        assert!(!repo.parent().unwrap().join("wt").read_dir().is_ok_and(|mut d| d.next().is_some()));
    }

    /// Review 18100 P2: a branch name made symbolic between the harness's
    /// check and its add sends Git's add to another branch. The checkout is
    /// refused and kept, for an existing branch and a just-created one; the
    /// error names the folder, its Git registration and the repository, and
    /// its recovery works.
    #[test]
    fn a_branch_made_symbolic_before_the_add_keeps_a_named_worktree() {
        for existing in [true, false] {
            let (_root, repo) = fixture();
            let head = git(&repo, &["rev-parse", "HEAD"]);
            git(&repo, &["update-ref", "refs/heads/unused", &head]);
            if existing {
                git(&repo, &["update-ref", "refs/heads/review", &head]);
            }
            let from = repo.clone();
            let _seam = before(&["worktree", "add"], move || {
                plain(&from, &["symbolic-ref", "refs/heads/review", "refs/heads/unused"]);
            });
            let error = attempt(&repo, "review");
            let folder = canonical(&repo.parent().unwrap().join("wt/review")).unwrap();
            let admin = canonical(&repo.join(".git/worktrees/review")).unwrap();
            for part in [
                "the worktree branch or detached commit changed. The worktree is kept, because the worktree branch or detached commit changed".to_string(),
                "It holds nothing but its `.git` file, and its index is empty.".into(),
                format!("It stays in the folder {} and is registered with Git in {}.", folder.display(), admin.display()),
                format!("with the repository {} and that folder", canonical(&repo).unwrap().display()),
                "`git -C <repository> worktree remove --force -- <folder>`".into(),
                // Review 18322: the removal alone leaves the name symbolic, so
                // the note makes the choice explicit.
                "The branch name review is a symbolic ref now, and a retry with it is refused: retry with a different branch that is a branch of its own, or first settle which branch review should be".into(),
            ] {
                assert!(error.contains(&part), "existing {existing}: {part}\n{error}");
            }
            assert_eq!(error.contains("The branch review was created"), !existing, "{error}");
            assert!(admin.is_dir() && folder.join(".git").is_file(), "existing {existing}");
            // The recovery the error gives.
            let output = git::tests::raw(
                &repo,
                &["-C", repo.to_str().unwrap(), "worktree", "remove", "--force", "--", folder.to_str().unwrap()],
            );
            assert!(output.status.success(), "{output:?}");
            // The name is still symbolic: a retry with it is refused.
            let error = attempt(&repo, "review");
            assert!(error.contains("The worktree branch review is a symbolic ref: refused"), "{error}");
            // Another direct branch works at once.
            make(&repo, json!({"repo": repo, "branch": "other", "base": "main"})).keep();
            // Settling the name, then a retry.
            plain(&repo, &["symbolic-ref", "--delete", "refs/heads/review"]);
            plain(&repo, &["update-ref", "refs/heads/review", &head]);
            let managed = make(&repo, json!({"repo": repo, "branch": "review", "base": "main"})).keep();
            assert_eq!(plain(&managed.path, &["symbolic-ref", "HEAD"]), "refs/heads/review");
            assert_eq!(branch_at(&repo, "unused").as_deref(), Some(head.as_str()));
        }
    }

    /// Review 18100 P2: Git before 2.52 replaces a dangling symbolic ref in a
    /// create-only `update-ref --no-deref`, so a new branch needs 2.52; an
    /// existing branch does not.
    #[test]
    fn a_new_branch_needs_git_2_52() {
        for (text, allowed) in [
            ("git version 2.51.0", false),
            ("git version 2.51.3", false),
            ("git version 2.51.2 (Apple Git-155)", false),
            ("git version 2.44.0.windows.1", false),
            ("git version 2.52.0", true),
            ("git version 2.52.0.windows.1", true),
            ("git version 2.54.0 (Apple Git-157)", true),
            ("git version 3.0.0", true),
            ("git version two", false),
            ("", false),
        ] {
            let gate = may_create_branch(git::parse_version(text));
            assert_eq!(gate.is_ok(), allowed, "{text}: {gate:?}");
            if let Err(error) = gate {
                assert!(error.starts_with("Creating a new worktree branch needs Git 2.52 or later"), "{error}");
                assert!(error.contains("Create the branch yourself and ask for it as an existing branch"), "{error}");
            }
        }
        assert!(may_create_branch(git::parse_version("git version 2.51.2")).unwrap_err().contains("found Git 2.51."));
        assert!(may_create_branch(None).unwrap_err().contains("found a version that cannot be read."));

        let (_root, repo) = fixture();
        let head = git(&repo, &["rev-parse", "HEAD"]);
        git(&repo, &["update-ref", "refs/heads/existing", &head]);
        let injected = |text: &str| git::tests::VERSION.with(|v| *v.borrow_mut() = Some(text.into()));
        injected("git version 2.51.2 (Apple Git-155)");
        let error = attempt(&repo, "fresh");
        assert!(error.contains("needs Git 2.52 or later") && error.contains("found Git 2.51"), "{error}");
        assert_eq!(branch_at(&repo, "fresh"), None);
        assert!(!repo.parent().unwrap().join("wt/fresh").exists());
        make(&repo, json!({"repo": repo, "branch": "existing", "base": "main"})).keep();
        injected("git version 2.52.0");
        make(&repo, json!({"repo": repo, "branch": "fresh", "base": "main"})).keep();
        assert_eq!(branch_at(&repo, "fresh").as_deref(), Some(head.as_str()));
        git::tests::VERSION.with(|v| v.borrow_mut().take());
    }

    /// Review 18100 P2: the kept-branch note never puts the branch name into
    /// a command: it gives a template, and the name only in its text. A name
    /// Git refuses (a space, a leading `-`) is refused before. The names here
    /// are ones every platform's ref store takes (review 18322: a `"` cannot
    /// be in a Windows file name); the formatting test below has the rest.
    #[test]
    fn the_kept_branch_note_puts_no_name_into_a_command() {
        let (_root, repo) = fixture();
        git(&repo, &["update-ref", "refs/heads/bystander", &git(&repo, &["rev-parse", "HEAD"])]);
        for name in ["with space", "-x"] {
            assert_eq!(attempt(&repo, name), "Invalid worktree branch name", "{name}");
        }
        fs::write(repo.join(".git/worktrees"), "").unwrap();
        for name in ["team/O'Brien", "say;hi&bye", "cost$HOME", "tick`id`", "x$(id)", "team/-x"] {
            let error = attempt(&repo, name);
            assert!(error.contains(&format!("The branch {name} was created")), "{name}: {error}");
            assert!(error.contains("`git branch -d -- <branch>` with that branch deletes it"), "{name}: {error}");
            assert!(!error.contains(&format!("-d -- {name}")) && !error.contains(&format!("-d {name}")), "{name}: {error}");
            // Following the template, the name as one argument, deletes exactly it.
            let output = git::tests::raw(&repo, &["branch", "-d", "--", name]);
            assert!(output.status.success(), "{name}: {output:?}");
            assert_eq!(branch_at(&repo, name), None, "{name}");
        }
        assert!(branch_at(&repo, "bystander").is_some() && branch_at(&repo, "main").is_some());
    }

    /// Review 18322 P2: names with characters a Windows file name cannot hold,
    /// through the note alone.
    #[test]
    fn the_kept_branch_note_formats_any_name_as_text() {
        for name in ["say\"hi\"", "a<b>c", "pipe|name", "team/O'Brien"] {
            let note = kept_branch_note(name, "abc123");
            assert_eq!(
                note,
                format!(". The branch {name} was created at abc123 and is kept: a retry with the same branch checks it out as an existing branch, and `git branch -d -- <branch>` with that branch deletes it while no checkout uses it")
            );
            assert_eq!(note.matches(name).count(), 1, "{note}");
        }
    }

    /// Review 18322 P2: a rollback that cannot remove its checkout gives no
    /// command that removes it, unless the checkout is still the harness's
    /// and holds nothing. The validator's fixtures: the checkout moved and
    /// another made at its old path (with an untracked file, and empty), and
    /// staged content only in the index after the folder was emptied.
    #[test]
    fn a_kept_checkout_with_work_or_another_owner_gets_no_removal_command() {
        let no_command = |error: &str| {
            assert!(!error.contains("worktree remove") && !error.contains("--force"), "{error}");
            assert!(error.contains("The worktree is left for you to inspect"), "{error}");
        };
        for untracked in [true, false] {
            let (_root, repo) = fixture();
            let pending = make(&repo, json!({"repo": repo, "branch": "review", "base": "main"}));
            let (folder, admin, head) = (pending.worktree().path.clone(), pending.worktree().admin.clone(), pending.head.clone());
            let moved = repo.parent().unwrap().join("moved");
            plain(&repo, &["worktree", "move", "--", folder.to_str().unwrap(), moved.to_str().unwrap()]);
            plain(&repo, &["worktree", "add", "--no-checkout", "--detach", "--", folder.to_str().unwrap(), "main"]);
            if untracked {
                fs::write(folder.join("notes.txt"), "mine").unwrap();
            }
            let error = pending.roll_back().unwrap_err();
            no_command(&error);
            for part in [
                "because the path is no longer the harness-owned worktree, and the harness can no longer confirm it is the checkout it made".to_string(),
                format!("It was last known in the folder {}, registered with Git in {}, of the repository {}.", folder.display(), admin.display(), repo.display()),
            ] {
                assert!(error.contains(&part), "untracked {untracked}: {part}\n{error}");
            }
            assert!(folder.join(".git").is_file(), "untracked {untracked}");
            assert_eq!(fs::read_to_string(folder.join("notes.txt")).ok().as_deref(), untracked.then_some("mine"));
            assert_eq!(plain(&moved, &["rev-parse", "HEAD"]), head);
        }

        let (_root, repo) = fixture();
        let pending = make(&repo, json!({"repo": repo, "branch": "review", "base": "main"}));
        let folder = pending.worktree().path.clone();
        fs::write(folder.join("staged.txt"), "only in the index").unwrap();
        plain(&folder, &["add", "--", "staged.txt"]);
        let blob = plain(&folder, &["rev-parse", ":staged.txt"]);
        for entry in fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() != ".git" {
                fs::remove_file(entry.path()).unwrap();
            }
        }
        let error = pending.roll_back().unwrap_err();
        no_command(&error);
        assert!(error.contains("its index has entries, staged content perhaps among them, which may be work"), "{error}");
        assert!(error.contains(&format!("It stays in the folder {}", folder.display())), "{error}");
        assert_eq!(plain(&folder, &["rev-parse", ":staged.txt"]), blob);

        // An empty index, with a file in the folder.
        let (_root, repo) = fixture();
        let pending = make(&repo, json!({"repo": repo, "branch": "review", "base": "main"}));
        let folder = pending.worktree().path.clone();
        plain(&folder, &["rm", "-r", "-q", "--cached", "--", "."]);
        for entry in fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() != ".git" {
                fs::remove_file(entry.path()).unwrap();
            }
        }
        fs::write(folder.join("notes.txt"), "mine").unwrap();
        let error = pending.roll_back().unwrap_err();
        no_command(&error);
        assert!(error.contains("its folder holds more than its `.git` file, which may be work"), "{error}");
        assert_eq!(fs::read_to_string(folder.join("notes.txt")).unwrap(), "mine");
    }

    /// Review 18097 P3: the lifecycle test's plain-Git control stays in its
    /// fixture whatever `GIT_*` variables this process has. Runs that test
    /// alone in a child with a repository, work tree and command-scope
    /// setting that would each break the control if it inherited them.
    #[test]
    fn the_plain_git_control_ignores_inherited_git_variables() {
        let elsewhere = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(crate::peer::current_exe().unwrap())
            .args([
                "--exact",
                "worktrees::tests::a_hook_registered_in_configuration_runs_at_no_lifecycle_step",
                "--test-threads=1",
            ])
            .env("GIT_DIR", elsewhere.path().join("missing.git"))
            .env("GIT_WORK_TREE", elsewhere.path())
            .env("GIT_CONFIG_PARAMETERS", "'hook.mcr-probe.enabled'='false'")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && stdout.contains("1 passed"), "{output:?}");
        assert!(fs::read_dir(elsewhere.path()).unwrap().next().is_none(), "the child wrote outside its fixture");
    }

    #[test]
    fn refuses_ambiguous_requests_paths_outside_scope_and_option_operands() {
        let (_root, repo) = fixture();
        assert!(serde_json::from_value::<Request>(
            json!({"repo": repo, "branch": "feature", "base": "main", "commit": "HEAD"})
        )
        .is_err());
        let request =
            serde_json::from_value(json!({"repo": repo, "branch": "feature", "base": "main"}))
                .unwrap();
        let scope = repo.join("unrelated");
        assert!(create(request, None, Some(&scope), &scope, "test")
            .err()
            .unwrap()
            .contains("stay in your folder"));
        let request =
            serde_json::from_value(json!({"repo": repo, "branch": "--force", "base": "main"}))
                .unwrap();
        assert!(create(request, None, None, &scope, "test")
            .err()
            .unwrap()
            .contains("Invalid worktree branch"));
        assert!(!repo.parent().unwrap().join("wt").exists());
    }

    /// MCR-233: the operator's request from the New agent dialog names the
    /// folder the app checked and treats the page's branch and base as text.
    #[test]
    fn the_operators_request_takes_the_checked_folder_and_checks_the_pages_text() {
        let (_root, repo) = fixture();
        assert_eq!(
            operator_request(&repo, "  feature/new ", None).unwrap(),
            json!({"repo": repo, "branch": "feature/new", "base": "HEAD"})
        );
        assert_eq!(operator_request(&repo, "lane", Some("  ")).unwrap()["base"], "HEAD");
        assert_eq!(
            operator_request(&repo, "lane", Some(" origin/main ")).unwrap()["base"],
            "origin/main"
        );
        assert_eq!(
            operator_request(&repo, "  ", Some("main")).unwrap_err(),
            "Name the branch to work on"
        );
        for branch in ["--force", "-b", "HEAD", &"x".repeat(201)] {
            assert_eq!(
                operator_request(&repo, branch, None).unwrap_err(),
                "Invalid worktree branch name",
                "{branch}"
            );
        }
        for base in ["--all", "-", "ma\nin", &"x".repeat(1025)] {
            assert_eq!(
                operator_request(&repo, "lane", Some(base)).unwrap_err(),
                "Invalid worktree revision",
                "{base:?}"
            );
        }
    }

    /// MCR-233: that request goes through `create` as an agent's does. A new
    /// branch starts at what the folder has checked out, and a request Git
    /// refuses leaves no branch and no checkout.
    #[test]
    fn the_operators_request_starts_at_the_folders_head_and_a_refused_one_makes_nothing() {
        let (_root, repo) = fixture();
        let track = repo.parent().unwrap();
        plain(&repo, &["checkout", "-q", "-b", "current"]);
        fs::write(repo.join("tracked"), "current").unwrap();
        plain(&repo, &["commit", "-qam", "on current"]);
        let head = git(&repo, &["rev-parse", "HEAD"]);
        let ask = |folder: &Path, branch: &str, base: Option<&str>| {
            let request = operator_request(folder, branch, base).unwrap();
            create(serde_json::from_value(request).unwrap(), None, None, track, "test")
        };
        let pending = ask(&repo, "feature/new", None).unwrap();
        // A launch that fails from here has this to say: the branch was made and stays
        assert!(pending.created_branch().is_some_and(|note| note.contains(&format!("The branch feature/new was created at {head} and is kept"))));
        let path = pending.worktree().path.clone();
        assert_eq!(path, track.join("wt").join("feature%2Fnew"));
        assert_eq!(git(&path, &["branch", "--show-current"]), "feature/new");
        assert_eq!(git(&path, &["rev-parse", "HEAD"]), head);
        assert_eq!(fs::read(path.join("tracked")).unwrap(), b"current");
        // Clean and at its base, the folder's branch: removed, and Git keeps the branch
        pending.keep().cleanup(deadline()).unwrap();
        assert!(!path.exists());
        assert_eq!(branch_at(&repo, "feature/new"), Some(head.clone()));
        // An existing branch is checked out, whatever the base says
        git(&repo, &["branch", "existing", "main"]);
        let existing = ask(&repo, "existing", None).unwrap();
        assert_eq!(existing.created_branch(), None, "a branch that was there is no branch the harness made");
        assert_eq!(
            git(&existing.worktree().path, &["rev-parse", "HEAD"]),
            git(&repo, &["rev-parse", "main"])
        );
        drop(existing);
        let made = || fs::read_dir(track.join("wt")).unwrap().count();
        assert_eq!(made(), 0, "a launch that never started rolls its checkout back");
        // ... and the branch made for it stays: the drop undoes the checkout only
        drop(ask(&repo, "left", None).unwrap());
        assert_eq!((made(), branch_at(&repo, "left")), (0, Some(head.clone())));
        for (branch, base, why) in [
            ("a..b", None, "Invalid worktree branch name"),
            ("lane", Some("no-such-base"), "Git:"),
            ("current", None, "cannot also be its base"),
            ("main", Some("--upload-pack=x"), "Invalid worktree revision"),
        ] {
            let refused = operator_request(&repo, branch, base)
                .and_then(|request| {
                    create(serde_json::from_value(request).unwrap(), None, None, track, "test").map(drop)
                })
                .unwrap_err();
            assert!(refused.contains(why), "{branch}: {refused}");
        }
        assert_eq!(made(), 0);
        assert_eq!((branch_at(&repo, "lane"), branch_at(&repo, "a..b")), (None, None));
        // A folder inside the checkout is not taken for the checkout
        let inside = repo.join("inside");
        fs::create_dir(&inside).unwrap();
        assert_eq!(ask(&inside, "lane", None).err().unwrap(), NOT_A_ROOT);
        // Nor a folder that is no checkout at all, or a bare repository: Git's own refusal
        assert!(ask(track, "lane", None).err().unwrap().starts_with("Git:"));
        let bare = track.join("bare.git");
        plain(track, &["init", "--bare", "-q", "bare.git"]);
        assert!(ask(&bare, "lane", None).err().unwrap().starts_with("Git:"));
        assert_eq!((made(), branch_at(&repo, "lane")), (0, None));
    }
}
