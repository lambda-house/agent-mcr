//! A Codex session's own temporary folder on macOS (MCR-243).
//!
//! Codex's workspace-write sandbox, plain and the MCR-162 socket profile
//! alike, may write the folder its own `TMPDIR` names (codex-cli 0.174:
//! `SandboxPolicy::get_writable_roots_with_cwd` and the `:tmpdir` special
//! path both read `std::env::var_os("TMPDIR")`, and nothing else). A hosted
//! session used to inherit the per-user `DARWIN_USER_TEMP_DIR` there, where
//! xcrun keeps the cache that chooses what `/usr/bin/git`, `clang`, `make`
//! and the other stubs run, for the operator's own Terminal and every
//! session. So each Codex session gets `<per-user cache folder>/amcr/<id>/`,
//! made 0700 by the harness before its launch check, as its `TMPDIR`: the
//! sandbox writes that folder and no longer the per-user temporary one. The
//! login shell's startup files may set another `TMPDIR`, so the line sets it
//! again right before `exec` (`harness::session_argv`, review 18258).
//! What `confstr(_CS_DARWIN_USER_TEMP_DIR)` reports inside the sandbox is no
//! grant: under the MCR-162 socket profile it still named the shared folder
//! (review 18202), and the sandbox denies writes there.
//!
//! The root is below the per-user cache folder (`DARWIN_USER_CACHE_DIR`,
//! `/var/folders/../C/`), not the temporary one (`T`): the sandbox takes the
//! session's `TMPDIR` by its path when it starts, so whoever can rename an
//! entry of the folder above `amcr` until then could point that path, and
//! the write grant, elsewhere (review 18225). `T` is the writable temporary
//! folder of every Codex the operator starts outside Agent MCR, and of
//! sessions started before this build; `C` is writable by neither Codex
//! profile (measured with codex-cli 0.174 on 6 Dec 2026, with `TMPDIR` the
//! session's folder and with `TMPDIR` the shared `T`). The folder is made
//! through a checked handle of the root, and right before the spawn the
//! harness checks that its path still names that folder (`still_named`).
//! Both paths are the same length: 66 bytes with a session id (67 with
//! `TMPDIR`'s trailing `/`), which leaves 36 for the name of a Unix socket
//! below `TMPDIR` within macOS's 104 bytes with the NUL (28 for a tool that
//! spells `/var` as `/private/var`; review 18258).
//!
//! The folder belongs to one process: a restart or a resume is a new
//! session id and a new, empty folder. Agent MCR never removes, renames or
//! repairs it (owner's decision, MCR-243 comment 18323): it stays until the
//! operator removes it, also when the launch stopped before its spawn.

use std::io;
use std::path::{Path, PathBuf};

/// The folder below the per-user cache folder that holds the sessions'
/// (tests put it below their own folder)
#[cfg(any(target_os = "macos", test))]
pub const ROOT: &str = "amcr";

/// A session id as the runner takes it: 1 to 64 letters, digits, `-` or `_`
#[cfg(unix)]
fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `<per-user cache folder>/amcr`
#[cfg(target_os = "macos")]
pub fn root() -> io::Result<PathBuf> {
    Ok(cache()?.join(ROOT))
}

/// The per-user cache folder as macOS gives it to this user (`confstr`), by
/// that path (`/var/folders/..`) to keep it short. The fetch of a Work unit's
/// base has its folder there too (`git::fetch_branch`), beside `amcr`
#[cfg(target_os = "macos")]
pub fn cache() -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut buf = vec![0u8; 1024];
    // SAFETY: the buffer's length is passed; confstr writes at most that
    let n = unsafe { libc::confstr(libc::_CS_DARWIN_USER_CACHE_DIR, buf.as_mut_ptr().cast(), buf.len()) };
    if n == 0 || n > buf.len() {
        return Err(io::Error::other("the per-user cache folder is unknown"));
    }
    buf.truncate(n - 1);
    let cache = PathBuf::from(std::ffi::OsString::from_vec(buf));
    if !cache.is_absolute() || cache.components().any(|c| c == std::path::Component::ParentDir) || !cache.is_dir() {
        return Err(io::Error::other("the per-user cache folder is not an absolute folder"));
    }
    Ok(cache)
}

/// Makes `folder` if it is missing, 0700. Refuses a link and a folder of
/// another user or that others may enter
#[cfg(unix)]
pub fn private_folder(folder: &Path) -> io::Result<()> {
    held_folder(folder).map(drop)
}

/// Windows: below the app's own folder, which the user's profile protects
#[cfg(not(unix))]
pub fn private_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)
}

#[cfg(unix)]
fn held_folder(folder: &Path) -> io::Result<std::os::fd::OwnedFd> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().mode(0o700).create(folder) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    at::open_root(folder)
}

/// A session folder just made, held open; dropping it closes the handle and
/// leaves the folder where it is
#[cfg(unix)]
pub struct Made {
    folder: std::os::fd::OwnedFd,
    /// `root/id`, as the session's `TMPDIR` names it
    pub path: PathBuf,
}

#[cfg(unix)]
impl Made {
    /// Makes `root` (if missing) and `root/id`, new, 0700 and this user's,
    /// the second through the checked handle of the first. Refuses a root
    /// that is a link or that others may enter, and an id whose folder is
    /// already there.
    pub fn create(root: &Path, id: &str) -> io::Result<Self> {
        use std::os::fd::AsRawFd;
        if !valid(id) || !root.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let held = held_folder(root)?;
        let name = at::name(id)?;
        at::make_dir(held.as_raw_fd(), &name)?;
        let made = Self { folder: at::open_dir(held.as_raw_fd(), &name)?, path: root.join(id) };
        if !at::private(&at::stat(made.folder.as_raw_fd())?) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is not a private folder of this user", made.path.display())));
        }
        made.still_named()?;
        Ok(made)
    }

    /// The path still leads to the folder that was made, links followed as
    /// the sandbox follows them when it takes the path (review 18225)
    pub fn still_named(&self) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        let held = at::stat(self.folder.as_raw_fd())?;
        let named = at::stat_path(&self.path)?;
        if (named.st_dev, named.st_ino) != (held.st_dev, held.st_ino) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} no longer names the folder made for the session", self.path.display())));
        }
        Ok(())
    }
}

/// Only macOS has the per-user folders this guards
#[cfg(not(unix))]
pub struct Made {
    pub path: PathBuf,
}

#[cfg(not(unix))]
impl Made {
    pub fn create(_root: &Path, _id: &str) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn still_named(&self) -> io::Result<()> {
        Ok(())
    }
}

/// Work relative to a folder handle (`*at` calls); never by a path
#[cfg(unix)]
mod at {
    use std::ffi::{CStr, CString};
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::path::Path;

    fn result(rc: libc::c_int) -> io::Result<libc::c_int> {
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(rc)
        }
    }

    pub fn name(text: &str) -> io::Result<CString> {
        CString::new(text).map_err(|_| io::ErrorKind::InvalidInput.into())
    }

    /// A folder (not a link) of this user's that no one else may enter
    pub fn private(st: &libc::stat) -> bool {
        // SAFETY: geteuid has no preconditions
        let me = unsafe { libc::geteuid() };
        st.st_mode & libc::S_IFMT == libc::S_IFDIR && st.st_uid == me && st.st_mode & 0o077 == 0
    }

    /// The sessions' root or the fetch's, opened without following a link and checked
    pub fn open_root(path: &Path) -> io::Result<OwnedFd> {
        use std::os::unix::ffi::OsStrExt;
        let not_private = || io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is not a private folder of this user", path.display()));
        let text = CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let fd = match open_dir(libc::AT_FDCWD, &text) {
            Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) => return Err(not_private()),
            other => other?,
        };
        if !private(&stat(fd.as_raw_fd())?) {
            return Err(not_private());
        }
        Ok(fd)
    }

    /// `name` below `dir` as a folder, never through a link
    pub fn open_dir(dir: RawFd, name: &CStr) -> io::Result<OwnedFd> {
        // SAFETY: name is NUL-terminated; a returned descriptor is owned here
        let fd = result(unsafe { libc::openat(dir, name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) })?;
        // SAFETY: fd was just opened and is owned by nothing else
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    /// A new folder `name` below `dir`, 0700; one already there is an error
    pub fn make_dir(dir: RawFd, name: &CStr) -> io::Result<()> {
        // SAFETY: name is NUL-terminated
        result(unsafe { libc::mkdirat(dir, name.as_ptr(), 0o700) }).map(drop)
    }

    pub fn stat(fd: RawFd) -> io::Result<libc::stat> {
        let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: st is written by fstat when it succeeds
        result(unsafe { libc::fstat(fd, st.as_mut_ptr()) })?;
        // SAFETY: fstat succeeded
        Ok(unsafe { st.assume_init() })
    }

    /// What `path` leads to, every link followed
    pub fn stat_path(path: &Path) -> io::Result<libc::stat> {
        use std::os::unix::ffi::OsStrExt;
        let text = CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: text is NUL-terminated; st is written when stat succeeds
        result(unsafe { libc::stat(text.as_ptr(), st.as_mut_ptr()) })?;
        // SAFETY: stat succeeded
        Ok(unsafe { st.assume_init() })
    }
}

/// The `TMPDIR` value for a session folder: its path with the trailing `/`
/// macOS gives the per-user one, so `"${TMPDIR}name"` keeps working
pub fn env_value(folder: &Path) -> String {
    let mut text = folder.display().to_string();
    if !text.ends_with('/') {
        text.push('/');
    }
    text
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
    }

    fn set(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_session_folder_is_new_private_and_below_the_root() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join(ROOT);
        let made = Made::create(&root, "abc123").unwrap();
        assert_eq!(made.path, root.join("abc123"));
        assert_eq!((mode(&root), mode(&made.path)), (0o700, 0o700));
        assert_eq!(env_value(&made.path), format!("{}/", made.path.display()));
        // A second launch never takes a folder that is already there
        assert_eq!(Made::create(&root, "abc123").err().unwrap().kind(), io::ErrorKind::AlreadyExists);
        for id in ["", "..", "a/b", "../x", "a.ended", &"x".repeat(65)] {
            assert_eq!(Made::create(&root, id).err().unwrap().kind(), io::ErrorKind::InvalidInput, "{id}");
        }
        assert_eq!(Made::create(Path::new("relative"), "abc").err().unwrap().kind(), io::ErrorKind::InvalidInput);
    }

    /// Owner's decision (MCR-243 18323): nothing removes a session's
    /// folder. Dropped, as after a launch that stopped before its spawn or
    /// one that ran, it stays as it is, with what the session put in it
    #[test]
    fn a_session_folder_is_never_removed() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join(ROOT);
        let made = Made::create(&root, "one").unwrap();
        let path = made.path.clone();
        std::fs::write(path.join("file"), "x").unwrap();
        drop(made);
        assert_eq!(std::fs::read_to_string(path.join("file")).unwrap(), "x");
        assert_eq!(mode(&path), 0o700);
    }

    /// A root someone put in place before the harness (a link, or a folder
    /// others may enter) is refused, and nothing is made through it
    #[test]
    fn a_root_that_is_a_link_or_open_is_refused() {
        let fixture = tempfile::tempdir().unwrap();
        let elsewhere = fixture.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        set(&elsewhere, 0o700);
        let linked = fixture.path().join("linked");
        std::os::unix::fs::symlink(&elsewhere, &linked).unwrap();
        assert_eq!(Made::create(&linked, "abc").err().unwrap().kind(), io::ErrorKind::PermissionDenied);
        assert!(!elsewhere.join("abc").exists());
        let open = fixture.path().join("open");
        std::fs::create_dir(&open).unwrap();
        set(&open, 0o755);
        assert_eq!(Made::create(&open, "abc").err().unwrap().kind(), io::ErrorKind::PermissionDenied);
        assert!(!open.join("abc").exists());
    }

    /// Review 18225 (4): the path a session's TMPDIR names is checked to
    /// still lead to the folder that was made: a folder swapped for a link
    /// to another, or for another folder, is seen, and so is a root
    /// swapped. Dropping it afterwards removes nothing
    #[test]
    fn a_swapped_session_folder_is_seen_before_the_spawn() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join(ROOT);
        let outside = fixture.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let made = Made::create(&root, "one").unwrap();
        made.still_named().unwrap();
        let stash = fixture.path().join("stash");
        std::fs::rename(&made.path, &stash).unwrap();
        std::os::unix::fs::symlink(&outside, &made.path).unwrap();
        assert_eq!(made.still_named().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        std::fs::remove_file(&made.path).unwrap();
        std::fs::create_dir(&made.path).unwrap();
        assert_eq!(made.still_named().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        std::fs::remove_dir(&made.path).unwrap();
        std::fs::rename(&stash, &made.path).unwrap();
        made.still_named().unwrap();
        // The root swapped: the folder below the new one is not the one made
        let moved = fixture.path().join("moved");
        std::fs::rename(&root, &moved).unwrap();
        std::fs::create_dir_all(root.join("one")).unwrap();
        assert_eq!(made.still_named().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        drop(made);
        assert!(moved.join("one").is_dir() && root.join("one").is_dir() && outside.is_dir());
    }

    /// The root is the per-user cache folder's, by confstr, whatever
    /// `TMPDIR` the harness itself was given (only its path is asked)
    #[cfg(target_os = "macos")]
    #[test]
    fn the_root_is_below_the_per_user_cache_folder() {
        let root = root().unwrap();
        let cache = std::process::Command::new("/usr/bin/getconf").arg("DARWIN_USER_CACHE_DIR").output().unwrap();
        let cache = PathBuf::from(String::from_utf8(cache.stdout).unwrap().trim_end());
        assert_eq!(root, cache.join(ROOT));
        // Review 18258 (5): a Unix socket's path has at most 103 bytes (104
        // with its NUL). Below a session's TMPDIR, with its trailing `/`,
        // that leaves 36 for a name, 28 for a tool that spells `/var` as
        // `/private/var`; the socket check's probe binds one of 32 there
        // (`amcr-probe-<16>.sock`, `codex_sockets`), with the short spelling
        let session = env_value(&root.join("0123456789ab"));
        assert!(session.starts_with("/var/folders/"), "{session}");
        assert!(session.len() <= 67, "{session}");
        assert!(session.len() + 36 <= 103 && session.len() + "/private".len() + 28 <= 103, "{session}");
        assert!(session.len() + "amcr-probe-0123456789abcdef.sock".len() <= 103, "{session}");
    }
}
