//! The prompt ledger (MCR-702 part 2, section 7 of docs/PERMISSION_PROMPTS_DESIGN.md):
//! which prompts a session waited at, and how long. It is read from the marks
//! after every change of the store (`note_prompts`), so no place that sets or
//! clears a mark can forget it, and it decides nothing: no mark, state or
//! answer depends on it.
//!
//! It keeps a kind, a tool's name and times. Never what was asked: no mark's
//! text is copied here.
//!
//! A child module of `harness`, so that it reads the store's own fields.

use super::{adapter, is_held_mark, prompt_mark, Attention, Store, Tracked, ENDED, LOOKED};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Ended prompts kept one by one: per session, and in all. The oldest go
/// first, in all those of forgotten sessions before the others. `sums` still
/// counts what went. An entry is some 115 bytes, and the whole state file is
/// written at each change of the store.
const MAX_EACH: usize = 100;
const MAX_ALL: usize = 1_000;
/// Open prompts followed per session: its own, a held line, its subagents'
const MAX_OPEN: usize = 32;
/// The longest tool name taken
const MAX_TOOL: usize = 64;

/// What a prompt asked for. `Tool` is also what is recorded where the harness
/// cannot tell for sure.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Trust,
    Plan,
    Tool,
    /// Nothing says this one for sure yet, so nothing records it
    Sandbox,
    Held,
}

/// Who told of a prompt. One prompt can be told of by several, each with a
/// mark of its own; the same one telling again is another prompt.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
enum Teller {
    /// The session's title or screen
    Look,
    /// The agent's notification to its terminal
    Notice,
    /// The plan tool's start, ahead of its dialog
    Start,
    /// The agent's hook of the prompt itself
    Hook,
}

/// A prompt that stands.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Open {
    kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool: Option<String>,
    agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
    start: u64,
    /// `since` of the mark that told of it last
    #[serde(default)]
    mark: u64,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    told: BTreeSet<Teller>,
    /// The subagent that asks (`Tracked::child_asks`); dropped at its end
    #[serde(default, skip_serializing_if = "Option::is_none")]
    child: Option<String>,
}

/// A prompt that ended.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Ended {
    kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool: Option<String>,
    agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
    start: u64,
    end: u64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
struct Sum {
    count: u64,
    ms: u64,
}

/// One session's prompts.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub(super) struct Log {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    open: Vec<Open>,
    ended: Vec<Ended>,
    /// Every prompt that ended, those no longer in `ended` too
    sums: BTreeMap<Kind, Sum>,
}

/// A tool's name as an agent gave it, or None: never a part of one, and
/// nothing that could be a command, a path or a sentence.
pub(super) fn tool_name(name: &str) -> Option<String> {
    let fits = !name.is_empty() && name.len() <= MAX_TOOL && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'));
    fits.then(|| name.to_string())
}

/// The tool a notice of the form "… needs your permission to use Bash" names.
pub(super) fn noticed_tool(message: &str) -> Option<String> {
    let (_, name) = message.split_once(" needs your permission to use ")?;
    tool_name(name.trim().trim_end_matches('.'))
}

/// What the foreground's mark says of its prompt.
fn told(t: &Tracked, a: &Attention) -> (Kind, Teller) {
    if a.plan {
        return (Kind::Plan, if a.ahead { Teller::Start } else { Teller::Hook });
    }
    if a.guess {
        // The agent's own question at its start, before it can have drawn
        // anything else. The same words later may be quoted: not sure
        let trust = a.was == "starting" && a.text.strip_prefix(LOOKED).is_some_and(|q| adapter(&t.profile).trust_question(q));
        return (if trust { Kind::Trust } else { Kind::Tool }, Teller::Look);
    }
    (Kind::Tool, if a.notice { Teller::Notice } else { Teller::Hook })
}

/// The prompt mark of the session's foreground; a subagent's is told by `child_asks`.
fn front(t: &Tracked) -> Option<&Attention> {
    prompt_mark(t).filter(|a| !a.child)
}

/// A line that holds waiting work, as the operator was told: with a mark of
/// its own, or behind the session's report.
fn holds(t: &Tracked) -> bool {
    t.attention.as_ref().is_some_and(|a| a.report.is_none() && is_held_mark(&a.text)) || t.waiting_work.as_deref().is_some_and(is_held_mark)
}

impl Open {
    fn new(t: &Tracked, kind: Kind, start: u64) -> Open {
        Open { kind, tool: None, agent: t.profile.clone(), profile: t.agent_profile.as_ref().map(|p| p.id.clone()), start, mark: start, told: BTreeSet::new(), child: None }
    }

    fn is_front(&self) -> bool {
        self.child.is_none() && self.kind != Kind::Held
    }

    /// Whether a later mark is of this prompt: another teller's, and not of a
    /// kind that both are sure of and that differs.
    fn same(&self, kind: Kind, by: Teller) -> bool {
        let unsure = self.kind == Kind::Tool && !self.told.contains(&Teller::Hook);
        !self.told.contains(&by) && (self.kind == kind || unsure || (kind == Kind::Tool && by != Teller::Hook))
    }

    /// Takes what a mark says more; never less than is known.
    fn learn(&mut self, kind: Kind, tool: &Option<String>) {
        if self.kind == Kind::Tool && kind != Kind::Tool {
            self.kind = kind;
        }
        if self.tool.is_none() && tool.is_some() {
            self.tool.clone_from(tool);
        }
    }
}

impl Log {
    /// Ends the open prompts for which `stands` is false. Whether any did.
    fn close(&mut self, now: u64, stands: impl Fn(&Open) -> bool) -> bool {
        let (open, over): (Vec<Open>, Vec<Open>) = std::mem::take(&mut self.open).into_iter().partition(stands);
        self.open = open;
        let any = !over.is_empty();
        for Open { kind, tool, agent, profile, start, .. } in over {
            let end = now.max(start);
            let sum = self.sums.entry(kind).or_default();
            sum.count = sum.count.saturating_add(1);
            sum.ms = sum.ms.saturating_add(end - start);
            self.ended.push(Ended { kind, tool, agent, profile, start, end });
        }
        self.cap();
        any
    }

    fn cap(&mut self) {
        self.ended.drain(..self.ended.len().saturating_sub(MAX_EACH));
    }

    /// Brings the open prompts to what the session shows now. Whether one ended.
    fn follow(&mut self, t: &Tracked, now: u64) -> bool {
        let mark = front(t).map(|a| (a, told(t, a)));
        let held = holds(t);
        let ended = self.open.iter().any(|o| !o.stands(t, held, mark)) && self.close(now, |o| o.stands(t, held, mark));
        if let Some((a, (kind, by))) = mark {
            match self.open.iter_mut().find(|o| o.is_front()) {
                Some(o) => {
                    if o.mark != a.since {
                        o.mark = a.since;
                        o.told.insert(by);
                    }
                    o.learn(kind, &a.tool);
                }
                None => self.open.push(Open { tool: a.tool.clone(), mark: a.since, told: BTreeSet::from([by]), ..Open::new(t, kind, a.since.min(now)) }),
            }
        }
        if held && !self.open.iter().any(|o| o.kind == Kind::Held) {
            self.open.push(Open::new(t, Kind::Held, now));
        }
        for child in &t.child_asks {
            if self.open.len() < MAX_OPEN && !self.open.iter().any(|o| o.child.as_ref() == Some(child)) {
                self.open.push(Open { child: Some(child.clone()), ..Open::new(t, Kind::Tool, now) });
            }
        }
        ended
    }
}

impl Open {
    /// Whether the session still waits at this prompt.
    fn stands(&self, t: &Tracked, held: bool, mark: Option<(&Attention, (Kind, Teller))>) -> bool {
        match &self.child {
            Some(child) => t.child_asks.contains(child),
            None if self.kind == Kind::Held => held,
            None => mark.is_some_and(|(a, (kind, by))| a.since == self.mark || self.same(kind, by)),
        }
    }
}

impl Store {
    /// Brings the ledger to the marks as they stand. Run by `Harness::update`
    /// after `trim`, so that it goes to the file in the same write as the
    /// change. It compares the open prompts with the marks, not the store with
    /// an earlier one: nothing is copied, and a session that waits for nothing
    /// costs a look at three fields.
    pub(super) fn note_prompts(&mut self, now: u64) {
        let Store { sessions, prompts, .. } = self;
        let mut ended = false;
        for (id, t) in sessions.iter() {
            let waits = t.state != ENDED && (front(t).is_some() || !t.child_asks.is_empty() || holds(t));
            match prompts.get_mut(id) {
                Some(log) if waits => ended |= log.follow(t, now),
                Some(log) if !log.open.is_empty() => ended |= log.close(now, |_| false),
                None if waits => {
                    prompts.entry(id.clone()).or_default().follow(t, now);
                }
                _ => {}
            }
        }
        for (_, log) in prompts.iter_mut().filter(|(id, log)| !log.open.is_empty() && !sessions.contains_key(*id)) {
            ended |= log.close(now, |_| false);
        }
        if ended {
            self.cap_prompts();
        }
    }

    fn cap_prompts(&mut self) {
        let Store { sessions, prompts, .. } = self;
        let mut all: usize = prompts.values().map(|l| l.ended.len()).sum();
        while all > MAX_ALL {
            let oldest = prompts.iter().filter_map(|(id, l)| l.ended.first().map(|e| (sessions.contains_key(id), e.end, id))).min().map(|(_, _, id)| id.clone());
            let Some(log) = oldest.and_then(|id| prompts.get_mut(&id)) else { break };
            log.ended.remove(0);
            all -= 1;
        }
        prompts.retain(|id, l| sessions.contains_key(id) || !l.ended.is_empty());
    }

    /// A restarted session keeps its prompts under its new id, where it may
    /// have waited at one already.
    pub(super) fn move_prompts(&mut self, from: &str, to: &str, now: u64) {
        let Some(mut old) = self.prompts.remove(from) else { return };
        old.close(now, |_| false);
        let log = self.prompts.entry(to.to_string()).or_default();
        old.ended.append(&mut log.ended);
        log.ended = old.ended;
        log.cap();
        for (kind, more) in old.sums {
            let sum = log.sums.entry(kind).or_default();
            sum.count = sum.count.saturating_add(more.count);
            sum.ms = sum.ms.saturating_add(more.ms);
        }
    }

    /// What a session's row shows of its prompts: how many ended and how long
    /// they stood, by kind, and those that stand. Nothing for one without any.
    pub(super) fn prompts_view(&self, id: &str, running: bool) -> Option<Value> {
        let log = self.prompts.get(id)?;
        let open: Vec<Value> = log.open.iter().filter(|_| running).map(|o| json!({ "kind": o.kind, "tool": o.tool, "start": o.start })).collect();
        (!open.is_empty() || !log.sums.is_empty()).then(|| json!({ "ended": log.sums, "open": open }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{apply_hook, apply_look, lock, now_ms, read_store, saved, Harness, Message, Seen, HELD_MARK, STATE_FILE, STORE_SCHEMA};
    use super::*;
    use std::path::PathBuf;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("mcr-prompts-{}", crate::runner::random_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn row(profile: &str, state: &str) -> Tracked {
        Tracked { profile: profile.into(), state: state.into(), hooked: true, precise: true, ..Tracked::default() }
    }

    fn store(id: &str, t: Tracked) -> Store {
        let mut s = Store::default();
        s.sessions.insert(id.into(), t);
        s
    }

    /// One change as `Harness::update` makes it.
    fn change(s: &mut Store, f: impl FnOnce(&mut Store)) {
        f(s);
        s.trim();
        s.note_prompts(now_ms());
    }

    /// A hook of session `a`, later than the last mark.
    fn hook(s: &mut Store, event: &str, payload: Value) {
        std::thread::sleep(std::time::Duration::from_millis(2));
        change(s, |s| {
            apply_hook(s, "a", event, &payload);
        });
    }

    fn notice(s: &mut Store, message: &str) {
        hook(s, "Notification", json!({"notification_type": "permission_prompt", "message": message}));
    }

    fn request(s: &mut Store, tool: &str, command: &str) {
        hook(s, "codex-hook", json!({"hook_event_name": "PermissionRequest", "tool_name": tool, "command": command, "reason": "because of a secret reason"}));
    }

    fn mark(s: &mut Store, a: Attention) {
        s.sessions.get_mut("a").unwrap().attention = Some(a);
    }

    fn prompt(text: &str, since: u64) -> Attention {
        Attention { kind: "permission".into(), text: text.into(), since, ..Attention::default() }
    }

    fn ended(s: &Store) -> Vec<(Kind, Option<&str>)> {
        s.prompts.get("a").map(|l| l.ended.iter().map(|e| (e.kind, e.tool.as_deref())).collect()).unwrap_or_default()
    }

    fn open(s: &Store) -> Vec<(Kind, Option<&str>)> {
        s.prompts.get("a").map(|l| l.open.iter().map(|e| (e.kind, e.tool.as_deref())).collect()).unwrap_or_default()
    }

    const BASH: &str = "Claude needs your permission to use Bash";

    #[test]
    fn a_prompt_that_ends_is_one_entry_with_its_times() {
        let mut t = row("claude", "working");
        t.agent_profile = Some(crate::profiles::ProfileRef { id: "validator".into(), ..Default::default() });
        let mut s = store("a", t);
        mark(&mut s, Attention { tool: Some("Bash".into()), ..prompt("rm -rf /secret", 1_000) });
        s.note_prompts(1_500);
        s.note_prompts(9_000);
        assert_eq!((open(&s), ended(&s)), (vec![(Kind::Tool, Some("Bash"))], vec![]));
        s.sessions.get_mut("a").unwrap().attention = None;
        s.note_prompts(61_000);
        s.note_prompts(99_000);
        let log = &s.prompts["a"];
        assert_eq!(log.ended, [Ended { kind: Kind::Tool, tool: Some("Bash".into()), agent: "claude".into(), profile: Some("validator".into()), start: 1_000, end: 61_000 }]);
        assert!(log.open.is_empty() && log.sums[&Kind::Tool] == Sum { count: 1, ms: 60_000 });
        assert_eq!(s.prompts_view("a", true).unwrap(), json!({"open": [], "ended": {"tool": {"count": 1, "ms": 60_000}}}));
    }

    #[test]
    fn every_way_a_prompt_ends_counts_once() {
        type End = fn(&mut Store);
        let ends: [(&str, End); 7] = [
            ("answered", |s| hook(s, "PostToolUse", json!({"tool_name": "Bash"}))),
            ("the turn ends", |s| hook(s, "Stop", json!({}))),
            ("the operator's prompt", |s| hook(s, "UserPromptSubmit", json!({}))),
            ("interrupted, seen on the screen", |s| change(s, |s| { s.sessions.get_mut("a").unwrap().attention = None; })),
            ("the session ends", |s| change(s, |s| { s.end("a"); })),
            ("its record goes", |s| change(s, |s| { s.sessions.remove("a"); })),
            ("the runner lists it no more", |s| change(s, |s| { s.keep_listed(&BTreeSet::new()); })),
        ];
        for (what, end) in ends {
            // Codex, whose answer a tool's hook shows; Claude Code's own waits for the screen
            let mut s = store("a", row("codex", "working"));
            request(&mut s, "Bash", "git push");
            assert_eq!(open(&s), [(Kind::Tool, Some("Bash"))], "{what}");
            end(&mut s);
            change(&mut s, |_| {});
            assert_eq!((open(&s), ended(&s)), (vec![], vec![(Kind::Tool, Some("Bash"))]), "{what}");
        }
    }

    #[test]
    fn another_prompt_in_its_place_is_another_entry() {
        let mut s = store("a", row("codex", "working"));
        request(&mut s, "Bash", "one");
        request(&mut s, "apply_patch", "two");
        assert_eq!((open(&s), ended(&s)), (vec![(Kind::Tool, Some("apply_patch"))], vec![(Kind::Tool, Some("Bash"))]));
        // A plan declined with no hook in between, then a tool's prompt
        let mut s = store("a", Tracked { agent_session: Some("S".into()), ..row("claude", "working") });
        hook(&mut s, "PreToolUse", json!({"session_id": "S", "tool_name": "ExitPlanMode", "plan": "the plan"}));
        notice(&mut s, BASH);
        assert_eq!((open(&s), ended(&s)), (vec![(Kind::Tool, Some("Bash"))], vec![(Kind::Plan, None)]));
        notice(&mut s, BASH);
        assert_eq!(s.prompts["a"].ended.len(), 2);
    }

    #[test]
    fn one_prompt_told_of_by_several_counts_once() {
        // Codex: its title, its hook, its terminal's notification, then the next request
        let mut s = store("a", row("codex", "working"));
        change(&mut s, |s| { apply_look(s, "a", Seen::Asking("Seen in its terminal: Would you like to run the following command? $ ls".into()), now_ms()); });
        let start = s.prompts["a"].open[0].start;
        request(&mut s, "Bash", "ls");
        std::thread::sleep(std::time::Duration::from_millis(2));
        change(&mut s, |s| mark(s, Attention { notice: true, unsaved: true, ..prompt("Approval requested: ls", now_ms()) }));
        assert_eq!((open(&s), ended(&s)), (vec![(Kind::Tool, Some("Bash"))], vec![]));
        assert_eq!(s.prompts["a"].open[0].start, start, "from its first sign");
        request(&mut s, "Bash", "pwd");
        assert_eq!((open(&s).len(), ended(&s).len()), (1, 1));
        // Claude Code: the plan tool's start, then its notice
        let mut s = store("a", Tracked { agent_session: Some("S".into()), ..row("claude", "working") });
        hook(&mut s, "PreToolUse", json!({"session_id": "S", "tool_name": "ExitPlanMode", "plan": "the plan"}));
        notice(&mut s, "Claude Code needs your approval for the plan");
        assert_eq!((open(&s), ended(&s)), (vec![(Kind::Plan, None)], vec![]));
    }

    #[test]
    fn a_subagents_dialog_behind_the_foregrounds_prompt_counts_once() {
        let mut s = store("a", row("qwen", "working"));
        let asks = |s: &mut Store, agent: &str| hook(s, "Notification", json!({"agent_id": agent, "notification_type": "permission_prompt", "message": "a child asks"}));
        asks(&mut s, "sub-1");
        assert_eq!(open(&s), [(Kind::Tool, None)]);
        // The operator's prompt takes the mark away, and `keep_child_marks` brings it back
        change(&mut s, |s| s.sessions.get_mut("a").unwrap().attention = None);
        assert!(s.sessions["a"].attention.as_ref().unwrap().child);
        // The foreground's own prompt stands in front of it, and goes
        notice(&mut s, "Qwen Code needs your permission to use edit");
        assert_eq!((open(&s).len(), ended(&s).len()), (2, 0));
        change(&mut s, |s| s.sessions.get_mut("a").unwrap().attention = None);
        assert_eq!((open(&s), ended(&s)), (vec![(Kind::Tool, None)], vec![(Kind::Tool, Some("edit"))]));
        asks(&mut s, "sub-2");
        hook(&mut s, "SubagentStop", json!({"agent_id": "sub-1"}));
        assert_eq!((open(&s).len(), ended(&s).len()), (1, 2), "each subagent's is its own");
        hook(&mut s, "SubagentStop", json!({"agent_id": "sub-2"}));
        assert_eq!((open(&s).len(), ended(&s).len()), (0, 3));
        assert!(!serde_json::to_string(&s.prompts).unwrap().contains("sub-"));
    }

    #[test]
    fn reports_and_the_harnesss_own_marks_are_no_prompts() {
        let assessment = |text: &str| Attention { kind: "assessment".into(), text: text.into(), since: 5, ..Attention::default() };
        for a in [
            Attention { report: Some("needs_human".into()), ..assessment("Which one?") },
            Attention { report: Some("done".into()), ..assessment(HELD_MARK) },
            Attention { kind: "notification".into(), ..assessment("Look here") },
            Attention { own: true, ahead: true, ..prompt("The input box was not seen", 5) },
            Attention { untaken: Some("task".into()), ..assessment("The task was not taken") },
        ] {
            let mut s = store("a", row("codex", "idle"));
            mark(&mut s, a.clone());
            s.note_prompts(10);
            s.sessions.get_mut("a").unwrap().attention = None;
            s.note_prompts(20);
            assert!(s.prompts.is_empty() && s.prompts_view("a", true).is_none(), "{a:?}");
        }
    }

    /// The line that holds waiting work is one wait, told with a mark of its
    /// own or behind the session's report.
    #[test]
    fn a_held_line_counts_once_whichever_way_it_is_told() {
        let mut s = store("a", Tracked { draft: true, ..row("claude", "idle") });
        s.messages.insert("m".into(), Message { id: "m".into(), to: "a".into(), ..Message::default() });
        s.sessions.get_mut("a").unwrap().attention = Some(Attention { kind: "assessment".into(), text: "x".into(), report: Some("done".into()), since: 1, ..Attention::default() });
        assert_eq!(s.overdue_holds(now_ms()).len(), 1);
        s.note_prompts(1_000);
        assert_eq!(open(&s), [(Kind::Held, None)]);
        s.sessions.get_mut("a").unwrap().attention = None;
        s.overdue_holds(now_ms());
        assert!(s.sessions["a"].attention.as_ref().is_some_and(|a| is_held_mark(&a.text)));
        s.note_prompts(2_000);
        assert_eq!((open(&s).len(), ended(&s).len()), (1, 0));
        super::super::clear_draft(s.sessions.get_mut("a").unwrap(), 3_000);
        s.note_prompts(3_000);
        assert_eq!((open(&s), ended(&s)), (vec![], vec![(Kind::Held, None)]));
    }

    #[test]
    fn trust_is_recorded_only_for_the_agents_own_question_at_its_start() {
        let look = |profile: &str, state: &str, text: &str| {
            let mut s = store("a", row(profile, state));
            change(&mut s, |s| { apply_look(s, "a", Seen::Asking(text.into()), now_ms()); });
            open(&s)[0].0
        };
        let codex = "Seen in its terminal: Do you trust the contents of this directory?";
        assert_eq!(look("codex", "starting", codex), Kind::Trust);
        assert_eq!(look("codex", "starting", &format!("Seen in its terminal: {} Trust this folder?", crate::agents::COMMAND_CENTER_NOTE)), Kind::Trust);
        assert_eq!(look("claude", "starting", "Seen in its terminal: Is this a project you created or one you trust? /work/x"), Kind::Trust);
        // Later the same words may be quoted; another question, a look that could not read, another agent
        for (profile, state, text) in [("codex", "working", codex), ("codex", "starting", "Seen in its terminal: Would you like to run the following command?"), ("claude", "starting", "It asks for your answer in its terminal"), ("shell", "starting", codex)] {
            assert_eq!(look(profile, state, text), Kind::Tool, "{profile} {state} {text}");
        }
        // Answered with no moment between: the request that follows is another prompt
        let mut s = store("a", row("codex", "starting"));
        change(&mut s, |s| { apply_look(s, "a", Seen::Asking(codex.into()), now_ms()); });
        request(&mut s, "Bash", "ls");
        assert_eq!((open(&s), ended(&s)), (vec![(Kind::Tool, Some("Bash"))], vec![(Kind::Trust, None)]));
    }

    #[test]
    fn a_tool_name_is_a_name_or_nothing() {
        for good in ["Bash", "mcp__terraform__plan", "apply_patch", "a.b:c-d", &"x".repeat(64)] {
            assert_eq!(tool_name(good).as_deref(), Some(good));
        }
        for bad in ["", "rm -rf /", "/bin/sh", "Bash\n", "a;b", "$HOME", "outil\u{e9}", &"x".repeat(65)] {
            assert_eq!(tool_name(bad), None, "{bad:?}");
        }
        assert_eq!(noticed_tool("Qwen Code needs your permission to use run_shell_command.").as_deref(), Some("run_shell_command"));
        for none in ["Claude needs your permission", "Claude needs your permission to use Bash: git push", "Claude needs your permission to use "] {
            assert_eq!(noticed_tool(none), None, "{none:?}");
        }
    }

    /// Nothing of what was asked reaches the ledger, its file or the rows.
    #[test]
    fn nothing_of_what_was_asked_is_kept() {
        let mut s = store("a", row("codex", "working"));
        request(&mut s, "Bash", "curl -H 'Authorization: hunter2'");
        request(&mut s, "cat /etc/hunter2", "x");
        change(&mut s, |s| { apply_look(s, "a", Seen::Answered { announced: true }, now_ms()); });
        assert_eq!(ended(&s), [(Kind::Tool, Some("Bash")), (Kind::Tool, None)]);
        let kept = format!("{:?} {} {}", s.prompts, serde_json::to_string(&s.prompts).unwrap(), s.prompts_view("a", true).unwrap());
        for word in ["hunter2", "curl", "secret reason", "/etc", "Codex asks"] {
            assert!(!kept.contains(word), "{word}: {kept}");
        }
    }

    /// Saved in the write of the change itself; a start of the service with
    /// the prompt still open goes on with the same one.
    #[test]
    fn an_open_prompt_goes_on_over_a_restart_of_the_service() {
        let d = dir();
        let file = || serde_json::from_slice::<Value>(&std::fs::read(d.join(STATE_FILE)).unwrap()).unwrap();
        let ask = |s: &mut Store| { apply_hook(s, "a", "codex-hook", &json!({"hook_event_name": "PermissionRequest", "tool_name": "Bash", "command": "ls"})); };
        let h = Harness::open(&d);
        h.update(|s| { s.sessions.insert("a".into(), row("codex", "working")); });
        h.update(ask);
        let start = file()["prompts"]["a"]["open"][0]["start"].clone();
        assert_eq!(start, file()["sessions"]["a"]["attention"]["since"]);
        drop(h);
        let h = Harness::open(&d);
        h.update(|_| ());
        let before = std::fs::read(d.join(STATE_FILE)).unwrap();
        h.update(|_| ());
        assert_eq!(std::fs::read(d.join(STATE_FILE)).unwrap(), before, "a prompt that stands writes nothing");
        assert_eq!((&file()["prompts"]["a"]["open"][0]["start"], file()["prompts"]["a"]["open"].as_array().unwrap().len()), (&start, 1));
        assert!(lock(&h.store).prompts["a"].ended.is_empty());
        // A second request after the start of the service is told from the first
        std::thread::sleep(std::time::Duration::from_millis(2));
        h.update(ask);
        assert_eq!(lock(&h.store).prompts["a"].ended.len(), 1);
        // The session ended while no service ran: its prompt ends at the next look
        drop(h);
        let h = Harness::open(&d);
        h.update(|s| s.end("a"));
        let ended = file()["prompts"]["a"].clone();
        assert_eq!((ended["ended"].as_array().unwrap().len(), &ended["open"], &ended["sums"]["tool"]["count"]), (2, &Value::Null, &json!(2)));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn an_unreadable_log_costs_that_session_only() {
        let mut s = store("a", row("codex", "working"));
        request(&mut s, "Bash", "ls");
        s.schema = STORE_SCHEMA;
        let mut file: Value = serde_json::from_slice(&saved(&s).unwrap()).unwrap();
        let (read, lost) = read_store(&serde_json::to_vec(&file).unwrap()).unwrap();
        assert!(lost.is_empty() && read.prompts == s.prompts);
        file["prompts"]["b"] = json!({"ended": [{"kind": "of a later build"}]});
        let (read, lost) = read_store(&serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!((lost, &read.prompts, read.sessions.len()), (vec!["prompts: b".to_string()], &s.prompts, 1));
        file["prompts"] = json!(7);
        assert_eq!(read_store(&serde_json::to_vec(&file).unwrap()).unwrap().1, ["prompts: all of it"]);
    }

    fn many(n: usize, from: u64) -> Log {
        let mut log = Log::default();
        for at in 0..n as u64 {
            log.open.push(Open::new(&row("codex", "working"), Kind::Tool, from + at));
            log.close(from + at + 1, |_| false);
        }
        log
    }

    #[test]
    fn the_ledger_is_bounded_and_its_totals_are_not() {
        let log = many(MAX_EACH + 5, 10);
        assert_eq!((log.ended.len(), log.ended[0].start, log.sums[&Kind::Tool]), (MAX_EACH, 15, Sum { count: 105, ms: 105 }));
        // Over the bound in all, the oldest of forgotten sessions go first, though newer than a listed one's
        let mut s = store("a", row("codex", "working"));
        s.prompts.insert("a".into(), many(MAX_EACH, 1));
        for n in 0..(MAX_ALL / MAX_EACH) as u64 {
            s.prompts.insert(format!("gone-{n:02}"), many(MAX_EACH, 1_000 * (n + 1)));
        }
        // The bound is looked at when a prompt ends
        s.prompts.get_mut("a").unwrap().open.push(Open::new(&row("codex", "waiting"), Kind::Tool, 500));
        s.note_prompts(600);
        assert_eq!(s.prompts.values().map(|l| l.ended.len()).sum::<usize>(), MAX_ALL);
        assert!(s.prompts["a"].ended.len() == MAX_EACH && !s.prompts.contains_key("gone-00") && s.prompts.contains_key("gone-01"));
        // Listed ones too, once no other is left; their totals stay
        let mut s = Store::default();
        for n in 0..=(MAX_ALL / MAX_EACH) as u64 {
            s.sessions.insert(format!("s-{n:02}"), row("codex", "working"));
            s.prompts.insert(format!("s-{n:02}"), many(MAX_EACH, 1_000 * (n + 1)));
        }
        s.prompts.get_mut("s-05").unwrap().open.push(Open::new(&row("codex", "waiting"), Kind::Tool, 90_000));
        s.note_prompts(90_001);
        assert!(s.prompts["s-00"].ended.is_empty() && s.prompts["s-00"].sums[&Kind::Tool].count == MAX_EACH as u64);
        // Subagents without number open no log without end
        let mut t = row("qwen", "waiting");
        t.child_asks = (0..200).map(|n| n.to_string()).collect();
        let mut s = store("a", t);
        s.note_prompts(1);
        assert_eq!(s.prompts["a"].open.len(), MAX_OPEN);
    }

    /// MCR-708: the wall clock can be set back while a prompt stands
    #[test]
    fn a_clock_that_jumps_back_makes_a_wait_of_nothing() {
        let mut t = row("claude", "waiting");
        t.attention = Some(prompt(BASH, 1_000));
        let mut s = store("a", t);
        s.note_prompts(1_000);
        assert_eq!(s.prompts["a"].open[0].start, 1_000);
        s.sessions.get_mut("a").unwrap().attention = None;
        s.note_prompts(400);
        let log = &s.prompts["a"];
        assert_eq!((log.open.len(), log.ended[0].start, log.ended[0].end), (0, 1_000, 1_000));
        assert_eq!(log.sums[&Kind::Tool], Sum { count: 1, ms: 0 });
    }

    #[test]
    fn a_restarted_session_takes_its_prompts_along() {
        let mut s = store("new", row("codex", "starting"));
        s.prompts.insert("old".into(), many(3, 10));
        s.prompts.insert("new".into(), Log { open: vec![Open::new(&row("codex", "starting"), Kind::Trust, 50)], ..many(1, 40) });
        s.move_prompts("old", "new", 60);
        let log = &s.prompts["new"];
        assert_eq!((s.prompts.len(), log.open.len(), log.sums[&Kind::Tool].count), (1, 1, 4));
        assert_eq!(log.ended.iter().map(|e| e.start).collect::<Vec<_>>(), [10, 11, 12, 40]);
        s.move_prompts("none", "new", 60);
        assert_eq!(s.prompts.len(), 1);
    }

    /// A row of an ended session shows no open prompt.
    #[test]
    fn a_standing_prompt_is_shown_open_and_not_counted() {
        let mut s = store("a", row("codex", "working"));
        mark(&mut s, prompt("?", 7));
        s.note_prompts(9);
        assert_eq!(s.prompts_view("a", true).unwrap(), json!({"ended": {}, "open": [{"kind": "tool", "tool": null, "start": 7}]}));
        assert!(s.prompts_view("a", false).is_none());
    }
}
