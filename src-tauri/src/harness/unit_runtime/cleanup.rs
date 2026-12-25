//! A Unit owns its sessions, including validators outside the lead's executor tree.
//! An idle session has no implied expiry. Only its final report releases it.
use super::SERIAL;
use crate::harness::{Harness, Process, Store, ENDED};
use crate::runner::{lock, now_ms};
use serde_json::{json, Value};

impl Store {
    fn finished_unit(&self, id: &str) -> Option<(&str, &str, &str)> {
        let t = self.sessions.get(id)?;
        let run = t.unit_run.as_deref().filter(|run| super::hex(run, 32))?;
        let member = t.unit_member.as_deref()?;
        let handoff = t.unit_handoff.as_deref().filter(|s| !s.is_empty())?;
        let report = self.reports.iter().rev().find(|r| r.session == id)?;
        if report.id != handoff
            || report.kind != "done"
            || report.created < t.launched
            || !matches!(member, "engineer" | "validator" | "supervisor")
            || !t.hooked
            || !t.precise
            || t.turn_ended < report.created
            || t.foreign.is_some()
            || t.pending_report.is_some()
            || !t.child_asks.is_empty()
            || t.claimed.is_some()
            || !t.awaits.is_empty()
            || t.attention
                .as_ref()
                .is_some_and(|a| a.report.as_deref() != Some("done"))
            || self.restarting.contains(id)
            || self.cockpit.points_at(id)
            || self.idle_to_end(id).is_err()
            || !self.open_waits(id).is_empty()
            || self.unread(id) != 0
            || self
                .messages
                .values()
                .any(|m| (m.from == id || m.to == id) && self.open_question(m))
            || self
                .tasks
                .values()
                .any(|task| (task.by == id && task.open()) || (task.session == id && task.created > report.created))
            || (member == "supervisor"
                && self
                    .sessions
                    .iter()
                    .any(|(other, member)| other != id && member.unit_run == t.unit_run && member.state != ENDED))
        {
            return None;
        }
        Some((run, member, handoff))
    }
}

// A missing table, a stale PID, or an unreadable descendant cannot prove
// that the member is quiet. Require a fresh sample even if Live cached [].
fn readable(command: &str) -> bool {
    // When arguments cannot be read, ps can show only (name) or [name].
    !command.trim().is_empty() && !command.trim_start().starts_with(['(', '['])
}

fn quiet_tree(table: &[Process], root: i32) -> bool {
    if root <= 0 || !table.iter().any(|p| p.pid == root && readable(&p.command)) {
        return false;
    }
    let mut seen = std::collections::BTreeSet::from([root]);
    let mut pending = vec![root];
    while let Some(parent) = pending.pop() {
        for child in table.iter().filter(|p| p.parent == parent) {
            if !seen.insert(child.pid)
                || !readable(&child.command)
                || crate::harness::shell_kind(child.command.trim_start().trim_start_matches('-')).is_some()
            {
                return false;
            }
            pending.push(child.pid);
        }
    }
    true
}

fn matches_member(rows: &[Value], id: &str, run: &str, member: &str, processes: impl Fn() -> Vec<Process>) -> bool {
    rows.iter().any(|row| {
        row["id"] == id
            && row["exit"].is_null()
            && row["meta"]["unitRun"] == run
            && row["meta"]["unitMember"] == member
            && row["shells"].as_array().is_some_and(Vec::is_empty)
            && row["pid"].as_i64().and_then(|pid| i32::try_from(pid).ok()).is_some_and(|pid| quiet_tree(&processes(), pid))
            && !row["subagents"]
                .as_array()
                .is_some_and(|list| list.iter().any(|a| a["finished"] != true))
    }) && (member != "supervisor"
        || !rows
            .iter()
            .any(|row| row["id"] != id && row["meta"]["unitRun"] == run && row["exit"].is_null()))
}

impl Harness {
    pub(in crate::harness) fn close_finished_units(&self) {
        self.close_units_at(now_ms());
    }

    pub(super) fn close_units_at(&self, now: u64) {
        self.close_units_with(now, crate::harness::process_table);
    }

    pub(super) fn close_units_with(&self, now: u64, processes: impl Fn() -> Vec<Process>) {
        let candidates: Vec<_> = {
            let store = lock(&self.store);
            store
                .sessions
                .keys()
                .filter_map(|id| {
                    let (run, member, report) = store.finished_unit(id)?;
                    let t = &store.sessions[id];
                    if now.saturating_sub(t.turn_ended) < 5000 || crate::harness::held(t, now) {
                        return None;
                    }
                    Some((id.clone(), run.to_owned(), member.to_owned(), report.to_owned()))
                })
                .collect()
        };
        if candidates.is_empty() || self.frozen {
            return;
        }
        // Same order as a Unit launch. Defer to launches and manual closes.
        let Ok(_serial) = SERIAL.try_lock() else { return };
        let Ok(_lifecycle) = self.worktree_lifecycle.try_lock() else {
            return;
        };
        for (id, run, member, report) in candidates {
            let Ok(rows) = self.session_rows(false) else { return };
            if !matches_member(&rows, &id, &run, &member, &processes) {
                continue;
            }
            // The first cached subagent list may still be empty after a service restart.
            let (agent, transcript, conversation) = {
                let store = lock(&self.store);
                let Some(t) = store.sessions.get(&id) else { continue };
                let agent = crate::agents::adapter(&t.profile);
                if !agent.unit_cleanup() || t.endpoint_home.is_some() {
                    continue;
                }
                (agent, t.transcript.clone(), t.agent_session.clone())
            };
            let Ok(home) = self.launch_home() else { return };
            if agent
                .subagents(
                    &home,
                    transcript.as_deref(),
                    conversation.as_deref(),
                    now.saturating_sub(3_600_000),
                )
                .iter()
                .any(|a| !a.finished)
            {
                continue;
            }
            {
                let writer = self.writer(&id);
                let Ok(_typing) = writer.try_lock() else { continue };
                if self.keys_so_far(&id).is_err() {
                    continue;
                }
                {
                    let store = lock(&self.store);
                    if store.finished_unit(&id) != Some((&run, &member, &report)) {
                        continue;
                    }
                    let t = &store.sessions[&id];
                    if crate::harness::held(t, now_ms()) || now.saturating_sub(t.turn_ended) < 5000 {
                        continue;
                    }
                }
                if self.runner(json!({"op":"signal","id":id,"signal":"HUP"})).is_err() {
                    continue;
                }
            }
            let cleanup = self
                .finish_worktree(&id)
                .map(|(_, summary)| summary)
                .unwrap_or_default();
            self.update(|store| {
                if let Some(t) = store.sessions.get_mut(&id) {
                    if t.unit_handoff.as_ref() != Some(&report) {
                        return;
                    }
                    t.unit_handoff = None;
                    if t.attention
                        .as_ref()
                        .is_some_and(|a| a.report.as_deref() == Some("done"))
                    {
                        t.attention = None;
                    }
                    store.reports.push(crate::harness::Report {
                        id: format!("r{}", &crate::runner::random_id()[..10]),
                        session: id.clone(),
                        name: crate::harness::label(t),
                        cwd: t.cwd.clone(),
                        kind: "done".into(),
                        text: format!("Unit {run} requested closure of its {member} after final handoff. {cleanup}"),
                        created: now_ms(),
                        supervisor: t.supervisor.clone(),
                        ..Default::default()
                    });
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Message, Tracked, Wait};

    #[test]
    fn a_missing_or_incomplete_process_list_never_authorizes_cleanup() {
        let row = json!({"id":"ex","meta":{"unitRun":"r","unitMember":"engineer"},"pid":10,"shells":[]});
        let process = |pid, parent, command: &str| Process { pid, parent, command: command.into(), ..Default::default() };
        let root = process(10, 1, "claude");
        let matches = |row: &Value, table: &[Process]| matches_member(std::slice::from_ref(row), "ex", "r", "engineer", || table.to_vec());
        assert!(!matches(&row, &[]));
        assert!(!matches(&row, &[process(11, 1, "other")]));
        let table = std::slice::from_ref(&root);
        assert!(matches(&row, table));
        for key in ["shells", "pid"] {
            let mut missing = row.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(!matches(&missing, table));
        }
        let mut busy = row.clone();
        busy["shells"] = json!([{}]);
        assert!(!matches(&busy, table));
        let unix = ["-ksh", "-tcsh", "-csh", "ksh", "/bin/ksh -c build", "/bin/tcsh -c build", "/bin/csh -fc build"];
        for cmd in ["", "(bash)", "[bash]", "-zsh", "/bin/sh -c build", "cmd.exe /c build", "pwsh.exe"].into_iter().chain(unix) {
            assert!(!matches(&row, &[root.clone(), process(11, 10, "helper"), process(12, 11, cmd)]), "{cmd}");
        }
        // A helper that is no shell keeps nothing
        assert!(matches(&row, &[root.clone(), process(11, 10, "helper"), process(12, 11, "/opt/kshd serve")]));
    }

    fn handoff(s: &mut Store, id: &str, role: &str) {
        s.sessions.insert(
            id.into(),
            Tracked {
                unit_run: Some("a".repeat(32)),
                unit_member: Some(role.into()),
                role: "custom status".into(),
                state: "idle".into(),
                profile: "claude".into(),
                hooked: true,
                precise: true,
                ..Default::default()
            },
        );
        let r = s.report(id, "done", "handoff").unwrap();
        s.sessions.get_mut(id).unwrap().turn_ended = r.created;
    }

    #[test]
    fn only_a_finished_member_can_close_and_the_lead_goes_last() {
        let mut s = Store::default();
        handoff(&mut s, "lead", "supervisor");
        handoff(&mut s, "worker", "engineer");
        handoff(&mut s, "check", "validator");
        assert!(s.finished_unit("lead").is_none());
        assert!(s.finished_unit("worker").is_some());
        s.end("worker");
        assert!(s.finished_unit("lead").is_none());
        s.end("check");
        assert!(s.finished_unit("lead").is_some());
        s.sessions.get_mut("lead").unwrap().unit_run = None;
        assert!(s.finished_unit("lead").is_none());
    }

    #[test]
    fn busy_waiting_unread_and_reassigned_members_are_kept() {
        let mut s = Store::default();
        handoff(&mut s, "ex", "engineer");
        assert!(s.finished_unit("ex").is_some());
        s.sessions.get_mut("ex").unwrap().state = "working".into();
        assert!(s.finished_unit("ex").is_none());
        s.sessions.get_mut("ex").unwrap().state = "idle".into();
        s.waits.insert(
            "wait".into(),
            Wait {
                session: "ex".into(),
                ..Default::default()
            },
        );
        assert!(s.finished_unit("ex").is_none());
        s.waits.clear();
        s.post(Message {
            to: "ex".into(),
            text: "follow up".into(),
            ..Default::default()
        });
        assert!(s.finished_unit("ex").is_none());
        s.messages.clear();
        s.add_task_for_test("ex", "follow up");
        assert!(s.finished_unit("ex").is_none());
        s.tasks.clear();
        s.report("ex", "needs_human", "decision").unwrap();
        assert!(s.finished_unit("ex").is_none());
    }
}
