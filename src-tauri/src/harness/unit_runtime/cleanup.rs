//! A Unit owns its sessions, including validators outside the lead's executor tree.
//! An idle session has no implied expiry. Only its final report releases it.
use super::SERIAL;
use crate::harness::{Harness, Process, Store, ENDED};
use crate::runner::{lock, now_ms};
use serde_json::Value;

impl Store {
    /// Only a reviewed engineer in this lead's run. Validators remain independent.
    fn reviewed_engineer(&self, me: &str, id: &str, args: &Value) -> Result<(), String> {
        self.engineer_of(me, id)?;
        self.check_supervision(me, id, args)
    }

    fn engineer_of(&self, me: &str, id: &str) -> Result<(), String> {
        let refused = "Only the current lead can close an engineer of its own run.";
        let lead = self.sessions.get(me).ok_or(refused)?;
        let engineer = self.sessions.get(id).ok_or(refused)?;
        if lead.state == ENDED || lead.unit_member.as_deref() != Some("supervisor")
            || lead.unit_run.is_none() || lead.unit_run != engineer.unit_run
            || engineer.unit_member.as_deref() != Some("engineer") || engineer.supervisor.as_deref() != Some(me)
        {
            return Err(refused.into());
        }
        Ok(())
    }

    fn unit_candidate(&self, id: &str, now: u64) -> Result<Candidate, String> {
        let (run, member, report) = self.closable_unit(id, now)?;
        Ok(Candidate { id: id.into(), run: run.into(), member: member.into(), report: report.into() })
    }

    /// The run, the part and the final report of a member whose work is done, or
    /// what of its record holds it open: each cause in a sentence, no text of a session
    fn finished_unit(&self, id: &str) -> Result<(&str, &str, &str), String> {
        let t = self.sessions.get(id).ok_or("It is not on record")?;
        let (Some(run), Some(member)) = (t.unit_run.as_deref().filter(|run| super::hex(run, 32)), t.unit_member.as_deref().filter(|m| matches!(*m, "engineer" | "validator" | "supervisor"))) else {
            return Err("It is no member of a unit run".into());
        };
        let mut causes = self.end_blockers(id, false)?;
        // Marks and reports for the operator that the sentences above did not name
        if causes.is_empty() && (self.open_report(id).is_some_and(|r| r.kind != "done") || t.attention.as_ref().is_some_and(|a| a.report.as_deref() != Some("done"))) {
            causes.push("A mark or a report of it still waits for the operator".into());
        }
        let report = self.reports.iter().rev().find(|r| r.session == id);
        let handoff = t.unit_handoff.as_deref().filter(|s| !s.is_empty());
        match report {
            Some(r) if r.kind == "done" => {
                if r.created < t.launched {
                    causes.push("It was started again after its final handoff and has to report done again".into());
                } else if handoff != Some(r.id.as_str()) {
                    causes.push("It got a prompt or more work after its final handoff and has to report done again".into());
                } else if t.turn_ended < r.created {
                    causes.push("No end was recorded for the turn of its final handoff".into());
                }
                if self.tasks.values().any(|task| task.session == id && task.created > r.created) {
                    causes.push("It got a task after its final handoff".into());
                }
            }
            _ => causes.push("It has made no final handoff: its last report is not of kind done".into()),
        }
        let running = |(other, member): (&String, &crate::harness::Tracked)| other != id && member.unit_run == t.unit_run && member.state != ENDED;
        for (holds, cause) in [
            (!t.hooked || !t.precise, "Its agent does not report its state, so it is not known to be idle"),
            (t.foreign.is_some(), "Its terminal shows another conversation"),
            (!t.child_asks.is_empty(), "A permission prompt of one of its subagents is open"),
            (t.claimed.is_some() || !t.awaits.is_empty(), "A task or a notice typed into it has not started its turn yet"),
            (self.restarting.contains(id), "It is being started again"),
            (self.cockpit.points_at(id), "The cockpit still points the operator at it"),
            (!self.open_waits(id).is_empty(), "A wait it registered is still open"),
            (self.unread(id) != 0, "It has unread messages"),
            (self.messages.values().any(|m| (m.from == id || m.to == id) && self.open_question(m)), "A question from it or to it has no reply"),
            (self.tasks.values().any(|task| task.by == id && task.open()), "A task it gave is still open"),
            (t.unit_waiting && self.sessions.iter().filter(|row| running(*row)).any(|(_, lead)| lead.unit_member.as_deref() == Some("supervisor") && lead.unit_handoff.is_none()), "It is waiting for its first assignment"),
            (member == "supervisor" && self.sessions.iter().any(running), "Other members of its run are still open, and the lead closes last"),
        ] {
            if holds {
                causes.push(cause.into());
            }
        }
        match report {
            Some(r) if causes.is_empty() => Ok((run, member, &r.id)),
            _ => Err(causes.join(". ")),
        }
    }

    /// `finished_unit`, idle long enough and with nothing typed: what is left to check is its processes
    fn closable_unit(&self, id: &str, now: u64) -> Result<(&str, &str, &str), String> {
        let found = self.finished_unit(id)?;
        self.unit_at_rest(id, now, now)?;
        Ok(found)
    }

    /// Idle since `now` for long enough, with no key pressed there just before `typed`
    fn unit_at_rest(&self, id: &str, now: u64, typed: u64) -> Result<(), String> {
        let t = self.sessions.get(id).ok_or("It is not on record")?;
        if crate::harness::held(t, typed) {
            return Err("The operator has an unsent line in its input box, or pressed a key there a moment ago".into());
        }
        if now.saturating_sub(t.turn_ended) < 5000 {
            return Err("It has been idle for less than 5 seconds. Try again in a moment".into());
        }
        Ok(())
    }

    /// Whether the harness can tell that this member's agent has nothing left running
    fn unit_cleanup(&self, id: &str) -> Result<(), String> {
        match self.sessions.get(id) {
            Some(t) if crate::agents::adapter(&t.profile).unit_cleanup() && t.endpoint_home.is_none() => Ok(()),
            _ => Err("A member with this agent or endpoint is not closed by the unit. Only the operator can close it".into()),
        }
    }

    /// Whether a shell is what keeps a handed-off member open (MCR-660). It says that one runs, never what it runs
    pub(in crate::harness) fn unit_kept_by_shell(&self, id: &str, pid: i32, table: &[Process], now: u64) -> bool {
        self.closable_unit(id, now).is_ok() && self.unit_cleanup(id).is_ok() && shell_below(table, pid)
    }
}

/// A member whose record lets it close, as it was when that was read
struct Candidate {
    id: String,
    run: String,
    member: String,
    report: String,
}

const SHELL_RUNS: &str = "A shell still runs below it that is not only a running file watcher's";
const SUBAGENT_RUNS: &str = "One of its subagents has not finished";
const UNREADABLE: &str = "Its processes could not all be read, so it is not known to be quiet";
const NO_LIST: &str = "The list of running sessions could not be read. Try again in a moment";

fn refused(cause: impl std::fmt::Display) -> String {
    format!("Refused to end the executor. {cause}.")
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

/// Every process below the member but those of a shell that keeps only a file
/// watcher: it ends with its agent and is no work of the member (MCR-838)
fn work_below(table: &[Process], root: i32) -> Vec<&Process> {
    let (mut found, mut seen, mut pending) = (Vec::new(), std::collections::BTreeSet::from([root]), vec![root]);
    while let Some(parent) = pending.pop() {
        for child in table.iter().filter(|p| p.parent == parent) {
            if crate::harness::keeps_only_file_watcher(table, child.pid) {
                continue;
            }
            found.push(child);
            if seen.insert(child.pid) {
                pending.push(child.pid);
            }
        }
    }
    found
}

/// Any other shell below the member, a login shell too, which Live does not list
fn shell_below(table: &[Process], root: i32) -> bool {
    root > 0 && work_below(table, root).iter().any(|p| is_shell(&p.command))
}

pub(in crate::harness) fn quiet_tree(table: &[Process], root: i32) -> Result<(), &'static str> {
    if root <= 0 || !table.iter().any(|p| p.pid == root && readable(&p.command)) {
        return Err(UNREADABLE);
    }
    let below = work_below(table, root);
    if below.iter().any(|p| is_shell(&p.command)) {
        return Err(SHELL_RUNS);
    }
    let mut seen = std::collections::BTreeSet::from([root]);
    if below.iter().any(|p| !seen.insert(p.pid) || !readable(&p.command)) {
        return Err(UNREADABLE);
    }
    Ok(())
}

/// Whether what runs lets the member close, or what does not
fn matches_member(rows: &[Value], id: &str, run: &str, member: &str, processes: impl Fn() -> Vec<Process>) -> Result<(), &'static str> {
    let row = rows
        .iter()
        .find(|row| row["id"] == id && row["exit"].is_null() && row["meta"]["unitRun"] == run && row["meta"]["unitMember"] == member)
        .ok_or("It is not among the running sessions of its run")?;
    // Seen in the sample every row shares: no process list of its own on each tick while the shell runs
    if !row["shells"].as_array().ok_or(UNREADABLE)?.is_empty() || row["keptByShell"] == true {
        return Err(SHELL_RUNS);
    }
    let pid = row["pid"].as_i64().and_then(|pid| i32::try_from(pid).ok()).ok_or(UNREADABLE)?;
    quiet_tree(&processes(), pid)?;
    if row["subagents"].as_array().is_some_and(|list| list.iter().any(|a| a["finished"] != true)) {
        return Err(SUBAGENT_RUNS);
    }
    if member == "supervisor" && rows.iter().any(|row| row["id"] != id && row["meta"]["unitRun"] == run && row["exit"].is_null()) {
        return Err("Other members of its run still run, and the lead closes last");
    }
    Ok(())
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
            store.sessions.keys().filter_map(|id| store.unit_candidate(id, now).ok()).collect()
        };
        if !candidates.is_empty() {
            // A member that cannot close now is asked about again at the next tick
            let _ = self.close_members(candidates, now, processes, None);
        }
    }

    pub(in crate::harness) fn end_reviewed_engineer(&self, me: &str, id: &str, args: &Value) -> Result<Value, String> {
        self.end_engineer_with(me, id, args, now_ms(), crate::harness::process_table)
    }

    pub(super) fn end_engineer_with(&self, me: &str, id: &str, args: &Value, now: u64, processes: impl Fn() -> Vec<Process>) -> Result<Value, String> {
        let candidate = {
            let store = lock(&self.store);
            store.engineer_of(me, id)?;
            store.reviewed(me, id, args)?;
            // Before the call for a handover, which would not let an engineer without its final handoff close
            let found = store.unit_candidate(id, now).map_err(refused)?;
            store.check_supervision(me, id, args)?;
            found
        };
        self.close_members(vec![candidate], now, processes, Some((me, args)))
    }

    /// What keeps a unit member open now, for `supervision_status`: the causes an
    /// end would be refused for. None for another session, or when nothing does
    pub(in crate::harness) fn unit_kept_open_by(&self, id: &str) -> Option<String> {
        let candidate = {
            let store = lock(&self.store);
            store.sessions.get(id).filter(|t| t.unit_run.is_some() && t.state != ENDED)?;
            store.unit_candidate(id, now_ms()).and_then(|found| store.unit_cleanup(id).map(|()| found))
        };
        let Candidate { id, run, member, .. } = match candidate {
            Ok(found) => found,
            Err(cause) => return Some(cause),
        };
        let Ok(rows) = self.session_rows(false) else { return Some(NO_LIST.into()) };
        matches_member(&rows, &id, &run, &member, || self.processes().to_vec()).err().map(str::to_owned)
    }

    /// Closes each candidate that is still quiet. The answer is the last one's
    fn close_members(&self, candidates: Vec<Candidate>, now: u64, processes: impl Fn() -> Vec<Process>, request: Option<(&str, &Value)>) -> Result<Value, String> {
        if self.frozen {
            return Err(refused("The service could not read its state file, so it closes no member in this run"));
        }
        // Same order as a Unit launch. Defer to launches and manual closes.
        let busy = || refused("A session is being started or closed. Try again in a moment");
        let _serial = SERIAL.try_lock().map_err(|_| busy())?;
        let _lifecycle = self.worktree_lifecycle.try_lock().map_err(|_| busy())?;
        let mut last = Err(refused("Nothing is ready to close"));
        for candidate in candidates {
            let rows = self.session_rows(false).map_err(|_| refused(NO_LIST))?;
            last = self.close_member(candidate, &rows, now, &processes, request);
        }
        last
    }

    fn close_member(&self, candidate: Candidate, rows: &[Value], now: u64, processes: impl Fn() -> Vec<Process>, request: Option<(&str, &Value)>) -> Result<Value, String> {
        let Candidate { id, run, member, report } = candidate;
        lock(&self.store).unit_cleanup(&id).map_err(refused)?;
        matches_member(rows, &id, &run, &member, processes).map_err(refused)?;
        // The first cached subagent list may still be empty after a service restart.
        let (agent, transcript, conversation) = {
            let store = lock(&self.store);
            let t = store.sessions.get(&id).ok_or_else(|| refused("It is not on record"))?;
            (crate::agents::adapter(&t.profile), t.transcript.clone(), t.agent_session.clone())
        };
        let home = self.launch_home().map_err(|_| refused("Its agent's files could not be found, so its subagents are not known"))?;
        let since = now.saturating_sub(3_600_000);
        if agent.subagents(&home, transcript.as_deref(), conversation.as_deref(), since).iter().any(|a| !a.finished) {
            return Err(refused(SUBAGENT_RUNS));
        }
        let mut keep = false;
        {
            let writer = self.writer(&id);
            let _typing = writer.try_lock().map_err(|_| refused("Something is being typed into it. Try again in a moment"))?;
            self.keys_so_far(&id)?;
            self.hang_up_checked(&id, |store| {
                if let Some((me, args)) = request {
                    store.reviewed_engineer(me, &id, args)?;
                }
                if store.finished_unit(&id).map_err(refused)? != (&run, &member, &report) {
                    return Err(refused("Its final handoff changed"));
                }
                store.unit_at_rest(&id, now, now_ms()).map_err(refused)?;
                keep = store.keeps_for_handover(&id);
                Ok(())
            })?;
        }
        let cleanup = if keep {
            "Worktree kept for handover.".to_string()
        } else {
            self.finish_worktree(&id).map(|(_, summary)| summary).unwrap_or_default()
        };
        let by = request.map(|(me, _)| format!(" Lead mcr:{me} requested the end.")).unwrap_or_default();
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
        Ok(serde_json::json!({"ended": id, "note": cleanup}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use crate::harness::tests::file_watcher;
    use crate::harness::{Message, Tracked, Wait};

    fn process(pid: i32, parent: i32, command: &str) -> Process {
        Process { pid, parent, command: command.into(), ..Default::default() }
    }

    #[test]
    fn a_missing_or_incomplete_process_list_never_authorizes_cleanup() {
        let row = json!({"id":"ex","meta":{"unitRun":"r","unitMember":"engineer"},"pid":10,"shells":[]});
        let root = process(10, 1, "claude");
        let matches = |row: &Value, table: &[Process]| matches_member(std::slice::from_ref(row), "ex", "r", "engineer", || table.to_vec());
        assert_eq!(matches(&row, &[]), Err(UNREADABLE));
        assert_eq!(matches(&row, &[process(11, 1, "other")]), Err(UNREADABLE));
        let table = std::slice::from_ref(&root);
        assert_eq!(matches(&row, table), Ok(()));
        for key in ["shells", "pid"] {
            let mut missing = row.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert_eq!(matches(&missing, table), Err(UNREADABLE), "{key}");
        }
        let mut busy = row.clone();
        busy["shells"] = json!([{}]);
        assert_eq!(matches(&busy, table), Err(SHELL_RUNS));
        let unix = ["-ksh", "-tcsh", "-csh", "ksh", "/bin/ksh -c build", "/bin/tcsh -c build", "/bin/csh -fc build"];
        let below = |cmd: &str| matches(&row, &[root.clone(), process(11, 10, "helper"), process(12, 11, cmd)]);
        for cmd in ["", "(bash)", "[bash]"] {
            assert_eq!(below(cmd), Err(UNREADABLE), "{cmd}");
        }
        for cmd in ["-zsh", "/bin/sh -c build", "cmd.exe /c build", "pwsh.exe"].into_iter().chain(unix) {
            assert_eq!(below(cmd), Err(SHELL_RUNS), "{cmd}");
        }
        // A helper that is no shell keeps nothing
        assert_eq!(below("/opt/kshd serve"), Ok(()));
        // Another member, a subagent at work, and a lead whose run still has others
        assert!(matches_member(std::slice::from_ref(&row), "other", "r", "engineer", || table.to_vec()).is_err());
        let mut subagent = row.clone();
        subagent["subagents"] = json!([{"finished": true}, {"finished": false}]);
        assert_eq!(matches(&subagent, table), Err(SUBAGENT_RUNS));
        let mut lead = row.clone();
        (lead["id"], lead["meta"]["unitMember"]) = (json!("lead"), json!("supervisor"));
        assert!(matches_member(&[lead, row.clone()], "lead", "r", "supervisor", || table.to_vec()).unwrap_err().contains("closes last"));
    }

    // MCR-838: the file watcher ends with its agent, and is all that a member may leave running
    #[test]
    fn only_a_running_file_watcher_lets_a_member_close() {
        let mut s = Store::default();
        handoff(&mut s, "ex", "engineer");
        let later = s.sessions["ex"].turn_ended + 5000;
        let root = [process(10, 1, "claude"), process(11, 10, "helper")];
        let with = |more: &[Process]| [&root[..], &file_watcher(20, 10), more].concat();
        let quiet = |table: &[Process]| (quiet_tree(table, 10), s.unit_kept_by_shell("ex", 10, table, later));
        assert_eq!(quiet(&with(&[])), (Ok(()), false));
        assert_eq!(quiet(&with(&file_watcher(30, 11))), (Ok(()), false), "one for each checkout, also below a helper");
        for more in [process(30, 10, "/bin/zsh -c cargo test"), process(30, 10, "-zsh"), process(30, 20, "/bin/zsh -c cargo test"), process(30, 21, "cargo test"), process(30, 22, "(git)")] {
            assert_eq!(quiet(&with(std::slice::from_ref(&more))), (Err(SHELL_RUNS), true), "{}", more.command);
        }
        // Beside the watcher, what cannot be read is still no proof, and no shell either
        assert_eq!(quiet(&with(&[process(30, 10, "(git)")])), (Err(UNREADABLE), false));
        // Suspended, in any of its processes; and a shell whose watcher is not seen
        for at in 0..3 {
            let mut table = with(&[]);
            table[2 + at].state = "T".into();
            assert_eq!(quiet(&table), (Err(SHELL_RUNS), true), "{at}");
        }
        let mut alone = with(&[]);
        alone.retain(|p| p.pid != 21);
        assert_eq!(quiet(&alone), (Err(SHELL_RUNS), true));
        // The same process twice, or below itself
        assert_eq!(quiet(&with(&file_watcher(20, 10))).0, Err(SHELL_RUNS));
        assert_eq!(quiet(&with(&[process(10, 22, "claude")])).0, Err(SHELL_RUNS));
    }

    #[test]
    fn lost_stop_keeps_a_unit_open_without_claiming_the_turn_still_runs() {
        let dir = tempfile::tempdir().unwrap();
        let h = Harness::open(dir.path());
        h.update(|s| {
            handoff(s, "lead", "supervisor");
            handoff(s, "ex", "engineer");
            let t = s.sessions.get_mut("ex").unwrap();
            t.supervisor = Some("lead".into());
            t.state = "working".into();
            t.turn_heard = true;
            t.turn_ended = 0;
            t.agent_session = Some("conversation".into());
            t.possible_stop = Some(now_ms());
        });
        let review = h.supervision_status("lead", &json!({"session":"ex"})).unwrap();
        let cause = review["keptOpenBy"].as_str().unwrap();
        assert!(cause.contains("possible lost Stop") && cause.contains("No end was recorded"), "{cause}");
        assert!(!cause.contains("running turn") && !cause.contains("has not ended"));
    }

    #[test]
    fn a_refusal_names_what_keeps_the_member() {
        let mut s = Store::default();
        handoff(&mut s, "ex", "engineer");
        handoff(&mut s, "lead", "supervisor");
        s.sessions.get_mut("ex").unwrap().supervisor = Some("lead".into());
        let later = now_ms() + 6000;
        assert!(s.unit_candidate("ex", later).is_ok());
        type Change = fn(&mut Store);
        fn ex(s: &mut Store) -> &mut Tracked {
            s.sessions.get_mut("ex").unwrap()
        }
        let changes: &[(&str, Change)] = &[
            ("no final handoff", |s| s.reports.clear()),
            ("no final handoff", |s| drop(s.report("ex", "status", "secret-words").unwrap())),
            ("more work after its final handoff", |s| ex(s).unit_handoff = None),
            ("started again after its final handoff", |s| ex(s).launched = u64::MAX),
            ("turn of its final handoff", |s| ex(s).turn_ended = 1),
            ("got a task after", |s| {
                s.add_task_for_test("ex", "secret-words");
                s.tasks.values_mut().for_each(|task| task.created += 1000);
            }),
            ("running turn", |s| ex(s).state = "working".into()),
            ("less than 5 seconds", |s| ex(s).turn_ended = now_ms() + 6000),
            ("unsent line", |s| ex(s).draft = true),
            ("pressed a key", |s| ex(s).typed = now_ms() + 6000),
            ("needs_human report", |s| drop(s.report("ex", "needs_human", "secret-words").unwrap())),
            ("does not report its state", |s| ex(s).hooked = false),
            ("another conversation", |s| ex(s).foreign = Some("other".into())),
            ("one of its subagents", |s| { ex(s).child_asks.insert("a1".into()); }),
            ("being started again", |s| { s.restarting.insert("ex".into()); }),
            ("wait it registered", |s| drop(s.waits.insert("w".into(), Wait { session: "ex".into(), ..Default::default() }))),
            ("unread messages", |s| drop(s.post(Message { to: "ex".into(), text: "secret-words".into(), ..Default::default() }))),
            ("no member of a unit run", |s| ex(s).unit_run = None),
        ];
        let handed_in = |s: &mut Store| {
            *s = Store::default();
            handoff(s, "ex", "engineer");
        };
        for (cause, change) in changes {
            handed_in(&mut s);
            change(&mut s);
            let said = s.unit_candidate("ex", now_ms() + 6000).err().unwrap_or_default();
            assert!(said.contains(cause) && !said.contains("secret-words"), "{cause}: {said}");
        }
        // Only an agent whose processes and subagents the harness can judge
        handed_in(&mut s);
        assert!(s.unit_cleanup("ex").is_ok());
        ex(&mut s).profile = "codex".into();
        assert!(s.unit_cleanup("ex").is_err());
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
        assert_eq!(matches_member(&[row.clone()], "ex", &run, "engineer", sample), Err(SHELL_RUNS));
        assert_eq!(asked.get(), 0);
        // The close itself is still decided on a fresh one
        row.as_object_mut().unwrap().remove("keptByShell");
        assert_eq!(matches_member(&[row], "ex", &run, "engineer", sample), Ok(()));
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
        assert!(["first", "second", "other"].iter().all(|id| s.unit_candidate(id, later).is_ok()));
        assert!(s.reviewed_engineer("lead", "first", &first).is_ok());
        assert!(s.reviewed_engineer("lead", "second", &first).is_err());
        assert!(s.reviewed_engineer("lead", "other", &other).is_err());
        assert!(s.reviewed_engineer("lead", "first", &json!({})).is_err());
    }

    #[test]
    fn only_a_finished_member_can_close_and_the_lead_goes_last() {
        let mut s = Store::default();
        handoff(&mut s, "lead", "supervisor");
        handoff(&mut s, "worker", "engineer");
        handoff(&mut s, "check", "validator");
        assert!(s.finished_unit("lead").is_err());
        assert!(s.finished_unit("worker").is_ok());
        s.end("worker");
        assert!(s.finished_unit("lead").is_err());
        s.end("check");
        assert!(s.finished_unit("lead").is_ok());
        s.sessions.get_mut("lead").unwrap().unit_run = None;
        assert!(s.finished_unit("lead").is_err());
    }

    #[test]
    fn a_premature_done_waits_for_the_assignment_or_the_leads_handoff() {
        let mut s = Store::default();
        handoff(&mut s, "worker", "engineer");
        s.sessions.get_mut("worker").unwrap().unit_waiting = true;
        handoff(&mut s, "lead", "supervisor");
        assert!(s.finished_unit("worker").is_ok());
        s.sessions.get_mut("lead").unwrap().unit_handoff = None;
        assert!(s.finished_unit("worker").unwrap_err().contains("first assignment"));
        s.end("lead");
        assert!(s.finished_unit("worker").is_ok());
    }

    #[test]
    fn busy_waiting_unread_and_reassigned_members_are_kept() {
        let mut s = Store::default();
        handoff(&mut s, "ex", "engineer");
        assert!(s.finished_unit("ex").is_ok());
        s.sessions.get_mut("ex").unwrap().state = "working".into();
        assert!(s.finished_unit("ex").is_err());
        s.sessions.get_mut("ex").unwrap().state = "idle".into();
        s.waits.insert(
            "wait".into(),
            Wait {
                session: "ex".into(),
                ..Default::default()
            },
        );
        assert!(s.finished_unit("ex").is_err());
        s.waits.clear();
        s.post(Message {
            to: "ex".into(),
            text: "follow up".into(),
            ..Default::default()
        });
        assert!(s.finished_unit("ex").is_err());
        s.messages.clear();
        s.add_task_for_test("ex", "follow up");
        assert!(s.finished_unit("ex").is_err());
        s.tasks.clear();
        s.report("ex", "needs_human", "decision").unwrap();
        assert!(s.finished_unit("ex").is_err());
    }
}
