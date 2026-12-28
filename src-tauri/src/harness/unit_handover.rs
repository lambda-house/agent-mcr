//! When the operator replaces a lead under a different charter, the former
//! members cannot do more work. Save the evidence before exit clears it.
use super::{held, now_ms, Harness, Message, Store, ENDED, HELD_LINE};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The track keeps this part of the inbox message even when the harness's
/// prose is withheld. No terminal text, task bodies, folders or account ids.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Handover {
    run: String,
    session: String,
    seat: String,
    state: String,
    refs: Vec<String>,
    open_tasks: Vec<String>,
    waits: Vec<String>,
    questions: Vec<String>,
    unread: usize,
    last_report: Option<String>,
    last_task: Option<(String, String)>,
}

const MAY_HOLD_A_LINE: &str = "The harness has no record of this session, and the operator may have typed in it";

/// What is known of a member's launch.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Launch {
    Confirmed,
    /// Never confirmed, and the runner lists it as this member of the run.
    /// `typed`: the runner does not say that no key ever went in.
    Listed { typed: bool },
    /// Never confirmed, and the runner does not say that.
    Unknown,
}

impl Store {
    /// `launch`: only a confirmed engineer was attached to `lead`.
    fn retirement(
        &self,
        lead: &str,
        run: &str,
        id: &str,
        seat: &str,
        launch: Launch,
    ) -> Result<Handover, String> {
        let missing = "Cannot confirm both members of this unit run";
        let incoming = self.sessions.get(lead).ok_or(missing)?;
        if incoming.state == ENDED
            || incoming.unit_run.as_deref() != Some(run)
            || incoming.unit_member.as_deref() != Some("supervisor")
        {
            return Err(missing.into());
        }
        let Some(member) = self.sessions.get(id) else {
            // Its launch ended before the store had a record: nothing was
            // assigned, and the runner's list says whose it is
            return match launch {
                // Nor did the store hear of a line in its input box
                Launch::Listed { typed: true } => Err(MAY_HOLD_A_LINE.into()),
                Launch::Listed { typed: false } => Ok(Handover {
                    run: run.into(),
                    session: id.into(),
                    seat: seat.into(),
                    state: "unconfirmed".into(),
                    ..Handover::default()
                }),
                _ => Err(missing.into()),
            };
        };
        if member.unit_run.as_deref() != Some(run)
            || member.unit_member.as_deref() != Some(seat)
            || !matches!(seat, "engineer" | "validator")
            || (seat == "engineer"
                && launch == Launch::Confirmed
                && member.supervisor.as_deref() != Some(lead))
        {
            return Err(missing.into());
        }
        if !member.draft && held(member, now_ms()) {
            return Err(HELD_LINE.into());
        }
        if member.draft
            || member.unsent.is_some()
            || !member.child_asks.is_empty()
            || member
                .attention
                .as_ref()
                .is_some_and(|a| a.kind != "notification")
        {
            return Err(
                "The operator must resolve pending input or attention before retirement".into(),
            );
        }
        let tasks = self.tasks.values().filter(|t| t.session == id);
        Ok(Handover {
            run: run.into(),
            session: id.into(),
            seat: seat.into(),
            state: member.state.clone(),
            refs: member
                .refs
                .iter()
                .chain(member.self_links.iter().map(|l| &l.key))
                .cloned()
                .collect(),
            open_tasks: tasks
                .clone()
                .filter(|t| t.open())
                .map(|t| t.id.clone())
                .collect(),
            last_task: tasks
                .filter(|t| !t.open())
                .max_by_key(|t| (t.finished, t.created))
                .map(|t| (t.id.clone(), t.state.clone())),
            waits: self.open_waits(id).iter().map(|w| w.id.clone()).collect(),
            questions: self
                .messages
                .values()
                .filter(|m| (m.from == id || m.to == id) && self.open_question(m))
                .map(|m| m.id.clone())
                .collect(),
            unread: self.unread(id),
            last_report: self
                .reports
                .iter()
                .rev()
                .find(|r| r.session == id)
                .map(|r| r.id.clone()),
        })
    }
}

impl Harness {
    /// The caller holds the unit, lifecycle and member writer locks. An
    /// unsuccessful write or a changed snapshot leaves the member running.
    /// `confirmed`: whether the run's history confirms the member's launch.
    /// Returns whether its checkout stays for work handed over, asked before
    /// the exit closes its waits.
    pub(super) fn retire_member(
        &self,
        lead: &str,
        run: &str,
        id: &str,
        seat: &str,
        confirmed: bool,
    ) -> Result<bool, String> {
        // A key the app has not told of yet may begin the operator's next line
        let keys = self.keys_so_far(id)?;
        let launch = if confirmed {
            Launch::Confirmed
        } else if self
            .runner_list_for_worktree(Duration::from_secs(1))?
            .iter()
            .any(|row| {
                row["id"] == id
                    && row["meta"]["unitRun"] == run
                    && row["meta"]["unitMember"] == seat
            })
        {
            Launch::Listed { typed: keys != Some(0) }
        } else {
            Launch::Unknown
        };
        let message = self.record_retirement(lead, run, id, seat, launch)?;
        let mut keep = false;
        self.hang_up_checked(id, |store| {
            if !store.messages.contains_key(&message.id)
                || Some(store.retirement(lead, run, id, seat, launch)?) != message.unit_handover
            {
                return Err("The member changed after its handover".into());
            }
            keep = store.keeps_for_handover(id);
            Ok(())
        })?;
        Ok(keep)
    }

    fn record_retirement(
        &self,
        lead: &str,
        run: &str,
        id: &str,
        seat: &str,
        launch: Launch,
    ) -> Result<Message, String> {
        let message = self.update(|store| {
            let handover = store.retirement(lead, run, id, seat, launch)?;
            Ok::<_, String>(store.post(Message {
                to: lead.into(),
                text: format!("Unit {run} handover from {seat} mcr:{id} before shutdown. Check unitHandover and track_read for outstanding work. Wait for exit confirmation. Only the current charter applies."),
                unit_handover: Some(handover),
                ..Message::default()
            }))
        })?;
        if self.unrecorded() {
            return Err("Could not save a current handover".into());
        }
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Task, Tracked, Wait};
    use crate::runner::lock;
    use serde_json::json;

    #[test]
    fn retirement_reaches_the_new_lead_and_journal_before_exit() {
        let dir = tempfile::tempdir().unwrap();
        let h = Harness::open(dir.path());
        h.track(crate::tracker::Tracker::open(dir.path()));
        let run = "a".repeat(32);
        h.update(|s| {
            for (id, seat) in [
                ("lead", "supervisor"),
                ("worker", "engineer"),
                ("review", "validator"),
            ] {
                s.sessions.insert(
                    id.into(),
                    Tracked {
                        state: "working".into(),
                        profile: "claude".into(),
                        unit_run: Some(run.clone()),
                        unit_member: Some(seat.into()),
                        supervisor: (id == "worker").then(|| "lead".into()),
                        ..Tracked::default()
                    },
                );
            }
            s.tasks.insert(
                "t1".into(),
                Task {
                    id: "t1".into(),
                    session: "worker".into(),
                    state: "working".into(),
                    text: "private prompt".into(),
                    ..Task::default()
                },
            );
            s.waits.insert(
                "w1".into(),
                Wait {
                    id: "w1".into(),
                    session: "worker".into(),
                    created: 1,
                    ..Wait::default()
                },
            );
        });
        let capture = || h.record_retirement("lead", &run, "worker", "engineer", Launch::Confirmed);
        assert!(h
            .record_retirement("lead", "other", "worker", "engineer", Launch::Confirmed)
            .is_err());
        assert!(h
            .record_retirement("lead", &run, "worker", "validator", Launch::Confirmed)
            .is_err());
        h.update(|s| s.sessions.get_mut("worker").unwrap().draft = true);
        assert!(capture().is_err());
        h.update(|s| s.sessions.get_mut("worker").unwrap().draft = false);
        capture().unwrap();
        h.record_retirement("lead", &run, "review", "validator", Launch::Confirmed)
            .unwrap();
        let inbox = h.agent_tool("lead", "read_inbox", &json!({})).unwrap();
        let messages = inbox["messages"].as_array().unwrap();
        let snapshot = messages
            .iter()
            .find(|m| m["unitHandover"]["session"] == "worker")
            .unwrap();
        assert_eq!(snapshot["unitHandover"]["openTasks"], json!(["t1"]));
        assert_eq!(snapshot["unitHandover"]["waits"], json!(["w1"]));
        assert!(!snapshot.to_string().contains("private prompt"));
        assert!(messages
            .iter()
            .any(|m| m["unitHandover"]["seat"] == "validator"));
        assert!(h.tracker.get().unwrap().emptied());
        let history = h.track_read(Some("lead"), &json!({})).unwrap().to_string();
        assert!(
            history.contains("unitHandover") && history.contains("openTasks"),
            "{history}"
        );
        assert_eq!(lock(&h.store).sessions["worker"].state, "working");
    }

    #[cfg(unix)]
    fn member(run: &str, seat: &str, up: Option<&str>) -> Tracked {
        Tracked {
            state: "working".into(),
            profile: "claude".into(),
            unit_run: Some(run.into()),
            unit_member: Some(seat.into()),
            supervisor: up.map(str::to_owned),
            ..Tracked::default()
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_member_is_not_retired_while_the_operator_may_be_typing_in_it() {
        use std::sync::{Arc, Mutex};
        let base = crate::ipc::test_socket_dir("unitretire");
        std::fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        crate::runner::set_consent(dir.path(), true).unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let (_, server) = crate::harness::tests::recording_runner(
            dir.path(),
            events.clone(),
            std::time::Duration::ZERO,
            false,
        );
        let h = Harness::open(dir.path());
        let run = "a".repeat(32);
        h.update(|s| {
            s.sessions
                .insert("lead".into(), member(&run, "supervisor", None));
            s.sessions
                .insert("worker".into(), member(&run, "engineer", Some("lead")));
        });
        h.runner(json!({"op":"spawn","id":"worker"})).unwrap();
        let retire = || h.retire_member("lead", &run, "worker", "engineer", true);
        let keys = |set| {
            h.runner(json!({"op":"test-set","id":"worker","set":set}))
                .unwrap()
        };
        keys(json!({"viewInputs":1,"inputPending":0,"viewQuiet":100}));
        assert_eq!(retire().unwrap_err(), HELD_LINE);
        keys(json!({"viewQuiet":60_000}));
        h.update(|s| s.sessions.get_mut("worker").unwrap().typed = now_ms());
        assert_eq!(retire().unwrap_err(), HELD_LINE);
        // Nobody is told of a shutdown that did not begin
        assert!(lock(&h.store).messages.is_empty());
        assert!(!lock(&events).iter().any(|e| e.starts_with("signal")));
        h.update(|s| s.sessions.get_mut("worker").unwrap().typed = 0);
        retire().unwrap();
        assert_eq!(lock(&events).last().unwrap(), "signal worker");
        crate::harness::tests::stop_test_runner(dir.path(), server);
    }

    /// The store hears of no draft in a session it has no record of. A key at
    /// any time may have begun a line that still stands there.
    #[cfg(unix)]
    #[test]
    fn a_member_without_a_record_is_retired_only_if_nothing_was_typed_in_it() {
        use std::sync::{Arc, Mutex};
        let base = crate::ipc::test_socket_dir("unitunknown");
        std::fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        crate::runner::set_consent(dir.path(), true).unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let (_, server) = crate::harness::tests::recording_runner(
            dir.path(),
            events.clone(),
            std::time::Duration::ZERO,
            false,
        );
        let h = Harness::open(dir.path());
        let run = "a".repeat(32);
        h.update(|s| {
            s.sessions
                .insert("lead".into(), member(&run, "supervisor", None));
        });
        h.runner(json!({"op":"spawn","id":"late","meta":{"unitRun":run,"unitMember":"engineer"}}))
            .unwrap();
        let retire = || h.retire_member("lead", &run, "late", "engineer", false);
        // A runner from before the count, then a line typed a minute ago
        for set in [
            json!({}),
            json!({"viewInputs":1,"inputPending":0,"viewQuiet":60_000}),
        ] {
            h.runner(json!({"op":"test-set","id":"late","set":set}))
                .unwrap();
            assert_eq!(retire().unwrap_err(), MAY_HOLD_A_LINE, "{set}");
        }
        assert!(lock(&h.store).messages.is_empty());
        assert!(!lock(&events).iter().any(|e| e.starts_with("signal")));
        h.runner(
            json!({"op":"test-set","id":"late","set":{"viewInputs":0,"viewQuiet":null}}),
        )
        .unwrap();
        retire().unwrap();
        assert_eq!(lock(&events).last().unwrap(), "signal late");
        crate::harness::tests::stop_test_runner(dir.path(), server);
    }
}
