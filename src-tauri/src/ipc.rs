//! Cross-platform Unix-domain socket aliases and private-file helpers.

use std::path::Path;

#[cfg(unix)]
pub use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};
#[cfg(windows)]
pub use uds_windows::{UnixListener as Listener, UnixStream as Stream};

/// Write `value` as one JSON line, compact JSON and `\n`, in ONE `write_all`
/// (MCR-337). `writeln!(w, "{value}")` gives the same bytes, but `Display`
/// for a `Value` writes each key, quote and escaped piece on its own, and on
/// an unbuffered socket each of those is a system call: a runner `list`
/// reply was thousands. Every JSON line built from a `Value` and sent on
/// a socket or pipe goes here. Lines already held as bytes (the stdio MCP
/// bridges' forwarded and replayed lines, `harness::bridge`'s own JSON-RPC
/// failure replies) are sent with one `write_all` of those bytes instead.
pub fn write_line<W: std::io::Write + ?Sized>(w: &mut W, value: &serde_json::Value) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line)
}

/// Where the tests put Unix sockets on Unix (MCR-162): short, because a
/// socket path holds about 100 bytes, and the one folder where a Codex session
/// under an auto-mode root may bind them (`agents::CODEX_SOCKETS`, the same
/// folder by its canonical macOS path). Elsewhere the system's temp folder.
#[cfg(all(test, unix))]
pub const TEST_SOCKETS: &str = "/tmp/agent-mcr-sockets";

/// The folder for a test's Unix sockets, created.
#[cfg(test)]
pub fn test_socket_base() -> std::path::PathBuf {
    #[cfg(unix)]
    let base = std::path::PathBuf::from(TEST_SOCKETS);
    #[cfg(not(unix))]
    let base = std::env::temp_dir();
    std::fs::create_dir_all(&base).expect("test socket folder");
    base
}

/// A folder named `name` below `test_socket_base`, not created.
#[cfg(test)]
pub fn test_socket_dir(name: &str) -> std::path::PathBuf {
    test_socket_base().join(name)
}

/// Two connected ends, made through a listener in `dir` (created), so no
/// test socket is named outside the test's own folder: on Windows
/// `Stream::pair` names one in the system's temp folder (MCR-407 review
/// round 7, P3-9)
#[cfg(test)]
pub fn test_pair(dir: &Path) -> (Stream, Stream) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    std::fs::create_dir_all(dir).expect("test socket folder");
    let path = dir.join(format!("pair-{}.sock", SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_file(&path);
    let listener = Listener::bind(&path).expect("pair listener");
    let one = Stream::connect(&path).expect("pair connect");
    let (other, _) = listener.accept().expect("pair accept");
    drop(listener);
    let _ = std::fs::remove_file(&path);
    (one, other)
}

/// What an exchange bounded by a deadline says when the time is up
pub const LATE: &str = "no answer in time";

/// `error` of a read or write with a time limit, as a person is told: a
/// limit that ran out is `LATE`. macOS's own words for that are "Resource
/// temporarily unavailable (os error 35)"
pub fn said(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => LATE.into(),
        _ => error.to_string(),
    }
}

/// A connection whose reads can be made to wait no longer than a time
/// (`read_line_by`, `read_buffered_line_by`). A trait so a test can stand in
/// a connection that refuses the setting
pub trait TimedRead: std::io::Read {
    /// Each read from now waits at most `left`
    fn wait_at_most(&self, left: std::time::Duration) -> std::io::Result<()>;
}

impl TimedRead for Stream {
    fn wait_at_most(&self, left: std::time::Duration) -> std::io::Result<()> {
        self.set_read_timeout(Some(left))
    }
}

/// Whether `error`, the answer to a read timeout's setting, is the one
/// macOS gives once the other end of the connection has gone (`EINVAL`: it
/// refuses socket options on a connection shut both ways). Its reads then
/// wait for nothing: they give what that end wrote before it went, then
/// the end (MCR-407 review round 9: a runner's hello is answered so,
/// `runner::ensure_unit`). Any other refusal, and this one elsewhere, is
/// an error: a read could otherwise wait for good (review round 10, P3-2)
fn the_other_end_went(error: &std::io::Error) -> bool {
    #[cfg(target_os = "macos")]
    return error.raw_os_error() == Some(libc::EINVAL);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = error;
        false
    }
}

/// `stream`'s reads made to wait at most `left`, or why they cannot be
fn wait_at_most(stream: &impl TimedRead, left: std::time::Duration) -> Result<(), String> {
    match stream.wait_at_most(left) {
        Err(e) if !the_other_end_went(&e) => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// One line from `stream`, read byte by byte so nothing after it is taken,
/// at most `most` bytes, and whole by `deadline`. Each read waits only for
/// what is left until then, so an answer that keeps coming a little at a
/// time ends at the deadline as one that never comes (MCR-407 review round
/// 7, P2-3). The line without its `\n`; `LATE` when the time is up. A
/// one-shot exchange that drops the connection after the line reads it a
/// buffer at a time instead (`read_buffered_line_by`, round 10, P3-7)
pub fn read_line_by(stream: &mut impl TimedRead, deadline: std::time::Instant, most: usize) -> Result<Vec<u8>, String> {
    use std::io::ErrorKind;
    let (mut line, mut byte) = (Vec::new(), [0u8; 1]);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(LATE.into());
        }
        wait_at_most(stream, left)?;
        match stream.read(&mut byte) {
            Ok(0) => return Err("the connection closed".into()),
            Ok(_) if byte[0] == b'\n' => return Ok(line),
            Ok(_) if line.len() >= most => return Err("the answer is too long".into()),
            Ok(_) => line.push(byte[0]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return Err(LATE.into()),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// `read_line_by` a buffer at a time, for a long answer (a replayed
/// `initialize`'s, up to `memory::MOST_INITIALIZE`) or a one-shot exchange
/// (a runner's hello): what comes after the line stays in `reader` for
/// whoever reads on (MCR-407 review round 8, P2-2)
pub fn read_buffered_line_by<S: TimedRead>(reader: &mut std::io::BufReader<S>, deadline: std::time::Instant, most: usize) -> Result<Vec<u8>, String> {
    use std::io::{BufRead, ErrorKind};
    let mut line = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(LATE.into());
        }
        wait_at_most(reader.get_ref(), left)?;
        let buffer = match reader.fill_buf() {
            Ok([]) => return Err("the connection closed".into()),
            Ok(buffer) => buffer,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return Err(LATE.into()),
            Err(e) => return Err(e.to_string()),
        };
        let (part, end) = match buffer.iter().position(|b| *b == b'\n') {
            Some(at) => (at, true),
            None => (buffer.len(), false),
        };
        if line.len() + part > most {
            return Err("the answer is too long".into());
        }
        line.extend_from_slice(&buffer[..part]);
        reader.consume(part + usize::from(end));
        if end {
            return Ok(line);
        }
    }
}

/// A connection to the socket at `path`, made by `deadline`. A blocking
/// connect has no time limit of its own: on Linux it waits on a listener
/// whose queue is full for as long as that listener stays (MCR-407 review
/// rounds 8 to 10, P2). This one does not block: one that has to wait is
/// asked again, each time by the path, until the deadline, so a service
/// that takes the path's place is reached by the next ask. macOS refuses
/// at once a connection to a full queue. The connection blocks again once
/// it is made
#[cfg(unix)]
pub fn connect_by(path: &Path, deadline: std::time::Instant) -> Result<Stream, String> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let late = || -> Result<std::time::Duration, String> {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { Err(LATE.into()) } else { Ok(left) }
    };
    let last = || std::io::Error::last_os_error();
    let (addr, len) = unix_address(path)?;
    // SAFETY: plain system calls on a descriptor this function owns
    let socket = unsafe {
        // Closed on exec from the start where the system can (as std's)
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0);
        if fd < 0 {
            return Err(last().to_string());
        }
        OwnedFd::from_raw_fd(fd)
    };
    let fd = socket.as_raw_fd();
    let flags = |nonblocking: bool| -> Result<(), String> {
        // SAFETY: `fd` is open for as long as `socket` is
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            let flags = if nonblocking { flags | libc::O_NONBLOCK } else { flags & !libc::O_NONBLOCK };
            if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags) < 0 || libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
                return Err(last().to_string());
            }
        }
        Ok(())
    };
    flags(true)?;
    // As std's sockets on macOS: a write to a gone peer is an error, not a signal
    #[cfg(target_vendor = "apple")]
    {
        let on: libc::c_int = 1;
        // SAFETY: `fd` is open; the option is an int
        if unsafe { libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_NOSIGPIPE, (&on as *const libc::c_int).cast(), std::mem::size_of::<libc::c_int>() as libc::socklen_t) } < 0 {
            return Err(last().to_string());
        }
    }
    loop {
        // SAFETY: `addr` is a `sockaddr_un` of `len` bytes
        if unsafe { libc::connect(fd, (&addr as *const libc::sockaddr_un).cast(), len) } == 0 {
            break;
        }
        let error = last();
        match error.raw_os_error() {
            Some(libc::EISCONN) => break,
            Some(libc::EINTR) => {}
            // Under way: wait until it is made or the deadline, then ask how it went
            Some(libc::EINPROGRESS | libc::EALREADY) => {
                let mut ready = libc::pollfd { fd, events: libc::POLLOUT, revents: 0 };
                let wait = late()?.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
                // SAFETY: one `pollfd`
                if unsafe { libc::poll(&mut ready, 1, wait) } > 0 {
                    let (mut failed, mut size): (libc::c_int, libc::socklen_t) = (0, std::mem::size_of::<libc::c_int>() as libc::socklen_t);
                    // SAFETY: `failed` is an int of `size` bytes
                    if unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_ERROR, (&mut failed as *mut libc::c_int).cast(), &mut size) } < 0 {
                        return Err(last().to_string());
                    }
                    if failed != 0 {
                        return Err(std::io::Error::from_raw_os_error(failed).to_string());
                    }
                }
            }
            // The listener's queue is full (Linux): asked again by the path, until the deadline
            Some(libc::EAGAIN) => std::thread::sleep(late()?.min(std::time::Duration::from_millis(10))),
            _ => return Err(error.to_string()),
        }
    }
    flags(false)?;
    Ok(Stream::from(socket))
}

/// `path` as a socket address, and its length
#[cfg(unix)]
fn unix_address(path: &Path) -> Result<(libc::sockaddr_un, libc::socklen_t), String> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: an all-zero `sockaddr_un` is a valid value
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if bytes.is_empty() || bytes.contains(&0) || bytes.len() >= addr.sun_path.len() {
        return Err(format!("{}: not a socket path this system takes", path.display()));
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (to, from) in addr.sun_path.iter_mut().zip(bytes) {
        *to = *from as libc::c_char;
    }
    Ok((addr, (std::mem::offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1) as libc::socklen_t))
}

/// A listener at `path` that never accepts, its queue full: a connect to
/// it waits on Linux, for as long as it stays, and is refused at once on
/// macOS. Dropped, it goes (the path stays)
#[cfg(all(test, unix))]
pub struct FullListener {
    _listener: std::os::fd::OwnedFd,
    _queued: Vec<Stream>,
}

/// A `FullListener` bound at `path`
#[cfg(all(test, unix))]
pub fn test_full_listener(path: &Path) -> FullListener {
    use std::os::fd::{FromRawFd, OwnedFd};
    let (addr, len) = unix_address(path).unwrap();
    // SAFETY: a socket this function owns, bound to `addr`, with a queue of one (macOS takes none for its most)
    let listener = unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0);
        assert!(fd >= 0, "{}", std::io::Error::last_os_error());
        let listener = OwnedFd::from_raw_fd(fd);
        assert_eq!(libc::bind(fd, (&addr as *const libc::sockaddr_un).cast(), len), 0, "{}", std::io::Error::last_os_error());
        assert_eq!(libc::listen(fd, 1), 0, "{}", std::io::Error::last_os_error());
        listener
    };
    let mut queued = Vec::new();
    while let Ok(stream) = connect_by(path, std::time::Instant::now() + std::time::Duration::from_millis(50)) {
        queued.push(stream);
        assert!(queued.len() < 64, "the queue does not fill");
    }
    FullListener { _listener: listener, _queued: queued }
}

/// A connection to the socket at `path`. Windows: a plain connect, which
/// has no deadline (accepted limit, `docs/architecture/agent-contract.md`)
#[cfg(windows)]
pub fn connect_by(path: &Path, _deadline: std::time::Instant) -> Result<Stream, String> {
    Stream::connect(path).map_err(|e| e.to_string())
}

/// `bytes` written to `stream` whole by `deadline`. The writes do not
/// block: a blocking write's time limit starts again each time the other
/// end takes a few bytes (macOS), so one that reads a little now and then
/// would hold it past the deadline (MCR-407 review round 8, P3-6)
pub fn write_by(stream: &mut Stream, bytes: &[u8], deadline: std::time::Instant) -> Result<(), String> {
    use std::io::{ErrorKind, Write};
    stream.set_nonblocking(true).map_err(|_| "the connection closed".to_string())?;
    let mut rest = bytes;
    let written = loop {
        if rest.is_empty() {
            break stream.flush().map_err(|e| e.to_string());
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break Err(LATE.into());
        }
        match stream.write(rest) {
            Ok(0) => break Err("the connection closed".into()),
            Ok(n) => rest = &rest[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            // Full: the other end has not taken enough yet
            Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(left.min(std::time::Duration::from_millis(1))),
            Err(e) => break Err(e.to_string()),
        }
    };
    let blocking = stream.set_nonblocking(false).map_err(|_| "the connection closed".to_string());
    written.and(blocking)
}

/// `value` as one JSON line, by `deadline` (`write_by`)
pub fn write_line_by(stream: &mut Stream, value: &serde_json::Value, deadline: std::time::Instant) -> Result<(), String> {
    let mut line = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    line.push(b'\n');
    write_by(stream, &line, deadline)
}

/// The connection without a time limit again, once an exchange bounded by
/// a deadline is over: what follows waits as long as a call takes
pub fn no_time_limit(stream: &Stream) -> Result<(), String> {
    stream.set_read_timeout(None).and_then(|_| stream.set_write_timeout(None)).map_err(|e| e.to_string())
}

/// Create `path` if needed and restrict it to the current user.
#[cfg(unix)]
pub fn private_dir(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())
}

/// Create `path` with a protected user-only DACL if missing, or verify it without repairing.
#[cfg(windows)]
pub fn private_dir(path: &Path) -> Result<(), String> {
    win::private_dir(path)
}

/// Restrict an existing file or socket to the current user.
#[cfg(unix)]
pub fn private_file(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())
}

/// Verify an existing file or socket has a protected user-only DACL, without repairing.
#[cfg(windows)]
pub fn private_file(path: &Path) -> Result<(), String> {
    win::private_file(path)
}

/// Whether `meta` (or `path` on Windows) describes a socket file.
#[cfg(unix)]
pub fn is_socket(_path: &Path, meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    meta.file_type().is_socket()
}

/// Whether `path` describes an AF_UNIX socket reparse point.
#[cfg(windows)]
pub fn is_socket(path: &Path, _meta: &std::fs::Metadata) -> bool {
    win::is_af_unix_socket(path)
}

#[cfg(windows)]
mod win {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE,
        HLOCAL, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::{
        GetNamedSecurityInfoW, SetEntriesInAclW, EXPLICIT_ACCESS_W, GRANT_ACCESS,
        NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        AclSizeInformation, EqualSid, GetAce, GetAclInformation, GetLengthSid,
        GetSecurityDescriptorControl, GetTokenInformation, InitializeSecurityDescriptor,
        IsValidSid, SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
        SetSecurityDescriptorOwner, TokenOwner, TokenUser, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
        ACL_SIZE_INFORMATION, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION,
        OBJECT_INHERIT_ACE, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SE_DACL_PROTECTED, TOKEN_INFORMATION_CLASS,
        TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateDirectoryW, FindClose, FindFirstFileW, FILE_ALL_ACCESS,
        FILE_ATTRIBUTE_REPARSE_POINT, WIN32_FIND_DATAW,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    const IO_REPARSE_TAG_AF_UNIX: u32 = 0x8000_0023;
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                // SAFETY: owned handle.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    struct LocalMem(HLOCAL);
    impl Drop for LocalMem {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: allocated by LocalAlloc / Win32 security APIs.
                unsafe {
                    LocalFree(self.0);
                }
            }
        }
    }

    fn to_wide(path: &Path) -> Vec<u16> {
        OsStr::new(path).encode_wide().chain(std::iter::once(0)).collect()
    }

    struct TokenSids {
        user: Vec<u8>,
        default_owner: Vec<u8>,
    }

    fn query_token_sid(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Result<Vec<u8>, String> {
        let mut needed: u32 = 0;
        // SAFETY: probing buffer size.
        unsafe { GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut needed) };
        if needed == 0 {
            return Err("Cannot query token SID size".into());
        }
        let mut buf = vec![0u8; needed as usize];
        // SAFETY: `buf` has `needed` bytes.
        if unsafe {
            GetTokenInformation(token, class, buf.as_mut_ptr().cast(), needed, &mut needed)
        } == 0
        {
            return Err("Cannot query token SID".into());
        }
        let sid = match class {
            c if c == TokenUser => {
                if (needed as usize) < std::mem::size_of::<TOKEN_USER>() {
                    return Err("Invalid token user buffer".into());
                }
                // SAFETY: `buf` holds a `TOKEN_USER` (read_unaligned avoids Vec<u8> alignment assumption).
                unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<TOKEN_USER>()) }.User.Sid
            }
            c if c == TokenOwner => {
                if (needed as usize) < std::mem::size_of::<TOKEN_OWNER>() {
                    return Err("Invalid token owner buffer".into());
                }
                // SAFETY: `buf` holds a `TOKEN_OWNER` (read_unaligned avoids Vec<u8> alignment assumption).
                unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<TOKEN_OWNER>()) }.Owner
            }
            _ => return Err("Unsupported token information class".into()),
        };
        // SAFETY: checking SID validity and length.
        if sid.is_null() || unsafe { IsValidSid(sid) } == 0 {
            return Err("Invalid token SID".into());
        }
        // SAFETY: `sid` is valid.
        let len = unsafe { GetLengthSid(sid) } as usize;
        // SAFETY: `sid` points to `len` readable bytes.
        Ok(unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), len) }.to_vec())
    }

    fn current_token_sids() -> Result<TokenSids, String> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: pseudo-handle for current process; `token` is valid for writes.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0
            || token.is_null()
        {
            return Err("Cannot open current process token".into());
        }
        let _token = Handle(token);
        Ok(TokenSids {
            user: query_token_sid(token, TokenUser)?,
            default_owner: query_token_sid(token, TokenOwner)?,
        })
    }

    pub fn is_af_unix_socket(path: &Path) -> bool {
        let wide = to_wide(path);
        // SAFETY: zeroed WIN32_FIND_DATAW is valid.
        let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        // SAFETY: `wide` is null-terminated; `data` is valid for writes.
        let h = unsafe { FindFirstFileW(wide.as_ptr(), &mut data) };
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        // SAFETY: valid find handle.
        unsafe { FindClose(h) };
        (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
            && data.dwReserved0 == IO_REPARSE_TAG_AF_UNIX
    }

    fn create_private_dir(path: &Path, sids: &mut TokenSids) -> Result<(), String> {
        let ea = EXPLICIT_ACCESS_W {
            grfAccessPermissions: FILE_ALL_ACCESS,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: std::ptr::null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_USER,
                ptstrName: sids.user.as_mut_ptr().cast(),
            },
        };
        let mut acl: *mut ACL = std::ptr::null_mut();
        // SAFETY: `ea` is valid; `acl` receives a LocalAlloc pointer.
        let rc = unsafe { SetEntriesInAclW(1, &ea, std::ptr::null(), &mut acl) };
        if rc != ERROR_SUCCESS || acl.is_null() {
            return Err(format!("{}: cannot build DACL (error {rc})", path.display()));
        }
        let _acl = LocalMem(acl.cast());

        // SAFETY: zeroed SECURITY_DESCRIPTOR buffer initialized via InitializeSecurityDescriptor.
        let mut sd: SECURITY_DESCRIPTOR = unsafe { std::mem::zeroed() };
        let sd_ptr: PSECURITY_DESCRIPTOR = (&mut sd as *mut SECURITY_DESCRIPTOR).cast();
        // SAFETY: `sd_ptr` points to a SECURITY_DESCRIPTOR buffer.
        if unsafe { InitializeSecurityDescriptor(sd_ptr, SECURITY_DESCRIPTOR_REVISION) } == 0 {
            return Err(format!("{}: cannot initialize security descriptor", path.display()));
        }
        // SAFETY: `sd_ptr` and `sids.user` are valid.
        if unsafe { SetSecurityDescriptorOwner(sd_ptr, sids.user.as_mut_ptr().cast(), 0) } == 0 {
            return Err(format!("{}: cannot set security descriptor owner", path.display()));
        }
        // SAFETY: `sd_ptr` and `acl` are valid.
        if unsafe { SetSecurityDescriptorDacl(sd_ptr, 1, acl, 0) } == 0 {
            return Err(format!("{}: cannot set security descriptor DACL", path.display()));
        }
        // SAFETY: `sd_ptr` is valid; mark DACL protected so nothing inherits from parent.
        if unsafe {
            SetSecurityDescriptorControl(sd_ptr, SE_DACL_PROTECTED, SE_DACL_PROTECTED)
        } == 0
        {
            return Err(format!("{}: cannot protect security descriptor DACL", path.display()));
        }

        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd_ptr,
            bInheritHandle: 0,
        };
        let wide = to_wide(path);
        // SAFETY: `wide` is null-terminated and `sa` is valid.
        if unsafe { CreateDirectoryW(wide.as_ptr(), &sa) } == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_ALREADY_EXISTS {
                return verify_private(path, true, sids);
            }
            return Err(format!("{}: cannot create directory (error {err})", path.display()));
        }
        Ok(())
    }

    fn verify_private(path: &Path, is_dir: bool, sids: &mut TokenSids) -> Result<(), String> {
        let meta = std::fs::symlink_metadata(path)
            .map_err(|e| format!("{}: cannot inspect metadata: {e}", path.display()))?;
        let attrs = meta.file_attributes();
        if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 && (is_dir || !is_af_unix_socket(path)) {
            return Err(format!("{}: refusing reparse point / symlink", path.display()));
        }
        if is_dir && !meta.is_dir() {
            return Err(format!("{}: expected a directory", path.display()));
        }
        if !is_dir && meta.is_dir() {
            return Err(format!("{}: expected a file or socket, found directory", path.display()));
        }

        let wide = to_wide(path);
        let mut owner: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `wide` is null-terminated; output pointers are valid for writes.
        let rc = unsafe {
            GetNamedSecurityInfoW(
                wide.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut sd,
            )
        };
        if rc != ERROR_SUCCESS || sd.is_null() {
            return Err(format!("{}: cannot read security descriptor (error {rc})", path.display()));
        }
        let _sd = LocalMem(sd);

        // SAFETY: checking owner SID validity and equality with current user or token's default owner.
        let owner_ok = !owner.is_null()
            && unsafe { IsValidSid(owner) } != 0
            && (unsafe { EqualSid(owner, sids.user.as_mut_ptr().cast()) } != 0
                || unsafe { EqualSid(owner, sids.default_owner.as_mut_ptr().cast()) } != 0);
        if !owner_ok {
            return Err(format!(
                "{}: owner is not the current user or token default owner",
                path.display()
            ));
        }

        let mut control: u16 = 0;
        let mut revision: u32 = 0;
        // SAFETY: `sd` is valid from GetNamedSecurityInfoW.
        if unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) } == 0 {
            return Err(format!("{}: cannot read security descriptor control", path.display()));
        }
        if is_dir && (control & SE_DACL_PROTECTED) == 0 {
            return Err(format!("{}: DACL is not protected", path.display()));
        }

        if dacl.is_null() {
            return Err(format!("{}: missing DACL (unrestricted)", path.display()));
        }
        let mut info = ACL_SIZE_INFORMATION {
            AceCount: 0,
            AclBytesInUse: 0,
            AclBytesFree: 0,
        };
        // SAFETY: `dacl` is valid; `info` matches AclSizeInformation.
        if unsafe {
            GetAclInformation(
                dacl,
                (&mut info as *mut ACL_SIZE_INFORMATION).cast(),
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        } == 0
        {
            return Err(format!("{}: cannot inspect DACL", path.display()));
        }
        let inherit_both = (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8;
        let mut has_inherit_ace = false;
        for i in 0..info.AceCount {
            let mut ace_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            // SAFETY: `i < info.AceCount`.
            if unsafe { GetAce(dacl, i, &mut ace_ptr) } == 0 || ace_ptr.is_null() {
                return Err(format!("{}: cannot read DACL ACE", path.display()));
            }
            // SAFETY: `ace_ptr` starts with `ACE_HEADER`.
            let header = unsafe { &*(ace_ptr.cast::<ACE_HEADER>()) };
            if header.AceType != ACCESS_ALLOWED_ACE_TYPE {
                return Err(format!("{}: unexpected ACE type {}", path.display(), header.AceType));
            }
            // SAFETY: `AceType == ACCESS_ALLOWED_ACE_TYPE`.
            let ace = unsafe { &*(ace_ptr.cast::<ACCESS_ALLOWED_ACE>()) };
            let sid = (&ace.SidStart as *const u32).cast_mut().cast();
            // SAFETY: `sid` is inside the ACE.
            if unsafe { IsValidSid(sid) } == 0
                || unsafe { EqualSid(sid, sids.user.as_mut_ptr().cast()) } == 0
            {
                return Err(format!("{}: DACL grants access to another principal", path.display()));
            }
            if (header.AceFlags & inherit_both) == inherit_both {
                has_inherit_ace = true;
            }
        }
        if is_dir && !has_inherit_ace {
            return Err(format!("{}: directory DACL missing OI|CI inheritance flags", path.display()));
        }
        Ok(())
    }

    pub fn private_dir(path: &Path) -> Result<(), String> {
        let mut sids = current_token_sids()?;
        if std::fs::symlink_metadata(path).is_ok() {
            return verify_private(path, true, &mut sids);
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && std::fs::symlink_metadata(parent).is_err() {
                private_dir(parent)?;
            }
        }
        create_private_dir(path, &mut sids)
    }

    pub fn private_file(path: &Path) -> Result<(), String> {
        let mut sids = current_token_sids()?;
        verify_private(path, false, &mut sids)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::Security::Authorization::SetNamedSecurityInfoW;
        use windows_sys::Win32::Security::{
            CONTAINER_INHERIT_ACE, OBJECT_INHERIT_ACE, WELL_KNOWN_SID_TYPE,
        };
        use windows_sys::Win32::Security::{CreateWellKnownSid, WinWorldSid};

        fn temp_root(name: &str) -> std::path::PathBuf {
            let p = std::env::temp_dir().join(format!("mcr-w3-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            p
        }

        #[test]
        fn new_private_dir_has_protected_user_only_dacl_and_file_inherits() {
            let dir = temp_root("ok");
            private_dir(&dir).unwrap();

            let mut sids = current_token_sids().unwrap();
            let wide = to_wide(&dir);
            let mut owner: *mut std::ffi::c_void = std::ptr::null_mut();
            let mut dacl: *mut ACL = std::ptr::null_mut();
            let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            let rc = unsafe {
                GetNamedSecurityInfoW(
                    wide.as_ptr(),
                    SE_FILE_OBJECT,
                    OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                    &mut owner,
                    std::ptr::null_mut(),
                    &mut dacl,
                    std::ptr::null_mut(),
                    &mut sd,
                )
            };
            assert_eq!(rc, ERROR_SUCCESS);
            let _sd = LocalMem(sd);
            assert_ne!(unsafe { EqualSid(owner, sids.user.as_mut_ptr().cast()) }, 0);
            let mut control: u16 = 0;
            let mut rev: u32 = 0;
            assert_ne!(unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut rev) }, 0);
            assert_ne!(control & SE_DACL_PROTECTED, 0);

            let mut info = ACL_SIZE_INFORMATION { AceCount: 0, AclBytesInUse: 0, AclBytesFree: 0 };
            assert_ne!(
                unsafe {
                    GetAclInformation(
                        dacl,
                        (&mut info as *mut ACL_SIZE_INFORMATION).cast(),
                        std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                        AclSizeInformation,
                    )
                },
                0
            );
            assert_eq!(info.AceCount, 1);
            let mut ace_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            assert_ne!(unsafe { GetAce(dacl, 0, &mut ace_ptr) }, 0);
            let header = unsafe { &*(ace_ptr.cast::<ACE_HEADER>()) };
            assert_eq!(header.AceType, ACCESS_ALLOWED_ACE_TYPE);
            assert_ne!(header.AceFlags & OBJECT_INHERIT_ACE as u8, 0);
            assert_ne!(header.AceFlags & CONTAINER_INHERIT_ACE as u8, 0);

            let child = dir.join("secret.txt");
            std::fs::write(&child, b"ok").unwrap();
            private_file(&child).unwrap();

            // Owner = another SID is refused.
            let mut world_sid = vec![0u8; 68];
            let mut world_len = world_sid.len() as u32;
            assert_ne!(
                unsafe {
                    CreateWellKnownSid(
                        WinWorldSid,
                        std::ptr::null_mut(),
                        world_sid.as_mut_ptr().cast(),
                        &mut world_len,
                    )
                },
                0
            );
            world_sid.truncate(world_len as usize);
            let mut foreign = TokenSids {
                user: world_sid.clone(),
                default_owner: world_sid,
            };
            assert!(verify_private(&dir, true, &mut foreign).is_err());
            assert!(verify_private(&child, false, &mut foreign).is_err());

            // Owner = token default owner (even if different from user) is accepted when DACL matches user.
            let mut default_only = TokenSids {
                user: sids.user.clone(),
                default_owner: sids.default_owner.clone(),
            };
            assert!(verify_private(&child, false, &mut default_only).is_ok());
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn existing_dir_with_extra_ace_or_junction_is_refused_not_repaired() {
            let dir = temp_root("extra-ace");
            private_dir(&dir).unwrap();

            // Add Everyone (World) read ACE and verify private_dir refuses it without repairing.
            let mut world_sid = vec![0u8; 68];
            let mut len = world_sid.len() as u32;
            let world_type: WELL_KNOWN_SID_TYPE = WinWorldSid;
            assert_ne!(
                unsafe { CreateWellKnownSid(world_type, std::ptr::null_mut(), world_sid.as_mut_ptr().cast(), &mut len) },
                0
            );
            let mut user_sid = current_token_sids().unwrap().user;
            let no_inherit = temp_root("no-inherit");
            private_dir(&no_inherit).unwrap();
            let ea_no_inherit = EXPLICIT_ACCESS_W {
                grfAccessPermissions: FILE_ALL_ACCESS,
                grfAccessMode: GRANT_ACCESS,
                grfInheritance: 0,
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: std::ptr::null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_USER,
                    ptstrName: user_sid.as_mut_ptr().cast(),
                },
            };
            let mut no_inherit_acl: *mut ACL = std::ptr::null_mut();
            assert_eq!(unsafe { SetEntriesInAclW(1, &ea_no_inherit, std::ptr::null(), &mut no_inherit_acl) }, ERROR_SUCCESS);
            let _no_inherit_guard = LocalMem(no_inherit_acl.cast());
            let mut no_inherit_wide = to_wide(&no_inherit);
            assert_eq!(
                unsafe {
                    SetNamedSecurityInfoW(
                        no_inherit_wide.as_mut_ptr(),
                        SE_FILE_OBJECT,
                        DACL_SECURITY_INFORMATION,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        no_inherit_acl,
                        std::ptr::null_mut(),
                    )
                },
                ERROR_SUCCESS
            );
            assert!(private_dir(&no_inherit).is_err());
            let _ = std::fs::remove_dir_all(&no_inherit);

            let eas = [
                EXPLICIT_ACCESS_W {
                    grfAccessPermissions: FILE_ALL_ACCESS,
                    grfAccessMode: GRANT_ACCESS,
                    grfInheritance: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
                    Trustee: TRUSTEE_W {
                        pMultipleTrustee: std::ptr::null_mut(),
                        MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                        TrusteeForm: TRUSTEE_IS_SID,
                        TrusteeType: TRUSTEE_IS_USER,
                        ptstrName: user_sid.as_mut_ptr().cast(),
                    },
                },
                EXPLICIT_ACCESS_W {
                    grfAccessPermissions: windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_READ,
                    grfAccessMode: GRANT_ACCESS,
                    grfInheritance: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
                    Trustee: TRUSTEE_W {
                        pMultipleTrustee: std::ptr::null_mut(),
                        MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                        TrusteeForm: TRUSTEE_IS_SID,
                        TrusteeType: windows_sys::Win32::Security::Authorization::TRUSTEE_IS_WELL_KNOWN_GROUP,
                        ptstrName: world_sid.as_mut_ptr().cast(),
                    },
                },
            ];
            let mut new_acl: *mut ACL = std::ptr::null_mut();
            assert_eq!(unsafe { SetEntriesInAclW(2, eas.as_ptr(), std::ptr::null(), &mut new_acl) }, ERROR_SUCCESS);
            let _acl = LocalMem(new_acl.cast());
            let mut wide = to_wide(&dir);
            assert_eq!(
                unsafe {
                    SetNamedSecurityInfoW(
                        wide.as_mut_ptr(),
                        SE_FILE_OBJECT,
                        DACL_SECURITY_INFORMATION,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        new_acl,
                        std::ptr::null_mut(),
                    )
                },
                ERROR_SUCCESS
            );
            assert!(private_dir(&dir).is_err());
            // Must not repair: a second call still refuses.
            assert!(private_dir(&dir).is_err());
            let _ = std::fs::remove_dir_all(&dir);

            // Junction / symlink check
            let target = temp_root("junc-target");
            let link = temp_root("junc-link");
            private_dir(&target).unwrap();
            if std::os::windows::fs::symlink_dir(&target, &link).is_ok() {
                assert!(private_dir(&link).is_err());
                let _ = std::fs::remove_dir(&link);
            }
            let _ = std::fs::remove_dir_all(&target);
        }
    }
}

#[cfg(test)]
mod write_line_tests {
    use super::write_line;
    use serde_json::{json, Value};

    /// Counts the `write` calls a writer gets and keeps every byte.
    #[derive(Default)]
    struct Counting {
        writes: usize,
        bytes: Vec<u8>,
    }

    impl std::io::Write for Counting {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.writes += 1;
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// MCR-337: the bytes are those `writeln!(w, "{value}")` wrote, and they
    /// leave in one `write`, where `writeln!` made one per JSON fragment.
    #[test]
    fn a_json_line_is_the_bytes_writeln_gave_in_one_write() {
        let values: Vec<Value> = vec![
            json!({}),
            json!([]),
            json!(null),
            json!(true),
            json!("plain"),
            json!(0),
            json!(-17),
            json!(u64::MAX),
            json!(i64::MIN),
            json!(1.5),
            json!(1e300),
            json!(-0.0),
            json!(0.1),
            json!({"quote": "say \"hi\"", "backslash": "C:\\dir\\", "slash": "a/b"}),
            json!({"control": "\u{0}\u{1}\u{7}\u{8}\t\n\u{b}\u{c}\r\u{1b}[31m\u{1f}\u{7f}"}),
            json!({"non-ASCII": "Grüße, café, 日本語, emoji 🚀, \u{2028}\u{2029}, \u{feff}, \u{85}"}),
            json!({"ключ ü": ["é", {"深い": {"nested": [1, [2, [3, {"x": null}]]]}}]}),
            json!({"sessions": [{"id": "a", "argv": ["/bin/sh", "-c", "echo 'x' \"y\""], "cols": 80, "rows": 24, "exit": null, "meta": {"title": "✳ Claude Code"}}]}),
        ];
        for value in &values {
            let mut old = Counting::default();
            std::io::Write::write_fmt(&mut old, format_args!("{value}\n")).unwrap();
            let mut new = Counting::default();
            write_line(&mut new, value).unwrap();
            assert_eq!(new.bytes, format!("{value}\n").into_bytes(), "{value}");
            assert_eq!(new.bytes, old.bytes, "{value}");
            assert_eq!(new.writes, 1, "{value}");
        }
        // What the change is for: a reply with many keys and strings took many writes
        let mut old = Counting::default();
        std::io::Write::write_fmt(&mut old, format_args!("{}\n", values[17])).unwrap();
        assert!(old.writes > 20, "writeln! wrote {} times", old.writes);
    }

    /// A write error comes back as it came from the writer.
    #[test]
    fn a_write_error_is_returned() {
        struct Broken;
        impl std::io::Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "gone"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let error = write_line(&mut Broken, &json!({"ok": true})).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }
}

#[cfg(test)]
mod deadline_tests {
    use super::*;
    use std::io::{BufReader, Read, Write};
    use std::time::{Duration, Instant};

    /// `f`'s answer, or none when it has not come within `bound`, so a
    /// regression fails its test instead of hanging it
    fn in_time<T: Send + 'static>(bound: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = done.send(f()); });
        answer.recv_timeout(bound).ok()
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = test_socket_dir(&format!("mcr-{name}-{}-{}", std::process::id(), crate::runner::random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// MCR-407 review round 9 and round 10, P3-2: what the other end wrote
    /// before it went is read whole, by both readers, though macOS refuses a
    /// time limit on such a connection; then the end
    #[test]
    fn lines_written_before_the_other_end_went_are_read() {
        let dir = folder("gone");
        let (mut ours, mut theirs) = test_pair(&dir);
        theirs.write_all(b"one\ntwo\n").unwrap();
        drop(theirs);
        // The premise, where it holds: the setting is refused as `the_other_end_went` says
        #[cfg(target_os = "macos")]
        {
            let refused = in_time(Duration::from_secs(5), {
                let ours = ours.try_clone().unwrap();
                move || ours.set_read_timeout(Some(Duration::from_secs(1)))
            });
            assert!(refused.expect("the setting answers").is_err_and(|e| the_other_end_went(&e)));
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut probe = ours.try_clone().unwrap();
        let read = in_time(Duration::from_secs(10), move || {
            let first = read_line_by(&mut probe, deadline, 64);
            let mut reader = BufReader::new(probe);
            (first, read_buffered_line_by(&mut reader, deadline, 64), read_buffered_line_by(&mut reader, deadline, 64))
        })
        .expect("the reads end");
        assert_eq!(read, (Ok(b"one".to_vec()), Ok(b"two".to_vec()), Err("the connection closed".to_string())));
        assert_eq!(ours.read(&mut [0u8; 1]).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A connection that refuses its time limit for `refusal`, while its
    /// other end is there: a read on it would wait for good
    struct Refusing {
        refusal: i32,
        reads: usize,
        data: std::io::Cursor<Vec<u8>>,
    }

    impl Read for Refusing {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.reads += 1;
            self.data.read(buf)
        }
    }

    impl TimedRead for Refusing {
        fn wait_at_most(&self, _: Duration) -> std::io::Result<()> {
            Err(std::io::Error::from_raw_os_error(self.refusal))
        }
    }

    /// Review round 10, P3-2: a time limit refused on an open connection for
    /// any reason but the one macOS gives once the other end went is an
    /// error, from both readers, and nothing is read; that one is read on
    /// (macOS only)
    #[test]
    fn a_time_limit_refused_on_an_open_connection_is_an_error() {
        let deadline = Instant::now() + Duration::from_secs(5);
        let refusing = |refusal| Refusing { refusal, reads: 0, data: std::io::Cursor::new(b"line\n".to_vec()) };
        for refusal in [libc::EPERM, libc::EACCES, libc::EBADF] {
            let mut stream = refusing(refusal);
            let why = read_line_by(&mut stream, deadline, 64).unwrap_err();
            assert_eq!(why, std::io::Error::from_raw_os_error(refusal).to_string());
            assert_eq!(stream.reads, 0, "{why}");
            let mut reader = BufReader::new(refusing(refusal));
            assert_eq!(read_buffered_line_by(&mut reader, deadline, 64).unwrap_err(), why);
            assert_eq!(reader.get_ref().reads, 0, "{why}");
        }
        let gone = (read_line_by(&mut refusing(libc::EINVAL), deadline, 64), read_buffered_line_by(&mut BufReader::new(refusing(libc::EINVAL)), deadline, 64));
        if cfg!(target_os = "macos") {
            assert_eq!(gone, (Ok(b"line".to_vec()), Ok(b"line".to_vec())));
        } else {
            assert!(gone.0.is_err() && gone.1.is_err(), "{gone:?}");
        }
    }

    /// Review round 10, P2-2: a connect to a listener whose queue is full
    /// ends by its deadline (Linux: it would wait for as long as that
    /// listener stays; macOS refuses it at once), and once a listener that
    /// accepts takes the path's place, the next connect reaches it. On
    /// Linux a connect under way reaches it too, before its deadline
    #[test]
    #[cfg(unix)]
    fn a_connect_to_a_full_queue_ends_by_its_deadline() {
        let dir = folder("full");
        let path = dir.join("h.sock");
        let full = test_full_listener(&path);
        let (p, started) = (path.clone(), Instant::now());
        let told = in_time(Duration::from_secs(5), move || connect_by(&p, Instant::now() + Duration::from_millis(300))).expect("the connect still waits on the full listener");
        assert!(told.is_err(), "connected to a full queue");
        assert!(started.elapsed() < Duration::from_secs(2), "past the deadline: {:?}", started.elapsed());

        // Under way while the path changes hands (Linux; macOS refused it at once)
        let p = path.clone();
        let waiting = std::thread::spawn(move || connect_by(&p, Instant::now() + Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(300));
        std::fs::remove_file(&path).unwrap();
        let accepting = Listener::bind(&path).unwrap();
        let under_way = waiting.join().unwrap();
        if cfg!(target_os = "linux") {
            assert!(under_way.is_ok(), "{under_way:?}");
            accepting.accept().unwrap();
        }
        let reached = connect_by(&path, Instant::now() + Duration::from_secs(2)).expect("the new listener is reached");
        // A blocking connection, closed on exec, as `Stream::connect` gives
        use std::os::fd::AsRawFd;
        // SAFETY: reads the flags of an open descriptor
        let (status, descriptor) = unsafe { (libc::fcntl(reached.as_raw_fd(), libc::F_GETFL), libc::fcntl(reached.as_raw_fd(), libc::F_GETFD)) };
        assert_eq!(status & libc::O_NONBLOCK, 0);
        assert_ne!(descriptor & libc::FD_CLOEXEC, 0);
        let (mut theirs, _) = accepting.accept().unwrap();
        theirs.write_all(b"x\n").unwrap();
        let mut read = BufReader::new(reached);
        assert_eq!(read_buffered_line_by(&mut read, Instant::now() + Duration::from_secs(2), 8).unwrap(), b"x");
        drop(full);
        let why = connect_by(&dir.join("none.sock"), Instant::now() + Duration::from_secs(1)).unwrap_err();
        assert_eq!(why, std::io::Error::from_raw_os_error(libc::ENOENT).to_string());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
