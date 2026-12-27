//! The numbers of a track (D20): counted event by event into its state, so
//! that nothing has to read the journal from its start. Pure, as `track.rs`.
//! What a track is told is what it counts: an item that follows a member from
//! another track counts in both.
use super::items::{Change, Items};
use super::track::{Event, Member, State, What};
use super::watchdog::Rule;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// What was counted of one author of items: a member, or the part of the Supervisor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tally {
    /// It went to work, other than from a prompt of the turn it was in
    pub turns: u64,
    pub prompts: u64,
    /// By kind
    pub reports: BTreeMap<String, u64>,
    /// That it had to read. One it has to read a second time counts again
    pub messages: u64,
    pub tasks: u64,
    /// Of them, the ones that ended and were not completed
    pub failed: u64,
    pub waits: u64,
    /// By the watchdog's rule: how often it was flagged
    pub flags: BTreeMap<Rule, u64>,
    /// The watchdog told a session or the operator of it
    pub told: u64,
    /// Milliseconds in which a prompt or a question of it was before the operator
    pub asking: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asking_since: Option<u64>,
}

impl Tally {
    fn add(&mut self, other: &Tally) {
        self.turns += other.turns;
        self.prompts += other.prompts;
        self.messages += other.messages;
        self.tasks += other.tasks;
        self.failed += other.failed;
        self.waits += other.waits;
        self.told += other.told;
        self.asking += other.asking;
        other.reports.iter().for_each(|(kind, n)| *self.reports.entry(kind.clone()).or_default() += n);
        other.flags.iter().for_each(|(rule, n)| *self.flags.entry(*rule).or_default() += n);
    }

    fn change(&mut self, change: &Change) {
        match change {
            Change::ReportFiled { report } => *self.reports.entry(report.kind.clone()).or_default() += 1,
            Change::WaitRegistered { .. } => self.waits += 1,
            Change::MessagePosted { .. } => self.messages += 1,
            Change::TaskGiven { .. } => self.tasks += 1,
            Change::TaskEnded { state, .. } if state != "completed" => self.failed += 1,
            Change::Flagged { rule, .. } => *self.flags.entry(*rule).or_default() += 1,
            Change::Judged { .. } => self.told += 1,
            _ => {}
        }
    }
}

/// Whose numbers an event can change
fn whose(what: &What) -> Option<&str> {
    match what {
        What::Joined { seen, .. } => Some(&seen.member),
        What::Left { member, .. } | What::State { member, .. } | What::PromptRaised { member, .. } | What::PromptAnswered { member } => Some(member),
        What::Item { author, .. } => Some(author),
        _ => None,
    }
}

/// Something of a member that is here waits for the operator. Not a question
/// the operator may have answered by typing, whose report stays open with it,
/// nor a result to look at.
fn asks(member: Option<&Member>, items: &Items, key: &str) -> bool {
    let needs = || items.needs.iter().filter(|n| n.author == key && n.need.open());
    let typed = |report: &str| needs().any(|n| n.outdated.is_some() && n.need.cause.iter().any(|c| c.strip_prefix("report:") == Some(report)));
    let question = || items.reports.iter().any(|r| r.author == key && r.report.kind == "needs_human" && r.report.asks() && !typed(&r.report.id));
    let need = || needs().any(|n| n.outdated.is_none());
    member.is_some_and(|m| m.left.is_none() && (m.prompt.is_some() || question() || need()))
}

/// Counts an event that `state` has applied.
pub(super) fn count(state: &mut State, event: &Event) {
    let at = event.at;
    if state.counted.is_none() {
        state.counted = Some(at);
        // What an earlier build recorded and still waits, waits from here on
        for key in state.members.keys().filter(|key| asks(state.members.get(*key), &state.items, key)) {
            state.tallies.entry(key.clone()).or_default().asking_since = Some(at);
        }
    }
    let Some(key) = whose(&event.what) else { return };
    let asks = asks(state.members.get(key), &state.items, key);
    let tally = state.tallies.entry(key.to_owned()).or_default();
    match &event.what {
        What::Joined { seen, .. } => {
            tally.turns += u64::from(seen.state == "working");
            tally.prompts += u64::from(seen.prompt.is_some());
        }
        What::State { from, to, .. } => tally.turns += u64::from(to == "working" && from != "waiting"),
        What::PromptRaised { .. } => tally.prompts += 1,
        What::Item { item, .. } => tally.change(item),
        _ => {}
    }
    match tally.asking_since {
        None if asks => tally.asking_since = Some(at),
        // The clock can be set back
        Some(since) if !asks => {
            tally.asking += at.saturating_sub(since);
            tally.asking_since = None;
        }
        _ => {}
    }
}

/// The numbers as they are at `now`, with what still runs counted up to it.
pub(super) fn until(tally: &Tally, now: u64) -> Tally {
    let running = tally.asking_since.map_or(0, |since| now.saturating_sub(since));
    Tally { asking: tally.asking + running, ..tally.clone() }
}

fn spent(m: &Member, now: u64) -> BTreeMap<String, u64> {
    let mut spent = m.spent.clone();
    if m.left.is_none() {
        *spent.entry(m.state.clone()).or_default() += now.saturating_sub(m.since);
    }
    spent
}

/// A track in numbers, without a text of anybody in it.
pub fn summary(state: &State, now: u64) -> Value {
    let mut total = Tally::default();
    let mut time: BTreeMap<String, u64> = BTreeMap::new();
    let nobody = Tally::default();
    state.tallies.values().for_each(|t| total.add(&until(t, now)));
    let mut members: Vec<(&String, &Member)> = state.members.iter().collect();
    members.sort_by_key(|(key, m)| (**key != state.root, m.joined));
    let members: Vec<Value> = members
        .into_iter()
        .map(|(key, m)| {
            let spent = spent(m, now);
            spent.iter().for_each(|(state, ms)| *time.entry(state.clone()).or_default() += ms);
            json!({
                "member": key, "session": m.session(), "sessions": m.sessions, "profile": m.profile, "under": m.under, "seat": m.seat, "run": m.run,
                "state": if m.left.is_none() { Some(&m.state) } else { None }, "joined": m.joined, "left": m.left, "movedTo": m.moved_to, "restarts": m.restarts,
                "time": spent, "counts": until(state.tallies.get(key).unwrap_or(&nobody), now),
            })
        })
        .collect();
    json!({
        "root": state.root, "opened": state.opened, "ended": state.ended, "lost": state.lost,
        // Its earlier events were recorded by a build that did not count
        "countedFrom": state.counted.filter(|at| state.opened != Some(*at)),
        "members": members, "time": time, "counts": total, "runs": super::runs::measures(state, now),
    })
}

#[cfg(test)]
mod tests {
    use super::super::track::tests::{event, joined, opened, seen};
    use super::super::track::{Leaving, Prompt, Track};
    use super::*;
    use crate::cockpit::{Closed, Need};
    use crate::harness::{Message, Report, Task, Wait};
    use crate::tracker::End;
    use teob::runtime::Aggregate;

    fn fold(events: impl IntoIterator<Item = Event>) -> State {
        let mut state = State::default();
        events.into_iter().for_each(|e| Track.evolve(&mut state, &e).unwrap());
        state
    }

    fn item(at: u64, fact: u64, author: &str, change: Change) -> Event {
        event(at, fact, What::Item { author: author.into(), item: Box::new(change) })
    }

    fn state(at: u64, fact: u64, from: &str, to: &str) -> Event {
        event(at, fact, What::State { member: "m1".into(), from: from.into(), to: to.into(), evidence: None })
    }

    fn report(id: &str, kind: &str, created: u64) -> Change {
        Change::ReportFiled { report: Box::new(Report { id: id.into(), kind: kind.into(), created, ..Report::default() }) }
    }

    /// A lead with one executor: two turns of the lead with a prompt in the
    /// first, a question, a message, a task that failed, a wait and a flag.
    fn fixture() -> Vec<Event> {
        let prompt = Prompt { kind: "permission".into(), since: 100 };
        let mut events = opened();
        events.extend([
            event(20, 2, joined(seen("m2", "b", "idle"))),
            event(100, 3, What::PromptRaised { member: "m1".into(), prompt }),
            state(100, 4, "working", "waiting"),
            event(130, 5, What::PromptAnswered { member: "m1".into() }),
            state(130, 6, "waiting", "working"),
            item(150, 7, "m2", Change::TaskGiven { task: Box::new(Task { id: "t1".into(), state: "queued".into(), ..Task::default() }) }),
            item(160, 8, "m2", Change::TaskEnded { task: "t1".into(), at: 160, state: "failed".into(), result: None }),
            state(200, 9, "working", "idle"),
            item(200, 10, "m1", report("r1", "needs_human", 200)),
            item(210, 11, "m1", Change::MessagePosted { message: Box::new(Message { id: "x1".into(), text: "the words".into(), ..Message::default() }) }),
            item(250, 12, "m1", Change::ReportClosed { report: "r1".into(), end: End { at: 250, outcome: "answered".into() } }),
            state(250, 13, "idle", "working"),
            item(260, 14, "m1", Change::WaitRegistered { wait: Box::new(Wait { id: "w1".into(), ..Wait::default() }) }),
            item(270, 15, "m2", Change::Flagged { rule: Rule::IdleOwing, since: 160, at: 270 }),
            item(270, 16, "m2", Change::Judged { rule: Rule::IdleOwing, at: 270, to: Some("a".into()), message: None }),
        ]);
        events
    }

    #[test]
    fn a_track_in_numbers() {
        let out = summary(&fold(fixture()), 300);
        assert_eq!((&out["opened"], &out["ended"], &out["countedFrom"], &out["lost"]), (&json!(10), &Value::Null, &Value::Null, &json!(0)));
        let (lead, other) = (&out["members"][0], &out["members"][1]);
        assert_eq!((&lead["member"], &other["member"]), (&json!("m1"), &json!("m2")), "the root first");
        assert_eq!(lead["time"], json!({ "idle": 50, "waiting": 30, "working": 90 + 70 + 50 }), "the state it is in runs on");
        let counts = &lead["counts"];
        assert_eq!((&counts["turns"], &counts["prompts"], &counts["asking"]), (&json!(2), &json!(1), &json!(30 + 50)));
        assert_eq!((&counts["reports"], &counts["messages"], &counts["waits"]), (&json!({ "needs_human": 1 }), &json!(1), &json!(1)));
        let counts = &other["counts"];
        assert_eq!((&counts["tasks"], &counts["failed"], &counts["told"], &counts["flags"]), (&json!(1), &json!(1), &json!(1), &json!({ "idle-owing": 1 })));
        assert_eq!((&out["counts"]["turns"], &out["counts"]["tasks"], &out["time"]["idle"]), (&json!(2), &json!(1), &json!(50 + 280)));
        assert!(!out.to_string().contains("the words"));
    }

    #[test]
    fn a_question_that_stands_counts_up_to_now_and_beside_a_prompt_once() {
        let mut events = fixture();
        events.push(item(300, 17, "m1", report("r2", "needs_human", 300)));
        events.push(event(310, 18, What::PromptRaised { member: "m1".into(), prompt: Prompt { kind: "permission".into(), since: 310 } }));
        events.push(event(320, 19, What::PromptAnswered { member: "m1".into() }));
        let state = fold(events);
        assert_eq!(summary(&state, 400)["members"][0]["counts"]["asking"], 80 + 100);
        assert_eq!(summary(&state, 200)["members"][0]["counts"]["asking"], 80, "a clock set back takes nothing away");
    }

    #[test]
    fn a_need_the_operator_may_have_answered_and_one_of_a_member_that_left_wait_for_nobody() {
        let need = |id: &str| Change::NeedAsked { need: Box::new(Need { id: id.into(), updated: 1, ..Need::default() }) };
        let asked = |more: Event| {
            let mut events = opened();
            events.extend([item(20, 2, "m1", need("n")), more]);
            summary(&fold(events), 100)["counts"]["asking"].clone()
        };
        assert_eq!(asked(item(30, 3, "m1", Change::NeedOutdated { need: "n".into(), asked: 1, at: 30 })), 10);
        assert_eq!(asked(item(40, 3, "m1", Change::NeedClosed { need: "n".into(), how: Closed::default() })), 20);
        // The report it was asked with stays open, and says no more than the need
        let with_report = |more: Vec<Event>| {
            let need = Need { id: "n".into(), updated: 1, cause: vec!["report:r".into()], ..Need::default() };
            let mut events = opened();
            events.extend([item(20, 2, "m1", report("r", "needs_human", 20)), item(20, 3, "m1", Change::NeedAsked { need: Box::new(need) })]);
            events.extend(more);
            summary(&fold(events), 100)["counts"]["asking"].clone()
        };
        let typed = || item(30, 4, "m1", Change::NeedOutdated { need: "n".into(), asked: 1, at: 30 });
        assert_eq!((with_report(vec![]), with_report(vec![typed()])), (json!(80), json!(10)));
        assert_eq!(with_report(vec![typed(), item(60, 5, "m1", report("r2", "needs_human", 60))]), 10 + 40, "another question of it");
        assert_eq!(asked(event(50, 3, What::Left { member: "m1".into(), leaving: Leaving::Ended })), 30);
        assert_eq!(asked(event(50, 3, What::Same { member: "m1".into() })), 80);
    }

    /// A build before this one wrote its snapshots without numbers.
    #[test]
    fn a_state_without_numbers_says_since_when_it_counts() {
        let mut events = fixture();
        events.push(item(300, 17, "m2", report("r2", "needs_human", 300)));
        let mut old = serde_json::to_value(fold(events)).unwrap();
        old.as_object_mut().unwrap().retain(|key, _| key != "tallies" && key != "counted");
        let mut state: State = serde_json::from_value(old).unwrap();
        Track.evolve(&mut state, &self::state(400, 18, "working", "idle")).unwrap();
        let out = summary(&state, 400);
        assert_eq!((&out["countedFrom"], &out["counts"]["turns"]), (&json!(400), &json!(0)));
        assert_eq!(out["members"][0]["time"]["waiting"], 30, "the time was counted before");
        assert_eq!(summary(&state, 450)["members"][1]["counts"]["asking"], 50, "a question of another member that stood already");
    }
}
