//! A program run with a deadline that covers its output too (Unix only).
//! The Codex socket check (MCR-162) and the welcome card's agent check
//! (MCR-251 S2) both run the person's login shell, whose startup files may
//! leave a child behind that holds the pipe open or never ends: here the
//! program runs in a process group of its own, which is killed when the
//! leader ends or the time is up, and no thread is left waiting on a pipe.

use std::path::Path;
use std::time::{Duration, Instant};

/// Why a run gave nothing: callers turn these into their own fixed words
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The program could not be started
    NotStarted,
    /// The deadline came first; the whole group was killed. `out` is what
    /// stdout gave before that: a caller that trusts only whole lines it can
    /// recognise may still use them, any other caller ignores it
    Timeout { out: String },
}

/// What a run printed on stdout, at most `max_output` bytes, and whether
/// its leader exited with success
#[derive(Debug)]
pub struct Ran {
    // Read only by codex_sockets, a macOS module
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub success: bool,
    pub out: String,
}

/// Runs `argv` in a process group of its own and gives up at `until`,
/// output included: the group is killed when the leader ends or the time is
/// up, and nothing is left waiting on a pipe a descendant keeps open
pub fn run(argv: &[String], cwd: Option<&Path>, env: &[(String, String)], until: Instant, max_output: usize) -> Result<Ran, Fault> {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let (program, args) = argv.split_first().ok_or(Fault::NotStarted)?;
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0);
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    command.envs(env.iter().map(|(k, v)| (k, v)));
    let mut child = command.spawn().map_err(|_| Fault::NotStarted)?;
    let group = child.id() as libc::pid_t;
    let kill_group = || {
        // SAFETY: killpg has no memory preconditions; the leader is not yet
        // reaped, so the group id is still this one
        unsafe { libc::killpg(group, libc::SIGKILL) };
    };
    let Some(mut stdout) = child.stdout.take() else {
        kill_group();
        let _ = child.wait();
        return Err(Fault::NotStarted);
    };
    let fd = stdout.as_raw_fd();
    // SAFETY: fd is the open read end of the pipe owned by `stdout`
    unsafe { libc::fcntl(fd, libc::F_SETFL, libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK) };
    let mut out = Vec::new();
    let (mut eof, mut ended) = (false, false);
    while !(eof && ended) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            kill_group();
            let _ = child.wait();
            return Err(Fault::Timeout { out: String::from_utf8_lossy(&out).into_owned() });
        }
        if !eof {
            let mut poll = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            let wait = left.min(Duration::from_millis(20)).as_millis() as libc::c_int;
            // SAFETY: one valid pollfd for the duration of the call
            unsafe { libc::poll(&mut poll, 1, wait) };
            let mut chunk = [0u8; 4096];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) if out.len() + n <= max_output => out.extend_from_slice(&chunk[..n]),
                    Ok(_) => {
                        eof = true;
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        eof = true;
                        break;
                    }
                }
            }
        } else {
            std::thread::sleep(left.min(Duration::from_millis(10)));
        }
        if !ended && leader_ended(group) {
            // What it left behind goes with it, so the pipe closes
            ended = true;
            kill_group();
        }
    }
    kill_group();
    let success = child.wait().map(|s| s.success()).unwrap_or(false);
    Ok(Ran { success, out: String::from_utf8_lossy(&out).into_owned() })
}

/// Whether the process `pid` has ended, without reaping it
fn leader_ended(pid: libc::pid_t) -> bool {
    // SAFETY: a zeroed siginfo_t is a valid out parameter for waitid
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: waitid writes only into `info`; WNOWAIT leaves the child unreaped
    let r = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) };
    r == 0 && waited_pid(&info) == pid
}

/// The pid `waitid` reported: a field on macOS, an accessor of the union on Linux
#[cfg(target_os = "linux")]
fn waited_pid(info: &libc::siginfo_t) -> libc::pid_t {
    // SAFETY: waitid with WEXITED filled the SIGCHLD part of the union (or left it zeroed)
    unsafe { info.si_pid() }
}

#[cfg(not(target_os = "linux"))]
fn waited_pid(info: &libc::siginfo_t) -> libc::pid_t {
    info.si_pid
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = 64 * 1024;

    /// The deadline holds for the output too: a descendant that keeps the
    /// pipe open after its leader ended is killed with the group, and one
    /// that outlives the deadline is cut off at it
    #[test]
    fn the_deadline_covers_output_and_the_whole_group() {
        let sh = |script: &str| vec!["/bin/sh".to_owned(), "-c".to_owned(), script.to_owned()];
        let started = Instant::now();
        let ran = run(&sh("echo one; sleep 30 & exit 0"), None, &[], Instant::now() + Duration::from_secs(2), MAX).unwrap();
        assert!(ran.success && ran.out == "one\n" && started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        let started = Instant::now();
        assert_eq!(run(&sh("sleep 30"), None, &[], Instant::now() + Duration::from_millis(300), MAX).err(), Some(Fault::Timeout { out: String::new() }));
        // What came before the deadline comes with the fault
        assert_eq!(run(&sh("echo early; sleep 30"), None, &[], Instant::now() + Duration::from_millis(500), MAX).err(), Some(Fault::Timeout { out: "early\n".to_owned() }));
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        // The environment and folder are the session's
        let dir = tempfile::tempdir().unwrap();
        let ran = run(&sh("echo \"$AGENT_MCR_PROFILE $TERM\"; pwd -P"), Some(dir.path()), &[("AGENT_MCR_PROFILE".into(), "codex".into()), ("TERM".into(), "xterm-256color".into())], Instant::now() + Duration::from_secs(2), MAX).unwrap();
        assert_eq!(ran.out, format!("codex xterm-256color\n{}\n", dunce::canonicalize(dir.path()).unwrap().display()));
        assert_eq!(run(&["/nonexistent/program".to_owned()], None, &[], Instant::now() + Duration::from_secs(1), MAX).err(), Some(Fault::NotStarted));
    }

    /// Output past the limit is not kept, and the run still ends
    #[test]
    fn output_past_the_limit_is_cut() {
        let sh = |script: &str| vec!["/bin/sh".to_owned(), "-c".to_owned(), script.to_owned()];
        let ran = run(&sh("i=0; while [ $i -lt 100 ]; do echo 0123456789; i=$((i+1)); done"), None, &[], Instant::now() + Duration::from_secs(2), 55).unwrap();
        assert!(ran.out.len() <= 55, "{}", ran.out.len());
    }
}
