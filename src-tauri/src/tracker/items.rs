//! What the sessions of a track told the operator and wait for (D20, MCR-724):
//! reports, needs and waits, and the messages and tasks they gave each other
//! (MCR-725), each opened and closed by events of its own. Pure, as `track.rs` is. The store decides what happens to an item, under its lock
//! and with all it sees; the track records that, and says nothing twice.
use super::track::{State, Turn, What};
use super::watchdog::Rule;
use crate::cockpit::{Closed, Need, CLOSED_KEPT_MS};
use crate::harness::{Message, Report, Task, Wait};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A later report of the same session took its place
pub const REPLACED: &str = "replaced";

/// Status reports kept of one session
pub const STATUSES: usize = 20;
/// Closed reports, and ended waits, kept of a track. The journal has them all.
pub const KEPT: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct End {
    pub at: u64,
    pub outcome: String,
}

/// `author` is a member's key, or the part of the Supervisor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filed {
    pub author: String,
    pub report: Report,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub author: String,
    pub need: Need,
    /// Since when its author has to ask it again or close it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outdated: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub author: String,
    pub wait: Wait,
}

impl Waiting {
    pub fn open(&self) -> bool {
        self.wait.cleared == 0
    }
}

/// `author` is the member that has to read it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Posted {
    pub author: String,
    pub message: Message,
}

/// `author` is the member that has to do it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Given {
    pub author: String,
    pub task: Task,
}

/// The watchdog's flag on a member, while it stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Raised {
    pub author: String,
    pub rule: Rule,
    /// When what it is about began
    pub since: u64,
}

/// Each list oldest first; messages and tasks by their id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Items {
    pub reports: Vec<Filed>,
    pub needs: Vec<Asked>,
    pub waits: Vec<Waiting>,
    /// Only the open ones, as with `tasks`: the journal has the others
    pub messages: BTreeMap<String, Posted>,
    pub tasks: BTreeMap<String, Given>,
    pub flags: Vec<Raised>,
}

/// What the store did to an item. The times are the store's, so that the items
/// read back from a journal are the ones the store had.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "change")]
pub enum Change {
    /// It can be closed already: the history of a state file is told too
    ReportFiled { report: Box<Report> },
    ReportClosed { report: String, end: End },
    PlanApproved { report: String, at: u64 },
    /// It takes the place of the one its author asked under the same id
    NeedAsked { need: Box<Need> },
    NeedClosed { need: String, how: Closed },
    /// The operator typed where its answer goes since it was `asked`
    NeedOutdated { need: String, asked: u64, at: u64 },
    WaitRegistered { wait: Box<Wait> },
    WaitCleared { wait: String, at: u64, outcome: String, by: String },
    /// Its supervisor (1) or the operator (2) was told that it is late
    WaitLate { wait: String, level: u8, at: u64, marked: bool },
    /// Also one that is unread again after its reading was taken back
    MessagePosted { message: Box<Message> },
    /// The terminal was told of it; false: that was taken back, or a new process knows nothing of it
    MessageTold { message: String, told: bool },
    MessageRead { message: String, at: u64 },
    MessageAnswered { message: String },
    /// Its receiver ended, or the store let go of it: nobody will read or answer it
    MessageDropped { message: String },
    TaskGiven { task: Box<Task> },
    TaskStarted { task: String, at: u64 },
    /// It was not typed
    TaskRequeued { task: String },
    TaskEnded { task: String, at: u64, state: String, result: Option<String> },
    /// The watchdog's (MCR-726)
    Flagged { rule: Rule, since: u64, at: u64 },
    FlagEnded { rule: Rule, since: u64, at: u64 },
    /// It told a session, by this message, or the operator
    Judged { rule: Rule, at: u64, to: Option<String>, message: Option<String> },
}

impl Items {
    pub fn report(&self, id: &str) -> Option<&Filed> {
        self.reports.iter().find(|r| r.report.id == id)
    }

    pub fn need(&self, author: &str, id: &str) -> Option<&Asked> {
        self.needs.iter().find(|n| n.author == author && n.need.id == id)
    }

    pub fn wait(&self, id: &str) -> Option<&Waiting> {
        self.waits.iter().find(|w| w.wait.id == id)
    }

    pub fn message(&self, id: &str) -> Option<&Message> {
        self.messages.get(id).map(|m| &m.message)
    }

    pub fn task(&self, id: &str) -> Option<&Task> {
        self.tasks.get(id).map(|t| &t.task)
    }

    fn flagged(&self, author: &str, rule: Rule, since: u64) -> bool {
        self.flags.iter().any(|f| f.author == author && f.rule == rule && f.since == since)
    }

    /// Something here is not finished: the track cannot end. A message, a task
    /// or a flag keeps none: with every member gone nobody will take it.
    pub fn owes(&self) -> bool {
        self.reports.iter().any(|r| r.report.asks()) || self.needs.iter().any(|n| n.need.open()) || self.waits.iter().any(Waiting::open)
    }

    /// Whether `change` changes anything. What is known already, or came too
    /// late, does not: the store tells an item again when it cannot know that
    /// it was recorded.
    pub fn changes(&self, author: &str, change: &Change, at: u64) -> bool {
        match change {
            Change::ReportFiled { report } => self.report(&report.id).is_none() && !self.past(author, report),
            Change::ReportClosed { report, .. } => self.report(report).is_some_and(|r| r.report.asks()),
            Change::PlanApproved { report, .. } => self.report(report).is_some_and(|r| r.report.kind == "plan" && r.report.approved.is_none()),
            Change::NeedAsked { need } => {
                let over = need.closed.as_ref().is_some_and(|c| at.saturating_sub(c.at) >= CLOSED_KEPT_MS);
                !over && self.need(author, &need.id).is_none_or(|n| n.need.updated < need.updated)
            }
            Change::NeedClosed { need, .. } => self.need(author, need).is_some_and(|n| n.need.open()),
            Change::NeedOutdated { need, asked, .. } => self.need(author, need).is_some_and(|n| n.need.open() && n.need.updated == *asked && n.outdated.is_none()),
            Change::WaitRegistered { wait } => {
                let over = |w: &Waiting| !w.open();
                self.wait(&wait.id).is_none() && (wait.cleared == 0 || !full(&self.waits, KEPT, wait.created, over, |w| w.wait.created))
            }
            Change::WaitCleared { wait, .. } => self.wait(wait).is_some_and(Waiting::open),
            Change::WaitLate { wait, level, .. } => self.wait(wait).is_some_and(|w| w.open() && w.wait.escalated < *level),
            Change::MessagePosted { message } => message.open() && self.message(&message.id).is_none(),
            Change::MessageTold { message, told } => self.message(message).is_some_and(|m| m.read == 0 && m.notified != *told),
            Change::MessageRead { message, at } => self.message(message).is_some_and(|m| m.read != *at),
            Change::MessageAnswered { message } => self.message(message).is_some_and(|m| !m.answered),
            Change::MessageDropped { message } => self.message(message).is_some(),
            Change::TaskGiven { task } => task.open() && self.task(&task.id).is_none(),
            Change::TaskStarted { task, at } => self.task(task).is_some_and(|t| t.state != "working" || t.started != *at),
            Change::TaskRequeued { task } => self.task(task).is_some_and(|t| t.state != "queued"),
            Change::TaskEnded { task, .. } => self.task(task).is_some(),
            Change::Flagged { rule, since, .. } => !self.flagged(author, *rule, *since),
            Change::FlagEnded { rule, since, .. } => self.flagged(author, *rule, *since),
            // The store says it in the write that sends it, so once
            Change::Judged { .. } => true,
        }
    }

    /// A report that was here and is older than what is kept now.
    fn past(&self, author: &str, report: &Report) -> bool {
        let created = |r: &Filed| r.report.created;
        match report.kind.as_str() {
            "status" => full(&self.reports, STATUSES, report.created, |r| r.author == author && r.report.kind == "status", created),
            "plan" => full(&self.reports, 1, report.created, |r| r.author == author && r.report.kind == "plan", created),
            _ => report.closed.is_some() && full(&self.reports, KEPT, report.created, |r| r.report.closed.is_some(), created),
        }
    }

    /// Makes a change that `changes` something.
    pub fn apply(&mut self, author: &str, change: &Change, at: u64) {
        let author = author.to_owned();
        match change {
            Change::ReportFiled { report } => {
                // Only a session's latest plan can still be approved
                if report.kind == "plan" {
                    self.reports.retain(|r| r.report.kind != "plan" || r.author != author);
                }
                let place = self.reports.partition_point(|r| r.report.created <= report.created);
                self.reports.insert(place, Filed { author: author.clone(), report: (**report).clone() });
                drop_oldest(&mut self.reports, STATUSES, |r| r.author == author && r.report.kind == "status");
                drop_oldest(&mut self.reports, KEPT, |r| r.report.closed.is_some());
            }
            Change::ReportClosed { report, end } => {
                if let Some(r) = self.reports.iter_mut().find(|r| r.report.id == *report) {
                    r.report.closed = Some(end.clone());
                }
                drop_oldest(&mut self.reports, KEPT, |r| r.report.closed.is_some());
            }
            Change::PlanApproved { report, at } => {
                if let Some(r) = self.reports.iter_mut().find(|r| r.report.id == *report) {
                    r.report.approved = Some(*at);
                }
            }
            Change::NeedAsked { need } => {
                let over = |n: &Need| n.closed.as_ref().is_some_and(|c| at.saturating_sub(c.at) >= CLOSED_KEPT_MS);
                self.needs.retain(|n| !(n.author == author && n.need.id == need.id) && !over(&n.need));
                self.needs.push(Asked { author, need: (**need).clone(), outdated: None });
            }
            Change::NeedClosed { need, how } => {
                if let Some(n) = self.need_mut(&author, need) {
                    n.need.closed = Some(how.clone());
                }
            }
            Change::NeedOutdated { need, at, .. } => {
                if let Some(n) = self.need_mut(&author, need) {
                    n.outdated = Some(*at);
                }
            }
            Change::WaitRegistered { wait } => {
                let place = self.waits.partition_point(|w| w.wait.created <= wait.created);
                self.waits.insert(place, Waiting { author, wait: (**wait).clone() });
                drop_oldest(&mut self.waits, KEPT, |w| !w.open());
            }
            Change::WaitCleared { wait, at, outcome, by } => {
                if let Some(w) = self.waits.iter_mut().find(|w| w.wait.id == *wait) {
                    // Cleared at 0 would be open
                    w.wait.cleared = (*at).max(1);
                    w.wait.outcome = outcome.clone();
                    w.wait.resolved_by = by.clone();
                }
                drop_oldest(&mut self.waits, KEPT, |w| !w.open());
            }
            Change::WaitLate { wait, level, at, marked } => {
                if let Some(w) = self.waits.iter_mut().find(|w| w.wait.id == *wait) {
                    w.wait.escalated = *level;
                    w.wait.escalated_at = *at;
                    w.wait.raised_attention |= *marked;
                }
            }
            Change::MessagePosted { message } => {
                self.messages.insert(message.id.clone(), Posted { author, message: (**message).clone() });
            }
            Change::MessageTold { message, told } => self.on_message(message, |m| m.notified = *told),
            // As the store has it: what was read needs no notice, and what is unread again needs one
            Change::MessageRead { message, at } => self.on_message(message, |m| (m.read, m.notified) = (*at, *at != 0)),
            Change::MessageAnswered { message } => self.on_message(message, |m| m.answered = true),
            Change::MessageDropped { message } => drop(self.messages.remove(message)),
            Change::TaskGiven { task } => {
                self.tasks.insert(task.id.clone(), Given { author, task: (**task).clone() });
            }
            Change::TaskStarted { task, at } => self.on_task(task, |t| (t.state, t.started) = ("working".into(), *at)),
            Change::TaskRequeued { task } => self.on_task(task, |t| (t.state, t.started) = ("queued".into(), 0)),
            Change::TaskEnded { task, .. } => drop(self.tasks.remove(task)),
            Change::Flagged { rule, since, .. } => self.flags.push(Raised { author, rule: *rule, since: *since }),
            Change::FlagEnded { rule, since, .. } => self.flags.retain(|f| !(f.author == author && f.rule == *rule && f.since == *since)),
            Change::Judged { .. } => {}
        }
    }

    fn need_mut(&mut self, author: &str, id: &str) -> Option<&mut Asked> {
        self.needs.iter_mut().find(|n| n.author == author && n.need.id == id)
    }

    fn on_message(&mut self, id: &str, change: impl FnOnce(&mut Message)) {
        let Some(m) = self.messages.get_mut(id) else { return };
        change(&mut m.message);
        if !m.message.open() {
            self.messages.remove(id);
        }
    }

    fn on_task(&mut self, id: &str, change: impl FnOnce(&mut Task)) {
        if let Some(t) = self.tasks.get_mut(id) {
            change(&mut t.task);
        }
    }

    /// The open items of a member go with it: the store tells them to the
    /// track it belongs to now.
    pub fn part(&mut self, author: &str) {
        self.reports.retain(|r| r.author != author || !r.report.asks());
        self.needs.retain(|n| n.author != author || !n.need.open());
        self.waits.retain(|w| w.author != author || !w.open());
        self.messages.retain(|_, m| m.author != author);
        self.tasks.retain(|_, t| t.author != author);
        self.flags.retain(|f| f.author != author);
    }
}

/// `keep` of the ones `like` names are here, and all are later than `created`.
fn full<T>(all: &[T], keep: usize, created: u64, like: impl Fn(&T) -> bool, of: impl Fn(&T) -> u64) -> bool {
    let mut kept = all.iter().filter(|x| like(x)).map(of).peekable();
    kept.peek().is_some_and(|first| *first > created) && kept.count() >= keep
}

/// Drops the oldest that `over` names beyond the last `keep` of them.
fn drop_oldest<T>(all: &mut Vec<T>, keep: usize, over: impl Fn(&T) -> bool) {
    let mut extra = all.iter().filter(|x| over(x)).count().saturating_sub(keep);
    all.retain(|x| {
        let drop = extra > 0 && over(x);
        extra -= usize::from(drop);
        !drop
    });
}

impl Turn {
    pub(super) fn item(&mut self, author: &str, change: &Change) -> bool {
        let changes = self.state.items.changes(author, change, self.at);
        if changes {
            self.push(What::Item { author: author.to_owned(), item: Box::new(change.clone()) });
        }
        changes
    }

    /// A track ends when nobody is live and nothing is open, and an item that
    /// comes to an ended one opens it again. One that never had a member (the
    /// service's own) does not end.
    pub(super) fn end_or_reopen(&mut self) {
        let State { ended, members, items, .. } = &self.state;
        let done = !members.is_empty() && members.values().all(|m| m.left.is_some()) && !items.owes();
        match ended {
            None if done => self.push(What::Ended),
            Some(_) if !done => self.push(What::Reopened),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::track::tests::{fact, opened};
    use super::super::track::{Command, Event, Fact, Leaving, Prompt, Track};
    use super::*;
    use teob::runtime::{Aggregate, Effect, TurnContext};

    /// A track after `commands`, with every event it wrote.
    #[derive(Default)]
    struct Run {
        state: State,
        events: Vec<Event>,
    }

    impl Run {
        async fn with(facts: impl IntoIterator<Item = Fact>) -> Self {
            let mut run = Run::default();
            opened().iter().for_each(|e| Track.evolve(&mut run.state, e).unwrap());
            for f in facts {
                run.then(f).await;
            }
            run
        }

        /// The next fact, one tick later.
        async fn then(&mut self, f: Fact) {
            let number = self.state.facts + 1;
            self.command(fact(number, 20 + number, f)).await;
        }

        async fn command(&mut self, command: Command) {
            for effect in Track.decide(&self.state, &command, &TurnContext::at(1)).unwrap() {
                if let Effect::Persist(new) = effect {
                    new.iter().for_each(|e| Track.evolve(&mut self.state, e).unwrap());
                    self.events.extend(new);
                }
            }
        }

        fn kinds(&self) -> Vec<String> {
            let kind = |e: &Event| {
                let what = serde_json::to_value(&e.what).unwrap();
                what["item"]["change"].as_str().or(what["kind"].as_str()).unwrap().to_owned()
            };
            self.events.iter().map(kind).collect()
        }

        fn open(&self) -> Vec<&str> {
            self.state.items.reports.iter().filter(|r| r.report.asks()).map(|r| r.report.id.as_str()).collect()
        }
    }

    fn item(change: Change) -> Fact {
        Fact::Item { author: "m1".into(), item: Box::new(change) }
    }

    fn file(id: &str, kind: &str, created: u64) -> Fact {
        item(Change::ReportFiled { report: Box::new(Report { id: id.into(), kind: kind.into(), created, ..Report::default() }) })
    }

    fn close(id: &str) -> Fact {
        item(Change::ReportClosed { report: id.into(), end: End { at: 77, outcome: "answered".into() } })
    }

    fn ask(id: &str, updated: u64) -> Fact {
        item(Change::NeedAsked { need: Box::new(Need { id: id.into(), updated, ..Need::default() }) })
    }

    fn wait(id: &str, created: u64) -> Fact {
        item(Change::WaitRegistered { wait: Box::new(Wait { id: id.into(), created, ..Wait::default() }) })
    }

    fn clear(id: &str) -> Fact {
        item(Change::WaitCleared { wait: id.into(), at: 78, outcome: "over".into(), by: String::new() })
    }

    fn left(leaving: Leaving) -> Fact {
        Fact::Left { member: "m1".into(), leaving }
    }

    /// MCR-694, MCR-706: the mark went with the prompt, and the question with the mark.
    #[tokio::test]
    async fn a_report_stays_open_while_prompts_come_and_go() {
        let prompt = |since: Option<u64>| Fact::Prompt { member: "m1".into(), prompt: since.map(|since| Prompt { kind: "permission".into(), since }) };
        let mut run = Run::with([file("r1", "needs_human", 20), prompt(Some(21)), prompt(Some(22)), prompt(None)]).await;
        assert_eq!(run.kinds(), ["reportFiled", "promptRaised", "promptRaised", "promptAnswered"]);
        assert_eq!(run.open(), ["r1"]);
        run.then(close("r1")).await;
        assert!(run.open().is_empty());
        assert_eq!(run.state.items.reports[0].report.closed.as_ref().unwrap().at, 77, "the store's time, not the journal's");
    }

    #[tokio::test]
    async fn what_is_told_twice_or_too_late_changes_nothing() {
        let late = |level| item(Change::WaitLate { wait: "w".into(), level, at: 40, marked: level == 2 });
        let approve = || item(Change::PlanApproved { report: "p".into(), at: 50 });
        let typed = |asked| item(Change::NeedOutdated { need: "n".into(), asked, at: 60 });
        let done = || item(Change::NeedClosed { need: "n".into(), how: Closed::default() });
        let once = [file("r", "done", 20), close("r"), file("p", "plan", 21), approve(), ask("n", 22), typed(22), done(), wait("w", 23), late(1), late(2), clear("w")];
        let mut run = Run::with(once.clone()).await;
        assert!(!run.kinds().contains(&"same".into()));
        let items = run.state.items.clone();
        assert_eq!((items.waits[0].wait.escalated, items.waits[0].wait.escalated_at, items.waits[0].wait.raised_attention), (2, 40, true));
        assert_eq!((items.reports[1].report.approved, items.needs[0].outdated), (Some(50), Some(60)));
        let before = run.events.len();
        for again in once {
            run.then(again).await;
        }
        assert_eq!(run.kinds()[before..], ["same"; 11]);
        assert_eq!(run.state.items, items);
        // Asked again under its id it stands again, and what was typed before is no answer to it
        run.then(ask("n", 30)).await;
        run.then(typed(22)).await;
        let n = run.state.items.need("m1", "n").unwrap();
        assert_eq!((n.need.open(), n.outdated, run.state.items.needs.len()), (true, None, 1));
    }

    fn post(id: &str, expects_reply: bool) -> Fact {
        item(Change::MessagePosted { message: Box::new(Message { id: id.into(), expects_reply, ..Message::default() }) })
    }

    fn give(id: &str) -> Fact {
        item(Change::TaskGiven { task: Box::new(Task { id: id.into(), state: "queued".into(), ..Task::default() }) })
    }

    #[tokio::test]
    async fn a_message_and_a_task_told_twice_change_nothing_and_leave_when_over() {
        let told = |told| item(Change::MessageTold { message: "q".into(), told });
        let read = |id: &str, at| item(Change::MessageRead { message: id.into(), at });
        let started = || item(Change::TaskStarted { task: "t".into(), at: 40 });
        let mut run = Run::with([post("q", true), post("q", true), told(true), told(true), give("t"), give("t"), started(), started()]).await;
        assert_eq!(run.kinds(), ["messagePosted", "same", "messageTold", "same", "taskGiven", "same", "taskStarted", "same"]);
        // A question that was read still waits for its answer; a plain message does not
        for f in [read("q", 41), told(false), post("m", false), read("m", 42), read("m", 42)] {
            run.then(f).await;
        }
        assert_eq!(run.kinds()[8..], ["messageRead", "same", "messagePosted", "messageRead", "same"]);
        assert_eq!(run.state.items.messages.keys().collect::<Vec<_>>(), ["q"]);
        // Its reading is taken back: it needs a notice again
        run.then(read("q", 0)).await;
        assert!(run.state.items.message("q").is_some_and(|m| m.read == 0 && !m.notified));
        let over = || item(Change::TaskEnded { task: "t".into(), at: 50, state: "completed".into(), result: None });
        for f in [read("q", 43), item(Change::MessageAnswered { message: "q".into() }), over(), over(), started()] {
            run.then(f).await;
        }
        assert_eq!(run.kinds()[14..], ["messageRead", "messageAnswered", "taskEnded", "same", "same"]);
        assert_eq!(run.state.items, Items::default());
    }

    #[tokio::test]
    async fn a_flag_is_raised_once_and_ends_once_and_what_was_sent_is_in_the_journal() {
        let raised = |since| item(Change::Flagged { rule: Rule::Silent, since, at: 50 });
        let over = |since| item(Change::FlagEnded { rule: Rule::Silent, since, at: 60 });
        let told = item(Change::Judged { rule: Rule::Silent, at: 50, to: Some("up".into()), message: Some("m1".into()) });
        let mut run = Run::with([raised(7), told, raised(7)]).await;
        assert_eq!(run.kinds()[run.kinds().len() - 3..], ["flagged", "judged", "same"]);
        assert_eq!(run.state.items.flags, [Raised { author: "m1".into(), rule: Rule::Silent, since: 7 }]);
        // It keeps no track open
        assert!(!run.state.items.owes());
        for f in [over(8), over(7), over(7)] {
            run.then(f).await;
        }
        assert_eq!(run.state.items.flags, []);
        assert_eq!(run.kinds().iter().filter(|k| *k == "flagEnded").count(), 1);
    }

    /// The store never drops one of these (D20), and nor does its track.
    #[tokio::test]
    async fn unread_messages_are_all_kept_and_keep_no_track() {
        let mut run = Run::with((0..2001).map(|i| post(&format!("m{i}"), false))).await;
        assert_eq!(run.state.items.messages.len(), 2001);
        run.then(left(Leaving::Ended)).await;
        assert!(run.state.ended.is_some(), "with every member gone nobody will read them");
    }

    #[tokio::test]
    async fn an_open_item_keeps_the_track_of_a_session_that_ended() {
        let mut run = Run::with([file("r1", "needs_human", 20), ask("n", 21), wait("w", 22), clear("w"), left(Leaving::Ended), close("r1")]).await;
        assert_eq!(run.state.ended, None);
        run.then(item(Change::NeedClosed { need: "n".into(), how: Closed::default() })).await;
        assert_eq!(run.kinds()[6..], ["needClosed", "ended"]);
        run.then(file("r2", "done", 30)).await;
        assert_eq!(run.state.ended, None, "an item that comes later opens it again");
    }

    #[tokio::test]
    async fn open_items_leave_with_their_member_and_history_stays() {
        let run = Run::with([file("r0", "status", 19), file("r1", "needs_human", 20), ask("n", 21), wait("w", 22), post("m", false), give("t"), left(Leaving::Moved { to: "trk-2".into() })]).await;
        assert_eq!(run.kinds()[6..], ["left", "ended"]);
        assert!(run.state.items.messages.is_empty() && run.state.items.tasks.is_empty());
        assert_eq!((run.state.items.reports.len(), run.state.items.needs.len(), run.state.items.waits.len()), (1, 0, 0));
    }

    /// The bounds hold, what is open stays, and an old state file that is told
    /// a second time brings nothing back that the first time let go.
    #[tokio::test]
    async fn the_history_kept_is_bounded_and_told_twice_it_is_the_same() {
        let all = |i: u64| {
            let mut closed = Report { id: format!("d{i}"), kind: "done".into(), created: 100 + i, ..Report::default() };
            closed.closed = Some(End { at: 100 + i, outcome: "seen".into() });
            let ended = Wait { id: format!("w{i}"), created: 100 + i, cleared: 100 + i, ..Wait::default() };
            [file(&format!("s{i}"), "status", 100 + i), file(&format!("p{i}"), "plan", 100 + i), item(Change::ReportFiled { report: Box::new(closed) }), item(Change::WaitRegistered { wait: Box::new(ended) })]
        };
        let mut run = Run::with([file("open", "needs_human", 1)]).await;
        for i in 0..100 {
            for f in all(i) {
                run.then(f).await;
            }
        }
        let items = run.state.items.clone();
        assert_eq!((run.open(), items.reports.len(), items.waits.len()), (vec!["open"], STATUSES + KEPT + 2, KEPT));
        for i in 0..100 {
            for f in all(i) {
                run.then(f).await;
            }
        }
        assert_eq!(run.state.items, items);
    }
}
