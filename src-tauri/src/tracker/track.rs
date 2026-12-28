//! The aggregate of one track (D20): what happened to a top-level session and
//! the sessions below it, as events. Pure: no clock, file, store or screen.
//! Every time in it comes with a command.
use super::items::{Change, Items};
use super::runs::{self, Noted, Record, Run, Step};
use super::tally::{self, Tally};
use super::work::{Work, WorkRefs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use teob::runtime::{Aggregate, Effect, TurnContext};

pub const MANIFEST: &str = "agent-mcr.track.v1";

/// What the harness knew about a state it read (MCR-293): evidence, never an
/// order. One counter serves all sessions, and a new epoch starts it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epoch: Option<String>,
    pub seq: u64,
}

/// A prompt that waits for the operator: the fact and its kind, never its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompt {
    pub kind: String,
    pub since: u64,
}

/// A member as the store holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub member: String,
    pub session: String,
    pub state: String,
    pub profile: String,
    /// The member above it, none for the root
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    /// Its seat in a unit run, and the run
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<Prompt>,
    #[serde(default, skip_serializing_if = "WorkRefs::empty")]
    pub refs: WorkRefs,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "why")]
pub enum Leaving {
    /// Its session ended
    Ended,
    /// It belongs to another track now
    Moved { to: String },
    /// The store holds it no more, and nobody saw it end
    Missing,
}

/// A fact of the store: what one update of it changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Fact {
    Joined {
        seen: Box<Seen>,
        /// The track it was in before
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
    Left {
        member: String,
        leaving: Leaving,
    },
    Restarted {
        member: String,
        old: String,
        new: String,
    },
    /// Another member is above it, or it runs another agent
    Placed {
        member: String,
        profile: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        under: Option<String>,
    },
    State {
        member: String,
        to: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        evidence: Option<Evidence>,
    },
    /// The prompt it stands at now, none when the last one is answered
    Prompt {
        member: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<Prompt>,
    },
    /// What the store did to a report, a need or a wait
    Item {
        author: String,
        item: Box<Change>,
    },
    /// The operator typed a line into its terminal: that, never what
    Typed { member: String },
    WorkRefs { member: String, refs: WorkRefs },
    /// It wrote to a work item of memory
    Memory { member: String, call: Call },
    /// A unit run as its own record has it now
    Run { record: Box<Record> },
    /// A step the run's record does not hold: a check its gate refused
    Refused { run: String, refused: Noted },
}

/// A work call of memory: which tool, on which item of which class. Never its
/// arguments or its answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub tool: String,
    pub item: String,
    pub class: String,
}

impl Fact {
    /// It changes the items or a run: the store looks at the track's after it,
    /// and tells again what is not there.
    pub fn of_item(&self) -> bool {
        matches!(self, Fact::Item { .. } | Fact::Run { .. } | Fact::Left { leaving: Leaving::Moved { .. }, .. })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "command")]
pub enum Command {
    /// The `number`th fact of the store about this track.
    Fact { number: u64, at: u64, root: String, fact: Fact },
    /// What the store holds of this track when the service starts. The
    /// differences are events. `unread`: the store's sessions could not be
    /// read (MCR-99), so what is missing from `members` says nothing.
    Sweep { at: u64, root: String, facts: u64, members: Vec<Seen>, unread: bool },
    /// Writes nothing and has no id: the answer holds the state
    Read,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum What {
    Opened { root: String },
    Joined {
        #[serde(flatten)]
        seen: Seen,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
    Left {
        member: String,
        #[serde(flatten)]
        leaving: Leaving,
    },
    Restarted { member: String, old: String, new: String },
    Placed {
        member: String,
        profile: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        under: Option<String>,
    },
    State {
        member: String,
        from: String,
        to: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        evidence: Option<Evidence>,
    },
    /// Facts `first..=last` of the store never arrived
    Gap { first: u64, last: u64 },
    /// The store's sessions could not be read when the service started
    Unread,
    /// A fact that changed nothing here, kept for its number
    Same { member: String },
    /// No member is live
    Ended,
    /// A member is live again, or an item is open
    Reopened,
    PromptRaised { member: String, prompt: Prompt },
    PromptAnswered { member: String },
    Item { author: String, item: Box<Change> },
    Typed { member: String },
    WorkRefs { member: String, refs: WorkRefs },
    Memory {
        member: String,
        #[serde(flatten)]
        call: Call,
    },
    /// A step of a unit run. `when`: the time its record has, before `at` for one told again
    Run {
        run: String,
        member: String,
        when: u64,
        #[serde(flatten)]
        step: Step,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub at: u64,
    /// The store's last fact this event takes the track to
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact: Option<u64>,
    /// Found by the sweep at start, not seen when it happened
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub swept: bool,
    pub what: What,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Member {
    /// Every session it ran as, the current one last
    pub sessions: Vec<String>,
    pub profile: String,
    pub under: Option<String>,
    pub seat: Option<String>,
    pub run: Option<String>,
    pub state: String,
    pub since: u64,
    pub joined: u64,
    /// When it left, and none while it is live
    pub left: Option<u64>,
    /// The track it went to when it left
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
    /// It was in another track before
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub came: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<Prompt>,
    pub restarts: u64,
    #[serde(default = "Work::legacy")]
    pub(super) work: Work,
    /// Milliseconds spent in each state while live
    pub spent: BTreeMap<String, u64>,
    /// How often it entered each state
    pub entered: BTreeMap<String, u64>,
}

impl Member {
    pub fn session(&self) -> Option<&str> {
        self.sessions.last().map(String::as_str)
    }

    /// The clock can be set back: time never counts down.
    fn leave_state(&mut self, at: u64) {
        *self.spent.entry(self.state.clone()).or_default() += at.saturating_sub(self.since);
        self.since = at;
    }

    fn enter(&mut self, state: &str, at: u64) {
        self.state = state.to_owned();
        self.since = at;
        *self.entered.entry(state.to_owned()).or_default() += 1;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    /// How many events made it
    pub rev: u64,
    pub root: String,
    pub opened: Option<u64>,
    pub ended: Option<u64>,
    /// The store's last fact recorded here
    pub facts: u64,
    /// Facts that never arrived
    pub lost: u64,
    pub members: BTreeMap<String, Member>,
    pub items: Items,
    /// The numbers of each author of items (`tally.rs`), and since when they are counted
    pub tallies: BTreeMap<String, Tally>,
    pub counted: Option<u64>,
    /// The unit runs (`runs.rs`), and when facts were last found missing
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub runs: BTreeMap<String, Run>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gapped: Option<u64>,
}

impl State {
    pub(super) fn live(&self, member: &str) -> Option<&Member> {
        self.members.get(member).filter(|m| m.left.is_none())
    }

    #[cfg(test)]
    fn any_live(&self) -> bool {
        self.members.values().any(|m| m.left.is_none())
    }
}

/// The answer to a command. The engine keeps the answer to one that has an id
/// in the state, so it is small.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ack {
    pub rev: u64,
    /// The store's last fact recorded: the store counts on from here
    pub facts: u64,
    /// The fact's number was used before, for another fact: it is not recorded
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub behind: bool,
    /// For `Read` only
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Box<State>>,
}

impl Ack {
    fn of(state: &State) -> Self {
        Ack { rev: state.rev, facts: state.facts, behind: false, state: None }
    }
}

/// Collects one turn's events, each applied before the next is decided.
pub(super) struct Turn {
    pub(super) state: State,
    events: Vec<Event>,
    pub(super) at: u64,
    fact: Option<u64>,
    swept: bool,
}

impl Turn {
    pub(super) fn push(&mut self, what: What) {
        let event = Event { at: self.at, fact: self.fact, swept: self.swept, what };
        apply(&mut self.state, &event);
        self.events.push(event);
    }

    fn open(&mut self, root: &str) {
        if self.state.opened.is_none() {
            self.push(What::Opened { root: root.to_owned() });
        }
    }

    /// Facts up to `number` that did not arrive.
    fn gap(&mut self, last: u64) {
        let first = self.state.facts + 1;
        if first <= last {
            self.fact = Some(last);
            self.push(What::Gap { first, last });
        }
    }

    fn join(&mut self, seen: &Seen, from: Option<String>) {
        if self.state.ended.is_some() {
            self.push(What::Reopened);
        }
        self.push(What::Joined { seen: seen.clone(), from });
    }

    fn state(&mut self, member: &str, to: &str, evidence: Option<Evidence>) -> bool {
        let Some(from) = self.state.live(member).map(|m| m.state.clone()).filter(|from| from != to) else { return false };
        self.push(What::State { member: member.to_owned(), from, to: to.to_owned(), evidence });
        true
    }

    fn restart(&mut self, member: &str, new: &str) -> bool {
        let Some(old) = self.state.live(member).and_then(Member::session).filter(|old| *old != new).map(str::to_owned) else { return false };
        self.push(What::Restarted { member: member.to_owned(), old, new: new.to_owned() });
        true
    }

    fn place(&mut self, member: &str, profile: &str, under: Option<&str>) -> bool {
        if self.state.live(member).is_none_or(|m| m.profile == profile && m.under.as_deref() == under) {
            return false;
        }
        self.push(What::Placed { member: member.to_owned(), profile: profile.to_owned(), under: under.map(str::to_owned) });
        true
    }

    fn leave(&mut self, member: &str, leaving: Leaving) -> bool {
        if self.state.live(member).is_none() {
            return false;
        }
        self.push(What::Left { member: member.to_owned(), leaving: leaving.clone() });
        self.left_run(member, &leaving);
        self.end_or_reopen();
        true
    }

    fn work_refs(&mut self, member: &str, refs: &WorkRefs) -> bool {
        if self.state.live(member).is_none_or(|m| &m.work.refs == refs) {
            return false;
        }
        self.push(What::WorkRefs { member: member.to_owned(), refs: refs.clone() });
        true
    }

    fn prompt(&mut self, member: &str, prompt: Option<&Prompt>) -> bool {
        if self.state.live(member).is_none_or(|m| m.prompt.as_ref() == prompt) {
            return false;
        }
        let member = member.to_owned();
        self.push(match prompt {
            Some(prompt) => What::PromptRaised { member, prompt: prompt.clone() },
            None => What::PromptAnswered { member },
        });
        true
    }

    /// Makes `seen` true of a member that is live here already, or joins it.
    fn settle(&mut self, seen: &Seen, from: Option<String>) -> bool {
        if self.state.live(&seen.member).is_none() {
            self.join(seen, from);
            return true;
        }
        let restarted = self.restart(&seen.member, &seen.session);
        let placed = self.place(&seen.member, &seen.profile, seen.under.as_deref());
        let refs = self.work_refs(&seen.member, &seen.refs);
        let prompt = self.prompt(&seen.member, seen.prompt.as_ref());
        self.state(&seen.member, &seen.state, None) || restarted || placed || prompt || refs
    }

    fn told(&mut self, member: &str, what: What) -> bool {
        let live = self.state.live(member).is_some();
        if live {
            self.push(what);
        }
        live
    }

    fn fact(&mut self, fact: &Fact) {
        let root = self.state.root.clone();
        let (member, changed) = match fact {
            Fact::Joined { seen, from } => (&seen.member, self.settle(seen, from.clone())),
            Fact::Left { member, leaving } => (member, self.leave(member, leaving.clone())),
            Fact::Restarted { member, new, .. } => (member, self.restart(member, new)),
            Fact::Placed { member, profile, under } => (member, self.place(member, profile, under.as_deref())),
            Fact::State { member, to, evidence } => (member, self.state(member, to, evidence.clone())),
            Fact::Prompt { member, prompt } => (member, self.prompt(member, prompt.as_ref())),
            Fact::Item { author, item } => (author, self.item(author, item)),
            Fact::WorkRefs { member, refs } => (member, self.work_refs(member, refs)),
            Fact::Typed { member } => (member, self.told(member, What::Typed { member: member.clone() })),
            Fact::Memory { member, call } => (member, self.told(member, What::Memory { member: member.clone(), call: call.clone() })),
            Fact::Run { record } => (&root, self.run(record)),
            Fact::Refused { run, refused } => (&root, self.refused(run, refused)),
        };
        if !changed {
            self.push(What::Same { member: member.clone() });
        }
        self.end_or_reopen();
    }

    fn sweep(&mut self, members: &[Seen], unread: bool) {
        // Who is here comes first: a track whose members all changed is not ended in between
        for seen in members {
            self.settle(seen, None);
        }
        if unread {
            return self.push(What::Unread);
        }
        let gone: Vec<String> = self
            .state
            .members
            .iter()
            .filter(|(key, m)| m.left.is_none() && !members.iter().any(|s| s.member == **key))
            .map(|(key, _)| key.clone())
            .collect();
        for member in gone {
            self.leave(&member, Leaving::Missing);
        }
    }
}

/// The one change of a state by an event.
fn apply(state: &mut State, event: &Event) {
    let at = event.at;
    state.rev += 1;
    if let Some(fact) = event.fact {
        state.facts = state.facts.max(fact);
    }
    match &event.what {
        What::Opened { root } => {
            state.root = root.clone();
            state.opened = Some(at);
        }
        What::Joined { seen, from } => {
            let m = state.members.entry(seen.member.clone()).or_insert_with(|| Member { joined: at, ..Member::default() });
            if m.session() != Some(&seen.session) {
                m.sessions.push(seen.session.clone());
            }
            m.profile = seen.profile.clone();
            m.under = seen.under.clone();
            m.seat = seen.seat.clone();
            m.run = seen.run.clone();
            m.left = None;
            m.moved_to = None;
            m.came |= from.is_some();
            m.prompt = seen.prompt.clone();
            m.work.change(&seen.refs, at, event.swept);
            m.enter(&seen.state, at);
            runs::joined(state, seen.run.as_ref());
        }
        What::Left { member, leaving } => {
            if let Some(m) = state.members.get_mut(member) {
                m.leave_state(at);
                m.left = Some(at);
                m.prompt = None;
                if let Leaving::Moved { to } = leaving {
                    m.moved_to = Some(to.clone());
                    m.work.moved();
                }
            }
            if matches!(leaving, Leaving::Moved { .. }) {
                state.items.part(member);
            }
        }
        What::Restarted { member, new, .. } => {
            if let Some(m) = state.members.get_mut(member) {
                m.sessions.push(new.clone());
                m.restarts += 1;
            }
        }
        What::Placed { member, profile, under } => {
            if let Some(m) = state.members.get_mut(member) {
                m.profile = profile.clone();
                m.under = under.clone();
            }
        }
        What::State { member, to, .. } => {
            if let Some(m) = state.members.get_mut(member) {
                m.leave_state(at);
                m.enter(to, at);
            }
        }
        What::Gap { first, last } => {
            state.lost += last.saturating_sub(*first) + 1;
            state.gapped = Some(at);
            state.runs.values_mut().filter(|r| r.ended.is_none()).for_each(|r| r.gap = true);
        }
        What::Ended => state.ended = Some(at),
        What::Reopened => state.ended = None,
        What::Unread => state.members.values_mut().for_each(|m| m.work.incomplete = true),
        What::Same { .. } | What::Typed { .. } | What::Memory { .. } => {}
        What::PromptRaised { member, prompt } => {
            if let Some(m) = state.members.get_mut(member) {
                m.prompt = Some(prompt.clone());
            }
        }
        What::PromptAnswered { member } => {
            if let Some(m) = state.members.get_mut(member) {
                m.prompt = None;
            }
        }
        What::WorkRefs { member, refs } => {
            if let Some(m) = state.members.get_mut(member) {
                m.work.change(refs, at, event.swept);
            }
        }
        What::Item { author, item } => {
            if let Some(m) = state.members.get_mut(author) {
                m.work.task(item, at, &state.items);
            }
            state.items.apply(author, item, at);
        }
        What::Run { run, member, when, step } => runs::apply(state, run, member, *when, step),
    }
    tally::count(state, event);
}

pub struct Track;

impl Aggregate for Track {
    type State = State;
    type Command = Command;
    type Event = Event;
    type Reply = Ack;
    const EVENT_MANIFEST: &'static str = MANIFEST;

    fn initial(&self) -> State {
        State::default()
    }

    fn evolve(&self, state: &mut State, event: &Event) -> Result<(), String> {
        apply(state, event);
        Ok(())
    }

    /// The turn has a time of its own, the engine's clock. The track's times
    /// are the store's and come with the command.
    fn decide(&self, state: &State, command: &Command, _: &TurnContext) -> Result<Vec<Effect<Event, Ack, Command>>, String> {
        let turn = |at: u64, swept: bool| Turn { state: state.clone(), events: Vec::new(), at, fact: None, swept };
        let turn = match command {
            Command::Read => return Ok(vec![Effect::Reply(Ack { state: Some(Box::new(state.clone())), ..Ack::of(state) })]),
            // Its id was not known to the engine, so this is no repeat
            Command::Fact { number, .. } if *number <= state.facts => {
                return Ok(vec![Effect::Reply(Ack { behind: true, ..Ack::of(state) })]);
            }
            Command::Fact { number, at, root, fact } => {
                let mut turn = turn(*at, false);
                turn.open(root);
                turn.gap(number - 1);
                turn.fact = Some(*number);
                turn.fact(fact);
                turn
            }
            Command::Sweep { at, root, facts, members, unread } => {
                let mut turn = turn(*at, true);
                if state.opened.is_some() || !members.is_empty() {
                    turn.open(root);
                    turn.gap(*facts);
                    turn.fact = None;
                    turn.sweep(members, *unread);
                }
                turn
            }
        };
        let ack = Ack::of(&turn.state);
        let mut effects = Vec::new();
        if !turn.events.is_empty() {
            effects.push(Effect::Persist(turn.events));
        }
        effects.push(Effect::Reply(ack));
        Ok(effects)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::items::End;
    use super::super::watchdog::Rule;
    use super::*;
    use crate::cockpit::{Closed, Need};
    use crate::harness::{Report, Wait};
    use teob_testkit::BehaviourTest;

    pub fn seen(member: &str, session: &str, state: &str) -> Seen {
        Seen { member: member.into(), session: session.into(), state: state.into(), profile: "claude".into(), under: None, seat: None, run: None, prompt: None, refs: Default::default() }
    }

    pub fn event(at: u64, fact: u64, what: What) -> Event {
        Event { at, fact: Some(fact), swept: false, what }
    }

    fn swept(at: u64, fact: Option<u64>, what: What) -> Event {
        Event { at, fact, swept: true, what }
    }

    pub fn joined(s: Seen) -> What {
        What::Joined { seen: s, from: None }
    }

    /// A track with its root `m1` working as session `a` from 10 on.
    pub fn opened() -> Vec<Event> {
        vec![Event { at: 10, fact: None, swept: false, what: What::Opened { root: "m1".into() } }, event(10, 1, joined(seen("m1", "a", "working")))]
    }

    pub fn fact(number: u64, at: u64, fact: Fact) -> Command {
        Command::Fact { number, at, root: "m1".into(), fact }
    }

    fn state_fact(to: &str) -> Fact {
        Fact::State { member: "m1".into(), to: to.into(), evidence: None }
    }

    fn ack(rev: u64, facts: u64) -> Ack {
        Ack { rev, facts, ..Ack::of(&State::default()) }
    }

    #[tokio::test]
    async fn the_first_fact_opens_the_track() {
        BehaviourTest::new(Track)
            .when(fact(1, 10, Fact::Joined { seen: Box::new(seen("m1", "a", "working")), from: None }))
            .await
            .then_events(opened())
            .then_reply(ack(2, 1));
    }

    #[tokio::test]
    async fn a_state_change_keeps_its_evidence_and_counts_the_time() {
        let evidence = Some(Evidence { source: "hook".into(), epoch: Some("e".into()), seq: 7 });
        let outcome = BehaviourTest::new(Track)
            .given(opened())
            .when(fact(2, 25, Fact::State { member: "m1".into(), to: "idle".into(), evidence: evidence.clone() }))
            .await
            .then_events([event(25, 2, What::State { member: "m1".into(), from: "working".into(), to: "idle".into(), evidence })]);
        let m = &outcome.state().members["m1"];
        assert_eq!((m.spent["working"], m.since, m.state.as_str(), m.entered["idle"]), (15, 25, "idle", 1));
    }

    #[tokio::test]
    async fn a_clock_set_back_never_counts_time_down() {
        let outcome = BehaviourTest::new(Track).given(opened()).when(fact(2, 3, state_fact("idle"))).await;
        assert_eq!(outcome.state().members["m1"].spent["working"], 0);
    }

    #[tokio::test]
    async fn skipped_numbers_are_a_gap() {
        BehaviourTest::new(Track)
            .given(opened())
            .when(fact(5, 30, state_fact("idle")))
            .await
            .then_events([
                event(30, 4, What::Gap { first: 2, last: 4 }),
                event(30, 5, What::State { member: "m1".into(), from: "working".into(), to: "idle".into(), evidence: None }),
            ])
            .then_reply(ack(4, 5));
    }

    #[tokio::test]
    async fn a_number_used_before_is_answered_and_not_recorded() {
        BehaviourTest::new(Track).given(opened()).when(fact(1, 30, state_fact("idle"))).await.then_no_events().then_reply(Ack { behind: true, ..ack(2, 1) });
    }

    #[tokio::test]
    async fn a_fact_that_changes_nothing_keeps_its_number() {
        for f in [
            state_fact("working"),
            Fact::Left { member: "nobody".into(), leaving: Leaving::Ended },
            Fact::Restarted { member: "nobody".into(), old: "x".into(), new: "y".into() },
        ] {
            let outcome = BehaviourTest::new(Track).given(opened()).when(fact(2, 30, f)).await;
            assert_eq!(outcome.state().facts, 2);
            assert_eq!(outcome.state().members["m1"].sessions, ["a"]);
        }
    }

    #[tokio::test]
    async fn a_restart_is_one_event_and_the_member_stays() {
        let outcome = BehaviourTest::new(Track)
            .given(opened())
            .when(fact(2, 30, Fact::Restarted { member: "m1".into(), old: "a".into(), new: "b".into() }))
            .await
            .then_events([event(30, 2, What::Restarted { member: "m1".into(), old: "a".into(), new: "b".into() })]);
        let m = &outcome.state().members["m1"];
        assert_eq!((m.sessions.as_slice(), m.restarts, m.left), (["a".to_string(), "b".to_string()].as_slice(), 1, None));
    }

    #[tokio::test]
    async fn a_member_that_gets_another_lead_or_agent_is_placed_anew() {
        let placed = |under: Option<&str>| Fact::Placed { member: "m1".into(), profile: "codex".into(), under: under.map(str::to_owned) };
        let outcome = BehaviourTest::new(Track).given(opened()).when(fact(2, 30, placed(Some("m9")))).await;
        let m = &outcome.state().members["m1"];
        assert_eq!((m.profile.as_str(), m.under.as_deref(), m.state.as_str(), m.since), ("codex", Some("m9"), "working", 10));
    }

    #[tokio::test]
    async fn the_last_live_member_ends_the_track_and_a_resume_opens_it_again() {
        let left = Fact::Left { member: "m1".into(), leaving: Leaving::Ended };
        let ended = [event(40, 2, What::Left { member: "m1".into(), leaving: Leaving::Ended }), event(40, 2, What::Ended)];
        BehaviourTest::new(Track).given(opened()).when(fact(2, 40, left)).await.then_events(ended.clone());
        let outcome = BehaviourTest::new(Track)
            .given(opened().into_iter().chain(ended))
            .when(fact(3, 90, Fact::Joined { seen: Box::new(seen("m1", "c", "starting")), from: None }))
            .await
            .then_events([event(90, 3, What::Reopened), event(90, 3, joined(seen("m1", "c", "starting")))]);
        let m = &outcome.state().members["m1"];
        assert_eq!((outcome.state().ended, m.joined, m.sessions.len(), m.spent["working"]), (None, 10, 2, 30));
    }

    #[tokio::test]
    async fn a_track_with_a_live_member_stays_open_when_its_root_ended() {
        let given = opened().into_iter().chain([event(20, 2, joined(seen("m2", "x", "working")))]);
        let outcome = BehaviourTest::new(Track).given(given).when(fact(3, 40, Fact::Left { member: "m1".into(), leaving: Leaving::Ended })).await;
        assert_eq!(outcome.state().ended, None);
    }

    fn sweep(at: u64, facts: u64, members: Vec<Seen>, unread: bool) -> Command {
        Command::Sweep { at, root: "m1".into(), facts, members, unread }
    }

    #[tokio::test]
    async fn a_sweep_that_finds_no_difference_writes_nothing() {
        BehaviourTest::new(Track).given(opened()).when(sweep(50, 1, vec![seen("m1", "a", "working")], false)).await.then_no_events().then_reply(ack(2, 1));
        // A session of the store that no track was opened for, and that has ended
        BehaviourTest::new(Track).when(sweep(50, 0, vec![], false)).await.then_no_events();
    }

    #[tokio::test]
    async fn a_sweep_recovers_ref_changes_and_marks_their_time_as_observed() {
        let mut current = seen("m1", "a", "working");
        current.refs.linked.push("demo/w-1".into());
        let refs = current.refs.clone();
        let recovered = swept(50, None, What::WorkRefs { member: "m1".into(), refs });
        BehaviourTest::new(Track).given(opened()).when(sweep(50, 1, vec![current.clone()], false)).await.then_events([recovered.clone()]);
        BehaviourTest::new(Track).given(opened().into_iter().chain([recovered])).when(sweep(60, 1, vec![current], false)).await.then_no_events();
    }

    #[tokio::test]
    async fn a_sweep_records_the_differences() {
        let given = opened().into_iter().chain([event(20, 2, joined(seen("m2", "x", "working")))]);
        BehaviourTest::new(Track)
            .given(given)
            .when(sweep(50, 4, vec![seen("m1", "b", "idle"), seen("m3", "y", "idle")], false))
            .await
            .then_events([
                swept(50, Some(4), What::Gap { first: 3, last: 4 }),
                swept(50, None, What::Restarted { member: "m1".into(), old: "a".into(), new: "b".into() }),
                swept(50, None, What::State { member: "m1".into(), from: "working".into(), to: "idle".into(), evidence: None }),
                swept(50, None, joined(seen("m3", "y", "idle"))),
                swept(50, None, What::Left { member: "m2".into(), leaving: Leaving::Missing }),
            ])
            .then_reply(ack(8, 4));
    }

    #[tokio::test]
    async fn a_store_that_was_not_read_ends_nobody() {
        let outcome = BehaviourTest::new(Track).given(opened()).when(sweep(50, 0, vec![], true)).await.then_events([swept(50, None, What::Unread)]);
        assert!(outcome.state().any_live());
        let given = opened().into_iter().chain([event(20, 2, joined(seen("m2", "x", "working")))]);
        let outcome = BehaviourTest::new(Track).given(given).when(sweep(50, 2, vec![seen("m1", "a", "idle")], true)).await;
        assert_eq!((outcome.state().members["m1"].state.as_str(), outcome.state().members["m2"].left), ("idle", None));
    }

    #[tokio::test]
    async fn a_store_that_is_behind_is_told_the_number_to_count_from() {
        let given = opened().into_iter().chain([event(20, 9, What::Same { member: "m1".into() })]);
        BehaviourTest::new(Track).given(given).when(sweep(50, 1, vec![seen("m1", "a", "working")], false)).await.then_reply(ack(3, 9));
    }

    /// A small generator, so that a failure can be run again from its seed.
    fn random(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    fn any_command(seed: &mut u64, number: &mut u64, at: u64) -> Command {
        let pick = |seed: &mut u64, of: &[&str]| of[(random(seed) % of.len() as u64) as usize].to_string();
        let member = pick(seed, &["m1", "m2", "m3"]);
        let run = (random(seed) % 2 == 0).then(|| "r1".to_string());
        let one = Seen { member: member.clone(), seat: run.as_ref().map(|_| "validator".into()), run, ..seen("", &pick(seed, &["a", "b", "c", "d"]), &pick(seed, &["idle", "working"])) };
        if random(seed) % 9 == 0 {
            return sweep(at, *number, vec![one], random(seed) % 3 == 0);
        }
        *number += 1 + u64::from(random(seed) % 11 == 0);
        let f = match random(seed) % 26 {
            20 | 21 => Fact::Typed { member },
            22.. => Fact::Run { record: Box::new(any_record(seed, at)) },
            6 => Fact::Prompt { member, prompt: (random(seed) % 2 == 0).then(|| Prompt { kind: "permission".into(), since: at }) },
            7 => Fact::Left { member, leaving: Leaving::Moved { to: "trk-other".into() } },
            8..=19 => Fact::Item { author: member, item: Box::new(any_change(seed, at)) },
            0 | 1 => Fact::State { member, to: one.state, evidence: None },
            2 => Fact::Joined { seen: Box::new(one), from: None },
            3 => Fact::Restarted { member, old: "a".into(), new: one.session },
            4 | 5 => Fact::Left { member, leaving: Leaving::Ended },
        };
        fact(*number, at, f)
    }

    /// A run's record grows in no order here, and can shrink: a turn takes what it gets.
    fn any_record(seed: &mut u64, at: u64) -> Record {
        let launches = (0..1 + random(seed) % 3).map(|n| runs::tests::launch(at / 2 + n, ["a", "b", "c"][n as usize], ["supervisor", "engineer", "validator"][n as usize]));
        let launches = launches.collect();
        let steps = [
            Step::Ready { head: None },
            Step::Verdict { round: 1, verdict: "approve".into(), p1: 0, p2: 1, p3: 2 },
            Step::Merged { head: "h".into(), pr: 1, commit: "c".into() },
        ];
        let facts = steps.into_iter().take((random(seed) % 4) as usize).map(|step| runs::tests::noted(at, "c", step)).collect();
        runs::tests::record(launches, facts)
    }

    fn any_change(seed: &mut u64, at: u64) -> Change {
        let number = |seed: &mut u64| random(seed) % 90;
        match random(seed) % 11 {
            0 => {
                let kind = ["needs_human", "done", "status", "plan"][(random(seed) % 4) as usize];
                let closed = (random(seed) % 3 == 0).then(|| End { at, outcome: "seen".into() });
                Change::ReportFiled { report: Box::new(Report { id: format!("r{}", number(seed)), kind: kind.into(), text: "words".into(), created: at, closed, ..Report::default() }) }
            }
            1 => Change::ReportClosed { report: format!("r{}", number(seed)), end: End { at, outcome: "answered".into() } },
            2 => Change::PlanApproved { report: format!("r{}", number(seed)), at },
            3 => Change::NeedAsked { need: Box::new(Need { id: format!("n{}", random(seed) % 3), updated: at, ..Need::default() }) },
            4 => Change::NeedClosed { need: format!("n{}", random(seed) % 3), how: Closed { outcome: "answered".into(), at, ..Closed::default() } },
            5 => Change::NeedOutdated { need: "n1".into(), asked: at.saturating_sub(random(seed) % 60), at },
            6 => Change::WaitRegistered { wait: Box::new(Wait { id: format!("w{}", number(seed)), created: at, ..Wait::default() }) },
            7 => Change::WaitCleared { wait: format!("w{}", number(seed)), at, outcome: "over".into(), by: String::new() },
            8 => Change::Flagged { rule: Rule::Held, since: random(seed) % 3, at },
            9 => Change::FlagEnded { rule: Rule::Held, since: random(seed) % 3, at },
            _ => Change::WaitLate { wait: format!("w{}", number(seed)), level: 1, at, marked: false },
        }
    }

    async fn run(commands: &[Command]) -> (Vec<Event>, State) {
        let (mut events, mut state) = (Vec::new(), State::default());
        for c in commands {
            for effect in Track.decide(&state, c, &TurnContext::at(1)).unwrap() {
                match effect {
                    Effect::Persist(new) => {
                        new.iter().for_each(|e| apply(&mut state, e));
                        events.extend(new);
                    }
                    // What the turn worked out is what the events give
                    Effect::Reply(ack) => assert_eq!((ack.rev, ack.facts), (state.rev, state.facts)),
                    _ => panic!("another effect"),
                }
            }
        }
        (events, state)
    }

    #[tokio::test]
    async fn the_same_commands_give_the_same_journal_and_any_cut_of_it_the_same_state() {
        for mut seed in 1..=200u64 {
            let start = seed;
            let (mut number, mut at) = (0, 0);
            let commands: Vec<Command> = (0..60)
                .map(|_| {
                    at += random(&mut seed) % 50;
                    any_command(&mut seed, &mut number, at)
                })
                .collect();
            let (events, state) = run(&commands).await;
            assert_eq!(run(&commands).await, (events.clone(), state.clone()), "seed {start}");
            let cut = (random(&mut seed) % (events.len() as u64 + 1)) as usize;
            let mut folded = State::default();
            events[..cut].iter().for_each(|e| apply(&mut folded, e));
            // As a snapshot is: written and read again
            let mut folded: State = serde_json::from_str(&serde_json::to_string(&folded).unwrap()).unwrap();
            for e in &events[cut..] {
                let e: Event = serde_json::from_str(&serde_json::to_string(e).unwrap()).unwrap();
                apply(&mut folded, &e);
            }
            assert_eq!(folded, state, "seed {start}, cut {cut}");
            assert_eq!(state.ended.is_some(), state.opened.is_some() && !state.any_live() && !state.members.is_empty() && !state.items.owes(), "seed {start}");
        }
    }
}
