//! The unit definition (MCR-501): one portable YAML file that says which
//! roles work together on an issue, what each is told and what it asks to be
//! allowed. `spec` is meant as the value of a `units.<name>` entry in
//! `roles.yaml`; the file wraps one with its name and version. No such map
//! exists yet. The design that proposes it (D19, unsigned, MCR-482) lists a
//! planner, builders and validators; `members` and `relations` here replace
//! those, so D19 has to change before this is wired.
//!
//! A definition only asks. Whether it was approved, for which repository and
//! by whom is kept by each installation and has no field here, and neither
//! has a command or a credential. What no unit may do (force push, a direct
//! write to main, release, deploy) has no word in `Action`, so a file cannot
//! ask for it.
//!
//! The file is YAML without anchors and aliases, one document of at most
//! `MAX_FILE` bytes, so what is read is never larger than what was sent.
//! An `&` may stand only in the label, the summary and the skills, written as
//! itself: not in a comment, not as an escape in a double-quoted value (the
//! same characters in other text are only text). And `&name` and `*name` with the
//! same name may not both be in a file, prose included: that is how an alias
//! is written. Both are refused, never changed.
//!
//! An error says where the fault is and never repeats what the file holds
//! there: it may be a pasted token or text that hides itself.

use crate::secret_shape::looks_secret;
use indexmap::IndexMap;
use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

/// The unit the app ships
pub const FEATURE_DELIVERY: &str = include_str!("feature-delivery.yaml");

/// The role every installation has, with the harness's own tools: never a member
const SUPERVISOR: &str = "supervisor";
pub(super) const MAX_FILE: usize = 256 * 1024;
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
    #[serde(deserialize_with = "by_name")]
    pub members: IndexMap<String, Member>,
    pub relations: Vec<Relation>,
    pub delivery: Delivery,
    #[serde(deserialize_with = "by_name")]
    pub skills: IndexMap<String, Skill>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Member {
    /// A role of the installation's `roles.yaml`, by name
    pub role: String,
    pub activation: Activation,
    /// Sessions at once, not over the run: each new head has a new reviewer session, beside earlier ones that left a verdict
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
        no_alias(text)?;
        let read = |text: &str| serde_yaml::from_str::<Self>(text).map_err(|e| without_value(&e.to_string()).replace("unknown anchor", "a YAML alias is not allowed"));
        let definition = read(text)?;
        // An anchor nobody uses is dropped without an error, and so would be prose that looks like
        // one. An escape could make up for it in the count, so where the text has one, a copy for
        // this check alone gets the escapes of `'` instead: an `&` read from it was written as itself
        let escapes = [(r"\x26", r"\x27"), (r"\u0026", r"\u0027"), (r"\U00000026", r"\U00000027")];
        let written = text.matches('&').count();
        let mut arrived = definition.ampersands() == written;
        if arrived && escapes.iter().any(|(escape, _)| text.contains(escape)) {
            let copy = escapes.iter().fold(text.to_string(), |t, (from, to)| t.replace(from, to));
            arrived = read(&copy)?.ampersands() == written;
        }
        if !arrived {
            return Err("an `&` is an anchor, an escape or in a comment; it may only be written as itself in the label, the summary and the skills".into());
        }
        definition.check()?;
        Ok(definition)
    }

    /// In the only places that may hold one
    fn ampersands(&self) -> usize {
        let skills = self.spec.skills.values().flat_map(|s| [&s.description, &s.text]);
        [&self.spec.label, &self.spec.summary].into_iter().chain(skills).map(|t| t.matches('&').count()).sum()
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
        unique("inputs", &self.inputs)?;
        for (map, ids) in [("members", self.members.keys().collect::<Vec<_>>()), ("skills", self.skills.keys().collect())] {
            ids.iter().try_for_each(|id| name(id)).map_err(|e| format!("{map}: a name is {e}"))?;
        }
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
            self.check_member(member, part).map_err(|e| format!("members.{id}.{e}"))?;
        }
        self.check_needs()
    }

    fn check_skills(&self) -> Result<(), String> {
        if self.skills.len() > MAX_SKILLS {
            return Err(format!("skills: at most {MAX_SKILLS}"));
        }
        for (id, skill) in &self.skills {
            let at = |e: String| format!("skills.{id}.{e}");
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
        unique("relations", &kinds)?;
        let mut parts = BTreeMap::new();
        let mut give = |id, part| match parts.insert(id, part) {
            Some(other) if other != part => Err(format!("relations: {id} cannot be both {other:?} and {part:?}")),
            _ => Ok(()),
        };
        for (i, relation) in self.relations.iter().enumerate() {
            let at = format!("relations[{i}]");
            if !self.members.contains_key(&relation.from) {
                return Err(format!("{at}.from: not a member"));
            }
            if relation.to.is_empty() {
                return Err(format!("{at}.to: names nobody"));
            }
            if let Some(n) = relation.to.iter().position(|id| !self.members.contains_key(id)) {
                return Err(format!("{at}.to[{n}]: not a member"));
            }
            unique(&format!("{at}.to"), &relation.to)?;
            if relation.to.contains(&relation.from) {
                return Err(format!("{at}: {} is on both sides", relation.from));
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
            Some((id, _)) => Err(format!("relations: nobody reviews {id}")),
            None => Ok(parts),
        }
    }

    fn check_member(&self, member: &Member, part: Part) -> Result<(), String> {
        name(&member.role).map_err(|e| format!("role: {e}"))?;
        if member.role == SUPERVISOR {
            return Err("role: the Supervisor is not a member of a unit".into());
        }
        if member.activation != part.activation() {
            return Err(format!("activation: {} for the {part:?}", word(&part.activation())));
        }
        let most = if part == Part::Builder { MAX_SESSIONS } else { 1 };
        if !(1..=most).contains(&member.max_sessions) {
            return Err(format!("max_sessions: 1 to {most} for the {part:?}"));
        }
        if let Some(i) = member.skills.iter().position(|s| !self.skills.contains_key(s)) {
            return Err(format!("skills[{i}]: not a skill of this unit"));
        }
        unique("skills", &member.skills)?;
        unique("requests", &member.requests)?;
        if let Some(action) = member.requests.iter().find(|a| a.part().is_some_and(|p| p != part)) {
            return Err(format!("requests: {} is not for the {part:?}", word(action)));
        }
        // `push_after` is about the commit this member pushes, so it runs both itself
        let asks = |action| member.requests.contains(&action);
        if asks(Action::PushBranch) && !(asks(Action::Build) && asks(Action::Test)) {
            return Err("requests: push-branch needs build and test".into());
        }
        Ok(())
    }

    /// What the scope, the requests and the terms depend on
    fn check_needs(&self) -> Result<(), String> {
        let asks = |action| self.members.values().any(|m| m.requests.contains(&action));
        if !asks(Action::PostVerdict) {
            return Err("delivery.bar: no member asks for post-verdict".into());
        }
        if self.delivery.followups == Followups::File && !asks(Action::FileFollowup) {
            return Err("delivery.followups: no member asks for file-followup".into());
        }
        let deployed = self.delivery.complete_after == CompleteAfter::DeployedTests;
        if deployed && !asks(Action::TestCiEnvironment) {
            return Err("delivery.complete_after: no member asks for test-ci-environment".into());
        }
        let needed = [
            (Input::Issue, true),
            (Input::Repository, true),
            (Input::Base, asks(Action::OpenPr) || asks(Action::MergePr)),
            (Input::LocalBuild, asks(Action::Build) || asks(Action::Test)), // a push needs both
            (Input::CiEnvironment, asks(Action::InspectDeployment) || asks(Action::TestCiEnvironment)),
        ];
        match needed.iter().find(|(input, needed)| *needed && !self.inputs.contains(input)) {
            Some((input, _)) => Err(format!("inputs: {} is missing", word(input))),
            None => Ok(()),
        }
    }

    /// Every member whose role this installation lacks or cannot use, for the
    /// preview before an import; empty when all fit. An error when the unit
    /// itself is at fault
    pub fn check_roles<'a>(&self, find: impl Fn(&str) -> Option<LocalRole<'a>>) -> Result<Vec<String>, String> {
        self.check()?;
        let parts = self.parts()?;
        let fault = |id: &str, member: &Member| {
            let Some(role) = find(&member.role) else { return Some("there is no such role".to_string()) };
            if role.agent != word(&self.agent) {
                return Some(format!("does not run on {}", word(&self.agent)));
            }
            let (fits, needs) = match parts.get(id)? {
                Part::Director => (role.rules == Some("lead"), "the rules of a lead"),
                Part::Builder => (role.rules == Some("implementer"), "the rules of an implementer"),
                Part::Reviewer => (role.rules == Some("validator") && role.scratch_worktree, "the rules of a validator and a scratch worktree"),
                Part::Observer => (!matches!(role.rules, Some("lead" | "implementer" | "validator")), "a role that neither builds, reviews nor leads"),
            };
            (!fits).then(|| format!("the member needs {needs}"))
        };
        Ok(self.members.iter().filter_map(|(id, m)| fault(id, m).map(|e| format!("members.{id}.role: {}: {e}", m.role))).collect())
    }
}

/// A map of the file by its names. They are read as text before they are
/// compared, so `1` and `"1"` are one name; and each is checked before its
/// entry is read, because serde puts it into the path of an error there
fn by_name<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<IndexMap<String, T>, D::Error> {
    struct ByName<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for ByName<T> {
        type Value = IndexMap<String, T>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("entries by name")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
            let mut map = IndexMap::new();
            while let Some(id) = entries.next_key::<String>()? {
                name(&id).map_err(|e| A::Error::custom(format!("a name is {e}")))?;
                if map.contains_key(&id) {
                    return Err(A::Error::custom(format!("{id} is given twice")));
                }
                map.insert(id, entries.next_value()?);
            }
            Ok(map)
        }
    }
    from.deserialize_map(ByName(PhantomData))
}

/// Before the YAML is read: serde_yaml cannot turn aliases off, and one long
/// value named many times fills the memory. An alias is only resolved to an
/// anchor of its name, and libyaml takes exactly these characters for a name,
/// so without a pair in the text nothing can be repeated
fn no_alias(text: &str) -> Result<(), String> {
    fn names(text: &str, mark: char) -> impl Iterator<Item = &str> {
        let end = |c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-');
        text.split(mark).skip(1).map(move |rest| rest.split(end).next().unwrap_or("")).filter(|name| !name.is_empty())
    }
    let anchors: BTreeSet<&str> = names(text, '&').collect();
    match text.lines().position(|line| names(line, '*').any(|name| anchors.contains(name))) {
        Some(i) => Err(format!("line {}: a `*name` has the name of an `&name`; YAML aliases are not allowed", i + 1)),
        None => Ok(()),
    }
}

/// serde's message without the value it quotes from the file: that starts at
/// the first quote and ends at the last ", expected", which serde wrote
fn without_value(error: &str) -> String {
    match (error.find(['`', '"']), error.rfind(", expected ")) {
        (Some(from), Some(to)) if from < to => format!("{}(not shown){}", &error[..from], &error[to..]),
        _ => error.to_string(),
    }
}

/// The rule of `roles::role_name`, and no credential
fn name(s: &str) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    if s.len() <= 40 && s.starts_with(plain) && s.chars().all(|c| plain(c) || c == '-') && !looks_secret(s) {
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

/// Compares pairs, so names are known to exist before they come here: a list
/// then repeats one before it is longer than the names there are
fn unique<T: PartialEq>(at: &str, items: &[T]) -> Result<(), String> {
    match (1..items.len()).find(|&i| items[..i].contains(&items[i])) {
        Some(i) => Err(format!("{at}[{i}]: given twice")),
        None => Ok(()),
    }
}

/// One of the format's own words, as the file writes it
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
            ("  agent: claude", "  agent: claude\n  approved: true", "spec: unknown field (not shown), expected one of"),
            ("      role: lead", "      role: lead\n      command: make", "spec.members.supervisor: unknown field"),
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
            ("    evaluator:\n", "    engineer:\n", "spec.members: engineer is given twice"),
            ("    evaluate:\n", "    verify:\n", "spec.skills: verify is given twice"),
            ("merge-pr]", "merge-pr, merge-pr]", "members.supervisor.requests[7]: given twice"),
            ("inputs: [issue,", "inputs: [issue, issue,", "inputs[1]: given twice"),
            ("type: observes", "type: reviews", "relations[2]: given twice"),
            ("to: [engineer]", "to: [engineer, engineer]", "relations[0].to[1]: given twice"),
        ]);
        // Two spellings of one name
        let entry = "{ role: a, activation: run-end, max_sessions: 1, skills: [], requests: [] }";
        for (plain, quoted) in [("1", "\"1\""), ("true", "'true'")] {
            let members = with("    evaluator:\n", &format!("    {plain}: {entry}\n    {quoted}: {entry}\n    evaluator:\n"));
            let skills = with("    evaluate:\n", &format!("    {plain}: {{ description: a, text: a }}\n    {quoted}: {{ description: a, text: a }}\n    evaluate:\n"));
            for (error, at) in [(members.unwrap_err(), "members"), (skills.unwrap_err(), "skills")] {
                assert!(error.contains(&format!("spec.{at}: {plain} is given twice")), "{error}");
            }
        }
    }

    #[test]
    fn names_and_references_resolve() {
        refused(&[
            ("to: [engineer]", "to: [builder]", "relations[0].to[0]: not a member"),
            ("skills: [supervise]", "skills: [main-line]", "skills.supervise: no member uses it"),
            ("skills: [supervise]", "skills: [supervise, main-line]", "members.supervisor.skills[1]: not a skill"),
            ("      role: implementer", "      role: implementer@claude", "members.engineer.role"),
            ("      role: evaluator-claude", "      role: supervisor", "members.evaluator.role: the Supervisor"),
        ]);
    }

    /// MCR-574: comparing every pair of a list that names nothing takes very long
    #[test]
    fn a_name_is_looked_up_before_names_are_compared() {
        let invented = |last: &str| (0..500).map(|i| format!("x{i}")).chain([last.to_string()]).collect::<Vec<_>>().join(", ");
        // A repeat at its end shows which check came first
        let list = invented("x0");
        refused(&[
            ("to: [engineer]", &format!("to: [{list}]"), "spec.relations[0].to[0]: not a member"),
            ("to: [engineer]", &format!("to: [engineer, {list}]"), "spec.relations[0].to[1]: not a member"),
            ("skills: [supervise]", &format!("skills: [supervise, {list}]"), "spec.members.supervisor.skills[1]: not a skill of this unit"),
            // Names that exist are still given once
            ("to: [supervisor, engineer]", "to: [supervisor, engineer, supervisor]", "spec.relations[1].to[2]: given twice"),
            ("skills: [implement, focused-work]", "skills: [implement, focused-work, implement]", "spec.members.engineer.skills[2]: given twice"),
        ]);
    }

    #[test]
    fn a_list_may_name_every_member_and_every_skill() {
        let mut unit = Definition::parse(FEATURE_DELIVERY).unwrap();
        let spec = &mut unit.spec;
        for i in spec.skills.len()..MAX_SKILLS {
            spec.skills.insert(format!("extra-{i}"), Skill { description: "More".into(), text: "More.".into() });
        }
        spec.members["engineer"].skills = spec.skills.keys().cloned().collect();
        for i in spec.members.len()..MAX_MEMBERS {
            let builder = spec.members["engineer"].clone();
            spec.members.insert(format!("engineer-{i}"), builder);
            spec.relations.iter_mut().for_each(|r| r.to.push(format!("engineer-{i}")));
        }
        assert_eq!((unit.spec.relations[2].to.len(), unit.spec.members["engineer"].skills.len()), (MAX_MEMBERS - 1, MAX_SKILLS));
        assert_eq!(Definition::parse(&unit.to_yaml().unwrap()).unwrap(), unit);

        unit.spec.relations[2].to.push("engineer".into());
        assert_eq!(unit.to_yaml().unwrap_err(), "spec.relations[2].to[15]: given twice");
        unit.spec.relations[2].to.pop();
        unit.spec.members["engineer"].skills.push("verify".into());
        assert_eq!(unit.to_yaml().unwrap_err(), "spec.members.engineer.skills[64]: given twice");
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
            ("build, test, read-ci", "build, test, merge-pr", "merge-pr is not for the Builder"),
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
            (" base,", "", "inputs: base is missing"),
            ("build, test, read-ci", "build, push-branch", "members.engineer.requests: push-branch needs"),
            ("build, test, read-ci", "test, push-branch", "members.engineer.requests: push-branch needs"),
            ("file-followup, ", "", "delivery.followups: no member"),
            (", ci-environment]", "]", "inputs: ci-environment is missing"),
            ("test-ci-environment, ", "", "no member asks for test-ci-environment"),
            (", post-verdict]", "]", "no member asks for post-verdict"),
        ]);
    }

    /// An input is needed by each action that uses it, not only by the last step
    #[test]
    fn each_action_needs_its_input() {
        use Action::*;
        for (member, kept, input, missing) in [
            ("engineer", OpenPr, Input::Base, "base"),
            ("engineer", Build, Input::LocalBuild, "local-build"),
            ("engineer", Test, Input::LocalBuild, "local-build"),
            ("supervisor", InspectDeployment, Input::CiEnvironment, "ci-environment"),
        ] {
            let mut unit = with("complete_after: deployed-tests", "complete_after: merge").unwrap();
            for m in unit.spec.members.values_mut() {
                m.requests.retain(|a| matches!(a, FileFollowup | PostVerdict));
            }
            unit.spec.members[member].requests.push(kept);
            unit.to_yaml().unwrap();
            unit.spec.inputs.retain(|i| *i != input);
            assert_eq!(unit.to_yaml().unwrap_err(), format!("spec.inputs: {missing} is missing"), "{kept:?}");
        }
    }

    #[test]
    fn anchors_and_aliases_are_refused() {
        let pair = "a `*name` has the name of an `&name`";
        let stray = "an `&` is an anchor";
        refused(&[
            ("  label: Feature delivery\n  summary:", "  label: &a Feature\n  summary: *a\n  #", pair),
            ("  label: Feature delivery\n  summary:", "  label: &a \" , \"\n  summary: *a\n  #", pair),
            ("skills: [supervise]", "skills: [&a-b_1 supervise, *a-b_1]", pair),
            ("Clarify scope", "Take &self, then *self. Clarify scope", pair),
            ("skills: [supervise]", "skills: [*name]", "a YAML alias is not allowed"),
            ("  relations:\n", "  <<: *name\n  relations:\n", "spec: unknown field"),
            ("  label: Feature delivery", "  label: &name Feature delivery", stray),
            ("      description: Direct", "      description: &name Direct", stray),
            ("  agent: claude", "  agent: &name claude", stray),
            ("    max_rounds: 4", "    max_rounds: &name 4", stray),
            ("  label: Feature delivery", "  label: Feature delivery # R&D", stray),
            ("  label: Feature delivery", "  label: \"Feature \\x26 delivery\"", stray),
        ]);
    }

    /// MCR-572: one `&` from an escape made up for one that was dropped
    #[test]
    fn an_escape_does_not_hide_a_dropped_ampersand() {
        for escape in ["\\x26", "\\u0026", "\\U00000026"] {
            for label in [
                format!("\"Feature {escape} delivery\" # R&D"),
                format!("&name \"Feature {escape} delivery\""),
                // The first part reads as the escape's own text, so counting that would not do
                format!("\"\\x5c{} {escape}\" # R&D", &escape[1..]),
            ] {
                let error = with("  label: Feature delivery", &format!("  label: {label}")).expect_err(&label);
                assert!(error.contains("an `&` is an anchor"), "{label}: {error}");
            }
        }
    }

    /// Only a double-quoted value has escapes; elsewhere these are plain text
    #[test]
    fn the_text_of_an_escape_is_prose() {
        let prose = r"Write \x26, \u0026 or \U00000026 for & in R&D.";
        let unit = with("Clarify scope", &format!("{prose} Clarify scope")).unwrap();
        assert!(unit.spec.skills["supervise"].text.starts_with(prose));
        assert_eq!(Definition::parse(&unit.to_yaml().unwrap()).unwrap(), unit);

        for written in [prose.to_string(), format!("'{prose}'"), format!("\"{}\"", prose.replace('\\', r"\\"))] {
            let unit = with("      description: Direct", &format!("      description: {written} #")).unwrap();
            assert_eq!(unit.spec.skills["supervise"].description, prose);
            assert_eq!(Definition::parse(&unit.to_yaml().unwrap()).unwrap(), unit);
        }
    }

    #[test]
    fn prose_is_read_and_exported_as_written() {
        let prose = "Run `build && test`, R&D & docs.\n        * Take &str, not *const u8; **never** 2>&1\n        & *so* on \u{e000}\n        ";
        let unit = with("Clarify scope", &format!("{prose}Clarify scope")).unwrap();
        let text = &unit.spec.skills["supervise"].text;
        assert!(text.starts_with(&format!("{}Clarify scope", prose.replace("\n        ", "\n"))), "{text}");
        assert_eq!(Definition::parse(&unit.to_yaml().unwrap()).unwrap(), unit);

        // Neither a private-use character nor its escape becomes another one
        for written in ["a \u{e000} b & c", "\"a \\ue000 b & c\""] {
            let unit = with("      description: Direct", &format!("      description: {written} #")).unwrap();
            assert_eq!(unit.spec.skills["supervise"].description, "a \u{e000} b & c");
            assert_eq!(Definition::parse(&unit.to_yaml().unwrap()).unwrap(), unit);
        }
        // An export quotes what would read as an anchor
        let mut unit = Definition::parse(FEATURE_DELIVERY).unwrap();
        unit.spec.label = "&name Feature".into();
        assert_eq!(Definition::parse(&unit.to_yaml().unwrap()).unwrap(), unit);
    }

    #[test]
    fn an_error_says_where_and_never_what() {
        let token = ["gh", "p_", "AbCdEfGhIjKlMnOpQrStUvWxYz"].concat();
        // It also tries to pass for the end of serde's own quote
        let bad = format!("\"{token}\\u202e\\u0007`, expected `\\\"\"");
        for (from, to, at) in [
            ("apiVersion: agent-mcr/v1alpha1", "apiVersion: BAD", "apiVersion: unknown variant (not shown), expected"),
            ("  agent: claude", "  agent: BAD", "spec.agent: unknown variant (not shown), expected `claude` at line"),
            ("  agent: claude", "  agent: claude\n  BAD: 1", "spec: unknown field (not shown), expected one of"),
            ("merge-pr]", "BAD]", "spec.members.supervisor.requests[6]: unknown variant"),
            ("max_rounds: 4", "max_rounds: BAD", "spec.delivery.max_rounds: invalid type"),
            ("    evaluator:\n", "    BAD:\n", "spec.members: a name is lower-case"),
            ("    evaluate:\n", "    BAD:\n", "spec.skills: a name is lower-case"),
            ("role: evaluator-claude", "role: BAD", "spec.members.evaluator.role: lower-case"),
            ("skills: [supervise]", "skills: [supervise, BAD]", "spec.members.supervisor.skills[1]: not a skill"),
            ("{ from: supervisor", "{ from: BAD", "spec.relations[0].from: not a member"),
            ("to: [engineer]", "to: [engineer, BAD]", "spec.relations[0].to[1]: not a member"),
            ("to: [engineer]", "to: [BAD, BAD]", "spec.relations[0].to[0]: not a member"),
            ("  name: feature-delivery", "  name: BAD", "metadata.name: lower-case"),
            ("  label: Feature delivery", "  label: BAD", "spec.label: one line"),
        ] {
            let error = with(from, &to.replace("BAD", &bad)).expect_err(to);
            assert!(error.contains(at), "{to:?}: {error:?}");
            assert!(!error.contains("gh") && shown(&error), "{to:?}: {error:?}");
        }
        // A token that has the form of a name
        let name = ["gl", "pat-", "abcdefghij0123456789"].concat();
        let error = with("    evaluator:\n", &format!("    {name}:\n")).unwrap_err();
        assert!(error.contains("spec.members: a name") && !error.contains(&name), "{error}");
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
