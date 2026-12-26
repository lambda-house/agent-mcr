//! The charter preview (MCR-578) of the shipped unit against the shipped
//! roles. The app does not use the module yet, so it is compiled here, which
//! also runs its own tests. When `main.rs` gains `mod units`, this file can go.

#[path = "../src/units/charter.rs"]
mod charter;
#[path = "../src/units/definition.rs"]
mod definition;
#[path = "../src/secret_shape.rs"]
mod secret_shape;

use charter::{preview, AppApproval, Blocker, Endpoint, Inference, Installation, Problem, Project, Rights, Role};
use definition::{Action, Definition, FEATURE_DELIVERY};
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The rules of a deny set, read from where the harness holds them: a copy
/// here would go on passing after they changed
fn deny_set(name: &str) -> Vec<String> {
    let (constant, count) = match name {
        "force-push" => ("FORCE_PUSH_DENIES", 14),
        "push-and-merge" => ("NO_DELIVERY_DENIES", 2),
        other => panic!("a deny set this test does not know: {other}"),
    };
    let head = format!("pub const {constant}: [&str; {count}] = [");
    let (_, rest) = include_str!("../src/profiles.rs").split_once(&head).expect(constant);
    let code = rest.split_once("];").unwrap().0.lines().filter(|l| !l.trim_start().starts_with("//"));
    let rules: Vec<_> = code.flat_map(|l| l.split('"').skip(1).step_by(2)).map(String::from).collect();
    assert_eq!(rules.len(), count, "{constant}");
    rules
}

/// As `roles::expand` and `inference::Settings::resolve` answer for a role of
/// the file. They are not in reach here, as the app is no library; what will
/// call the module takes their own answers. `defaults` is by agent
fn expanded(role: &Value, defaults: &BTreeMap<&str, Endpoint>) -> Role {
    let text = |v: &Value| v.as_str().map(String::from);
    let texts = |v: &Value| v.as_sequence().into_iter().flatten().filter_map(text).collect::<BTreeSet<_>>();
    let permissions = &role["permissions"];
    let mut deny = texts(&permissions["deny"]);
    deny.extend(texts(&permissions["deny_sets"]).iter().flat_map(|set| deny_set(set)));
    assert!(role["endpoint"].is_null(), "no shipped role names an endpoint");
    let (agent, model, fallback_model) = (text(&role["agent"]).unwrap(), text(&role["model"]), text(&role["fallback_model"]));
    // A role that names a model means its agent's own provider
    let endpoint = defaults.get(agent.as_str()).filter(|_| model.is_none() && fallback_model.is_none()).cloned();
    // Only what the rules say of the two actions they have a word for
    let delivery = [("Bash(git push:*)", Action::PushBranch), ("Bash(gh pr merge:*)", Action::MergePr)];
    Role {
        rules: text(&role["rules"]),
        mode: text(&permissions["mode"]),
        plan_first: permissions["plan_first"] == true,
        inference: Inference { endpoint, model, fallback_model, effort: text(&role["effort"]) },
        push: text(&permissions["push"]),
        only: (!permissions["only"].is_null()).then(|| texts(&permissions["only"])),
        max_executors: role["limits"]["max_executors"].as_u64().map(|n| n as u32),
        owner_words: texts(&role["contract"]["owner_words"]),
        definition: text(&role["definition"]).unwrap_or_default().trim_end().into(),
        scratch_worktree: permissions["worktree"] == "scratch",
        rights: Rights {
            granted: delivery.iter().filter(|_| permissions["push"] == "delivery").map(|d| d.1).collect(),
            denied: delivery.iter().filter(|d| deny.contains(d.0)).map(|d| d.1).collect(),
        },
        agent,
        deny,
        ..Role::default()
    }
}

/// The shipped roles after `change` to the file
fn changed_seed(defaults: &BTreeMap<&str, Endpoint>, change: impl FnOnce(&mut Value)) -> Installation {
    let mut seed: Value = serde_yaml::from_str(include_str!("../src/roles-seed.yaml")).unwrap();
    change(&mut seed["roles"]);
    let roles = seed["roles"].as_mapping().unwrap().iter();
    Installation { roles: roles.map(|(name, role)| (name.as_str().unwrap().into(), expanded(role, defaults))).collect(), ..Installation::default() }
}

fn seed() -> Installation {
    changed_seed(&BTreeMap::new(), |_| ())
}

/// Whether what was approved `before` is another charter `after`
fn ends_the_approval(before: &Installation, after: &Installation) -> bool {
    let unit = Definition::parse(FEATURE_DELIVERY).unwrap();
    let approval = AppApproval { digest: preview(&unit, &Project::default(), before, None).unwrap().digest };
    let mismatch = |here| preview(&unit, &Project::default(), here, Some(&approval)).unwrap().blockers.contains(&Blocker::Mismatch);
    assert!(!mismatch(before));
    mismatch(after)
}

/// MCR-582: a set is a name in the file and rules in the profile
#[test]
fn a_deny_set_is_approved_as_the_rules_it_stands_for() {
    let here = seed();
    assert_eq!(here.roles["lead"].deny, deny_set("force-push").into_iter().collect());
    assert_eq!(here.roles["lead"].rights.denied, []);
    assert_eq!(here.roles["implementer"].rights.denied, [Action::PushBranch, Action::MergePr]);

    let none = BTreeMap::new();
    let without = changed_seed(&none, |roles| _ = roles["lead"]["permissions"].as_mapping_mut().unwrap().remove("deny_sets"));
    assert!(without.roles["lead"].deny.is_empty() && ends_the_approval(&here, &without));
    // One rule of the set less
    let mut fewer = seed();
    fewer.roles.get_mut("lead").unwrap().deny.pop_first();
    assert!(ends_the_approval(&here, &fewer));
    // The same rules written out are the same authority
    let written = changed_seed(&none, |roles| {
        let permissions = roles["lead"]["permissions"].as_mapping_mut().unwrap();
        permissions.remove("deny_sets");
        permissions.insert("deny".into(), deny_set("force-push").into());
    });
    assert!(!ends_the_approval(&here, &written));

    // Beside its own `push: delivery`: the denial wins
    let both = changed_seed(&none, |roles| roles["lead"]["permissions"]["deny_sets"] = vec!["force-push", "push-and-merge"].into());
    assert!(ends_the_approval(&here, &both));
    let charter = preview(&Definition::parse(FEATURE_DELIVERY).unwrap(), &Project::default(), &both, None).unwrap();
    let merge = charter.requests.iter().find(|r| r.action == Action::MergePr).unwrap();
    assert!(merge.problems.contains(&Problem::RoleDenies));
}

/// MCR-581: nothing the role's file names has changed but the model
#[test]
fn a_role_without_a_model_goes_to_its_agents_default_endpoint() {
    let local = |base_url: &str| BTreeMap::from([("claude", Endpoint { id: "local".into(), base_url: base_url.into(), api: "anthropic-messages".into() })]);
    let (here, there) = (local("http://127.0.0.1:11434"), local("http://gpu.example:11434"));
    let shipped = changed_seed(&here, |_| ());
    assert_eq!(shipped.roles["lead"].inference.endpoint, None);
    // Every role of the unit names a model, so the default reaches none of them
    assert!(!ends_the_approval(&shipped, &seed()));
    let unmodelled = |roles: &mut Value| _ = roles["lead"].as_mapping_mut().unwrap().remove("model");
    let uses_default = changed_seed(&here, unmodelled);
    assert_eq!(uses_default.roles["lead"].inference.endpoint.as_ref(), here.get("claude"));
    assert!(ends_the_approval(&shipped, &uses_default));
    assert!(ends_the_approval(&uses_default, &changed_seed(&there, unmodelled)));
    assert!(ends_the_approval(&uses_default, &changed_seed(&BTreeMap::new(), unmodelled)));
}

/// MCR-583: the address and the API stay, only the name is another
#[test]
fn the_id_of_an_endpoint_alone_needs_a_new_approval() {
    let named = |id: &str| {
        let endpoint = Endpoint { id: id.into(), base_url: "http://127.0.0.1:11434".into(), api: "anthropic-messages".into() };
        let mut here = seed();
        here.roles.get_mut("lead").unwrap().inference.endpoint = Some(endpoint);
        here
    };
    assert!(!ends_the_approval(&named("local"), &named("local")));
    assert!(ends_the_approval(&named("local"), &named("gateway")));
}

#[test]
fn the_shipped_lead_without_plan_first_needs_a_new_approval() {
    let (here, mut changed) = (seed(), seed());
    assert!(here.roles["lead"].plan_first);
    changed.roles.get_mut("lead").unwrap().plan_first = false;
    assert!(ends_the_approval(&here, &changed));
}

#[test]
fn the_shipped_roles_do_not_carry_the_shipped_unit() {
    let mut unit = Definition::parse(FEATURE_DELIVERY).unwrap();
    // As a preset saved before MCR-760 does: the role still refuses it
    unit.spec.members["engineer"].requests.extend([Action::PushBranch, Action::OpenPr]);
    let mut here = seed();
    // Whatever the seed offers as evaluator, this installation has none
    here.roles.remove("evaluator-claude");
    let requested = unit.spec.members.values().flat_map(|m| m.requests.clone());
    here.supported = requested.clone().collect();
    here.operator.granted = requested.collect();

    let charter = preview(&unit, &Project::default(), &here, None).unwrap();
    let lines: Vec<_> = charter.blockers.iter().map(|b| b.to_string()).collect();
    for expected in [
        "project: it has not opted in to feature-delivery",
        "members.evaluator.role: evaluator-claude: there is no such role",
        "members.engineer.requests: push-branch: the role implementer denies it, and a charter does not override a role",
        "members.engineer.requests: open-pr: the role implementer does not grant it",
        "approval: this charter is not approved in the app",
    ] {
        assert!(lines.iter().any(|l| l == expected), "{expected}\n{lines:#?}");
    }
    let problems = |action| charter.requests.iter().find(|r| r.action == action).unwrap().problems.clone();
    assert_eq!(problems(Action::MergePr), []);
    assert_eq!(problems(Action::PushBranch), [Problem::RoleDenies]);
}
