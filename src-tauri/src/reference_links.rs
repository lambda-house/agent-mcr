//! Reference links (MCR-455): the short forms agents write for a ticket, a
//! pull or merge request, an issue and a commit (`MCR-417`, `#88`, `!42`,
//! `be6884b`), and the addresses they open in the person's browser.
//!
//! - **The file.** `reference-links.json` in the config dir, written only by
//!   the app through the service's `reference_links` op: the person's Jira
//!   sites with their project keys and the repositories of each folder.
//!   The longest matching folder supplies the whole set of projects.
//! - **What a form opens** is built here from the setting and from digits, a
//!   configured key or hex only: the host and the path are always the
//!   setting's, never an agent's text. The page has the same resolver for
//!   terminal output (`utils/terminalLinks.ts`), and both run the table in
//!   `reference_cases.json`.
//! - **No request.** Nothing here contacts a site, and no field holds a key:
//!   a click opens the browser (MCR-24).
//! - **No wall.** The file is the person's, like `features.json`: any program
//!   of theirs can write it. What it can do is bounded by what a terminal
//!   already does for an address an agent prints.

use crate::inference::Unreadable;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

pub(crate) const FILE: &str = "reference-links.json";
/// The most the file may hold: far more than the lists below need
const MAX_FILE: u64 = 256 * 1024;
const MAX_SITES: usize = 16;
const MAX_PROJECTS: usize = 64;
const MAX_REPOS: usize = 64;
const MAX_URL: usize = 512;
const MAX_FOLDER: usize = 1024;
/// A ticket, request or issue number: up to this many digits, no leading zero
const MAX_DIGITS: usize = 7;
/// A path part of a reference (`owner/repo#N`) and the parts of its path, at
/// most: the page's pattern holds the same bounds, without which it tried
/// every split of a long line (review of 608c032)
const MAX_SEGMENT: usize = 100;
const MAX_PARTS: usize = 20;
/// White space between a listed project and its number, at most
const MAX_BLANKS: usize = 16;

/// Whose address shapes a repository has
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Github,
    Gitlab,
}

/// A Jira site and the projects whose keys are links to it
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Jira {
    /// `https://example.atlassian.net`, or a server's address with its path
    pub site: String,
    /// Project keys, as in `MCR-417`
    pub projects: Vec<String>,
}

/// One project of a folder: a folder has one row for each
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Repo {
    /// An absolute folder: it and everything below it
    pub folder: String,
    pub kind: Kind,
    /// The project's page: `https://github.com/owner/repo`
    pub url: String,
    /// A second name for it, beside the last part of its address
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// Bare numbers and hashes open this one: at most one in a folder
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_default: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub jira: Vec<Jira>,
    #[serde(default)]
    pub repos: Vec<Repo>,
}

/// What holds in one folder: every Jira site, and the folder's projects.
/// `repo`: the only one or the default, which bare numbers and hashes open
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules<'a> {
    pub jira: &'a [Jira],
    pub repo: Option<(Kind, &'a str)>,
    pub repos: Vec<&'a Repo>,
}

impl Settings {
    /// Fails closed: one entry that is not right refuses the whole setting.
    /// Says where in the setting and what fits there, never what stands there:
    /// it can be a credential, and an agent can be given the text (MCR-743)
    pub fn validate(&self) -> Result<(), String> {
        if self.jira.len() > MAX_SITES {
            return Err(format!("At most {MAX_SITES} Jira sites"));
        }
        let mut keys: Vec<&str> = Vec::new();
        for (i, j) in self.jira.iter().enumerate() {
            address(&j.site).map_err(|why| format!("jira[{i}].site: {why}"))?;
            if j.projects.is_empty() || j.projects.len() > MAX_PROJECTS {
                return Err(format!("jira[{i}].projects: 1 to {MAX_PROJECTS} project keys"));
            }
            for (k, key) in j.projects.iter().enumerate() {
                if !project_key(key) {
                    return Err(format!("jira[{i}].projects[{k}]: a project key is a capital letter, then 1 to 11 capital letters, digits or _"));
                }
                if keys.contains(&key.as_str()) {
                    return Err(format!("jira[{i}].projects[{k}]: this project key is named twice: a key opens one site"));
                }
                keys.push(key);
            }
        }
        if self.repos.len() > MAX_REPOS {
            return Err(format!("At most {MAX_REPOS} repositories"));
        }
        for (i, r) in self.repos.iter().enumerate() {
            let folder = Path::new(&r.folder);
            if r.folder.len() > MAX_FOLDER || r.folder.chars().any(char::is_control) || !folder.is_absolute() {
                return Err(format!("repos[{i}].folder: an absolute path of at most {MAX_FOLDER} characters"));
            }
            if let Some(alias) = &r.alias {
                if alias.len() > MAX_SEGMENT || !segment(alias) || crate::secret_shape::looks_secret(alias) {
                    return Err(format!("repos[{i}].alias: use a project name of up to {MAX_SEGMENT} characters"));
                }
            }
            for other in self.repos[..i].iter().filter(|o| Path::new(&o.folder) == folder) {
                if other.url.trim_end_matches('/').eq_ignore_ascii_case(r.url.trim_end_matches('/')) {
                    return Err(format!("repos[{i}].url: this repository is named twice in this folder"));
                }
                if r.is_default && other.is_default {
                    return Err(format!("repos[{i}].isDefault: only one default per folder"));
                }
            }
            project(r.kind, &r.url).map_err(|why| format!("repos[{i}].url: {why}"))?;
        }
        Ok(())
    }

    /// The rules of one folder. Asks the file system nothing: the folder is
    /// compared by its parts as they are written
    pub fn rules(&self, cwd: &Path) -> Rules<'_> {
        let repo = self.repos.iter().filter(|r| cwd.starts_with(&r.folder)).max_by_key(|r| Path::new(&r.folder).components().count());
        let repos: Vec<_> = self.repos.iter().filter(|r| repo.is_some_and(|best| Path::new(&r.folder) == Path::new(&best.folder))).collect();
        let default = if repos.len() == 1 {
            repo
        } else {
            let mut defaults = repos.iter().copied().filter(|r| r.is_default);
            defaults.next().filter(|_| defaults.next().is_none())
        };
        Rules { jira: &self.jira, repo: default.map(|r| (r.kind, r.url.as_str())), repos }
    }

    pub fn load(dir: &Path) -> Result<Self, String> {
        Self::read(dir).map_err(|e| e.to_string())
    }

    /// As `load`, with why it failed, for Settings → Links: a file that
    /// cannot be read (`Io`: its content unknown, never written over) or one
    /// that was read and is not valid (shown, and a save replaces it).
    /// Through `features::read_capped`: never through a link, never past
    /// `MAX_FILE`, never held by a FIFO. No file: nothing is set
    pub fn read(dir: &Path) -> Result<Self, Unreadable> {
        let Some(bytes) = crate::features::read_capped(&dir.join(FILE), MAX_FILE).map_err(|e| Unreadable::Io(format!("Cannot read the links setting {FILE}: {e}")))? else {
            return Ok(Self::default());
        };
        crate::secret_shape::from_slice::<Self>(&bytes)
            .and_then(|s| s.validate().map(|()| s))
            .map_err(|e| Unreadable::Invalid(format!("The links setting {FILE} is not valid ({e}): fix it, or save Settings → Links to replace it")))
    }

    /// What a file that is not valid holds, when it reads as a setting of
    /// no more than a setting's size: for Settings → Links to show and mend
    /// entry by entry (MCR-675). Nothing links by it: `read` alone says what
    /// is set
    pub fn found(dir: &Path) -> Option<Self> {
        let bytes = crate::features::read_capped(&dir.join(FILE), MAX_FILE).ok()??;
        serde_json::from_slice::<Self>(&bytes).ok().filter(|s| {
            s.jira.len() <= MAX_SITES
                && s.repos.len() <= MAX_REPOS
                && s.jira.iter().all(|j| j.site.len() <= MAX_URL && j.projects.len() <= MAX_PROJECTS && j.projects.iter().all(|key| key.len() <= MAX_URL))
                && s.repos.iter().all(|r| r.folder.len() <= MAX_FOLDER && r.url.len() <= MAX_URL && r.alias.as_ref().is_none_or(|a| a.len() <= MAX_URL))
        })
    }

    /// As `inference::Settings::save`: whole, through a private temporary
    /// file of its own made new, renamed over the file; a file that cannot be
    /// read right before the rename is never replaced. No wall between
    /// same-user programs
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let tmp = dir.join(format!(".{FILE}.{}.{nanos}.{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp).map_err(|e| e.to_string())?;
        let written = file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|e| e.to_string()).and_then(|()| match Self::read(dir) {
            Err(Unreadable::Io(e)) => Err(format!("{e}: nothing was saved over it")),
            _ => std::fs::rename(&tmp, dir.join(FILE)).map_err(|e| e.to_string()),
        });
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// The address is a project page the setting names or below it: for the
    /// cockpit's question, where `owner/repo#1` of another repository is not
    /// one of the person's (MCR-457)
    pub fn names_repo(&self, address: &str) -> bool {
        tauri::Url::parse(address).is_ok_and(|url| self.repos.iter().any(|r| below(&r.url, &url).is_some()))
    }

    /// For each Jira site the address lies at or below, its path as that site
    /// sees it: `/login` for `/jira/login` of `https://jira.example.com/jira`.
    /// Sites can overlap, and each has a say (MCR-25)
    pub fn below_jira(&self, address: &str) -> Vec<String> {
        tauri::Url::parse(address).map_or_else(|_| Vec::new(), |url| self.jira.iter().filter_map(|j| below(&j.site, &url)).collect())
    }

    /// Something is set (the feature list's "in use"). A file that cannot be
    /// read counts as in use, so the switch is not turned off under it
    pub fn present(dir: &Path) -> bool {
        Self::load(dir).map_or(true, |s| !s.jira.is_empty() || !s.repos.is_empty())
    }
}

impl Repo {
    fn path(&self) -> &str {
        let url = self.url.trim_end_matches('/');
        url.splitn(4, '/').nth(3).unwrap_or_default()
    }

    fn name(&self) -> &str {
        self.path().rsplit('/').next().unwrap_or_default()
    }
}

impl Rules<'_> {
    /// The folder's projects with this name, alias or path
    fn listed<'n>(&'n self, name: &'n str) -> impl Iterator<Item = &'n Repo> {
        let path = name.contains('/');
        let fits = path || (segment(name) && name.len() <= MAX_SEGMENT);
        self.repos.iter().copied().filter(move |r| fits && if path { r.path() == name } else { r.name() == name || r.alias.as_deref() == Some(name) })
    }

    /// The one project with this name, alias or path. Of two none is meant:
    /// a collision never falls back to the default
    fn only<'n>(&'n self, name: &'n str) -> Option<&'n Repo> {
        let mut matches = self.listed(name);
        matches.next().filter(|_| matches.next().is_none())
    }

    /// The provider and host all the folder's projects share: only there can
    /// a path outside the list be a project
    fn shared_host(&self) -> Option<(Kind, String)> {
        let first = self.repos.first()?;
        let host = origin(&first.url);
        self.repos.iter().all(|r| r.kind == first.kind && origin(&r.url) == host).then_some((first.kind, host))
    }

    /// The project of a name written against its number
    fn named(&self, name: &str) -> Option<(Kind, String)> {
        let path = name.contains('/');
        if self.listed(name).next().is_some() {
            return self.only(name).filter(|r| !path || project_path(r.kind, name)).map(|r| (r.kind, r.url.clone()));
        }
        let (kind, host) = self.shared_host()?;
        (path && project_path(kind, name)).then(|| (kind, format!("{host}/{name}")))
    }

    /// The address a whole token opens, or none: `KEY-N` of a configured
    /// Jira project; `#N` and, on GitLab, `!N` in the folder's only or
    /// default project; the same after a listed project's name, alias or
    /// path, with up to `MAX_BLANKS` white space between; `owner/repo#N` of
    /// another project where all the folder's share a host; a commit hash of
    /// 7 to 10 or 40 lower-case hex characters with a letter and a digit
    /// among them. Only the token's digits, key, hex and path parts enter
    /// the address
    pub fn resolve(&self, token: &str) -> Option<String> {
        if let Some(at) = token.find(['#', '!']) {
            let (path, rest) = token.split_at(at);
            let (mark, n) = rest.split_at(1);
            if !number(n) {
                return None;
            }
            let (kind, url) = if path.is_empty() {
                let (kind, url) = self.repo?;
                (kind, url.to_string())
            } else {
                // White space as the page's `\p{White_Space}`: a line break or a no-break space too
                let name = path.trim_end_matches(char::is_whitespace);
                match path[name.len()..].chars().count() {
                    0 => self.named(name)?,
                    // Only a listed project may stand apart from its number: `feature/login !42` names none
                    1..=MAX_BLANKS => self.only(name).map(|r| (r.kind, r.url.clone()))?,
                    _ => return None,
                }
            };
            let base = url.trim_end_matches('/');
            return match (kind, mark) {
                (Kind::Github, "#") => Some(format!("{base}/issues/{n}")),
                (Kind::Gitlab, "#") => Some(format!("{base}/-/issues/{n}")),
                (Kind::Gitlab, "!") => Some(format!("{base}/-/merge_requests/{n}")),
                _ => None,
            };
        }
        if let Some((key, n)) = token.split_once('-') {
            let site = self.jira.iter().find(|j| j.projects.iter().any(|p| p == key))?;
            return number(n).then(|| format!("{}/browse/{key}-{n}", site.site.trim_end_matches('/')));
        }
        let (kind, url) = self.repo?;
        let hex = token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        let commit = hex && (matches!(token.len(), 7..=10) || token.len() == 40) && token.bytes().any(|b| b.is_ascii_digit()) && token.bytes().any(|b| b.is_ascii_lowercase());
        commit.then(|| {
            format!(
                "{}/{}{token}",
                url.trim_end_matches('/'),
                match kind {
                    Kind::Github => "commit/",
                    Kind::Gitlab => "-/commit/",
                }
            )
        })
    }

    /// For `whoami`: the forms that are links in this folder, each with an
    /// example and the address it opens, made by `resolve`. None: nothing is set
    pub fn describe(&self) -> Option<Value> {
        let mut forms = Vec::new();
        let mut form = |form: &str, what: &str, example: String| {
            if let Some(opens) = self.resolve(&example) {
                forms.push(json!({ "form": form, "what": what, "example": example, "opens": opens }));
            }
        };
        for j in self.jira {
            if let Some(first) = j.projects.first() {
                form(&format!("<{}>-<number>", j.projects.join(" | ")), "a Jira ticket", format!("{first}-123"));
            }
        }
        if let Some((kind, url)) = self.repo {
            // The project's own path, for the example of the form that names one
            let path = url.trim_end_matches('/').split('/').skip(3).collect::<Vec<_>>().join("/");
            // The example is a listed path and would open: whether another one does is the folder's to say
            let others = self.shared_host().is_some();
            match kind {
                Kind::Github => {
                    form("#<number>", "a pull request or an issue of this folder's repository", "#123".into());
                    if others {
                        form("<owner>/<repo>#<number>", "one of another repository on the same host", format!("{path}#123"));
                    }
                }
                Kind::Gitlab => {
                    form("!<number>", "a merge request of this folder's project", "!123".into());
                    form("#<number>", "an issue of this folder's project", "#123".into());
                    if others {
                        form("<group>/<project>!<number>, <group>/<project>#<number>", "one of another project on the same host", format!("{path}!123"));
                    }
                }
            }
            form("<commit hash, 7 to 10 or 40 characters>", "a commit of this folder's repository", "1a2b3c4".into());
        }
        for r in &self.repos {
            if self.repos.len() == 1 && r.alias.is_none() {
                continue;
            }
            let name = [r.alias.as_deref(), Some(r.name()), Some(r.path())].into_iter().flatten()
                .find(|name| self.only(name).is_some());
            if let Some(name) = name {
                if r.kind == Kind::Gitlab {
                    form(&format!("{name} !<number>"), "a merge request", format!("{name} !123"));
                }
                form(&format!("{name} #<number>"), "an issue or pull request", format!("{name} #123"));
            }
        }
        (!forms.is_empty()).then(|| {
            json!({
                "forms": forms,
                "note": "Agent MCR shows these forms as links to the operator in your terminal. The `refs` of a cockpit you publish show them as links too. Where your text goes elsewhere (a report, the rest of a cockpit, a Jira comment, a pull request, Slack), write the address, built as in `opens`.",
            })
        })
    }
}

/// A repository's address is its project's page: owner and repository on
/// GitHub, a group path and a project on GitLab
fn project(kind: Kind, url: &str) -> Result<(), String> {
    let parts = address(url)?;
    let fits = match kind {
        Kind::Github => parts.len() == 2,
        Kind::Gitlab => parts.len() >= 2,
    };
    if !fits || !parts.iter().all(|p| segment(p)) || parts.last().is_some_and(|p| p.ends_with(".git")) {
        return Err(format!(
            "the project's page, {}, without .git",
            match kind {
                Kind::Github => "https://<host>/<owner>/<repo>",
                Kind::Gitlab => "https://<host>/<group>/<project>",
            }
        ));
    }
    Ok(())
}

/// The project pages the remotes of a folder name, from `git remote -v`, for
/// Settings → Links to offer: `{name, kind, url}` per remote, in git's order.
/// An ssh or `git@host:path` remote is read as the https page of the same
/// host; a user name, password or token in a remote is never passed on. The
/// kind is a guess from the host's name (GitLab when it says so, else
/// GitHub) that the person can change. A remote that names no project page
/// (a local path, another shape) is left out
pub fn remotes(listing: &str) -> Vec<Value> {
    let mut found: Vec<Value> = Vec::new();
    for line in listing.lines() {
        // The last mark is Git's own, with a partial clone's filter behind it: white space or a mark within the
        // address is a part of the address, and names no page
        let Some((name, (remote, filter))) = line.split_once('\t').and_then(|(name, rest)| Some((name, rest.rsplit_once(" (fetch)")?))) else { continue };
        if !(filter.is_empty() || filter.starts_with(" [") && filter.ends_with(']')) {
            continue;
        }
        // `web`: an http(s) remote, whose port is the page's too. An ssh one
        // is read as the https page of the same host, without ssh's port
        let (scheme, rest, web) = match remote.split_once("://") {
            Some(("http", rest)) => ("http", rest, true),
            Some(("https", rest)) => ("https", rest, true),
            Some(("ssh" | "git", rest)) => ("https", rest, false),
            Some(_) => continue,
            // `git@host:owner/repo.git`
            None => ("https", remote, false),
        };
        let scp = !remote.contains("://");
        let Some((authority, path)) = rest.split_once(if scp { ':' } else { '/' }) else { continue };
        let Some((who, place)) = crate::git::remote_authority(authority, web, scp) else { continue };
        if who.is_some() && remote.starts_with("git://") {
            continue;
        }
        let host = if web { place } else { place.split(':').next().unwrap_or(place) };
        let Some((kind, url)) = project_page(scheme, host, path.trim_matches('/')) else { continue };
        if name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')) && !found.iter().any(|f| f["url"] == url.as_str()) {
            found.push(json!({ "name": name, "kind": kind, "url": url }));
        }
    }
    found
}

/// The page of the project a remote names by host and path, if the two name one
pub(crate) fn project_page(scheme: &str, host: &str, path: &str) -> Option<(Kind, String)> {
    let host = host.to_ascii_lowercase();
    // The usual port is the page without one
    let host = host.strip_suffix(":443").filter(|_| scheme == "https").unwrap_or(&host);
    let kind = if host.contains("gitlab") { Kind::Gitlab } else { Kind::Github };
    let url = format!("{scheme}://{host}/{}", path.strip_suffix(".git").unwrap_or(path));
    project(kind, &url).is_ok().then_some((kind, url))
}

fn project_key(key: &str) -> bool {
    let b = key.as_bytes();
    (2..=12).contains(&b.len()) && b[0].is_ascii_uppercase() && b.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
}

/// A qualified issue or change always names a project on the configured host.
pub(crate) fn project_path(kind: Kind, path: &str) -> bool {
    let parts: Vec<_> = path.split('/').take(MAX_PARTS + 1).collect();
    let fits = match kind {
        Kind::Github => parts.len() == 2,
        Kind::Gitlab => (2..=MAX_PARTS).contains(&parts.len()),
    };
    fits && !parts[0].contains('.') && parts.iter().all(|p| p.len() <= MAX_SEGMENT && segment(p))
}

pub(crate) fn number(n: &str) -> bool {
    (1..=MAX_DIGITS).contains(&n.len()) && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit())
}

/// One part of a project's path: letters, digits, `_`, `.` and `-`, not
/// starting with `.` or `-` (so never `.` or `..`)
fn segment(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && (b[0].is_ascii_alphanumeric() || b[0] == b'_') && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
}

/// `https://host[:port]` of an address `address` accepted
fn origin(url: &str) -> String {
    url.split('/').take(3).collect::<Vec<_>>().join("/")
}

/// The path of `url` below `base`, `/` at `base` itself, or None when it lies
/// elsewhere. Compared as the parser reads both, the path part by part, so a
/// longer host name and a sibling folder are elsewhere. So is the host written
/// with a dot at its end: nobody named that one
fn below(base: &str, url: &tauri::Url) -> Option<String> {
    let base = tauri::Url::parse(base).ok()?;
    if base.host_str().is_none() || (base.scheme(), base.host_str(), base.port_or_known_default()) != (url.scheme(), url.host_str(), url.port_or_known_default()) {
        return None;
    }
    let mut parts = url.path().split('/').skip(1);
    for part in base.path().split('/').filter(|p| !p.is_empty()) {
        if parts.next() != Some(part) {
            return None;
        }
    }
    Some(format!("/{}", parts.collect::<Vec<_>>().join("/")))
}

/// The page of one issue, as a site sees its path: `/browse/KEY-N` whole, the
/// key and the number as a reference has them, and nothing after it
pub fn issue_page(path: &str) -> bool {
    path.strip_prefix("/browse/").and_then(|issue| issue.split_once('-')).is_some_and(|(key, n)| project_key(key) && number(n))
}

/// A path written plainly: letters, digits and `/ . _ ~ -`, no empty part. No
/// `%` or `;`, so a server reads it as it is written here
pub fn plain_path(path: &str) -> bool {
    path.chars().all(|c| c.is_ascii_alphanumeric() || "/._~-".contains(c)) && !path.contains("//")
}

/// A site's or a project's address: http(s), a host, no user or password, no
/// query or fragment, written as the browser would show it, nothing that
/// looks like a credential. Returns the parts of its path
fn address(s: &str) -> Result<Vec<String>, String> {
    if s.is_empty() || s.len() > MAX_URL || !s.is_ascii() || s.chars().any(|c| c.is_ascii_control() || c == ' ') {
        return Err(format!("an address of at most {MAX_URL} characters, without spaces"));
    }
    if crate::secret_shape::looks_secret(s) {
        return Err("it looks like it holds a credential: an address here holds none".into());
    }
    let url = tauri::Url::parse(s).map_err(|_| "not an address".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("starts with https:// or http://".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("no user name or password".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("no query or fragment (nothing after ? or #)".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("names no host".into());
    }
    if !plain_path(url.path()) {
        return Err("a path of letters, digits and / . _ ~ - only".into());
    }
    // What is kept is what is opened: no other spelling of the same address
    if url.as_str().trim_end_matches('/') != s.trim_end_matches('/') {
        return Err("write it as the browser's address bar shows it (the host in small letters, no port that is the usual one, no `.` or `..` in the path)".into());
    }
    Ok(url.path().split('/').filter(|p| !p.is_empty()).map(String::from).collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[cfg(unix)]
    const HOME: &str = "/work/agent-mcr";
    #[cfg(windows)]
    const HOME: &str = r"C:\work\agent-mcr";

    pub(crate) fn settings() -> Settings {
        Settings {
            jira: vec![Jira { site: "https://teob.atlassian.net".into(), projects: vec!["MCR".into(), "MEM".into()] }],
            repos: vec![Repo { folder: HOME.into(), kind: Kind::Github, url: "https://github.com/lambda-house/agent-mcr".into(), alias: None, is_default: false }],
        }
    }

    fn refused(change: impl FnOnce(&mut Settings), why: &str) {
        let mut s = settings();
        change(&mut s);
        let e = s.validate().unwrap_err();
        assert!(e.contains(why), "{e:?} does not say {why:?}");
    }

    #[test]
    fn accepts_sites_and_projects_as_the_browser_shows_them() {
        assert_eq!(settings().validate(), Ok(()));
        assert_eq!(Settings::default().validate(), Ok(()));
        let mut s = settings();
        s.jira[0].site = "https://jira.example.com:8443/jira/".into();
        s.repos[0] = Repo { folder: HOME.into(), kind: Kind::Gitlab, url: "http://gitlab.internal/group/sub/project".into(), alias: None, is_default: false };
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn refuses_credentials_queries_other_spellings_and_other_schemes() {
        for site in [
            "https://user@teob.atlassian.net",
            "https://user:pw@teob.atlassian.net",
            "https://teob.atlassian.net/?x=1",
            "https://teob.atlassian.net/#x",
            "ftp://teob.atlassian.net",
            "teob.atlassian.net",
            "https://",
            "https://teob.atlassian.net/a b",
            "https://TEOB.atlassian.net",
            "https://teob.atlassian.net/a/../b",
            "https://teob.atlassian.net//a",
            "https://teob.atlassian.net/a%2Fb",
            "https://тест.example",
            "",
        ] {
            let mut s = settings();
            s.jira[0].site = site.into();
            assert!(s.validate().is_err(), "{site:?} was accepted");
        }
        let token = format!("https://example.com/{}{}", "ghp_", "a".repeat(20));
        refused(|s| s.jira[0].site = token, "credential");
        refused(|s| s.jira[0].site = format!("https://example.com/{}", "a".repeat(MAX_URL)), "at most");
    }

    #[test]
    fn refuses_bad_keys_folders_and_project_pages() {
        for key in ["mcr", "M", "1MCR", "MCR-1", "MC R", "ABCDEFGHIJKLM", ""] {
            refused(|s| s.jira[0].projects = vec![key.into()], "a project key is");
        }
        refused(|s| s.jira[0].projects.clear(), "project keys");
        refused(|s| s.jira[0].projects.push("MCR".into()), "named twice");
        refused(|s| s.jira.push(Jira { site: "https://other.example".into(), projects: vec!["MEM".into()] }), "named twice");
        refused(|s| s.jira = vec![s.jira[0].clone(); MAX_SITES + 1], "At most");
        refused(|s| s.repos[0].folder = "work/agent-mcr".into(), "absolute");
        refused(|s| s.repos[0].folder = String::new(), "absolute");
        refused(|s| s.repos[0].alias = Some("bad alias".into()), "alias");
        refused(|s| s.repos.push(s.repos[0].clone()), "named twice");
        for url in ["https://github.com", "https://github.com/owner", "https://github.com/owner/repo/pulls", "https://github.com/owner/repo.git", "https://github.com/owner/.repo", "https://github.com/~owner/repo"] {
            refused(|s| s.repos[0].url = url.into(), "the project's page");
        }
        refused(|s| s.repos[0] = Repo { folder: HOME.into(), kind: Kind::Gitlab, url: "https://gitlab.com/project".into(), alias: None, is_default: false }, "the project's page");
        // Unknown members are refused: an older build never reads a newer file as less than it is
        assert!(serde_json::from_str::<Settings>(r#"{"jira":[],"repos":[],"token":"x"}"#).is_err());
        assert!(serde_json::from_str::<Settings>(r#"{"repos":[{"folder":"/a","kind":"bitbucket","url":"https://b.example/a/b"}]}"#).is_err());
    }

    #[test]
    fn reads_the_project_pages_of_git_remotes_and_never_who_signs_in() {
        let listing = "origin\tgit@github.com:lambda-house/agent-mcr.git (fetch)\n\
origin\tgit@github.com:lambda-house/agent-mcr.git (push)\n\
upstream\thttps://github.com/lambda-house/mdviewer-mj (fetch)\n\
work\tssh://git@gitlab.example.com:2222/group/sub/project.git (fetch)\n\
token\thttps://oauth2:s3cret@GitLab.com/group/app.git (fetch)\n\
plain\thttp://git.internal/team/app.git (fetch)\n\
again\thttps://github.com/lambda-house/agent-mcr.git (fetch)\n\
local\t/srv/git/app.git (fetch)\n\
file\tfile:///srv/git/app.git (fetch)\n\
short\thttps://github.com/owner (fetch)\n\
odd name\thttps://github.com/a/b (fetch)\n\
partial\thttps://github.com/a/partial (fetch) [blob:none]\n\
cut\thttps://github.com/a/cut (fetch) /../../evil/app (fetch)\n\
cut\thttps://github.com/a/cut\u{a0}(fetch)\u{a0}/../../evil/app (fetch)\n\
cut\tgit@github.com:a/cut (fetch) other (fetch)\n";
        let found = remotes(listing);
        let rows: Vec<(&str, &str, &str)> = found.iter().map(|f| (f["name"].as_str().unwrap(), f["kind"].as_str().unwrap(), f["url"].as_str().unwrap())).collect();
        assert_eq!(
            rows,
            [
                ("origin", "github", "https://github.com/lambda-house/agent-mcr"),
                ("upstream", "github", "https://github.com/lambda-house/mdviewer-mj"),
                ("work", "gitlab", "https://gitlab.example.com/group/sub/project"),
                ("token", "gitlab", "https://gitlab.com/group/app"),
                ("plain", "github", "http://git.internal/team/app"),
                ("partial", "github", "https://github.com/a/partial"),
            ]
        );
        assert!(!serde_json::to_string(&found).unwrap().contains("s3cret"));
        assert!(remotes("").is_empty());
    }

    #[test]
    fn only_a_sign_in_in_the_authority_can_precede_the_host() {
        for remote in [
            "https://example.com/x@github.com/acme/app",
            "ssh://git@example.com/x@github.com/acme/app",
            "git@example.com:x@github.com:acme/app",
            "/local/x@github.com:acme/app",
            "https://example.com?x@github.com/acme/app",
            "ssh://[example.com]@github.com/acme/app",
            "ssh://git@github.com:bad/acme/app",
            "https://a@b@github.com/acme/app",
            "git://example.com/x@github.com/acme/app",
            "git://user@github.com/acme/app",
        ] {
            assert!(remotes(&format!("origin\t{remote} (fetch)")).is_empty(), "{remote}");
        }
    }

    #[test]
    fn a_folder_takes_the_repository_of_the_longest_folder_above_it() {
        let mut s = settings();
        let below = Path::new(HOME).join("packages").join("journal");
        s.repos.push(Repo { folder: Path::new(HOME).join("packages").display().to_string(), kind: Kind::Gitlab, url: "https://gitlab.com/group/shared".into(), alias: None, is_default: false });
        assert_eq!(s.rules(Path::new(HOME)).repo, Some((Kind::Github, "https://github.com/lambda-house/agent-mcr")));
        assert_eq!(s.rules(&Path::new(HOME).join(".claude").join("wt")).repo, Some((Kind::Github, "https://github.com/lambda-house/agent-mcr")));
        assert_eq!(s.rules(&below).repo, Some((Kind::Gitlab, "https://gitlab.com/group/shared")));
        // By whole parts: a folder whose name only starts the same is another
        assert_eq!(s.rules(Path::new(&format!("{HOME}-old"))).repo, None);
        assert_eq!(s.rules(Path::new(HOME).parent().unwrap()).repo, None);
        // Jira sites hold everywhere
        assert_eq!(s.rules(Path::new(HOME).parent().unwrap()).jira.len(), 1);
    }

    /// The shared table (reference_cases.json): the page's matcher runs the same tokens
    #[test]
    fn resolves_the_shared_table() {
        let table: Value = serde_json::from_str(include_str!("reference_cases.json")).unwrap();
        let cases = table["tokens"].as_array().unwrap();
        assert!(cases.len() > 40);
        for case in cases {
            let named = &table["rules"][case["rules"].as_str().unwrap()];
            let jira: Vec<Jira> = serde_json::from_value(named["jira"].clone()).unwrap();
            let rows = named["repos"].as_array().cloned().unwrap_or_else(|| {
                if named["repo"].is_null() { vec![] } else { vec![named["repo"].clone()] }
            });
            let repos = rows.into_iter().map(|mut row| {
                row["folder"] = json!(HOME);
                serde_json::from_value(row).unwrap()
            }).collect();
            let settings = Settings { jira, repos };
            assert_eq!(settings.validate(), Ok(()), "{named}");
            let rules = settings.rules(Path::new(HOME));
            assert_eq!(rules.resolve(case["token"].as_str().unwrap()).as_deref(), case["url"].as_str(), "{case}");
        }
    }

    /// The shared folder rows (reference_cases.json): the page compares path parts as
    /// `Path::starts_with` does; Rust runs the rows of the system it is built for
    #[test]
    fn holds_a_folder_repository_as_the_shared_table_says() {
        let table: Value = serde_json::from_str(include_str!("reference_cases.json")).unwrap();
        let os = if cfg!(windows) { "windows" } else { "unix" };
        let rows: Vec<&Value> = table["folders"].as_array().unwrap().iter().filter(|r| r["os"] == os).collect();
        assert!(rows.len() >= 5);
        for row in rows {
            let s = Settings { jira: vec![], repos: vec![Repo { folder: row["folder"].as_str().unwrap().into(), kind: Kind::Github, url: "https://github.com/o/r".into(), alias: None, is_default: false }] };
            assert_eq!(s.rules(Path::new(row["cwd"].as_str().unwrap())).repo.is_some(), row["holds"].as_bool().unwrap(), "{row}");
        }
    }

    /// The shared conflicts (reference_cases.json): every entry is right alone, and
    /// the setting is refused for duplicate keys, repositories or defaults, which
    /// is where Settings → Links marks an error; Rust runs the rows of its own system
    #[test]
    fn refuses_conflicts_as_the_shared_table_says() {
        let table: Value = serde_json::from_str(include_str!("reference_cases.json")).unwrap();
        let os = if cfg!(windows) { "windows" } else { "unix" };
        let rows: Vec<&Value> = table["conflicts"].as_array().unwrap().iter().filter(|r| r["os"].is_null() || r["os"] == os).collect();
        assert!(rows.len() >= 9);
        for row in rows {
            let s: Settings = serde_json::from_value(row["settings"].clone()).unwrap();
            for j in &s.jira {
                let mut alone = j.clone();
                alone.projects.dedup();
                alone.projects.truncate(1);
                assert_eq!(Settings { jira: vec![alone], repos: vec![] }.validate(), Ok(()), "{row}");
            }
            for r in &s.repos {
                assert_eq!(Settings { jira: vec![], repos: vec![r.clone()] }.validate(), Ok(()), "{row}");
            }
            match s.validate() {
                Ok(()) => assert_eq!(row["refused"], false, "{row}"),
                Err(why) => assert!(row["refused"] == true && (why.contains("named twice") || why.contains("only one default")), "{row}: {why}"),
            }
        }
    }

    #[test]
    fn describes_shared_projects_without_inventing_a_default() {
        let mut s = settings();
        let mut second = s.repos[0].clone();
        second.url = "https://gitlab.example.com/group/app".into();
        second.kind = Kind::Gitlab;
        second.alias = Some("ui".into());
        s.repos.push(second);
        let rules = s.rules(Path::new(HOME));
        let description = rules.describe().unwrap();
        let forms = description["forms"].as_array().unwrap();
        assert!(forms.iter().any(|f| f["example"] == "ui !123" && f["opens"] == "https://gitlab.example.com/group/app/-/merge_requests/123"));
        assert!(forms.iter().any(|f| f["example"] == "agent-mcr #123"));
        assert!(!forms.iter().any(|f| f["example"] == "#123" || f["example"] == "!123"));
        assert_eq!(serde_json::from_value::<Settings>(json!(s)).unwrap(), s);
    }

    #[test]
    fn offers_another_projects_path_only_where_it_links() {
        let repo = |kind, url: &str, is_default| Repo { folder: HOME.into(), kind, url: url.into(), alias: None, is_default };
        for (kind, first, second, same) in [
            (Kind::Gitlab, "https://gitlab.example.com/group/app", (Kind::Gitlab, "https://gitlab.example.com/group/ui"), true),
            (Kind::Gitlab, "https://gitlab.example.com/group/app", (Kind::Gitlab, "https://gitlab.com/group/ui"), false),
            (Kind::Gitlab, "https://gitlab.example.com/group/app", (Kind::Github, "https://github.com/group/ui"), false),
            (Kind::Github, "https://github.com/group/app", (Kind::Github, "https://github.com/group/ui"), true),
            (Kind::Github, "https://github.com/group/app", (Kind::Github, "https://github.example.com/group/ui"), false),
        ] {
            let s = Settings { jira: vec![], repos: vec![repo(kind, first, true), repo(second.0, second.1, false)] };
            assert_eq!(s.validate(), Ok(()));
            let rules = s.rules(Path::new(HOME));
            let said = rules.describe().unwrap();
            let offered = said["forms"].as_array().unwrap().iter().any(|f| f["form"].as_str().unwrap().starts_with("<group>/") || f["form"].as_str().unwrap().starts_with("<owner>/"));
            assert_eq!((offered, rules.resolve("group/other#123").is_some()), (same, same), "{first} {}", second.1);
        }
    }

    #[test]
    fn describes_the_forms_of_a_folder_with_what_each_opens() {
        let s = settings();
        let forms = s.rules(Path::new(HOME)).describe().unwrap();
        let opens: Vec<&str> = forms["forms"].as_array().unwrap().iter().map(|f| f["opens"].as_str().unwrap()).collect();
        assert_eq!(
            opens,
            [
                "https://teob.atlassian.net/browse/MCR-123",
                "https://github.com/lambda-house/agent-mcr/issues/123",
                "https://github.com/lambda-house/agent-mcr/issues/123",
                "https://github.com/lambda-house/agent-mcr/commit/1a2b3c4",
            ]
        );
        assert_eq!(forms["forms"][0]["form"], "<MCR | MEM>-<number>");
        assert_eq!(forms["forms"][2]["example"], "lambda-house/agent-mcr#123");
        // Another folder has the tickets only; with nothing set there is nothing to say
        let elsewhere = s.rules(Path::new(HOME).parent().unwrap()).describe().unwrap();
        assert_eq!(elsewhere["forms"].as_array().unwrap().len(), 1);
        assert_eq!(Settings::default().rules(Path::new(HOME)).describe(), None);
        let gitlab = Settings { jira: vec![], repos: vec![Repo { folder: HOME.into(), kind: Kind::Gitlab, url: "https://gitlab.example.com/group/sub/project".into(), alias: None, is_default: false }] };
        let forms = gitlab.rules(Path::new(HOME)).describe().unwrap();
        assert_eq!(forms["forms"][0]["opens"], "https://gitlab.example.com/group/sub/project/-/merge_requests/123");
        assert_eq!(forms["forms"][2]["opens"], "https://gitlab.example.com/group/sub/project/-/merge_requests/123");
        assert_eq!(forms["forms"][3]["opens"], "https://gitlab.example.com/group/sub/project/-/commit/1a2b3c4");
    }

    #[test]
    fn persists_and_keeps_a_broken_file_an_error_until_it_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()), Ok(Settings::default()));
        assert!(!Settings::present(dir.path()));
        let s = settings();
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), Ok(s.clone()));
        assert!(Settings::present(dir.path()));
        let mut bad = s.clone();
        bad.jira[0].site = "https://u@h.example".into();
        assert!(bad.save(dir.path()).is_err());
        assert_eq!(Settings::load(dir.path()), Ok(s.clone()));
        std::fs::write(dir.path().join(FILE), b"broken").unwrap();
        assert!(matches!(Settings::read(dir.path()), Err(Unreadable::Invalid(e)) if e.contains("not valid")));
        assert!(Settings::present(dir.path()));
        assert_eq!(Settings::found(dir.path()), None);
        // A setting that reads and is refused is found as it is; one past a setting's size is not
        let mut twice = s.clone();
        twice.repos.push(twice.repos[0].clone());
        std::fs::write(dir.path().join(FILE), serde_json::to_vec(&twice).unwrap()).unwrap();
        assert!(matches!(Settings::read(dir.path()), Err(Unreadable::Invalid(e)) if e.contains("named twice")));
        assert_eq!(Settings::found(dir.path()), Some(twice.clone()));
        twice.repos = vec![twice.repos[0].clone(); MAX_REPOS + 1];
        std::fs::write(dir.path().join(FILE), serde_json::to_vec(&twice).unwrap()).unwrap();
        assert_eq!(Settings::found(dir.path()), None);
        // Saving replaces it; an empty setting is kept and is not "in use"
        Settings::default().save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), Ok(Settings::default()));
        assert!(!Settings::present(dir.path()));
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names, [FILE]);
    }

    #[cfg(unix)]
    #[test]
    fn a_save_is_private_and_never_replaces_what_it_cannot_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        settings().save(dir.path()).unwrap();
        assert_eq!(std::fs::metadata(dir.path().join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        std::fs::write(dir.path().join("other.json"), b"{}").unwrap();
        std::os::unix::fs::symlink(dir.path().join("other.json"), dir.path().join(FILE)).unwrap();
        assert!(matches!(Settings::read(dir.path()), Err(Unreadable::Io(_))), "a link is never followed");
        assert!(settings().save(dir.path()).unwrap_err().contains("nothing was saved"));
        assert!(std::fs::symlink_metadata(dir.path().join(FILE)).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(dir.path().join("other.json")).unwrap(), b"{}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
