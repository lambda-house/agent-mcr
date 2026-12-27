//! A Unit owns its sessions, including validators outside the lead's executor tree.
//! An idle session has no implied expiry. Only its final report releases it.
use super::SERIAL;
use crate::harness::{Harness, Process, Store, ENDED};
use crate::runner::{lock, now_ms};
use serde_json::Value;

impl Store {
    /// Only a reviewed engineer in this lead's run. Validators remain independent.
    fn reviewed_engineer(&self, me: &str, id: &str, args: &Value) -> Result<(), String> {
        let refused = "Only the current lead can close an engineer of its own run.";
        let lead = self.sessions.get(me).ok_or(refused)?;
        let engineer = self.sessions.get(id).ok_or(refused)?;
        if lead.state == ENDED || lead.unit_member.as_deref() != Some("supervisor")
            || lead.unit_run.is_none() || lead.unit_run != engineer.unit_run
            || engineer.unit_member.as_deref() != Some("engineer") || engineer.supervisor.as_deref() != Some(me)
        {
            return Err(refused.into());
        }
        self.check_supervision(me, id, args)
    }

    fn unit_candidates(&self, now: u64, request: Option<(&str, &str, &Value)>) -> Vec<(String, String, String, String)> {
        let candidate = |id: &String| {
            let (run, member, report) = self.closable_unit(id, now)?;
            Some((id.clone(), run.to_owned(), member.to_owned(), report.to_owned()))
        };
        match request {
            None => self.sessions.keys().filter_map(candidate).collect(),
            Some((me, id, args)) => self.sessions.get_key_value(id)
                .filter(|_| self.reviewed_engineer(me, id, args).is_ok())
                .and_then(|(id, _)| candidate(id)).into_iter().collect(),
        }
    }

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
            || self.open_report(id).is_some_and(|r| r.kind != "done")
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

    /// `finished_unit`, idle long enough and with nothing typed: what is left to check is its processes
    fn closable_unit(&self, id: &str, now: u64) -> Option<(&str, &str, &str)> {
        let t = self.sessions.get(id)?;
        if now.saturating_sub(t.turn_ended) < 5000 || crate::harness::held(t, now) {
            return None;
        }
        self.finished_unit(id)
    }

    /// Whether a shell is what keeps a handed-off member open (MCR-660). It says that one runs, never what it runs
    pub(in crate::harness) fn unit_kept_by_shell(&self, id: &str, pid: i32, table: &[Process], now: u64) -> bool {
        self.closable_unit(id, now).is_some()
            && self.sessions.get(id).is_some_and(|t| crate::agents::adapter(&t.profile).unit_cleanup() && t.endpoint_home.is_none())
            && shell_below(table, pid)
    }
}

// A missing table, a stale PID, or an unreadable descendant cannot prove
// that the member is quiet. Require a fresh sample even if Live cached [].
fn readable(command: &str) -> bool {
    // When arguments cannot be read, ps can show only (name) or [name].
    !command.trim().is_empty() && !command.trim_start().starts_with(['(', '['])
}

fn is_shell(command: &str) -> bool {
    crate::harness::shell_kind(command.trim_start().trim_start_matches('-')).is_some()
}

/// Any shell below the member, a login shell too, which Live does not list
fn shell_below(table: &[Process], root: i32) -> bool {
    if root <= 0 {
        return false;
    }
    let mut seen = std::collections::BTreeSet::from([root]);
    let mut pending = vec![root];
    while let Some(parent) = pending.pop() {
        for child in table.iter().filter(|p| p.parent == parent) {
            if is_shell(&child.command) {
                return true;
            }
            if seen.insert(child.pid) {
                pending.push(child.pid);
            }
        }
    }
    false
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
                || is_shell(&child.command)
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
            // Seen in the sample every row shares: no process list of its own on each tick while the shell runs
            && row["keptByShell"] != true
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
        self.close_members(now, processes, None);
    }

    pub(in crate::harness) fn end_reviewed_engineer(&self, me: &str, id: &str, args: &Value) -> Result<Value, String> {
        lock(&self.store).reviewed_engineer(me, id, args)?;
        self.close_members(now_ms(), crate::harness::process_table, Some((me, id, args)))
            .ok_or_else(|| "No closure confirmed. Check supervision_status again. The unit requires a final handoff, an idle member and no running work.".into())
    }

    fn close_members(&self, now: u64, processes: impl Fn() -> Vec<Process>, request: Option<(&str, &str, &Value)>) -> Option<Value> {
        let candidates = lock(&self.store).unit_candidates(now, request);
        if candidates.is_empty() || self.frozen {
            return None;
        }
        // Same order as a Unit launch. Defer to launches and manual closes.
        let Ok(_serial) = SERIAL.try_lock() else { return None };
        let Ok(_lifecycle) = self.worktree_lifecycle.try_lock() else {
            return None;
        };
        for (id, run, member, report) in candidates {
            let Ok(rows) = self.session_rows(false) else { return None };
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
            let Ok(home) = self.launch_home() else { return None };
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
                let closed = self.hang_up_checked(&id, |store| {
                    if let Some((me, _, args)) = request {
                        store.reviewed_engineer(me, &id, args)?;
                    }
                    if store.finished_unit(&id) != Some((&run, &member, &report)) {
                        return Err("The member's handoff changed".into());
                    }
                    let t = &store.sessions[&id];
                    if crate::harness::held(t, now_ms()) || now.saturating_sub(t.turn_ended) < 5000 {
                        return Err("The member is no longer idle".into());
                    }
                    Ok(())
                });
                if closed.is_err() {
                    continue;
                }
            }
            let keep = lock(&self.store).sessions.get(&id).is_some_and(|t| t.handover_keeps_tree);
            let cleanup = if keep {
                "Worktree kept for handover.".to_string()
            } else {
                self.finish_worktree(&id).map(|(_, summary)| summary).unwrap_or_default()
            };
            let by = request.map(|(me, _, _)| format!(" Lead mcr:{me} requested the end.")).unwrap_or_default();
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
                        t.closing = Some("seen");
                        t.attention = None;
                    }
                    store.reports.push(crate::harness::Report {
                        id: format!("r{}", &crate::runner::random_id()[..10]),
                        session: id.clone(),
                        name: crate::harness::label(t),
                        cwd: t.cwd.clone(),
                        kind: "done".into(),
                        text: format!("Unit {run} requested closure of its {member} after final handoff.{by} {cleanup}"),
                        created: now_ms(),
                        supervisor: t.supervisor.clone(),
                        closed: crate::harness::Report::recorded(now_ms()),
                        ..Default::default()
                    });
                }
            });
            if request.is_some() {
                return Some(serde_json::json!({"ended": id, "note": cleanup}));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use crate::harness::{Message, Tracked, Wait};

    fn process(pid: i32, parent: i32, command: &str) -> Process {
        Process { pid, parent, command: command.into(), ..Default::default() }
    }

    #[test]
    fn a_missing_or_incomplete_process_list_never_authorizes_cleanup() {
        let row = json!({"id":"ex","meta":{"unitRun":"r","unitMember":"engineer"},"pid":10,"shells":[]});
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

    #[test]
    fn a_member_kept_by_a_shell_is_marked_until_it_works_again() {
        let mut s = Store::default();
        handoff(&mut s, "ex", "engineer");
        let ended = s.sessions["ex"].turn_ended;
        let later = ended + 5000;
        let with = |command: &str| vec![process(10, 1, "claude"), process(11, 10, "helper"), process(12, 11, command)];
        // Idle: a command's shell, and a login shell that the list of running shells leaves out
        for command in ["/bin/sh -c build", "-zsh", "bash"] {
            assert!(s.unit_kept_by_shell("ex", 10, &with(command), later), "{command}");
        }
        assert!(!s.unit_kept_by_shell("ex", 10, &with("/bin/sh -c build"), later - 1));
        // No shell is claimed where none was seen: another helper, a name nobody could read, a stale or missing process
        for command in ["node server", "(bash)", ""] {
            assert!(!s.unit_kept_by_shell("ex", 10, &with(command), later), "{command}");
        }
        assert!(!s.unit_kept_by_shell("ex", 99, &with("-zsh"), later));
        assert!(!s.unit_kept_by_shell("ex", 0, &with("-zsh"), later));
        assert!(!s.unit_kept_by_shell("ex", 10, &[], later));
        // Where nothing closes by itself, no shell is what keeps it
        s.sessions.get_mut("ex").unwrap().profile = "codex".into();
        assert!(!s.unit_kept_by_shell("ex", 10, &with("-zsh"), later));
        s.sessions.get_mut("ex").unwrap().profile = "claude".into();
        // Resumed work: its own shells are that work
        s.sessions.get_mut("ex").unwrap().state = "working".into();
        assert!(!s.unit_kept_by_shell("ex", 10, &with("-zsh"), later));
        s.sessions.get_mut("ex").unwrap().state = "idle".into();
        assert!(s.unit_kept_by_shell("ex", 10, &with("-zsh"), later));
        // The operator typed in it, or a message waits for it: it is no longer done
        let handoff = s.sessions.get_mut("ex").unwrap().unit_handoff.take();
        assert!(!s.unit_kept_by_shell("ex", 10, &with("-zsh"), later));
        s.sessions.get_mut("ex").unwrap().unit_handoff = handoff;
        s.post(Message { to: "ex".into(), text: "follow up".into(), ..Default::default() });
        assert!(!s.unit_kept_by_shell("ex", 10, &with("-zsh"), later));
    }

    #[test]
    fn a_shell_in_the_shared_sample_needs_no_other() {
        let run = "a".repeat(32);
        let mut row = json!({"id":"ex","exit":null,"pid":10,"shells":[],"meta":{"unitRun":run,"unitMember":"engineer"}});
        let asked = std::cell::Cell::new(0);
        let sample = || {
            asked.set(asked.get() + 1);
            vec![process(10, 1, "claude")]
        };
        row["keptByShell"] = json!(true);
        assert!(!matches_member(&[row.clone()], "ex", &run, "engineer", sample));
        assert_eq!(asked.get(), 0);
        // The close itself is still decided on a fresh one
        row.as_object_mut().unwrap().remove("keptByShell");
        assert!(matches_member(&[row], "ex", &run, "engineer", sample));
        assert_eq!(asked.get(), 1);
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
    fn supervision_covers_only_the_reviewed_engineer_of_this_run() {
        let dir = tempfile::tempdir().unwrap();
        let h = Harness::open(dir.path());
        h.update(|s| {
            handoff(s, "lead", "supervisor");
            for id in ["first", "second", "other"] {
                handoff(s, id, "engineer");
                s.sessions.get_mut(id).unwrap().supervisor = Some("lead".into());
            }
            s.sessions.get_mut("other").unwrap().unit_run = Some("b".repeat(32));
        });
        let first = h.supervision_status("lead", &json!({"session":"first"})).unwrap();
        let other = h.supervision_status("lead", &json!({"session":"other"})).unwrap();
        let s = lock(&h.store);
        let later = now_ms() + 6000;
        let candidates = |id, args| s.unit_candidates(later, Some(("lead", id, args)));
        assert_eq!(s.unit_candidates(later, None).len(), 3);
        assert_eq!(candidates("first", &first).iter().map(|row| row.0.as_str()).collect::<Vec<_>>(), ["first"]);
        assert!(candidates("second", &first).is_empty());
        assert!(candidates("other", &other).is_empty());
        assert!(s.reviewed_engineer("lead", "first", &json!({})).is_err());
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
