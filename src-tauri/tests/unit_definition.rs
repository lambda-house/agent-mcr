//! The unit definition (MCR-501) against the files the app ships. The app
//! does not use the module yet, so it is compiled here, which also runs its
//! own tests. When `main.rs` gains `mod units`, this file can go.

#[path = "../src/secret_shape.rs"]
mod secret_shape;
#[path = "../src/units/definition.rs"]
mod definition;

use definition::{Action, Definition, LocalRole, ReviewSession, FEATURE_DELIVERY};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_yaml::Value;

/// What the Units screen's tests and its standalone page take for Rust's answers
#[derive(Deserialize)]
struct Fixture {
    definition: Box<RawValue>,
    exported: String,
    gaps: Vec<String>,
    faults: Vec<Fault>,
}

#[derive(Deserialize)]
struct Fault {
    from: String,
    to: String,
    error: String,
}

#[test]
fn the_shipped_unit_is_the_agreed_pilot() {
    let unit = Definition::parse(FEATURE_DELIVERY).unwrap().spec;
    let roles: Vec<_> = unit.members.iter().map(|(id, m)| (id.as_str(), m.role.as_str(), m.max_sessions)).collect();
    assert_eq!(roles, [("supervisor", "lead", 1), ("engineer", "implementer", 3), ("validator", "validator-claude", 1), ("evaluator", "evaluator-claude", 1)]);
    assert_eq!((unit.delivery.max_rounds, unit.delivery.review_session), (4, ReviewSession::FreshPerHead));
    let who = |action| unit.members.iter().filter(|(_, m)| m.requests.contains(&action)).map(|(id, _)| id.as_str()).collect::<Vec<_>>();
    assert_eq!(who(Action::MergePr), ["supervisor"]);
    // MCR-760: the engineer hands in, and only the lead delivers
    assert_eq!(unit.members["engineer"].requests, [Action::EditWorktree, Action::Build, Action::Test, Action::ReadCi]);
}

#[test]
fn workers_share_reading_and_wait_guidance_and_only_the_evaluator_posts_the_report() {
    let spec = Definition::parse(FEATURE_DELIVERY).unwrap().spec;
    let users = |skill: &str| {
        spec.members.iter().filter(|(_, m)| m.skills.iter().any(|id| id == skill))
            .map(|(name, _)| name.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(users("focused-work"), ["engineer", "validator"]);
    assert_eq!(users("evaluate"), ["evaluator"]);
    let evaluator = &spec.members["evaluator"];
    assert_eq!(evaluator.activation, definition::Activation::RunEnd);
    assert_eq!(evaluator.requests, [Action::ReadUsage, Action::ReadRunOutcomes, Action::PostEvaluation]);
}

/// MCR-711: the evidence goes criterion by criterion, from the assignment to the verdict
#[test]
fn a_hand_in_gives_evidence_for_each_acceptance_criterion() {
    let spec = Definition::parse(FEATURE_DELIVERY).unwrap().spec;
    for (skill, clauses) in [
        ("supervise", &[
            "Record the criteria with the unit tool before the first engineer starts, then assign full-stack work.",
            "Name the criteria by number in the assignment.",
            "Send the hand-in with them. The validator reads the criteria in the tool.",
            "Use the pull request text the engineer hands in. Check that it says what to look at, what was verified and what was not verified.",
        ][..]),
        ("implement", &[
            "Read the run's manifest and its numbered criteria with the unit tool.",
            // MCR-753: the runtime lets only the lead push
            "When both pass, record it with the unit tool and tell the supervisor which commit is ready for review.",
            "Never push, and never open or update a pull request: the supervisor does both.",
            "After a finding, fix it, then build, test, commit and record again without asking.",
            "Hand in one line per acceptance criterion, under its number: where it is met (file or behaviour), the test or command that shows it, and the result.",
            "List a criterion with no evidence as not verified.",
            "Hand in the pull request text for the supervisor to use, in three parts: what to look at, what was verified and what was not verified.",
        ]),
        ("verify", &[
            "Check the evidence in the hand-in for each acceptance criterion, and record each number as met, not met or not checked. Approve only when every one is met.",
            "Compare the criteria with the issue, and say what they leave out of it.",
        ]),
    ] {
        // The file wraps its lines
        let text = spec.skills[skill].text.split_whitespace().collect::<Vec<_>>().join(" ");
        for clause in clauses {
            assert!(text.contains(clause), "{skill}: {clause}");
        }
    }
}

#[test]
fn an_export_reads_back_the_same() {
    let unit = Definition::parse(FEATURE_DELIVERY).unwrap();
    let text = unit.to_yaml().unwrap();
    let again = Definition::parse(&text).unwrap();
    assert_eq!(again, unit);
    assert_eq!(again.to_yaml().unwrap(), text);
}

#[test]
fn what_cannot_be_read_back_is_not_exported() {
    let unit = Definition::parse(FEATURE_DELIVERY).unwrap();
    let mut unnamed = unit.clone();
    unnamed.metadata.name = "No Name".into();
    assert!(unnamed.to_yaml().unwrap_err().contains("metadata.name"));
    // Each skill is within its own limit, the file is not
    let mut large = unit;
    large.spec.skills.values_mut().for_each(|s| s.text = "x".repeat(64 * 1024));
    assert!(large.to_yaml().unwrap_err().contains("larger than 256 KB"));
}

#[test]
fn roles_are_looked_up_in_the_local_file() {
    let seed: Value = serde_yaml::from_str(include_str!("../src/roles-seed.yaml")).unwrap();
    let find = |name: &str| {
        let role = seed["roles"].get(name)?;
        Some(LocalRole { agent: role["agent"].as_str()?, rules: role["rules"].as_str(), scratch_worktree: role["permissions"]["worktree"] == "scratch" })
    };
    let mut unit = Definition::parse(FEATURE_DELIVERY).unwrap().spec;

    // Whatever the seed offers as evaluator, it has the other three
    let faults = unit.check_roles(find).unwrap();
    assert!(faults.iter().all(|f| f.starts_with("members.evaluator.")), "{faults:?}");
    // A role that is not there is named
    let without = |name: &str| (name != "evaluator-claude").then(|| find(name)).flatten();
    assert_eq!(unit.check_roles(without).unwrap(), ["members.evaluator.role: evaluator-claude: there is no such role"]);

    unit.members["evaluator"].role = "lead".into();
    unit.members["validator"].role = "implementer".into();
    unit.members["engineer"].role = "implementer-codex".into();
    let faults = unit.check_roles(find).unwrap();
    assert_eq!(faults.len(), 3, "{faults:?}");
    assert!(faults[0].contains("does not run on claude") && faults[1].contains("rules of a validator") && faults[2].contains("neither builds"), "{faults:?}");

    // The seed gives the Supervisor no `rules`, as a plain role has none
    unit.members["evaluator"].role = "supervisor".into();
    assert!(unit.check_roles(find).unwrap_err().contains("members.evaluator.role: the Supervisor"));
}

/// The page has no parser of its own: where this fails, the fixture is old
#[test]
fn the_screens_fixture_is_what_this_parser_says() {
    let fixture: Fixture = serde_json::from_str(include_str!("../../src/components/units/feature-delivery.fixture.json")).unwrap();
    let unit = Definition::parse(FEATURE_DELIVERY).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(fixture.definition.get()).unwrap(), serde_json::to_value(&unit).unwrap());
    assert_eq!(fixture.exported, unit.to_yaml().unwrap());
    // Also in order, which the page shows: JSON is YAML
    assert_eq!(Definition::parse(fixture.definition.get()).unwrap().to_yaml().unwrap(), fixture.exported);

    assert!(!fixture.faults.is_empty());
    for Fault { from, to, error } in fixture.faults {
        assert_eq!(FEATURE_DELIVERY.matches(&from).count(), 1, "{from}");
        assert_eq!(Definition::parse(&FEATURE_DELIVERY.replace(&from, &to)).unwrap_err(), error);
    }

    // No evaluator's role, and a validator's without its scratch worktree
    let find = |name: &str| match name {
        "lead" => Some(LocalRole { agent: "claude", rules: Some("lead"), scratch_worktree: false }),
        "implementer" => Some(LocalRole { agent: "claude", rules: Some("implementer"), scratch_worktree: false }),
        "validator-claude" => Some(LocalRole { agent: "claude", rules: Some("validator"), scratch_worktree: false }),
        _ => None,
    };
    assert_eq!(unit.spec.check_roles(find).unwrap(), fixture.gaps);
}
