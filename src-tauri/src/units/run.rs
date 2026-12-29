//! One Feature Delivery run (MCR-579), from the scope to the evaluation, as the
//! list of what was recorded. Pure and simulated: nothing here starts a
//! session, asks git or CI, or writes a file, and nothing in the app calls it.
//!
//! It has no rules of its own for a push, a pull request, a round, a merge or
//! the end: `delivery` decides each of them. A record the gate refuses changes
//! nothing. A `Phase` only names what the run waits for and stops no record, so
//! a new head can lead out of an escalation when the gate lets it.
//!
//! Records are only ever added. The gate sees the latest evidence, so a
//! correction replaces the failed merge there, but its records stay. What would
//! displace evidence it has nothing to do with is refused: after a merge, a
//! check or a follow-up of its head, and a deployment or a test that is not of
//! that merge, in the first environment, by its validator.
//! The same records give the same run again, which is how one is resumed.
//!
//! Beside what `delivery` leaves to its caller, the caller must establish:
//! - that a record tells what happened. One that was refused may have happened
//!   all the same, as a merge made by hand, and the run does not show it;
//! - that the records of a resumed run are all there: a gap is refused, but
//!   missing ones at the end only give an earlier state;
//! - that whoever cancels a run may do so, and that the evaluator is none of
//!   the sessions it evaluates.
//!
//! The only answer to an escalation modelled here is to cancel. A person who
//! allows more rounds or another validator has no record yet.

use super::delivery::{
    Assignment, Blocker, CiRun, Commit, Completion, Delegation, Delivery, DeliveryTest, Deployment,
    Escalation, Failure, Finding, Gate, LocalCheck, Merge, Outcome, PullRequest, Round, Session,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunId(pub String);

/// `number` counts from 1 in each run, so one that is lost, sent twice or meant
/// for another run is noticed.
#[derive(Clone, Debug)]
pub struct Record {
    pub run: RunId,
    pub number: usize,
    pub event: Event,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// Holds for the whole run: the rounds are counted against one limit
    Scoped {
        assignment: Assignment,
        delegation: Delegation,
    },
    Evidence(Evidence),
    Cancelled {
        reason: String,
    },
    Evaluated {
        by: Session,
        report: String,
    },
}

#[derive(Clone, Debug)]
pub enum Evidence {
    Checked(LocalCheck),
    Pushed {
        by: Session,
        repository: String,
        branch: String,
        commit: Commit,
    },
    PullRequestOpened {
        by: Session,
        pull_request: PullRequest,
    },
    /// On the pull request's present head
    RoundStarted {
        validator: Session,
    },
    /// The round under way as it stands now. One whose validator is gone is
    /// reported as failed, in that validator's name.
    RoundReported(Round),
    Ci(CiRun),
    FollowUpFiled {
        finding: String,
        issue: String,
    },
    Merged(Merge),
    Deployed(Deployment),
    Tested(DeliveryTest),
    ValidatorLost(Session),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Completed,
    Cancelled,
}

/// What the run waits for
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Scope,
    /// A first head, rework, or the correction of a merge that failed
    Engineering,
    Review,
    /// Reviewed: the merge, or what it still needs
    Merge,
    DeployedValidation,
    /// A person
    Escalated(Escalation),
    /// The delivery is over, and the evaluation is all that may follow
    Evaluation(End),
    Closed(End),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    OtherRun,
    OutOfOrder {
        expected: usize,
    },
    NotScoped,
    AlreadyScoped,
    /// The gate's answer, never `Allowed`
    Gate(Gate),
    /// The pull request's head is not what was pushed last
    NotPushed,
    /// Not the round under way, or it takes back what that round reported
    RoundMismatch,
    /// It would change what a merge was allowed on, or is new work while that
    /// merge has not failed
    MergeStands,
    /// A correction needs a commit that was not reviewed or merged before
    NotNewHead,
    Ended,
    NotEnded,
    BlankEvaluator,
    BlankReport,
    BlankReason,
}

/// The evidence the gate judges by
#[derive(Clone, Debug)]
struct Progress {
    delivery: Delivery,
    /// What the assigned branch holds
    pushed: Option<Commit>,
    /// The heads and merges before the latest correction, which may not use them
    spent: Vec<Commit>,
}

#[derive(Clone, Debug)]
pub struct Run {
    id: RunId,
    records: Vec<Record>,
    progress: Option<Progress>,
}

impl Run {
    pub fn new(id: RunId) -> Self {
        Self { id, records: Vec::new(), progress: None }
    }

    /// The run these records were made in. Each is judged again.
    pub fn resume(id: RunId, records: Vec<Record>) -> Result<Self, Refused> {
        let mut run = Self::new(id);
        records.into_iter().try_for_each(|record| run.record(record))?;
        Ok(run)
    }

    /// Adds `record`, or refuses it and changes nothing
    pub fn record(&mut self, record: Record) -> Result<(), Refused> {
        if record.run != self.id {
            return Err(Refused::OtherRun);
        }
        let expected = self.records.len() + 1;
        if record.number != expected {
            return Err(Refused::OutOfOrder { expected });
        }
        match (&record.event, self.phase()) {
            (Event::Evaluated { by, report }, Phase::Evaluation(_)) => {
                if by.0.trim().is_empty() {
                    return Err(Refused::BlankEvaluator);
                }
                if report.trim().is_empty() {
                    return Err(Refused::BlankReport);
                }
            }
            (_, Phase::Evaluation(_) | Phase::Closed(_)) => return Err(Refused::Ended),
            (Event::Evaluated { .. }, _) => return Err(Refused::NotEnded),
            (Event::Cancelled { reason }, _) => {
                if reason.trim().is_empty() {
                    return Err(Refused::BlankReason);
                }
            }
            (Event::Scoped { assignment, delegation }, Phase::Scope) => {
                self.progress = Some(Progress::new(assignment.clone(), delegation.clone())?);
            }
            (Event::Scoped { .. }, _) => return Err(Refused::AlreadyScoped),
            (Event::Evidence(evidence), _) => {
                let progress = self.progress.clone().ok_or(Refused::NotScoped)?;
                self.progress = Some(progress.with(evidence.clone())?);
            }
        }
        self.records.push(record);
        Ok(())
    }

    /// Everything recorded, the oldest first
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// The latest evidence, to ask the gate before an action. None before the
    /// scope is set.
    pub fn delivery(&self) -> Option<&Delivery> {
        self.progress.as_ref().map(|progress| &progress.delivery)
    }

    pub fn phase(&self) -> Phase {
        let recorded = |is: fn(&Event) -> bool| self.records.iter().any(|r| is(&r.event));
        let phase = if recorded(|event| matches!(event, Event::Cancelled { .. })) {
            Phase::Evaluation(End::Cancelled)
        } else {
            self.progress.as_ref().map_or(Phase::Scope, Progress::phase)
        };
        match phase {
            Phase::Evaluation(end) if recorded(|e| matches!(e, Event::Evaluated { .. })) => {
                Phase::Closed(end)
            }
            phase => phase,
        }
    }
}

fn allowed(gate: Gate) -> Result<(), Refused> {
    match gate {
        Gate::Allowed => Ok(()),
        refused => Err(Refused::Gate(refused)),
    }
}

/// Refuses evidence for what the gate holds against it, and not for what the
/// delivery still waits for
fn fits(found: Vec<Blocker>, unfit: fn(&Blocker) -> bool) -> Result<(), Refused> {
    allowed(found.into_iter().filter(unfit).collect::<Vec<_>>().into())
}

impl Progress {
    fn new(assignment: Assignment, delegation: Delegation) -> Result<Self, Refused> {
        let delivery = Delivery {
            assignment,
            delegation: Some(delegation),
            local_check: None,
            pull_request: None,
            rounds: Vec::new(),
            follow_ups: BTreeMap::new(),
            ci: Vec::new(),
            merge: None,
            deployment: None,
            delivery_test: None,
            lost_validators: Vec::new(),
        };
        match delivery.completion() {
            // More than the merge is missing: the assignment itself is refused
            Completion::Open(found) if found != [Blocker::NotMerged] => {
                Err(Refused::Gate(Gate::Blocked(found)))
            }
            _ => Ok(Self { delivery, pushed: None, spent: Vec::new() }),
        }
    }

    fn with(mut self, evidence: Evidence) -> Result<Self, Refused> {
        match evidence {
            Evidence::Checked(check) => {
                self.begin_work(&check.commit)?;
                let commit = check.commit.clone();
                self.delivery.local_check = Some(check);
                let Assignment { engineer, repository, branch, .. } = &self.delivery.assignment;
                let push = self.delivery.may_push(engineer, repository, branch, &commit);
                if let Gate::Blocked(found) = push {
                    fits(found, |blocker| *blocker == Blocker::LocalCheckByOther)?;
                }
            }
            Evidence::Pushed { by, repository, branch, commit } => {
                self.begin_work(&commit)?;
                allowed(self.delivery.may_push(&by, &repository, &branch, &commit))?;
                if let Some(pr) = self.delivery.pull_request.as_mut().filter(|pr| pr.open) {
                    pr.head = commit.clone();
                }
                self.pushed = Some(commit);
            }
            Evidence::PullRequestOpened { by, pull_request } => {
                self.begin_work(&pull_request.head)?;
                allowed(self.delivery.may_open_pull_request(&by, &pull_request))?;
                if self.pushed.as_ref() != Some(&pull_request.head) {
                    return Err(Refused::NotPushed);
                }
                self.delivery.pull_request = Some(pull_request);
            }
            Evidence::RoundStarted { validator } => {
                allowed(self.delivery.may_start_round(&validator))?;
                let pr = self.delivery.pull_request.as_ref();
                let head = pr.map(|pr| pr.head.clone()).ok_or(Refused::NotPushed)?;
                self.delivery.rounds.push(Round {
                    number: self.delivery.rounds.len() + 1,
                    session: validator,
                    commit: head,
                    review: Outcome::Pending,
                    validation: Outcome::Pending,
                    findings: BTreeMap::new(),
                });
            }
            Evidence::RoundReported(report) => {
                let round = self.delivery.rounds.last_mut();
                let round = round.filter(|round| continues(round, &report));
                *round.ok_or(Refused::RoundMismatch)? = report;
            }
            Evidence::Ci(_) | Evidence::FollowUpFiled { .. } if self.delivery.merge.is_some() => {
                return Err(Refused::MergeStands);
            }
            Evidence::Ci(run) => self.delivery.ci.push(run),
            Evidence::FollowUpFiled { finding, issue } => {
                self.delivery.follow_ups.insert(finding, issue);
            }
            Evidence::Merged(merge) => {
                allowed(self.delivery.may_merge(&merge.by))?;
                // The gate judged the pull request's head, and no other. With the
                // commit of a failed merge its old deployment would count again.
                let fresh = !self.spent.contains(&merge.commit);
                let judged = self.delivery.pull_request.as_mut();
                let Some(pr) = judged.filter(|pr| fresh && pr.head == merge.head) else {
                    return Err(Refused::Gate(Gate::Blocked(vec![Blocker::MergeNotAccepted])));
                };
                pr.open = false;
                self.delivery.merge = Some(merge);
            }
            Evidence::Deployed(deployment) => {
                self.delivery.deployment = Some(deployment);
                if let Completion::Open(found) = self.completion_if_none_lost() {
                    fits(found, |blocker| {
                        matches!(blocker, Blocker::NotMerged | Blocker::DeploymentMismatch)
                    })?;
                }
            }
            Evidence::Tested(test) => {
                self.delivery.delivery_test = Some(test);
                match self.completion_if_none_lost() {
                    Completion::Open(found) => fits(found, |blocker| {
                        matches!(
                            blocker,
                            Blocker::NotMerged
                                | Blocker::NotDeployed
                                | Blocker::DeploymentMismatch
                                | Blocker::DeploymentPending
                                | Blocker::TestByOther
                                | Blocker::TestMismatch
                        )
                    })?,
                    // The gate did not look at the test: there was nothing to test
                    Completion::CorrectivePullRequest(Failure::Deployment) => {
                        return Err(Refused::Gate(Gate::Blocked(vec![Blocker::NotDeployed])));
                    }
                    _ => {}
                }
            }
            Evidence::ValidatorLost(session) => self.delivery.lost_validators.push(session),
        }
        Ok(self)
    }

    /// The engineer works on `head`. After a merge that is a correction, and the
    /// merge it corrects is no longer the one to judge. Its deployment and test
    /// name its commit, so they count for no other.
    fn begin_work(&mut self, head: &Commit) -> Result<(), Refused> {
        if let Some(merge) = &self.delivery.merge {
            if !matches!(self.delivery.completion(), Completion::CorrectivePullRequest(_)) {
                return Err(Refused::MergeStands);
            }
            self.spent.push(merge.commit.clone());
            self.spent.extend(self.delivery.rounds.iter().map(|round| round.commit.clone()));
            self.delivery.merge = None;
        }
        if self.spent.contains(head) {
            return Err(Refused::NotNewHead);
        }
        Ok(())
    }

    /// The loss of the validator would hide what the gate holds against a
    /// deployment or a test
    fn completion_if_none_lost(&self) -> Completion {
        Delivery { lost_validators: Vec::new(), ..self.delivery.clone() }.completion()
    }

    fn phase(&self) -> Phase {
        match self.delivery.completion() {
            Completion::Complete => Phase::Evaluation(End::Completed),
            Completion::Escalate(why) => Phase::Escalated(why),
            Completion::Open(_) if self.delivery.merge.is_some() => Phase::DeployedValidation,
            Completion::Open(_) | Completion::CorrectivePullRequest(_) => {
                match self.delivery.may_merge(&self.delivery.assignment.supervisor) {
                    Gate::Allowed => Phase::Merge,
                    Gate::Escalate(why) => Phase::Escalated(why),
                    Gate::Blocked(blockers) => before_merge(&blockers),
                }
            }
        }
    }
}

/// Whether `report` carries the round under way on and keeps all it said so far
fn continues(round: &Round, report: &Round) -> bool {
    let kept = |was: Outcome, now: Outcome| was == Outcome::Pending || was == now;
    // A finding may turn out graver than it looked, never smaller
    let kept_open = |(id, was): (&String, &Finding)| match (was, report.findings.get(id)) {
        (Finding::Open(was), Some(Finding::Open(now))) => now <= was,
        (Finding::Resolved, now) => now.is_some(),
        _ => false,
    };
    (round.review == Outcome::Pending || round.validation == Outcome::Pending)
        && (round.number, &round.session, &round.commit)
            == (report.number, &report.session, &report.commit)
        && kept(round.review, report.review)
        && kept(round.validation, report.validation)
        && round.findings.iter().all(kept_open)
}

/// Whose turn it is while the merge gate gives these blockers
fn before_merge(blockers: &[Blocker]) -> Phase {
    use Blocker::*;
    let any = |is: fn(&Blocker) -> bool| blockers.iter().any(is);
    let under_way = |blocker: &Blocker| {
        matches!(blocker, ReviewNotPassed(Outcome::Pending) | ValidationNotPassed(Outcome::Pending))
    };
    let needs_work = |blocker: &Blocker| {
        matches!(
            blocker,
            NoPullRequest
                | PullRequestClosed
                | NoLocalCheck
                | LocalCheckByOther
                | LocalCheckStale
                | LocalCheckNotPassed
                | ReviewNotPassed(_)
                | ValidationNotPassed(_)
                | FindingOpen(_)
                | CiNotPassed(_, Outcome::Failed)
        )
    };
    if any(under_way) {
        Phase::Review
    } else if any(needs_work) {
        Phase::Engineering
    } else if any(|blocker| matches!(blocker, NotReviewed | ReviewStale)) {
        Phase::Review
    } else {
        Phase::Merge
    }
}

#[cfg(test)]
mod tests {
    use super::super::delivery::{Action, Grantor, Severity, Step};
    use super::*;
    use Outcome::{Failed, Passed, Pending};

    const REPOSITORY: &str = "lambda-house/agent-mcr";
    const REASON: &str = "no longer needed";
    const REPORT: &str = "one round, no rework";
    const USED_UP: Escalation = Escalation::RoundsUsedUp;

    /// A commit id made of one digit
    fn commit(digit: char) -> Commit {
        Commit::parse(&digit.to_string().repeat(40)).unwrap()
    }

    fn session(name: &str) -> Session {
        Session(name.into())
    }

    fn validator(head: char) -> Session {
        Session(format!("validator of {head}"))
    }

    fn lost(head: char, missing: Step) -> Escalation {
        Escalation::ValidatorLost { head: commit(head), validator: validator(head), missing }
    }

    fn blocked(blocker: Blocker) -> Refused {
        Refused::Gate(Gate::Blocked(vec![blocker]))
    }

    fn assignment() -> Assignment {
        Assignment {
            repository: REPOSITORY.into(),
            issue: "MCR-579".into(),
            branch: "mcr-579".into(),
            base: "main".into(),
            engineer: session("engineer"),
            supervisor: session("supervisor"),
            max_rounds: 4,
            required_ci: Some(["check".to_owned()].into()),
            first_environment: "dev".into(),
        }
    }

    fn scoped(assignment: Assignment) -> Event {
        let delegation = Delegation {
            by: Grantor::Human,
            repository: REPOSITORY.into(),
            issue: "MCR-579".into(),
            actions: [Action::Push, Action::OpenPullRequest, Action::Merge].into(),
        };
        Event::Scoped { assignment, delegation }
    }

    fn checked(head: char) -> Evidence {
        Evidence::Checked(LocalCheck {
            session: session("engineer"),
            commit: commit(head),
            build: Passed,
            tests: Passed,
        })
    }

    fn pushed(head: char) -> Evidence {
        Evidence::Pushed {
            by: session("engineer"),
            repository: REPOSITORY.into(),
            branch: "mcr-579".into(),
            commit: commit(head),
        }
    }

    fn opened(head: char) -> Evidence {
        let pull_request = PullRequest {
            repository: REPOSITORY.into(),
            branch: "mcr-579".into(),
            base: "main".into(),
            head: commit(head),
            open: true,
        };
        Evidence::PullRequestOpened { by: session("engineer"), pull_request }
    }

    fn started(head: char) -> Evidence {
        Evidence::RoundStarted { validator: validator(head) }
    }

    fn round(
        number: usize,
        head: char,
        outcomes: (Outcome, Outcome),
        findings: &[(&str, Finding)],
    ) -> Evidence {
        Evidence::RoundReported(Round {
            number,
            session: validator(head),
            commit: commit(head),
            review: outcomes.0,
            validation: outcomes.1,
            findings: findings.iter().map(|(id, f)| ((*id).to_owned(), *f)).collect(),
        })
    }

    fn ci(head: char, outcome: Outcome) -> Evidence {
        Evidence::Ci(CiRun { name: "check".into(), commit: commit(head), outcome })
    }

    fn merged(head: char, merge: char) -> Evidence {
        let by = session("supervisor");
        Evidence::Merged(Merge { by, head: commit(head), commit: commit(merge) })
    }

    fn deployed(merge: char, outcome: Outcome) -> Evidence {
        let environment = "dev".into();
        Evidence::Deployed(Deployment { environment, commit: commit(merge), outcome })
    }

    fn tested(head: char, merge: char, outcome: Outcome) -> Evidence {
        Evidence::Tested(DeliveryTest {
            session: validator(head),
            environment: "dev".into(),
            commit: commit(merge),
            outcome,
        })
    }

    fn cancelled() -> Event {
        Event::Cancelled { reason: REASON.into() }
    }

    fn evaluated() -> Event {
        Event::Evaluated { by: session("evaluator"), report: REPORT.into() }
    }

    impl From<Evidence> for Event {
        fn from(evidence: Evidence) -> Self {
            Self::Evidence(evidence)
        }
    }

    /// The records carry no equality, their text does
    fn text(run: &Run) -> String {
        format!("{run:?}")
    }

    impl Run {
        fn next(&self, event: impl Into<Event>) -> Record {
            let number = self.records.len() + 1;
            Record { run: self.id.clone(), number, event: event.into() }
        }

        fn add(&mut self, event: impl Into<Event>) -> Phase {
            let record = self.next(event);
            self.record(record).unwrap();
            self.phase()
        }

        /// Why `event` is refused, which leaves the run as it was
        fn refuse(&mut self, event: impl Into<Event>) -> Refused {
            let (record, before) = (self.next(event), text(self));
            let refused = self.record(record).unwrap_err();
            assert_eq!(text(self), before);
            refused
        }

        /// Checks and pushes a new head of the open pull request
        fn push(&mut self, head: char) -> Phase {
            self.add(checked(head));
            self.add(pushed(head))
        }

        /// Starts and ends a round that passes or fails as a whole
        fn review(&mut self, number: usize, head: char, outcome: Outcome) -> Phase {
            self.add(started(head));
            self.add(round(number, head, (outcome, outcome), &[]))
        }
    }

    fn new(id: &str) -> Run {
        let mut run = Run::new(RunId(id.into()));
        run.add(scoped(assignment()));
        run
    }

    /// Head `a` in an open pull request
    fn proposed() -> Run {
        let mut run = new("run");
        run.push('a');
        run.add(opened('a'));
        run
    }

    /// Head `a`, merged as `e`
    fn merged_run() -> Run {
        let mut run = proposed();
        run.review(1, 'a', Passed);
        run.add(ci('a', Passed));
        run.add(merged('a', 'e'));
        run
    }

    fn evaluated_run() -> Run {
        let mut run = merged_run();
        run.add(deployed('e', Passed));
        run.add(tested('a', 'e', Passed));
        run.add(evaluated());
        run
    }

    #[test]
    fn a_run_goes_from_scope_to_evaluation() {
        let mut run = Run::new(RunId("run".into()));
        assert_eq!(run.phase(), Phase::Scope);
        assert!(run.delivery().is_none());
        let steps: [(Event, Phase); 14] = [
            (scoped(assignment()), Phase::Engineering),
            (checked('a').into(), Phase::Engineering),
            (pushed('a').into(), Phase::Engineering),
            (opened('a').into(), Phase::Review),
            (started('a').into(), Phase::Review),
            (round(1, 'a', (Passed, Pending), &[]).into(), Phase::Review),
            (round(1, 'a', (Passed, Passed), &[]).into(), Phase::Merge),
            (ci('a', Pending).into(), Phase::Merge),
            (ci('a', Passed).into(), Phase::Merge),
            (merged('a', 'e').into(), Phase::DeployedValidation),
            (deployed('e', Pending).into(), Phase::DeployedValidation),
            (deployed('e', Passed).into(), Phase::DeployedValidation),
            (tested('a', 'e', Passed).into(), Phase::Evaluation(End::Completed)),
            (evaluated(), Phase::Closed(End::Completed)),
        ];
        for (event, phase) in steps {
            let step = format!("{event:?}");
            assert_eq!(run.add(event), phase, "{step}");
        }
        assert_eq!(run.delivery().unwrap().completion(), Completion::Complete);
        assert_eq!(run.records().len(), 14);
    }

    #[test]
    fn the_scope_comes_first_and_holds_for_the_run() {
        let mut run = Run::new(RunId("run".into()));
        assert_eq!(run.refuse(checked('a')), Refused::NotScoped);
        assert_eq!(run.refuse(evaluated()), Refused::NotEnded);
        let no_rounds = Assignment { max_rounds: 0, ..assignment() };
        let invalid = Blocker::AssignmentInvalid("max_rounds");
        assert_eq!(run.refuse(scoped(no_rounds)), blocked(invalid));
        run.add(scoped(assignment()));
        let more_rounds = Assignment { max_rounds: 9, ..assignment() };
        assert_eq!(run.refuse(scoped(more_rounds)), Refused::AlreadyScoped);
    }

    #[test]
    fn every_action_is_judged_by_the_gate() {
        let mut run = new("run");
        assert_eq!(run.refuse(pushed('a')), blocked(Blocker::NoLocalCheck));
        run.add(checked('a'));
        assert_eq!(run.refuse(opened('a')), Refused::NotPushed);
        assert_eq!(run.refuse(started('a')), blocked(Blocker::NoPullRequest));
        run.add(pushed('a'));
        let Evidence::PullRequestOpened { by, pull_request } = opened('a') else { panic!() };
        let elsewhere = PullRequest { base: "mcr-482".into(), ..pull_request };
        let elsewhere = Evidence::PullRequestOpened { by, pull_request: elsewhere };
        assert_eq!(run.refuse(elsewhere), blocked(Blocker::WrongBase));
        run.add(opened('a'));
        let by_engineer = Evidence::RoundStarted { validator: session("engineer") };
        assert_eq!(run.refuse(by_engineer), blocked(Blocker::ValidatorNotIndependent));
        run.review(1, 'a', Passed);
        assert_eq!(run.refuse(merged('a', 'e')), blocked(Blocker::CiMissing("check".into())));
        run.add(ci('a', Passed));
        assert_eq!(run.refuse(merged('b', 'e')), blocked(Blocker::MergeNotAccepted));
        run.add(merged('a', 'e'));
        assert_eq!(run.refuse(merged('a', 'f')), blocked(Blocker::PullRequestClosed));
    }

    #[test]
    fn rework_answers_a_finding_on_a_new_head() {
        let mut run = proposed();
        let p2 = [("F1", Finding::Open(Severity::P2))];
        run.add(started('a'));
        assert_eq!(run.add(round(1, 'a', (Passed, Passed), &p2)), Phase::Engineering);
        run.add(ci('a', Passed));
        assert_eq!(run.refuse(merged('a', 'e')), blocked(Blocker::FindingOpen("F1".into())));

        assert_eq!(run.push('b'), Phase::Review);
        let same = Evidence::RoundStarted { validator: validator('a') };
        assert_eq!(run.refuse(same), blocked(Blocker::ValidatorNotFresh));
        run.add(started('b'));
        let left = [("F1", Finding::Resolved), ("F2", Finding::Open(Severity::P3))];
        assert_eq!(run.add(round(2, 'b', (Passed, Passed), &left)), Phase::Merge);
        run.add(ci('b', Passed));
        let missing = Blocker::FollowUpMissing("F2".into());
        assert_eq!(run.refuse(merged('b', 'e')), blocked(missing));
        run.add(Evidence::FollowUpFiled { finding: "F2".into(), issue: "MCR-580".into() });
        assert_eq!(run.add(merged('b', 'e')), Phase::DeployedValidation);
        assert_eq!(run.delivery().unwrap().rounds.len(), 2);
    }

    #[test]
    fn evidence_of_an_earlier_head_does_not_carry_over() {
        let mut run = proposed();
        run.review(1, 'a', Passed);
        assert_eq!(run.add(ci('a', Failed)), Phase::Engineering);
        assert_eq!(run.add(ci('a', Passed)), Phase::Merge);

        assert_eq!(run.push('b'), Phase::Review);
        let stale = vec![Blocker::ReviewStale, Blocker::CiMissing("check".into())];
        assert_eq!(run.refuse(merged('b', 'e')), Refused::Gate(Gate::Blocked(stale)));
        run.review(2, 'b', Passed);
        // A late result of the old head is recorded and counts for nothing
        run.add(ci('a', Passed));
        assert_eq!(run.refuse(merged('b', 'e')), blocked(Blocker::CiMissing("check".into())));

        run.add(ci('b', Passed));
        run.add(merged('b', 'e'));
        assert_eq!(run.refuse(deployed('d', Failed)), blocked(Blocker::DeploymentMismatch));
        run.add(deployed('e', Passed));
        assert_eq!(run.refuse(tested('a', 'e', Passed)), blocked(Blocker::TestByOther));
        assert_eq!(run.add(tested('b', 'e', Passed)), Phase::Evaluation(End::Completed));
    }

    #[test]
    fn a_report_carries_on_the_round_under_way_only() {
        let mut run = proposed();
        let passed = || round(1, 'a', (Passed, Passed), &[]);
        assert_eq!(run.refuse(passed()), Refused::RoundMismatch);
        run.add(started('a'));
        let finding = [("F1", Finding::Open(Severity::P1))];
        run.add(round(1, 'a', (Failed, Pending), &finding));
        for report in [
            round(2, 'a', (Failed, Passed), &finding),
            round(1, 'b', (Failed, Passed), &finding),
            round(1, 'a', (Passed, Passed), &finding),
            round(1, 'a', (Pending, Passed), &finding),
            round(1, 'a', (Failed, Passed), &[]),
            round(1, 'a', (Failed, Passed), &[("F1", Finding::Open(Severity::P3))]),
        ] {
            assert_eq!(run.refuse(report), Refused::RoundMismatch);
        }
        run.add(round(1, 'a', (Failed, Passed), &finding));
        assert_eq!(run.refuse(passed()), Refused::RoundMismatch);
    }

    #[test]
    fn four_rounds_across_heads_end_with_a_person() {
        let mut run = proposed();
        for (number, head) in [(1, 'a'), (2, 'b'), (3, 'c')] {
            if number > 1 {
                assert_eq!(run.push(head), Phase::Review);
            }
            assert_eq!(run.review(number, head, Failed), Phase::Engineering);
        }
        run.push('d');
        let mut passes = run.clone();

        assert_eq!(run.review(4, 'd', Failed), Phase::Escalated(USED_UP));
        assert_eq!(run.push('e'), Phase::Escalated(USED_UP));
        let used_up = Refused::Gate(Gate::Escalate(USED_UP));
        assert_eq!(run.refuse(started('e')), used_up);
        run.add(ci('e', Passed));
        assert_eq!(run.refuse(merged('e', 'f')), used_up);
        assert_eq!(run.add(cancelled()), Phase::Evaluation(End::Cancelled));

        // The last round may still carry the merge
        assert_eq!(passes.review(4, 'd', Passed), Phase::Merge);
    }

    #[test]
    fn a_validator_lost_in_its_round_needs_a_person() {
        let mut run = proposed();
        run.add(started('a'));
        run.add(round(1, 'a', (Passed, Pending), &[]));
        let escalated = Phase::Escalated(lost('a', Step::Validation));
        assert_eq!(run.add(Evidence::ValidatorLost(validator('a'))), escalated);
        // Nobody takes its place, on this head or the next
        let refused = Refused::Gate(Gate::Escalate(lost('a', Step::Validation)));
        let another = || Evidence::RoundStarted { validator: session("another") };
        assert_eq!(run.refuse(another()), refused);
        assert_eq!(run.push('b'), escalated);
        assert_eq!(run.refuse(started('b')), refused);

        // Given up: it counts as a round, and the new head gets its validator
        assert_eq!(run.add(round(1, 'a', (Passed, Failed), &[])), Phase::Review);
        assert_eq!(run.review(2, 'b', Passed), Phase::Merge);
    }

    #[test]
    fn a_validator_lost_before_its_delivery_test_needs_a_person() {
        let escalated = Phase::Escalated(lost('a', Step::DeliveryTest));
        let gone = || Evidence::ValidatorLost(validator('a'));

        let mut run = proposed();
        run.review(1, 'a', Passed);
        run.add(ci('a', Passed));
        assert_eq!(run.add(gone()), escalated);
        let refused = Refused::Gate(Gate::Escalate(lost('a', Step::DeliveryTest)));
        assert_eq!(run.refuse(merged('a', 'e')), refused);

        let mut run = merged_run();
        assert_eq!(run.add(gone()), escalated);
        run.add(deployed('e', Passed));
        assert_eq!(run.refuse(tested('b', 'e', Passed)), blocked(Blocker::TestByOther));
        assert_eq!(run.phase(), escalated);
        assert_eq!(run.refuse(checked('b')), Refused::MergeStands);
        assert_eq!(run.add(cancelled()), Phase::Evaluation(End::Cancelled));

        // What it finished before it went stands
        let mut run = merged_run();
        run.add(deployed('e', Passed));
        run.add(tested('a', 'e', Failed));
        assert_eq!(run.add(gone()), Phase::Engineering);
    }

    #[test]
    fn a_run_is_cancelled_in_any_phase_and_keeps_its_evidence() {
        let whole = evaluated_run();
        let last_open = whole.records().len() - 2;
        for count in 0..=last_open {
            let records = whole.records()[..count].to_vec();
            let mut run = Run::resume(whole.id.clone(), records).unwrap();
            let evidence = format!("{:?}", run.progress);
            assert_eq!(run.add(cancelled()), Phase::Evaluation(End::Cancelled));
            assert_eq!(format!("{:?}", run.progress), evidence);
            for late in [checked('b').into(), merged('a', 'e').into(), cancelled()] {
                assert_eq!(run.refuse(late), Refused::Ended);
            }
            assert_eq!(run.add(evaluated()), Phase::Closed(End::Cancelled));
            assert_eq!(run.refuse(evaluated()), Refused::Ended);
            let [.., cancel, evaluation] = run.records() else { panic!("{run:?}") };
            assert!(matches!(&cancel.event, Event::Cancelled { reason } if reason == REASON));
            assert!(matches!(
                &evaluation.event,
                Event::Evaluated { by, report } if *by == session("evaluator") && report == REPORT
            ));
            assert_eq!(run.records().len(), count + 2);
        }
    }

    #[test]
    fn a_completed_run_takes_its_evaluation_only() {
        let mut run = merged_run();
        run.add(deployed('e', Passed));
        assert_eq!(run.refuse(evaluated()), Refused::NotEnded);
        run.add(tested('a', 'e', Passed));
        for late in [ci('a', Failed).into(), deployed('e', Failed).into(), cancelled()] {
            assert_eq!(run.refuse(late), Refused::Ended);
        }
        assert_eq!(run.add(evaluated()), Phase::Closed(End::Completed));
        assert_eq!(run.refuse(evaluated()), Refused::Ended);
    }

    #[test]
    fn who_evaluated_the_report_and_why_it_was_cancelled_are_never_blank() {
        for blank in ["", " \t\n"] {
            let blank_reason = || Event::Cancelled { reason: blank.into() };
            let no_name = || Event::Evaluated { by: session(blank), report: REPORT.into() };
            let no_report =
                || Event::Evaluated { by: session("evaluator"), report: blank.into() };

            // `refuse` finds the records and the phase as they were
            let mut run = proposed();
            assert_eq!(run.refuse(blank_reason()), Refused::BlankReason);
            assert_eq!(resumed_with(&run, blank_reason()), Refused::BlankReason);
            assert_eq!(run.add(cancelled()), Phase::Evaluation(End::Cancelled));
            // Too late is said first
            assert_eq!(run.refuse(blank_reason()), Refused::Ended);

            for (event, why) in
                [(no_name(), Refused::BlankEvaluator), (no_report(), Refused::BlankReport)]
            {
                assert_eq!(run.refuse(event.clone()), why);
                assert_eq!(resumed_with(&run, event), why);
            }
            assert_eq!(run.add(evaluated()), Phase::Closed(End::Cancelled));
        }
    }

    /// Why `run`'s records with `event` after them are no run
    fn resumed_with(run: &Run, event: Event) -> Refused {
        let mut records = run.records().to_vec();
        records.push(Record { run: run.id.clone(), number: records.len() + 1, event });
        Run::resume(run.id.clone(), records).unwrap_err()
    }

    #[test]
    fn a_deployment_repeated_after_the_validator_left_is_waited_for() {
        let mut run = merged_run();
        run.add(deployed('e', Passed));
        run.add(tested('a', 'e', Failed));
        run.add(Evidence::ValidatorLost(validator('a')));
        assert_eq!(run.add(deployed('e', Pending)), Phase::DeployedValidation);
        assert_eq!(run.add(deployed('e', Passed)), Phase::Engineering);
        let completion = run.delivery().unwrap().completion();
        assert_eq!(completion, Completion::CorrectivePullRequest(Failure::DeliveryTest));
    }

    #[test]
    fn a_promotion_before_the_test_arrives_changes_nothing() {
        let mut run = merged_run();
        run.add(deployed('e', Passed));
        for outcome in [Pending, Passed, Failed] {
            let promotion = Evidence::Deployed(Deployment {
                environment: "prod".into(),
                commit: commit('e'),
                outcome,
            });
            assert_eq!(run.refuse(promotion), blocked(Blocker::DeploymentMismatch));
        }
        let mut run = Run::resume(run.id.clone(), run.records().to_vec()).unwrap();
        assert_eq!(run.add(tested('a', 'e', Passed)), Phase::Evaluation(End::Completed));
    }

    #[test]
    fn a_resumed_run_goes_on_as_if_it_never_stopped() {
        let whole = evaluated_run();
        let records = whole.records();
        for stop in 0..=records.len() {
            let mut run = Run::resume(whole.id.clone(), records[..stop].to_vec()).unwrap();
            assert_eq!(run.records().len(), stop);
            for record in &records[stop..] {
                run.record(record.clone()).unwrap();
            }
            assert_eq!(text(&run), text(&whole));
        }
    }

    #[test]
    fn a_resumed_run_still_knows_its_lost_validator_and_its_rounds() {
        let mut run = proposed();
        run.review(1, 'a', Failed);
        run.push('b');
        run.add(started('b'));
        run.add(Evidence::ValidatorLost(validator('b')));
        let mut again = Run::resume(run.id.clone(), run.records().to_vec()).unwrap();
        assert_eq!(again.phase(), Phase::Escalated(lost('b', Step::Review)));
        again.add(round(2, 'b', (Failed, Failed), &[]));
        again.push('c');
        again.review(3, 'c', Failed);
        again.push('d');
        assert_eq!(again.review(4, 'd', Failed), Phase::Escalated(USED_UP));
    }

    #[test]
    fn records_with_a_gap_or_a_repeat_are_refused() {
        let whole = merged_run();
        let resume = |records| Run::resume(whole.id.clone(), records).map(|run| run.phase());
        let mut gap = whole.records().to_vec();
        gap.remove(4);
        assert_eq!(resume(gap), Err(Refused::OutOfOrder { expected: 5 }));
        let mut repeat = whole.records().to_vec();
        repeat.insert(4, repeat[3].clone());
        assert_eq!(resume(repeat), Err(Refused::OutOfOrder { expected: 5 }));
        // Renumbered, the gate still judges each
        let mut forged = whole.records().to_vec();
        forged.retain(|r| !matches!(r.event, Event::Evidence(Evidence::Ci(_))));
        (1..).zip(&mut forged).for_each(|(number, record)| record.number = number);
        assert_eq!(resume(forged), Err(blocked(Blocker::CiMissing("check".into()))));
    }

    #[test]
    fn runs_of_one_issue_stay_apart() {
        let (mut one, mut two) = (new("one"), new("two"));
        one.push('a');
        one.add(opened('a'));
        one.add(started('a'));
        let before = text(&two);
        let foreign = one.records().last().unwrap().clone();
        assert_eq!(two.record(foreign).unwrap_err(), Refused::OtherRun);
        assert_eq!(text(&two), before);
        assert_eq!(
            Run::resume(two.id.clone(), one.records().to_vec()).unwrap_err(),
            Refused::OtherRun
        );

        one.add(round(1, 'a', (Failed, Failed), &[]));
        one.add(cancelled());
        assert_eq!(text(&two), before);
        // The second run counts its own rounds and needs its own evidence
        assert_eq!(two.refuse(pushed('a')), blocked(Blocker::NoLocalCheck));
        two.push('a');
        assert_eq!(two.add(opened('a')), Phase::Review);
        assert_eq!(two.review(1, 'a', Passed), Phase::Merge);
    }

    #[test]
    fn a_failure_after_the_merge_is_corrected_through_every_gate() {
        for failure in [Failure::Deployment, Failure::DeliveryTest] {
            let mut run = merged_run();
            assert_eq!(run.refuse(checked('b')), Refused::MergeStands);
            if failure == Failure::Deployment {
                run.add(deployed('e', Failed));
            } else {
                run.add(deployed('e', Passed));
                run.add(tested('a', 'e', Failed));
            }
            let completion = run.delivery().unwrap().completion();
            assert_eq!(completion, Completion::CorrectivePullRequest(failure));
            assert_eq!(run.phase(), Phase::Engineering);
            // A refused push does not start the correction
            assert_eq!(run.refuse(pushed('b')), blocked(Blocker::LocalCheckStale));
            let failed = run.records().to_vec();

            assert_eq!(run.push('b'), Phase::Engineering);
            assert_eq!(run.refuse(started('b')), blocked(Blocker::PullRequestClosed));
            assert_eq!(run.add(opened('b')), Phase::Review);
            run.add(ci('b', Passed));
            assert_eq!(run.refuse(merged('b', 'f')), blocked(Blocker::ReviewStale));
            run.review(2, 'b', Passed);
            // A late result of the failed merge has nothing to count for
            assert_eq!(run.refuse(deployed('e', Passed)), blocked(Blocker::NotMerged));
            assert_eq!(run.add(merged('b', 'f')), Phase::DeployedValidation);
            let other = || blocked(Blocker::DeploymentMismatch);
            assert_eq!(run.refuse(deployed('e', Passed)), other());
            assert_eq!(run.refuse(tested('b', 'f', Passed)), other());
            run.add(deployed('f', Passed));
            assert_eq!(run.add(tested('b', 'f', Passed)), Phase::Evaluation(End::Completed));

            // The failed merge and its evidence are still on record
            let kept = &run.records()[..failed.len()];
            assert_eq!(format!("{kept:?}"), format!("{failed:?}"));
        }
    }

    #[test]
    fn evidence_that_is_not_of_the_merge_displaces_no_failure() {
        let elsewhere = |evidence| match evidence {
            Evidence::Deployed(d) => {
                Evidence::Deployed(Deployment { environment: "prod".into(), ..d })
            }
            Evidence::Tested(t) => {
                Evidence::Tested(DeliveryTest { environment: "prod".into(), ..t })
            }
            other => other,
        };
        for failure in [Failure::Deployment, Failure::DeliveryTest] {
            for gone in [false, true] {
                let mut run = merged_run();
                if gone {
                    run.add(Evidence::ValidatorLost(validator('a')));
                }
                if failure == Failure::Deployment {
                    run.add(deployed('e', Failed));
                    let refused = run.refuse(tested('a', 'e', Passed));
                    assert_eq!(refused, blocked(Blocker::NotDeployed));
                } else {
                    run.add(deployed('e', Passed));
                    run.add(tested('a', 'e', Failed));
                    for (test, why) in [
                        (tested('b', 'e', Passed), Blocker::TestByOther),
                        (tested('a', 'd', Passed), Blocker::TestMismatch),
                        (elsewhere(tested('a', 'e', Passed)), Blocker::TestMismatch),
                    ] {
                        assert_eq!(run.refuse(test), blocked(why));
                    }
                }
                for deployment in [deployed('d', Passed), elsewhere(deployed('e', Passed))] {
                    assert_eq!(run.refuse(deployment), blocked(Blocker::DeploymentMismatch));
                }

                // The failure is still there after a restart, and is corrected
                let mut again = Run::resume(run.id.clone(), run.records().to_vec()).unwrap();
                assert_eq!(text(&again), text(&run));
                let completion = again.delivery().unwrap().completion();
                assert_eq!(completion, Completion::CorrectivePullRequest(failure));
                again.push('b');
                assert_eq!(again.add(opened('b')), Phase::Review);
                again.review(2, 'b', Passed);
                again.add(ci('b', Passed));
                again.add(merged('b', 'f'));
                again.add(deployed('f', Passed));
                let end = Phase::Evaluation(End::Completed);
                assert_eq!(again.add(tested('b', 'f', Passed)), end);
                let replayed = Run::resume(again.id.clone(), again.records().to_vec()).unwrap();
                assert_eq!(text(&replayed), text(&again));
            }
        }
    }

    #[test]
    fn a_test_follows_the_deployment_it_is_of() {
        let mut run = proposed();
        assert_eq!(run.refuse(tested('a', 'e', Passed)), blocked(Blocker::NotMerged));
        let mut run = merged_run();
        assert_eq!(run.refuse(tested('a', 'e', Passed)), blocked(Blocker::NotDeployed));
        run.add(deployed('e', Pending));
        assert_eq!(run.refuse(tested('a', 'e', Passed)), blocked(Blocker::DeploymentPending));
        run.add(deployed('e', Passed));
        assert_eq!(run.add(tested('a', 'e', Pending)), Phase::DeployedValidation);
        assert_eq!(run.add(tested('a', 'e', Passed)), Phase::Evaluation(End::Completed));
    }

    #[test]
    fn what_a_merge_was_allowed_on_does_not_change_after_it() {
        let follow_up = || Evidence::FollowUpFiled { finding: "F1".into(), issue: String::new() };
        let mut run = proposed();
        run.add(started('a'));
        run.add(round(1, 'a', (Passed, Passed), &[("F1", Finding::Open(Severity::P3))]));
        run.add(Evidence::FollowUpFiled { finding: "F1".into(), issue: "MCR-580".into() });
        run.add(ci('a', Passed));
        run.add(merged('a', 'e'));
        for late in [ci('a', Failed), ci('a', Pending), ci('b', Passed), follow_up()] {
            assert_eq!(run.refuse(late), Refused::MergeStands);
        }
        let mut run = Run::resume(run.id.clone(), run.records().to_vec()).unwrap();
        run.add(deployed('e', Failed));
        assert_eq!(run.refuse(ci('a', Failed)), Refused::MergeStands);
        run.add(deployed('e', Passed));
        assert_eq!(run.add(tested('a', 'e', Passed)), Phase::Evaluation(End::Completed));
    }

    #[test]
    fn a_correction_needs_a_head_nobody_reviewed_or_merged() {
        let mut run = proposed();
        run.review(1, 'a', Failed);
        run.push('b');
        run.review(2, 'b', Passed);
        run.add(ci('b', Passed));
        run.add(merged('b', 'e'));
        run.add(deployed('e', Failed));
        let all_refused = |run: &mut Run| {
            for old in ['a', 'b', 'e'] {
                for work in [checked(old), pushed(old), opened(old)] {
                    assert_eq!(run.refuse(work), Refused::NotNewHead);
                }
            }
        };
        all_refused(&mut run);
        // Nor once the correction has begun, or after a restart
        run.add(checked('c'));
        all_refused(&mut run);
        let mut run = Run::resume(run.id.clone(), run.records().to_vec()).unwrap();
        all_refused(&mut run);

        run.add(pushed('c'));
        run.add(opened('c'));
        run.add(ci('c', Passed));
        assert_eq!(run.refuse(merged('c', 'f')), blocked(Blocker::ReviewStale));
        run.review(3, 'c', Passed);
        assert_eq!(run.refuse(merged('c', 'e')), blocked(Blocker::MergeNotAccepted));
        assert_eq!(run.add(merged('c', 'f')), Phase::DeployedValidation);
    }

    #[test]
    fn only_the_engineers_check_counts_and_starts_a_correction() {
        let by_other = |head| {
            let Evidence::Checked(check) = checked(head) else { panic!() };
            Evidence::Checked(LocalCheck { session: session("another"), ..check })
        };
        let mut run = proposed();
        assert_eq!(run.refuse(by_other('a')), blocked(Blocker::LocalCheckByOther));
        let mut run_after = merged_run();
        run_after.add(deployed('e', Failed));
        assert_eq!(run_after.refuse(by_other('b')), blocked(Blocker::LocalCheckByOther));
        // The merge may still turn out to work
        assert_eq!(run_after.add(deployed('e', Passed)), Phase::DeployedValidation);
    }

    #[test]
    fn a_finding_may_become_graver_during_its_round() {
        use Severity::{P1, P2, P3};
        let report = |finding| round(1, 'a', (Passed, Pending), &[("F1", finding)]);
        let mut run = proposed();
        run.add(started('a'));
        run.add(report(Finding::Resolved));
        run.add(report(Finding::Open(P3)));
        assert_eq!(run.refuse(report(Finding::Resolved)), Refused::RoundMismatch);
        run.add(report(Finding::Open(P2)));
        run.add(report(Finding::Open(P1)));
        for smaller in [Finding::Open(P2), Finding::Open(P3), Finding::Resolved] {
            assert_eq!(run.refuse(report(smaller)), Refused::RoundMismatch);
        }
        assert_eq!(run.refuse(round(1, 'a', (Passed, Passed), &[])), Refused::RoundMismatch);
        let mut run = Run::resume(run.id.clone(), run.records().to_vec()).unwrap();
        let last = round(1, 'a', (Passed, Passed), &[("F1", Finding::Open(P1))]);
        assert_eq!(run.add(last), Phase::Engineering);
    }

    #[test]
    fn a_failed_deployment_that_is_repeated_needs_no_correction() {
        let mut run = merged_run();
        assert_eq!(run.add(deployed('e', Failed)), Phase::Engineering);
        assert_eq!(run.add(deployed('e', Passed)), Phase::DeployedValidation);
        assert_eq!(run.add(tested('a', 'e', Passed)), Phase::Evaluation(End::Completed));
    }

    #[test]
    fn a_correction_does_not_start_the_rounds_again() {
        let mut run = proposed();
        for (number, head, next) in [(1, 'a', 'b'), (2, 'b', 'c'), (3, 'c', 'd')] {
            run.review(number, head, Failed);
            run.push(next);
        }
        run.review(4, 'd', Passed);
        run.add(ci('d', Passed));
        run.add(merged('d', 'e'));
        assert_eq!(run.add(deployed('e', Failed)), Phase::Engineering);
        // The last round accepted `d`, and may not carry it a second time
        for work in [opened('d'), pushed('d'), checked('d')] {
            assert_eq!(run.refuse(work), Refused::NotNewHead);
        }
        run.push('f');
        assert_eq!(run.add(opened('f')), Phase::Escalated(USED_UP));
        assert_eq!(run.refuse(started('f')), Refused::Gate(Gate::Escalate(USED_UP)));
    }
}
