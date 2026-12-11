//! The ladder gate (MCR-407, review rounds 2 and 3): the one check every
//! request of this build passes before it is written to the harness
//! service. The app's control calls (`harness::call`), the MCP bridges of
//! hosted agents, the Supervisor and Antigravity's plugin (`harness::bridge`)
//! and the one-shot tool client (`harness::tool_cli`) each hold a [`Gate`]
//! and send nothing it refuses.
//!
//! A service whose `hello` does not name the ladder (`envelope::LADDER`) is
//! from an earlier build: it would start Claude Code, Qwen Code, OpenCode or
//! Antigravity without the guards this version's line carries
//! (`Surface::line_has_ladder`). A request that would start one there, or
//! whose agent cannot be told, is refused with the way out: restart the
//! service. Codex, Pi and a shell start as before. The requests that can
//! start or restart a session (`launch_of`):
//!
//! - control: `create` (bare, from a role, a resume), `restart`, `supervisor`;
//! - an agent's tools: `executor_create`;
//! - the Supervisor's tools: `session_create` (also a resume), `session_restart`.
//!
//! The runner restart (`runner_restart`) is not gated: it is the way out of
//! a stuck runner, after the person's confirmation (accepted gap, round 2).
//!
//! A resume carries the agent the gate found for its conversation (`agent`),
//! on every service: a service of any build since review r15 refuses it when
//! its own lookup finds another (review round 3, P2-2).

use crate::agents::envelope::LADDER;
use crate::ipc::{self, Stream};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;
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
    /// The first line of an MCP connection of this kind
    pub fn op(self) -> &'static str {
        match self {
            Channel::Control => "",
            Channel::Agent => "agent",
            Channel::Supervise => "supervise",
            Channel::Memory => "memory",
        }
    }
}

/// What the gate reads apart from the service: the agent a profile id or a
/// bare adapter id starts, a conversation's agent, and the agent of the
/// Supervisor's role. `None`: not known, which the gate counts as a changed line
pub trait Files: Send + Sync {
    fn of_profile(&self, profile: &str) -> Option<String>;
    fn of_transcript(&self, id: &str) -> Option<String>;
    fn of_supervisor_role(&self) -> Option<String>;
}

/// The files the service reads for the same answers; without a config
/// folder, no role and no conversation of the harness's own is known
pub struct OnDisk {
    pub dir: Option<PathBuf>,
}

impl Files for OnDisk {
    fn of_profile(&self, profile: &str) -> Option<String> {
        if crate::profiles::is_profile_id(profile) {
            return crate::profiles::choose(self.dir.as_deref()?, profile).ok().map(|l| l.profile.adapter);
        }
        crate::agents::known_adapter(profile).map(|a| a.id().to_string())
    }
    fn of_transcript(&self, id: &str) -> Option<String> {
        let home = dirs::home_dir()?;
        crate::harness::find_resumable_anywhere(self.dir.as_deref()?, &home, id).map(|(r, _)| r.agent.to_string())
    }
    fn of_supervisor_role(&self) -> Option<String> {
        crate::profiles::supervisor(self.dir.as_deref()?).ok().map(|l| l.profile.adapter)
    }
}

/// A session as the service reports it: its recorded agent, as stored
/// (`harness.profile`), and whether it is the root Supervisor
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub profile: String,
    pub root: bool,
}

/// What the gate asks the service, each over a connection of its own
trait Service {
    /// Whether its `hello` names the ladder
    fn ladder(&mut self) -> Result<bool, String>;
    /// The session `id`; `None`: no such session, or none it would tell of
    fn session(&mut self, id: &str) -> Result<Option<Row>, String>;
    /// Whether a root Supervisor runs (the app's `supervisor` request)
    fn supervisor_runs(&mut self) -> Result<bool, String>;
    /// The calling session's own agent (an executor without a profile is of its kind)
    fn own_agent(&mut self) -> Result<Option<String>, String>;
}

/// The gate of one connection kind to one service socket
#[derive(Clone)]
pub struct Gate {
    pub path: PathBuf,
    pub channel: Channel,
    pub files: Arc<dyn Files>,
}

impl Gate {
    /// The gate that reads roles and conversations from `dir`, as the service does
    pub fn on_disk(path: &Path, dir: Option<&Path>, channel: Channel) -> Self {
        Gate { path: path.to_path_buf(), channel, files: Arc::new(OnDisk { dir: dir.map(Path::to_path_buf) }) }
    }

    /// Checks `req` before it is sent; `Ok(true)` when it was changed (a
    /// resume now names its agent), so the caller sends the new text
    pub fn admit(&self, req: &mut Value) -> Result<bool, String> {
        admit(self.channel, req, &mut Live { path: &self.path, channel: self.channel }, &*self.files)
    }
}

/// What a request starts, if anything
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Launch {
    Create,
    Executor,
    Restart,
    Supervisor,
}

/// Whether `req` on `channel` can start or restart a session: the full list
fn launch_of(channel: Channel, req: &Value) -> Option<Launch> {
    let tool = || (req["method"] == "tools/call").then(|| req["params"]["name"].as_str()).flatten();
    match channel {
        Channel::Control => match req["op"].as_str()? {
            "create" => Some(Launch::Create),
            "restart" => Some(Launch::Restart),
            "supervisor" => Some(Launch::Supervisor),
            _ => None,
        },
        Channel::Agent => match tool()? {
            "executor_create" => Some(Launch::Executor),
            _ => None,
        },
        Channel::Supervise => match tool()? {
            "session_create" => Some(Launch::Create),
            "session_restart" => Some(Launch::Restart),
            _ => None,
        },
        Channel::Memory => None,
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn admit(channel: Channel, req: &mut Value, service: &mut dyn Service, files: &dyn Files) -> Result<bool, String> {
    let Some(launch) = launch_of(channel, req) else { return Ok(false) };
    let args = if channel == Channel::Control { req.clone() } else { req["params"]["arguments"].clone() };
    // A resume names the agent its conversation was found for: the service refuses another (P2-2)
    let resumed = (launch == Launch::Create).then(|| text(&args["resume"])).flatten().map(|id| files.of_transcript(&id));
    let mut changed = false;
    if let (Some(Some(agent)), None) = (&resumed, text(&args["agent"])) {
        let target = if channel == Channel::Control { &mut *req } else { &mut req["params"]["arguments"] };
        if !target.is_object() {
            *target = json!({});
        }
        target["agent"] = json!(agent);
        changed = true;
    }
    if service.ladder()? {
        return Ok(changed);
    }
    // The agents it may start; `None` in it: not known
    let starts: Vec<Option<String>> = match launch {
        Launch::Create => match resumed {
            Some(agent) => vec![agent],
            None => vec![text(&args["profile"]).and_then(|p| files.of_profile(&p))],
        },
        Launch::Executor => match text(&args["profile"]) {
            Some(p) => vec![files.of_profile(&p)],
            None => vec![service.own_agent()?],
        },
        Launch::Restart => {
            let id = text(if channel == Channel::Control { &args["id"] } else { &args["session"] });
            match id.map(|id| service.session(&id)).transpose()?.flatten() {
                // An adapter this build does not know is not identified (P3-6)
                Some(row) => {
                    let mut agents = vec![crate::agents::known_adapter(&row.profile).map(|a| a.id().to_string())];
                    // A Supervisor started bare by an earlier build restarts as its role (MCR-406)
                    if row.root {
                        agents.push(files.of_supervisor_role());
                    }
                    agents
                }
                None => vec![None],
            }
        }
        // The running Supervisor is only shown; a new one starts on its role's agent
        Launch::Supervisor => match service.supervisor_runs()? {
            true => Vec::new(),
            false => vec![files.of_supervisor_role()],
        },
    };
    match starts.iter().find(|a| a.as_deref().is_none_or(|a| crate::agents::adapter(a).envelope().surface.line_has_ladder())) {
        None => Ok(changed),
        Some(agent) => Err(refusal(agent.as_deref())),
    }
}

/// The refusal, with the way out
pub fn refusal(agent: Option<&str>) -> String {
    format!(
        "Restart the harness service: the running one is from an earlier build and would start this {} session without the protections of this version. Settings → Harnesses → Background processes says why it was not updated; quitting Agent MCR and opening it again tries once more.",
        agent.map(|a| crate::agents::adapter(a).envelope().label).unwrap_or("agent")
    )
}

/// How long a lookup of the gate waits for the service
const LOOKUP_WAIT: Duration = Duration::from_secs(10);

/// The service at `path`, asked over connections of the gate's own
struct Live<'a> {
    path: &'a Path,
    channel: Channel,
}

impl Live<'_> {
    fn control(&self, req: Value) -> Result<Value, String> {
        crate::runner::Client::connect_with_timeout(self.path, LOOKUP_WAIT)?.call(req)
    }
    fn tool(&self, name: &str, arguments: Value) -> Result<Option<Value>, String> {
        let reply = tool_once(self.path, self.channel.op(), &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": name, "arguments": arguments}}), LOOKUP_WAIT)?;
        let result = &reply["result"];
        Ok((reply["error"].is_null() && result["isError"] != true).then(|| result["structuredContent"].clone()))
    }
}

impl Service for Live<'_> {
    fn ladder(&mut self) -> Result<bool, String> {
        let hello = self.control(json!({"op": "hello"}))?;
        Ok(hello["ladder"].as_u64().is_some_and(|n| n >= u64::from(LADDER)))
    }
    fn session(&mut self, id: &str) -> Result<Option<Row>, String> {
        match self.channel {
            Channel::Control => {
                let all = self.control(json!({"op": "sessions"}))?;
                Ok(all["sessions"].as_array().and_then(|s| s.iter().find(|s| s["id"] == id)).map(|s| Row {
                    profile: s["harness"]["profile"].as_str().unwrap_or("").to_string(),
                    root: s["meta"]["role"] == "supervisor",
                }))
            }
            // The Supervisor's own view of it; a root's role kind is "supervisor"
            Channel::Supervise => Ok(self.tool("session_status", json!({"session": id}))?.map(|s| Row {
                profile: s["profile"].as_str().unwrap_or("").to_string(),
                root: s["roleKind"] == "supervisor",
            })),
            Channel::Agent | Channel::Memory => Ok(None),
        }
    }
    fn supervisor_runs(&mut self) -> Result<bool, String> {
        let all = self.control(json!({"op": "sessions"}))?;
        Ok(all["sessions"].as_array().is_some_and(|s| s.iter().any(|s| s["exit"].is_null() && s["meta"]["role"] == "supervisor")))
    }
    fn own_agent(&mut self) -> Result<Option<String>, String> {
        Ok(self.tool("whoami", json!({}))?.and_then(|me| text(&me["profile"])))
    }
}

/// One MCP request over a connection of its own, as a shell command sends
/// it: `op` (`agent` or `supervise`, without counting as the session's
/// tools), the handshake, then `call`; returns its reply
pub fn tool_once(path: &Path, op: &str, call: &Value, wait: Duration) -> Result<Value, String> {
    let stream = Stream::connect(path).map_err(|e| format!("Harness service unavailable: {e}"))?;
    let _ = stream.set_read_timeout(Some(wait));
    let mut writer = stream.try_clone().map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut send = |v: &Value| ipc::write_line(&mut writer, v).map_err(|e| e.to_string());
    let mut receive = || -> Result<Value, String> {
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| e.to_string())?;
        serde_json::from_str(&line).map_err(|_| "The harness service closed the connection".to_string())
    };
    send(&json!({"op": op, "cli": true}))?;
    send(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": "agent-mcr-cli"}, "capabilities": {}}}))?;
    receive()?;
    send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
    send(call)?;
    receive()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;

    /// The files the gate would read, as a test sets them
    pub struct Known {
        pub transcripts: &'static [(&'static str, &'static str)],
        pub supervisor_role: Option<&'static str>,
    }

    impl Files for Known {
        fn of_profile(&self, profile: &str) -> Option<String> {
            match profile.split_once('@') {
                // A role's id names its agent after the `@` here
                Some((_, agent)) => crate::agents::known_adapter(agent).map(|a| a.id().to_string()),
                None => crate::agents::known_adapter(profile).map(|a| a.id().to_string()),
            }
        }
        fn of_transcript(&self, id: &str) -> Option<String> {
            self.transcripts.iter().find(|(t, _)| *t == id).map(|(_, a)| a.to_string())
        }
        fn of_supervisor_role(&self) -> Option<String> {
            self.supervisor_role.map(str::to_owned)
        }
    }

    /// A service that answers as given and records what it was asked
    struct Fake {
        ladder: bool,
        sessions: Vec<(&'static str, &'static str, bool)>,
        supervisor_runs: bool,
        own: Option<&'static str>,
        asked: RefCell<Vec<String>>,
    }

    impl Service for Fake {
        fn ladder(&mut self) -> Result<bool, String> {
            self.asked.borrow_mut().push("hello".into());
            Ok(self.ladder)
        }
        fn session(&mut self, id: &str) -> Result<Option<Row>, String> {
            self.asked.borrow_mut().push(format!("session {id}"));
            Ok(self.sessions.iter().find(|(s, _, _)| *s == id).map(|(_, p, root)| Row { profile: p.to_string(), root: *root }))
        }
        fn supervisor_runs(&mut self) -> Result<bool, String> {
            self.asked.borrow_mut().push("sessions".into());
            Ok(self.supervisor_runs)
        }
        fn own_agent(&mut self) -> Result<Option<String>, String> {
            self.asked.borrow_mut().push("whoami".into());
            Ok(self.own.map(str::to_owned))
        }
    }

    fn fake(ladder: bool) -> Fake {
        Fake {
            ladder,
            sessions: vec![("s-claude", "claude", false), ("s-opencode", "opencode", false), ("s-codex", "codex", false), ("s-root", "codex", true), ("s-odd", "mystery", false)],
            supervisor_runs: false,
            own: Some("codex"),
            asked: RefCell::new(Vec::new()),
        }
    }

    const AGENTS: Known = Known { transcripts: &[("c-1", "claude"), ("q-1", "qwen"), ("x-1", "codex")], supervisor_role: Some("claude") };

    fn tool(name: &str, arguments: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": arguments}})
    }

    /// MCR-407 P1-1, review rounds 2 and 3: on every channel, a service
    /// whose `hello` does not name the ladder is sent no start, resume,
    /// restart, executor or new Supervisor that would run Claude Code, Qwen
    /// Code, OpenCode or Antigravity, bare or from a role, nor one whose
    /// agent is not known (an unknown stored adapter included, P3-6). Codex,
    /// Pi and a shell pass, as every request does to a service of this build.
    /// What would be sent is checked whole: unchanged, but a resume names
    /// its conversation's agent (P2-2)
    #[test]
    fn a_service_before_the_ladder_is_sent_no_launch_of_a_changed_line() {
        let create = |profile: &str| json!({"op": "create", "profile": profile, "cwd": "/w"});
        let resume = |id: &str| json!({"op": "create", "resume": id});
        let restart = |id: &str| json!({"op": "restart", "id": id, "force": true});
        let refused = [
            (Channel::Control, create("claude")), (Channel::Control, create("qwen")), (Channel::Control, create("opencode")), (Channel::Control, create("antigravity")),
            (Channel::Control, create("lead@claude")), (Channel::Control, create("notes@opencode")), (Channel::Control, create("implementer@qwen")),
            // Not known: a role that does not load, an agent of no adapter
            (Channel::Control, create("gone@nowhere")), (Channel::Control, create("nothing")),
            (Channel::Control, resume("c-1")), (Channel::Control, resume("q-1")), (Channel::Control, resume("unknown")),
            (Channel::Control, restart("s-claude")), (Channel::Control, restart("s-opencode")), (Channel::Control, restart("s-root")),
            (Channel::Control, restart("no-such-session")), (Channel::Control, restart("s-odd")),
            (Channel::Control, json!({"op": "supervisor", "cols": 80, "rows": 24})),
            (Channel::Agent, tool("executor_create", json!({"profile": "qwen"}))),
            (Channel::Agent, tool("executor_create", json!({"profile": "implementer@claude", "task": "t"}))),
            (Channel::Agent, tool("executor_create", json!({"profile": "mystery"}))),
            (Channel::Supervise, tool("session_create", json!({"profile": "opencode", "cwd": "/w"}))),
            (Channel::Supervise, tool("session_create", json!({"resume": "q-1"}))),
            (Channel::Supervise, tool("session_create", json!({}))),
            (Channel::Supervise, tool("session_restart", json!({"session": "s-claude"}))),
            (Channel::Supervise, tool("session_restart", json!({"session": "s-odd"}))),
            (Channel::Supervise, tool("session_restart", json!({"session": "s-root"}))),
        ];
        for (channel, req) in &refused {
            let mut sent = req.clone();
            let why = admit(*channel, &mut sent, &mut fake(false), &AGENTS).unwrap_err();
            assert!(why.starts_with("Restart the harness service"), "{req}: {why}");
            let mut sent = req.clone();
            admit(*channel, &mut sent, &mut fake(true), &AGENTS).unwrap();
            let args = if *channel == Channel::Control { &sent } else { &sent["params"]["arguments"] };
            let stamped = match text(&args["resume"]).and_then(|id| AGENTS.of_transcript(&id)) {
                Some(agent) => {
                    let mut stamped = req.clone();
                    let target = if *channel == Channel::Control { &mut stamped } else { &mut stamped["params"]["arguments"] };
                    target["agent"] = json!(agent);
                    stamped
                }
                None => req.clone(),
            };
            assert_eq!(sent, stamped, "{req}: a service of this build is sent it");
        }
        let passed = [
            (Channel::Control, create("codex"), create("codex")),
            (Channel::Control, create("pi"), create("pi")),
            (Channel::Control, create("shell"), create("shell")),
            (Channel::Control, create("validator@codex"), create("validator@codex")),
            (Channel::Control, resume("x-1"), json!({"op": "create", "resume": "x-1", "agent": "codex"})),
            (Channel::Control, restart("s-codex"), restart("s-codex")),
            (Channel::Agent, tool("executor_create", json!({"profile": "codex"})), tool("executor_create", json!({"profile": "codex"}))),
            // Without a profile it is of the caller's kind, which the service tells
            (Channel::Agent, tool("executor_create", json!({"task": "t"})), tool("executor_create", json!({"task": "t"}))),
            (Channel::Supervise, tool("session_create", json!({"resume": "x-1"})), tool("session_create", json!({"resume": "x-1", "agent": "codex"}))),
            (Channel::Supervise, tool("session_restart", json!({"session": "s-codex"})), tool("session_restart", json!({"session": "s-codex"}))),
        ];
        for (channel, req, expected) in passed {
            let mut sent = req.clone();
            let changed = admit(channel, &mut sent, &mut fake(false), &AGENTS).unwrap();
            assert_eq!(sent, expected, "{req}");
            assert_eq!(changed, req != expected, "{req}");
        }
        // Nothing else is a launch: no lookup, nothing changed, on any channel
        for (channel, req) in [
            (Channel::Control, json!({"op": "sessions"})),
            (Channel::Control, json!({"op": "runner_restart"})),
            (Channel::Agent, tool("session_create", json!({"profile": "claude"}))),
            (Channel::Agent, tool("task_assign", json!({"session": "s", "text": "t"}))),
            (Channel::Supervise, tool("task_assign", json!({"session": "s-claude", "text": "t"}))),
            (Channel::Supervise, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})),
            (Channel::Memory, tool("session_create", json!({"profile": "claude"}))),
        ] {
            let mut service = fake(false);
            let mut sent = req.clone();
            assert!(!admit(channel, &mut sent, &mut service, &AGENTS).unwrap(), "{req}");
            assert_eq!((sent, service.asked.into_inner()), (req.clone(), Vec::<String>::new()), "{req}");
        }
        // The running Supervisor is shown, not started; with none, its role's agent decides
        let open = json!({"op": "supervisor", "cols": 80, "rows": 24});
        let mut running = fake(false);
        running.supervisor_runs = true;
        assert!(admit(Channel::Control, &mut open.clone(), &mut running, &AGENTS).is_ok());
        assert_eq!(running.asked.into_inner(), ["hello", "sessions"]);
        let on_codex = Known { transcripts: &[], supervisor_role: Some("codex") };
        assert!(admit(Channel::Control, &mut open.clone(), &mut fake(false), &on_codex).is_ok());
        let no_role = Known { transcripts: &[], supervisor_role: None };
        assert!(admit(Channel::Control, &mut open.clone(), &mut fake(false), &no_role).is_err());
        // An executor of a caller the service does not tell is not known
        let mut nobody = fake(false);
        nobody.own = None;
        assert!(admit(Channel::Agent, &mut tool("executor_create", json!({})), &mut nobody, &AGENTS).is_err());
        // A resume that names its agent already is sent as it is
        let named = json!({"op": "create", "resume": "x-1", "agent": "claude"});
        let mut sent = named.clone();
        assert!(!admit(Channel::Control, &mut sent, &mut fake(true), &AGENTS).unwrap());
        assert_eq!(sent, named);
    }

    /// The agents whose line the ladder changed: those the gate holds back
    #[test]
    fn the_ladder_changed_the_lines_of_claude_qwen_opencode_and_antigravity() {
        let mut changed: Vec<&str> = crate::agents::adapters().filter(|a| a.envelope().surface.line_has_ladder()).map(|a| a.id()).collect();
        changed.sort_unstable();
        assert_eq!(changed, ["antigravity", "claude", "opencode", "qwen"]);
    }
}
