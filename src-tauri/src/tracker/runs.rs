//! The unit runs of a track (D20, MCR-727): what the run's own record says,
//! step by step, and the measures of MCR-712 its steps allow. Pure, as
//! `track.rs`. The record is the truth: the harness shows it whole after each
//! step, and what the track has not yet of it becomes events. So a repeat
//! records nothing twice, and a step that got lost comes with the next look.
use super::tally::until;
use super::track::{Leaving, State, Turn, What};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// One step of a run: ids, commits and counts, never a title or a text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "step")]
pub enum Step {
    Started {
        /// The work item. A Local run has only the operator's words, which stay in its record
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issue: Option<String>,
        #[serde(default)]
        local: bool,
        /// Review rounds it may use
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<u64>,
        /// It had steps already when the journal took it up
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        late: bool,
    },
    /// The operator's confirmation of the start, by the digest over what it named
    ManifestApproved { digest: String },
    /// By the lead. Criteria the operator approved are in the manifest
    CriteriaRecorded { version: u64, count: u64 },
    Launched {
        seat: String,
        /// As the run's record names it
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaces: Option<String>,
    },
    /// A validator is at work, and the last one's verdict is in
    RoundStarted {
        round: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head: Option<String>,
    },
    /// Built and tested, by the engineer's word. No head where no commit names the work
    Ready {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head: Option<String>,
    },
    PullRequest { head: String, pr: u64 },
    /// With the findings it adds, by severity
    Verdict { round: u64, verdict: String, p1: u64, p2: u64, p3: u64 },
    FollowUp { finding: String, issue: String },
    CheckAllowed { head: String, pr: u64 },
    CheckRefused { head: String, pr: u64, blockers: u64 },
    Merged { head: String, pr: u64, commit: String },
    /// `lost`: a validator that left no verdict
    MemberEnded {
        seat: String,
        #[serde(default)]
        lost: bool,
    },
    Ended { outcome: Outcome },
}

impl Step {
    /// It stands in the run's record as a fact: they are counted, and never change there.
    fn noted(&self) -> bool {
        matches!(self, Step::CriteriaRecorded { .. } | Step::Ready { .. } | Step::PullRequest { .. } | Step::Verdict { .. } | Step::FollowUp { .. } | Step::CheckAllowed { .. } | Step::Merged { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Merged,
    /// A Local run, which has no merge: its last verdict approves
    Approved,
    /// The rounds are used and the last verdict does not approve
    RoundLimit,
    /// Its last member left with nothing of the above
    Abandoned,
    /// Its members are in another track, with the whole run
    Elsewhere,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    pub at: u64,
    pub session: String,
    pub seat: String,
    pub head: Option<String>,
    pub replaces: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Noted {
    pub at: u64,
    pub session: String,
    pub step: Step,
}

/// A run as its record has it now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub run: String,
    pub issue: Option<String>,
    pub local: bool,
    pub max: Option<u64>,
    /// The digest of the manifest the operator approved
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest: Option<String>,
    /// The launches that are confirmed, the lead's first
    pub launches: Vec<Launch>,
    /// Its facts in their order, each a step that is `noted`
    pub facts: Vec<Noted>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Judged {
    pub at: u64,
    pub member: String,
    pub verdict: String,
    pub p1: u64,
    pub p2: u64,
    pub p3: u64,
}

/// What a member of a run had before the operator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Waited {
    pub ms: u64,
    /// Prompts, and questions to the operator
    pub stops: u64,
}

/// A run as a track knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Run {
    pub started: Option<u64>,
    pub issue: Option<String>,
    pub local: bool,
    pub max: Option<u64>,
    /// The seat of each session its record launched
    pub launched: BTreeMap<String, String>,
    /// How many facts of its record are here
    pub noted: u64,
    /// The last round that started
    pub round: u64,
    /// The first time work was reported built and tested
    pub ready: Option<u64>,
    pub verdicts: Vec<Judged>,
    pub refused: u64,
    pub pr: Option<u64>,
    pub merged: Option<u64>,
    pub ended: Option<u64>,
    pub outcome: Option<Outcome>,
    /// As it was when the run ended
    pub waited: BTreeMap<String, Waited>,
    /// Facts of this track got lost while it ran
    pub gap: bool,
    /// The journal took it up after its first steps
    pub late: bool,
}

impl Run {
    /// Someone is at work in it again, whatever it ended with before. A merge stands.
    fn go_on(&mut self) {
        if self.merged.is_none() {
            (self.ended, self.outcome) = (None, None);
            self.waited.clear();
        }
    }

    fn approved(&self) -> bool {
        self.verdicts.last().is_some_and(|v| v.verdict == "approve")
    }

    fn lacks(&self, record: &Record) -> bool {
        (self.noted as usize) < record.facts.len() || record.launches.iter().any(|l| !self.launched.contains_key(&l.session))
    }
}

/// The member a session of a run is, or was. One that is not in this track goes by its session.
fn member(state: &State, session: &str) -> String {
    state.members.iter().find(|(_, m)| m.sessions.iter().any(|s| s == session)).map_or(session, |(key, _)| key).to_owned()
}

fn waited(state: &State, run: &str, now: u64) -> BTreeMap<String, Waited> {
    let of_run = state.members.iter().filter(|(_, m)| m.run.as_deref() == Some(run));
    let own = of_run.map(|(key, _)| {
        let tally = state.tallies.get(key).map(|t| until(t, now)).unwrap_or_default();
        (key.clone(), Waited { ms: tally.asking, stops: tally.prompts + tally.reports.get("needs_human").copied().unwrap_or(0) })
    });
    own.collect()
}

/// The validators of a run that ended without a verdict, before its merge if
/// it has one. None when one that left no verdict was not in this track, or
/// went on in another before that.
fn lost(state: &State, run: &Run) -> Option<u64> {
    let mut lost = 0;
    for (session, _) in run.launched.iter().filter(|(_, seat)| *seat == "validator") {
        let key = member(state, session);
        if !run.verdicts.iter().any(|v| v.member == key) {
            let m = state.members.get(&key)?;
            if m.left.is_some_and(|left| run.merged.is_none_or(|merged| left <= merged)) {
                if m.moved_to.is_some() {
                    return None;
                }
                lost += 1;
            }
        }
    }
    Some(lost)
}

const APART: &str = "A part of this run is not in this track";
const GAP: &str = "Events of this run were lost on the way to the journal";

/// Why the time a run waited for the operator is not known here.
fn unwatched(state: &State, run: &Run) -> Option<&'static str> {
    let here = |session: &String| state.members.values().any(|m| m.sessions.contains(session) && !m.came);
    if state.counted.is_none_or(|counted| run.started.is_none_or(|started| counted > started && state.opened != Some(counted))) {
        Some("An earlier version recorded a part of this run and did not count it")
    } else if !run.launched.keys().all(here) {
        Some(APART)
    } else if run.gap {
        Some(GAP)
    } else {
        None
    }
}

/// The measures of each run of the track. One that is not known is null, with
/// the reason in `unknown`: none is given as 0.
pub(super) fn measures(state: &State, now: u64) -> Vec<Value> {
    let mut runs: Vec<(&String, &Run, u64)> = state.runs.iter().filter_map(|(id, run)| Some((id, run, run.started?))).collect();
    runs.sort_by_key(|(_, _, started)| *started);
    runs.into_iter().map(|(id, run, started)| measure(state, id, run, started, now)).collect()
}

fn measure(state: &State, id: &str, run: &Run, started: u64, now: u64) -> Value {
    let mut unknown: BTreeMap<&str, &str> = BTreeMap::new();
    let mut span = |name: &'static str, from: Result<u64, &'static str>, to: Result<u64, &'static str>| {
        // A clock that was set back gives no time, and not none
        let ms = from.and_then(|from| to.and_then(|to| to.checked_sub(from).ok_or("The clock was set back meanwhile")));
        ms.map_err(|why| unknown.insert(name, why)).ok()
    };
    let verdict = run.verdicts.first().map(|v| v.at).ok_or(if run.ended.is_some() { "No verdict was recorded" } else { "No verdict yet" });
    let merge = run.merged.ok_or(match (run.local, run.ended) {
        (true, _) => "A Local run has no merge",
        (_, Some(_)) => "No merge was recorded",
        _ => "No merge yet",
    });
    let took = span("took", Ok(started), Ok(run.ended.unwrap_or(now)));
    let first = span("firstVerdict", Ok(started), verdict);
    let review = span("readyToVerdict", run.ready.ok_or("No work was reported as built and tested"), verdict);
    let merging = span("verdictToMerge", verdict, merge);
    if let Some(why) = unwatched(state, run) {
        unknown.insert("waited", why);
    }
    if let Err(why) = verdict {
        unknown.insert("findings", why);
    }
    let lost = lost(state, run);
    if lost.is_none() {
        unknown.insert("lost", APART);
    }
    // The run's record does not hold them, so nothing makes up for one that is not here
    let refused = (!run.late && !run.gap).then_some(run.refused);
    if refused.is_none() {
        unknown.insert("refused", if run.gap { GAP } else { "The journal took this run up after its first steps" });
    }
    let waits = if run.ended.is_some() { run.waited.clone() } else { waited(state, id, now) };
    let known = !unknown.contains_key("waited");
    let sum = |of: fn(&Judged) -> u64| run.verdicts.iter().map(of).sum::<u64>();
    json!({
        "run": id, "issue": run.issue, "local": run.local, "started": started, "ended": run.ended, "outcome": run.outcome, "pr": run.pr,
        "took": took, "firstVerdict": first, "readyToVerdict": review, "verdictToMerge": merging,
        "rounds": run.verdicts.len(), "maxRounds": run.max, "round": run.round, "lost": lost, "refused": refused,
        "findings": verdict.is_ok().then(|| json!({ "P1": sum(|v| v.p1), "P2": sum(|v| v.p2), "P3": sum(|v| v.p3) })),
        "waited": known.then(|| waits.values().map(|w| w.ms).sum::<u64>()),
        // By member, of those that did
        "waits": known.then(|| waits.iter().filter(|(_, w)| w.stops > 0 || w.ms > 0).map(|(member, w)| json!({ "member": member, "ms": w.ms, "stops": w.stops })).collect::<Vec<_>>()),
        "unknown": unknown,
    })
}

impl State {
    /// Whether `record` has a step that is not here.
    pub fn lacks(&self, record: &Record) -> bool {
        !record.launches.is_empty() && self.runs.get(&record.run).is_none_or(|run| run.lacks(record))
    }
}

impl Turn {
    fn step(&mut self, run: &str, member: String, when: u64, step: Step) {
        self.push(What::Run { run: run.to_owned(), member, when, step });
    }

    /// Records what the track has not yet of a run.
    pub(super) fn run(&mut self, record: &Record) -> bool {
        let known = self.state.runs.get(&record.run).cloned().unwrap_or_default();
        let id = record.run.as_str();
        let Some(first) = record.launches.first().filter(|_| known.lacks(record)) else { return false };
        if known.started.is_none() {
            let started = Step::Started { issue: record.issue.clone(), local: record.local, max: record.max, late: !record.facts.is_empty() };
            self.step(id, member(&self.state, &first.session), first.at, started);
            if let Some(digest) = &record.manifest {
                self.step(id, member(&self.state, &first.session), first.at, Step::ManifestApproved { digest: digest.clone() });
            }
        }
        let mut launches = record.launches.iter().filter(|l| !known.launched.contains_key(&l.session)).peekable();
        // The facts keep their order, also where the clock contradicts it
        for fact in record.facts.iter().skip(known.noted as usize) {
            while let Some(launch) = launches.next_if(|l| l.at <= fact.at) {
                self.launched(id, launch);
            }
            self.step(id, member(&self.state, &fact.session), fact.at, fact.step.clone());
        }
        launches.for_each(|launch| self.launched(id, launch));
        self.end_run(id);
        true
    }

    fn launched(&mut self, id: &str, launch: &Launch) {
        let who = member(&self.state, &launch.session);
        let replaces = launch.replaces.as_ref().map(|old| member(&self.state, old));
        self.step(id, who.clone(), launch.at, Step::Launched { seat: launch.seat.clone(), session: launch.session.clone(), replaces });
        let judged = self.state.runs.get(id).map_or(0, |run| run.verdicts.len() as u64);
        // One that replaces a lost validator goes on with its round
        if launch.seat == "validator" && self.state.runs.get(id).is_some_and(|run| run.round <= judged) {
            self.step(id, who, launch.at, Step::RoundStarted { round: judged + 1, head: launch.head.clone() });
        }
    }

    /// A check the gate refused. The run's record has none of it, so it is told once.
    pub(super) fn refused(&mut self, run: &str, refused: &Noted) -> bool {
        self.step(run, member(&self.state, &refused.session), refused.at, refused.step.clone());
        true
    }

    /// A member of a run left this track.
    pub(super) fn left_run(&mut self, key: &str, leaving: &Leaving) {
        let Some((run, seat)) = self.state.members.get(key).and_then(|m| Some((m.run.clone()?, m.seat.clone()?))) else { return };
        let Some(known) = self.state.runs.get(&run).filter(|r| r.started.is_some()) else { return };
        if !matches!(leaving, Leaving::Moved { .. }) {
            let lost = seat == "validator" && known.merged.is_none() && !known.verdicts.iter().any(|v| v.member == key);
            self.step(&run, key.to_owned(), self.at, Step::MemberEnded { seat, lost });
        }
        self.end_run(&run);
    }

    /// A run ends at its merge, else when its last member left.
    fn end_run(&mut self, id: &str) {
        let Some(run) = self.state.runs.get(id).filter(|r| r.started.is_some()) else { return };
        let mut members = self.state.members.values().filter(|m| m.run.as_deref() == Some(id)).peekable();
        let used = |n: u64| run.max.is_some_and(|max| n >= max);
        let outcome = if run.merged.is_some() {
            Outcome::Merged
        } else if members.peek().is_none() || members.clone().any(|m| m.left.is_none()) {
            return;
        } else if members.any(|m| m.moved_to.is_some()) {
            Outcome::Elsewhere
        } else if run.local && run.approved() {
            Outcome::Approved
        } else if !run.approved() && (used(run.verdicts.len() as u64) || lost(&self.state, run).is_some_and(used)) {
            Outcome::RoundLimit
        } else {
            Outcome::Abandoned
        };
        if run.outcome != Some(outcome) {
            // A run can be told first long after it ended
            let left = self.state.members.values().filter(|m| m.run.as_deref() == Some(id)).filter_map(|m| m.left).max();
            let when = run.merged.or(left).unwrap_or(self.at);
            self.step(id, self.state.root.clone(), when, Step::Ended { outcome });
        }
    }
}

/// A member of a run came, or came back.
pub(super) fn joined(state: &mut State, run: Option<&String>) {
    if let Some(run) = run.and_then(|run| state.runs.get_mut(run)) {
        run.go_on();
    }
}

/// Makes a step true of the state.
pub(super) fn apply(state: &mut State, id: &str, member: &str, when: u64, step: &Step) {
    let ended = matches!(step, Step::Ended { .. }).then(|| waited(state, id, when));
    let gapped = state.gapped;
    let run = state.runs.entry(id.to_owned()).or_default();
    run.noted += u64::from(step.noted());
    match step {
        Step::Started { issue, local, max, late } => {
            (run.started, run.issue, run.local, run.max, run.late) = (Some(when), issue.clone(), *local, *max, *late);
            run.gap |= gapped.is_some_and(|gap| gap >= when);
        }
        Step::Launched { seat, session, .. } => {
            run.launched.insert(session.clone(), seat.clone());
            run.go_on();
        }
        Step::RoundStarted { round, .. } => run.round = *round,
        Step::Ready { .. } => drop(run.ready.get_or_insert(when)),
        Step::PullRequest { pr, .. } => run.pr = Some(*pr),
        Step::Verdict { verdict, p1, p2, p3, .. } => run.verdicts.push(Judged { at: when, member: member.to_owned(), verdict: verdict.clone(), p1: *p1, p2: *p2, p3: *p3 }),
        Step::ManifestApproved { .. } | Step::CriteriaRecorded { .. } | Step::FollowUp { .. } | Step::CheckAllowed { .. } => {}
        Step::CheckRefused { .. } => run.refused += 1,
        Step::Merged { pr, .. } => (run.pr, run.merged) = (Some(*pr), Some(when)),
        Step::MemberEnded { .. } => {}
        Step::Ended { outcome } => {
            (run.ended, run.outcome) = (Some(when), Some(*outcome));
            run.waited = ended.unwrap_or_default();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::track::tests::{event, fact, joined, opened, seen};
    use super::super::track::{Call, Event, Fact, Prompt, Seen, Track};
    use super::super::summary;
    use super::*;
    use teob::runtime::Aggregate;
    use teob_testkit::BehaviourTest;

    pub fn launch(at: u64, session: &str, seat: &str) -> Launch {
        Launch { at, session: session.into(), seat: seat.into(), head: (seat == "validator").then(|| "h1".into()), replaces: None }
    }

    pub fn noted(at: u64, session: &str, step: Step) -> Noted {
        Noted { at, session: session.into(), step }
    }

    fn verdict(at: u64, session: &str, round: u64, verdict: &str, p1: u64) -> Noted {
        noted(at, session, Step::Verdict { round, verdict: verdict.into(), p1, p2: 0, p3: 1 })
    }

    pub fn record(launches: Vec<Launch>, facts: Vec<Noted>) -> Record {
        Record { run: "r1".into(), issue: Some("AB-1".into()), local: false, max: Some(2), manifest: None, launches, facts }
    }

    fn told(record: Record) -> Fact {
        Fact::Run { record: Box::new(record) }
    }

    fn of_run(member: &str, session: &str, seat: &str) -> Seen {
        Seen { seat: Some(seat.into()), run: Some("r1".into()), ..seen(member, session, "working") }
    }

    /// A lead `m1` of the run and its track
    fn lead() -> Vec<Event> {
        let mut events = opened();
        events[1].what = joined(of_run("m1", "a", "supervisor"));
        events
    }

    struct Tour {
        state: State,
        number: u64,
    }

    impl Tour {
        fn new() -> Self {
            let mut state = State::default();
            lead().iter().for_each(|e| Track.evolve(&mut state, e).unwrap());
            Tour { state, number: 1 }
        }

        /// The steps the fact gave
        fn tell(&mut self, at: u64, told: Fact) -> Vec<Step> {
            self.number += 1;
            let mut steps = Vec::new();
            for effect in Track.decide(&self.state, &fact(self.number, at, told), &teob::runtime::TurnContext::at(1)).unwrap() {
                if let teob::runtime::Effect::Persist(events) = effect {
                    for e in events {
                        // As the journal has it
                        let e: Event = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
                        Track.evolve(&mut self.state, &e).unwrap();
                        if let What::Run { step, .. } = e.what {
                            steps.push(step);
                        }
                    }
                }
            }
            steps
        }

        fn join(&mut self, at: u64, member: &str, seat: &str) {
            self.tell(at, Fact::Joined { seen: Box::new(of_run(member, member, seat)), from: None });
        }

        fn leave(&mut self, at: u64, member: &str) -> Vec<Step> {
            self.tell(at, Fact::Left { member: member.into(), leaving: Leaving::Ended })
        }

        fn run(&self, now: u64) -> Value {
            summary(&self.state, now)["runs"][0].clone()
        }
    }

    fn ended(outcome: Outcome) -> Step {
        Step::Ended { outcome }
    }

    #[test]
    fn work_status_matches_the_unit_issue_and_shows_only_the_selected_seat() {
        let mut tour = Tour::new();
        tour.join(12, "v1", "validator");
        tour.tell(13, told(record(vec![launch(10, "a", "supervisor"), launch(12, "v1", "validator")], vec![])));
        tour.number += 1;
        tour.tell(20, Fact::Typed { member: "m1".into() });
        let status = tour.state.work_status("v1", "v1", Some("jira:AB-1")).unwrap().unwrap();
        assert_eq!(status["unit"]["issue"], "AB-1");
        assert_eq!(status["unit"]["member"], "validator");
        assert_eq!(status["unit"]["gap"], true);
        assert_eq!(status["gap"], true);
        assert!(!status.to_string().contains("supervisor"));
        assert!(tour.state.work_status("v1", "v1", Some("AB-2")).unwrap().is_none());
    }

    #[tokio::test]
    async fn a_record_is_told_whole_and_only_what_is_new_of_it_is_written() {
        let first = record(vec![launch(9, "a", "supervisor")], vec![]);
        let step = |at, fact, when, step| event(at, fact, What::Run { run: "r1".into(), member: "m1".into(), when, step });
        let outcome = BehaviourTest::new(Track).given(lead()).when(fact(2, 12, told(first.clone()))).await.then_events([
            step(12, 2, 9, Step::Started { issue: Some("AB-1".into()), local: false, max: Some(2), late: false }),
            step(12, 2, 9, Step::Launched { seat: "supervisor".into(), session: "a".into(), replaces: None }),
        ]);
        assert!(!outcome.state().lacks(&first));
        let mut tour = Tour::new();
        tour.tell(12, told(first.clone()));
        let rev = tour.state.rev;
        assert_eq!(tour.tell(13, told(first.clone())), []);
        assert_eq!(tour.state.rev, rev + 1, "one event keeps the number");
        let more = Record { facts: vec![noted(20, "a", Step::Ready { head: Some("h1".into()) })], ..first };
        assert!(tour.state.lacks(&more));
        assert_eq!(tour.tell(21, told(more.clone())), [Step::Ready { head: Some("h1".into()) }]);
        assert_eq!(tour.tell(22, told(more)), []);
    }

    #[test]
    fn a_run_to_its_merge_answers_how_long_where_it_waited_how_many_rounds_and_what_it_ended_with() {
        let mut tour = Tour::new();
        let mut now = record(vec![launch(10, "a", "supervisor")], vec![]);
        tour.tell(10, told(now.clone()));
        tour.join(20, "m2", "engineer");
        now.launches.push(launch(20, "m2", "engineer"));
        // The engineer stands at a prompt, and the lead at none
        tour.tell(30, Fact::Prompt { member: "m2".into(), prompt: Some(Prompt { kind: "permission".into(), since: 30 }) });
        tour.tell(70, Fact::Prompt { member: "m2".into(), prompt: None });
        now.facts.push(noted(100, "m2", Step::Ready { head: Some("h1".into()) }));
        tour.tell(100, told(now.clone()));
        tour.join(120, "v1", "validator");
        now.launches.push(launch(120, "v1", "validator"));
        assert_eq!(tour.tell(120, told(now.clone()))[1], Step::RoundStarted { round: 1, head: Some("h1".into()) });
        now.facts.push(verdict(200, "v1", 1, "request-changes", 2));
        tour.tell(200, told(now.clone()));
        let going = tour.run(250);
        assert_eq!((&going["took"], &going["verdictToMerge"], &going["unknown"]["verdictToMerge"]), (&json!(240), &Value::Null, &json!("No merge yet")));
        // Its verdict is in: that it ends is no loss
        assert_eq!(tour.leave(260, "v1"), [Step::MemberEnded { seat: "validator".into(), lost: false }]);
        tour.join(300, "v2", "validator");
        now.launches.push(launch(300, "v2", "validator"));
        now.facts.push(verdict(400, "v2", 2, "approve", 0));
        now.facts.push(noted(450, "a", Step::Merged { head: "h2".into(), pr: 7, commit: "c".into() }));
        let steps = tour.tell(450, told(now.clone()));
        assert_eq!(steps[1], Step::RoundStarted { round: 2, head: Some("h1".into()) });
        assert_eq!(steps.last(), Some(&ended(Outcome::Merged)));
        // What comes after the merge changes none of it
        tour.tell(500, Fact::Prompt { member: "m1".into(), prompt: Some(Prompt { kind: "permission".into(), since: 500 }) });
        tour.leave(600, "v2");
        assert_eq!(tour.leave(600, "m2"), [Step::MemberEnded { seat: "engineer".into(), lost: false }]);
        tour.leave(700, "m1");
        assert_eq!(
            tour.run(9000),
            json!({
                "run": "r1", "issue": "AB-1", "local": false, "started": 10, "ended": 450, "outcome": "merged", "pr": 7,
                "took": 440, "firstVerdict": 190, "readyToVerdict": 100, "verdictToMerge": 250,
                "rounds": 2, "round": 2, "maxRounds": 2, "lost": 0, "refused": 0, "findings": { "P1": 2, "P2": 0, "P3": 2 },
                "waited": 40, "waits": [{ "member": "m2", "ms": 40, "stops": 1 }], "unknown": {},
            })
        );
    }

    #[test]
    fn a_run_without_a_merge_says_what_it_ended_with() {
        let end = |verdicts: Vec<Noted>, local: bool, lost: usize| {
            let mut tour = Tour::new();
            let mut now = Record { local, ..record(vec![launch(10, "a", "supervisor")], verdicts) };
            for n in 0..lost {
                let id = format!("x{n}");
                tour.join(20, &id, "validator");
                now.launches.push(launch(20, &id, "validator"));
            }
            tour.tell(30, told(now));
            for n in 0..lost {
                assert_eq!(tour.leave(40, &format!("x{n}")), [Step::MemberEnded { seat: "validator".into(), lost: true }]);
            }
            (tour.leave(50, "m1").pop(), tour.run(60))
        };
        let no = |round| verdict(20, "v", round, "request-changes", 1);
        assert_eq!(end(vec![no(1), no(2)], false, 0).0, Some(ended(Outcome::RoundLimit)));
        assert_eq!(end(vec![no(1)], false, 0).0, Some(ended(Outcome::Abandoned)));
        assert_eq!(end(vec![verdict(20, "v", 1, "approve", 0)], false, 0).0, Some(ended(Outcome::Abandoned)));
        let (outcome, run) = end(vec![verdict(20, "v", 1, "approve", 0)], true, 0);
        assert_eq!((outcome, &run["unknown"]["verdictToMerge"]), (Some(ended(Outcome::Approved)), &json!("A Local run has no merge")));
        let (outcome, run) = end(vec![], false, 2);
        assert_eq!((outcome, &run["lost"], &run["rounds"], &run["findings"], &run["firstVerdict"]), (Some(ended(Outcome::RoundLimit)), &json!(2), &json!(0), &Value::Null, &Value::Null));
        assert_eq!(run["unknown"]["firstVerdict"], "No verdict was recorded");
    }

    #[test]
    fn a_validator_that_replaces_a_lost_one_goes_on_with_its_round() {
        let mut tour = Tour::new();
        let mut now = record(vec![launch(10, "a", "supervisor"), launch(20, "v1", "validator")], vec![]);
        tour.join(20, "v1", "validator");
        tour.tell(20, told(now.clone()));
        tour.leave(30, "v1");
        tour.join(40, "v2", "validator");
        now.launches.push(Launch { replaces: Some("v1".into()), ..launch(40, "v2", "validator") });
        assert_eq!(tour.tell(40, told(now)), [Step::Launched { seat: "validator".into(), session: "v2".into(), replaces: Some("v1".into()) }]);
        assert_eq!((&tour.run(50)["round"], &tour.run(50)["lost"]), (&json!(1), &json!(1)));
    }

    #[test]
    fn a_member_that_comes_back_opens_its_run_again() {
        let mut tour = Tour::new();
        tour.tell(12, told(record(vec![launch(10, "a", "supervisor")], vec![])));
        assert_eq!(tour.leave(20, "m1"), [Step::MemberEnded { seat: "supervisor".into(), lost: false }, ended(Outcome::Abandoned)]);
        assert_eq!(tour.run(30)["took"], 10);
        tour.join(40, "m1", "supervisor");
        assert_eq!((&tour.run(50)["outcome"], &tour.run(50)["took"]), (&Value::Null, &json!(40)));
        assert_eq!(tour.leave(60, "m1").pop(), Some(ended(Outcome::Abandoned)));
    }

    #[test]
    fn a_run_told_first_after_its_members_left_ended_when_the_last_of_them_did() {
        let mut tour = Tour::new();
        tour.join(20, "m2", "engineer");
        tour.leave(40, "m2");
        tour.leave(50, "m1");
        let now = record(vec![launch(10, "a", "supervisor"), launch(20, "m2", "engineer")], vec![]);
        assert_eq!(tour.tell(900, told(now)).pop(), Some(ended(Outcome::Abandoned)));
        let run = tour.run(1000);
        assert_eq!((&run["ended"], &run["took"]), (&json!(50), &json!(40)));
    }

    #[test]
    fn a_merge_told_late_ends_the_wait_that_stands_at_the_merge() {
        let mut tour = Tour::new();
        let mut now = record(vec![launch(10, "a", "supervisor")], vec![]);
        tour.tell(10, told(now.clone()));
        tour.tell(30, Fact::Prompt { member: "m1".into(), prompt: Some(Prompt { kind: "permission".into(), since: 30 }) });
        now.facts.push(noted(60, "a", Step::Merged { head: "h1".into(), pr: 7, commit: "c".into() }));
        tour.tell(500, told(now));
        let run = tour.run(1000);
        assert_eq!((&run["took"], &run["waited"]), (&json!(50), &json!(30)));
    }

    #[test]
    fn a_run_whose_members_go_to_another_track_ends_here_as_that() {
        let mut tour = Tour::new();
        tour.tell(12, told(record(vec![launch(10, "a", "supervisor")], vec![])));
        let steps = tour.tell(20, Fact::Left { member: "m1".into(), leaving: Leaving::Moved { to: "trk-2".into() } });
        assert_eq!(steps, [ended(Outcome::Elsewhere)]);
        assert!(tour.state.ended.is_some());
    }

    #[test]
    fn a_validator_that_went_to_another_track_is_not_known_as_lost() {
        let lost = |moved: u64, merged: Option<u64>| {
            let mut tour = Tour::new();
            tour.join(20, "v1", "validator");
            let mut now = record(vec![launch(10, "a", "supervisor"), launch(20, "v1", "validator")], vec![]);
            tour.tell(20, told(now.clone()));
            if let Some(at) = merged {
                now.facts.push(noted(at, "a", Step::Merged { head: "h1".into(), pr: 7, commit: "c".into() }));
                tour.tell(at, told(now));
            }
            tour.tell(moved, Fact::Left { member: "v1".into(), leaving: Leaving::Moved { to: "trk-2".into() } });
            let run = tour.run(90);
            (run["lost"].clone(), run["unknown"]["lost"].clone())
        };
        assert_eq!(lost(30, None), (Value::Null, json!(APART)));
        // It was here to the end of the run
        assert_eq!(lost(50, Some(40)), (json!(0), Value::Null));
    }

    /// A measure that is not known is null with the reason, and none is 0.
    #[test]
    fn what_cannot_be_measured_says_so() {
        let why = |run: &Value, name: &str| {
            assert_eq!(run[name], Value::Null, "{name}");
            run["unknown"][name].as_str().unwrap().to_owned()
        };
        // Taken up with steps in it, by a lead whose validator was never here
        let mut tour = Tour::new();
        tour.tell(12, told(record(vec![launch(10, "a", "supervisor"), launch(10, "v0", "validator")], vec![noted(11, "x", Step::PullRequest { head: "h".into(), pr: 3 })])));
        let run = tour.run(50);
        assert_eq!([why(&run, "lost"), why(&run, "waited")], [APART, APART]);
        assert!(why(&run, "refused").contains("after its first steps"));
        // Facts that got lost while it ran
        let mut tour = Tour::new();
        tour.tell(12, told(record(vec![launch(10, "a", "supervisor")], vec![])));
        tour.number += 3;
        tour.tell(20, Fact::Typed { member: "m1".into() });
        assert_eq!([why(&tour.run(50), "waited"), why(&tour.run(50), "refused")], [GAP, GAP]);
        // The clock was set back: no time, and not none
        let mut tour = Tour::new();
        tour.tell(12, told(record(vec![launch(100, "a", "supervisor")], vec![noted(90, "a", Step::Ready { head: None }), verdict(80, "v", 1, "reject", 0)])));
        assert!(["took", "firstVerdict", "readyToVerdict"].iter().all(|name| why(&tour.run(50), name).contains("clock")));
    }

    #[test]
    fn a_refused_check_is_counted_beside_the_record() {
        let mut tour = Tour::new();
        let now = record(vec![launch(10, "a", "supervisor")], vec![]);
        tour.tell(10, told(now.clone()));
        let refused = Step::CheckRefused { head: "h".into(), pr: 7, blockers: 2 };
        assert_eq!(tour.tell(20, Fact::Refused { run: "r1".into(), refused: noted(20, "a", refused.clone()) }), [refused]);
        assert_eq!((&tour.run(30)["refused"], tour.state.lacks(&now)), (&json!(1), false));
    }

    #[test]
    fn typing_and_memory_calls_are_events_of_a_member_that_is_here() {
        let tour = Tour::new();
        let call = Call { tool: "work_close".into(), item: "p/w-1".into(), class: "c".into() };
        let written = serde_json::to_value(What::Memory { member: "m1".into(), call: call.clone() }).unwrap();
        assert_eq!(written, json!({ "kind": "memory", "member": "m1", "tool": "work_close", "item": "p/w-1", "class": "c" }));
        for (told, kept) in [
            (Fact::Typed { member: "m1".into() }, What::Typed { member: "m1".into() }),
            (Fact::Memory { member: "m1".into(), call: call.clone() }, What::Memory { member: "m1".into(), call: call.clone() }),
            (Fact::Typed { member: "m9".into() }, What::Same { member: "m9".into() }),
        ] {
            let effects = Track.decide(&tour.state, &fact(2, 20, told), &teob::runtime::TurnContext::at(1)).unwrap();
            assert!(matches!(&effects[0], teob::runtime::Effect::Persist(events) if events.len() == 1 && events[0].what == kept), "{kept:?}");
        }
    }

    /// The state of the build before this one, as a snapshot of it has it.
    #[test]
    fn a_state_from_before_the_runs_is_read_and_takes_a_run_up() {
        let mut tour = Tour::new();
        let mut old = serde_json::to_value(&tour.state).unwrap();
        assert!(["runs", "gapped"].iter().all(|key| old.get(key).is_none()), "nothing is written of what is not there");
        old["members"]["m1"].as_object_mut().unwrap().remove("came");
        tour.state = serde_json::from_value(old).unwrap();
        tour.tell(12, told(record(vec![launch(10, "a", "supervisor")], vec![])));
        assert_eq!(tour.run(30)["waited"], 0, "nobody waited, and the whole run was counted");
    }
}
