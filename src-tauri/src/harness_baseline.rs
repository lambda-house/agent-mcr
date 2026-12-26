//! MCR-293 I1 and I12: a baseline driver. Fixed inputs drive the service's
//! decisions, and after each step the trace takes what main decides: the
//! step's return value, what was typed into a terminal (the test recorder,
//! never a runner), attention, tasks, the queue and notices (all in the
//! store) and the store's image without `numbers`, plus the count of state
//! files written. Times are normalised to 0 and generated ids to their order
//! of appearance, the test binary's path in typed text to `<exe>`; the
//! layout number is left out (3 at the base, 4 since MCR-293, the one
//! intended difference), and so is what was added since: a session's
//! `turnHeard` (MCR-695), `handIn` and `modeNow` (MCR-702), and the store parts
//! `prompts` (MCR-702) and `ended_tracks` (MCR-727), which must cost no write
//! of their own.
//! `a pump` and every later step count one write fewer than the base (MCR-339:
//! a claimed task and the session's state are one update) and one more for
//! each task or notice typed (MCR-725: its attempt ends in the file too). The driver uses only what main had before MCR-293, so the
//! same file runs at the integration base, where `MCR_BASELINE_WRITE` makes
//! it write the golden trace that this build compares with.

use super::{apply_hook, apply_look, lock, saved, Attention, Harness, Message, Seen, Tracked};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const GOLDEN: &str = "src/harness_baseline.golden.json";

/// Times (ms since 1970) become 0; generated ids become `#n` in order of appearance.
fn normalise(v: &mut Value, ids: &mut BTreeMap<String, String>) {
    let generated = |s: &str| s.len() >= 10 && s.chars().skip(1).all(|c| c.is_ascii_hexdigit()) && s.chars().any(|c| c.is_ascii_digit());
    let name = |s: &str, ids: &mut BTreeMap<String, String>| {
        let n = ids.len();
        ids.entry(s.to_string()).or_insert_with(|| format!("#{n}")).clone()
    };
    match v {
        Value::Number(n) if n.as_u64().is_some_and(|n| n >= 1_000_000_000_000) => *v = json!(0),
        Value::String(s) if generated(s) => *v = json!(name(s, ids)),
        Value::Array(all) => all.iter_mut().for_each(|x| normalise(x, ids)),
        Value::Object(map) => {
            let old = std::mem::take(map);
            for (k, mut x) in old {
                normalise(&mut x, ids);
                let k = if generated(&k) { name(&k, ids) } else { k };
                map.insert(k, x);
            }
        }
        _ => {}
    }
}

struct Trace {
    h: Harness,
    dir: PathBuf,
    steps: Vec<Value>,
    ids: BTreeMap<String, String>,
}

impl Trace {
    fn record(&mut self, step: &str, ret: Value) {
        let mut image: Value = serde_json::from_slice(&saved(&lock(&self.h.store)).unwrap()).unwrap();
        let mut typed = json!(lock(&self.h.typed).clone().unwrap_or_default());
        let writes = self.h.control(&json!({"op": "stats"})).unwrap()["stats"]["store"]["writes"].clone();
        let mut ret = ret;
        for left_out in ["schema", "prompts", "ended_tracks"] {
            image.as_object_mut().unwrap().remove(left_out);
        }
        for row in image["sessions"].as_object_mut().unwrap().values_mut() {
            for added in ["turnHeard", "handIn", "modeNow"] {
                row.as_object_mut().unwrap().remove(added);
            }
        }
        // As it stands in the JSON text: a Windows path's `\` is escaped there (MCR-397)
        let exe = serde_json::to_string(&crate::peer::current_exe().unwrap().display().to_string()).unwrap();
        typed = serde_json::from_str(&typed.to_string().replace(&exe[1..exe.len() - 1], "<exe>")).unwrap();
        for v in [&mut image, &mut typed, &mut ret] {
            normalise(v, &mut self.ids);
        }
        self.steps.push(json!({"step": step, "ret": ret, "typed": typed, "writes": writes, "store": image}));
    }

    /// A hook, a little after the last one, so a hook that only stamps a
    /// time always writes and the count of writes is the same on each run.
    fn hook(&mut self, id: &str, event: &str, payload: Value) {
        std::thread::sleep(std::time::Duration::from_millis(2));
        let ret = self.h.update(|s| apply_hook(s, id, event, &payload));
        self.record(&format!("{id} {event}"), json!(ret));
    }

    fn block(&self, on: bool) {
        let tmp = self.dir.join("harness-state.json.tmp");
        if on {
            let _ = std::fs::remove_file(&tmp);
            std::fs::create_dir_all(tmp.join("in")).unwrap();
        } else {
            std::fs::remove_dir_all(&tmp).unwrap();
        }
    }
}

fn row(profile: &str, state: &str) -> Tracked {
    Tracked { profile: profile.into(), state: state.into(), hooked: true, precise: true, ..Tracked::default() }
}

/// The trace: hooks of each kind, a look and its answer, subagents' dialogs
/// over a turn's end, harness writers (a task typed and requeued, a notice),
/// an exit, failed writes and their recovery.
fn trace(dir: &Path) -> Vec<Value> {
    let h = Harness::open(dir);
    *lock(&h.typed) = Some(Vec::new());
    for id in ["a", "b"] {
        lock(&h.shown).insert(id.into(), super::tests::claude_idle_screen());
    }
    let mut t = Trace { h, dir: dir.to_path_buf(), steps: Vec::new(), ids: BTreeMap::new() };
    t.h.update(|s| {
        s.sessions.insert("a".into(), row("claude", "starting"));
        s.sessions.insert("b".into(), row("claude", "starting"));
        s.sessions.insert("q".into(), row("qwen", "starting"));
    });
    t.record("insert", Value::Null);
    t.hook("a", "SessionStart", json!({"source": "startup"}));
    t.hook("a", "UserPromptSubmit", json!({"prompt": "go"}));
    t.hook("a", "Notification", json!({"notification_type": "permission_prompt", "message": "Claude needs your permission to use Bash"}));
    // MCR-539: this step now includes the proof of an empty composer.
    // Keep the original write count by recording both in the same update.
    let ret = t.h.update(|s| {
        let ret = apply_hook(s, "a", "PostToolUse", &json!({"tool_name": "Bash"}));
        let mark = super::prompt_mark(&s.sessions["a"]).unwrap().clone();
        super::finish_claude_prompt(s, "a", &mark);
        ret
    });
    t.record("a PostToolUse", json!(ret));
    t.hook("a", "Stop", json!({"last_assistant_message": "done"}));
    t.hook("a", "Stop", json!({}));
    t.hook("q", "SessionStart", json!({"source": "startup"}));
    t.hook("q", "Notification", json!({"agent_id": "s1", "notification_type": "permission_prompt", "message": "a child asks"}));
    t.hook("q", "UserPromptSubmit", json!({"prompt": "more"}));
    t.hook("q", "Stop", json!({}));
    t.hook("q", "PostToolUse", json!({"agent_id": "s1", "tool_name": "Bash"}));
    t.hook("b", "SessionStart", json!({"source": "startup"}));
    let ret = t.h.update(|s| apply_look(s, "b", Seen::Asking("Allow this?".into()), 1));
    t.record("b look asking", json!(ret));
    t.hook("b", "Notification", json!({"agent_id": "s2", "notification_type": "permission_prompt"}));
    t.hook("b", "PostToolUse", json!({"agent_id": "s2"}));
    let ret = t.h.update(|s| apply_look(s, "b", Seen::Answered { announced: false }, 2));
    t.record("b look answered", json!(ret));
    // A task: taken, typed, and the session's sign
    t.h.update(|s| s.add_task_for_test("a", "do it"));
    t.h.pump("a");
    t.record("a pump", Value::Null);
    t.hook("a", "UserPromptSubmit", json!({"prompt": "do it"}));
    t.hook("a", "Stop", json!({"last_assistant_message": "did it"}));
    // A requeue, a notice and a message nobody was told of yet
    t.h.update(|s| s.add_task_for_test("b", "later"));
    let ret = t.h.update(|s| s.next("b", false).map(|t| t.id));
    t.record("b next", json!(ret));
    t.h.update(|s| s.set_state("b", "working"));
    t.h.update(|s| s.requeue("b"));
    t.record("b requeue", Value::Null);
    t.h.update(|s| {
        s.post(Message { from: "a".into(), to: "b".into(), text: "hello".into(), ..Message::default() });
    });
    t.h.nudge("b");
    t.record("b nudge", Value::Null);
    // A report mark and its end
    t.h.update(|s| s.sessions.get_mut("a").unwrap().attention = Some(Attention { kind: "assessment".into(), text: "look".into(), since: 1, report: Some("done".into()), ..Attention::default() }));
    t.record("a report", Value::Null);
    // Failed writes, a reversal, and the recovery
    t.block(true);
    t.hook("a", "UserPromptSubmit", json!({}));
    t.h.update(|_| ());
    t.record("blocked idle update", Value::Null);
    t.block(false);
    t.h.update(|_| ());
    t.record("unblocked", Value::Null);
    t.block(true);
    t.h.update(|s| s.sessions.get_mut("b").unwrap().status = "x".into());
    t.h.update(|s| s.sessions.get_mut("b").unwrap().status = String::new());
    t.record("blocked reversal", Value::Null);
    t.block(false);
    t.h.update(|_| ());
    t.record("after reversal", Value::Null);
    let ret = t.h.update(|s| s.end("q"));
    t.record("q end", json!(ret));
    t.hook("q", "Stop", json!({}));
    let ids: std::collections::BTreeSet<&str> = ["a", "b"].into_iter().collect();
    let ret = t.h.update(|s| s.keep_listed(&ids));
    t.record("keep listed", json!(ret));
    t.steps
}

#[test]
fn i1_decisions_and_writes_equal_the_integration_base() {
    let dir = std::env::temp_dir().join(format!("mcr-baseline-{}", crate::runner::random_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let steps = trace(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN);
    let mine = serde_json::to_string_pretty(&steps).unwrap();
    if std::env::var("MCR_BASELINE_WRITE").is_ok() {
        std::fs::write(&golden, &mine).unwrap();
        return;
    }
    let expected: Vec<Value> = serde_json::from_slice(&std::fs::read(&golden).expect("the golden trace of the integration base")).unwrap();
    assert_eq!(steps.len(), expected.len());
    for (mine, base) in steps.iter().zip(&expected) {
        assert_eq!(mine, base, "step {}", base["step"]);
    }
}
