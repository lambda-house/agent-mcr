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

/// One line from `stream`, read byte by byte so nothing after it is taken,
/// at most `most` bytes, and whole by `deadline`. Each read waits only for
/// what is left until then, so an answer that keeps coming a little at a
/// time ends at the deadline as one that never comes (MCR-407 review round
/// 7, P2-3). The line without its `\n`; `LATE` when the time is up
pub fn read_line_by(stream: &mut Stream, deadline: std::time::Instant, most: usize) -> Result<Vec<u8>, String> {
    use std::io::{ErrorKind, Read};
    let (mut line, mut byte) = (Vec::new(), [0u8; 1]);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(LATE.into());
        }
        // A connection whose other end has gone may refuse the setting
        // (macOS): its read waits for nothing, and gives what that end wrote
        // before it went, then the end (MCR-407 review round 9: a runner's
        // hello is answered so, `runner::ensure_unit`)
        let _ = stream.set_read_timeout(Some(left));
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
/// `initialize`'s, up to `memory::MOST_INITIALIZE`): what comes after the
/// line stays in `reader` for whoever reads on (MCR-407 review round 8, P2-2)
pub fn read_buffered_line_by(reader: &mut std::io::BufReader<Stream>, deadline: std::time::Instant, most: usize) -> Result<Vec<u8>, String> {
    use std::io::{BufRead, ErrorKind};
    let mut line = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(LATE.into());
        }
        // Refused once the other end has gone, whose reads wait for nothing (`read_line_by`)
        let _ = reader.get_ref().set_read_timeout(Some(left));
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

/// One caller's call that has no deadline of its own (a blocking connect),
/// waited for no longer than a deadline (`by`), with at most one running:
/// a call still running when the time is up is not started again, and the
/// next `by` waits for that one and takes its answer. A bridge that retries
/// keeps one of these per connector, so its retries never pile up threads
/// or sockets (MCR-407 review rounds 8 and 9, P2-3)
pub struct InFlight<T>(std::sync::Mutex<Option<std::sync::mpsc::Receiver<Result<T, String>>>>);

impl<T> Default for InFlight<T> {
    fn default() -> Self {
        Self(std::sync::Mutex::new(None))
    }
}

impl<T: Send + 'static> InFlight<T> {
    /// `call`'s answer, or the answer of the call still running from an
    /// earlier `by`, if it comes by `deadline`; `call` runs on a thread of
    /// its own only when none is running
    pub fn by(&self, deadline: std::time::Instant, call: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        use std::sync::mpsc::RecvTimeoutError;
        let mut running = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let answer = running.take().unwrap_or_else(|| {
            let (done, answer) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = done.send(call());
            });
            answer
        });
        match answer.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => {
                *running = Some(answer);
                Err(LATE.into())
            }
            Err(RecvTimeoutError::Disconnected) => Err("the call failed".into()),
        }
    }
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
