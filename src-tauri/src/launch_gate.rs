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
//! (`negotiate`), and a reconnect asks again, so a service that answered
//! for one connection never admits a launch written to another (round 4,
//! P1-1). Every service since MCR-330 answers `hello` from any caller and
//! then takes the connection's first word as before; an earlier one that
//! refuses the `hello` names no ladder.

use crate::agents::envelope::LADDER;
use crate::ipc::{self, Stream};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::{Duration, Instant};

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
const MOST_HELLO: usize = 64 * 1024;

/// Asks `hello` on `stream`, the connection the requests will go over, and
/// reads its one-line answer byte by byte, so nothing after it is taken
/// from the connection, whole by `deadline`. Whether it names the ladder;
/// an answer that is not one (an error, a refusal of an earlier build)
/// names none
fn hello_by(stream: &mut Stream, deadline: Instant) -> Result<bool, String> {
    ipc::write_line_by(stream, &json!({"op": "hello"}), deadline).map_err(|e| format!("The harness service did not take its hello ({e})"))?;
    let line = ipc::read_line_by(stream, deadline, MOST_HELLO).map_err(|e| format!("The harness service did not answer its hello ({e})"))?;
    Ok(serde_json::from_slice::<Value>(&line).is_ok_and(|v| ladder_of(&v)))
}

/// How long the whole exchange that opens a connection may take, from the
/// moment it is made: the `hello`, the first word, the check that the
/// service took it, and a bridge's replayed `initialize` (review rounds 6
/// and 7, P2-3), one deadline for all of it, however slowly an answer comes.
/// Shorter in the tests, which stall a service on purpose
pub const HELLO_WAIT: Duration = if cfg!(test) { Duration::from_secs(2) } else { crate::runner::CONTROL_WAIT };

/// The id of the bridge's own `ping` after the first word (`negotiate`)
const CHECK_ID: &str = "agent-mcr-channel-check";

/// Whether `frame` may go over an MCP connection to the service: a JSON-RPC
/// 2.0 object with no `op`. A control request never does: on a connection
/// whose service did not take the MCP channel it would reach its control
/// dispatcher (review round 7, P1). The service and every bridge read the
/// line with the same parser, so they see the same keys
pub fn mcp_frame(frame: &Value) -> bool {
    frame.is_object() && frame["jsonrpc"] == "2.0" && frame.get("op").is_none()
}

/// A connection of `channel`'s kind to the service at `path`, opened by
/// `HELLO_WAIT` from now (`negotiate`). Whether that service names the
/// ladder comes with it
pub fn open(path: &Path, channel: Channel, cli: bool) -> Result<(Stream, bool), String> {
    open_by(path, channel, cli, Instant::now() + HELLO_WAIT, &ipc::InFlight::default())
}

/// `open`, whole by `deadline`. `connecting` is the caller's one connect in
/// flight: a bridge keeps one for all its tries
pub fn open_by(path: &Path, channel: Channel, cli: bool, deadline: Instant, connecting: &ipc::InFlight<Stream>) -> Result<(Stream, bool), String> {
    let path = path.to_path_buf();
    let stream = connect_by(connecting, deadline, move || Stream::connect(&path).map_err(|e| e.to_string()))?;
    negotiate(stream, channel, cli, deadline)
}

/// A connection by `connect`, made by `deadline`: a connect can wait on a
/// listener whose backlog is full, and is waited for no longer (review round
/// 8, P2-3), with at most one running (`connecting`, round 9, P2-3). Every
/// bridge's connector makes its connection here, Antigravity's plugin's too
/// (round 9, P2-4)
pub fn connect_by(connecting: &ipc::InFlight<Stream>, deadline: Instant, connect: impl FnOnce() -> Result<Stream, String> + Send + 'static) -> Result<Stream, String> {
    connecting.by(deadline, connect).map_err(|e| format!("Harness service unavailable: {e}"))
}

/// Makes `stream`, a new connection to the service, one of `channel`'s kind
/// (an MCP channel: agent, supervise, memory), whole by `deadline`: its
/// `hello` asked on it first, then its first word (`cli`: as a shell
/// command's), then a `ping` of the bridge's own that only a service that
/// took that channel answers as MCP. One that did not take it, an earlier
/// build that knows no `memory` or the runner, answers the first word as a
/// control request and stays connected: nothing of the agent's is then
/// written there (review round 7, P1). The connection has no time limit
/// afterwards, as a long-lived bridge's has none; a caller that wants one
/// sets its own (`tool_once`). Whether the service names the ladder comes
/// with it
pub fn negotiate(mut stream: Stream, channel: Channel, cli: bool, deadline: Instant) -> Result<(Stream, bool), String> {
    let ladder = hello_by(&mut stream, deadline)?;
    let mut first = json!({ "op": channel.op() });
    if cli {
        first["cli"] = json!(true);
    }
    let not_taken = |why: &str| format!("The harness service did not take the {} connection ({why}). Restart the harness service: the running one may be from an earlier build", channel.op());
    ipc::write_line_by(&mut stream, &first, deadline).map_err(|e| not_taken(&e))?;
    ipc::write_line_by(&mut stream, &json!({"jsonrpc": "2.0", "id": CHECK_ID, "method": "ping"}), deadline).map_err(|e| not_taken(&e))?;
    let answer = ipc::read_line_by(&mut stream, deadline, MOST_HELLO).map_err(|e| not_taken(&e))?;
    if serde_json::from_slice::<Value>(&answer).ok() != Some(json!({"jsonrpc": "2.0", "id": CHECK_ID, "result": {}})) {
        return Err(not_taken("it answered as for a control request"));
    }
    ipc::no_time_limit(&stream)?;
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

    /// Review rounds 6 and 7, P2-3: a service that accepts a connection and
    /// then says nothing, or answers a little at a time without end, holds
    /// neither a shell command (`tool_once`) nor a connection (`open`, as a
    /// bridge makes one) longer than `HELLO_WAIT` from the moment the
    /// connection is made. A service that answers its `hello` and takes the
    /// channel leaves the connection without a time limit, as a long-lived
    /// bridge keeps it. The service takes exactly its four connections and
    /// is joined, with them, before its folder goes (P3-8)
    #[test]
    fn a_service_that_stalls_before_its_hello_holds_no_caller() {
        let dir = ipc::test_socket_dir(&format!("mcr-407-stall-{}", crate::runner::random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("h.sock");
        let listener = crate::ipc::Listener::bind(&path).unwrap();
        let service = std::thread::spawn(move || {
            let mut held = Vec::new();
            for (n, stream) in listener.incoming().take(4).enumerate() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                match n {
                    // Silent: the shell command's, then a connection's
                    0 | 1 => {}
                    // A byte now and then, never a whole answer, until the caller leaves
                    2 => {
                        reader.read_line(&mut line).unwrap();
                        let _ = stream.write_all(b"{");
                        for _ in 0..50 {
                            std::thread::sleep(Duration::from_millis(150));
                            if stream.write_all(b" ").is_err() {
                                break;
                            }
                        }
                    }
                    // Answered: the hello, then the channel and its check
                    _ => {
                        reader.read_line(&mut line).unwrap();
                        ipc::write_line(&mut stream, &json!({"protocol": 1, "ladder": LADDER})).unwrap();
                        line.clear();
                        reader.read_line(&mut line).unwrap();
                        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), json!({"op": "agent"}));
                        line.clear();
                        reader.read_line(&mut line).unwrap();
                        let ping: Value = serde_json::from_str(&line).unwrap();
                        ipc::write_line(&mut stream, &json!({"jsonrpc": "2.0", "id": ping["id"], "result": {}})).unwrap();
                    }
                }
                held.push(stream);
            }
            held
        });
        let within = |what: &str, f: Box<dyn FnOnce() -> Result<(), String> + Send>| {
            let (done, told) = std::sync::mpsc::channel();
            let started = Instant::now();
            std::thread::spawn(move || { let _ = done.send(f()); });
            let got = told.recv_timeout(HELLO_WAIT * 3).unwrap_or_else(|_| panic!("{what} still waits for the hello"));
            assert!(started.elapsed() >= HELLO_WAIT / 2, "{what}");
            assert!(started.elapsed() < HELLO_WAIT + Duration::from_secs(1), "{what}: past the deadline");
            got
        };
        let p = path.clone();
        let why = within("the shell command", Box::new(move || tool_once(&p, Channel::Agent, &tool("session_status", json!({"session": "s"})), Duration::from_secs(600)).map(|_| ()))).unwrap_err();
        assert!(why.contains("did not answer its hello (no answer in time)"), "{why}");
        let p = path.clone();
        let why = within("a connection", Box::new(move || open(&p, Channel::Supervise, false).map(|_| ()))).unwrap_err();
        assert!(why.contains("did not answer its hello (no answer in time)"), "{why}");
        let p = path.clone();
        let why = within("a connection answered a byte at a time", Box::new(move || open(&p, Channel::Agent, false).map(|_| ()))).unwrap_err();
        assert!(why.contains("did not answer its hello (no answer in time)"), "{why}");

        // Answered and taken: the connection has its time limit lifted again
        let (stream, ladder) = open(&path, Channel::Agent, false).unwrap();
        assert!(ladder);
        assert_eq!(stream.read_timeout().unwrap(), None);
        assert_eq!(stream.write_timeout().unwrap(), None);
        drop(service.join().unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Review round 7, P1: a service that answers `hello` but does not take
    /// the channel (an earlier build that knows no `memory`) answers the
    /// first word and the check as control requests and stays connected:
    /// the connection is refused, so nothing of an agent's is written there.
    /// No control request passes as an MCP frame
    #[test]
    fn a_service_that_declines_the_channel_is_refused() {
        let dir = ipc::test_socket_dir(&format!("mcr-407-decline-{}", crate::runner::random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("h.sock");
        let listener = crate::ipc::Listener::bind(&path).unwrap();
        let (said, heard) = std::sync::mpsc::channel::<Value>();
        let service = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                let Ok(line) = line else { break };
                let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                let _ = said.send(v.clone());
                let reply = match v["op"].as_str().unwrap_or("") {
                    "hello" => json!({"protocol": 1, "ladder": LADDER}),
                    op => json!({"error": format!("Unknown request {op:?}")}),
                };
                if ipc::write_line(&mut stream, &reply).is_err() {
                    break;
                }
            }
        });
        let why = open(&path, Channel::Memory, false).unwrap_err();
        assert!(why.contains("did not take the memory connection"), "{why}");
        service.join().unwrap();
        let heard: Vec<Value> = heard.try_iter().collect();
        assert_eq!(heard, [json!({"op": "hello"}), json!({"op": "memory"}), json!({"jsonrpc": "2.0", "id": CHECK_ID, "method": "ping"})]);
        std::fs::remove_dir_all(&dir).unwrap();

        for frame in [json!({"op": "create", "profile": "shell"}), json!({"jsonrpc": "2.0", "id": 1, "op": "create"}), json!({"jsonrpc": "1.0", "id": 1, "method": "ping"}), json!([{"jsonrpc": "2.0", "id": 1, "method": "ping"}]), Value::Null] {
            assert!(!mcp_frame(&frame), "{frame}");
        }
        assert!(mcp_frame(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "x", "arguments": {"op": "create"}}})));
    }
}
