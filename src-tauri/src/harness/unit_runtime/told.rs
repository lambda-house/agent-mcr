//! What the session tracker is shown of a unit run (D20, MCR-727): the run's
//! own record, whole, after each step. The record stays the truth and no step
//! waits for the tracker or fails with it. The tracker takes what it has not
//! yet, so a step that got lost comes with the next look.
use super::{Action, Book, Opened, Severity, Shared, Verdict, What, SERIAL};
use crate::harness::{lock, Harness, Store, ENDED};
use crate::runner::now_ms;
use crate::tracker::{Fact, Launch, Noted, Record, State, Step};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// How long a history that could not be read is left alone
const AGAIN: Duration = Duration::from_secs(60);

/// A run as its record was last read.
#[derive(Clone, Debug)]
pub(in crate::harness) struct Shown {
    record: Record,
    /// For Live only, never part of a tracker fact.
    pub(super) tile: Value,
    /// The track that was told this
    track: Option<String>,
    /// The last check its gate refused, until the record has something new
    refused: Option<Step>,
    /// A step failed, and may have left a part of it in the record
    stale: bool,
}

impl Book {
    /// `run` for the tracker: ids, commits, times and counts. A Local run's
    /// issue is the operator's own words, and a folder's head is no commit:
    /// neither goes with it.
    fn shown(&self, run: &str) -> Record {
        let (shared, pin) = (self.shared(run), self.records.iter().find(|e| e.run_id == run).and_then(|e| self.pins.get(&e.digest)));
        // Not known is taken as Local: its task's words stay out
        let local = self.local(run);
        let commit = |head: &String| (!shared).then(|| head.clone());
        let launches = self.records.iter().filter(|e| e.run_id == run && e.confirmed).map(|e| Launch {
            at: e.at,
            session: e.session.clone(),
            seat: e.member.clone(),
            head: e.head.as_ref().and_then(commit),
            replaces: e.replaces.clone(),
        });
        let mut round = 0;
        let facts = self.facts(run).filter_map(|f| {
            let step = match &f.what {
                What::Ready { head } => Step::Ready { head: commit(head) },
                What::Opened { head, pr } => Step::PullRequest { head: head.clone(), pr: *pr },
                What::Verdict { verdict, findings, .. } => {
                    round += 1;
                    let of = |severity| findings.iter().filter(|f| f.severity == severity).count() as u64;
                    let verdict = match verdict {
                        Verdict::Approve => "approve",
                        Verdict::RequestChanges => "request-changes",
                        Verdict::Reject => "reject",
                    };
                    Step::Verdict { round, verdict: verdict.into(), p1: of(Severity::P1), p2: of(Severity::P2), p3: of(Severity::P3) }
                }
                What::FollowUp { finding, issue } => Step::FollowUp { finding: finding.clone(), issue: issue.clone() },
                What::Checked { head, pr, .. } => Step::CheckAllowed { head: head.clone(), pr: *pr },
                What::Merged { head, pr, commit } => Step::Merged { head: head.clone(), pr: *pr, commit: commit.clone() },
                What::Criteria { version, lines, .. } => Step::CriteriaRecorded { version: u64::from(*version), count: lines.len() as u64 },
                What::BaseMoved { .. } | What::ItemChanged { .. } | What::ItemRead { .. } => return None,
            };
            Some(Noted { at: f.at, session: f.session.clone(), step })
        });
        Record {
            run: run.to_owned(),
            issue: self.records.iter().find(|e| e.run_id == run && !local).map(|e| e.issue.clone()),
            local,
            manifest: self.manifests.get(run).map(|kept| kept.digest().to_owned()),
            max: pin.and_then(|pin| self.rounds_of(pin)),
            facts: facts.collect(),
            launches: launches.collect(),
        }
    }

    /// The review rounds a run may use under this pin, as `unit_tool` limits them
    fn rounds_of(&self, pin: &Value) -> Option<u64> {
        let definition: Value = match pin.get("texts") {
            Some(texts) => serde_json::from_str(self.texts.get(&Shared::deserialize(texts).ok()?.definition)?).ok()?,
            None => pin["definition"].clone(),
        };
        Some(definition["spec"]["delivery"]["max_rounds"].as_u64()?.min(4))
    }
}

/// The step of a `check` the gate refused, from the call and its answer
pub(super) fn refused(args: &Value, out: &Value) -> Option<Step> {
    let blockers = out["blockers"].as_array().filter(|_| out["allowed"] == false)?.len() as u64;
    Some(Step::CheckRefused { head: args["head"].as_str()?.to_owned(), pr: args["pr"].as_u64()?, blockers })
}

impl Store {
    /// The runs whose record the tracker's track of their lead has not seen
    pub(in crate::harness) fn run_facts(&mut self) -> Vec<(String, Fact)> {
        let mut facts = Vec::new();
        if self.runs.is_empty() {
            return facts;
        }
        let leads: BTreeMap<String, String> = self.leads().into_iter().map(|(run, lead)| (run.to_owned(), lead.to_owned())).collect();
        let mut runs = std::mem::take(&mut self.runs);
        runs.retain(|run, shown| {
            let Some(lead) = leads.get(run) else { return false };
            let live = self.sessions.get(lead).is_some_and(|t| t.state != ENDED);
            // Its history has nothing of it, or not yet
            if shown.record.launches.is_empty() {
                return true;
            }
            if let Some(track) = self.track_of(lead).filter(|track| shown.track.as_ref().is_none_or(|told| live && told != track)) {
                facts.push((track.clone(), Fact::Run { record: Box::new(shown.record.clone()) }));
                shown.track = Some(track);
            }
            true
        });
        self.runs = runs;
        facts
    }

    /// The runs told to `track` that its `state` has not whole
    pub(in crate::harness) fn runs_lacking(&self, track: &str, state: &State) -> Vec<String> {
        let told = self.runs.iter().filter(|(_, shown)| shown.track.as_deref() == Some(track));
        told.filter(|(_, shown)| state.lacks(&shown.record)).map(|(run, _)| run.clone()).collect()
    }

    pub(in crate::harness) fn tell_run_again(&mut self, run: &str) {
        if let Some(shown) = self.runs.get_mut(run) {
            shown.track = None;
        }
    }

    /// The runs to read, by project: of a live lead, and not read in this
    /// service or since a step of theirs failed
    fn unread_runs(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut unread: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for t in self.sessions.values().filter(|t| t.state != ENDED && t.unit_member.as_deref() == Some("supervisor")) {
            let Some((run, project)) = t.unit_run.as_ref().zip(t.unit_project.as_ref()) else { continue };
            if self.runs.get(run).is_none_or(|shown| shown.stale) {
                unread.entry(project.clone()).or_default().insert(run.clone());
            }
        }
        unread
    }
}

impl Harness {
    /// Shows the tracker `run` as `book` has it, and the check its lead just
    /// had refused. The same refusal again is told once.
    pub(super) fn tell_run(&self, book: &Book, run: &str, refused: Option<(&str, Step)>) {
        let record = book.shown(run);
        let tile = book.tile(&record);
        let same = lock(&self.store).runs.get(run).is_some_and(|shown| {
            !shown.stale && shown.tile == tile && shown.record == record && refused.as_ref().is_none_or(|(_, step)| shown.refused.as_ref() == Some(step))
        });
        if same {
            return;
        }
        self.update(|s| {
            let shown = s.runs.entry(run.to_owned()).or_insert_with(|| Shown { tile: Value::Null, record: record.clone(), track: None, refused: None, stale: false });
            shown.tile = tile;
            shown.stale = false;
            if shown.record != record {
                (shown.record, shown.track, shown.refused) = (record, None, None);
            }
            if let Some((lead, step)) = refused.filter(|(_, step)| shown.refused.as_ref() != Some(step)) {
                shown.refused = Some(step.clone());
                let refused = Noted { at: now_ms(), session: lead.to_owned(), step };
                s.aside(lead, |_| Fact::Refused { run: run.to_owned(), refused });
            }
        });
    }

    /// The same for every run of `book` that has its lead in the list
    pub(super) fn tell_runs(&self, book: &Book) {
        let led: BTreeSet<String> = lock(&self.store).leads().into_keys().map(str::to_owned).collect();
        let runs: BTreeSet<&String> = book.records.iter().map(|e| &e.run_id).filter(|run| led.contains(*run)).collect();
        runs.into_iter().for_each(|run| self.tell_run(book, run, None));
    }

    /// A step that failed can have recorded a part: `read_runs` looks
    pub(in crate::harness) fn unit_step_failed(&self, me: &str) {
        let mut store = lock(&self.store);
        let run = store.sessions.get(me).and_then(|t| t.unit_run.clone());
        if let Some(shown) = run.and_then(|run| store.runs.get_mut(&run)) {
            shown.stale = true;
        }
    }

    /// Reads the runs the tracker was shown nothing of: after a start of the
    /// service, which can have stopped between a record and its fact. Called at
    /// tracker startup and on the units' timer. A launch leaves it for the next call.
    pub(in crate::harness) fn read_runs(&self, failed: &mut Option<Instant>) {
        if self.frozen || self.tracker.get().is_none() || failed.is_some_and(|at| at.elapsed() < AGAIN) {
            return;
        }
        let unread = lock(&self.store).unread_runs();
        if unread.is_empty() {
            return;
        }
        let Ok(_serial) = SERIAL.try_lock() else { return };
        *failed = None;
        for (project, runs) in unread {
            match self.unit_journal(&project).and_then(|journal| journal.open_for(Action::Status, None, "")) {
                Ok(Opened::Ready(book)) => runs.iter().for_each(|run| self.tell_run(&book, run, None)),
                _ => *failed = Some(Instant::now()),
            }
        }
    }
}

#[cfg(all(test, unix))]
pub(super) mod tests {
    use super::super::tests::{plan_for, verdict_of};
    use super::*;
    use crate::harness::tests::{recording_runner, stop_test_runner};
    use crate::harness::{items::Looked, Attention};
    use crate::tracker::Tracker;
    use crate::worktrees::tests::git;
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    /// A project with one started run, over the real unit code and a runner that starts nothing
    pub(in crate::harness::unit_runtime) struct Rig {
        pub(in crate::harness::unit_runtime) h: Harness,
        dir: PathBuf,
        repo: PathBuf,
        pub(in crate::harness::unit_runtime) request: Value,
        pub(in crate::harness::unit_runtime) run: String,
        pub(in crate::harness::unit_runtime) lead: String,
        server: std::thread::JoinHandle<()>,
        _temp: tempfile::TempDir,
        pub(in crate::harness::unit_runtime) memory: crate::memory::tests::Rig,
    }

    impl Rig {
        fn new(name: &str, local: bool, tracked: bool) -> Self {
            let rig = Self::started(name, (!local).then(|| super::super::tests::jira("MCR-1234")), tracked);
            plan_for(&rig.h, &rig.lead);
            rig
        }

        /// With no criteria recorded. No source: a Local run
        pub(in crate::harness::unit_runtime) fn started(name: &str, source: Option<Value>, tracked: bool) -> Self {
            Self::agreed(name, source, Value::Null, tracked)
        }

        /// With the scope and the criteria the operator approves with the start
        pub(in crate::harness::unit_runtime) fn agreed(name: &str, source: Option<Value>, plan: Value, tracked: bool) -> Self {
            Self::with_command(name, source, plan, tracked, None)
        }

        fn with_command(name: &str, source: Option<Value>, plan: Value, tracked: bool, command: Option<&str>) -> Self {
            let base = crate::ipc::test_socket_dir(name);
            std::fs::create_dir_all(&base).unwrap();
            let temp = tempfile::tempdir_in(base).unwrap();
            let dir = dunce::canonicalize(temp.path()).unwrap();
            let repo = dir.join("track/repo");
            let commit = crate::worktrees::tests::init(&repo);
            super::super::tests::fetched(&repo, &commit);
            crate::runner::set_consent(&dir, true).unwrap();
            std::fs::write(dir.join("features.json"), r#"{"preset":"alpha"}"#).unwrap();
            let (_, server) = recording_runner(&dir, Arc::new(Mutex::new(Vec::new())), Duration::ZERO, false);
            let mut h = Harness::open(&dir);
            h.launch_home = Some(dir.join("home"));
            let memory = crate::memory::tests::Rig::signed_in();
            h.memory = memory.memory.clone();
            if tracked {
                h.track(Tracker::open(&dir));
            }
            let mut request = json!({"action":"status","repository":repo,"base":"main","localBuild":"local","ciEnvironment":"test","revision":"shipped"});
            if source.is_none() {
                request["local"] = json!(true);
            }
            let mut rig = Rig { h, dir, repo, request, run: String::new(), lead: String::new(), server, _temp: temp, memory };
            super::super::tests::checked(&rig.operator("status"), &mut rig.request);
            match source {
                None => rig.request["task"] = json!("Correct the words of the operator"),
                Some(source) => {
                    if source["kind"] == "workItem" {
                        rig.says("The first text");
                        rig.request["readUnder"] = json!(rig.h.sign_in());
                    }
                    if let Some(command) = command {
                        rig.request["checkCommand"] = json!(command);
                    }
                    (rig.request["source"], rig.request["plan"]) = (source, plan);
                }
            }
            let started = rig.operator("start")["started"].clone();
            (rig.run, rig.lead) = (started["runId"].as_str().unwrap().into(), started["session"].as_str().unwrap().into());
            rig
        }

        /// What the body of the run's item is from now on
        pub(in crate::harness::unit_runtime) fn says(&self, body: &str) {
            let item = json!({"id":"w-3","title":"The item","kind":"task","status":"open","labels":[],"body":body});
            self.memory.answer("work_show", json!({"content":[],"structuredContent":{"item":item,"links":[],"comments":[],"waitingFor":[],"claim":null}}));
        }

        /// The run's own record, to change it as another build left it
        pub(in crate::harness::unit_runtime) fn rewrite(&self, change: impl FnOnce(&mut Book)) {
            let journal = self.h.unit_journal(&super::super::work_history(self.repo.to_str().unwrap())).unwrap();
            let Ok(Opened::Ready(mut book)) = journal.open_for(Action::Status, None, "") else { panic!("no history") };
            change(&mut book);
            journal.save(&book).unwrap();
        }

        pub(in crate::harness::unit_runtime) fn operator(&mut self, action: &str) -> Value {
            self.request["action"] = json!(action);
            let mut request = super::super::tests::confirmed(&self.h, &self.request);
            if action == "status" {
                // Unit runs names no source: that is the start form's check
                request.as_object_mut().unwrap().retain(|key, _| !["source", "readUnder", "plan", "checkCommand"].contains(&key.as_str()));
            }
            self.h.control(&json!({"op":"unit_runtime","request":request})).unwrap()
        }

        pub(in crate::harness::unit_runtime) fn unit(&self, who: &str, args: Value) -> Result<Value, String> {
            self.h.agent_tool(who, "unit", &args)
        }

        pub(in crate::harness::unit_runtime) fn engineer(&self) -> String {
            self.unit(&self.lead, json!({"action":"engineer"})).unwrap()["started"].as_str().unwrap().into()
        }

        pub(in crate::harness::unit_runtime) fn review(&self, head: &str) -> String {
            self.unit(&self.lead, json!({"action":"review","head":head,"pr":7})).unwrap()["validator"].as_str().unwrap().into()
        }

        pub(in crate::harness::unit_runtime) fn commit(&self) -> String {
            git(&self.repo, &["commit", "--allow-empty", "-qm", "work"]);
            git(&self.repo, &["rev-parse", "HEAD"])
        }

        fn hang_up(&self, who: &str) {
            self.h.runner(json!({"op":"signal","id":who,"signal":"HUP"})).unwrap();
            self.h.update(|s| s.sessions.get_mut(who).unwrap().state = ENDED.into());
        }

        /// The timer's look, as often as it takes: a launch of another test holds it off
        fn look(&self) {
            let end = Instant::now() + Duration::from_secs(60);
            while !lock(&self.h.store).unread_runs().is_empty() {
                assert!(Instant::now() < end, "the runs were not read");
                let mut failed = None;
                self.h.read_runs(&mut failed);
                assert!(failed.is_none());
                std::thread::yield_now();
            }
        }

        /// What the lead reads of its own track
        fn read(&self) -> Value {
            assert!(self.h.tracker.get().unwrap().emptied());
            self.h.agent_tool(&self.lead, "track_read", &json!({"limit":200})).unwrap()
        }

        /// The one run of the track, in numbers
        fn numbers(&self) -> Value {
            let runs = self.read()["stats"]["runs"].clone();
            assert_eq!(runs.as_array().unwrap().len(), 1, "{runs}");
            runs[0].clone()
        }

        /// The steps of the run in the journal, in order
        fn steps(&self) -> Vec<String> {
            let read = self.read();
            let steps = read["events"].as_array().unwrap().iter().filter(|e| e["what"]["kind"] == "run").map(|e| e["what"]["step"].as_str().unwrap().to_owned());
            steps.collect()
        }

        pub(in crate::harness::unit_runtime) fn stop(self) {
            stop_test_runner(&self.dir, self.server);
        }
    }

    /// The clock went on: a time measured from here is not 0
    fn tick() {
        let now = now_ms();
        while now_ms() == now {
            std::thread::yield_now();
        }
    }

    #[test]
    fn only_a_validator_pass_on_the_review_head_and_current_base_allows_the_merge() {
        let command = "make  test && ./tests/run.sh";
        let rig = Rig::with_command("command", Some(json!({"kind":"jira","key":"MCR-1"})), Value::Null, false, Some(command));
        let lead = &rig.lead;
        plan_for(&rig.h, lead);
        let engineer = rig.engineer();
        let previous = git(&rig.repo, &["rev-parse", "refs/remotes/origin/main"]);
        let base = rig.commit();
        let head = rig.commit();
        rig.unit(&engineer, json!({"action":"ready","head":head,"commandPassed":true})).unwrap();
        let first = rig.review(&head);
        let check = |base: &str| rig.unit(lead, json!({"action":"check","head":head,"pr":7,"ci":"none","baseCommit":base})).unwrap();
        assert_eq!(check(&previous)["allowed"], false);
        // Both members now see the new remote commit, but origin/main still names its predecessor.
        let pass = |head: &str, base: &str, passed| verdict_of("approve", json!({"commandPassed":passed,"head":head,"baseCommit":base}));
        assert!(rig.unit(&engineer, pass(&head, &base, true)).is_err());
        assert!(rig.unit(&first, verdict_of("approve", json!({}))).is_err());
        assert!(rig.unit(&first, pass(&base, &base, true)).is_err());
        assert!(rig.unit(&first, pass(&head, &base, false)).is_err());
        let approved = rig.unit(&first, pass(&head, &base, true)).unwrap();
        assert_eq!(approved["checkCommand"], command);
        assert_eq!(approved["rounds"][0]["command"], json!({"passed":true,"base":base}));
        let retry = || rig.unit(lead, json!({"action":"check","head":head,"pr":7,"ci":"none","baseCommit":base})).unwrap_err();
        let fetch = "Fetch the remote base and call check with its current baseCommit.";
        assert_eq!(retry(), fetch);
        git(&rig.repo, &["update-ref", "-d", "refs/remotes/origin/main"]);
        assert_eq!(retry(), fetch);
        super::super::tests::fetched(&rig.repo, &base);
        let allowed = check(&base);
        assert_eq!(allowed["allowed"], true);
        assert_eq!(allowed["mergeCheck"], "Check command");
        assert_eq!(rig.unit(lead, json!({"action":"check","head":head,"pr":7,"ci":"passed","baseCommit":base})).unwrap()["mergeCheck"], "CI and check command");
        let next = rig.commit();
        super::super::tests::fetched(&rig.repo, &next);
        let phase = || lock(&rig.h.store).runs[&rig.run].tile["phase"].clone();
        assert_eq!(phase(), "checks passed");
        let stale = check(&next);
        assert_eq!(phase(), "new review needed");
        assert_eq!(stale["allowed"], false);
        assert_eq!(stale["baseMoved"], true);
        assert!(stale["blockers"].to_string().contains("Call review again"));
        assert!(stale["checked"].is_null());
        let second = rig.review(&head);
        assert_ne!(first, second);
        rig.unit(&second, pass(&head, &next, true)).unwrap();
        assert_eq!(phase(), "waiting for checks");
        assert_eq!(check(&next)["allowed"], true);
        for round in 2..=4 {
            let moved = rig.commit();
            super::super::tests::fetched(&rig.repo, &moved);
            let blocked = check(&moved);
            assert_eq!(blocked["allowed"], false);
            if round == 4 {
                assert_eq!(phase(), "round limit reached");
                let why = blocked["blockers"].to_string();
                assert!(why.contains("end this run's sessions") && why.contains("start a further attempt"), "{why}");
                let refused = rig.unit(lead, json!({"action":"review","head":head,"pr":7})).unwrap_err();
                assert!(refused.contains("start a further attempt"), "{refused}");
            } else {
                rig.unit(&rig.review(&head), pass(&head, &moved, true)).unwrap();
            }
        }
        rig.stop();
    }

    /// MCR-727: how long, where it waited, how many rounds, and what it ended with
    #[test]
    fn a_runs_track_answers_from_its_start_to_its_recorded_merge() {
        let rig = Rig::new("runtold", false, true);
        let lead = rig.lead.clone();
        let engineer = rig.engineer();
        let first = rig.commit();
        rig.unit(&engineer, json!({"action":"ready","head":first})).unwrap();
        let check = |head: &str| rig.unit(&lead, json!({"action":"check","head":head,"pr":7,"ci":"none"})).unwrap()["allowed"].clone();
        // The gate refuses twice the same, which is one event
        assert_eq!([check(&first), check(&first)], [false, false]);
        // The first validator leaves no verdict, and its successor asks for changes
        let gone = rig.review(&first);
        rig.hang_up(&gone);
        let strict = rig.review(&first);
        let running = rig.numbers();
        assert_eq!((&running["outcome"], &running["ended"], &running["rounds"], &running["round"], &running["lost"]), (&Value::Null, &Value::Null, &json!(0), &json!(1), &json!(1)));
        assert_eq!((&running["firstVerdict"], &running["unknown"]["firstVerdict"]), (&Value::Null, &json!("No verdict yet")));
        tick();
        let title = "Words of the validator";
        let found = json!([{"severity":"P1","title":title,"where":"src/a.rs:1"},{"severity":"P3","title":title,"where":"src/b.rs:2"}]);
        rig.unit(&strict, verdict_of("request-changes", json!({"findings":found}))).unwrap();
        // The lead waits for the operator at a prompt, and the engineer with a question
        rig.h.update(|s| s.sessions.get_mut(&lead).unwrap().attention = Some(Attention { kind: "permission".into(), text: "a command line".into(), since: now_ms(), ..Attention::default() }));
        tick();
        rig.h.update(|s| s.sessions.get_mut(&lead).unwrap().attention = None);
        rig.h.agent_tool(&engineer, "report", &json!({"kind":"needs_human","text":"Which one?"})).unwrap();
        tick();
        rig.h.agent_tool(&engineer, "report", &json!({"kind":"status","text":"On it"})).unwrap();
        let second = rig.commit();
        rig.unit(&engineer, json!({"action":"ready","head":second})).unwrap();
        let last = rig.review(&second);
        rig.unit(&last, verdict_of("approve", json!({"resolved":["1.1"]}))).unwrap();
        rig.unit(&lead, json!({"action":"followup","finding":"1.2","issue":"jira:MCR-1235"})).unwrap();
        assert_eq!([check(&second), check(&second)], [true, true]);
        tick();
        rig.unit(&lead, json!({"action":"merged","commit":"e".repeat(40)})).unwrap();

        let run = rig.numbers();
        assert_eq!((&run["run"], &run["issue"], &run["pr"], &run["outcome"]), (&json!(rig.run), &json!("jira:MCR-1234"), &json!(7), &json!("merged")));
        assert_eq!((&run["rounds"], &run["maxRounds"], &run["lost"], &run["refused"]), (&json!(2), &json!(4), &json!(1), &json!(1)));
        assert_eq!(run["findings"], json!({"P1":1,"P2":0,"P3":1}));
        assert_eq!(run["unknown"], json!({}));
        let ms = |of: &Value| of.as_u64().unwrap();
        assert_eq!(ms(&run["took"]), ms(&run["ended"]) - ms(&run["started"]));
        assert!(ms(&run["firstVerdict"]) > 0 && ms(&run["firstVerdict"]) < ms(&run["took"]), "{run}");
        assert!(ms(&run["verdictToMerge"]) > 0, "{run}");
        // Where it waited for the operator, and how long
        let waits: BTreeMap<_, _> = run["waits"].as_array().unwrap().iter().map(|w| (w["member"].as_str().unwrap().to_owned(), (ms(&w["ms"]), ms(&w["stops"])))).collect();
        assert_eq!(waits.keys().collect::<BTreeSet<_>>(), BTreeSet::from([&lead, &engineer]));
        assert!(waits.values().all(|(ms, stops)| *ms > 0 && *stops == 1), "{waits:?}");
        assert_eq!(ms(&run["waited"]), waits.values().map(|w| w.0).sum::<u64>());

        let told = ["started", "manifestApproved", "launched", "criteriaRecorded", "launched", "ready", "checkRefused", "pullRequest", "launched", "roundStarted", "memberEnded", "launched", "verdict", "ready", "pullRequest",
            "launched", "roundStarted", "verdict", "followUp", "checkAllowed", "merged", "ended"];
        assert_eq!(rig.steps(), told);
        // Ids and counts only
        let journal = rig.read()["events"].to_string();
        for text in [title, "src/a.rs", "a command line"] {
            assert!(!journal.contains(text), "{text}");
        }
        rig.stop();
    }

    /// The words of the operator name a Local run in its own record only, and it ends without a merge
    #[test]
    fn a_local_run_is_told_without_its_task_and_ends_approved() {
        let rig = Rig::new("runlocal", true, true);
        let engineer = rig.engineer();
        let head = rig.commit();
        rig.unit(&engineer, json!({"action":"ready","head":head})).unwrap();
        let validator = rig.unit(&rig.lead, json!({"action":"review","head":head})).unwrap()["validator"].as_str().unwrap().to_owned();
        rig.unit(&validator, verdict_of("approve", json!({}))).unwrap();
        let run = rig.numbers();
        assert_eq!((&run["local"], &run["issue"], &run["outcome"], &run["rounds"]), (&json!(true), &Value::Null, &Value::Null, &json!(1)));
        assert_eq!(run["unknown"]["verdictToMerge"], "A Local run has no merge");
        [&validator, &engineer, &rig.lead].into_iter().for_each(|who| rig.hang_up(who));
        let track = lock(&rig.h.store).track_of(&rig.lead).unwrap();
        assert!(rig.h.tracker.get().unwrap().emptied());
        assert_eq!(rig.h.track_stats(&json!({"track":track})).unwrap()["runs"][0]["outcome"], "approved");
        let journal = rig.h.track_history(&json!({"track":track})).unwrap().to_string();
        assert!(!journal.contains("words of the operator"), "{journal}");
        // Nor do they go when the pin that says it is Local is gone
        let project = lock(&rig.h.store).sessions[&rig.lead].unit_project.clone().unwrap();
        let Ok(Opened::Ready(mut book)) = rig.h.unit_journal(&project).unwrap().open_for(Action::Status, None, "") else { panic!("no history") };
        book.pins.clear();
        let shown = book.shown(&rig.run);
        assert_eq!((shown.issue, shown.launches.is_empty()), (None, false));
        rig.stop();
    }

    /// No journal, no file for it, or no answer: the step is as it is without one
    #[test]
    fn a_step_goes_on_when_the_tracker_records_nothing() {
        for (name, broken) in [("runnotrack", false), ("runbroken", true)] {
            let rig = Rig::new(name, false, false);
            if broken {
                rig.h.track(Tracker::open(Path::new("/dev/null")));
                assert!(rig.h.tracker.get().unwrap().down());
            }
            let engineer = rig.engineer();
            let head = rig.commit();
            assert_eq!(rig.unit(&engineer, json!({"action":"ready","head":head})).unwrap()["recorded"], true);
            let validator = rig.review(&head);
            assert_eq!(rig.unit(&validator, verdict_of("approve", json!({}))).unwrap()["round"], 1);
            assert_eq!(rig.unit(&rig.lead, json!({"action":"check","head":head,"pr":7,"ci":"none"})).unwrap()["allowed"], true);
            assert_eq!(rig.unit(&rig.lead, json!({"action":"merged","commit":"e".repeat(40)})).unwrap()["merged"], "e".repeat(40));
            rig.stop();
        }
    }

    /// The service stopped between a record and its fact, or the fact got lost on the way
    #[test]
    fn what_the_journal_lacks_of_a_run_comes_later_and_once() {
        // Nothing of the first steps was tracked
        let rig = Rig::new("runlater", false, false);
        let engineer = rig.engineer();
        rig.unit(&engineer, json!({"action":"ready","head":rig.commit()})).unwrap();
        rig.h.update(|s| s.runs.clear());
        rig.h.track(Tracker::open(&rig.dir));
        assert_eq!(rig.steps(), [""; 0]);
        let mut rows = [json!({"id":rig.lead,"meta":{"unitRun":rig.run}}), json!({"id":engineer,"meta":{"unitRun":rig.run}})];
        lock(&rig.h.store).mark_unit_runs(&mut rows);
        assert!(rows.iter().all(|row| row["unit"]["phase"] == "Run details unavailable"));
        rig.look();
        lock(&rig.h.store).mark_unit_runs(&mut rows);
        assert!(rows.iter().all(|row| row["unit"]["phase"] == "building"));
        let told = ["started", "manifestApproved", "launched", "criteriaRecorded", "launched", "ready"];
        assert_eq!(rig.steps(), told);
        // As a new start of the service reads it again
        rig.h.update(|s| s.runs.clear());
        rig.look();
        assert_eq!(rig.steps(), told);
        // A check before the journal took the run up is not known, and is not given as none
        assert_eq!(rig.numbers()["refused"], Value::Null);

        // A step failed after it recorded the pull request: the timer's look finds it
        assert!(rig.unit(&rig.lead, json!({"action":"review","head":rig.commit(),"pr":7})).is_err());
        let journal = rig.h.unit_journal(&super::super::work_history(rig.repo.to_str().unwrap())).unwrap();
        let Ok(Opened::Ready(mut book)) = journal.open_for(Action::Status, None, "") else { panic!("no history") };
        book.note(&rig.run, &rig.lead, What::Opened { head: rig.commit(), pr: 7 });
        journal.save(&book).unwrap();
        rig.look();
        assert_eq!(rig.steps().last().unwrap(), "pullRequest");

        // Told, as the store believes, and never recorded: the next look at the track finds it
        book.note(&rig.run, &rig.lead, What::Merged { head: "a".repeat(40), pr: 7, commit: "e".repeat(40) });
        lock(&rig.h.store).runs.get_mut(&rig.run).unwrap().record = book.shown(&rig.run);
        assert_eq!(rig.steps().last().unwrap(), "pullRequest");
        let track = lock(&rig.h.store).track_of(&rig.lead).unwrap();
        let state = rig.h.tracker.get().unwrap().state(&track);
        rig.h.check_items(&mut Looked { states: BTreeMap::from([(track, state)]), again: None });
        assert_eq!(rig.steps()[7..], ["merged", "ended"]);
        rig.stop();
    }

    #[test]
    fn a_replaced_leads_open_task_still_counts_for_ready_and_review() {
        let mut rig = Rig::new("heirtask", false, false);
        let engineer = rig.engineer();
        let head = rig.commit();
        let old = rig.lead.clone();
        rig.hang_up(&old);
        (rig.request["target"], rig.request["runId"]) = (json!(old), json!(rig.run));
        rig.lead = rig.operator("replaceLead")["started"]["session"].as_str().unwrap().into();
        assert_ne!(rig.lead, old);
        rig.h.update(|s| {
            s.tasks.insert("queued".into(), crate::harness::Task {
                id: "queued".into(), session: engineer.clone(), by: old, state: "queued".into(), ..Default::default()
            });
        });
        let ready = json!({"action":"ready","head":head,"allowOpenTask":true});
        assert!(rig.unit(&engineer, ready.clone()).unwrap_err().contains("waiting for delivery"));
        rig.h.update(|s| s.tasks.get_mut("queued").unwrap().state = "working".into());
        assert_eq!(rig.unit(&engineer, ready).unwrap()["recorded"], true);
        let mut review = json!({"action":"review","head":head,"pr":7});
        assert!(rig.unit(&rig.lead, review.clone()).unwrap_err().contains("allowOpenTask"));
        review["allowOpenTask"] = json!(true);
        assert!(rig.unit(&rig.lead, review).unwrap()["validator"].is_string());
        rig.stop();
    }

    /// MCR-667: a new lead under a changed charter ends the members of the earlier one, and a validator is closed in
    /// Live before the timer looked: each is one step
    #[test]
    fn a_replaced_lead_the_members_it_ends_and_a_validator_closed_in_live_are_told_once() {
        let mut rig = Rig::new("runheir", false, true);
        let old = rig.lead.clone();
        let engineer = rig.engineer();
        let head = rig.commit();
        rig.unit(&engineer, json!({"action":"ready","head":head})).unwrap();
        let checker = rig.review(&head);
        let first = lock(&rig.h.store).track_of(&old).unwrap();
        rig.hang_up(&old);
        let charter = crate::units::definition::FEATURE_DELIVERY.replace("role: evaluator-claude", "role: backlog");
        rig.request["revision"] = json!(crate::units::save(&rig.dir, charter, "shipped").unwrap());
        rig.request.as_object_mut().unwrap().remove("digest");
        super::super::tests::checked(&rig.operator("status"), &mut rig.request);
        (rig.request["target"], rig.request["runId"]) = (json!(old), json!(rig.run));
        rig.lead = rig.operator("replaceLead")["started"]["session"].as_str().unwrap().into();
        rig.h.runner_sessions().unwrap();
        // The new lead's track has the run whole, the change of lead in it, and each member's end once
        let ends = |events: &Value| {
            let ends = events.as_array().unwrap().iter().map(|e| &e["what"]).filter(|w| w["step"] == "memberEnded");
            ends.map(|w| (w["member"].as_str().unwrap().to_owned(), w["lost"] == true)).collect::<Vec<_>>()
        };
        let told = ["started", "manifestApproved", "launched", "criteriaRecorded", "launched", "ready", "pullRequest", "launched", "roundStarted", "launched", "memberEnded", "memberEnded"];
        assert_eq!(rig.steps(), told);
        let events = rig.read()["events"].clone();
        let replaced: Vec<_> = events.as_array().unwrap().iter().map(|e| &e["what"]).filter(|w| w["replaces"].is_string()).collect();
        assert_eq!(replaced.len(), 1);
        assert_eq!((&replaced[0]["replaces"], &replaced[0]["session"]), (&json!(old), &json!(rig.lead)));
        assert_eq!(ends(&events).into_iter().collect::<BTreeSet<_>>(), BTreeSet::from([(engineer.clone(), false), (checker, true)]));
        let run = rig.numbers();
        assert_eq!((&run["outcome"], &run["lost"], &run["rounds"], &run["pr"]), (&Value::Null, &json!(1), &json!(0), &json!(7)));
        // The old lead's track says that it ended, and that the run went on elsewhere
        let before = rig.h.track_history(&json!({"track":first})).unwrap()["events"].clone();
        assert_eq!(ends(&before), [(old, false)]);
        let last = before.as_array().unwrap().iter().map(|e| &e["what"]).rfind(|w| w["kind"] == "run").unwrap();
        assert_eq!((&last["step"], &last["outcome"]), (&json!("ended"), &json!("elsewhere")));
        // Whether its validator was lost, that track cannot know
        assert_eq!(rig.h.track_stats(&json!({"track":first})).unwrap()["runs"][0]["lost"], Value::Null);

        let closed = rig.review(&head);
        rig.h.runner(json!({"op":"signal","id":closed,"signal":"HUP"})).unwrap();
        rig.h.control(&json!({"op":"forget_ended","id":closed,"close":true})).unwrap();
        rig.look();
        assert_eq!(rig.steps(), [&told[..], &["launched", "memberEnded"]].concat());
        assert_eq!(ends(&rig.read()["events"]).last().unwrap(), &(closed, true));
        assert_eq!(rig.numbers()["lost"], 2);
        rig.stop();
    }

    #[test]
    fn a_refused_check_is_a_step_and_an_allowed_one_is_not() {
        let args = json!({"head":"a","pr":7});
        assert_eq!(refused(&args, &json!({"allowed":false,"blockers":["one","two"]})), Some(Step::CheckRefused { head: "a".into(), pr: 7, blockers: 2 }));
        assert_eq!(refused(&args, &json!({"allowed":true})), None);
        assert_eq!(refused(&args, &json!({"recorded":true})), None);
    }
}
