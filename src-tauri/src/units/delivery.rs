//! The Feature Delivery gate (MCR-482): which step of a delivery the recorded
//! evidence allows. Pure decisions over typed values: nothing here reads a
//! file, runs a command or asks GitHub. A run's `unit` tool asks `may_merge`
//! with what its members recorded (MCR-666); the answer stops no command.
//!
//! It compares evidence and fails closed: what is missing, unfinished or about
//! another commit blocks the step. It believes the records it is given. Their
//! caller must establish, and this module cannot:
//! - that a `Session` is the process that acted, and that a validator has that
//!   role and is outside the lineage of the engineer and the supervisor (here:
//!   only that it is neither of them);
//! - that a validator it calls lost is gone for good, and that each round is
//!   recorded when it starts: the loss of a validator without one is not seen;
//! - that a person gave the delegation, and not an agent saying so;
//! - that commits, checks, deployments and test results are what git, CI and
//!   the environment report now, and that no review round was left out at the
//!   end of the list;
//! - that the base has not moved since CI ran, when the checks must hold for
//!   the result of the merge and not for the head alone;
//! - that a branch is a short name `git check-ref-format --branch` accepts, with
//!   no remote before it (`origin/main` is read as a branch of that name), and
//!   that a push then goes to `refs/heads/<name>` in full;
//! - that a follow-up names an issue that exists.
//!
//! Each new head gets a fresh validator session (owner, 16 Dec 2026). It knows
//! nothing of the rounds before, so the caller also gives it their findings and
//! fixes, and asks for a review of the whole change.

use std::collections::{BTreeMap, BTreeSet};

/// A full commit id. A short one could name two commits, so it is no evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit(String);

impl Commit {
    pub fn parse(id: &str) -> Option<Self> {
        let hex = id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        (hex && matches!(id.len(), 40 | 64)).then(|| Self(id.to_owned()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Pending,
    Passed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    Push,
    OpenPullRequest,
    Merge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grantor {
    Human,
    Agent,
}

/// What one grant allows, for one issue in one repository
#[derive(Clone, Debug)]
pub struct Delegation {
    pub by: Grantor,
    pub repository: String,
    pub issue: String,
    pub actions: BTreeSet<Action>,
}

/// Who delivers what, and where
#[derive(Clone, Debug)]
pub struct Assignment {
    pub repository: String,
    pub issue: String,
    /// This and every other branch here by its short name, `main` and not
    /// `refs/heads/main`: names are compared as text, so another spelling
    /// matches nothing.
    pub branch: String,
    pub base: String,
    pub engineer: Session,
    pub supervisor: Session,
    /// Review rounds before a person decides, the first one included: the
    /// unit's own value. Every round counts, also one that passed and whose
    /// head was replaced. The count runs over the whole delivery: a new head,
    /// its new validator or a corrective pull request does not start it again.
    pub max_rounds: usize,
    /// None when the lead reports no CI. A named set must be nonempty.
    pub required_ci: Option<BTreeSet<String>>,
    /// The first environment CI deploys a merge to
    pub first_environment: String,
}

impl Assignment {
    /// The fields no delivery can be judged by. Every gate asks this first.
    fn invalid(&self) -> Vec<Blocker> {
        let blank = |text: &str| text.trim().is_empty();
        // Git takes both for a branch name, and reads `heads/main` as `main`
        let long = |branch: &str| branch.starts_with("refs/") || branch.starts_with("heads/");
        let no_branch = |branch: &str| blank(branch) || long(branch);
        let ci = &self.required_ci;
        let fields = [
            ("repository", blank(&self.repository)),
            ("issue", blank(&self.issue)),
            // Work reaches the base branch by a merge, never by a push
            ("branch", no_branch(&self.branch) || self.branch == self.base),
            ("base", no_branch(&self.base)),
            ("engineer", blank(&self.engineer.0)),
            ("supervisor", blank(&self.supervisor.0) || self.supervisor == self.engineer),
            ("max_rounds", self.max_rounds == 0),
            ("required_ci", ci.as_ref().is_some_and(|names| names.is_empty() || names.iter().any(|name| blank(name)))),
            ("first_environment", blank(&self.first_environment)),
        ];
        let invalid = fields.into_iter().filter(|(_, invalid)| *invalid);
        invalid.map(|(field, _)| Blocker::AssignmentInvalid(field)).collect()
    }
}

/// The engineer's own run of the build and the tests
#[derive(Clone, Debug)]
pub struct LocalCheck {
    pub session: Session,
    pub commit: Commit,
    pub build: Outcome,
    pub tests: Outcome,
}

#[derive(Clone, Debug)]
pub struct PullRequest {
    pub repository: String,
    pub branch: String,
    pub base: String,
    pub head: Commit,
    pub open: bool,
}

/// The gravest first
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    P1,
    P2,
    P3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finding {
    Open(Severity),
    Resolved,
}

/// One review round: one session reviews and validates one head. `number` is
/// its identity: the same record given twice is one round, and two different
/// records with one number are refused. A round ends before the next one
/// starts: one that was given up, as when its validator died, is recorded as
/// failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round {
    pub number: usize,
    pub session: Session,
    pub commit: Commit,
    /// Reading the change. `Passed` may leave P3 findings open.
    pub review: Outcome,
    /// Running the change
    pub validation: Outcome,
    /// By finding id, the same in every round. A finding stays open, at the
    /// gravest severity it was given, until a later round resolves it: a round
    /// that does not name it or calls it minor settles nothing.
    pub findings: BTreeMap<String, Finding>,
}

#[derive(Clone, Debug)]
pub struct CiRun {
    pub name: String,
    pub commit: Commit,
    pub outcome: Outcome,
}

#[derive(Clone, Debug)]
pub struct Merge {
    pub by: Session,
    /// The pull request's head that was merged
    pub head: Commit,
    /// The commit the merge made on the base branch
    pub commit: Commit,
}

#[derive(Clone, Debug)]
pub struct Deployment {
    pub environment: String,
    pub commit: Commit,
    pub outcome: Outcome,
}

/// The test of a deployed merge, by the session that validated the merged head
#[derive(Clone, Debug)]
pub struct DeliveryTest {
    pub session: Session,
    pub environment: String,
    pub commit: Commit,
    pub outcome: Outcome,
}

/// An assignment with the evidence so far. The evidence a merge was allowed on
/// stays as it was: `completion` judges the merge by it again. A corrective pull
/// request keeps the rounds and replaces the rest as it is made again.
#[derive(Clone, Debug)]
pub struct Delivery {
    pub assignment: Assignment,
    pub delegation: Option<Delegation>,
    pub local_check: Option<LocalCheck>,
    pub pull_request: Option<PullRequest>,
    pub rounds: Vec<Round>,
    /// The issue filed for a P3 finding, by finding id
    pub follow_ups: BTreeMap<String, String>,
    /// Oldest first: the last run of a check on a commit is the one that counts
    pub ci: Vec<CiRun>,
    pub merge: Option<Merge>,
    pub deployment: Option<Deployment>,
    pub delivery_test: Option<DeliveryTest>,
    /// Validators whose session is known to be gone for good. One that is only
    /// silent or slow is not lost. What it recorded before it went still counts.
    pub lost_validators: Vec<Session>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocker {
    /// The assignment's field that is blank, contradicts another or is a branch
    /// not given by its short name
    AssignmentInvalid(&'static str),
    NoDelegation,
    NotDelegatedByHuman,
    OutsideDelegation,
    WrongActor,
    WrongRepository,
    WrongBranch,
    WrongBase,
    NoLocalCheck,
    LocalCheckByOther,
    LocalCheckStale,
    LocalCheckNotPassed,
    NoPullRequest,
    PullRequestClosed,
    ValidatorNotIndependent,
    /// One session validated two heads
    ValidatorNotFresh,
    /// Two sessions validated one head
    HeadHasOtherValidator,
    /// The session that is to start the round is gone
    ValidatorGone,
    /// Two records of one round differ, or a round before the last is missing
    /// or did not end
    RoundsInconsistent,
    NotReviewed,
    ReviewStale,
    ReviewNotPassed(Outcome),
    ValidationNotPassed(Outcome),
    FindingOpen(String),
    FollowUpMissing(String),
    CiMissing(String),
    CiNotPassed(String, Outcome),
    NotMerged,
    /// The merge gate does not allow what was merged
    MergeNotAccepted,
    NotDeployed,
    DeploymentMismatch,
    DeploymentPending,
    NotTested,
    TestByOther,
    TestMismatch,
    TestPending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    Allowed,
    Blocked(Vec<Blocker>),
    /// Waiting does not help: a person decides
    Escalate(Escalation),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Escalation {
    /// `max_rounds` are used and the step needs another
    RoundsUsedUp,
    /// The only session that may do `missing` for `head` is gone
    ValidatorLost { head: Commit, validator: Session, missing: Step },
}

/// What a validator does for its head, in this order
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Review,
    Validation,
    DeliveryTest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Deployment,
    DeliveryTest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completion {
    Complete,
    Open(Vec<Blocker>),
    /// The merge is on the base branch and does not work: a new pull request,
    /// through every gate again
    CorrectivePullRequest(Failure),
    /// Still open, and waiting does not help: a person decides
    Escalate(Escalation),
}

impl From<Vec<Blocker>> for Gate {
    fn from(blockers: Vec<Blocker>) -> Self {
        if blockers.is_empty() {
            Self::Allowed
        } else {
            Self::Blocked(blockers)
        }
    }
}

/// The rounds in order, each counted once, and what they leave open
struct Reviews<'a> {
    latest: Option<&'a Round>,
    open: BTreeMap<&'a str, Severity>,
    count: usize,
    max: usize,
}

impl Reviews<'_> {
    /// What the latest round, the only one that may be under way, has not ended
    fn pending(&self) -> Vec<Blocker> {
        let Some(round) = self.latest else { return Vec::new() };
        let mut found = Vec::new();
        if round.review == Outcome::Pending {
            found.push(Blocker::ReviewNotPassed(Outcome::Pending));
        }
        if round.validation == Outcome::Pending {
            found.push(Blocker::ValidationNotPassed(Outcome::Pending));
        }
        found
    }

    /// No round is left: the last one ended, or there is one too many
    fn used_up(&self) -> bool {
        self.count > self.max || (self.count == self.max && self.pending().is_empty())
    }

    /// Whether the rounds accept `head`. One past the limit accepts nothing.
    fn accept(&self, head: &Commit) -> bool {
        self.count <= self.max && self.blockers(head).is_empty()
    }

    /// Why the latest round does not accept `head`
    fn blockers(&self, head: &Commit) -> Vec<Blocker> {
        let Some(round) = self.latest else { return vec![Blocker::NotReviewed] };
        if round.commit != *head {
            return vec![Blocker::ReviewStale];
        }
        let mut found = Vec::new();
        if round.review != Outcome::Passed {
            found.push(Blocker::ReviewNotPassed(round.review));
        }
        if round.validation != Outcome::Passed {
            found.push(Blocker::ValidationNotPassed(round.validation));
        }
        let blocking = self.open.iter().filter(|(_, severity)| **severity != Severity::P3);
        found.extend(blocking.map(|(id, _)| Blocker::FindingOpen((*id).to_owned())));
        found
    }
}

impl Delivery {
    /// The engineer pushes `commit` to `branch` of `repository`
    pub fn may_push(
        &self,
        actor: &Session,
        repository: &str,
        branch: &str,
        commit: &Commit,
    ) -> Gate {
        let invalid = self.assignment.invalid();
        if !invalid.is_empty() {
            return Gate::Blocked(invalid);
        }
        let mut found = self.authority(Action::Push, actor, &self.assignment.engineer);
        found.extend(self.repository(repository));
        found.extend(self.branch(branch));
        found.extend(self.local_check(commit));
        found.into()
    }

    /// The engineer opens `proposed`, whose head is what the pushed branch holds
    pub fn may_open_pull_request(&self, actor: &Session, proposed: &PullRequest) -> Gate {
        let invalid = self.assignment.invalid();
        if !invalid.is_empty() {
            return Gate::Blocked(invalid);
        }
        let mut found = self.authority(Action::OpenPullRequest, actor, &self.assignment.engineer);
        found.extend(self.target(proposed));
        found.extend(self.local_check(&proposed.head));
        found.into()
    }

    /// `validator` starts another round on the pull request's head
    pub fn may_start_round(&self, validator: &Session) -> Gate {
        let invalid = self.assignment.invalid();
        if !invalid.is_empty() {
            return Gate::Blocked(invalid);
        }
        let reviews = match self.reviews() {
            Ok(reviews) => reviews,
            Err(blocker) => return Gate::Blocked(vec![blocker]),
        };
        if let Some(lost) = self.lost_in_round(&reviews) {
            return Gate::Escalate(lost);
        }
        if reviews.used_up() {
            return Gate::Escalate(Escalation::RoundsUsedUp);
        }
        let mut found = reviews.pending();
        match self.open_pull_request() {
            Ok(pr) => {
                if let Some(lost) = self.lost(&pr.head, Step::Review) {
                    return Gate::Escalate(lost);
                }
                if self.lost_validators.contains(validator) {
                    found.push(Blocker::ValidatorGone);
                }
                found.extend(self.target(pr));
                found.extend(self.validators(Some((validator, &pr.head))));
                found.extend(self.local_check(&pr.head));
            }
            Err(blocker) => found.push(blocker),
        }
        found.into()
    }

    /// The supervisor merges the pull request at its present head
    pub fn may_merge(&self, actor: &Session) -> Gate {
        let invalid = self.assignment.invalid();
        if !invalid.is_empty() {
            return Gate::Blocked(invalid);
        }
        let pr = match self.open_pull_request() {
            Ok(pr) => pr,
            Err(blocker) => return Gate::Blocked(vec![blocker]),
        };
        let lost = self.reviews().ok().and_then(|reviews| {
            if reviews.accept(&pr.head) {
                // Merged now, the head could not be tested where it is deployed
                self.lost(&pr.head, Step::DeliveryTest)
            } else {
                self.lost_in_round(&reviews)
            }
        });
        lost.map_or_else(|| self.merge_of(pr, actor), Gate::Escalate)
    }

    /// Whether the evidence allows `actor` the merge of `pr` at its head, asked
    /// before the merge and again of a merge that was made
    fn merge_of(&self, pr: &PullRequest, actor: &Session) -> Gate {
        let reviews = match self.reviews() {
            // The last round may still carry the merge
            Ok(reviews) if reviews.used_up() && !reviews.accept(&pr.head) => {
                return Gate::Escalate(Escalation::RoundsUsedUp);
            }
            Ok(reviews) => reviews,
            Err(blocker) => return Gate::Blocked(vec![blocker]),
        };
        let mut found = self.authority(Action::Merge, actor, &self.assignment.supervisor);
        found.extend(self.validators(None));
        found.extend(self.target(pr));
        found.extend(self.local_check(&pr.head));
        found.extend(reviews.blockers(&pr.head));
        found.extend(self.follow_ups(&reviews));
        found.extend(self.ci(&pr.head));
        found.into()
    }

    /// Whether the delivery is finished: the merge is one the gate allows, it
    /// runs in the first environment, and the session that validated its head
    /// tested it there
    pub fn completion(&self) -> Completion {
        let invalid = self.assignment.invalid();
        if !invalid.is_empty() {
            return Completion::Open(invalid);
        }
        let Some(merge) = &self.merge else { return Completion::Open(vec![Blocker::NotMerged]) };
        let merged = self.pull_request.as_ref().filter(|pr| pr.head == merge.head);
        let mut found = match merged.map(|pr| self.merge_of(pr, &merge.by)) {
            Some(Gate::Allowed) => Vec::new(),
            Some(Gate::Blocked(blockers)) => blockers,
            Some(Gate::Escalate(_)) | None => vec![Blocker::MergeNotAccepted],
        };
        match self.after_merge(merge) {
            Ok(None) if found.is_empty() => return Completion::Complete,
            Ok(None) => {}
            Ok(Some(failure)) => return Completion::CorrectivePullRequest(failure),
            Err(blocker) => {
                // Once the validator has finished its test only the deployment
                // is waited for, and that takes no person
                let tested = self.tested(merge).is_ok();
                if let Some(lost) =
                    self.lost(&merge.head, Step::DeliveryTest).filter(|_| !tested)
                {
                    return Completion::Escalate(lost);
                }
                found.push(blocker);
            }
        }
        Completion::Open(found)
    }

    /// What became of `merge`: it works, it failed, or it is not known yet. A
    /// failure of another commit or in another environment says nothing of it.
    fn after_merge(&self, merge: &Merge) -> Result<Option<Failure>, Blocker> {
        let deployment = self.deployment.as_ref().ok_or(Blocker::NotDeployed)?;
        if !self.first_run_of(merge, &deployment.environment, &deployment.commit) {
            return Err(Blocker::DeploymentMismatch);
        }
        match deployment.outcome {
            Outcome::Pending => Err(Blocker::DeploymentPending),
            Outcome::Failed => Ok(Some(Failure::Deployment)),
            Outcome::Passed => self.tested(merge),
        }
    }

    /// What the finished test of `merge` says, whatever is known of the
    /// deployment it ran on
    fn tested(&self, merge: &Merge) -> Result<Option<Failure>, Blocker> {
        let test = self.delivery_test.as_ref().ok_or(Blocker::NotTested)?;
        let by_validator =
            |round: &Round| round.commit == merge.head && round.session == test.session;
        if !self.rounds.iter().any(by_validator) {
            return Err(Blocker::TestByOther);
        }
        if !self.first_run_of(merge, &test.environment, &test.commit) {
            return Err(Blocker::TestMismatch);
        }
        match test.outcome {
            Outcome::Pending => Err(Blocker::TestPending),
            Outcome::Failed => Ok(Some(Failure::DeliveryTest)),
            Outcome::Passed => Ok(None),
        }
    }

    fn first_run_of(&self, merge: &Merge, environment: &str, commit: &Commit) -> bool {
        environment == self.assignment.first_environment && *commit == merge.commit
    }

    fn authority(&self, action: Action, actor: &Session, role: &Session) -> Vec<Blocker> {
        let mut found = Vec::new();
        if actor != role {
            found.push(Blocker::WrongActor);
        }
        match &self.delegation {
            None => found.push(Blocker::NoDelegation),
            Some(grant) => {
                if grant.by != Grantor::Human {
                    found.push(Blocker::NotDelegatedByHuman);
                }
                if grant.repository != self.assignment.repository
                    || grant.issue != self.assignment.issue
                    || !grant.actions.contains(&action)
                {
                    found.push(Blocker::OutsideDelegation);
                }
            }
        }
        found
    }

    fn repository(&self, repository: &str) -> Option<Blocker> {
        (repository != self.assignment.repository).then_some(Blocker::WrongRepository)
    }

    fn branch(&self, branch: &str) -> Option<Blocker> {
        (branch != self.assignment.branch).then_some(Blocker::WrongBranch)
    }

    fn target(&self, pr: &PullRequest) -> Vec<Blocker> {
        let base = (pr.base != self.assignment.base).then_some(Blocker::WrongBase);
        let found = [self.repository(&pr.repository), self.branch(&pr.branch), base];
        found.into_iter().flatten().collect()
    }

    fn local_check(&self, commit: &Commit) -> Option<Blocker> {
        let Some(check) = &self.local_check else { return Some(Blocker::NoLocalCheck) };
        if check.session != self.assignment.engineer {
            Some(Blocker::LocalCheckByOther)
        } else if check.commit != *commit {
            Some(Blocker::LocalCheckStale)
        } else if (check.build, check.tests) != (Outcome::Passed, Outcome::Passed) {
            Some(Blocker::LocalCheckNotPassed)
        } else {
            None
        }
    }

    fn open_pull_request(&self) -> Result<&PullRequest, Blocker> {
        let pr = self.pull_request.as_ref().ok_or(Blocker::NoPullRequest)?;
        if pr.open {
            Ok(pr)
        } else {
            Err(Blocker::PullRequestClosed)
        }
    }

    /// The sessions of all rounds, and of the `next` one when it is asked about
    fn validators(&self, next: Option<(&Session, &Commit)>) -> Vec<Blocker> {
        let Assignment { engineer, supervisor, .. } = &self.assignment;
        let rounds = self.rounds.iter().map(|round| (&round.session, &round.commit));
        let used: Vec<_> = rounds.chain(next).collect();
        let mut found = Vec::new();
        if used.iter().any(|(session, _)| *session == engineer || *session == supervisor) {
            found.push(Blocker::ValidatorNotIndependent);
        }
        let any_two = |clash: fn(bool, bool) -> bool| {
            used.iter().any(|(session, head)| {
                used.iter().any(|(other, commit)| clash(session == other, head == commit))
            })
        };
        if any_two(|same_session, same_head| same_session && !same_head) {
            found.push(Blocker::ValidatorNotFresh);
        }
        if any_two(|same_session, same_head| !same_session && same_head) {
            found.push(Blocker::HeadHasOtherValidator);
        }
        found
    }

    /// The validator of `head`, if it is gone, with what its last round there
    /// did not end, or else the step that comes `next`
    fn lost(&self, head: &Commit, next: Step) -> Option<Escalation> {
        let rounds = self.rounds.iter().filter(|round| round.commit == *head);
        let round = rounds.max_by_key(|round| round.number)?;
        let missing = if round.review == Outcome::Pending {
            Step::Review
        } else if round.validation == Outcome::Pending {
            Step::Validation
        } else {
            next
        };
        self.lost_validators.contains(&round.session).then(|| Escalation::ValidatorLost {
            head: head.clone(),
            validator: round.session.clone(),
            missing,
        })
    }

    /// A round under way whose validator is gone, on whatever head. It stops the
    /// delivery until it is recorded as failed.
    fn lost_in_round(&self, reviews: &Reviews) -> Option<Escalation> {
        let round = reviews.latest.filter(|_| !reviews.pending().is_empty())?;
        self.lost(&round.commit, Step::Review)
    }

    fn reviews(&self) -> Result<Reviews<'_>, Blocker> {
        let mut rounds = BTreeMap::new();
        for round in &self.rounds {
            if rounds.insert(round.number, round).is_some_and(|known| known != round) {
                return Err(Blocker::RoundsInconsistent);
            }
        }
        if !rounds.keys().copied().eq(1..=rounds.len()) {
            return Err(Blocker::RoundsInconsistent);
        }
        let mut reviews = Reviews {
            latest: None,
            open: BTreeMap::new(),
            count: rounds.len(),
            max: self.assignment.max_rounds,
        };
        for round in rounds.into_values() {
            if !reviews.pending().is_empty() {
                return Err(Blocker::RoundsInconsistent);
            }
            for (id, finding) in &round.findings {
                match finding {
                    Finding::Open(severity) => {
                        let gravest = reviews.open.entry(id).or_insert(*severity);
                        *gravest = (*gravest).min(*severity);
                    }
                    Finding::Resolved => {
                        reviews.open.remove(id.as_str());
                    }
                }
            }
            reviews.latest = Some(round);
        }
        Ok(reviews)
    }

    fn follow_ups(&self, reviews: &Reviews) -> Vec<Blocker> {
        let minor = reviews.open.iter().filter(|(_, severity)| **severity == Severity::P3);
        minor
            .filter(|(id, _)| self.follow_ups.get(**id).is_none_or(|issue| issue.trim().is_empty()))
            .map(|(id, _)| Blocker::FollowUpMissing((*id).to_owned()))
            .collect()
    }

    fn ci(&self, head: &Commit) -> Vec<Blocker> {
        let state = |name: &String| {
            let run = self.ci.iter().rev().find(|run| run.name == *name && run.commit == *head);
            match run.map(|run| run.outcome) {
                None => Some(Blocker::CiMissing(name.clone())),
                Some(Outcome::Passed) => None,
                Some(outcome) => Some(Blocker::CiNotPassed(name.clone(), outcome)),
            }
        };
        self.assignment.required_ci.iter().flatten().filter_map(state).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Outcome::{Failed, Passed, Pending};

    const USED_UP: Gate = Gate::Escalate(Escalation::RoundsUsedUp);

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

    fn blocked(blockers: &[Blocker]) -> Gate {
        Gate::Blocked(blockers.to_vec())
    }

    fn open(blocker: Blocker) -> Completion {
        Completion::Open(vec![blocker])
    }

    /// The validator of `head` is gone
    fn lost(head: char, missing: Step) -> Escalation {
        Escalation::ValidatorLost { head: commit(head), validator: validator(head), missing }
    }

    /// By the one validator of that head
    fn round(
        number: usize,
        head: char,
        validation: Outcome,
        findings: &[(&str, Finding)],
    ) -> Round {
        Round {
            number,
            session: validator(head),
            commit: commit(head),
            review: Passed,
            validation,
            findings: findings.iter().map(|(id, f)| ((*id).to_owned(), *f)).collect(),
        }
    }

    /// Head `a`, reviewed in one round and ready to merge
    fn ready() -> Delivery {
        Delivery {
            assignment: Assignment {
                repository: "lambda-house/agent-mcr".into(),
                issue: "MCR-482".into(),
                branch: "mcr-482".into(),
                base: "main".into(),
                engineer: session("engineer"),
                supervisor: session("supervisor"),
                max_rounds: 4,
                required_ci: Some(["check".to_owned()].into()),
                first_environment: "dev".into(),
            },
            delegation: Some(Delegation {
                by: Grantor::Human,
                repository: "lambda-house/agent-mcr".into(),
                issue: "MCR-482".into(),
                actions: [Action::Push, Action::OpenPullRequest, Action::Merge].into(),
            }),
            local_check: Some(LocalCheck {
                session: session("engineer"),
                commit: commit('a'),
                build: Passed,
                tests: Passed,
            }),
            pull_request: Some(PullRequest {
                repository: "lambda-house/agent-mcr".into(),
                branch: "mcr-482".into(),
                base: "main".into(),
                head: commit('a'),
                open: true,
            }),
            rounds: vec![round(1, 'a', Passed, &[])],
            follow_ups: BTreeMap::new(),
            ci: vec![CiRun { name: "check".into(), commit: commit('a'), outcome: Passed }],
            merge: None,
            deployment: None,
            delivery_test: None,
            lost_validators: Vec::new(),
        }
    }

    /// `ready`, merged as `e`, deployed and tested
    fn delivered() -> Delivery {
        let mut d = ready();
        d.pull_request.as_mut().unwrap().open = false;
        d.merge = Some(Merge {
            by: session("supervisor"),
            head: commit('a'),
            commit: commit('e'),
        });
        d.deployment =
            Some(Deployment { environment: "dev".into(), commit: commit('e'), outcome: Passed });
        d.delivery_test = Some(DeliveryTest {
            session: validator('a'),
            environment: "dev".into(),
            commit: commit('e'),
            outcome: Passed,
        });
        d
    }

    fn push(d: &Delivery) -> Gate {
        d.may_push(&session("engineer"), "lambda-house/agent-mcr", "mcr-482", &commit('a'))
    }

    fn start_round(d: &Delivery) -> Gate {
        d.may_start_round(&validator('a'))
    }

    fn merge(d: &Delivery) -> Gate {
        d.may_merge(&session("supervisor"))
    }

    #[test]
    fn a_complete_delivery_passes_every_gate() {
        let d = ready();
        assert_eq!(push(&d), Gate::Allowed);
        let pr = d.pull_request.clone().unwrap();
        assert_eq!(d.may_open_pull_request(&session("engineer"), &pr), Gate::Allowed);
        assert_eq!(start_round(&d), Gate::Allowed);
        assert_eq!(merge(&d), Gate::Allowed);
        assert_eq!(d.completion(), open(Blocker::NotMerged));
        assert_eq!(delivered().completion(), Completion::Complete);
    }

    #[test]
    fn only_a_full_commit_id_is_one() {
        assert!(Commit::parse(&"0f".repeat(20)).is_some());
        assert!(Commit::parse(&"0f".repeat(32)).is_some());
        for id in ["", "b15b8fe", &"0F".repeat(20), &"0g".repeat(20), &"0".repeat(41)] {
            assert!(Commit::parse(id).is_none(), "{id}");
        }
    }

    #[test]
    fn each_action_needs_a_persons_grant_for_this_issue_and_repository() {
        let all = |d: &Delivery| {
            let pr = d.pull_request.clone().unwrap();
            [push(d), d.may_open_pull_request(&session("engineer"), &pr), merge(d)]
        };
        let with = |change: fn(&mut Delegation)| {
            let mut d = ready();
            change(d.delegation.as_mut().unwrap());
            all(&d)
        };
        let mut none = ready();
        none.delegation = None;
        let each = |blocker: Blocker| [(); 3].map(|()| blocked(std::slice::from_ref(&blocker)));
        assert_eq!(all(&none), each(Blocker::NoDelegation));
        assert_eq!(with(|g| g.by = Grantor::Agent), each(Blocker::NotDelegatedByHuman));
        assert_eq!(with(|g| g.issue = "MCR-501".into()), each(Blocker::OutsideDelegation));
        assert_eq!(with(|g| g.repository = "other/repo".into()), each(Blocker::OutsideDelegation));
        assert_eq!(
            with(|g| g.actions = [Action::Push].into()),
            [
                Gate::Allowed,
                blocked(&[Blocker::OutsideDelegation]),
                blocked(&[Blocker::OutsideDelegation])
            ]
        );
    }

    #[test]
    fn each_step_belongs_to_one_role() {
        let d = ready();
        let pr = d.pull_request.clone().unwrap();
        let wrong = blocked(&[Blocker::WrongActor]);
        let repository = "lambda-house/agent-mcr";
        assert_eq!(d.may_push(&session("supervisor"), repository, "mcr-482", &commit('a')), wrong);
        assert_eq!(d.may_open_pull_request(&session("supervisor"), &pr), wrong);
        assert_eq!(d.may_merge(&session("engineer")), wrong);
        assert_eq!(d.may_merge(&validator('a')), wrong);
    }

    #[test]
    fn a_push_needs_the_engineers_passed_check_of_that_commit() {
        let with = |change: fn(&mut LocalCheck)| {
            let mut d = ready();
            change(d.local_check.as_mut().unwrap());
            push(&d)
        };
        let mut none = ready();
        none.local_check = None;
        assert_eq!(push(&none), blocked(&[Blocker::NoLocalCheck]));
        assert_eq!(with(|c| c.commit = commit('b')), blocked(&[Blocker::LocalCheckStale]));
        assert_eq!(with(|c| c.build = Failed), blocked(&[Blocker::LocalCheckNotPassed]));
        assert_eq!(with(|c| c.tests = Pending), blocked(&[Blocker::LocalCheckNotPassed]));
        assert_eq!(
            with(|c| c.session = validator('a')),
            blocked(&[Blocker::LocalCheckByOther])
        );
    }

    #[test]
    fn work_goes_to_the_assigned_branch_and_base_only() {
        let mut d = ready();
        let push_to = |repository, branch| {
            ready().may_push(&session("engineer"), repository, branch, &commit('a'))
        };
        assert_eq!(push_to("lambda-house/agent-mcr", "main"), blocked(&[Blocker::WrongBranch]));
        assert_eq!(push_to("other/repo", "mcr-482"), blocked(&[Blocker::WrongRepository]));

        let mut pr = d.pull_request.clone().unwrap();
        pr.repository = "other/repo".into();
        pr.branch = "mcr-501".into();
        pr.base = "mcr-481".into();
        let wrong = [Blocker::WrongRepository, Blocker::WrongBranch, Blocker::WrongBase];
        assert_eq!(d.may_open_pull_request(&session("engineer"), &pr), blocked(&wrong));
        d.pull_request = Some(pr);
        assert_eq!(start_round(&d), blocked(&wrong));
        assert_eq!(merge(&d), blocked(&wrong));
    }

    #[test]
    fn an_assignment_that_makes_no_sense_passes_no_gate() {
        type Change = fn(&mut Assignment);
        let cases: [(&'static str, Change); 13] = [
            ("repository", |a| a.repository.clear()),
            ("issue", |a| a.issue = " ".into()),
            ("branch", |a| a.branch.clear()),
            ("branch", |a| a.branch = a.base.clone()),
            ("base", |a| a.base.clear()),
            ("engineer", |a| a.engineer = session("")),
            ("supervisor", |a| a.supervisor = session(" ")),
            ("supervisor", |a| a.supervisor = a.engineer.clone()),
            ("max_rounds", |a| a.max_rounds = 0),
            ("required_ci", |a| a.required_ci = Some(BTreeSet::new())),
            ("required_ci", |a| a.required_ci = Some(["check".into(), " ".into()].into())),
            ("first_environment", |a| a.first_environment.clear()),
            ("first_environment", |a| a.first_environment = "\t".into()),
        ];
        for (field, change) in cases {
            let mut d = ready();
            change(&mut d.assignment);
            let pr = d.pull_request.clone().unwrap();
            let invalid = blocked(&[Blocker::AssignmentInvalid(field)]);
            assert_eq!(push(&d), invalid);
            assert_eq!(d.may_open_pull_request(&session("engineer"), &pr), invalid);
            assert_eq!(start_round(&d), invalid);
            assert_eq!(merge(&d), invalid);
            let merged = Delivery { assignment: d.assignment, ..delivered() };
            assert_eq!(merged.completion(), open(Blocker::AssignmentInvalid(field)));
        }
    }

    #[test]
    fn an_assigned_branch_has_one_spelling() {
        let field = Blocker::AssignmentInvalid;
        for (branch, base, invalid) in [
            // The base under another name is still the base
            ("refs/heads/main", "main", vec![field("branch")]),
            ("heads/main", "main", vec![field("branch")]),
            ("main", "refs/heads/main", vec![field("base")]),
            ("main", "heads/main", vec![field("base")]),
            ("refs/heads/main", "refs/heads/main", vec![field("branch"), field("base")]),
            // And another branch is named the same way
            ("refs/heads/feature/foo", "main", vec![field("branch")]),
            ("refs/remotes/origin/foo", "main", vec![field("branch")]),
        ] {
            let mut d = ready();
            d.assignment.branch = branch.into();
            d.assignment.base = base.into();
            let pr = d.pull_request.as_mut().unwrap();
            pr.branch = branch.into();
            pr.base = base.into();
            let pr = pr.clone();
            let engineer = session("engineer");
            let invalid = blocked(&invalid);
            let push = d.may_push(&engineer, "lambda-house/agent-mcr", branch, &commit('a'));
            assert_eq!(push, invalid, "{branch} to {base}");
            assert_eq!(d.may_open_pull_request(&engineer, &pr), invalid, "{branch} to {base}");
            assert_eq!(start_round(&d), invalid, "{branch} to {base}");
            assert_eq!(merge(&d), invalid, "{branch} to {base}");
        }
    }

    #[test]
    fn a_push_or_pull_request_names_its_branches_as_the_assignment_does() {
        let engineer = session("engineer");
        let repository = "lambda-house/agent-mcr";
        // `refs` and `heads` only count where Git reads them, at the start
        for name in ["feature/foo", "feature/refs/heads/foo", "headstart/foo"] {
            let mut d = ready();
            d.assignment.branch = name.into();
            d.pull_request.as_mut().unwrap().branch = name.into();
            let pr = d.pull_request.clone().unwrap();
            assert_eq!(d.may_push(&engineer, repository, name, &commit('a')), Gate::Allowed);
            assert_eq!(d.may_open_pull_request(&engineer, &pr), Gate::Allowed);
            assert_eq!(start_round(&d), Gate::Allowed);
            assert_eq!(merge(&d), Gate::Allowed);

            for prefix in ["refs/heads/", "heads/"] {
                for pushed in [name, "main"] {
                    let alias = format!("{prefix}{pushed}");
                    let push = d.may_push(&engineer, repository, &alias, &commit('a'));
                    assert_eq!(push, blocked(&[Blocker::WrongBranch]));
                }
                let alias = PullRequest {
                    branch: format!("{prefix}{name}"),
                    base: format!("{prefix}main"),
                    ..pr.clone()
                };
                let wrong = blocked(&[Blocker::WrongBranch, Blocker::WrongBase]);
                assert_eq!(d.may_open_pull_request(&engineer, &alias), wrong);
                let d = Delivery { pull_request: Some(alias), ..d.clone() };
                assert_eq!(start_round(&d), wrong);
                assert_eq!(merge(&d), wrong);
            }
        }
    }

    #[test]
    fn a_new_head_makes_all_earlier_evidence_stale() {
        let mut d = ready();
        d.pull_request.as_mut().unwrap().head = commit('b');
        let stale = [
            Blocker::LocalCheckStale,
            Blocker::ReviewStale,
            Blocker::CiMissing("check".into()),
        ];
        assert_eq!(merge(&d), blocked(&stale));
    }

    #[test]
    fn a_merge_needs_an_open_pull_request() {
        let mut d = ready();
        d.pull_request.as_mut().unwrap().open = false;
        assert_eq!(merge(&d), blocked(&[Blocker::PullRequestClosed]));
        assert_eq!(start_round(&d), blocked(&[Blocker::PullRequestClosed]));
        d.pull_request = None;
        assert_eq!(merge(&d), blocked(&[Blocker::NoPullRequest]));
    }

    #[test]
    fn a_merge_needs_both_review_and_validation() {
        let mut d = ready();
        d.rounds[0].validation = Pending;
        assert_eq!(merge(&d), blocked(&[Blocker::ValidationNotPassed(Pending)]));
        assert_eq!(start_round(&d), blocked(&[Blocker::ValidationNotPassed(Pending)]));
        d.rounds[0].validation = Passed;
        d.rounds[0].review = Failed;
        assert_eq!(merge(&d), blocked(&[Blocker::ReviewNotPassed(Failed)]));
        d.rounds.clear();
        assert_eq!(merge(&d), blocked(&[Blocker::NotReviewed]));
    }

    #[test]
    fn a_later_round_on_the_same_head_replaces_an_earlier_pass() {
        let mut d = ready();
        d.rounds.push(round(2, 'a', Failed, &[]));
        assert_eq!(merge(&d), blocked(&[Blocker::ValidationNotPassed(Failed)]));
    }

    #[test]
    fn a_validator_is_neither_engineer_nor_supervisor() {
        let blocker = blocked(&[Blocker::ValidatorNotIndependent]);
        for role in ["engineer", "supervisor"] {
            let mut d = ready();
            d.rounds[0].session = session(role);
            assert_eq!(merge(&d), blocker, "{role}");
            d.rounds.clear();
            assert_eq!(d.may_start_round(&session(role)), blocker, "{role}");
        }
    }

    #[test]
    fn each_new_head_gets_a_fresh_validator() {
        let stale = blocked(&[Blocker::ValidatorNotFresh]);
        let mut d = ready();
        d.rounds = vec![round(1, 'b', Failed, &[])];
        assert_eq!(d.may_start_round(&validator('b')), stale);
        assert_eq!(start_round(&d), Gate::Allowed);

        d.rounds.push(round(2, 'a', Passed, &[]));
        assert_eq!(merge(&d), Gate::Allowed);
        d.rounds[1].session = validator('b');
        assert_eq!(merge(&d), stale);
    }

    #[test]
    fn one_validator_does_every_round_of_a_head() {
        let other = blocked(&[Blocker::HeadHasOtherValidator]);
        let mut d = ready();
        assert_eq!(start_round(&d), Gate::Allowed);
        assert_eq!(d.may_start_round(&session("second validator")), other);
        d.rounds.push(Round { session: session("second validator"), ..round(2, 'a', Passed, &[]) });
        assert_eq!(merge(&d), other);
    }

    #[test]
    fn p1_and_p2_stay_open_until_a_round_resolves_them() {
        for severity in [Severity::P1, Severity::P2] {
            let mut d = ready();
            d.rounds = vec![
                round(1, 'b', Passed, &[("f1", Finding::Open(severity))]),
                // Says nothing of f1, so f1 is still open
                round(2, 'a', Passed, &[]),
            ];
            // A filed issue does not settle a P1 or P2
            d.follow_ups.insert("f1".into(), "MCR-600".into());
            assert_eq!(merge(&d), blocked(&[Blocker::FindingOpen("f1".into())]));
            d.rounds.push(round(3, 'a', Passed, &[("f1", Finding::Resolved)]));
            assert_eq!(merge(&d), Gate::Allowed);
        }
    }

    #[test]
    fn a_p1_or_p2_called_minor_later_is_still_open() {
        let p3 = Finding::Open(Severity::P3);
        for severity in [Severity::P1, Severity::P2] {
            let mut d = ready();
            d.follow_ups.insert("f1".into(), "MCR-600".into());
            d.rounds = vec![
                round(1, 'b', Passed, &[("f1", Finding::Open(severity))]),
                round(2, 'a', Passed, &[("f1", p3)]),
            ];
            assert_eq!(merge(&d), blocked(&[Blocker::FindingOpen("f1".into())]));
            // Once resolved, the same id may come back as a minor one
            d.rounds[1].findings.insert("f1".into(), Finding::Resolved);
            d.rounds.push(round(3, 'a', Passed, &[("f1", p3)]));
            assert_eq!(merge(&d), Gate::Allowed);

            // And a minor one may turn out to be grave
            d.rounds.push(round(4, 'a', Passed, &[("f1", Finding::Open(severity))]));
            assert_eq!(merge(&d), USED_UP);
            d.assignment.max_rounds = 8;
            assert_eq!(merge(&d), blocked(&[Blocker::FindingOpen("f1".into())]));
        }
    }

    #[test]
    fn each_open_p3_needs_its_issue() {
        let mut d = ready();
        let p3 = Finding::Open(Severity::P3);
        d.rounds = vec![round(1, 'a', Passed, &[("f1", p3), ("f2", p3)])];
        d.follow_ups = [("f1".into(), "MCR-600".into()), ("f2".into(), " ".into())].into();
        assert_eq!(merge(&d), blocked(&[Blocker::FollowUpMissing("f2".into())]));
        d.follow_ups.insert("f2".into(), "MCR-601".into());
        assert_eq!(merge(&d), Gate::Allowed);
    }

    #[test]
    fn no_ci_needs_no_synthetic_pass_and_still_requires_validation() {
        let mut d = ready();
        d.ci.clear();
        d.assignment.required_ci = None;
        assert_eq!(merge(&d), Gate::Allowed);
        d.rounds.clear();
        assert_eq!(merge(&d), blocked(&[Blocker::NotReviewed]));
    }

    #[test]
    fn required_ci_must_pass_on_the_head() {
        let run = |digit, outcome| CiRun { name: "check".into(), commit: commit(digit), outcome };
        let with = |ci| {
            let mut d = ready();
            d.ci = ci;
            merge(&d)
        };
        let not_passed = |outcome| blocked(&[Blocker::CiNotPassed("check".into(), outcome)]);
        assert_eq!(with(vec![run('b', Passed)]), blocked(&[Blocker::CiMissing("check".into())]));
        assert_eq!(with(vec![run('a', Pending)]), not_passed(Pending));
        assert_eq!(with(vec![run('a', Passed), run('a', Failed)]), not_passed(Failed));
        assert_eq!(with(vec![run('a', Failed), run('a', Passed)]), Gate::Allowed);
    }

    /// `count` rounds, each on another head by another validator
    fn rounds_before_a(count: usize, outcome: Outcome) -> Vec<Round> {
        let heads = ['b', 'c', 'd', 'e', 'f', '0', '1', '2'].into_iter().zip(1..=count);
        heads.map(|(head, number)| round(number, head, outcome, &[])).collect()
    }

    #[test]
    fn a_person_decides_when_the_rounds_are_used_up() {
        // The pilot's limit and the default of other units
        for max in [4, 8] {
            let mut d = ready();
            d.assignment.max_rounds = max;
            d.rounds = rounds_before_a(max - 1, Failed);
            // The same report again is the same round
            d.rounds.push(d.rounds[0].clone());
            assert_eq!(start_round(&d), Gate::Allowed, "{max}");

            // The last round may carry the merge, but there is none after it
            let last = d.rounds.len();
            d.rounds.push(round(max, 'a', Pending, &[]));
            let pending = blocked(&[Blocker::ValidationNotPassed(Pending)]);
            assert_eq!(start_round(&d), pending, "{max}");
            assert_eq!(merge(&d), pending, "{max}");
            d.rounds[last] = round(max, 'a', Passed, &[]);
            assert_eq!(merge(&d), Gate::Allowed, "{max}");
            assert_eq!(start_round(&d), USED_UP, "{max}");

            d.rounds[last] = round(max, 'a', Failed, &[]);
            assert_eq!(merge(&d), USED_UP, "{max}");
            assert_eq!(start_round(&d), USED_UP, "{max}");
        }
    }

    #[test]
    fn every_round_counts_whatever_became_of_it() {
        // A first round that passed, before its head was replaced
        let mut d = ready();
        d.rounds = rounds_before_a(4, Failed);
        d.rounds[0].validation = Passed;
        assert_eq!(start_round(&d), USED_UP);
        assert_eq!(merge(&d), USED_UP);
        // Four passes, and then a new head
        d.rounds = rounds_before_a(4, Passed);
        assert_eq!(start_round(&d), USED_UP);
        assert_eq!(merge(&d), USED_UP);
    }

    #[test]
    fn a_round_past_the_limit_accepts_nothing() {
        for outcome in [Passed, Failed] {
            let mut d = ready();
            d.rounds = rounds_before_a(4, outcome);
            d.rounds.push(round(5, 'a', Passed, &[]));
            assert_eq!(start_round(&d), USED_UP, "{outcome:?}");
            assert_eq!(merge(&d), USED_UP, "{outcome:?}");
            let merged = Delivery { rounds: d.rounds, ..delivered() };
            assert_eq!(merged.completion(), open(Blocker::MergeNotAccepted), "{outcome:?}");
        }
    }

    #[test]
    fn rounds_that_do_not_add_up_are_refused() {
        let inconsistent = blocked(&[Blocker::RoundsInconsistent]);
        let mut d = ready();
        d.rounds.push(round(1, 'a', Failed, &[]));
        assert_eq!(merge(&d), inconsistent);
        assert_eq!(start_round(&d), inconsistent);
        d.rounds = vec![round(1, 'b', Failed, &[]), round(3, 'a', Passed, &[])];
        assert_eq!(merge(&d), inconsistent);
        // The first round did not end, in its review or in its validation
        d.rounds = vec![round(1, 'b', Pending, &[]), round(2, 'a', Passed, &[])];
        assert_eq!(merge(&d), inconsistent);
        assert_eq!(start_round(&d), inconsistent);
        d.rounds[0].validation = Failed;
        assert_eq!(merge(&d), Gate::Allowed);
        d.rounds[0].review = Pending;
        assert_eq!(merge(&d), inconsistent);
    }

    #[test]
    fn a_delivery_stays_open_until_its_merge_is_deployed_and_tested() {
        let with = |change: fn(&mut Delivery)| {
            let mut d = delivered();
            change(&mut d);
            d.completion()
        };
        fn deployment(d: &mut Delivery) -> &mut Deployment {
            d.deployment.as_mut().unwrap()
        }
        fn test(d: &mut Delivery) -> &mut DeliveryTest {
            d.delivery_test.as_mut().unwrap()
        }
        assert_eq!(with(|d| d.deployment = None), open(Blocker::NotDeployed));
        assert_eq!(with(|d| deployment(d).outcome = Pending), open(Blocker::DeploymentPending));
        assert_eq!(
            with(|d| deployment(d).environment = "staging".into()),
            open(Blocker::DeploymentMismatch)
        );
        // The merged head is not the merge commit, and its failure is not the merge's
        assert_eq!(
            with(|d| {
                deployment(d).commit = commit('a');
                deployment(d).outcome = Failed;
            }),
            open(Blocker::DeploymentMismatch)
        );
        assert_eq!(with(|d| d.delivery_test = None), open(Blocker::NotTested));
        assert_eq!(with(|d| test(d).outcome = Pending), open(Blocker::TestPending));
        assert_eq!(with(|d| test(d).commit = commit('a')), open(Blocker::TestMismatch));
        assert_eq!(with(|d| test(d).environment = "staging".into()), open(Blocker::TestMismatch));
        assert_eq!(with(|d| test(d).session = session("engineer")), open(Blocker::TestByOther));
        assert_eq!(
            with(|d| d.merge.as_mut().unwrap().head = commit('b')),
            Completion::Open(vec![Blocker::MergeNotAccepted, Blocker::TestByOther])
        );
    }

    #[test]
    fn a_merge_the_gate_would_refuse_completes_nothing() {
        let with = |change: fn(&mut Delivery)| {
            let mut d = delivered();
            change(&mut d);
            d.completion()
        };
        let ci = |outcome| open(Blocker::CiNotPassed("check".into(), outcome));
        assert_eq!(with(|d| d.ci[0].outcome = Failed), ci(Failed));
        assert_eq!(with(|d| d.ci[0].outcome = Pending), ci(Pending));
        assert_eq!(with(|d| d.ci.clear()), open(Blocker::CiMissing("check".into())));
        assert_eq!(with(|d| d.local_check = None), open(Blocker::NoLocalCheck));
        assert_eq!(with(|d| d.delegation = None), open(Blocker::NoDelegation));
        assert_eq!(with(|d| d.pull_request = None), open(Blocker::MergeNotAccepted));
        assert_eq!(
            with(|d| d.merge.as_mut().unwrap().by = session("engineer")),
            open(Blocker::WrongActor)
        );
        let p3 = |d: &mut Delivery| {
            d.rounds[0].findings.insert("f1".into(), Finding::Open(Severity::P3));
        };
        assert_eq!(with(p3), open(Blocker::FollowUpMissing("f1".into())));
    }

    #[test]
    fn the_validator_of_the_merged_head_tests_the_delivery() {
        let mut d = delivered();
        d.rounds = vec![round(1, 'b', Failed, &[]), round(2, 'a', Passed, &[])];
        assert_eq!(d.completion(), Completion::Complete);
        for outcome in [Passed, Failed] {
            let test = d.delivery_test.as_mut().unwrap();
            test.session = validator('b');
            test.outcome = outcome;
            assert_eq!(d.completion(), open(Blocker::TestByOther));
        }
    }

    #[test]
    fn a_failure_after_the_merge_goes_through_a_corrective_pull_request() {
        let mut d = delivered();
        d.deployment.as_mut().unwrap().outcome = Failed;
        assert_eq!(d.completion(), Completion::CorrectivePullRequest(Failure::Deployment));
        d.deployment.as_mut().unwrap().outcome = Passed;
        d.delivery_test.as_mut().unwrap().outcome = Failed;
        assert_eq!(d.completion(), Completion::CorrectivePullRequest(Failure::DeliveryTest));

        // The correction passes the same gates, and its merge is tested anew
        d.pull_request = Some(PullRequest { head: commit('b'), ..ready().pull_request.unwrap() });
        assert_ne!(merge(&d), Gate::Allowed);
        d.local_check.as_mut().unwrap().commit = commit('b');
        d.rounds.push(round(2, 'b', Passed, &[]));
        d.ci.push(CiRun { name: "check".into(), commit: commit('b'), outcome: Passed });
        assert_eq!(merge(&d), Gate::Allowed);
        let merged = d.merge.as_mut().unwrap();
        merged.head = commit('b');
        merged.commit = commit('f');
        assert_eq!(d.completion(), open(Blocker::DeploymentMismatch));
        d.deployment.as_mut().unwrap().commit = commit('f');
        assert_eq!(d.completion(), open(Blocker::TestByOther));
        d.delivery_test = Some(DeliveryTest {
            session: validator('b'),
            environment: "dev".into(),
            commit: commit('f'),
            outcome: Passed,
        });
        assert_eq!(d.completion(), Completion::Complete);
    }

    #[test]
    fn a_validator_lost_during_its_round_needs_a_person() {
        for (review, validation, missing) in [
            (Pending, Pending, Step::Review),
            (Passed, Pending, Step::Validation),
            (Failed, Pending, Step::Validation),
            (Pending, Passed, Step::Review),
        ] {
            let mut d = ready();
            d.rounds[0].review = review;
            d.rounds[0].validation = validation;
            // Under way: no reason to leave the normal wait
            assert!(matches!(start_round(&d), Gate::Blocked(_)));
            assert!(matches!(merge(&d), Gate::Blocked(_)));

            d.lost_validators.push(validator('a'));
            let escalate = Gate::Escalate(lost('a', missing));
            assert_eq!(start_round(&d), escalate);
            assert_eq!(d.may_start_round(&session("another")), escalate);
            assert_eq!(merge(&d), escalate);

            // A new head does not end the round, nor does the last one allowed
            d.pull_request.as_mut().unwrap().head = commit('b');
            d.assignment.max_rounds = 1;
            assert_eq!(d.may_start_round(&validator('b')), escalate);
            assert_eq!(merge(&d), escalate);
        }
    }

    #[test]
    fn a_lost_validator_is_not_replaced_on_its_head() {
        for outcome in [Passed, Failed] {
            let mut d = ready();
            d.rounds = vec![round(1, 'a', outcome, &[])];
            d.lost_validators.push(validator('a'));
            let escalate = Gate::Escalate(lost('a', Step::Review));
            assert_eq!(start_round(&d), escalate);
            assert_eq!(d.may_start_round(&session("another")), escalate);

            // Also when a round of another session got into the record
            d.rounds.push(Round { session: session("another"), ..round(2, 'a', Passed, &[]) });
            assert_eq!(merge(&d), blocked(&[Blocker::HeadHasOtherValidator]));
        }
    }

    #[test]
    fn a_validator_lost_on_an_earlier_head_does_not_stop_the_next_one() {
        let mut d = ready();
        d.lost_validators.push(validator('b'));
        // Its round was given up
        let given_up = Round { review: Failed, ..round(1, 'b', Failed, &[]) };
        d.rounds = vec![given_up];
        assert_eq!(start_round(&d), Gate::Allowed);
        d.rounds.push(round(2, 'a', Passed, &[]));
        assert_eq!(merge(&d), Gate::Allowed);
        let Delivery { rounds, lost_validators, .. } = d;
        let merged = Delivery { rounds, lost_validators, ..delivered() };
        assert_eq!(merged.completion(), Completion::Complete);
    }

    #[test]
    fn a_session_that_is_gone_starts_no_round() {
        let mut d = ready();
        d.rounds.clear();
        d.lost_validators.push(validator('a'));
        assert_eq!(start_round(&d), blocked(&[Blocker::ValidatorGone]));
        assert_eq!(d.may_start_round(&session("another")), Gate::Allowed);
    }

    #[test]
    fn a_validator_lost_before_the_merge_cannot_test_it() {
        let mut d = ready();
        d.lost_validators.push(validator('a'));
        assert_eq!(merge(&d), Gate::Escalate(lost('a', Step::DeliveryTest)));
        // Known now, whatever else is still missing
        d.ci.clear();
        assert_eq!(merge(&d), Gate::Escalate(lost('a', Step::DeliveryTest)));

        // A refused head gets a new commit and validator: nothing is stuck
        d = ready();
        d.lost_validators.push(validator('a'));
        d.rounds = vec![round(1, 'a', Failed, &[])];
        assert_eq!(merge(&d), blocked(&[Blocker::ValidationNotPassed(Failed)]));
        // A push of that new commit neither
        assert_eq!(push(&d), Gate::Allowed);
    }

    #[test]
    fn a_validator_lost_before_its_delivery_test_needs_a_person() {
        type Change = fn(&mut Delivery);
        let cases: [(Change, Blocker); 6] = [
            (|d| (d.deployment, d.delivery_test) = (None, None), Blocker::NotDeployed),
            (
                |d| {
                    d.deployment.as_mut().unwrap().outcome = Pending;
                    d.delivery_test.as_mut().unwrap().outcome = Pending;
                },
                Blocker::DeploymentPending,
            ),
            (|d| d.delivery_test = None, Blocker::NotTested),
            (|d| d.delivery_test.as_mut().unwrap().outcome = Pending, Blocker::TestPending),
            // Evidence of another commit or by another session is none
            (|d| d.delivery_test.as_mut().unwrap().commit = commit('f'), Blocker::TestMismatch),
            (|d| d.delivery_test.as_mut().unwrap().session = validator('b'), Blocker::TestByOther),
        ];
        for (change, waiting) in cases {
            let mut d = delivered();
            change(&mut d);
            assert_eq!(d.completion(), open(waiting));
            d.lost_validators.push(validator('a'));
            let escalate = Completion::Escalate(lost('a', Step::DeliveryTest));
            assert_eq!(d.completion(), escalate);
        }
    }

    #[test]
    fn what_a_lost_validator_finished_stands() {
        let mut d = delivered();
        d.lost_validators.push(validator('a'));
        assert_eq!(d.completion(), Completion::Complete);
        // Its failed test, and a failed deployment, which needs no test
        d.delivery_test.as_mut().unwrap().outcome = Failed;
        assert_eq!(d.completion(), Completion::CorrectivePullRequest(Failure::DeliveryTest));
        d.delivery_test = None;
        d.deployment.as_mut().unwrap().outcome = Failed;
        assert_eq!(d.completion(), Completion::CorrectivePullRequest(Failure::Deployment));
    }

    #[test]
    fn a_finished_test_waits_for_its_deployment_after_its_validator_is_gone() {
        type Change = fn(&mut Delivery);
        fn deployment(d: &mut Delivery) -> &mut Deployment {
            d.deployment.as_mut().unwrap()
        }
        fn test(d: &mut Delivery) -> &mut DeliveryTest {
            d.delivery_test.as_mut().unwrap()
        }
        let not_known: [(Change, Blocker); 4] = [
            (|d| d.deployment = None, Blocker::NotDeployed),
            (|d| deployment(d).outcome = Pending, Blocker::DeploymentPending),
            (|d| deployment(d).commit = commit('d'), Blocker::DeploymentMismatch),
            (|d| deployment(d).environment = "prod".into(), Blocker::DeploymentMismatch),
        ];
        let not_a_test: [Change; 5] = [
            |d| d.delivery_test = None,
            |d| test(d).outcome = Pending,
            |d| test(d).commit = commit('d'),
            |d| test(d).environment = "prod".into(),
            |d| test(d).session = session("another"),
        ];
        let failed = Completion::CorrectivePullRequest(Failure::DeliveryTest);
        for (change, waiting) in not_known {
            for (outcome, end) in [(Passed, Completion::Complete), (Failed, failed.clone())] {
                let mut d = delivered();
                d.lost_validators.push(validator('a'));
                test(&mut d).outcome = outcome;
                change(&mut d);
                assert_eq!(d.completion(), open(waiting.clone()));
                // The late record decides, with the test as it was left
                d.deployment = delivered().deployment;
                assert_eq!(d.completion(), end);
                deployment(&mut d).outcome = Failed;
                let undeployed = Completion::CorrectivePullRequest(Failure::Deployment);
                assert_eq!(d.completion(), undeployed);
            }
            for left in not_a_test {
                let mut d = delivered();
                d.lost_validators.push(validator('a'));
                change(&mut d);
                left(&mut d);
                let escalate = Completion::Escalate(lost('a', Step::DeliveryTest));
                assert_eq!(d.completion(), escalate);
            }
        }
    }
}
