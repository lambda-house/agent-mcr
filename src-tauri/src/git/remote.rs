//! `origin` of a checkout as Git resolves it now, for a Work unit: where its lead pushes and where
//! its base is fetched from. Read only: nothing here has the network. The app reads it for its
//! native questions (MCR-677), the service for what a consent is bound to (MCR-797).

use crate::changes::Git;
use std::fmt;
use std::path::Path;

/// Where Git connects for an address, as the operator reads it.
#[derive(Debug, PartialEq)]
struct Reach {
    page: String,
    /// The user and the port of an SSH address that are not the usual ones: the page does not say them
    ssh: Option<String>,
}

impl fmt::Display for Reach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.page)?;
        self.ssh.iter().try_for_each(|ssh| write!(f, " (SSH {ssh})"))
    }
}

/// A checkout's `origin`. Displayed it is the project page, with what is not usual in an SSH address
/// of it, for the push and for the fetch: never the address, which can hold a password.
#[derive(Debug)]
pub struct Origin {
    /// Where it fetches from. For Git only
    pub address: String,
    shown: String,
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.shown)
    }
}

/// The host and the path of the project that a displayed `Origin` names, to tell whether two are one repository. A server
/// has other ports and users for https and SSH, so they are left out. No page holds a space: what follows one is `Origin`'s
/// word on SSH
pub fn project(shown: &str) -> (&str, &str) {
    let page = shown.split(' ').next().unwrap_or(shown);
    let (place, path) = page.strip_prefix("https://").unwrap_or(page).split_once('/').unwrap_or((page, ""));
    (place.split(':').next().unwrap_or(place), path)
}

/// `origin` of `repository`, or why no Work unit can use it: it needs one push and one fetch address,
/// both of the same project.
pub fn origin(repository: &str) -> Result<Origin, String> {
    let (_, pushed) = address(repository, true)?;
    let (address, fetched) = address(repository, false)?;
    if fetched.page != pushed.page {
        return Err(format!("The remote origin of {repository} fetches from another project than it pushes to. Give it one address for both, then check again"));
    }
    let shown = if fetched.ssh == pushed.ssh {
        pushed.to_string()
    } else {
        let said: Vec<String> = [(pushed.ssh, "push"), (fetched.ssh, "fetch")].into_iter().filter_map(|(ssh, on)| Some(format!("SSH {} for the {on}", ssh?))).collect();
        format!("{} ({})", pushed.page, said.join("; "))
    };
    Ok(Origin { address, shown })
}

/// `origin`'s one push or fetch address, and what it reaches.
fn address(repository: &str, push: bool) -> Result<(String, Reach), String> {
    let kind = if push { "push" } else { "fetch" };
    let args: Vec<String> = ["remote", "get-url", "--push", "--all", "origin"].iter().filter(|arg| push || **arg != "--push").map(|arg| arg.to_string()).collect();
    let out = crate::changes::SharedGit::started()
        .run(Path::new(repository), &args, 4096)
        .map_err(|e| format!("Git did not answer for {repository}: {e}"))?;
    let Some(out) = out else {
        return Err(format!("{repository} has no remote named origin, where the lead pushes. Add one with git remote add origin, then check again"));
    };
    let listed = String::from_utf8(out.stdout).unwrap_or_default();
    // The whole of it as Git has it: a line end within is no end of it
    let Some(address) = listed.strip_suffix('\n').filter(|address| !address.contains('\n') && !out.truncated) else {
        return Err(format!("The remote origin of {repository} has more than one {kind} address, or none that can be read. Leave it one, then check again"));
    };
    let reach = reaches(address)
        .ok_or_else(|| format!("The {kind} address of the remote origin of {repository} names no project of a Git host, or is not written plainly as https://host/owner/name or git@host:owner/name. No pull request can be opened there. Correct it, then check again"))?;
    Ok((address.to_owned(), reach))
}

/// Split only the authority, never the path. Git may take a host from
/// brackets even before an `@`, so check both sides before dropping the user.
pub(crate) fn remote_authority(authority: &str, web: bool, scp: bool) -> Option<(Option<&str>, &str)> {
    let word = |text: &str, more: &[u8]| !text.is_empty() && !text.starts_with('-') && text.bytes().all(|b| b.is_ascii_alphanumeric() || more.contains(&b));
    let host = |text: &str| word(text, b".-");
    let (who, place) = match authority.split_once('@') {
        Some((who, place)) => {
            let valid = if web {
                who.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~%!$&'()*+,;=:-".contains(&b))
            } else {
                word(who, b"._-")
            };
            if !valid {
                return None;
            }
            ((!web).then_some(who), place)
        }
        None => (None, authority),
    };
    let valid = match place.split_once(':') {
        Some((name, port)) => !scp && host(name) && (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok(),
        None => host(place),
    };
    valid.then_some((who, place))
}

/// What Git connects to for this address: https or SSH, and only forms with one reading. The page is
/// made from the parts checked here, so the question shows the whole of what Git gets. Git takes a
/// host from brackets, also before the `@`, and decodes `%2F` in an SSH address, and a host can
/// resolve `..` in a path: what is not known to be plain is refused.
fn reaches(address: &str) -> Option<Reach> {
    let (web, scp, rest) = match address.split_once("://") {
        Some(("https", rest)) => (true, false, rest),
        Some(("ssh", rest)) => (false, false, rest),
        Some(_) => return None,
        None => (false, true, address),
    };
    let (authority, path) = rest.split_once(if scp { ':' } else { '/' })?;
    let (who, place) = remote_authority(authority, web, scp)?;
    let part = |text: &str| !matches!(text, "" | "." | "..") && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-~".contains(&b));
    if !path.split('/').all(part) {
        return None;
    }
    if web {
        // Who signs in is a secret here, and never said
        let (_, page) = crate::reference_links::project_page("https", place, path)?;
        return Some(Reach { page, ssh: None });
    }
    let (name, port) = place.split_once(':').map_or((place, None), |(name, port)| (name, Some(port)));
    let port = port.map(str::parse::<u16>).transpose().ok()?.filter(|port| *port != 22);
    let who = who.filter(|who| *who != "git").map(|who| format!("user {who}"));
    let said: Vec<String> = who.into_iter().chain(port.map(|port| format!("port {port}"))).collect();
    let (_, page) = crate::reference_links::project_page("https", name, path)?;
    Some(Reach { page, ssh: (!said.is_empty()).then(|| said.join(", ")) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MCR-677: the native questions name where the lead pushes, read by the app and without a credential in it. A
    /// checkout with no remote a pull request can be opened on starts no Work unit
    #[test]
    fn a_work_units_remote_is_where_origin_pushes() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = dunce::canonicalize(tmp.path()).unwrap().join("repo");
        crate::worktrees::tests::init(&repo);
        let git = |args: &[&str]| crate::worktrees::tests::git(&repo, args);
        let remote = || address(repo.to_str().unwrap(), true).map(|(_, reach)| reach.to_string());
        let none = remote().unwrap_err();
        assert!(none.contains("has no remote named origin") && none.contains("git remote add origin"), "{none}");
        git(&["remote", "add", "fork", "https://github.com/acme/app"]);
        assert_eq!(remote().unwrap_err(), none);
        git(&["remote", "add", "origin", "git@github.com:acme/app.git"]);
        assert_eq!(remote().unwrap(), "https://github.com/acme/app");
        git(&["remote", "set-url", "--push", "origin", "https://someone:a-word@github.com/acme/other.git"]);
        assert_eq!(remote().unwrap(), "https://github.com/acme/other");
        // Two push addresses: one question cannot name one of them
        git(&["remote", "set-url", "--push", "--add", "origin", "https://github.com/acme/third"]);
        assert!(remote().unwrap_err().contains("more than one"));
        git(&["remote", "remove", "origin"]);
        git(&["remote", "add", "origin", "/srv/app.git"]);
        let local = remote().unwrap_err();
        assert!(local.contains("names no project of a Git host") && !local.contains("/srv/app.git"), "{local}");
        // Git would push to the host in brackets, whatever the page says
        git(&["remote", "set-url", "origin", "git@github.com:acme/app"]);
        git(&["remote", "set-url", "--push", "origin", "[evil.example]@github.com:acme/app"]);
        let other = remote().unwrap_err();
        assert!(other.starts_with("The push address of the remote origin") && !other.contains("evil.example"), "{other}");
        // The question would show the start of it, and Git gets the whole
        for cut in ["https://github.com/acme/app\u{a0}(fetch)\u{a0}/../../../evil/app", "git@github.com:acme/app (fetch) other", "https://github.com/acme/app\n", "https://github.com/acme/app\r"] {
            for push in [true, false] {
                git(&["remote", "set-url", "origin", "git@github.com:acme/app"]);
                git(&["remote", "set-url", "--push", "origin", "git@github.com:acme/app"]);
                git(&["config", if push { "remote.origin.pushurl" } else { "remote.origin.url" }, cut]);
                assert!(address(repo.to_str().unwrap(), push).is_err(), "{cut:?}");
                assert!(address(repo.to_str().unwrap(), !push).is_ok(), "{cut:?}");
            }
        }
        assert!(origin(tmp.path().join("gone").to_str().unwrap()).unwrap_err().starts_with("Git did not answer for "));
    }

    /// MCR-797: whatever is displayed beside the page, its reader finds the same project
    #[test]
    fn one_project_is_read_from_every_way_to_reach_it() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = dunce::canonicalize(tmp.path()).unwrap().join("repo");
        crate::worktrees::tests::init(&repo);
        let git = |args: &[&str]| crate::worktrees::tests::git(&repo, args);
        git(&["remote", "add", "origin", "https://git.example.com/acme/app"]);
        let page = "https://git.example.com/acme/app";
        for (fetch, push, shown) in [
            (page, page, page),
            ("https://git.example.com:8443/acme/app", "https://git.example.com:8443/acme/app", "https://git.example.com:8443/acme/app"),
            ("ssh://git@git.example.com:2222/acme/app.git", "ssh://git@git.example.com:2222/acme/app.git", "https://git.example.com/acme/app (SSH port 2222)"),
            ("me@git.example.com:acme/app", "me@git.example.com:acme/app", "https://git.example.com/acme/app (SSH user me)"),
            ("ssh://git@git.example.com:2222/acme/app", page, "https://git.example.com/acme/app (SSH port 2222 for the fetch)"),
            ("ssh://git@git.example.com:2222/acme/app", "me@git.example.com:acme/app", "https://git.example.com/acme/app (SSH user me for the push; SSH port 2222 for the fetch)"),
        ] {
            git(&["remote", "set-url", "origin", fetch]);
            git(&["remote", "set-url", "--push", "origin", push]);
            let origin = origin(repo.to_str().unwrap()).unwrap().to_string();
            assert_eq!((origin.as_str(), project(&origin)), (shown, ("git.example.com", "acme/app")));
        }
        assert_ne!(project("https://git.example.com/acme/app"), project("https://git.example.com/acme/other"));
        assert_ne!(project("https://git.example.com/acme/app"), project("https://git.example.org/acme/app"));
    }

    #[test]
    fn a_work_units_base_is_fetched_over_https_or_ssh_from_the_page_shown() {
        for (address, page) in [
            ("https://github.com/acme/app", "https://github.com/acme/app"),
            ("https://me:a-word@github.com/acme/app.git", "https://github.com/acme/app"),
            ("https://github.com:443/acme/app", "https://github.com/acme/app"),
            ("https://git.example.com:8443/acme/app", "https://git.example.com:8443/acme/app"),
            ("ssh://git@github.com:22/acme/app", "https://github.com/acme/app"),
            ("git@github.com:acme/app.git", "https://github.com/acme/app"),
            ("github.com:acme/app", "https://github.com/acme/app"),
            ("ssh://github.com/acme/app", "https://github.com/acme/app"),
            ("ssh://git@gitlab.example.com:2222/group/sub/app.git", "https://gitlab.example.com/group/sub/app (SSH port 2222)"),
            ("org-1@github.com:acme/app", "https://github.com/acme/app (SSH user org-1)"),
        ] {
            assert_eq!(reaches(address).map(|reach| reach.to_string()).as_deref(), Some(page), "{address}");
        }
        for address in [
            "http://github.com/acme/app",
            "git://github.com/acme/app",
            "file:///srv/app",
            "/srv/app",
            "./x@github.com:acme/app",
            "ext::sh -c x@github.com:acme/app",
            // Read as github.com's page, fetched from another host
            "https://example.com/x@github.com/acme/app",
            "https://example.com?x@github.com/acme/app",
            "https://example.com#x@github.com/acme/app",
            "https://example.com\\x@github.com/acme/app",
            "ssh://example.com/x@github.com/acme/app",
            "me@example.com:x@github.com:acme/app",
            // Git connects to evil.example for these
            "a@[evil.example]@github.com:acme/app",
            "[evil.example]@github.com:acme/app",
            "ssh://[evil.example]@github.com/acme/app",
            "ssh://[evil.example]:x@github.com/acme/app",
            "ssh://evil.example%2Fx@github.com/acme/app",
            // Options and passwords to SSH, and ports that are none
            "-oProxyCommand=x@github.com:acme/app",
            "git@-oProxyCommand=x:acme/app",
            "ssh://-x@github.com/acme/app",
            "ssh://me:a-word@github.com/acme/app",
            "ssh://git@github.com:x/acme/app",
            "ssh://git@github.com:/acme/app",
            "ssh://git@github.com/acme%2Fapp",
            "https://[evil.example]@github.com/acme/app",
            "https://-github.com/acme/app",
            "ssh://git@github.com:99999/acme/app",
            // The page would show a part of the path, and Git gets the whole
            "https://github.com/acme/app\u{a0}(fetch)\u{a0}/../../../evil/app",
            "https://github.com/acme/app\u{2003}(fetch)\u{2003}/../../../evil/app",
            "https://github.com/acme/app (fetch) /../../../evil/app",
            "git@github.com:acme/app (fetch) other",
            "ssh://git@github.com/acme/app\t(fetch)\tother",
            "https://github.com/acme/app ",
            " https://github.com/acme/app",
            "https://github.com/acme/app/../../evil/app",
            "https://github.com/acme/../evil/app",
            "https://github.com/./acme/app",
            "https://github.com//acme/app",
            "https://github.com/acme/app/",
            "git@github.com:/acme/app",
            "git@github.com:acme/app/..",
            "https://github.com/acme/app?x",
            "https://github.com/acme/app#x",
            "https://github.com/acme/%2e%2e/app",
            "https://github.com/acme/\u{430}pp",
            "https://github.com",
            "github.com",
            "",
        ] {
            assert_eq!(reaches(address), None, "{address}");
        }
    }
}
