//! The charter of a unit on one project (MCR-578): what the checked definition
//! asks for, held against what this installation says the operator and each
//! role may do. A preview. It reads no file, no credential and no session, and
//! it gives no right: every fact is an argument, and what no fact says is
//! missing, never assumed.
//!
//! The digest is over everything that gives authority and the instructions a
//! session is given: the skills' text and a role's definition. An approval ends
//! when any of it changes. The other fields of a role that nothing checks
//! (MCR-461) are listed as guidance and are not in it.

use super::definition::{Action, Definition, Input, LocalRole, RelationType};
use serde::{Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// The parts of a unit that a check can decide from recorded facts. Only the
/// comparison here exists; nothing holds the others during a run yet. Of a
/// member's `skills` that is which ones it is bound to; their text is guidance
pub const ENFORCEABLE: [&str; 9] = [
    "agent",
    "inputs",
    "members.*.role",
    "members.*.activation",
    "members.*.max_sessions",
    "members.*.skills",
    "members.*.requests",
    "relations",
    "delivery",
];

/// What somebody may do. A denial wins over a grant; an action in neither is missing
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Rights {
    #[serde(serialize_with = "sorted")]
    pub granted: Vec<Action>,
    #[serde(serialize_with = "sorted")]
    pub denied: Vec<Action>,
}

/// A role's fields that the harness shows and never checks (MCR-461)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advisory {
    Mcp,
    Skills,
    Done,
    ReportCadence,
    TokensSoft,
    Reservations,
}

impl Advisory {
    fn field(self) -> &'static str {
        match self {
            Advisory::Mcp => "mcp",
            Advisory::Skills => "skills",
            Advisory::Done => "contract.done",
            Advisory::ReportCadence => "contract.report_status_every_min",
            Advisory::TokensSoft => "limits.tokens_soft",
            Advisory::Reservations => "limits.reservations",
        }
    }
}

/// An inference endpoint of Settings → Inference, by what decides who reads
/// the session: its id alone stays the same when its address is changed
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Endpoint {
    pub id: String,
    pub base_url: String,
    pub api: String,
}

/// Where a role's sessions send what they read, and to which model: what
/// `inference::Settings::resolve` answers for the role, not what the role's
/// file says. A role that names neither an endpoint nor a model goes to its
/// agent's default endpoint, which is set outside the role
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Inference {
    /// None: the agent's own provider
    pub endpoint: Option<Endpoint>,
    /// The model it starts on; none: the agent chooses
    pub model: Option<String>,
    pub fallback_model: Option<String>,
    pub effort: Option<String>,
}

/// A role of this installation: the fields the harness enforces, `rights`,
/// what the caller read from them, and its `definition`, which is guidance: a
/// sentence there is not a right.
///
/// The caller fills it from the profile `roles::expand` gives and from the
/// resolved endpoint, never from the role's file: a deny set there is a name,
/// and what it denies is known only once it is expanded. A role that does not
/// expand or resolve is left out, and is then a blocker
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Role {
    pub agent: String,
    pub rules: Option<String>,
    pub mode: Option<String>,
    pub plan_first: bool,
    pub inference: Inference,
    pub push: Option<String>,
    /// Every deny rule of its profile, those of its deny sets too
    pub deny: BTreeSet<String>,
    pub only: Option<BTreeSet<String>>,
    pub scratch_worktree: bool,
    /// None: the role sets no limit of its own
    pub max_executors: Option<u32>,
    /// Those it adds to the harness's own
    pub owner_words: BTreeSet<String>,
    pub definition: String,
    pub rights: Rights,
    /// The advisory fields this role sets
    #[serde(skip)]
    pub advisory: Vec<Advisory>,
}

/// A project and what it binds of the unit's inputs. The issue is the run's
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Project {
    /// The unit it opted in to. Not in the digest: without it nothing runs,
    /// and with it the name is the unit's own
    #[serde(skip)]
    pub unit: Option<String>,
    pub repository: Option<String>,
    pub base: Option<String>,
    pub local_build: Option<String>,
    pub ci_environment: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installation {
    pub operator: Rights,
    /// What this build of the app can let a member do at all
    pub supported: Vec<Action>,
    pub roles: BTreeMap<String, Role>,
}

/// The operator's approval as the app recorded it: never from a message, a
/// file an agent can write, or an agent's request
#[derive(Clone, Debug, PartialEq)]
pub struct AppApproval {
    pub digest: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Unsupported,
    OperatorDenies,
    OperatorMissing,
    NoRole,
    RoleDenies,
    RoleMissing,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Blocker {
    NotOptedIn { unit: String },
    Unbound(Input),
    /// As `Definition::check_roles` words it
    Role(String),
    /// The member directs builders and its role may start no session
    NoExecutors { member: String, role: String },
    Request { member: String, role: String, action: Action, problem: Problem },
    NotApproved,
    /// The approval is for another charter
    Mismatch,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub member: String,
    pub role: String,
    pub action: Action,
    /// Empty: the operator and the role both have the right
    pub problems: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Charter {
    /// What an approval has to name
    pub digest: String,
    pub requests: Vec<Request>,
    /// By role, for the person who approves it: who will read the sessions
    pub inference: BTreeMap<String, Inference>,
    /// Empty: nothing known here stands in the way. That starts and grants nothing
    pub blockers: Vec<Blocker>,
    /// What members are told and nothing checks, by its place
    pub guidance: Vec<String>,
}

/// An error only when the definition itself is at fault
pub fn preview(unit: &Definition, project: &Project, here: &Installation, approval: Option<&AppApproval>) -> Result<Charter, String> {
    let digest = digest(unit, project, here)?;
    let spec = &unit.spec;
    let mut blockers = Vec::new();

    if project.unit.as_ref() != Some(&unit.metadata.name) {
        blockers.push(Blocker::NotOptedIn { unit: unit.metadata.name.clone() });
    }
    blockers.extend(spec.inputs.iter().filter(|input| !project.binds(**input)).map(|input| Blocker::Unbound(*input)));
    let faults = spec.check_roles(|name| {
        let role = here.roles.get(name)?;
        Some(LocalRole { agent: &role.agent, rules: role.rules.as_deref(), scratch_worktree: role.scratch_worktree })
    })?;
    blockers.extend(faults.into_iter().map(Blocker::Role));
    // A checked unit has one such relation, and it names a builder
    for relation in spec.relations.iter().filter(|r| r.kind == RelationType::Directs) {
        let role = &spec.members[&relation.from].role;
        if here.roles.get(role).is_some_and(|r| r.max_executors == Some(0)) {
            blockers.push(Blocker::NoExecutors { member: relation.from.clone(), role: role.clone() });
        }
    }

    let mut requests = Vec::new();
    for (id, member) in &spec.members {
        for &action in &member.requests {
            let problems = here.problems(&member.role, action);
            // A role that is not there is one blocker above, not one for each action
            blockers.extend(problems.iter().filter(|p| **p != Problem::NoRole).map(|&problem| Blocker::Request {
                member: id.clone(),
                role: member.role.clone(),
                action,
                problem,
            }));
            requests.push(Request { member: id.clone(), role: member.role.clone(), action, problems });
        }
    }
    match approval {
        None => blockers.push(Blocker::NotApproved),
        Some(approval) if approval.digest != digest => blockers.push(Blocker::Mismatch),
        Some(_) => {}
    }

    let mut inference = BTreeMap::new();
    let mut guidance = vec!["label".to_string(), "summary".to_string()];
    guidance.extend(spec.skills.keys().map(|id| format!("skills.{id}")));
    for name in spec.members.values().map(|m| &m.role).collect::<BTreeSet<_>>() {
        let Some(role) = here.roles.get(name) else { continue };
        inference.insert(name.clone(), role.inference.clone());
        let definition = (!role.definition.is_empty()).then_some("definition");
        guidance.extend(definition.into_iter().chain(role.advisory.iter().map(|a| a.field())).map(|field| format!("roles.{name}.{field}")));
    }
    Ok(Charter { digest, requests, inference, blockers, guidance })
}

/// The unit as it is exported, so a comment or the file's layout changes nothing
fn digest(unit: &Definition, project: &Project, here: &Installation) -> Result<String, String> {
    #[derive(Serialize)]
    struct Authority<'a> {
        format: &'static str,
        unit: String,
        project: &'a Project,
        operator: &'a Rights,
        #[serde(serialize_with = "sorted")]
        supported: &'a [Action],
        /// Those the unit names; one that is not there is in it as null
        roles: BTreeMap<&'a str, Option<&'a Role>>,
    }
    let authority = Authority {
        format: "agent-mcr/charter/v1",
        unit: unit.to_yaml()?,
        project,
        operator: &here.operator,
        supported: &here.supported,
        roles: unit.spec.members.values().map(|m| (m.role.as_str(), here.roles.get(&m.role))).collect(),
    };
    let text = serde_yaml::to_string(&authority).map_err(|e| e.to_string())?;
    Ok(Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect())
}

impl Project {
    fn binds(&self, input: Input) -> bool {
        let value = match input {
            Input::Issue => return true,
            Input::Repository => &self.repository,
            Input::Base => &self.base,
            Input::LocalBuild => &self.local_build,
            Input::CiEnvironment => &self.ci_environment,
        };
        value.as_ref().is_some_and(|v| !v.trim().is_empty())
    }
}

impl Rights {
    /// None when it is granted
    fn problem(&self, action: Action, denied: Problem, missing: Problem) -> Option<Problem> {
        if self.denied.contains(&action) {
            return Some(denied);
        }
        (!self.granted.contains(&action)).then_some(missing)
    }
}

impl Installation {
    fn problems(&self, role: &str, action: Action) -> Vec<Problem> {
        let unsupported = (!self.supported.contains(&action)).then_some(Problem::Unsupported);
        let operator = self.operator.problem(action, Problem::OperatorDenies, Problem::OperatorMissing);
        let role = match self.roles.get(role) {
            Some(role) => role.rights.problem(action, Problem::RoleDenies, Problem::RoleMissing),
            None => Some(Problem::NoRole),
        };
        [unsupported, operator, role].into_iter().flatten().collect()
    }
}

impl fmt::Display for Inference {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.endpoint {
            Some(e) => write!(f, "{} at {} ({})", e.id, e.base_url, e.api)?,
            None => f.write_str("the agent's own provider")?,
        }
        let named = [("model", &self.model), ("fallback model", &self.fallback_model), ("effort", &self.effort)];
        named.into_iter().filter_map(|(what, value)| Some((what, value.as_ref()?))).try_for_each(|(what, value)| write!(f, ", {what} {value}"))
    }
}

impl fmt::Display for Blocker {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Blocker::NotOptedIn { unit } => write!(f, "project: it has not opted in to {unit}"),
            Blocker::Unbound(input) => write!(f, "inputs: the project does not set {}", word(input)),
            Blocker::Role(fault) => f.write_str(fault),
            Blocker::NoExecutors { member, role } => write!(f, "members.{member}.role: {role}: it may start no session (limits.max_executors is 0), and the member directs builders"),
            Blocker::Request { member, role, action, problem } => {
                write!(f, "members.{member}.requests: {}: ", word(action))?;
                match problem {
                    Problem::Unsupported => f.write_str("this installation does not support it"),
                    Problem::OperatorDenies => f.write_str("denied to the operator, and a unit never has more than the operator's rights"),
                    Problem::OperatorMissing => f.write_str("nothing says that the operator has this right"),
                    Problem::NoRole => write!(f, "there is no role {role}"),
                    Problem::RoleDenies => write!(f, "the role {role} denies it, and a charter does not override a role"),
                    Problem::RoleMissing => write!(f, "the role {role} does not grant it"),
                }
            }
            Blocker::NotApproved => f.write_str("approval: this charter is not approved in the app"),
            Blocker::Mismatch => f.write_str("approval: it is for another charter; the unit, the project, a role or a right changed since"),
        }
    }
}

/// A set of actions: the order they are given in is not authority
fn sorted<S: Serializer>(actions: &[Action], to: S) -> Result<S::Ok, S::Error> {
    actions.iter().map(word).collect::<BTreeSet<_>>().serialize(to)
}

/// As the definition's file writes it
fn word<T: Serialize>(value: &T) -> String {
    serde_yaml::to_string(value).unwrap_or_default().trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::super::definition::FEATURE_DELIVERY;
    use super::*;

    /// The shipped unit where every request is granted: facts made up for the
    /// tests, not what any role of the app gives
    fn granted() -> (Definition, Project, Installation) {
        let unit = Definition::parse(FEATURE_DELIVERY).unwrap();
        let set = |s: &str| Some(s.to_string());
        let project = Project { unit: set("feature-delivery"), repository: set("acme/shop"), base: set("main"), local_build: set("make"), ci_environment: set("staging") };
        let mut here = Installation::default();
        for member in unit.spec.members.values() {
            let rules = ["lead", "implementer", "validator"].into_iter().find(|r| member.role.starts_with(r)).map(String::from);
            let rights = Rights { granted: member.requests.clone(), denied: vec![] };
            here.operator.granted.extend(&member.requests);
            here.roles.insert(member.role.clone(), Role { agent: "claude".into(), scratch_worktree: rules.as_deref() == Some("validator"), rules, rights, ..Role::default() });
        }
        here.supported = here.operator.granted.clone();
        (unit, project, here)
    }

    fn local(base_url: &str) -> Endpoint {
        Endpoint { id: "local".into(), base_url: base_url.into(), api: "anthropic-messages".into() }
    }

    fn lines(charter: &Charter) -> Vec<String> {
        charter.blockers.iter().map(|b| b.to_string()).collect()
    }

    /// What blocks it after a change that was approved as it then is
    fn blocked(change: impl FnOnce(&mut Project, &mut Installation)) -> Vec<String> {
        let (unit, mut project, mut here) = granted();
        change(&mut project, &mut here);
        let approval = AppApproval { digest: digest(&unit, &project, &here).unwrap() };
        lines(&preview(&unit, &project, &here, Some(&approval)).unwrap())
    }

    #[test]
    fn only_an_approved_charter_of_an_opted_in_project_is_clear() {
        assert_eq!(blocked(|_, _| ()), [""; 0]);
        let (unit, project, here) = granted();
        let charter = preview(&unit, &project, &here, None).unwrap();
        assert_eq!(charter.blockers, [Blocker::NotApproved]);
        assert!(charter.requests.iter().all(|r| r.problems.is_empty()));
        for other in [None, Some("other-unit".to_string())] {
            assert_eq!(blocked(|p, _| p.unit = other), ["project: it has not opted in to feature-delivery"]);
        }
    }

    #[test]
    fn a_right_needs_the_app_the_operator_and_the_role() {
        let push = Action::PushBranch;
        let at = |why: &str| vec![format!("members.engineer.requests: push-branch: {why}")];
        let role = |here: &mut Installation, change: fn(&mut Rights)| change(&mut here.roles.get_mut("implementer").unwrap().rights);
        // The grant is still there: a denial wins
        assert_eq!(blocked(|_, h| role(h, |r| r.denied.push(Action::PushBranch))), at("the role implementer denies it, and a charter does not override a role"));
        assert_eq!(blocked(|_, h| role(h, |r| r.granted.retain(|a| *a != Action::PushBranch))), at("the role implementer does not grant it"));
        assert_eq!(blocked(|_, h| h.operator.denied.push(push)), at("denied to the operator, and a unit never has more than the operator's rights"));
        assert_eq!(blocked(|_, h| h.operator.granted.retain(|a| *a != push)), at("nothing says that the operator has this right"));
        assert_eq!(blocked(|_, h| h.supported.retain(|a| *a != push)), at("this installation does not support it"));
    }

    #[test]
    fn a_missing_role_is_named_once() {
        let (unit, project, mut here) = granted();
        here.roles.remove("evaluator-claude");
        let charter = preview(&unit, &project, &here, None).unwrap();
        assert_eq!(lines(&charter)[0], "members.evaluator.role: evaluator-claude: there is no such role");
        assert_eq!(charter.blockers.len(), 2);
        let evaluator = charter.requests.iter().filter(|r| r.member == "evaluator");
        assert!(evaluator.clone().count() == 3 && evaluator.clone().all(|r| r.problems == [Problem::NoRole]));
    }

    #[test]
    fn the_project_sets_every_input_but_the_issue() {
        assert_eq!(
            blocked(|p, _| *p = Project { unit: p.unit.clone(), base: Some(" ".into()), ..Project::default() }),
            ["repository", "base", "local-build", "ci-environment"].map(|i| format!("inputs: the project does not set {i}"))
        );
    }

    #[test]
    fn a_change_to_authority_ends_the_approval() {
        let (unit, project, here) = granted();
        let approval = AppApproval { digest: digest(&unit, &project, &here).unwrap() };
        let changes: [fn(&mut Definition, &mut Project, &mut Installation); 26] = [
            |u, _, _| u.spec.skills["implement"].text.push_str("Push at once.\n"),
            |u, _, _| u.spec.skills["implement"].description.push('.'),
            |u, _, _| u.spec.delivery.max_rounds = 5,
            |u, _, _| u.spec.members["engineer"].max_sessions = 2,
            |_, p, _| p.repository = Some("acme/other".into()),
            |_, p, _| p.base = Some("release".into()),
            |_, p, _| p.local_build = Some("make all".into()),
            |_, p, _| p.ci_environment = Some("production".into()),
            |_, _, h| h.operator.granted.retain(|a| *a != Action::MergePr),
            |_, _, h| h.supported.retain(|a| *a != Action::MergePr),
            |_, _, h| h.operator.denied.push(Action::MergePr),
            |_, _, h| h.roles.get_mut("lead").unwrap().agent = "codex".into(),
            |_, _, h| h.roles.get_mut("lead").unwrap().rules = Some("implementer".into()),
            |_, _, h| h.roles.get_mut("lead").unwrap().scratch_worktree = true,
            |_, _, h| h.roles.get_mut("lead").unwrap().inference.endpoint = Some(Endpoint::default()),
            |_, _, h| h.roles.get_mut("lead").unwrap().inference.model = Some("opus".into()),
            |_, _, h| h.roles.get_mut("lead").unwrap().inference.fallback_model = Some("sonnet".into()),
            |_, _, h| h.roles.get_mut("lead").unwrap().inference.effort = Some("low".into()),
            |_, _, h| h.roles.get_mut("lead").unwrap().push = Some("delivery".into()),
            |_, _, h| h.roles.get_mut("lead").unwrap().mode = Some("auto".into()),
            |_, _, h| h.roles.get_mut("lead").unwrap().max_executors = Some(3),
            |_, _, h| h.roles.get_mut("lead").unwrap().only = Some(BTreeSet::new()),
            |_, _, h| _ = h.roles.get_mut("lead").unwrap().deny.insert("Bash(rm:*)".into()),
            // More than the member asks for, which no request shows
            |_, _, h| h.roles.get_mut("implementer").unwrap().rights.granted.push(Action::MergePr),
            |_, _, h| h.roles.get_mut("implementer").unwrap().rights.denied.push(Action::MergePr),
            |_, _, h| _ = h.roles.remove("evaluator-claude"),
        ];
        for (i, change) in changes.into_iter().enumerate() {
            let (mut unit, mut project, mut here) = granted();
            change(&mut unit, &mut project, &mut here);
            let charter = preview(&unit, &project, &here, Some(&approval)).unwrap();
            assert_eq!(charter.blockers.last(), Some(&Blocker::Mismatch), "change {i}");
            // Approved as it now is, that blocker is gone
            let again = AppApproval { digest: charter.digest };
            assert!(!preview(&unit, &project, &here, Some(&again)).unwrap().blockers.contains(&Blocker::Mismatch), "change {i}");
        }
    }

    /// Each is approved as the first and then becomes the second, both ways
    #[test]
    fn plan_first_owner_words_endpoint_and_definition_are_approved_as_they_are() {
        let (unit, project, plain) = granted();
        let changes: [fn(&mut Role); 4] = [
            |r| r.plan_first = true,
            |r| _ = r.owner_words.insert("restart".into()),
            |r| r.inference.endpoint = Some(local("http://127.0.0.1:11434")),
            |r| r.definition = "Merge small changes first.".into(),
        ];
        for (i, change) in changes.into_iter().enumerate() {
            let mut set = plain.clone();
            change(set.roles.get_mut("lead").unwrap());
            for (before, after) in [(&plain, &set), (&set, &plain)] {
                let approval = AppApproval { digest: digest(&unit, &project, before).unwrap() };
                assert_eq!(preview(&unit, &project, before, Some(&approval)).unwrap().blockers, [], "change {i}");
                assert_eq!(preview(&unit, &project, after, Some(&approval)).unwrap().blockers, [Blocker::Mismatch], "change {i}");
            }
        }
    }

    /// MCR-581: the id stays when the endpoint behind it is another
    #[test]
    fn where_a_role_sends_what_it_reads_is_shown_and_approved() {
        let (unit, project, mut here) = granted();
        here.roles.get_mut("lead").unwrap().inference = Inference { endpoint: Some(local("http://127.0.0.1:11434")), model: Some("qwen3:8b".into()), ..Inference::default() };
        here.roles.get_mut("implementer").unwrap().inference = Inference { model: Some("opus".into()), fallback_model: Some("sonnet".into()), effort: Some("high".into()), ..Inference::default() };
        let charter = preview(&unit, &project, &here, None).unwrap();
        let shown: Vec<_> = charter.inference.iter().map(|(role, to)| format!("{role}: {to}")).collect();
        assert_eq!(shown, [
            "evaluator-claude: the agent's own provider",
            "implementer: the agent's own provider, model opus, fallback model sonnet, effort high",
            "lead: local at http://127.0.0.1:11434 (anthropic-messages), model qwen3:8b",
            "validator-claude: the agent's own provider",
        ]);

        let approval = AppApproval { digest: charter.digest };
        assert_eq!(preview(&unit, &project, &here, Some(&approval)).unwrap().blockers, []);
        for endpoint in [local("http://gpu.example:11434"), Endpoint { api: "openai-chat".into(), ..local("http://127.0.0.1:11434") }] {
            here.roles.get_mut("lead").unwrap().inference.endpoint = Some(endpoint);
            assert_eq!(preview(&unit, &project, &here, Some(&approval)).unwrap().blockers, [Blocker::Mismatch]);
        }
    }

    #[test]
    fn who_directs_builders_may_start_sessions() {
        let limit = |role: &'static str, max| blocked(move |_, h| h.roles.get_mut(role).unwrap().max_executors = max);
        assert_eq!(limit("lead", Some(0)), ["members.supervisor.role: lead: it may start no session (limits.max_executors is 0), and the member directs builders"]);
        for (role, max) in [("lead", Some(1)), ("lead", None), ("implementer", Some(0)), ("validator-claude", Some(0))] {
            assert_eq!(limit(role, max), [""; 0], "{role} {max:?}");
        }
    }

    #[test]
    fn what_gives_no_authority_keeps_the_approval() {
        let (unit, project, mut here) = granted();
        let before = digest(&unit, &project, &here).unwrap();
        here.operator.granted.reverse();
        here.supported.extend(here.supported.clone());
        here.roles.insert("sre".into(), Role::default());
        here.roles.get_mut("lead").unwrap().advisory = vec![Advisory::Mcp];
        let commented = Definition::parse(&format!("# A comment\n{FEATURE_DELIVERY}")).unwrap();
        assert_eq!(digest(&commented, &project, &here).unwrap(), before);
    }

    #[test]
    fn guidance_is_told_apart_from_what_can_be_checked() {
        use Advisory::*;
        let (unit, project, mut here) = granted();
        let role = here.roles.get_mut("implementer").unwrap();
        role.advisory = vec![Mcp, Skills, Done, ReportCadence, TokensSoft, Reservations];
        role.definition = "Keep changes small.".into();
        let guidance = preview(&unit, &project, &here, None).unwrap().guidance;
        assert_eq!(guidance[..3], ["label", "summary", "skills.supervise"]);
        assert_eq!(guidance[7..], ["definition", "mcp", "skills", "contract.done", "contract.report_status_every_min", "limits.tokens_soft", "limits.reservations"].map(|f| format!("roles.implementer.{f}")));
        // Which skill a member has is checked, what the skill says is not
        assert!(ENFORCEABLE.contains(&"agent") && ENFORCEABLE.contains(&"members.*.skills"));
        assert!(ENFORCEABLE.iter().all(|at| !guidance.iter().any(|g| g == at)));
    }

    #[test]
    fn a_unit_that_was_not_checked_is_refused() {
        let (mut unit, project, here) = granted();
        unit.spec.delivery.max_rounds = 0;
        assert!(preview(&unit, &project, &here, None).unwrap_err().contains("delivery.max_rounds"));
    }
}
