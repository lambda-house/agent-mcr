//! The ladder gate (MCR-407, review rounds 2 to 4): no client of this build
//! sends a launch to a harness service from before the ladder.
//!
//! A service whose `hello` does not name the ladder (`envelope::LADDER`) is
//! from an earlier build: it would start sessions without the guards this
//! version's lines carry. The owner's decision (round 4): such a service is
//! sent no request that can start or restart a session at all, whatever
//! its agent, role or adapter, Codex, Pi and a shell included, and the
//! caller is told to restart the harness service (`REFUSAL`). The requests
//! that can (`launch_of`):
//!
//! - control: `create` (bare, from a role, a resume), `restart`, `supervisor`;
//! - an agent's tools: `executor_create`;
//! - the Supervisor's tools: `session_create` (also a resume), `session_restart`.
//!
//! The runner restart (`runner_restart`) is not gated: it is the way out of
//! a stuck runner, after the person's confirmation (accepted gap, round 2).
//!
//! The decision belongs to the connection that carries the request: its
//! `hello` is asked on that very connection before anything else
//! (`hello_on`), and a reconnect asks again, so a service that answered
//! for one connection never admits a launch written to another (round 4,
//! P1-1). Every service since MCR-330 answers `hello` from any caller and
//! then takes the connection's first word as before; an earlier one that
//! refuses the `hello` names no ladder.

use crate::agents::envelope::LADDER;
use crate::ipc::{self, Stream};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::time::Duration;

/// The kind of connection a request goes over to the service
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channel {
    /// The app's control requests (`harness::call`)
    Control,
    /// A hosted agent's harness tools (`op: agent`)
    Agent,
    /// The Supervisor's tools (`op: supervise`)
    Supervise,
    /// The memory server: starts nothing
    Memory,
}

impl Channel {
    /// The first word of an MCP connection of this kind
    pub fn op(self) -> &'static str {
        match self {
            Channel::Control => "",
            Channel::Agent => "agent",
            Channel::Supervise => "supervise",
            Channel::Memory => "memory",
        }
    }
}

/// What a caller is told for a launch a service before the ladder would run
pub const REFUSAL: &str = "Restart the harness service: the running one is from an earlier build, and Agent MCR starts or restarts no session through it, as it would start them without the protections of this version. Settings → Harnesses → Background processes says why it was not updated; quitting Agent MCR and opening it again tries once more.";

/// Whether `req` on `channel` can start or restart a session: the full list
pub fn launch_of(channel: Channel, req: &Value) -> bool {
    let tool = || if req["method"] == "tools/call" { req["params"]["name"].as_str().unwrap_or("") } else { "" };
    match channel {
        Channel::Control => matches!(req["op"].as_str(), Some("create" | "restart" | "supervisor")),
        Channel::Agent => tool() == "executor_create",
        Channel::Supervise => matches!(tool(), "session_create" | "session_restart"),
        Channel::Memory => false,
    }
}

/// Whether a service's `hello` answer names the ladder
pub fn ladder_of(hello: &Value) -> bool {
    hello["ladder"].as_u64().is_some_and(|n| n >= u64::from(LADDER))
}

/// The gate itself: `req` may go over a connection whose service answered
/// `ladder` (true: it named the ladder) unless it is a launch and that
/// service did not
pub fn admit(channel: Channel, req: &Value, ladder: bool) -> Result<(), String> {
    if launch_of(channel, req) && !ladder {
        return Err(REFUSAL.into());
    }
    Ok(())
}

/// The longest `hello` answer read
const MOST_HELLO: u64 = 64 * 1024;

/// Asks `hello` on `stream`, the connection the requests will go over, and
/// reads its one-line answer byte by byte, so nothing after it is taken
/// from the connection. Whether it names the ladder; an answer that is not
/// one (an error, a refusal of an earlier build) names none
pub fn hello_on(stream: &mut Stream) -> Result<bool, String> {
    ipc::write_line(stream, &json!({"op": "hello"})).map_err(|e| e.to_string())?;
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Err("The harness service closed the connection".into()),
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) if line.len() as u64 >= MOST_HELLO => return Err("The harness service's hello is too long".into()),
            Ok(_) => line.push(byte[0]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                return Err("The harness service did not answer its hello in time".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(serde_json::from_slice::<Value>(&line).is_ok_and(|v| ladder_of(&v)))
}

/// How long the `hello` exchange and the first word may take, from the
/// moment the connection is made (review round 6, P2-3): a service that
/// accepts and then stalls never holds a shell command or a bridge's
/// reconnect longer. Shorter in the tests, which stall a service on purpose
pub const HELLO_WAIT: Duration = if cfg!(test) { Duration::from_secs(2) } else { crate::runner::CONTROL_WAIT };

/// A connection of `channel`'s kind to the service at `path`: its `hello`
/// asked on it first, then its first word (`cli`: as a shell command's).
/// Whether that service names the ladder comes with it. The exchange is
/// bounded by `HELLO_WAIT` from the connection on; the connection then
/// has no time limit again, as a long-lived bridge's has none, and a caller
/// that wants one sets its own (`tool_once`)
pub fn open(path: &Path, channel: Channel, cli: bool) -> Result<(Stream, bool), String> {
    let mut stream = Stream::connect(path).map_err(|e| format!("Harness service unavailable: {e}"))?;
    stream.set_read_timeout(Some(HELLO_WAIT)).map_err(|e| e.to_string())?;
    stream.set_write_timeout(Some(HELLO_WAIT)).map_err(|e| e.to_string())?;
    let ladder = hello_on(&mut stream)?;
    let mut first = json!({ "op": channel.op() });
    if cli {
        first["cli"] = json!(true);
    }
    ipc::write_line(&mut stream, &first).map_err(|e| e.to_string())?;
    stream.set_read_timeout(None).map_err(|e| e.to_string())?;
    stream.set_write_timeout(None).map_err(|e| e.to_string())?;
    Ok((stream, ladder))
}

/// One MCP request over a connection of its own, as a shell command sends
/// it (`--harness-tool`, `--supervisor-tool`): admitted by the `hello` of
/// that same connection, then the handshake and `call`; returns its reply
pub fn tool_once(path: &Path, channel: Channel, call: &Value, wait: Duration) -> Result<Value, String> {
    let (stream, ladder) = open(path, channel, true)?;
    admit(channel, call, ladder)?;
    let _ = stream.set_read_timeout(Some(wait));
    let mut writer = stream.try_clone().map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut send = |v: &Value| ipc::write_line(&mut writer, v).and_then(|_| writer.flush()).map_err(|e| e.to_string());
    let mut receive = || -> Result<Value, String> {
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| e.to_string())?;
        serde_json::from_str(&line).map_err(|_| "The harness service closed the connection".to_string())
    };
    send(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": "agent-mcr-cli"}, "capabilities": {}}}))?;
    receive()?;
    send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
    send(call)?;
    receive()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, arguments: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": arguments}})
    }

    /// MCR-407, the owner's decision on review round 4: a service whose
    /// `hello` does not name the ladder is sent no request that can start
    /// or restart a session, on any channel and for any agent, Codex, Pi
    /// and a shell included. A service of this build is sent each, and no
    /// other request is ever held back
    #[test]
    fn a_service_before_the_ladder_is_sent_no_launch_at_all() {
        let launches = [
            (Channel::Control, json!({"op": "create", "profile": "codex", "cwd": "/w"})),
            (Channel::Control, json!({"op": "create", "profile": "shell", "cwd": "/w"})),
            (Channel::Control, json!({"op": "create", "profile": "pi", "cwd": "/w"})),
            (Channel::Control, json!({"op": "create", "profile": "qwen", "cwd": "/w"})),
            (Channel::Control, json!({"op": "create", "profile": "validator@codex", "cwd": "/w"})),
            (Channel::Control, json!({"op": "create", "resume": "x-1"})),
            (Channel::Control, json!({"op": "restart", "id": "s-codex", "force": true})),
            (Channel::Control, json!({"op": "supervisor", "cols": 80, "rows": 24})),
            (Channel::Agent, tool("executor_create", json!({"profile": "codex"}))),
            (Channel::Agent, tool("executor_create", json!({}))),
            (Channel::Supervise, tool("session_create", json!({"profile": "codex", "cwd": "/w"}))),
            (Channel::Supervise, tool("session_create", json!({"resume": "x-1"}))),
            (Channel::Supervise, tool("session_restart", json!({"session": "s-codex", "refresh_profile": true}))),
        ];
        for (channel, req) in &launches {
            assert!(launch_of(*channel, req), "{req}");
            assert_eq!(admit(*channel, req, false).unwrap_err(), REFUSAL, "{req}");
            assert!(admit(*channel, req, true).is_ok(), "{req}");
        }
        for (channel, req) in [
            (Channel::Control, json!({"op": "sessions"})),
            (Channel::Control, json!({"op": "settings"})),
            (Channel::Control, json!({"op": "runner_restart"})),
            (Channel::Agent, tool("session_create", json!({"profile": "claude"}))),
            (Channel::Agent, tool("task_assign", json!({"session": "s", "text": "t"}))),
            (Channel::Agent, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})),
            (Channel::Supervise, tool("task_assign", json!({"session": "s", "text": "t"}))),
            (Channel::Supervise, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})),
            (Channel::Memory, tool("session_create", json!({"profile": "claude"}))),
        ] {
            assert!(!launch_of(channel, &req), "{req}");
            assert!(admit(channel, &req, false).is_ok(), "{req}");
        }
        assert!(ladder_of(&json!({"protocol": 1, "ladder": LADDER})));
        for earlier in [json!({"protocol": 1}), json!({"ladder": 0}), json!({"error": "Refused"}), json!("x")] {
            assert!(!ladder_of(&earlier), "{earlier}");
        }
    }

    /// Review round 6, P2-3: a service that accepts a connection and then
    /// says nothing holds neither a shell command (`tool_once`) nor a
    /// connection (`open`, as a bridge makes one) longer than `HELLO_WAIT`
    /// from the moment the connection is made. A service that answers its
    /// `hello` leaves the connection without a time limit, as a long-lived
    /// bridge keeps it
    #[test]
    fn a_service_that_stalls_before_its_hello_holds_no_caller() {
        let dir = ipc::test_socket_dir(&format!("mcr-407-stall-{}", crate::runner::random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("h.sock");
        let listener = crate::ipc::Listener::bind(&path).unwrap();
        // It accepts every connection, answers a hello only after `answer` is set, and never anything else
        let answer = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let answers = answer.clone();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                if answers.load(std::sync::atomic::Ordering::SeqCst) {
                    let mut line = String::new();
                    let _ = BufReader::new(stream.try_clone().unwrap()).read_line(&mut line);
                    let _ = ipc::write_line(&mut stream, &json!({"protocol": 1, "ladder": LADDER}));
                }
                held.push(stream);
            }
        });
        let within = |what: &str, f: Box<dyn FnOnce() -> Result<(), String> + Send>| {
            let (done, told) = std::sync::mpsc::channel();
            let started = std::time::Instant::now();
            std::thread::spawn(move || { let _ = done.send(f()); });
            let got = told.recv_timeout(HELLO_WAIT * 4).unwrap_or_else(|_| panic!("{what} still waits for the hello"));
            assert!(started.elapsed() >= HELLO_WAIT / 2, "{what}");
            got
        };
        let p = path.clone();
        let why = within("the shell command", Box::new(move || tool_once(&p, Channel::Agent, &tool("session_status", json!({"session": "s"})), Duration::from_secs(600)).map(|_| ()))).unwrap_err();
        assert!(why.contains("did not answer its hello in time"), "{why}");
        let p = path.clone();
        let why = within("a connection", Box::new(move || open(&p, Channel::Supervise, false).map(|_| ()))).unwrap_err();
        assert!(why.contains("did not answer its hello in time"), "{why}");

        // Answered: the connection has its time limit lifted again
        answer.store(true, std::sync::atomic::Ordering::SeqCst);
        let (stream, ladder) = open(&path, Channel::Agent, false).unwrap();
        assert!(ladder);
        assert_eq!(stream.read_timeout().unwrap(), None);
        assert_eq!(stream.write_timeout().unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
