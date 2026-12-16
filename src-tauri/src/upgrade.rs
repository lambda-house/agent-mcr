//! Upgrades that keep sessions (MCR-251 S3, design Jira 17780, owner's
//! answers 17782).
//!
//! After a new app is installed, the background units keep running the old
//! program. The app restarts the harness service by itself when it is
//! another build (`settle`, once per app process: D7 a), and restarts the
//! runner only after the person's native dialog (`restart_runner`), which
//! afterwards resumes each agent conversation, of whichever agent, that the
//! service can find again (`restart_plan` in `harness.rs`).
//!
//! "Another build" is another version number or another program file: two
//! builds of main carry the same version, so every unit says which file it
//! was started from (`build`, in its `hello`).

use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

static BUILD: OnceLock<Option<String>> = OnceLock::new();

/// The program file this process was started from: device, inode, size and
/// modification time, taken once. A replaced or rewritten file gives
/// another stamp; a copy of the same file too, which costs one needless
/// restart and nothing else.
pub fn build() -> Option<String> {
    BUILD.get_or_init(|| crate::peer::current_exe().ok().and_then(|exe| stamp_of(&exe))).clone()
}

pub fn stamp_of(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let (dev, ino) = (0u64, 0u64);
    Some(format!("{dev:x}-{ino:x}-{:x}-{modified:x}", meta.len()))
}

/// The public label used by the app, its background units and the Homebrew cask.
pub fn version() -> &'static str {
    include_str!("../../VERSION").trim()
}

/// Whether a unit's `hello` names another build than `version` and `build`:
/// another version, or both stamps known and different. A unit from before
/// S3 has no stamp, and its version decides alone.
pub fn differs_from(hello: &Value, version: &str, build: Option<&str>) -> bool {
    if hello["version"].as_str() != Some(version) {
        return true;
    }
    matches!((hello["build"].as_str(), build), (Some(theirs), Some(ours)) if theirs != ours)
}

/// The same, against this process.
pub fn differs(hello: &Value) -> bool {
    differs_from(hello, version(), build().as_deref())
}

/// What is known about the running service before anything is changed.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// It runs this app's program path
    pub exe_ours: bool,
    /// Its LaunchAgent is the one this app would write, and launchd runs
    /// the very process that answered (always true without launchd)
    pub unit_ours: bool,
    /// The person allowed background processes
    pub allowed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Nothing,
    Restart,
    /// Not restarted: the reason, shown in the Background panel
    Explain(Value),
}

/// Whether the service that answered `hello` is restarted. A protocol this
/// app refuses comes with another build, so it is a reason too.
pub fn decide(hello: &Value, facts: &Facts) -> Decision {
    if !differs(hello) {
        return Decision::Nothing;
    }
    if !facts.allowed {
        return Decision::Nothing;
    }
    if !facts.exe_ours || !facts.unit_ours {
        return Decision::Explain(json!({"kind": "other_copy", "exe": hello["exe"], "version": hello["version"]}));
    }
    Decision::Restart
}

/// The background units as `settle` and `restart_runner` see them. The real
/// one goes through `runner.rs`, whose gate (`may_manage`) is false in every
/// test; tests use a fake that records the calls.
pub trait Units {
    /// The service's `hello`, if one answers. Starts nothing
    fn service_hello(&self) -> Option<Value>;
    fn service_facts(&self, hello: &Value) -> Facts;
    fn stop_service(&self) -> Result<(), String>;
    /// Start the service and return its `hello`
    fn start_service(&self) -> Result<Value, String>;
}

/// What the automatic restart did in this app process, for the panel.
#[derive(Default)]
struct Settled {
    checked: bool,
    record: Option<Value>,
}

fn settled() -> &'static Mutex<Settled> {
    static SETTLED: OnceLock<Mutex<Settled>> = OnceLock::new();
    SETTLED.get_or_init(Mutex::default)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Look once per app process whether the running service is another build,
/// and restart it when it is this app's to restart. Callers that come while
/// it runs wait for it, so the page never talks to the old service. It
/// never restarts the runner and never restarts twice.
pub fn settle(units: &dyn Units) {
    settle_in(settled(), units)
}

fn settle_in(state: &Mutex<Settled>, units: &dyn Units) {
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    if state.checked {
        return;
    }
    state.checked = true;
    let Some(hello) = units.service_hello() else { return };
    state.record = match decide(&hello, &units.service_facts(&hello)) {
        Decision::Nothing => None,
        Decision::Explain(why) => Some(why),
        Decision::Restart => {
            let from = hello["version"].clone();
            let at = now_ms();
            match units.stop_service().and_then(|_| units.start_service()) {
                Ok(new) if differs(&new) => Some(json!({"kind": "unchanged", "version": new["version"], "at": at})),
                Ok(new) => Some(json!({"kind": "updated", "from": from, "to": new["version"], "at": at})),
                Err(e) => Some(json!({"kind": "failed", "from": from, "error": e, "at": at})),
            }
        }
    };
}

/// What `settle` did, for the Background panel; null when nothing.
pub fn service_record() -> Value {
    settled().lock().unwrap_or_else(|e| e.into_inner()).record.clone().unwrap_or(Value::Null)
}

/// The real units of the app's config folder.
pub struct Real<'a> {
    pub dir: &'a Path,
}

impl Units for Real<'_> {
    fn service_hello(&self) -> Option<Value> {
        let socket = crate::harness::socket(self.dir);
        crate::runner::Client::connect_with_timeout(&socket, std::time::Duration::from_secs(3)).and_then(|mut c| c.call(json!({"op": "hello"}))).ok()
    }
    fn service_facts(&self, hello: &Value) -> Facts {
        let exe = crate::peer::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        let socket = crate::harness::socket(self.dir);
        let pid = hello["pid"].as_i64().map(|p| p as i32);
        Facts {
            exe_ours: !exe.is_empty() && hello["exe"].as_str() == Some(exe.as_str()),
            unit_ours: crate::runner::unit_is_ours(&socket, &crate::harness::SERVICE, pid),
            allowed: crate::runner::consent(self.dir) == Some(true),
        }
    }
    fn stop_service(&self) -> Result<(), String> {
        crate::runner::stop_unit(&crate::harness::socket(self.dir), &crate::harness::SERVICE, false)
    }
    fn start_service(&self) -> Result<Value, String> {
        crate::harness::ensure(self.dir)
    }
}

/// One session the runner restart ends, and whether it is resumed.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned<P> {
    pub id: String,
    /// What resumes its conversation; None for a terminal or a session
    /// whose conversation cannot be resumed: it just ends
    pub plan: Option<P>,
}

/// The parts of the runner restart, so the order can be tested with fakes.
pub trait RunnerRestart {
    type Plan;
    /// Record what to resume, before anything is ended
    fn plan(&self) -> Vec<Planned<Self::Plan>>;
    /// Hang up every session, then kill what is left
    fn end_sessions(&self);
    fn stop_runner(&self) -> Result<(), String>;
    /// Start the runner and wait until it answers
    fn start_runner(&self) -> Result<(), String>;
    /// Resume one conversation in the new runner; returns the new id
    fn resume(&self, plan: Self::Plan) -> Result<String, String>;
    /// A planned session that was not resumed ends for good (it is listed
    /// under Earlier)
    fn give_up(&self, id: &str);
}

/// The outcome per session: the new id, or why it was not resumed.
pub type Outcome = Vec<(String, Result<String, String>)>;

/// Restart the runner after the person's dialog: record what to resume,
/// end the sessions, stop the runner, start it, and resume each recorded
/// conversation only after the new runner answers. A resume that fails, or
/// a runner that does not come back, leaves that session ended.
pub fn restart_runner<R: RunnerRestart>(r: &R) -> Outcome {
    let planned = r.plan();
    r.end_sessions();
    let back = r.stop_runner().and_then(|_| r.start_runner());
    let mut out = Vec::new();
    for Planned { id, plan } in planned {
        let result = match (&back, plan) {
            (Err(e), Some(_)) => Err(format!("The runner did not come back: {e}")),
            (_, None) => Err("Not resumed: a terminal, or a conversation that cannot be found again".into()),
            (Ok(()), Some(plan)) => r.resume(plan),
        };
        if result.is_err() {
            r.give_up(&id);
        }
        out.push((id, result));
    }
    out
}

/// The native dialog's text before a runner restart (17780 section 1, with
/// the owner's answer 4 of 17782).
/// `resuming` is how many of the `sessions` the service can resume: a
/// terminal, a conversation it cannot find again or a profile it cannot
/// start ends instead, and the text says so.
pub fn runner_question(sessions: usize, resuming: usize, version: &str) -> String {
    let again = format!("The runner then starts again as version {version}.");
    let ending = sessions.saturating_sub(resuming);
    let restart = match sessions {
        0 => return format!("No session is running. The runner starts again as version {version}."),
        1 => "1 running session restarts".to_string(),
        n => format!("{n} running sessions restart"),
    };
    let what = match (resuming, ending) {
        (_, 0) => "Claude Code and Codex sessions continue their conversations.".to_string(),
        (0, _) => "None of them can continue its conversation: they end, and unsaved work in them is lost.".to_string(),
        (r, e) => format!("{r} continue{} their Claude Code or Codex conversation{}; {e} end{} (terminals, or conversations that cannot be continued), and unsaved work in {} is lost.", if r == 1 { "s" } else { "" }, if r == 1 { "" } else { "s" }, if e == 1 { "s" } else { "" }, if e == 1 { "it" } else { "them" }),
    };
    format!("{restart}: {what}\n\n{again}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn hello(version: &str, build: Option<&str>) -> Value {
        json!({"protocol": 1, "pid": 42, "version": version, "build": build, "exe": "/Applications/Agent MCR.app/Contents/MacOS/agent-mcr"})
    }

    fn ours() -> Facts {
        Facts { exe_ours: true, unit_ours: true, allowed: true }
    }

    #[test]
    fn another_version_or_another_file_is_another_build() {
        assert!(!differs_from(&hello("0.2.1", Some("a")), "0.2.1", Some("a")));
        assert!(differs_from(&hello("0.2.0", Some("a")), "0.2.1", Some("a")), "another version");
        assert!(differs_from(&hello("0.2.2", None), "0.2.1", Some("a")), "a newer one too: a downgrade");
        assert!(differs_from(&hello("0.2.1", Some("b")), "0.2.1", Some("a")), "the same version from another file");
        assert!(!differs_from(&hello("0.2.1", None), "0.2.1", Some("a")), "a unit from before S3: the version decides");
        assert!(differs_from(&json!({"protocol": 1}), "0.2.1", Some("a")), "a unit that does not say");
    }

    #[test]
    fn the_stamp_follows_the_file() {
        let dir = std::env::temp_dir().join(format!("amcr-stamp-{}", crate::runner::random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("agent-mcr");
        std::fs::write(&file, b"one").unwrap();
        let first = stamp_of(&file).unwrap();
        assert_eq!(stamp_of(&file).unwrap(), first);
        // Replaced, as an upgrade does: another file at the same path
        let next = dir.join("next");
        std::fs::write(&next, b"two!").unwrap();
        std::fs::rename(&next, &file).unwrap();
        assert_ne!(stamp_of(&file).unwrap(), first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_this_apps_own_service_of_another_build_is_restarted() {
        let old = hello("0.0.0-old", None);
        assert_eq!(decide(&hello(version(), build().as_deref()), &ours()), Decision::Nothing);
        assert_eq!(decide(&old, &ours()), Decision::Restart);
        assert_eq!(decide(&old, &Facts { allowed: false, ..ours() }), Decision::Nothing);
        for facts in [Facts { exe_ours: false, ..ours() }, Facts { unit_ours: false, ..ours() }] {
            assert!(matches!(decide(&old, &facts), Decision::Explain(why) if why["kind"] == "other_copy"));
        }
    }

    /// A service that answers with what `answers` holds, one per hello.
    struct Fake {
        answers: Mutex<Vec<Option<Value>>>,
        facts: Facts,
        calls: Mutex<Vec<&'static str>>,
        comes_back: bool,
    }

    impl Fake {
        fn new(first: Value, then: Value) -> Self {
            Fake { answers: Mutex::new(vec![Some(first), Some(then)]), facts: ours(), calls: Mutex::default(), comes_back: true }
        }
        fn calls(&self) -> Vec<&'static str> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Units for Fake {
        fn service_hello(&self) -> Option<Value> {
            self.calls.lock().unwrap().push("hello");
            self.answers.lock().unwrap().first().cloned().flatten()
        }
        fn service_facts(&self, _: &Value) -> Facts {
            self.facts.clone()
        }
        fn stop_service(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("stop");
            self.answers.lock().unwrap().remove(0);
            Ok(())
        }
        fn start_service(&self) -> Result<Value, String> {
            self.calls.lock().unwrap().push("start");
            if !self.comes_back {
                return Err("The harness service did not start: gone".into());
            }
            self.answers.lock().unwrap().first().cloned().flatten().ok_or("none".into())
        }
    }

    fn current() -> Value {
        hello(version(), build().as_deref())
    }

    #[test]
    fn the_service_is_restarted_once_and_says_so() {
        let state = Mutex::default();
        let fake = Fake::new(hello("0.0.0-old", None), current());
        settle_in(&state, &fake);
        assert_eq!(fake.calls(), ["hello", "stop", "start"]);
        let record = state.lock().unwrap().record.clone().unwrap();
        assert_eq!((record["kind"].as_str(), record["from"].as_str(), record["to"].as_str()), (Some("updated"), Some("0.0.0-old"), Some(version())));
        // Once per app process: a focus later asks nothing
        settle_in(&state, &fake);
        assert_eq!(fake.calls().len(), 3);
    }

    #[test]
    fn a_service_that_still_differs_is_explained_and_not_restarted_again() {
        let state = Mutex::default();
        let fake = Fake::new(hello("0.0.0-old", None), hello("0.0.0-old", None));
        settle_in(&state, &fake);
        settle_in(&state, &fake);
        assert_eq!(fake.calls(), ["hello", "stop", "start"]);
        assert_eq!(state.lock().unwrap().record.as_ref().unwrap()["kind"], "unchanged");
    }

    #[test]
    fn a_service_that_does_not_come_back_is_not_tried_again() {
        let state = Mutex::default();
        let fake = Fake { comes_back: false, ..Fake::new(hello("0.0.0-old", None), current()) };
        settle_in(&state, &fake);
        settle_in(&state, &fake);
        assert_eq!(fake.calls(), ["hello", "stop", "start"]);
        assert_eq!(state.lock().unwrap().record.as_ref().unwrap()["kind"], "failed");
    }

    #[test]
    fn another_copys_service_is_never_stopped() {
        for facts in [Facts { exe_ours: false, ..ours() }, Facts { unit_ours: false, ..ours() }, Facts { allowed: false, ..ours() }] {
            let state = Mutex::default();
            let fake = Fake { facts, ..Fake::new(hello("0.0.0-old", None), current()) };
            settle_in(&state, &fake);
            assert_eq!(fake.calls(), ["hello"]);
        }
        // No service running: nothing to do, and the next start is the new program
        let state = Mutex::default();
        let fake = Fake { answers: Mutex::new(vec![None]), ..Fake::new(current(), current()) };
        settle_in(&state, &fake);
        assert_eq!(fake.calls(), ["hello"]);
        assert!(state.lock().unwrap().record.is_none());
    }

    #[test]
    fn callers_at_once_restart_once() {
        let state = std::sync::Arc::new(Mutex::default());
        let fake = std::sync::Arc::new(Fake::new(hello("0.0.0-old", None), current()));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (state, fake) = (state.clone(), fake.clone());
                std::thread::spawn(move || settle_in(&state, &*fake))
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(fake.calls(), ["hello", "stop", "start"]);
    }

    /// The real units in a folder that is not the app's: nothing is
    /// stopped, and no launchctl runs (it would panic in a test).
    #[test]
    fn the_real_units_of_another_folder_are_left_alone() {
        let dir = crate::ipc::test_socket_dir(&format!("upg{}", crate::runner::random_id()));
        let real = Real { dir: &dir };
        assert!(real.service_hello().is_none());
        let facts = real.service_facts(&hello("0.0.0-old", None));
        assert!(!facts.unit_ours && !facts.allowed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A runner restart in fakes: the calls in order.
    struct Restart {
        calls: RefCell<Vec<String>>,
        runner_back: bool,
        refuse: &'static str,
    }

    impl RunnerRestart for Restart {
        type Plan = String;
        fn plan(&self) -> Vec<Planned<String>> {
            self.calls.borrow_mut().push("plan".into());
            vec![
                Planned { id: "claude".into(), plan: Some("claude-conv".into()) },
                Planned { id: "shell".into(), plan: None },
                Planned { id: "codex".into(), plan: Some("codex-conv".into()) },
            ]
        }
        fn end_sessions(&self) {
            self.calls.borrow_mut().push("end".into());
        }
        fn stop_runner(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("stop".into());
            Ok(())
        }
        fn start_runner(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("start".into());
            if self.runner_back { Ok(()) } else { Err("it did not answer".into()) }
        }
        fn resume(&self, plan: String) -> Result<String, String> {
            self.calls.borrow_mut().push(format!("resume {plan}"));
            if plan == self.refuse { Err("no transcript".into()) } else { Ok(format!("new-{plan}")) }
        }
        fn give_up(&self, id: &str) {
            self.calls.borrow_mut().push(format!("give up {id}"));
        }
    }

    #[test]
    fn the_runner_restart_records_first_and_resumes_after_the_new_runner_answers() {
        let r = Restart { calls: RefCell::default(), runner_back: true, refuse: "codex-conv" };
        let out = restart_runner(&r);
        assert_eq!(
            *r.calls.borrow(),
            ["plan", "end", "stop", "start", "resume claude-conv", "give up shell", "resume codex-conv", "give up codex"]
        );
        assert_eq!(out[0], ("claude".to_string(), Ok("new-claude-conv".to_string())));
        assert!(out[1].1.is_err() && out[2].1.is_err());
    }

    #[test]
    fn a_runner_that_does_not_come_back_resumes_nothing() {
        let r = Restart { calls: RefCell::default(), runner_back: false, refuse: "" };
        let out = restart_runner(&r);
        assert!(!r.calls.borrow().iter().any(|c| c.starts_with("resume")));
        assert_eq!(r.calls.borrow().iter().filter(|c| c.starts_with("give up")).count(), 3);
        assert!(out[0].1.as_ref().unwrap_err().contains("did not come back"));
    }

    #[test]
    fn the_runner_question_says_who_restarts_and_who_ends() {
        assert_eq!(runner_question(0, 0, "0.2.1"), "No session is running. The runner starts again as version 0.2.1.");
        assert_eq!(runner_question(1, 1, "0.2.1"), "1 running session restarts: Claude Code and Codex sessions continue their conversations.\n\nThe runner then starts again as version 0.2.1.");
        assert!(runner_question(3, 2, "0.2.1").starts_with("3 running sessions restart: 2 continue their Claude Code or Codex conversations; 1 ends (terminals, or conversations that cannot be continued), and unsaved work in it is lost."));
        assert!(runner_question(2, 0, "0.2.1").starts_with("2 running sessions restart: None of them can continue its conversation"));
    }
}
