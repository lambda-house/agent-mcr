//! The unit definition (MCR-501): one portable YAML file that says which
//! roles work together on an issue, what each is told and what it asks to be
//! allowed. `spec` is what a `units.<name>` entry of `roles.yaml` will hold
//! (design D19); the file wraps one such entry with its name and version.
//!
//! A definition only asks. Whether it was approved, for which repository and
//! by whom is kept by each installation and has no field here, and neither
//! has a command or a credential. What no unit may do (force push, a direct
//! write to main, release, deploy) has no word in `Action`, so a file cannot
//! ask for it.

use crate::secret_shape::looks_secret;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Debug;

/// The unit the app ships
pub const FEATURE_DELIVERY: &str = include_str!("feature-delivery.yaml");

const MAX_FILE: usize = 256 * 1024;
const MAX_MEMBERS: usize = 16;
const MAX_SESSIONS: u32 = 12;
const MAX_ROUNDS: u32 = 30;
const MAX_SKILLS: usize = 64;
const MAX_SKILL_TEXT: usize = 64 * 1024;

/// Enums written in the file as kebab-case words; any other word is refused
macro_rules! words {
    ($($(#[$about:meta])* $name:ident { $($(#[$meta:meta])* $word:ident),+ $(,)? })+) => {$(
        $(#[$about])*
        #[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { $($(#[$meta])* $word),+ }
    )+};
}

words! {
    /// The format's version: a file of another version is refused, never guessed at
    ApiVersion { #[serde(rename = "agent-mcr/v1alpha1")] V1Alpha1 }
    Kind { #[serde(rename = "Unit")] Unit }
    /// The agent every member runs on
    Agent { Claude }
    /// What an installation binds before a run. Names only: the build command
    /// and the environment's address stay on the installation
    Input { Issue, Repository, Base, LocalBuild, CiEnvironment }
    /// What starts a member's session
    Activation { RunStart, OnDemand, Harness, RunEnd }
    RelationType { Directs, Reviews, Observes }
    /// What a member asks to do without a prompt
    Action {
        AssignWork, RequestReview, FileFollowup, MergePr,
        EditWorktree, Build, Test, PushBranch, OpenPr, UpdatePr,
        RunChecks, TestCiEnvironment, PostVerdict,
        PostEvaluation,
        ReadDiff, ReadCi, InspectDeployment, ReadUsage, ReadRunOutcomes,
    }
    /// The unit acts with the operator's own rights, handed down; never more
    Rights { Delegated }
    Scope { AssignedIssueInBoundRepository }
    PushAfter { BuildAndTests }
    MergeForm { Merge, Squash, Rebase }
    Bar { Approve, NoP1P2 }
    Followups { File }
    Ci { All }
    AtMaxRounds { AskOperator }
    /// Each new head gets a new session of the one reviewer role, which is
    /// handed the earlier findings (owner, 16 Dec 2026, MCR-482)
    ReviewSession { FreshPerHead }
    /// A verdict, build or check counts only for the commit it was made on
    Evidence { PerHead }
    CompleteAfter { Merge, DeployedTests }
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    #[serde(rename = "apiVersion")]
    pub api_version: ApiVersion,
    pub kind: Kind,
    pub metadata: Metadata,
    pub spec: UnitSpec,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    pub name: String,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UnitSpec {
    pub label: String,
    pub summary: String,
    pub agent: Agent,
    pub inputs: Vec<Input>,
    pub members: IndexMap<String, Member>,
    pub relations: Vec<Relation>,
    pub delivery: Delivery,
    pub skills: IndexMap<String, Skill>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Member {
    /// A role of the installation's `roles.yaml`, by name
    pub role: String,
    pub activation: Activation,
    /// Sessions at once, not over the run: each new head has a new reviewer session
    pub max_sessions: u32,
    /// Names in the unit's own `skills`
    pub skills: Vec<String>,
    pub requests: Vec<Action>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Relation {
    pub from: String,
    #[serde(rename = "type")]
    pub kind: RelationType,
    pub to: Vec<String>,
}

/// The terms the unit asks to deliver under; every one is written out, none has a default
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub rights: Rights,
    pub scope: Scope,
    pub push_after: PushAfter,
    pub merge: MergeForm,
    pub bar: Bar,
    pub followups: Followups,
    pub ci: Ci,
    /// Verdicts in the run, the first included, whichever session gave them
    pub max_rounds: u32,
    pub at_max_rounds: AtMaxRounds,
    pub review_session: ReviewSession,
    pub evidence: Evidence,
    pub complete_after: CompleteAfter,
}

/// As a skill of `roles.yaml`
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Skill {
    pub description: String,
    pub text: String,
}

/// A member's part, which its relations give it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Director,
    Builder,
    Reviewer,
    Observer,
}

impl Part {
    fn activation(self) -> Activation {
        match self {
            Part::Director => Activation::RunStart,
            Part::Builder => Activation::OnDemand,
            Part::Reviewer => Activation::Harness,
            Part::Observer => Activation::RunEnd,
        }
    }
}

impl Action {
    /// The one part that may ask for it; none for what only reads
    fn part(self) -> Option<Part> {
        use Action::*;
        match self {
            AssignWork | RequestReview | FileFollowup | MergePr => Some(Part::Director),
            EditWorktree | Build | Test | PushBranch | OpenPr | UpdatePr => Some(Part::Builder),
            RunChecks | TestCiEnvironment | PostVerdict => Some(Part::Reviewer),
            PostEvaluation => Some(Part::Observer),
            ReadDiff | ReadCi | InspectDeployment | ReadUsage | ReadRunOutcomes => None,
        }
    }
}

/// What the check needs to know of a role on this installation
pub struct LocalRole<'a> {
    pub agent: &'a str,
    pub rules: Option<&'a str>,
    pub scratch_worktree: bool,
}

impl Definition {
    /// A file's text, read and checked by itself. The roles it names are
    /// `check_roles`' to look up
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_FILE {
            return Err(format!("larger than {} KB", MAX_FILE / 1024));
        }
        // Read as a plain value first: only that refuses a key given twice in `members` or `skills`
        serde_yaml::from_str::<serde_yaml::Value>(text).map_err(|e| e.to_string())?;
        let definition: Self = serde_yaml::from_str(text).map_err(|e| e.to_string())?;
        definition.check()?;
        Ok(definition)
    }

    /// The text to export, the same for the same definition. It is read back
    /// first: what `parse` would refuse, its size included, is not exported
    pub fn to_yaml(&self) -> Result<String, String> {
        let text = serde_yaml::to_string(self).map_err(|e| e.to_string())?;
        Self::parse(&text)?;
        Ok(text)
    }

    fn check(&self) -> Result<(), String> {
        name(&self.metadata.name).map_err(|e| format!("metadata.name: {e}"))?;
        self.spec.check().map_err(|e| format!("spec.{e}"))
    }
}

impl UnitSpec {
    fn check(&self) -> Result<(), String> {
        line(&self.label, 60).map_err(|e| format!("label: {e}"))?;
        line(&self.summary, 200).map_err(|e| format!("summary: {e}"))?;
        unique(&self.inputs).map_err(|e| format!("inputs: {e}"))?;
        if !(1..=MAX_ROUNDS).contains(&self.delivery.max_rounds) {
            return Err(format!("delivery.max_rounds: 1 to {MAX_ROUNDS}"));
        }
        self.check_skills()?;
        if self.members.len() > MAX_MEMBERS {
            return Err(format!("members: at most {MAX_MEMBERS}"));
        }
        let parts = self.parts()?;
        for (id, member) in &self.members {
            let part = *parts.get(id.as_str()).ok_or_else(|| format!("members.{id}: no relation gives it a part"))?;
            self.check_member(id, member, part).map_err(|e| format!("members.{id}.{e}"))?;
        }
        self.check_needs()
    }

    fn check_skills(&self) -> Result<(), String> {
        if self.skills.len() > MAX_SKILLS {
            return Err(format!("skills: at most {MAX_SKILLS}"));
        }
        for (id, skill) in &self.skills {
            let at = |e: String| format!("skills.{id}.{e}");
            name(id).map_err(|e| at(format!("name: {e}")))?;
            line(&skill.description, 200).map_err(|e| at(format!("description: {e}")))?;
            let text = &skill.text;
            if text.trim().is_empty() || text.len() > MAX_SKILL_TEXT || !text.lines().all(|l| shown(&l.replace('\t', " "))) {
                return Err(at(format!("text: 1 byte to {} KB of plain text", MAX_SKILL_TEXT / 1024)));
            }
            if looks_secret(text) {
                return Err(at("text: looks like it holds a credential".into()));
            }
            if !self.members.values().any(|m| m.skills.contains(id)) {
                return Err(format!("skills.{id}: no member uses it"));
            }
        }
        Ok(())
    }

    /// Each member's part. One member directs, one reviews and at most one
    /// observes. Nobody has two parts, so nobody reviews their own work
    fn parts(&self) -> Result<BTreeMap<&str, Part>, String> {
        let kinds: Vec<RelationType> = self.relations.iter().map(|r| r.kind).collect();
        unique(&kinds).map_err(|e| format!("relations: {e}"))?;
        let mut parts = BTreeMap::new();
        let mut give = |id, part| match parts.insert(id, part) {
            Some(other) if other != part => Err(format!("relations: {id} cannot be both {other:?} and {part:?}")),
            _ => Ok(()),
        };
        for relation in &self.relations {
            let at = |e: String| format!("relations.{}: {e}", word(&relation.kind));
            if relation.to.is_empty() {
                return Err(at("`to` names nobody".into()));
            }
            unique(&relation.to).map_err(at)?;
            if let Some(id) = std::iter::once(&relation.from).chain(&relation.to).find(|id| !self.members.contains_key(*id)) {
                return Err(at(format!("{id:?} is not a member")));
            }
            if relation.to.contains(&relation.from) {
                return Err(at(format!("{} is on both sides", relation.from)));
            }
            match relation.kind {
                RelationType::Directs => {
                    give(relation.from.as_str(), Part::Director)?;
                    for id in &relation.to {
                        give(id, Part::Builder)?;
                    }
                }
                RelationType::Reviews => give(&relation.from, Part::Reviewer)?,
                RelationType::Observes => give(&relation.from, Part::Observer)?,
            }
        }
        for needed in [RelationType::Directs, RelationType::Reviews] {
            if !kinds.contains(&needed) {
                return Err(format!("relations: no member {}", word(&needed)));
            }
        }
        let reviewed = |id: &str| self.relations.iter().any(|r| r.kind == RelationType::Reviews && r.to.iter().any(|to| to == id));
        match parts.iter().find(|(id, part)| **part == Part::Builder && !reviewed(id)) {
            Some((id, _)) => Err(format!("relations.reviews: nobody reviews {id}")),
            None => Ok(parts),
        }
    }

    fn check_member(&self, id: &str, member: &Member, part: Part) -> Result<(), String> {
        name(id).map_err(|e| format!("name: {e}"))?;
        name(&member.role).map_err(|e| format!("role: {e}"))?;
        if member.activation != part.activation() {
            return Err(format!("activation: {} for the {part:?}", word(&part.activation())));
        }
        let most = if part == Part::Builder { MAX_SESSIONS } else { 1 };
        if !(1..=most).contains(&member.max_sessions) {
            return Err(format!("max_sessions: 1 to {most} for the {part:?}"));
        }
        unique(&member.skills).map_err(|e| format!("skills: {e}"))?;
        if let Some(skill) = member.skills.iter().find(|s| !self.skills.contains_key(*s)) {
            return Err(format!("skills: {skill:?} is not a skill of this unit"));
        }
        unique(&member.requests).map_err(|e| format!("requests: {e}"))?;
        match member.requests.iter().find(|a| a.part().is_some_and(|p| p != part)) {
            Some(action) => Err(format!("requests: {} is not for the {part:?}", word(action))),
            None => Ok(()),
        }
    }

    /// What the scope, the requests and the terms depend on
    fn check_needs(&self) -> Result<(), String> {
        let asks = |action| self.members.values().any(|m| m.requests.contains(&action));
        if !asks(Action::PostVerdict) {
            return Err("delivery.bar: no member asks for post-verdict".into());
        }
        let deployed = self.delivery.complete_after == CompleteAfter::DeployedTests;
        if deployed && !asks(Action::TestCiEnvironment) {
            return Err("delivery.complete_after: no member asks for test-ci-environment".into());
        }
        let needed = [
            (Input::Issue, true),
            (Input::Repository, true),
            (Input::Base, asks(Action::MergePr)),
            (Input::LocalBuild, asks(Action::PushBranch)),
            (Input::CiEnvironment, asks(Action::TestCiEnvironment)),
        ];
        match needed.iter().find(|(input, needed)| *needed && !self.inputs.contains(input)) {
            Some((input, _)) => Err(format!("inputs: {} is missing", word(input))),
            None => Ok(()),
        }
    }

    /// Every member whose role this installation lacks or cannot use, for the
    /// preview before an import; empty when all fit
    pub fn check_roles<'a>(&self, find: impl Fn(&str) -> Option<LocalRole<'a>>) -> Result<Vec<String>, String> {
        let parts = self.parts()?;
        let fault = |id: &str, member: &Member| {
            let Some(role) = find(&member.role) else { return Some("there is no such role".to_string()) };
            if role.agent != word(&self.agent) {
                return Some(format!("runs on {}, the unit on {}", role.agent, word(&self.agent)));
            }
            let (fits, needs) = match parts.get(id)? {
                Part::Director => (role.rules == Some("lead"), "the rules of a lead"),
                Part::Builder => (role.rules == Some("implementer"), "the rules of an implementer"),
                Part::Reviewer => (role.rules == Some("validator") && role.scratch_worktree, "the rules of a validator and a scratch worktree"),
                Part::Observer => (!matches!(role.rules, Some("supervisor" | "lead" | "implementer" | "validator")), "a role that neither builds, reviews nor leads"),
            };
            (!fits).then(|| format!("the member needs {needs}"))
        };
        Ok(self.members.iter().filter_map(|(id, m)| fault(id, m).map(|e| format!("members.{id}.role: {}: {e}", m.role))).collect())
    }
}

/// The rule of `roles::role_name`
fn name(s: &str) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    if s.len() <= 40 && s.starts_with(plain) && s.chars().all(|c| plain(c) || c == '-') {
        return Ok(());
    }
    Err("lower-case letters, digits and '-', at most 40".into())
}

/// One line the operator reads
fn line(s: &str, max: usize) -> Result<(), String> {
    if s.trim().is_empty() || s.chars().count() > max || !shown(s) {
        return Err(format!("one line of 1 to {max} characters"));
    }
    if looks_secret(s) {
        return Err("looks like it holds a credential".into());
    }
    Ok(())
}

/// The rule of `profiles::shown`: no control, format or direction characters
fn shown(s: &str) -> bool {
    !s.chars().any(|c| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
}

fn unique<T: PartialEq + Serialize>(items: &[T]) -> Result<(), String> {
    match items.iter().enumerate().find(|(i, item)| items[..*i].contains(item)) {
        Some((_, twice)) => Err(format!("{} is given twice", word(twice))),
        None => Ok(()),
    }
}

/// A value as the file writes it
fn word<T: Serialize>(value: &T) -> String {
    serde_yaml::to_string(value).unwrap_or_default().trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped unit with one piece of its text replaced
    fn with(from: &str, to: &str) -> Result<Definition, String> {
        let shipped = FEATURE_DELIVERY.replace("\r\n", "\n"); // a Windows checkout
        assert_eq!(shipped.matches(from).count(), 1, "{from:?} must be there once");
        Definition::parse(&shipped.replacen(from, to, 1))
    }

    /// Each change is refused, and for the reason given
    fn refused(cases: &[(&str, &str, &str)]) {
        for (from, to, why) in cases {
            let error = with(from, to).expect_err(to);
            assert!(error.contains(why), "{to:?}: {error}");
        }
    }

    #[test]
    fn strict_fields_and_words() {
        refused(&[
            ("agent-mcr/v1alpha1", "agent-mcr/v2", "unknown variant"),
            ("kind: Unit", "kind: Team", "unknown variant"),
            ("  agent: claude", "  agent: codex", "unknown variant"),
            ("  agent: claude", "  agent: claude\n  approved: true", "unknown field `approved`"),
            ("      role: lead", "      role: lead\n      command: make", "unknown field `command`"),
            ("    max_rounds: 4", "    #", "missing field `max_rounds`"),
            ("    max_rounds: 4", "    max_rounds: 0", "delivery.max_rounds"),
            ("    max_rounds: 4", "    max_rounds: 31", "delivery.max_rounds"),
            ("  name: feature-delivery", "  name: Feature Delivery", "metadata.name"),
            ("  label: Feature delivery", "  label: \"Feature \\u202e delivery\"", "label"),
        ]);
        for action in ["force-push", "release", "deploy", "write-main"] {
            refused(&[("merge-pr]", &format!("merge-pr, {action}]"), "unknown variant")]);
        }
    }

    #[test]
    fn nothing_is_given_twice() {
        refused(&[
            ("    evaluator:\n", "    engineer:\n", "duplicate entry"),
            ("merge-pr]", "merge-pr, merge-pr]", "merge-pr is given twice"),
            ("inputs: [issue,", "inputs: [issue, issue,", "issue is given twice"),
            ("type: observes", "type: reviews", "reviews is given twice"),
            ("to: [engineer]", "to: [engineer, engineer]", "engineer is given twice"),
        ]);
    }

    #[test]
    fn names_and_references_resolve() {
        refused(&[
            ("to: [engineer]", "to: [builder]", "\"builder\" is not a member"),
            ("skills: [supervise]", "skills: [main-line]", "skills.supervise: no member uses it"),
            ("skills: [supervise]", "skills: [supervise, main-line]", "\"main-line\" is not a skill"),
            ("      role: implementer", "      role: implementer@claude", "members.engineer.role"),
        ]);
    }

    #[test]
    fn each_member_keeps_to_its_part() {
        refused(&[
            // The reviewer is independent of what it reviews
            ("to: [engineer]", "to: [engineer, validator]", "cannot be both"),
            ("to: [supervisor, engineer]", "to: [supervisor]", "nobody reviews engineer"),
            ("to: [supervisor, engineer]", "to: [validator, engineer]", "is on both sides"),
            ("    - { from: evaluator, type: observes, to: [supervisor, engineer, validator] }\n", "", "members.evaluator: no relation"),
            // Who asks for what
            ("open-pr,", "open-pr, merge-pr,", "merge-pr is not for the Builder"),
            ("merge-pr]", "push-branch]", "push-branch is not for the Director"),
            ("post-evaluation]", "post-verdict]", "post-verdict is not for the Observer"),
            // When it starts, and how many
            ("activation: harness", "activation: on-demand", "activation: harness"),
            ("max_sessions: 3", "max_sessions: 13", "members.engineer.max_sessions"),
        ]);
    }

    #[test]
    fn the_terms_have_what_they_depend_on() {
        refused(&[
            ("local-build, ", "", "inputs: local-build is missing"),
            (", ci-environment]", "]", "inputs: ci-environment is missing"),
            ("test-ci-environment, ", "", "no member asks for test-ci-environment"),
            (", post-verdict]", "]", "no member asks for post-verdict"),
        ]);
    }

    #[test]
    fn a_skill_holds_no_credential() {
        // Put together at run time so that no scanner takes this file for a leak
        let token = ["gh", "p_", "AbCdEfGhIjKlMnOpQrStUvWxYz"].concat();
        let error = with("Clarify scope", &format!("Use {token}. Clarify scope")).unwrap_err();
        assert!(error.contains("skills.supervise.text") && !error.contains(&token), "{error}");
    }

    #[test]
    fn every_head_has_one_fresh_reviewer_and_the_rounds_are_the_units_to_set() {
        refused(&[
            ("review_session: fresh-per-head", "review_session: one-per-run", "unknown variant"),
            ("    review_session: fresh-per-head", "    #", "missing field `review_session`"),
            ("activation: harness         # never started by the sessions it reviews\n      max_sessions: 1", "activation: harness\n      max_sessions: 2", "members.validator.max_sessions: 1 to 1"),
        ]);
        assert_eq!(with("max_rounds: 4", "max_rounds: 8").unwrap().spec.delivery.max_rounds, 8);
    }
}
