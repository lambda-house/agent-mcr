//! The charter preview (MCR-578) of the shipped unit against the shipped
//! roles. The app does not use the module yet, so it is compiled here, which
//! also runs its own tests. When `main.rs` gains `mod units`, this file can go.

#[path = "../src/units/charter.rs"]
mod charter;
#[path = "../src/units/definition.rs"]
mod definition;
#[path = "../src/secret_shape.rs"]
mod secret_shape;

use charter::{preview, AppApproval, Blocker, Installation, Problem, Project, Rights, Role};
use definition::{Action, Definition, FEATURE_DELIVERY};
use serde_yaml::Value;

/// Its rights are only what the seed itself says of the two actions it has a word for
fn seed_role(role: &Value) -> Role {
    let text = |v: &Value| v.as_str().map(String::from);
    let texts = |v: &Value| v.as_sequence().into_iter().flatten().filter_map(text).collect();
    let permissions = &role["permissions"];
    let no_delivery = permissions["deny_sets"].as_sequence().is_some_and(|sets| sets.iter().any(|s| s == "push-and-merge"));
    let both = || vec![Action::PushBranch, Action::MergePr];
    Role {
        agent: text(&role["agent"]).unwrap(),
        rules: text(&role["rules"]),
        mode: text(&permissions["mode"]),
        plan_first: permissions["plan_first"] == true,
        endpoint: text(&role["endpoint"]),
        push: text(&permissions["push"]),
        deny: texts(&permissions["deny"]),
        max_executors: role["limits"]["max_executors"].as_u64().map(|n| n as u32),
        owner_words: texts(&role["contract"]["owner_words"]),
        definition: text(&role["definition"]).unwrap_or_default(),
        scratch_worktree: permissions["worktree"] == "scratch",
        rights: Rights {
            granted: if permissions["push"] == "delivery" { both() } else { vec![] },
            denied: if no_delivery { both() } else { vec![] },
        },
        ..Role::default()
    }
}

fn seed() -> Installation {
    let seed: Value = serde_yaml::from_str(include_str!("../src/roles-seed.yaml")).unwrap();
    let roles = seed["roles"].as_mapping().unwrap().iter();
    Installation { roles: roles.map(|(name, role)| (name.as_str().unwrap().into(), seed_role(role))).collect(), ..Installation::default() }
}

#[test]
fn the_shipped_lead_without_plan_first_needs_a_new_approval() {
    let unit = Definition::parse(FEATURE_DELIVERY).unwrap();
    let mut here = seed();
    let approval = AppApproval { digest: preview(&unit, &Project::default(), &here, None).unwrap().digest };
    let mismatch = |here: &Installation| preview(&unit, &Project::default(), here, Some(&approval)).unwrap().blockers.contains(&Blocker::Mismatch);
    assert!(here.roles["lead"].plan_first && !mismatch(&here));
    here.roles.get_mut("lead").unwrap().plan_first = false;
    assert!(mismatch(&here));
}

#[test]
fn the_shipped_roles_do_not_carry_the_shipped_unit() {
    let unit = Definition::parse(FEATURE_DELIVERY).unwrap();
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
