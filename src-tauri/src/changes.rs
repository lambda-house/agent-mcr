//! The Changes pane of a hosted session (MCR-176): its branch and head, the
//! commits ahead of and behind the base, what is not committed, and a diff
//! per file. Read only: nothing here stages, commits, discards or fetches.
//!
//! The page names a session, never a path: `harness_changes` takes the
//! folder from the runner's record of that session, and every git call runs
//! in the top of the work tree `git rev-parse --show-toplevel` finds there
//! (a Codex session may sit in a subfolder).
//!
//! Git runs as the operator and outside any agent's sandbox, in a
//! repository an agent can write to. A repository's own config can make a
//! read-only command run a program: `core.fsmonitor` at every status, a
//! filter driver's `clean` or `process` for every file whose stat changed,
//! `diff.<driver>.textconv`, `diff.external`, `status.submoduleSummary`.
//! The shared runner (`git::run`, MCR-174) switches those off for every
//! call, and clears inherited `GIT_*` variables, hooks, optional locks (the
//! index is never written), lazy fetches and prompts, with a deadline and a
//! cap on each output stream, filter drivers whose names hold `=` included,
//! and with `log.showSignature=false`, so a signed commit runs no gpg (the
//! pane's formats use no `%G` placeholder either). The pane calls only the
//! subcommands the runner guards (`rev-parse`, `symbolic-ref`,
//! `merge-base`, `log`, `status`, `diff`); the tests below check the runner
//! against each program a repository's config could run.
//!
//! Lines of a diff that have the shape of a credential (`secret_shape`, the
//! detector of the cockpit and of Copy as task) are not sent to the page:
//! the line keeps its `+`/`-` mark, says it was hidden, and the file and
//! the whole read count them. Private key blocks are judged per hunk, since
//! a hunk can hold any part of one (`hide`). Branch, base and upstream
//! names, commit subjects and authors and file names of that shape are
//! hidden too. Screenshots of Live travel; the operator still learns that a
//! token is about to be committed, which is what they need to act on, and
//! can read it in a terminal of their own.
//!
//! One read describes one head: HEAD, the base and the upstream are
//! resolved to shas once, and every later call names those shas, so an
//! agent that commits during the read cannot mix two heads in one answer.
//! The uncommitted files are the net diff from that head plus what `git
//! status` reports beside it (a staged change the work tree may put back,
//! which a commit would still take). A file git status lists is never
//! dropped: a diff git refuses says so. Logs are read with
//! `--encoding=UTF-8`, and a count git refuses is an error, never "even".
//!
//! Files git does not track are shown as all added. Git only names them
//! (`status --untracked-files=all`, ignored files left out); the pane reads
//! them itself (`Added`), since `git diff --no-index` would follow a link
//! put there after the list was made. They are read last, under a time
//! limit and a byte limit of their own, and whatever fails there leaves
//! names without content, never an error: a flood of new files costs the
//! tracked changes nothing.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Bytes of one diff call (all files of one side); the rest is not loaded
pub const PATCH_LIMIT: usize = 2 * 1024 * 1024;
/// Bytes of one file's diff sent to the page; a larger one is not shown
pub const FILE_DIFF: usize = 256 * 1024;
/// Bytes of a file or status list
const LIST_LIMIT: usize = 1024 * 1024;
/// Bytes of a one-line answer (a sha, a ref name, counts)
const LINE_LIMIT: usize = 64 * 1024;
/// Bytes of the ahead/behind marks: two per commit
const COUNT_LIMIT: usize = 8 * 1024 * 1024;
pub const MAX_FILES: usize = 500;
pub const MAX_COMMITS: usize = 100;
/// The time git may take to name every untracked file, and then the time
/// the pane may take to read them. Long in tests: a busy machine must not
/// turn a listed file into its folder's name.
const UNTRACKED_TIME: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 3 });
/// Bytes at a file's start looked at before the rest is read (git's own
/// look for a NUL takes as many)
const SNIFF: usize = 8000;

/// What a diff line says instead of a credential
pub const HIDDEN: &str = "··· hidden: this line has the shape of a credential";
/// What a hunk header says after its ranges instead of such a line
const HIDDEN_CONTEXT: &str = "··· hidden";

/// One git call: `git <args>` in `dir`. The runner owns the timeout and the
/// bound on what is read (`limit` bytes of standard output).
pub trait Git {
    /// `Ok(Some(_))` when git exited with 0; `Ok(None)` when it exited
    /// otherwise (no such ref, not a work tree); `Err` when it could not run
    /// or ran out of time.
    fn run(&self, dir: &Path, args: &[String], limit: usize) -> Result<Option<Out>, String>;

    /// The same call, given up after `most` when that comes first.
    fn run_within(&self, _most: Duration, dir: &Path, args: &[String], limit: usize) -> Result<Option<Out>, String> {
        self.run(dir, args, limit)
    }
}

/// Git through the shared runner (MCR-174), with one deadline for the
/// whole read: each call gets the time that is left.
pub struct SharedGit {
    pub until: Instant,
}

/// The time one read of the pane may take, all its git calls together
pub const DEADLINE: Duration = Duration::from_secs(8);

impl SharedGit {
    pub fn started() -> Self {
        SharedGit { until: Instant::now() + DEADLINE }
    }
}

impl Git for SharedGit {
    fn run(&self, dir: &Path, args: &[String], limit: usize) -> Result<Option<Out>, String> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("Reading the work tree took too long.".into());
        }
        match crate::git::run(dir, args, left, limit) {
            Ok(out) if out.status.success() => Ok(Some(Out { stdout: out.stdout, truncated: false })),
            Ok(_) => Ok(None),
            // The runner keeps nothing of an output past its cap
            Err(crate::git::Error::OutputLimit { .. }) => Ok(Some(Out { stdout: vec![], truncated: true })),
            Err(crate::git::Error::Other(e)) if e.kind() == std::io::ErrorKind::TimedOut => Err("Reading the work tree took too long.".into()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn run_within(&self, most: Duration, dir: &Path, args: &[String], limit: usize) -> Result<Option<Out>, String> {
        SharedGit { until: self.until.min(Instant::now() + most) }.run(dir, args, limit)
    }
}

pub struct Out {
    pub stdout: Vec<u8>,
    /// Standard output went past the limit and was cut there
    pub truncated: bool,
}

#[derive(Serialize, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    /// None: the folder is not in a git work tree
    pub repo: Option<Repo>,
    pub note: Option<String>,
    /// The work trees the pane may show instead (`place`), for its picker
    pub trees: Vec<Tree>,
    /// The tree shown is the one the page's hint named (`place`)
    pub followed: bool,
}

/// One work tree of a repository: its top folder and its branch
#[derive(Serialize, Debug, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    pub path: String,
    /// None: a detached head, or a name with the shape of a credential
    pub branch: Option<String>,
}

/// Work trees listed for the picker, the main one included
pub const MAX_TREES: usize = 20;

#[derive(Serialize, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub root: String,
    /// None: a detached head
    pub branch: Option<String>,
    /// None: no commit yet
    pub head: Option<String>,
    pub base: Option<Track>,
    pub base_note: Option<String>,
    /// The branch's upstream, when it has one
    pub upstream: Option<Track>,
    /// Ahead of the base, newest first
    pub commits: Vec<Commit>,
    pub commits_more: bool,
    /// From the merge base with the base to the head
    pub committed: Side,
    /// From the head to the work tree, staged or not, then the untracked files
    pub uncommitted: Side,
    /// Untracked, by name only: not among the files of `uncommitted`
    pub untracked: Vec<String>,
    pub untracked_more: bool,
    /// Lines, subjects and names hidden as credential shapes
    pub hidden: usize,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub name: String,
    pub ahead: u64,
    pub behind: u64,
    pub merge_base: Option<String>,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    pub sha: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    /// Seconds since 1970
    pub time: u64,
}

#[derive(Serialize, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub files: Vec<File>,
    /// More files than `MAX_FILES`, or a list cut at its limit
    pub more: bool,
    pub note: Option<String>,
}

#[derive(Serialize, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub path: String,
    /// Git's letter: M, A, D, T (type), U (unmerged), ? (untracked)
    pub status: String,
    /// Uncommitted only: in the index / in the work tree
    pub staged: bool,
    pub unstaged: bool,
    /// None for a binary file
    pub added: Option<u64>,
    pub removed: Option<u64>,
    pub binary: bool,
    pub diff: Option<String>,
    /// Why there is no diff: binary, too large, not loaded
    pub diff_note: Option<String>,
    pub hidden: usize,
    /// Uncommitted only: listed by `git status` but not by the net diff
    /// from the head, with a staged diff and a work tree diff (the work tree
    /// may put the staged change back: a commit would still take it). Its
    /// diff is the staged one, then the work tree's. Nothing here says the
    /// head and the work tree agree: the file can change during the read.
    pub undone: bool,
    /// Uncommitted only: git does not track it. Its diff is its content, read from the file
    pub untracked: bool,
}

const TOO_LARGE: &str = "too large to show here: read it in a terminal";
const NOT_LOADED: &str = "not loaded: the diff of all files passed the limit";
const UNMATCHED: &str = "not shown: its part of the diff could not be told apart";
const NOT_AVAILABLE: &str = "diff not available: git refused it; staged or not as git status said";
const CHANGED_DURING: &str = "no diff now: git status listed it, then it changed while the pane read; Refresh";

const SYMLINK: &str = "a symbolic link: not followed";
const NOT_A_FILE: &str = "not a regular file: not read";
const UNREADABLE: &str = "not shown: it could not be read as a regular file of this work tree";
const NAME_HIDDEN: &str = "(hidden: has the shape of a credential)";

/// Everything the pane shows for the folder `cwd`.
pub fn read(git: &dyn Git, cwd: &Path) -> Result<Changes, String> {
    let plain = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let Some(top) = git.run(cwd, &plain(&["rev-parse", "--show-toplevel"]), LINE_LIMIT)? else {
        return Ok(Changes { note: Some("This folder is not in a git work tree.".into()), ..Changes::default() });
    };
    let root = line(&top.stdout);
    if root.is_empty() {
        return Ok(Changes { note: Some("This folder is not in a git work tree.".into()), ..Changes::default() });
    }
    let dir = Path::new(&root);
    let r = Reader { git, dir };
    let mut repo = Repo { root: root.clone(), ..Repo::default() };
    repo.branch = r.line(&["symbolic-ref", "--quiet", "--short", "HEAD"])?.filter(|b| !b.is_empty());
    // The head and every ref compared with it are resolved once, and only
    // those shas are used after: an agent that commits while the pane reads
    // cannot make one answer describe two heads.
    repo.head = r.line(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])?.filter(|h| !h.is_empty());

    if let Some(head) = repo.head.clone() {
        match r.base()? {
            Some((name, base)) => {
                let merge_base = r.line(&["merge-base", &base, &head])?.filter(|m| !m.is_empty());
                let (behind, ahead) = r.counts("the base", &base, &head)?;
                repo.base = Some(Track { name: name.clone(), ahead, behind, merge_base: merge_base.clone() });
                let (commits, more) = r.commits(&base, &head)?;
                repo.commits = commits;
                repo.commits_more = more;
                match merge_base {
                    Some(mb) => repo.committed = r.side(&[&mb, &head], false)?,
                    None => repo.committed.note = Some("The head has no commit in common with the base.".into()),
                }
            }
            None => repo.base_note = Some("No base: the repository has neither origin/HEAD nor origin/main.".into()),
        }
        // `@{upstream}` follows the branch's setting, which can change during
        // the read: it is asked once, and the ref it named then is resolved
        if let Some(full) = r.line(&["rev-parse", "--symbolic-full-name", "@{upstream}"])?.filter(|u| u.starts_with("refs/")) {
            if let Some(sha) = r.line(&["rev-parse", "--verify", "--quiet", &format!("{full}^{{commit}}")])?.filter(|u| !u.is_empty()) {
                let (behind, ahead) = r.counts("the upstream", &sha, &head)?;
                // Git's own short name of that ref: unambiguous in this repository
                let name = r.line(&["rev-parse", "--abbrev-ref", &full])?.filter(|n| !n.is_empty()).unwrap_or(full);
                repo.upstream = Some(Track { name, ahead, behind, merge_base: None });
            }
        }
    } else {
        repo.base_note = Some("No commit yet.".into());
    }

    let (status, status_more) = r.tracked()?;
    if let Some(head) = repo.head.clone() {
        repo.uncommitted = r.side(&[&head], true)?;
        for file in &mut repo.uncommitted.files {
            if let Some(xy) = status.iter().find(|(path, _)| *path == file.path).map(|(_, xy)| xy) {
                let (x, y) = (xy.as_bytes()[0], xy.as_bytes()[1]);
                file.staged = x != b' ';
                file.unstaged = y != b' ';
                file.status = (if x == b' ' { y } else { x } as char).to_string();
            }
        }
        // A change git status sees that the net diff from the head does not
        // (staged, and the work tree may put it back: a commit takes it).
        // Every such path is listed, whatever its diffs say.
        let missing: Vec<&(String, String)> = status.iter().filter(|(path, _)| !repo.uncommitted.files.iter().any(|f| f.path == *path)).collect();
        for (n, (path, xy)) in missing.into_iter().enumerate() {
            if n >= ONE_BY_ONE || repo.uncommitted.files.len() >= MAX_FILES {
                repo.uncommitted.more = true;
                break;
            }
            repo.uncommitted.files.push(r.undone(&head, path, xy)?);
        }
    } else {
        repo.uncommitted.files = status.into_iter().map(|(path, xy)| File { status: xy.trim().chars().next().unwrap_or('A').to_string(), staged: xy.as_bytes()[0] != b' ', unstaged: xy.as_bytes()[1] != b' ', path, diff_note: Some("no commit to compare with yet".into()), ..File::default() }).collect();
    }
    if status_more {
        repo.uncommitted.more = true;
    }
    // Last, so that new files take neither time nor rows from tracked ones
    r.untracked(&mut repo);

    // Names, subjects and authors are shown too: hide those with the shape as well
    let mut hidden = 0;
    let mut name = |s: &mut String| {
        if crate::secret_shape::looks_secret(s) {
            *s = NAME_HIDDEN.into();
            hidden += 1;
        }
    };
    for c in &mut repo.commits {
        name(&mut c.subject);
        name(&mut c.author);
    }
    for f in repo.committed.files.iter_mut().chain(repo.uncommitted.files.iter_mut()) {
        name(&mut f.path);
    }
    repo.untracked.iter_mut().for_each(&mut name);
    if let Some(b) = repo.branch.as_mut() {
        name(b);
    }
    for t in repo.base.iter_mut().chain(repo.upstream.iter_mut()) {
        name(&mut t.name);
    }
    repo.hidden = hidden + repo.committed.files.iter().chain(&repo.uncommitted.files).map(|f| f.hidden).sum::<usize>();
    Ok(Changes { repo: Some(repo), ..Changes::default() })
}

/// Where the pane reads, and what its picker offers.
pub struct Place {
    pub folder: PathBuf,
    pub trees: Vec<Tree>,
    pub followed: bool,
}

/// The folder the pane reads for a session whose folder is `folder`, given
/// the page's `hint` (the folder the agent's transcript last named, or a
/// tree the operator picked). The hint is a path the page sends, so it only
/// selects: git, run in it, must name a work tree that its repository
/// registers (`registered`: a `.git` file anywhere can name any common
/// directory), and that repository must be the session folder's, or the
/// hint must lie below the session folder (a session started above the
/// repository it works in). That tree is read. Anything else reads the
/// session folder, as without a hint. Two `rev-parse` calls at most; the
/// picker's list is read from files (`trees`).
pub fn place(git: &dyn Git, folder: &Path, hint: Option<&str>) -> Place {
    let session = tree_at(git, folder).ok().flatten();
    let hint = hint.map(Path::new).filter(|h| h.is_absolute()).and_then(|h| dunce::canonicalize(h).ok());
    if let Some(hint) = hint {
        if let Some((top, common)) = tree_at(git, &hint).ok().flatten().filter(|(top, common)| registered(common, top)) {
            let same_repo = session.as_ref().is_some_and(|(_, c)| *c == common);
            let base = dunce::canonicalize(folder).unwrap_or_else(|_| folder.into());
            if same_repo || (hint.starts_with(&base) && top.starts_with(&base)) {
                let mut offered = trees(&common, &top);
                if !same_repo {
                    // Only what the hint could take: the trees below the session folder
                    offered.retain(|t| Path::new(&t.path).starts_with(&base));
                }
                return Place { folder: top, trees: offered, followed: true };
            }
        }
    }
    let offered = session.map(|(top, common)| trees(&common, &top)).unwrap_or_default();
    Place { folder: folder.into(), trees: offered, followed: false }
}

/// The work trees of the repository whose common directory is `common`,
/// main first, at most `MAX_TREES`, and `shown` always. Read from files,
/// with no git process (`git::run` confines `git worktree list` on Unix
/// only): the main tree holds `common` as its `.git`; a
/// linked one is named by `<common>/worktrees/<name>/gitdir` (absolute, or
/// relative to that folder with `worktree.useRelativePaths`) and kept only
/// when its own `.git` file points back there, so a stale or foreign entry
/// is left out. The list is only offered: a tree picked from it comes back
/// as a hint, which `place` checks with git.
pub fn trees(common: &Path, shown: &Path) -> Vec<Tree> {
    let mut tops: Vec<PathBuf> = Vec::new();
    if common.file_name().is_some_and(|n| n == ".git") {
        if let Some(main) = common.parent().filter(|m| admin_of(m).as_deref() == Some(common)) {
            tops.push(main.to_path_buf());
        }
    }
    let mut linked: Vec<PathBuf> = Vec::new();
    let admins = dunce::canonicalize(common.join("worktrees")).ok();
    if let (Some(admins), Ok(entries)) = (admins.as_deref(), std::fs::read_dir(common.join("worktrees"))) {
        for entry in entries.flatten().take(MAX_TREES * 4) {
            // An entry that is a link into another repository's admin folders is none of this one's
            let admin = dunce::canonicalize(entry.path()).ok().filter(|a| a.parent() == Some(admins));
            if let Some(top) = admin.and_then(|admin| linked_top(&admin)) {
                linked.push(top);
            }
        }
    }
    linked.sort();
    tops.extend(linked);
    tops.dedup();
    tops.truncate(MAX_TREES);
    if !tops.iter().any(|t| t == shown) {
        tops.push(shown.to_path_buf());
    }
    tops.iter()
        .filter(|top| !crate::secret_shape::looks_secret(&top.display().to_string()))
        .map(|top| Tree { path: top.display().to_string(), branch: admin_of(top).and_then(|a| branch_in(&a.join("HEAD"))) })
        .collect()
}

/// Whether the repository whose common directory is `common` registers
/// `top` as one of its work trees (both canonical): its main tree, or a
/// linked tree whose admin folder below `<common>/worktrees` names it back.
pub(crate) fn registered(common: &Path, top: &Path) -> bool {
    let Some(admin) = admin_of(top) else { return false };
    if admin == common {
        return common.file_name().is_some_and(|n| n == ".git") && common.parent() == Some(top);
    }
    dunce::canonicalize(common.join("worktrees")).ok().as_deref() == admin.parent() && linked_top(&admin).as_deref() == Some(top)
}

/// The tree a linked tree's admin folder (canonical) names in its `gitdir`
/// (absolute, or relative to that folder), when that tree's `.git` file
/// names the admin folder back; canonical
fn linked_top(admin: &Path) -> Option<PathBuf> {
    let text = read_small(&admin.join("gitdir")).ok()?;
    let dot_git = admin.join(text.trim_end_matches(['\n', '\r']));
    let top = dot_git.parent().filter(|_| dot_git.file_name().is_some_and(|n| n == ".git"))?;
    let top = dunce::canonicalize(top).ok()?;
    (admin_of(&top).as_deref() == Some(admin)).then_some(top)
}

/// The git folder of the work tree `top` (canonical): its `.git` folder, or
/// the folder its `.git` file names (`gitdir: `, maybe relative to `top`)
fn admin_of(top: &Path) -> Option<PathBuf> {
    let dot_git = top.join(".git");
    if dot_git.is_dir() {
        return dunce::canonicalize(&dot_git).ok();
    }
    let text = read_small(&dot_git).ok()?;
    let named = text.lines().next()?.strip_prefix("gitdir: ")?;
    dunce::canonicalize(top.join(named)).ok()
}

/// The branch a `HEAD` file names; None for a detached head or a name with
/// the shape of a credential
fn branch_in(head: &Path) -> Option<String> {
    let text = read_small(head).ok()?;
    let name = text.lines().next()?.strip_prefix("ref: refs/heads/")?.trim();
    (!name.is_empty() && !crate::secret_shape::looks_secret(name)).then(|| name.to_string())
}

/// The top and the common directory of the work tree that holds `dir`,
/// both canonical: one confined `rev-parse`
fn tree_at(git: &dyn Git, dir: &Path) -> Result<Option<(PathBuf, PathBuf)>, String> {
    let args: Vec<String> = ["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-common-dir"].iter().map(|a| a.to_string()).collect();
    let Some(out) = git.run(dir, &args, LINE_LIMIT)? else { return Ok(None) };
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines = text.lines().filter(|l| !l.is_empty());
    let (Some(top), Some(common)) = (lines.next(), lines.next()) else { return Ok(None) };
    let real = |p: &str| dunce::canonicalize(p).ok();
    Ok(real(top).zip(real(common)))
}

/// The top folder of the work tree that holds `dir`, canonical; None when `dir` is in none
pub fn top(git: &dyn Git, dir: &Path) -> Result<Option<PathBuf>, String> {
    Ok(tree_at(git, dir)?.map(|(top, _)| top))
}

/// A small regular file's text: a `gitdir`, `.git` or `HEAD` file holds one
/// line. An agent can put anything there: a named pipe or a device is
/// refused without waiting (opened without blocking, then checked).
fn read_small(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"));
    }
    let mut text = String::new();
    file.take(4096).read_to_string(&mut text)?;
    Ok(text)
}

struct Reader<'a> {
    git: &'a dyn Git,
    dir: &'a Path,
}

/// Diff options that keep config out of what is parsed (`git::run` adds
/// `--no-ext-diff` and `--no-textconv` to every diff)
const DIFF: [&str; 7] = ["--no-color", "--no-renames", "--no-relative", "--submodule=short", "--ignore-submodules=dirty", "--src-prefix=a/", "--dst-prefix=b/"];

impl Reader<'_> {
    fn run(&self, args: &[&str], limit: usize) -> Result<Option<Out>, String> {
        let all: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        self.git.run(self.dir, &all, limit)
    }

    fn line(&self, args: &[&str]) -> Result<Option<String>, String> {
        Ok(self.run(args, LINE_LIMIT)?.map(|o| line(&o.stdout)))
    }

    /// origin/HEAD, else origin/main: its name and the commit it names now
    fn base(&self) -> Result<Option<(String, String)>, String> {
        let sha = |r: &str| -> Result<Option<String>, String> { Ok(self.line(&["rev-parse", "--verify", "--quiet", &format!("{r}^{{commit}}")])?.filter(|s| !s.is_empty())) };
        if let Some(r) = self.line(&["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"])? {
            if let Some(name) = r.strip_prefix("refs/remotes/") {
                if let Some(at) = sha(&format!("refs/remotes/{name}"))? {
                    return Ok(Some((name.to_string(), at)));
                }
            }
        }
        Ok(sha("refs/remotes/origin/main")?.map(|at| ("origin/main".into(), at)))
    }

    /// (behind, ahead) of HEAD against `other`. `log` marks each commit of
    /// the symmetric range `<` (only in `other`) or `>` (only in HEAD):
    /// `rev-list --count` is not among the runner's guarded subcommands.
    /// The marks are read as UTF-8 whatever `i18n.logOutputEncoding` says,
    /// and a count git refused is an error, never "even". `what` says which
    /// ref in fixed words: a ref's own name may have a credential's shape,
    /// and an error reaches the page unredacted.
    fn counts(&self, what: &str, other: &str, head: &str) -> Result<(u64, u64), String> {
        let range = format!("{other}...{head}");
        let Some(out) = self.run(&["log", "--no-color", "--no-show-signature", "--encoding=UTF-8", "--left-right", "--format=%m", &range, "--"], COUNT_LIMIT)? else {
            return Err(format!("Git could not count the commits between {what} and the head."));
        };
        if out.truncated {
            return Err(format!("The head and {what} are too far apart to count here."));
        }
        let marks = String::from_utf8_lossy(&out.stdout);
        let count = |m: &str| marks.lines().filter(|l| *l == m).count() as u64;
        Ok((count("<"), count(">")))
    }

    fn commits(&self, base: &str, head: &str) -> Result<(Vec<Commit>, bool), String> {
        let n = format!("-n{}", MAX_COMMITS + 1);
        let range = format!("{base}..{head}");
        let Some(out) = self.run(&["log", "--no-color", "--no-show-signature", "--encoding=UTF-8", "--format=%H%x1f%h%x1f%an%x1f%ct%x1f%s%x1e", &n, &range, "--"], LIST_LIMIT)? else { return Ok((vec![], false)) };
        let text = String::from_utf8_lossy(&out.stdout);
        let mut commits: Vec<Commit> = text
            .split('\x1e')
            .filter_map(|rec| {
                let mut f = rec.trim_start_matches('\n').split('\x1f');
                let (sha, short, author, time, subject) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
                (!sha.is_empty()).then(|| Commit { sha: sha.into(), short: short.into(), author: author.into(), time: time.parse().unwrap_or(0), subject: subject.into() })
            })
            .collect();
        let more = commits.len() > MAX_COMMITS || out.truncated;
        commits.truncate(MAX_COMMITS);
        Ok((commits, more))
    }

    /// `git status -z` entries, without the one an output cut at its limit
    /// left half written; and whether it was cut
    fn status(&self, untracked: &str, most: Duration) -> Result<(Vec<(String, String)>, bool), String> {
        let args = ["status", "--porcelain=v1", "-z", "--no-renames", untracked, "--ignore-submodules=dirty"].map(String::from);
        let Some(out) = self.git.run_within(most, self.dir, &args, LIST_LIMIT)? else {
            return Ok((vec![], false));
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let mut entries: Vec<&str> = text.split('\0').filter(|e| e.len() > 3).collect();
        if out.truncated {
            entries.pop();
        }
        Ok((entries.into_iter().map(|e| (e[3..].to_string(), e[..2].to_string())).collect(), out.truncated))
    }

    /// XY letters per tracked path. Read apart from the untracked names, so
    /// that a flood of those cannot push the tracked ones out of the list.
    fn tracked(&self) -> Result<(Vec<(String, String)>, bool), String> {
        let (all, cut) = self.status("--untracked-files=no", DEADLINE)?;
        Ok((all.into_iter().filter(|(_, xy)| xy != "??" && xy != "!!").collect(), cut))
    }

    /// Adds the untracked files to `repo`: a row with its content for each
    /// file, up to `MAX_FILES` rows with the tracked ones, and a name alone
    /// for what has no row. Those are the files past that limit, a
    /// repository inside this one (git names its folder), a path that has a
    /// row already (`git rm --cached` leaves the file) and a name that is
    /// not UTF-8, which would not open as the page spells it. When there are
    /// too many to name one by one in the time or the bytes allowed, git
    /// names untracked folders whole, as it does by default.
    fn untracked(&self, repo: &mut Repo) {
        let names = |mode: &str, most: Duration| -> Option<Vec<String>> {
            let (all, cut) = self.status(mode, most).ok()?;
            (!cut).then(|| all.into_iter().filter(|(_, xy)| xy == "??").map(|(path, _)| path).collect())
        };
        let Some(found) = names("--untracked-files=all", UNTRACKED_TIME).or_else(|| names("--untracked-files=normal", DEADLINE)) else {
            repo.untracked_more = true;
            return;
        };
        let listed: std::collections::HashSet<String> = repo.uncommitted.files.iter().map(|f| f.path.clone()).collect();
        let mut added = Added::new(self.dir);
        for name in found {
            let by_name = name.ends_with('/') || name.contains('\u{FFFD}') || listed.contains(&name);
            if !by_name && repo.uncommitted.files.len() < MAX_FILES {
                repo.uncommitted.files.push(added.file(name));
            } else if repo.untracked.len() < MAX_FILES {
                repo.untracked.push(name);
            } else {
                repo.untracked_more = true;
            }
        }
    }

    /// A tracked file the net diff from `head` leaves out: its staged diff,
    /// then its work tree's, each read alone. A file `git status` lists is
    /// never dropped. When git refuses either diff, the row says the diff
    /// is not available and its staged and unstaged marks are git status's
    /// own. When both diffs are read, the marks come from them, and a file
    /// with neither (put back while the pane read) says so.
    fn undone(&self, head: &str, path: &str, xy: &str) -> Result<File, String> {
        let (x, y) = (xy.as_bytes()[0], xy.as_bytes()[1]);
        let mut file = File { path: path.to_string(), status: (if x == b' ' { y } else { x } as char).to_string(), ..File::default() };
        let spec = format!(":(literal){path}");
        let mut parts = [String::new(), String::new()];
        let mut cut = [false, false];
        for (i, from) in [&["--cached", head][..], &[][..]].into_iter().enumerate() {
            let args: Vec<String> = ["diff", "--patch"].iter().chain(DIFF.iter()).chain(from.iter()).map(|a| a.to_string()).chain(["--".to_string(), spec.clone()]).collect();
            let Some(out) = self.run(&args.iter().map(String::as_str).collect::<Vec<_>>(), FILE_DIFF)? else {
                (file.staged, file.unstaged) = (x != b' ', y != b' ');
                file.diff_note = Some(NOT_AVAILABLE.into());
                return Ok(file);
            };
            cut[i] = out.truncated;
            parts[i] = String::from_utf8_lossy(&out.stdout).into_owned();
        }
        file.staged = cut[0] || !parts[0].is_empty();
        file.unstaged = cut[1] || !parts[1].is_empty();
        if !file.staged && !file.unstaged {
            file.diff_note = Some(CHANGED_DURING.into());
            return Ok(file);
        }
        file.undone = file.staged && file.unstaged;
        let text = parts.concat();
        if cut[0] || cut[1] || text.len() > FILE_DIFF {
            file.diff_note = Some(TOO_LARGE.into());
        } else if text.lines().any(|l| l.starts_with("Binary files ")) {
            file.binary = true;
            file.diff_note = Some("binary".into());
        } else {
            let (added, removed) = line_counts(&text);
            (file.added, file.removed) = (Some(added), Some(removed));
            let (shown, hidden) = hide(&text);
            file.diff = Some(shown);
            file.hidden = hidden;
        }
        Ok(file)
    }

    /// The files between `range` (one commit: to the work tree) with counts and diffs
    fn side(&self, range: &[&str], worktree: bool) -> Result<Side, String> {
        let mut side = Side::default();
        let with = |head: &[&str]| -> Vec<String> { head.iter().chain(DIFF.iter()).chain(range.iter()).map(|a| a.to_string()).chain(std::iter::once("--".to_string())).collect() };
        let names = with(&["diff", "--name-status", "-z"]);
        let Some(status) = self.run(&names.iter().map(String::as_str).collect::<Vec<_>>(), LIST_LIMIT)? else {
            side.note = Some("Git could not compare these.".into());
            return Ok(side);
        };
        let counts = with(&["diff", "--numstat", "-z"]);
        let numstat = self.run(&counts.iter().map(String::as_str).collect::<Vec<_>>(), LIST_LIMIT)?;
        // --name-status -z: letter, then the path
        let text = String::from_utf8_lossy(&status.stdout);
        let mut parts = text.split('\0');
        while let (Some(letter), Some(path)) = (parts.next(), parts.next()) {
            if letter.is_empty() {
                break;
            }
            side.files.push(File { path: path.to_string(), status: letter.chars().next().unwrap_or('M').to_string(), unstaged: worktree, ..File::default() });
        }
        side.more = status.truncated;
        if side.files.len() > MAX_FILES {
            side.files.truncate(MAX_FILES);
            side.more = true;
        }
        // --numstat -z: added TAB removed TAB path, "-" for a binary file
        if let Some(numstat) = numstat {
            for rec in String::from_utf8_lossy(&numstat.stdout).split('\0') {
                let mut f = rec.splitn(3, '\t');
                let (Some(a), Some(r), Some(path)) = (f.next(), f.next(), f.next()) else { continue };
                if let Some(file) = side.files.iter_mut().find(|file| file.path == path) {
                    file.binary = a == "-";
                    file.added = a.parse().ok();
                    file.removed = r.parse().ok();
                }
            }
        }
        let patch_args = with(&["diff", "--patch"]);
        let patch = self.run(&patch_args.iter().map(String::as_str).collect::<Vec<_>>(), PATCH_LIMIT)?;
        match patch {
            Some(patch) => attach(&mut side.files, &String::from_utf8_lossy(&patch.stdout), patch.truncated),
            None => side.files.iter_mut().for_each(|f| f.diff_note = Some(NOT_LOADED.into())),
        }
        // All files together passed the limit: each file that was left out
        // on its own, up to `ONE_BY_ONE` of them, so one large file does not
        // hide the small ones beside it. The path is git's own, taken literally.
        let left: Vec<usize> = side.files.iter().enumerate().filter(|(_, f)| f.diff_note.as_deref() == Some(NOT_LOADED)).map(|(i, _)| i).take(ONE_BY_ONE).collect();
        for i in left {
            let spec = format!(":(literal){}", side.files[i].path);
            let args: Vec<String> = ["diff", "--patch"].iter().chain(DIFF.iter()).chain(range.iter()).map(|a| a.to_string()).chain(["--".to_string(), spec]).collect();
            let one = self.run(&args.iter().map(String::as_str).collect::<Vec<_>>(), FILE_DIFF)?;
            let file = &mut side.files[i];
            match one {
                Some(out) if out.truncated => file.diff_note = Some(TOO_LARGE.into()),
                Some(out) => {
                    file.diff_note = None;
                    attach(std::slice::from_mut(file), &String::from_utf8_lossy(&out.stdout), false);
                }
                None => {}
            }
        }
        Ok(side)
    }
}

/// Reads untracked files as all-added diffs. Git named them, but an agent
/// can put anything at such a path before it is opened, so the path is not
/// trusted: `open_confined` takes no link in any folder of it nor at its
/// end, never waits on a named pipe, and checks the opened file itself.
struct Added {
    root: PathBuf,
    /// Bytes that may still be read and sent, of all these files together
    left: usize,
    until: Instant,
}

impl Added {
    fn new(dir: &Path) -> Self {
        // `open_confined` compares real paths on Windows, where git's may be
        // a short one. Elsewhere it walks git's path, real already, and a
        // folder swapped for a link since then must not be resolved here.
        let root = if cfg!(windows) { dunce::canonicalize(dir).unwrap_or_else(|_| dir.into()) } else { dir.into() };
        Added { root, left: PATCH_LIMIT, until: Instant::now() + UNTRACKED_TIME }
    }

    fn file(&mut self, path: String) -> File {
        let mut file = File { path, status: "?".into(), unstaged: true, untracked: true, ..File::default() };
        match self.read(&file.path) {
            Ok((text, executable)) => {
                let (diff, lines, hidden) = all_added(&file.path, &text, executable);
                // The marks, and the words for a hidden line, can make it longer than the file
                if diff.len() > FILE_DIFF {
                    file.diff_note = Some(TOO_LARGE.into());
                    return file;
                }
                self.left = self.left.saturating_sub(diff.len().saturating_sub(text.len()));
                (file.added, file.removed) = (Some(lines), Some(0));
                file.diff = Some(diff);
                file.hidden = hidden;
            }
            Err(why) => {
                file.binary = why == "binary";
                file.diff_note = Some(why.into());
            }
        }
        file
    }

    /// The file's text and whether it is executable; or why it is not shown.
    fn read(&mut self, path: &str) -> Result<(String, bool), &'static str> {
        if self.left == 0 || Instant::now() >= self.until {
            return Err(NOT_LOADED);
        }
        let failed = |e: std::io::Error| if e.kind() == std::io::ErrorKind::NotFound { CHANGED_DURING } else { UNREADABLE };
        // For the words, and so that no device is opened; what is opened is checked again
        let kind = std::fs::symlink_metadata(self.root.join(path)).map_err(failed)?.file_type();
        if kind.is_symlink() {
            return Err(SYMLINK);
        }
        if !kind.is_file() {
            return Err(NOT_A_FILE);
        }
        let open = crate::transcript_stats::open_confined(&self.root, Path::new(path)).map_err(failed)?;
        let meta = open.metadata().map_err(failed)?;
        let room = self.left;
        let mut bytes = Vec::new();
        let mut fill = |to: usize| -> Result<bool, &'static str> {
            use std::io::Read;
            let more = to.saturating_sub(bytes.len());
            let got = (&open).take(more as u64).read_to_end(&mut bytes).map_err(failed);
            self.left = self.left.saturating_sub(*got.as_ref().unwrap_or(&0));
            got.map(|_| bytes.contains(&0))
        };
        let size = usize::try_from(meta.len()).unwrap_or(usize::MAX);
        if fill(SNIFF.min(room))? {
            return Err("binary");
        }
        if size > FILE_DIFF {
            return Err(TOO_LARGE);
        }
        if size > room {
            return Err(NOT_LOADED);
        }
        // One byte more than may be shown, for a file that grows meanwhile
        let most = FILE_DIFF.min(room);
        if fill(most + 1)? {
            return Err("binary");
        }
        if bytes.len() > most {
            return Err(if most == FILE_DIFF { TOO_LARGE } else { NOT_LOADED });
        }
        #[cfg(unix)]
        let executable = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o100 != 0;
        #[cfg(not(unix))]
        let executable = false;
        Ok((String::from_utf8_lossy(&bytes).into_owned(), executable))
    }
}

/// `text` as git shows a new file, credentials hidden (`hide`), with its
/// lines and the hidden ones counted. The whole file is one hunk, so a key
/// block is seen from its BEGIN to its END.
fn all_added(path: &str, text: &str, executable: bool) -> (String, u64, usize) {
    // A name with a newline must not end its header line, and the escape in
    // its place must not keep `hide` from seeing a token after it: the name
    // is judged here, unescaped
    let quoted = |side: &str| match path {
        p if crate::secret_shape::looks_secret(p) => format!("{side}/{NAME_HIDDEN}"),
        p if p.contains(|c: char| c.is_control() || matches!(c, '"' | '\\')) => format!("\"{side}/{}\"", p.escape_debug()),
        p => format!("{side}/{p}"),
    };
    let mut diff = format!("diff --git {} {}\nnew file mode {}\n", quoted("a"), quoted("b"), if executable { "100755" } else { "100644" });
    let lines = text.split_inclusive('\n').count() as u64;
    if lines == 0 {
        return (diff, 0, 0);
    }
    let range = if lines == 1 { "+1".to_string() } else { format!("+1,{lines}") };
    let mut hunk = format!("@@ -0,0 {range} @@\n");
    for l in text.split_inclusive('\n') {
        hunk.push('+');
        hunk.push_str(l);
    }
    if !text.ends_with('\n') {
        hunk.push_str("\n\\ No newline at end of file\n");
    }
    let (shown, hidden) = hide(&hunk);
    diff.push_str(&format!("--- /dev/null\n+++ {}\n{shown}", quoted("b")));
    (diff, lines, hidden)
}

/// Files whose diffs are read one by one after the diff of all passed its limit
const ONE_BY_ONE: usize = 100;

fn line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim_end_matches(['\n', '\r']).to_string()
}

/// Added and removed lines of a patch, counted in its hunks only
fn line_counts(patch: &str) -> (u64, u64) {
    let (mut added, mut removed, mut in_hunk) = (0, 0, false);
    for l in patch.lines() {
        if l.starts_with("diff --git ") {
            in_hunk = false;
        } else if l.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk && l.starts_with('+') {
            added += 1;
        } else if in_hunk && l.starts_with('-') {
            removed += 1;
        }
    }
    (added, removed)
}

/// Splits a patch at its file headers and gives each file its part, in the
/// order git lists them; a header that names another path ends the pairing.
fn attach(files: &mut [File], patch: &str, truncated: bool) {
    let mut chunks: Vec<&str> = Vec::new();
    let mut start = None;
    let mut at = 0;
    for l in patch.split_inclusive('\n') {
        if l.starts_with("diff --git ") {
            if let Some(s) = start {
                chunks.push(&patch[s..at]);
            }
            start = Some(at);
        }
        at += l.len();
    }
    // The last part is whole only when nothing was cut
    let last = start.map(|s| &patch[s..]);
    let mut paired = true;
    for (i, file) in files.iter_mut().enumerate() {
        let chunk = chunks.get(i).copied().or(if i == chunks.len() && !truncated { last } else { None });
        if file.binary {
            file.diff_note = Some("binary".into());
            continue;
        }
        let Some(chunk) = chunk.filter(|_| paired) else {
            file.diff_note = Some(if paired { NOT_LOADED } else { UNMATCHED }.into());
            continue;
        };
        let header = chunk.lines().next().unwrap_or("");
        if header != format!("diff --git a/{0} b/{0}", file.path) && !header.starts_with("diff --git \"") {
            paired = false;
            file.diff_note = Some(UNMATCHED.into());
            continue;
        }
        if chunk.len() > FILE_DIFF {
            file.diff_note = Some(TOO_LARGE.into());
            continue;
        }
        let (text, hidden) = hide(chunk);
        file.diff = Some(text);
        file.hidden = hidden;
    }
}

/// One file's diff with every line of a credential's shape replaced, and
/// what may be a private key hidden. A hunk can hold any part of a key
/// block, so each hunk is judged alone: from a BEGIN line to its END line,
/// to the hunk's end when the END is outside it, from the hunk's start when
/// the BEGIN is; and, for the middle of a block where neither delimiter is
/// in the hunk, every line with the shape of a key's body (at least 40
/// characters of the base64 alphabet that are not all hex digits) with the
/// base64 lines next to it. This hides a long run of such text that is no
/// key as well; it is counted like any hidden line.
pub fn hide(chunk: &str) -> (String, usize) {
    let lines: Vec<&str> = chunk.split_inclusive('\n').collect();
    let body = |l: &str| l.trim_end_matches(['\n', '\r']).to_string();
    let mut hide = vec![false; lines.len()];
    let mut from = 0;
    for (i, l) in lines.iter().enumerate() {
        if l.starts_with("@@") || l.starts_with("diff --git ") {
            mark_keys(&lines, from..i, &mut hide);
            from = i + 1;
        }
    }
    mark_keys(&lines, from..lines.len(), &mut hide);
    let mut out = String::with_capacity(chunk.len());
    let mut hidden = 0;
    for (i, l) in lines.iter().enumerate() {
        let b = body(l);
        // A hunk header keeps its ranges; git puts the nearest line that
        // starts with a letter after them, which can be a key's line
        if let Some(ranges) = b.strip_prefix("@@").and_then(|r| r.find("@@").map(|k| &b[..k + 4])) {
            let context = b[ranges.len()..].trim();
            if !context.is_empty() && (key_body(context) || context.contains("PRIVATE KEY") || crate::secret_shape::looks_secret(context)) {
                out.push_str(ranges);
                out.push(' ');
                out.push_str(HIDDEN_CONTEXT);
                out.push('\n');
                hidden += 1;
            } else {
                out.push_str(l);
            }
            continue;
        }
        if hide[i] || crate::secret_shape::looks_secret(&b) {
            let mark = b.chars().next().filter(|c| matches!(c, '+' | '-' | ' ')).unwrap_or(' ');
            out.push(mark);
            out.push_str(HIDDEN);
            out.push('\n');
            hidden += 1;
        } else {
            out.push_str(l);
        }
    }
    (out, hidden)
}

/// The text of a hunk's line without its `+`, `-` or ` ` mark, and
/// without the file's own indentation (a key in a YAML block scalar)
fn content(l: &str) -> &str {
    let b = l.trim_end_matches(['\n', '\r']);
    let b = match b.as_bytes().first() {
        Some(b'+' | b'-' | b' ') => &b[1..],
        _ => b,
    };
    b.trim_matches([' ', '\t'])
}

fn base64ish(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'='))
}

/// A line that may be part of a key's body
fn key_body(s: &str) -> bool {
    s.len() >= 40 && base64ish(s) && !s.bytes().all(|c| c.is_ascii_hexdigit())
}

fn mark_keys(lines: &[&str], hunk: std::ops::Range<usize>, hide: &mut [bool]) {
    let begins = |i: usize| content(lines[i]).contains("-----BEGIN") && content(lines[i]).contains("PRIVATE KEY");
    let ends = |i: usize| content(lines[i]).contains("-----END") && content(lines[i]).contains("PRIVATE KEY");
    let mut open = None;
    for i in hunk.clone() {
        if begins(i) {
            open = Some(i);
        }
        if ends(i) {
            let start = open.take().unwrap_or(hunk.start);
            hide[start..=i].iter_mut().for_each(|h| *h = true);
        }
    }
    if let Some(start) = open {
        hide[start..hunk.end].iter_mut().for_each(|h| *h = true);
    }
    // Each run of base64 lines is looked at once: hidden whole when any
    // line of it has a key body's shape
    let mut i = hunk.start;
    while i < hunk.end {
        let start = i;
        let mut keyish = false;
        while i < hunk.end && base64ish(content(lines[i])) {
            keyish |= key_body(content(lines[i]));
            i += 1;
        }
        if keyish {
            hide[start..i].iter_mut().for_each(|h| *h = true);
        }
        i = i.max(start + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git").args(args).current_dir(dir).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn write(dir: &Path, name: &str, text: &str) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// The repository's own settings for the tests. `core.autocrlf=false`
    /// keeps the bytes a test writes the bytes git stores and checks out,
    /// also under Git for Windows' system `autocrlf=true`, which the test's
    /// own git calls and the runner both read (MCR-194).
    const SETTINGS: [(&str, &str); 4] = [("user.email", "t@example.invalid"), ("user.name", "T"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")];

    fn init(dir: &Path) {
        git(dir, &["init", "-q", "-b", "main"]);
        for (k, v) in SETTINGS {
            git(dir, &["config", k, v]);
        }
    }

    /// A repository with an origin whose main has one commit, cloned.
    fn clone() -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let origin = tmp.path().join("origin");
        std::fs::create_dir(&origin).unwrap();
        init(&origin);
        write(&origin, "a.txt", "one\ntwo\nthree\n");
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "-qm", "first"]);
        // Set before the checkout, so it writes the stored bytes
        git(tmp.path(), &["clone", "-q", "-c", "core.autocrlf=false", "origin", "work"]);
        let work = tmp.path().join("work");
        for (k, v) in SETTINGS {
            git(&work, &["config", k, v]);
        }
        (tmp, work)
    }

    fn repo(dir: &Path) -> Repo {
        read(&SharedGit::started(), dir).unwrap().repo.expect("a work tree")
    }

    #[test]
    fn a_folder_outside_git_is_said_so() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "new.txt", "not shown: no git here\n");
        let c = read(&SharedGit::started(), tmp.path()).unwrap();
        assert!(c.repo.is_none());
        assert!(c.note.unwrap().contains("not in a git work tree"));
    }

    #[test]
    fn a_clean_tree_has_its_branch_head_and_base_and_nothing_else() {
        let (_tmp, work) = clone();
        let r = repo(&work);
        assert_eq!(r.branch.as_deref(), Some("main"));
        assert_eq!(r.head.as_ref().map(String::len), Some(40));
        let base = r.base.unwrap();
        assert_eq!((base.name.as_str(), base.ahead, base.behind), ("origin/main", 0, 0));
        assert!(r.commits.is_empty() && r.committed.files.is_empty() && r.uncommitted.files.is_empty() && r.untracked.is_empty());
        let up = r.upstream.unwrap();
        assert_eq!((up.name.as_str(), up.ahead, up.behind), ("origin/main", 0, 0));
    }

    #[test]
    fn a_dirty_tree_shows_staged_unstaged_and_untracked_with_counts_and_diffs() {
        let (_tmp, work) = clone();
        write(&work, "a.txt", "one\nTWO\nthree\nfour\n");
        write(&work, "b.txt", "new\n");
        git(&work, &["add", "b.txt"]);
        write(&work, "c/untracked.txt", "x\n");
        let r = repo(&work);
        let files: Vec<_> = r.uncommitted.files.iter().map(|f| (f.path.as_str(), f.status.as_str(), f.staged, f.unstaged, f.added, f.removed)).collect();
        assert_eq!(files, vec![("a.txt", "M", false, true, Some(2), Some(1)), ("b.txt", "A", true, false, Some(1), Some(0)), ("c/untracked.txt", "?", false, true, Some(1), Some(0))]);
        let diff = r.uncommitted.files[0].diff.as_deref().unwrap();
        assert!(diff.starts_with("diff --git a/a.txt b/a.txt") && diff.contains("-two\n+TWO\n") && diff.contains("+four\n"), "{diff}");
        assert!(r.uncommitted.files[1].diff.as_deref().unwrap().contains("+new"));
        assert!(r.untracked.is_empty() && !r.untracked_more);
        assert!(r.committed.files.is_empty());
    }

    #[test]
    fn a_codex_session_in_a_subfolder_reads_the_whole_work_tree() {
        let (_tmp, work) = clone();
        write(&work, "deep/er/x.txt", "x\n");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "deep"]);
        write(&work, "a.txt", "changed\n");
        let r = repo(&work.join("deep/er"));
        assert_eq!(dunce::canonicalize(&r.root).unwrap(), dunce::canonicalize(&work).unwrap());
        assert_eq!(r.uncommitted.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["a.txt"]);
        assert_eq!(r.committed.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["deep/er/x.txt"]);
    }

    fn real(p: &Path) -> String {
        dunce::canonicalize(p).unwrap().display().to_string()
    }

    /// A clone with a linked work tree inside it (as `.claude/tracks/*/wt/*`)
    /// on branch `feature`, one commit ahead
    fn with_linked() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let (tmp, work) = clone();
        let linked = work.join(".claude/tracks/t/wt/feature");
        git(&work, &["worktree", "add", "-q", "-b", "feature", linked.to_str().unwrap()]);
        write(&linked, "sub/f.txt", "feature\n");
        git(&linked, &["add", "."]);
        git(&linked, &["commit", "-qm", "feature"]);
        (tmp, work, linked)
    }

    /// What the picker offers for a session in `dir`, with no hint
    fn offered(dir: &Path) -> Vec<Tree> {
        place(&SharedGit::started(), dir, None).trees
    }

    fn admin(work: &Path) -> PathBuf {
        work.join(".git/worktrees/feature")
    }

    #[test]
    fn the_trees_of_a_repository_are_its_main_and_linked_work_trees() {
        let (_tmp, work, linked) = with_linked();
        let found = offered(&work);
        assert_eq!(found, vec![Tree { path: real(&work), branch: Some("main".into()) }, Tree { path: real(&linked), branch: Some("feature".into()) }]);
        // Asked from the linked tree, the same list
        assert_eq!(offered(&linked.join("sub")), found);
        let tmp = tempfile::tempdir().unwrap();
        assert!(offered(tmp.path()).is_empty());
    }

    #[test]
    fn a_stale_or_foreign_entry_is_not_offered() {
        let (_tmp, work, linked) = with_linked();
        std::fs::remove_dir_all(&linked).unwrap();
        assert_eq!(offered(&work), vec![Tree { path: real(&work), branch: Some("main".into()) }]);
        // An entry whose tree does not point back at it
        let other = tempfile::tempdir().unwrap();
        write(other.path(), ".git", "gitdir: /nowhere\n");
        write(&admin(&work), "gitdir", &format!("{}\n", other.path().join(".git").display()));
        assert_eq!(offered(&work).len(), 1);
    }

    #[test]
    fn a_dot_git_file_naming_the_repository_from_elsewhere_is_no_work_tree() {
        let (tmp, work, _linked) = with_linked();
        let common = real(&work.join(".git"));
        // Outside the session folder, and inside it: git takes either as a tree of the repository
        let away = tempfile::tempdir().unwrap();
        for spoof in [away.path().join("evil"), tmp.path().join("evil"), work.join("evil")] {
            write(&spoof, ".git", &format!("gitdir: {common}\n"));
            write(&spoof, "deep/x.txt", "x\n");
            let hint = spoof.join("deep").display().to_string();
            for session in [work.as_path(), tmp.path()] {
                let got = place(&SharedGit::started(), session, Some(&hint));
                assert!(!got.followed, "{spoof:?} from {session:?}");
                assert_eq!(got.folder, session);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_admin_entry_linking_into_another_repository_is_not_listed() {
        let (_tmp, work, _linked) = with_linked();
        let (_other_tmp, other, other_linked) = with_linked();
        std::os::unix::fs::symlink(admin(&other), work.join(".git/worktrees/borrowed")).unwrap();
        let listed = offered(&work);
        assert_eq!(listed.len(), 2);
        assert!(!listed.iter().any(|t| t.path == real(&other_linked)), "{listed:?}");
        // Nor followed from this session
        assert!(!place(&SharedGit::started(), &work, Some(&other_linked.display().to_string())).followed);
        drop(other);
    }

    #[cfg(unix)]
    #[test]
    fn a_named_pipe_in_place_of_a_small_file_is_refused_without_waiting() {
        let (_tmp, work, linked) = with_linked();
        let head = admin(&work).join("HEAD");
        std::fs::remove_file(&head).unwrap();
        let fifo = std::ffi::CString::new(head.display().to_string()).unwrap();
        // SAFETY: a valid C string; mkfifo only creates the node
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert!(read_small(&head).is_err());
        // The tree is still offered; its branch is not known
        assert_eq!(offered(&work), vec![Tree { path: real(&work), branch: Some("main".into()) }, Tree { path: real(&linked), branch: None }]);
    }

    #[test]
    fn a_hint_in_a_tree_past_the_cap_still_reads_that_tree() {
        let (_tmp, work, linked) = with_linked();
        // Trees that sort before `feature` fill the list
        for n in 0..MAX_TREES {
            let at = work.join(format!(".claude/tracks/t/wt/a{n:02}"));
            git(&work, &["worktree", "add", "-q", "--detach", at.to_str().unwrap()]);
        }
        let listed = offered(&work);
        assert_eq!(listed.len(), MAX_TREES);
        assert!(!listed.iter().any(|t| t.path == real(&linked)));
        let got = place(&SharedGit::started(), &work, Some(&linked.join("sub").display().to_string()));
        assert!(got.followed);
        assert_eq!(got.folder.display().to_string(), real(&linked));
        assert_eq!(got.trees.last(), Some(&Tree { path: real(&linked), branch: Some("feature".into()) }));
    }

    #[test]
    fn a_tree_whose_registration_is_broken_is_not_followed() {
        let (_tmp, work, linked) = with_linked();
        write(&admin(&work), "gitdir", "/nowhere/.git\n");
        assert_eq!(offered(&work).len(), 1);
        let got = place(&SharedGit::started(), &work, Some(&linked.join("sub").display().to_string()));
        assert!(!got.followed);
        assert_eq!(got.folder, work);
    }

    #[test]
    fn linked_trees_named_by_relative_paths_are_offered() {
        let (_tmp, work, linked) = with_linked();
        // As `worktree.useRelativePaths` writes them
        write(&admin(&work), "gitdir", "../../../.claude/tracks/t/wt/feature/.git\n");
        write(&linked, ".git", "gitdir: ../../../../../.git/worktrees/feature\n");
        assert_eq!(repo(&linked).branch.as_deref(), Some("feature"));
        assert_eq!(offered(&work).iter().map(|t| t.branch.clone()).collect::<Vec<_>>(), vec![Some("main".into()), Some("feature".into())]);
    }

    #[test]
    fn a_hint_in_a_repository_nested_in_the_session_folder_reads_that_repository() {
        let (_tmp, work, _linked) = with_linked();
        let nested = work.join("vendor/x");
        std::fs::create_dir_all(&nested).unwrap();
        init(&nested);
        let got = place(&SharedGit::started(), &work, Some(&nested.display().to_string()));
        assert!(got.followed);
        assert_eq!(got.folder.display().to_string(), real(&nested));
        assert_eq!(got.trees, vec![Tree { path: real(&nested), branch: Some("main".into()) }]);
    }

    #[test]
    fn a_hint_inside_a_linked_tree_reads_that_tree() {
        let (_tmp, work, linked) = with_linked();
        let hint = linked.join("sub").display().to_string();
        let got = place(&SharedGit::started(), &work, Some(&hint));
        assert!(got.followed);
        assert_eq!(got.folder.display().to_string(), real(&linked));
        assert_eq!(got.trees.len(), 2);
        let r = repo(&got.folder);
        assert_eq!(r.branch.as_deref(), Some("feature"));
        assert_eq!(r.commits.len(), 1);
        // The main tree, as the picker names it
        let main = place(&SharedGit::started(), &work, Some(&real(&work)));
        assert!(main.followed);
        assert_eq!(main.folder.display().to_string(), real(&work));
    }

    #[test]
    fn a_hint_outside_the_repository_and_the_session_folder_is_ignored() {
        let (_tmp, work, _linked) = with_linked();
        let other = tempfile::tempdir().unwrap();
        init(other.path());
        let hints = [Some(other.path().display().to_string()), Some("relative/path".into()), Some(work.join("gone").display().to_string()), Some(String::new()), None];
        for hint in hints {
            let got = place(&SharedGit::started(), &work, hint.as_deref());
            assert!(!got.followed, "{hint:?}");
            assert_eq!(got.folder, work, "{hint:?}");
            assert_eq!(got.trees.len(), 2, "{hint:?}");
        }
    }

    #[test]
    fn a_hint_in_a_repository_below_a_session_folder_outside_git_reads_it() {
        let (tmp, work, linked) = with_linked();
        // A linked tree outside the session folder is not offered: the hint could not take it
        let away = tempfile::tempdir().unwrap();
        let outside = away.path().join("outside");
        git(&work, &["worktree", "add", "-q", "-b", "outside", outside.to_str().unwrap()]);
        assert_eq!(offered(&work).len(), 3);
        let hint = linked.join("sub").display().to_string();
        let got = place(&SharedGit::started(), tmp.path(), Some(&hint));
        assert!(got.followed);
        assert_eq!(got.folder.display().to_string(), real(&linked));
        assert_eq!(got.trees.iter().map(|t| t.path.clone()).collect::<Vec<_>>(), vec![real(&work), real(&linked)]);
        let refused = place(&SharedGit::started(), tmp.path(), Some(&outside.display().to_string()));
        assert!(!refused.followed && refused.trees.is_empty());
        assert_eq!(refused.folder, tmp.path());
    }

    #[test]
    fn finding_the_trees_calls_only_subcommands_the_runner_confines() {
        struct Seen(std::cell::RefCell<Vec<String>>);
        impl Git for Seen {
            fn run(&self, dir: &Path, args: &[String], limit: usize) -> Result<Option<Out>, String> {
                self.0.borrow_mut().push(args[0].clone());
                SharedGit::started().run(dir, args, limit)
            }
        }
        let (_tmp, work, linked) = with_linked();
        let seen = Seen(Default::default());
        assert!(place(&seen, &work, Some(&linked.display().to_string())).followed);
        let used: std::collections::BTreeSet<String> = seen.0.into_inner().into_iter().collect();
        assert_eq!(used, ["rev-parse"].into_iter().map(String::from).collect());
    }

    #[test]
    fn ahead_and_behind_count_against_origin_head_and_list_the_commits_ahead() {
        let (tmp, work) = clone();
        let origin = tmp.path().join("origin");
        write(&origin, "o.txt", "upstream\n");
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "-qm", "on main"]);
        git(&work, &["fetch", "-q"]);
        git(&work, &["checkout", "-qb", "feature"]);
        for (i, name) in ["f1.txt", "f2.txt"].iter().enumerate() {
            write(&work, name, &format!("{i}\n"));
            git(&work, &["add", "."]);
            git(&work, &["commit", "-qm", &format!("feature {i}")]);
        }
        let r = repo(&work);
        assert_eq!(r.branch.as_deref(), Some("feature"));
        let base = r.base.unwrap();
        assert_eq!((base.name.as_str(), base.ahead, base.behind), ("origin/main", 2, 1));
        assert_eq!(r.commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), vec!["feature 1", "feature 0"]);
        assert!(!r.commits_more);
        // From the merge base: o.txt came in on main and is not this branch's change
        assert_eq!(r.committed.files.iter().map(|f| (f.path.as_str(), f.status.as_str())).collect::<Vec<_>>(), vec![("f1.txt", "A"), ("f2.txt", "A")]);
        assert!(r.upstream.is_none());
    }

    #[test]
    fn the_base_is_origin_head_where_it_names_another_branch() {
        let (tmp, work) = clone();
        let origin = tmp.path().join("origin");
        git(&origin, &["branch", "trunk"]);
        git(&work, &["fetch", "-q"]);
        git(&work, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk"]);
        assert_eq!(repo(&work).base.unwrap().name, "origin/trunk");
        // Without origin/HEAD, origin/main
        git(&work, &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"]);
        assert_eq!(repo(&work).base.unwrap().name, "origin/main");
    }

    #[test]
    fn a_repository_without_origin_has_no_base_and_still_shows_uncommitted_work() {
        let tmp = tempfile::tempdir().unwrap();
        init(tmp.path());
        let r = repo(tmp.path());
        assert!(r.head.is_none() && r.base.is_none());
        write(tmp.path(), "n.txt", "n\n");
        git(tmp.path(), &["add", "."]);
        let r = repo(tmp.path());
        assert_eq!(r.uncommitted.files.iter().map(|f| (f.path.as_str(), f.staged)).collect::<Vec<_>>(), vec![("n.txt", true)]);
        git(tmp.path(), &["commit", "-qm", "n"]);
        let r = repo(tmp.path());
        assert!(r.head.is_some() && r.base.is_none() && r.base_note.unwrap().contains("origin/main"));
    }

    #[test]
    fn a_large_diff_is_not_shown_and_the_files_beside_it_are() {
        let (_tmp, work) = clone();
        write(&work, "a.txt", "small change\n");
        let big: String = (0..80_000).map(|i| format!("line {i} of a long generated file\n")).collect();
        // Larger than the diff of all files may be: the others are read one by one
        assert!(big.len() > PATCH_LIMIT);
        write(&work, "big.txt", &big);
        write(&work, "z.txt", "after\n");
        git(&work, &["add", "big.txt", "z.txt"]);
        let r = repo(&work);
        let by = |p: &str| r.uncommitted.files.iter().find(|f| f.path == p).unwrap();
        assert!(by("a.txt").diff.is_some());
        assert_eq!((by("big.txt").diff.as_deref(), by("big.txt").diff_note.as_deref(), by("big.txt").added), (None, Some(TOO_LARGE), Some(80_000)));
        assert!(by("z.txt").diff.as_deref().unwrap().contains("+after"));
    }

    #[test]
    fn a_patch_cut_at_its_limit_loads_the_files_before_the_cut_only() {
        let mut files: Vec<File> = ["a", "b", "c"].iter().map(|p| File { path: p.to_string(), ..File::default() }).collect();
        let patch = "diff --git a/a b/a\n+1\ndiff --git a/b b/b\n+2\ndiff --git a/c b/c\n+3 cut he";
        attach(&mut files, patch, true);
        assert_eq!(files.iter().map(|f| (f.diff.is_some(), f.diff_note.as_deref())).collect::<Vec<_>>(), vec![(true, None), (true, None), (false, Some(NOT_LOADED))]);
        // A header that names another path ends the pairing rather than showing a file the wrong diff
        let mut files: Vec<File> = ["a", "b"].iter().map(|p| File { path: p.to_string(), ..File::default() }).collect();
        attach(&mut files, "diff --git a/x b/x\n+1\ndiff --git a/b b/b\n+2\n", false);
        assert_eq!(files.iter().map(|f| f.diff_note.as_deref()).collect::<Vec<_>>(), vec![Some(UNMATCHED), Some(UNMATCHED)]);
    }

    #[test]
    fn a_path_git_quotes_in_its_diff_header_still_gets_its_diff() {
        let (_tmp, work) = clone();
        write(&work, "naïve note.txt", "one\n");
        write(&work, "plain.txt", "two\n");
        git(&work, &["add", "."]);
        let r = repo(&work);
        let by = |p: &str| r.uncommitted.files.iter().find(|f| f.path == p).unwrap();
        assert!(by("naïve note.txt").diff.as_deref().unwrap().contains("+one"));
        assert!(by("plain.txt").diff.as_deref().unwrap().contains("+two"));
    }

    #[test]
    fn a_binary_file_has_no_diff_and_no_counts() {
        let (_tmp, work) = clone();
        std::fs::write(work.join("bin.dat"), [0u8, 159, 146, 150, 0, 1, 2]).unwrap();
        git(&work, &["add", "."]);
        let r = repo(&work);
        let f = &r.uncommitted.files[0];
        assert_eq!((f.binary, f.added, f.diff.as_deref(), f.diff_note.as_deref()), (true, None, None, Some("binary")));
    }

    /// Fake credentials, put together at run time so that no scanner takes this file for a leak.
    fn token() -> String {
        ["gh", "p_", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"].concat()
    }

    #[test]
    fn credential_lines_are_hidden_and_counted_and_the_rest_is_shown() {
        let (_tmp, work) = clone();
        let key = ["-----BEGIN OPENSSH ", "PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\nQUJDREVGR0hJSktMTU5PUFFS\n-----END OPENSSH ", "PRIVATE KEY-----\n"].concat();
        write(&work, ".env", &format!("NAME=demo\nTOKEN={}\n", token()));
        write(&work, "id_test", &key);
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", &format!("add {}", token())]);
        let r = repo(&work);
        let env = r.committed.files.iter().find(|f| f.path == ".env").unwrap();
        let diff = env.diff.as_deref().unwrap();
        assert!(diff.contains("+NAME=demo") && diff.contains(&format!("+{HIDDEN}")) && !diff.contains(&token()), "{diff}");
        assert_eq!(env.hidden, 1);
        let id = r.committed.files.iter().find(|f| f.path == "id_test").unwrap();
        assert_eq!(id.hidden, 4);
        assert!(!id.diff.as_deref().unwrap().contains("b3BlbnNz"));
        assert!(!r.commits[0].subject.contains(&token()));
        assert_eq!(r.hidden, 1 + 4 + 1);
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains(&token()) && !json.contains("QUJDREVG"));
    }

    /// The hooks are shell commands: Unix only
    #[cfg(unix)]
    #[test]
    fn a_repositorys_config_runs_no_program_while_it_is_read() {
        let (tmp, work) = clone();
        let mark = |what: &str| tmp.path().join(format!("ran-{what}"));
        let touch = |what: &str| format!("touch '{}'; cat", mark(what).display());
        let quit = |what: &str| format!("touch '{}'; false", mark(what).display());
        write(&work, ".gitattributes", "*.txt filter=evil diff=evil\n");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "attributes"]);
        git(&work, &["config", "filter.evil.clean", &touch("clean")]);
        git(&work, &["config", "filter.evil.process", &quit("process")]);
        git(&work, &["config", "filter.evil.required", "true"]);
        git(&work, &["config", "filter.other.name.clean", &touch("dotted")]);
        git(&work, &["config", "diff.evil.textconv", &touch("textconv")]);
        git(&work, &["config", "diff.external", &touch("external")]);
        git(&work, &["config", "core.fsmonitor", &quit("fsmonitor")]);
        git(&work, &["config", "core.pager", &touch("pager")]);
        write(&work, "a.txt", "one\nchanged\n");
        let r = repo(&work);
        assert_eq!(r.uncommitted.files[0].path, "a.txt");
        assert!(r.uncommitted.files[0].diff.as_deref().unwrap().contains("+changed"));
        assert!(r.committed.files.iter().any(|f| f.path == ".gitattributes"));
        for what in ["clean", "process", "dotted", "textconv", "external", "fsmonitor", "pager"] {
            assert!(!mark(what).exists(), "{what} ran");
        }
        // The same tree without the guards runs them: the test sees what it says it prevents
        let _ = Command::new("git").args(["status", "--porcelain"]).current_dir(&work).output().unwrap();
        assert!(mark("fsmonitor").exists() || mark("process").exists(), "the unguarded status ran nothing: the test proves nothing");
    }

    /// A filter driver named `a=b`, which `.gitattributes` can select, is
    /// switched off by the runner alone (it passes the override through
    /// `GIT_CONFIG_KEY_n`, which `-c` could not: git splits a `-c` at its
    /// first `=`). The pane reads the tree and the filter never runs.
    #[cfg(unix)]
    #[test]
    fn a_filter_named_with_an_equals_sign_does_not_run_while_the_pane_reads() {
        let (tmp, work) = clone();
        let mark = tmp.path().join("ran-a=b");
        write(&work, ".gitattributes", "*.txt filter=a=b\n");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "attributes"]);
        git(&work, &["config", "filter.a=b.clean", &format!("touch '{}'; cat", mark.display())]);
        git(&work, &["config", "filter.a=b.required", "true"]);
        write(&work, "a.txt", "one\nchanged\n");
        let r = repo(&work);
        assert_eq!(r.uncommitted.files[0].path, "a.txt");
        assert!(r.uncommitted.files[0].diff.as_deref().unwrap().contains("+changed"));
        assert!(!mark.exists(), "the a=b filter ran");
        // The case is real: plain git runs it
        let _ = Command::new("git").args(["diff", "--numstat", "HEAD"]).current_dir(&work).output().unwrap();
        assert!(mark.exists(), "plain git ran no a=b filter: the test proves nothing");
    }

    /// A signed commit ahead of the base, with `log.showSignature` on and a
    /// `gpg.program` in the repository's config: the pane lists the commit
    /// and runs no gpg (the runner sets `log.showSignature=false`, the
    /// pane's formats have no `%G`).
    #[cfg(unix)]
    #[test]
    fn a_signed_commit_runs_no_gpg_program_while_the_pane_reads() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let (tmp, work) = clone();
        let mark = tmp.path().join("ran-gpg");
        let probe = tmp.path().join("gpg-probe");
        std::fs::write(&probe, format!("#!/bin/sh\ntouch '{}'; exit 1\n", mark.display())).unwrap();
        std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o700)).unwrap();
        write(&work, "s.txt", "signed\n");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "signed work"]);
        // A signature header needs no key for log to hand it to gpg
        let head = Command::new("git").args(["cat-file", "commit", "HEAD"]).current_dir(&work).output().unwrap();
        let head = String::from_utf8(head.stdout).unwrap();
        let (headers, message) = head.split_once("\n\n").unwrap();
        let signed = format!("{headers}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n AAAA\n -----END PGP SIGNATURE-----\n\n{message}");
        let mut hash = Command::new("git")
            .args(["hash-object", "-t", "commit", "-w", "--stdin"])
            .current_dir(&work)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        hash.stdin.take().unwrap().write_all(signed.as_bytes()).unwrap();
        let hash = hash.wait_with_output().unwrap();
        assert!(hash.status.success());
        let sha = String::from_utf8(hash.stdout).unwrap().trim().to_string();
        git(&work, &["update-ref", "HEAD", &sha]);
        git(&work, &["config", "gpg.program", probe.to_str().unwrap()]);
        git(&work, &["config", "log.showSignature", "true"]);
        let r = repo(&work);
        assert_eq!(r.head.as_deref(), Some(sha.as_str()));
        assert_eq!(r.base.as_ref().map(|b| (b.ahead, b.behind)), Some((1, 0)));
        assert_eq!(r.commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), vec!["signed work"]);
        assert!(r.committed.files.iter().any(|f| f.path == "s.txt"));
        assert!(!mark.exists(), "gpg ran");
        // The case is real: plain git log runs it
        let _ = Command::new("git").args(["log", "-1"]).current_dir(&work).output().unwrap();
        assert!(mark.exists(), "plain git log ran no gpg: the test proves nothing");
    }

    /// Every call the pane makes uses a subcommand the runner guards
    #[test]
    fn the_pane_calls_only_subcommands_the_runner_guards() {
        struct Seen(std::cell::RefCell<Vec<String>>);
        impl Git for Seen {
            fn run(&self, dir: &Path, args: &[String], limit: usize) -> Result<Option<Out>, String> {
                self.0.borrow_mut().push(args[0].clone());
                SharedGit::started().run(dir, args, limit)
            }
        }
        let (_tmp, work) = clone();
        write(&work, "a.txt", "dirty\n");
        write(&work, "new.txt", "new\n");
        git(&work, &["checkout", "-qb", "feature"]);
        git(&work, &["add", "new.txt"]);
        git(&work, &["commit", "-qm", "feature"]);
        git(&work, &["branch", "--set-upstream-to=origin/main"]);
        let seen = Seen(Default::default());
        read(&seen, &work).unwrap().repo.expect("a work tree");
        let used: std::collections::BTreeSet<String> = seen.0.into_inner().into_iter().collect();
        let guarded = ["rev-parse", "symbolic-ref", "merge-base", "log", "status", "diff"];
        assert!(used.iter().all(|u| guarded.contains(&u.as_str())), "{used:?}");
        assert!(used.contains("log") && used.contains("diff") && used.contains("status"), "{used:?}");
    }

    #[test]
    fn reading_changes_nothing_in_the_repository() {
        let (_tmp, work) = clone();
        write(&work, "a.txt", "dirty\n");
        let index = work.join(".git/index");
        let before = std::fs::read(&index).unwrap();
        let modified = std::fs::metadata(&index).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let _ = repo(&work);
        assert_eq!(std::fs::read(&index).unwrap(), before);
        assert_eq!(std::fs::metadata(&index).unwrap().modified().unwrap(), modified);
        assert!(!work.join(".git/index.lock").exists());
    }

    /// A Git that hands each call to the shared runner, and lets a test act
    /// after a call (an agent that commits while the pane reads) or answer
    /// in its place.
    struct Hooked<F: Fn(&[String]) -> Option<Result<Option<Out>, String>>, G: Fn(&[String])> {
        instead: F,
        after: G,
    }
    impl<F: Fn(&[String]) -> Option<Result<Option<Out>, String>>, G: Fn(&[String])> Git for Hooked<F, G> {
        fn run(&self, dir: &Path, args: &[String], limit: usize) -> Result<Option<Out>, String> {
            if let Some(answer) = (self.instead)(args) {
                return answer;
            }
            let out = SharedGit::started().run(dir, args, limit);
            (self.after)(args);
            out
        }
    }

    fn sha(dir: &Path, rev: &str) -> String {
        let out = Command::new("git").args(["rev-parse", rev]).current_dir(dir).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    #[test]
    fn a_staged_change_undone_in_the_work_tree_is_still_listed() {
        let (_tmp, work) = clone();
        write(&work, "a.txt", "one\ntwo\nthree\nstaged\n");
        git(&work, &["add", "a.txt"]);
        // The work tree is the head's bytes again: the net diff is empty
        write(&work, "a.txt", "one\ntwo\nthree\n");
        let r = repo(&work);
        let files: Vec<_> = r.uncommitted.files.iter().map(|f| (f.path.as_str(), f.status.as_str(), f.staged, f.unstaged, f.undone)).collect();
        assert_eq!(files, vec![("a.txt", "M", true, true, true)]);
        let f = &r.uncommitted.files[0];
        let diff = f.diff.as_deref().unwrap();
        // The staged diff first, then the work tree's that takes it back
        let (staged, back) = (diff.find("+staged").unwrap(), diff.rfind("-staged").unwrap());
        assert!(staged < back, "{diff}");
        assert_eq!((f.added, f.removed), (Some(1), Some(1)));
        // A file the net diff lists is not listed twice
        write(&work, "a.txt", "one\nTWO\nthree\n");
        assert_eq!(repo(&work).uncommitted.files.iter().filter(|f| f.path == "a.txt").count(), 1);
    }

    #[test]
    fn a_flood_of_untracked_names_does_not_push_tracked_changes_out() {
        let (_tmp, work) = clone();
        write(&work, "a.txt", "one\ntwo\nthree\nstaged\n");
        git(&work, &["add", "a.txt"]);
        write(&work, "a.txt", "one\ntwo\nthree\n");
        write(&work, "u.txt", "u\n");
        // The untracked list passed its limit: the runner keeps none of it
        let lists = |args: &[String]| args.iter().any(|a| a == "--untracked-files=normal" || a == "--untracked-files=all");
        let flood = Hooked { instead: |args: &[String]| lists(args).then(|| Ok(Some(Out { stdout: vec![], truncated: true }))), after: |_: &[String]| {} };
        // Or git ran out of time there
        let slow = Hooked { instead: |args: &[String]| lists(args).then(|| Err("Reading the work tree took too long.".into())), after: |_: &[String]| {} };
        for r in [read(&flood, &work), read(&slow, &work)] {
            let r = r.unwrap().repo.unwrap();
            assert!(r.untracked.is_empty() && r.untracked_more);
            assert_eq!(r.uncommitted.files.iter().map(|f| (f.path.as_str(), f.undone)).collect::<Vec<_>>(), vec![("a.txt", true)]);
        }
    }

    #[test]
    fn too_many_untracked_files_to_list_fall_back_to_folder_names() {
        let (_tmp, work) = clone();
        write(&work, "a.txt", "changed\n");
        write(&work, "deep/er/x.txt", "x\n");
        write(&work, "u.txt", "u\n");
        for answer in [Ok(()), Err(())] {
            let flood = Hooked {
                instead: |args: &[String]| args.iter().any(|a| a == "--untracked-files=all").then(|| answer.map(|()| Some(Out { stdout: vec![], truncated: true })).map_err(|()| "too long".to_string())),
                after: |_: &[String]| {},
            };
            let r = read(&flood, &work).unwrap().repo.unwrap();
            assert_eq!(r.uncommitted.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["a.txt", "u.txt"]);
            assert_eq!((r.untracked, r.untracked_more), (vec!["deep/".to_string()], false));
        }
    }

    /// The row of `path`, which must be there once
    fn row<'a>(r: &'a Repo, path: &str) -> &'a File {
        let found: Vec<&File> = r.uncommitted.files.iter().filter(|f| f.path == path).collect();
        assert_eq!(found.len(), 1, "{path}: {:?}", r.uncommitted.files);
        found[0]
    }

    #[test]
    fn untracked_files_are_shown_as_git_shows_them_once_added() {
        let (_tmp, work) = clone();
        // `index` lines aside, the diff of the staged file is the reference
        let texts = [("one.txt", "one\n"), ("dir/deep/two.md", "@@ -1 +1 @@\n\n-- x\n+++ y\n"), ("no-newline.txt", "a\nb"), ("empty.txt", ""), ("crlf.txt", "a\r\nb\r\n"), ("sp ace.txt", "é\n")];
        for (name, text) in texts {
            write(&work, name, text);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            write(&work, "run.sh", "true\n");
            std::fs::set_permissions(work.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        write(&work, ".gitignore", "ignored.txt\n");
        write(&work, "ignored.txt", "ignored\n");
        let new = repo(&work);
        assert!(new.untracked.is_empty() && !new.untracked_more && new.hidden == 0, "{:?}", new.untracked);
        assert!(!new.uncommitted.files.iter().any(|f| f.path == "ignored.txt"));
        git(&work, &["add", "."]);
        let staged = repo(&work);
        assert_eq!(new.uncommitted.files.len(), staged.uncommitted.files.len());
        // Git ends a name with a space in a tab, and has an `index` line
        let plain = |f: &File| f.diff.as_deref().unwrap().split_inclusive('\n').filter(|l| !l.starts_with("index ")).map(|l| l.replace("\t\n", "\n")).collect::<String>();
        for f in &staged.uncommitted.files {
            let n = row(&new, &f.path);
            assert_eq!(plain(n), plain(f));
            assert_eq!((n.added, n.removed, n.binary), (f.added, f.removed, f.binary), "{}", f.path);
            assert_eq!((n.status.as_str(), n.staged, n.unstaged, n.untracked, f.untracked), ("?", false, true, true, false));
        }
    }

    #[test]
    fn untracked_files_are_shown_before_the_first_commit() {
        let tmp = tempfile::tempdir().unwrap();
        init(tmp.path());
        write(tmp.path(), "src/a.txt", "a\n");
        assert!(row(&repo(tmp.path()), "src/a.txt").diff.as_deref().unwrap().ends_with("@@ -0,0 +1 @@\n+a\n"));
    }

    #[test]
    fn untracked_binary_and_large_files_have_no_diff_and_do_not_hide_the_others() {
        let (_tmp, work) = clone();
        std::fs::write(work.join("b.bin"), b"text\0more").unwrap();
        // A NUL past the first look, and a binary file too large to show
        std::fs::write(work.join("late.bin"), [vec![b'x'; SNIFF + 10], vec![0]].concat()).unwrap();
        std::fs::write(work.join("large.bin"), vec![0; FILE_DIFF * 2]).unwrap();
        write(&work, "large.txt", &"line\n".repeat(FILE_DIFF / 5 + 1));
        // Within the limit itself, past it with a mark on each line
        write(&work, "lines.txt", &"\n".repeat(FILE_DIFF - 10));
        write(&work, "z.txt", "z\n");
        let r = repo(&work);
        for name in ["b.bin", "late.bin", "large.bin"] {
            let f = row(&r, name);
            assert_eq!((f.binary, f.diff.as_deref(), f.diff_note.as_deref(), f.added), (true, None, Some("binary"), None), "{name}");
        }
        for name in ["large.txt", "lines.txt"] {
            let f = row(&r, name);
            assert_eq!((f.binary, f.diff.as_deref(), f.diff_note.as_deref()), (false, None, Some(TOO_LARGE)), "{name}");
        }
        assert!(row(&r, "z.txt").diff.is_some());
    }

    #[test]
    fn untracked_files_past_the_limit_of_all_are_not_loaded() {
        let (_tmp, work) = clone();
        let text = format!("{}\n", "x".repeat(99)).repeat(2000);
        for i in 0..12 {
            write(&work, &format!("n{i:02}.txt"), &text);
        }
        write(&work, "z.txt", "z\n");
        let r = repo(&work);
        let shown = r.uncommitted.files.iter().filter(|f| f.path.starts_with('n') && f.diff.is_some()).count();
        assert_eq!(shown, PATCH_LIMIT / 202_000);
        assert!(r.uncommitted.files.iter().filter(|f| f.diff.is_none()).all(|f| f.diff_note.as_deref() == Some(NOT_LOADED)));
        // A small one after them still fits
        assert!(row(&r, "z.txt").diff.is_some());
        // Out of time: nothing more is opened
        let mut late = Added::new(&work);
        late.until = Instant::now();
        assert_eq!(late.file("z.txt".into()).diff_note.as_deref(), Some(NOT_LOADED));
        assert_eq!(late.left, PATCH_LIMIT);
    }

    #[test]
    fn untracked_files_past_the_row_limit_are_named_and_tracked_ones_keep_their_rows() {
        let (_tmp, work) = clone();
        write(&work, "a.txt", "changed\n");
        for i in 0..MAX_FILES * 2 {
            write(&work, &format!("0/{i:04}"), "n\n");
        }
        let r = repo(&work);
        assert_eq!(r.uncommitted.files.len(), MAX_FILES);
        assert_eq!(r.uncommitted.files[0].path, "a.txt");
        assert!(!r.uncommitted.more);
        assert_eq!((r.untracked.len(), r.untracked_more), (MAX_FILES, true));
        // The names go on where the rows end
        assert_eq!(r.untracked[0], format!("0/{:04}", MAX_FILES - 1));
    }

    #[test]
    fn credentials_in_untracked_files_and_their_names_are_hidden() {
        let (_tmp, work) = clone();
        let t = token();
        write(&work, "env", &format!("NAME=demo\nTOKEN={t}\n"));
        write(&work, &format!("{t}/x.txt"), "x\n");
        let mut key = vec![["-----BEGIN RSA ", "PRIVATE KEY-----"].concat()];
        key.extend(key_lines(5));
        key.push(["-----END RSA ", "PRIVATE KEY-----"].concat());
        write(&work, "id_rsa", &key.join("\n"));
        let r = repo(&work);
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains(&t), "{json}");
        assert!(key.iter().all(|l| !json.contains(&l[..20])), "{json}");
        let env = row(&r, "env");
        assert!(env.diff.as_deref().unwrap().ends_with(&format!("+NAME=demo\n+{HIDDEN}\n")));
        assert_eq!((env.hidden, env.added), (1, Some(2)));
        assert_eq!(row(&r, "id_rsa").hidden, 7);
        assert!(row(&r, NAME_HIDDEN).diff.as_deref().unwrap().ends_with("+x\n"));
        // The name once, the token, the key's lines
        assert_eq!(r.hidden, 9);
    }

    #[test]
    fn a_name_cannot_add_lines_to_its_diff_or_slip_a_token_past_the_header() {
        let t = token();
        let (diff, ..) = all_added("a\n@@ -1 +1 @@\n+b\"", "x\n", false);
        assert_eq!(diff.lines().count(), 6, "{diff}");
        let (diff, ..) = all_added(&format!("a\n{t}"), "x\n", false);
        assert!(!diff.contains(&t), "{diff}");
    }

    #[test]
    fn a_file_taken_out_of_the_index_keeps_one_row_and_its_name() {
        let (_tmp, work) = clone();
        git(&work, &["rm", "-q", "--cached", "a.txt"]);
        let r = repo(&work);
        let f = row(&r, "a.txt");
        assert_eq!((f.status.as_str(), f.untracked), ("D", false));
        assert_eq!(r.untracked, vec!["a.txt"]);
    }

    #[test]
    fn a_repository_inside_an_untracked_folder_is_only_named() {
        let (_tmp, work, _linked) = with_linked();
        write(&work, ".claude/note.txt", "n\n");
        let r = repo(&work);
        assert_eq!(r.uncommitted.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec![".claude/note.txt"]);
        assert_eq!(r.untracked, vec![".claude/tracks/t/wt/feature/"]);
    }

    #[cfg(unix)]
    #[test]
    fn an_untracked_link_is_listed_and_never_followed() {
        let (tmp, work) = clone();
        write(tmp.path(), "outside/secret.txt", "outside\n");
        std::os::unix::fs::symlink(tmp.path().join("outside/secret.txt"), work.join("file-link")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("outside"), work.join("dir-link")).unwrap();
        std::os::unix::fs::symlink("gone", work.join("broken")).unwrap();
        let r = repo(&work);
        for name in ["file-link", "dir-link", "broken"] {
            assert_eq!((row(&r, name).diff.as_deref(), row(&r, name).diff_note.as_deref()), (None, Some(SYMLINK)), "{name}");
        }
        assert_eq!(r.uncommitted.files.len(), 3);
        assert!(!serde_json::to_string(&r).unwrap().contains("secret.txt"));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_swapped_after_git_listed_it_is_not_followed_and_never_waited_on() {
        let (tmp, work) = clone();
        write(tmp.path(), "outside/f.txt", "outside\n");
        for name in ["dir/f.txt", "gone.txt", "link.txt", "pipe", "folder", "z.txt"] {
            write(&work, name, "inside\n");
        }
        // An agent acts between git's list and the pane's reads
        let racing = Hooked {
            instead: |_: &[String]| None,
            after: |args: &[String]| {
                if !args.iter().any(|a| a == "--untracked-files=all") {
                    return;
                }
                std::fs::remove_dir_all(work.join("dir")).unwrap();
                std::os::unix::fs::symlink(tmp.path().join("outside"), work.join("dir")).unwrap();
                for name in ["gone.txt", "link.txt", "pipe", "folder"] {
                    std::fs::remove_file(work.join(name)).unwrap();
                }
                std::os::unix::fs::symlink(tmp.path().join("outside/f.txt"), work.join("link.txt")).unwrap();
                let pipe = std::ffi::CString::new(work.join("pipe").to_str().unwrap()).unwrap();
                // SAFETY: a plain call on a path that lives through it
                assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
                std::fs::create_dir(work.join("folder")).unwrap();
            },
        };
        let r = read(&racing, &work).unwrap().repo.unwrap();
        let notes: Vec<_> = r.uncommitted.files.iter().map(|f| (f.path.as_str(), f.diff.is_some(), f.diff_note.as_deref())).collect();
        assert_eq!(
            notes,
            vec![
                ("dir/f.txt", false, Some(UNREADABLE)),
                ("folder", false, Some(NOT_A_FILE)),
                ("gone.txt", false, Some(CHANGED_DURING)),
                ("link.txt", false, Some(SYMLINK)),
                ("pipe", false, Some(NOT_A_FILE)),
                ("z.txt", true, None),
            ]
        );
        assert!(!serde_json::to_string(&r).unwrap().contains("+outside"));
    }

    #[cfg(unix)]
    #[test]
    fn an_untracked_file_that_cannot_be_read_says_so() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, work) = clone();
        write(&work, "locked.txt", "x\n");
        std::fs::set_permissions(work.join("locked.txt"), std::fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(row(&repo(&work), "locked.txt").diff_note.as_deref(), Some(UNREADABLE));
    }

    #[test]
    fn one_read_describes_the_head_it_resolved_first() {
        let (_tmp, work) = clone();
        git(&work, &["checkout", "-qb", "feature"]);
        write(&work, "f.txt", "f\n");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "first feature"]);
        let first = sha(&work, "HEAD");
        let committed = std::cell::Cell::new(false);
        // An agent commits right after the pane resolved the head
        let racing = Hooked {
            instead: |_: &[String]| None,
            after: |args: &[String]| {
                if !committed.get() && args.iter().any(|a| a == "HEAD^{commit}") {
                    committed.set(true);
                    write(&work, "late.txt", "late\n");
                    git(&work, &["add", "."]);
                    git(&work, &["commit", "-qm", "late feature"]);
                }
            },
        };
        let r = read(&racing, &work).unwrap().repo.unwrap();
        assert!(committed.get());
        assert_ne!(sha(&work, "HEAD"), first);
        assert_eq!(r.head.as_deref(), Some(first.as_str()));
        let base = r.base.unwrap();
        assert_eq!((base.ahead, base.behind), (1, 0));
        assert_eq!(r.commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), vec!["first feature"]);
        assert_eq!(r.committed.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["f.txt"]);
        // Against that head, the later commit's file is work not committed
        assert_eq!(r.uncommitted.files.iter().map(|f| (f.path.as_str(), f.status.as_str())).collect::<Vec<_>>(), vec![("late.txt", "A")]);
    }

    #[test]
    fn counts_and_commits_are_read_as_utf8_whatever_the_log_encoding() {
        let (_tmp, work) = clone();
        git(&work, &["checkout", "-qb", "feature"]);
        for i in 0..4 {
            write(&work, &format!("f{i}.txt"), "x\n");
            git(&work, &["add", "."]);
            git(&work, &["commit", "-qm", &format!("feature {i} é")]);
        }
        git(&work, &["config", "i18n.logOutputEncoding", "UTF-16"]);
        let r = repo(&work);
        let base = r.base.unwrap();
        assert_eq!((base.ahead, base.behind), (4, 0));
        assert_eq!(r.commits.iter().map(|c| (c.subject.as_str(), c.author.as_str())).collect::<Vec<_>>(), (0..4).rev().map(|i| (format!("feature {i} é"), "T".to_string())).collect::<Vec<_>>().iter().map(|(s, a)| (s.as_str(), a.as_str())).collect::<Vec<_>>());
    }

    #[test]
    fn a_count_git_refuses_is_an_error_and_never_even() {
        let (_tmp, work) = clone();
        let refusing = Hooked { instead: |args: &[String]| args.iter().any(|a| a == "--left-right").then_some(Ok(None)), after: |_: &[String]| {} };
        let e = read(&refusing, &work).unwrap_err();
        assert!(e.contains("could not count"), "{e}");
    }

    #[test]
    fn names_of_the_base_upstream_and_authors_are_hidden_when_they_look_like_credentials() {
        let (tmp, work) = clone();
        let origin = tmp.path().join("origin");
        let t = token();
        // A branch of that name on origin, its upstream, and a commit by an author of that name
        git(&origin, &["branch", &t]);
        git(&work, &["fetch", "-q"]);
        git(&work, &["checkout", "-qb", &t, "--track", &format!("origin/{t}")]);
        git(&work, &["symbolic-ref", "refs/remotes/origin/HEAD", &format!("refs/remotes/origin/{t}")]);
        write(&work, "f.txt", "f\n");
        git(&work, &["add", "."]);
        git(&work, &["-c", &format!("user.name={t}"), "commit", "-qm", "work"]);
        let r = repo(&work);
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains(&t), "{json}");
        assert_eq!(r.base.as_ref().map(|b| (b.ahead, b.behind)), Some((1, 0)));
        assert!(r.upstream.as_ref().unwrap().name.starts_with("(hidden"));
        assert!(r.commits[0].author.starts_with("(hidden"));
        // branch, base, upstream, author
        assert_eq!(r.hidden, 4);
    }

    /// Test-only key material: base64 lines of a key's length, made at run time
    fn key_lines(n: usize) -> Vec<String> {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        (0..n).map(|i| (0..64).map(|j| alphabet[(i * 7 + j * 13) % 64] as char).collect()).collect()
    }

    #[test]
    fn a_hunk_in_the_middle_of_a_key_block_shows_none_of_it() {
        let (_tmp, work) = clone();
        let mut lines = vec![["-----BEGIN RSA ", "PRIVATE KEY-----"].concat()];
        lines.extend(key_lines(30));
        lines.push("AAAB3==".into());
        lines.push(["-----END RSA ", "PRIVATE KEY-----"].concat());
        let text = |l: &[String]| l.iter().map(|l| format!("{l}\n")).collect::<String>();
        write(&work, "id_rsa", &text(&lines));
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "key"]);
        // One line in the middle changes: the hunk has neither delimiter
        let old = lines[15].clone();
        lines[15] = key_lines(31)[30].clone();
        write(&work, "id_rsa", &text(&lines));
        let r = repo(&work);
        let f = &r.uncommitted.files[0];
        let diff = f.diff.as_deref().unwrap();
        assert!(!diff.contains("BEGIN") && !diff.contains("END"), "the fixture's hunk holds a delimiter: {diff}");
        for l in &lines[1..31] {
            assert!(!diff.contains(&l[..20]), "a key line is shown: {diff}");
        }
        assert!(!diff.contains(&old[..20]));
        // The hunk's eight lines and the key line git names in its header
        assert_eq!(f.hidden, 9, "{diff}");
        assert!(diff.contains(&format!("@@ {HIDDEN_CONTEXT}\n")), "{diff}");
        // A hunk near the end: from its start to the END line, the short last line included
        lines[29] = key_lines(32)[31].clone();
        lines[15] = old;
        write(&work, "id_rsa", &text(&lines));
        let diff = repo(&work).uncommitted.files[0].diff.clone().unwrap();
        assert!(!diff.contains("AAAB3==") && !diff.contains(&lines[29][..20]), "{diff}");
    }

    #[test]
    fn hex_digests_and_ordinary_lines_beside_them_stay_shown() {
        let chunk = "diff --git a/x b/x\n@@ -1,2 +1,2 @@\n name\n-0123456789abcdef0123456789abcdef01234567\n+89abcdef0123456789abcdef0123456789abcdef\n";
        let (out, hidden) = hide(chunk);
        assert_eq!((out.as_str(), hidden), (chunk, 0));
        // An END line with its BEGIN before the hunk hides the hunk up to it, and nothing after
        let chunk = "diff --git a/k b/k\n@@ -3,3 +3,3 @@\n-abc\n+abd\n -----END EC PRIVATE KEY-----\n+after\n";
        let (out, hidden) = hide(chunk);
        assert_eq!(hidden, 3);
        assert!(out.ends_with("+after\n") && !out.contains("abd"), "{out}");
    }

    #[test]
    fn a_count_error_names_no_ref() {
        let (tmp, work) = clone();
        let origin = tmp.path().join("origin");
        let t = token();
        git(&origin, &["branch", &t]);
        git(&work, &["fetch", "-q"]);
        git(&work, &["checkout", "-qb", &t, "--track", &format!("origin/{t}")]);
        git(&work, &["symbolic-ref", "refs/remotes/origin/HEAD", &format!("refs/remotes/origin/{t}")]);
        // The base's count, then the upstream's, refused and then cut at its limit
        for (nth, answer) in [(0, None), (1, None), (0, Some(true)), (1, Some(true))] {
            let calls = std::cell::Cell::new(0);
            let failing = Hooked {
                instead: |args: &[String]| {
                    if !args.iter().any(|a| a == "--left-right") {
                        return None;
                    }
                    calls.set(calls.get() + 1);
                    (calls.get() - 1 == nth).then(|| Ok(answer.map(|truncated| Out { stdout: vec![], truncated })))
                },
                after: |_: &[String]| {},
            };
            let e = read(&failing, &work).unwrap_err();
            assert!(!e.contains(&t), "{e}");
            assert!(e.contains(if nth == 0 { "the base" } else { "the upstream" }), "{e}");
        }
    }

    #[test]
    fn an_indented_key_body_is_hidden_too() {
        let (_tmp, work) = clone();
        let mut lines = vec!["service:".to_string(), "  key: |".to_string()];
        lines.extend(key_lines(30).into_iter().map(|l| format!("    {l}")));
        lines.push("  name: demo".into());
        let text = |l: &[String]| l.iter().map(|l| format!("{l}\n")).collect::<String>();
        write(&work, "config.yaml", &text(&lines));
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "config"]);
        lines[16] = format!("\t{}", key_lines(31)[30]);
        write(&work, "config.yaml", &text(&lines));
        let r = repo(&work);
        let diff = r.uncommitted.files[0].diff.as_deref().unwrap();
        assert!(!diff.contains("PRIVATE KEY"), "the fixture's hunk holds a delimiter: {diff}");
        for l in &lines[2..32] {
            assert!(!diff.contains(&l.trim()[..20]), "a key line is shown: {diff}");
        }
        // The mark of each hidden line stays
        assert!(diff.contains(&format!("-{HIDDEN}")) && diff.contains(&format!("+{HIDDEN}")), "{diff}");
    }

    #[test]
    fn an_edit_put_back_while_the_pane_reads_is_no_staged_change() {
        let (_tmp, work) = clone();
        write(&work, "a.txt", "one\ntwo\nthree\nedited\n");
        // Status sees the edit; then the editor puts the file back, nothing staged at any time
        let reverting = Hooked {
            instead: |_: &[String]| None,
            after: |args: &[String]| {
                if args.iter().any(|a| a == "--untracked-files=no") {
                    write(&work, "a.txt", "one\ntwo\nthree\n");
                }
            },
        };
        let r = read(&reverting, &work).unwrap().repo.unwrap();
        // Kept, as git status listed it, with no claim that anything is staged
        let files: Vec<_> = r.uncommitted.files.iter().map(|f| (f.path.as_str(), f.staged, f.unstaged, f.undone, f.diff.is_some(), f.diff_note.as_deref())).collect();
        assert_eq!(files, vec![("a.txt", false, false, false, false, Some(CHANGED_DURING))]);
    }

    #[test]
    fn a_status_listed_file_whose_diffs_git_refuses_is_kept_and_says_so() {
        let (_tmp, work) = clone();
        write(&work, "a.txt", "one\ntwo\nthree\nstaged\n");
        git(&work, &["add", "a.txt"]);
        write(&work, "a.txt", "one\ntwo\nthree\n");
        // Git refuses both diffs of that one path (a broken diff driver does this)
        let refusing = Hooked { instead: |args: &[String]| args.iter().any(|a| a == ":(literal)a.txt").then_some(Ok(None)), after: |_: &[String]| {} };
        let r = read(&refusing, &work).unwrap().repo.unwrap();
        let files: Vec<_> = r.uncommitted.files.iter().map(|f| (f.path.as_str(), f.status.as_str(), f.staged, f.unstaged, f.undone, f.diff.is_some(), f.diff_note.as_deref())).collect();
        // Staged and changed as git status said; no diff, and why
        assert_eq!(files, vec![("a.txt", "M", true, true, false, false, Some(NOT_AVAILABLE))]);
        // One refused is enough: nothing is guessed from the other
        let calls = std::cell::Cell::new(0);
        let second = Hooked {
            instead: |args: &[String]| {
                if !args.iter().any(|a| a == ":(literal)a.txt") {
                    return None;
                }
                calls.set(calls.get() + 1);
                (calls.get() == 2).then_some(Ok(None))
            },
            after: |_: &[String]| {},
        };
        let r = read(&second, &work).unwrap().repo.unwrap();
        assert_eq!(r.uncommitted.files.iter().map(|f| (f.staged, f.unstaged, f.diff_note.as_deref())).collect::<Vec<_>>(), vec![(true, true, Some(NOT_AVAILABLE))]);
    }

    #[test]
    fn an_upstream_whose_short_name_a_branch_shares_is_named_unambiguously() {
        let (_tmp, work) = clone();
        git(&work, &["checkout", "-qb", "feature"]);
        write(&work, "f.txt", "f\n");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "feature"]);
        git(&work, &["branch", "--set-upstream-to=origin/main"]);
        // A local branch called origin/main, at another commit
        git(&work, &["branch", "origin/main", "HEAD"]);
        let up = repo(&work).upstream.unwrap();
        assert_eq!((up.name.as_str(), up.ahead, up.behind), ("remotes/origin/main", 1, 0));
    }

    #[test]
    fn the_upstream_count_is_of_the_ref_it_names() {
        let (_tmp, work) = clone();
        git(&work, &["checkout", "-qb", "feature"]);
        write(&work, "f.txt", "f\n");
        git(&work, &["add", "."]);
        git(&work, &["commit", "-qm", "feature"]);
        // origin/captured is the head itself; origin/main is one behind it
        git(&work, &["update-ref", "refs/remotes/origin/captured", "HEAD"]);
        git(&work, &["branch", "--set-upstream-to=origin/captured"]);
        let switched = std::cell::Cell::new(false);
        // The tracking setting changes right after the upstream was asked
        let racing = Hooked {
            instead: |_: &[String]| None,
            after: |args: &[String]| {
                if !switched.get() && args.iter().any(|a| a == "@{upstream}") {
                    switched.set(true);
                    git(&work, &["branch", "--set-upstream-to=origin/main"]);
                }
            },
        };
        let r = read(&racing, &work).unwrap().repo.unwrap();
        assert!(switched.get());
        let up = r.upstream.unwrap();
        assert_eq!((up.name.as_str(), up.ahead, up.behind), ("origin/captured", 0, 0));
    }
}
