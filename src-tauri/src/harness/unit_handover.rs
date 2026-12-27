//! When the operator replaces a lead under a different charter, the former
//! members cannot do more work. Save the evidence before exit clears it.
use super::{Harness, Message, Store, ENDED};
use serde::{Deserialize, Serialize};

/// The track keeps this part of the inbox message even when the harness's
/// prose is withheld. No terminal text, task bodies, folders or account ids.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

impl Store {
    fn retirement(&self, lead: &str, run: &str, id: &str, seat: &str) -> Result<Handover, String> {
        let missing = "Cannot confirm both members of this unit run";
        let incoming = self.sessions.get(lead).ok_or(missing)?;
        let member = self.sessions.get(id).ok_or(missing)?;
        if incoming.state == ENDED
            || incoming.unit_run.as_deref() != Some(run)
            || incoming.unit_member.as_deref() != Some("supervisor")
            || member.unit_run.as_deref() != Some(run)
            || member.unit_member.as_deref() != Some(seat)
            || !matches!(seat, "engineer" | "validator")
            || (seat == "engineer" && member.supervisor.as_deref() != Some(lead))
        {
            return Err(missing.into());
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
    pub(super) fn retire_member(
        &self,
        lead: &str,
        run: &str,
        id: &str,
        seat: &str,
    ) -> Result<serde_json::Value, String> {
        let message = self.record_retirement(lead, run, id, seat)?;
        self.hang_up_checked(id, |store| {
            if !store.messages.contains_key(&message.id)
                || Some(store.retirement(lead, run, id, seat)?) != message.unit_handover
            {
                return Err("The member changed after its handover".into());
            }
            Ok(())
        })
    }

    fn record_retirement(
        &self,
        lead: &str,
        run: &str,
        id: &str,
        seat: &str,
    ) -> Result<Message, String> {
        let message = self.update(|store| {
            let handover = store.retirement(lead, run, id, seat)?;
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
        let capture = || h.record_retirement("lead", &run, "worker", "engineer");
        assert!(h
            .record_retirement("lead", "other", "worker", "engineer")
            .is_err());
        assert!(h
            .record_retirement("lead", &run, "worker", "validator")
            .is_err());
        h.update(|s| s.sessions.get_mut("worker").unwrap().draft = true);
        assert!(capture().is_err());
        h.update(|s| s.sessions.get_mut("worker").unwrap().draft = false);
        capture().unwrap();
        h.record_retirement("lead", &run, "review", "validator")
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
}
