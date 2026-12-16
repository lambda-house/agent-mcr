//! Updating the app from within it (MCR-401; the owner's decision of
//! 9 Dec 2026: "detect the new version and ask to update, then run
//! everything as needed via brew"). The app, never the service or the
//! runner, asks Homebrew whether its cask has a version newer than the one
//! running. Homebrew makes the network request; the app has no client of its
//! own. An install that Homebrew did not make is never offered an update.
//!
//! The update itself is one fixed line of the install table
//! (`agent_install::UPDATE`), run in a terminal the runner hosts on the
//! person's click, so it outlives the window, which stays open until Homebrew
//! replaced the app (`replaced`). Opening the app again restarts the harness
//! service (`upgrade::settle`); the runner is asked about on the page, once per
//! build.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The cask's name in the tap (`packaging/homebrew/cask.sh`)
pub const CASK: &str = "agent-mcr";

/// Where Homebrew puts `brew`: Apple silicon, then Intel. A window started by
/// launchd has no shell PATH, so it is looked for there only
const BREWS: [&str; 2] = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"];

/// How long one Homebrew command may take; `brew update` fetches the taps
const DEADLINE: Duration = Duration::from_secs(120);

fn brew() -> Option<PathBuf> {
    BREWS.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// A command's standard output, or why it gave none. Homebrew updates
/// nothing by itself here and gives no hints
fn run(brew: &Path, args: &[&str]) -> Result<String, String> {
    let mut child = Command::new(brew)
        .args(args)
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .env("HOMEBREW_NO_ENV_HINTS", "1")
        .env("HOMEBREW_NO_ANALYTICS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("brew could not be started: {e}"))?;
    let until = Instant::now() + DEADLINE;
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(_) => break,
            None if Instant::now() >= until => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("brew {} did not finish within {} s", args.join(" "), DEADLINE.as_secs()));
            }
            None => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let why = String::from_utf8_lossy(&out.stderr);
        let why = why.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no message").trim();
        Err(format!("brew {} failed: {}", args.join(" "), why.chars().take(300).collect::<String>()))
    }
}

/// `MAJOR.MINOR.PATCH` of a version as Homebrew or Cargo writes it; what
/// follows a `-`, `+` or `,` is left out
fn parts(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.trim().split(['-', '+', ',']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    let out = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(out)
}

/// `latest` is a version after `running`; an unreadable one never is
pub fn newer(latest: &str, running: &str) -> bool {
    matches!((parts(latest), parts(running)), (Some(l), Some(r)) if l > r)
}

/// The cask's version from `brew info --cask --json=v2`
fn cask_version(info: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(info).map_err(|e| format!("brew info gave no JSON: {e}"))?;
    v["casks"].as_array().and_then(|c| c.iter().find(|c| c["token"] == CASK)).and_then(|c| c["version"].as_str()).map(str::to_string).ok_or_else(|| format!("brew info names no cask {CASK}"))
}

/// The tap the cask comes from, as `brew info` names it (`lambda-house/tap`)
fn cask_tap(info: &str) -> Option<String> {
    let v: Value = serde_json::from_str(info).ok()?;
    let tap = v["casks"].as_array()?.iter().find(|c| c["token"] == CASK)?["tap"].as_str()?.to_string();
    // A tap is `user/repo`: nothing else is passed to brew
    let ok = tap.split('/').count() == 2 && tap.split('/').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && !p.starts_with(['.', '-']));
    ok.then_some(tap)
}

/// The changelog the release puts into the tap (`packaging/homebrew/update-tap.sh`)
#[cfg_attr(not(unix), allow(dead_code))] // read on Unix only
pub const NOTES: &str = "Notes/agent-mcr.md";
/// A larger file is no changelog of ours: not read
#[cfg_attr(not(unix), allow(dead_code))] // read on Unix only
const NOTES_MAX: u64 = 512 * 1024;

/// The tap's changelog, as `brew update` fetched it: a regular file, not a
/// link, at most `NOTES_MAX`, in UTF-8. The page renders it as Markdown
/// without HTML, as text another may have written
///
/// `Notes` is opened once, as a folder and never through a link, and the
/// file is opened inside that open folder: a `Notes` replaced between the
/// two steps cannot send the read elsewhere. Homebrew's own path to the tap
/// is trusted, as Homebrew is. Unix only: the check runs on macOS alone
#[cfg(unix)]
pub fn read_notes(tap_dir: &Path) -> Option<String> {
    use std::ffi::CString;
    use std::io::Read;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let (folder, name) = NOTES.split_once('/')?;
    let folder = CString::new(tap_dir.join(folder).as_os_str().as_bytes()).ok()?;
    let name = CString::new(name).ok()?;
    // SAFETY: a valid C string; the descriptor is owned at once
    let dir = unsafe { libc::open(folder.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if dir < 0 {
        return None;
    }
    let dir = unsafe { OwnedFd::from_raw_fd(dir) };
    // SAFETY: an open folder and a valid C string; the descriptor is owned at once
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(NOTES_MAX + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > NOTES_MAX {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(not(unix))]
pub fn read_notes(_tap_dir: &Path) -> Option<String> {
    None
}

/// What the page shows: `{"via": null}` when Homebrew did not install the
/// app (or this is not a Mac), else `{"via": "brew", "running", "latest",
/// "newer"}`. `brew update` is asked first, so `latest` is the tap's now. It
/// fails as a whole when any tap fails (one removed upstream, on the owner's
/// Mac `homebrew/cask-versions`), though it updated the others: then the
/// check goes on with what Homebrew has, and says why in `updateFailed`
pub fn check() -> Result<Value, String> {
    let running = crate::upgrade::version();
    if !cfg!(target_os = "macos") {
        return Ok(json!({ "via": null, "running": running }));
    }
    let Some(brew) = brew() else { return Ok(json!({ "via": null, "running": running })) };
    // Installed through Homebrew? A list without it, or a failing list, means no
    let installed = match run(&brew, &["list", "--cask", "--versions", CASK]) {
        Ok(listed) if listed.split_whitespace().next() == Some(CASK) => listed.split_whitespace().nth(1).unwrap_or("").to_string(),
        _ => return Ok(json!({ "via": null, "running": running })),
    };
    let update_failed = run(&brew, &["update", "--quiet"]).err();
    let info = run(&brew, &["info", "--cask", "--json=v2", CASK])?;
    let latest = cask_version(&info)?;
    // What the newer version brings, from the tap's local checkout: no request of the app's own
    let notes = if newer(&latest, running) {
        cask_tap(&info).and_then(|tap| run(&brew, &["--repository", &tap]).ok()).and_then(|dir| read_notes(Path::new(dir.trim())))
    } else {
        None
    };
    Ok(json!({ "via": "brew", "running": running, "latest": latest, "newer": newer(&latest, running), "installed": installed, "install": install_for(&latest, &installed).id, "updateFailed": update_failed, "notes": notes }))
}

/// The line that brings the app to `latest`: an upgrade while Homebrew's
/// own record is older, else a reinstall (the app was replaced by hand with
/// an older one, and `brew upgrade` would do nothing)
pub fn install_for(latest: &str, installed: &str) -> &'static crate::agent_install::Install {
    if newer(latest, installed) { &crate::agent_install::UPDATE } else { &crate::agent_install::REINSTALL }
}

/// Homebrew replaced this app's program file since it started: another
/// file at its path, there whole (a missing one is not yet replaced)
pub fn replaced() -> bool {
    let Ok(exe) = crate::peer::current_exe() else { return false };
    match (crate::upgrade::stamp_of(&exe), crate::upgrade::build()) {
        (Some(now), Some(started)) => now != started,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tap_is_taken_from_brew_info_only_in_its_plain_form() {
        let info = |tap: &str| json!({"casks": [{"token": CASK, "version": "0.4.0", "tap": tap}]}).to_string();
        assert_eq!(cask_tap(&info("lambda-house/tap")).as_deref(), Some("lambda-house/tap"));
        for bad in ["", "tap", "a/b/c", "../x", "a/--force", "a/b c", "a/.hidden"] {
            assert_eq!(cask_tap(&info(bad)), None, "{bad:?}");
        }
        assert_eq!(cask_tap("not json"), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_taps_notes_are_read_only_as_a_small_utf8_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_notes(dir.path()), None, "missing");
        std::fs::create_dir_all(dir.path().join("Notes")).unwrap();
        std::fs::write(dir.path().join(NOTES), "## Agent MCR 0.4.0 (x)\n\n- four\n").unwrap();
        assert_eq!(read_notes(dir.path()).as_deref(), Some("## Agent MCR 0.4.0 (x)\n\n- four\n"));
        std::fs::write(dir.path().join(NOTES), [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(read_notes(dir.path()), None, "not UTF-8");
        std::fs::write(dir.path().join(NOTES), vec![b'a'; NOTES_MAX as usize + 1]).unwrap();
        assert_eq!(read_notes(dir.path()), None, "too large");
        #[cfg(unix)]
        {
            let other = dir.path().join("other.md");
            std::fs::write(&other, "x").unwrap();
            std::fs::remove_file(dir.path().join(NOTES)).unwrap();
            std::os::unix::fs::symlink(&other, dir.path().join(NOTES)).unwrap();
            assert_eq!(read_notes(dir.path()), None, "a link");
            // A Notes folder that is a link to another folder
            let elsewhere = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(elsewhere.path().join("Notes")).unwrap();
            std::fs::write(elsewhere.path().join(NOTES), "x").unwrap();
            let tap = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(elsewhere.path().join("Notes"), tap.path().join("Notes")).unwrap();
            assert_eq!(read_notes(tap.path()), None, "a linked Notes folder");
        }
    }

    #[test]
    fn only_a_later_version_is_newer() {
        assert!(newer("0.3.0", "0.2.9"));
        assert!(newer("202701.03.1", "0.4.1"));
        assert!(newer("202701.03.10", "202701.03.9"));
        assert!(!newer("202701.03.1", "202701.3.1"));
        assert!(newer("0.10.0", "0.9.9"), "numbers, not text");
        assert!(newer("1.0.0,abc123", "0.3.0"), "a cask's version with its build after a comma");
        assert!(!newer("0.3.0", "0.3.0"));
        assert!(!newer("0.2.3", "0.3.0"), "never a downgrade");
        assert!(!newer("0.3.0-rc.1", "0.3.0"));
        assert!(!newer("latest", "0.3.0"), "an unreadable version is never offered");
        assert!(!newer("0.4", "0.3.0"));
        assert!(!newer("0.4.0.1", "0.3.0"));
    }

    #[test]
    fn an_older_record_upgrades_and_a_current_one_reinstalls() {
        assert_eq!(install_for("0.3.1", "0.3.0").id, "agent-mcr-update");
        assert_eq!(install_for("0.3.0", "0.3.0").id, "agent-mcr-reinstall");
        assert_eq!(install_for("0.3.0", "").id, "agent-mcr-reinstall");
    }

    #[test]
    fn the_cask_version_is_read_from_brew_info() {
        let info = r#"{"formulae":[],"casks":[{"token":"other","version":"9.9.9"},{"token":"agent-mcr","version":"0.3.0","installed":"0.2.3"}]}"#;
        assert_eq!(cask_version(info).unwrap(), "0.3.0");
        assert!(cask_version(r#"{"casks":[]}"#).unwrap_err().contains("no cask"));
        assert!(cask_version("Error: no").is_err());
    }
}
