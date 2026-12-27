//! A member's short-term work history. The queue still decides what runs.
//! Never copy a task's text, result, assigner or the sign-in of a link here.
use super::{Change, Items, State};
use crate::harness::Task;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const RECENT: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkRefs {
    pub assigned: Vec<String>,
    pub linked: Vec<String>,
}

impl WorkRefs {
    pub(super) fn empty(&self) -> bool {
        self.assigned.is_empty() && self.linked.is_empty()
    }

    fn has(&self, key: &str) -> bool {
        self.assigned.iter().chain(&self.linked).any(|r| r == key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Declaration {
    at: u64,
    swept: bool,
    #[serde(flatten)]
    refs: WorkRefs,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Assignment {
    id: String,
    refs: Vec<String>,
    assigned: u64,
    state: String,
    first_started: Option<u64>,
    last_started: Option<u64>,
    starts: u64,
    requeued: Option<u64>,
    requeues: u64,
    finished: Option<u64>,
}

impl Assignment {
    fn given(t: &Task) -> Self {
        let start = (t.started != 0).then_some(t.started);
        Self {
            id: t.id.clone(),
            refs: t.refs.clone(),
            assigned: t.created,
            state: t.state.clone(),
            first_started: start,
            last_started: start,
            starts: u64::from(start.is_some()),
            requeued: None,
            requeues: 0,
            finished: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Work {
    pub refs: WorkRefs,
    changes: Vec<Declaration>,
    tasks: Vec<Assignment>,
    truncated: bool,
    pub incomplete: bool,
}

impl Work {
    pub fn legacy() -> Self {
        Self { incomplete: true, ..Self::default() }
    }

    pub fn change(&mut self, refs: &WorkRefs, at: u64, swept: bool) {
        if self.refs == *refs {
            return;
        }
        self.refs = refs.clone();
        if self.changes.len() == RECENT {
            self.changes.remove(0);
            self.truncated = true;
        }
        self.changes.push(Declaration { at, swept, refs: refs.clone() });
    }

    pub fn task(&mut self, item: &Change, now: u64, items: &Items) {
        let id = match item {
            Change::TaskGiven { task } => {
                // A member can return to this track with the same open task.
                self.tasks.retain(|t| t.id != task.id || t.state != "moved");
                self.tasks.push(Assignment::given(task));
                return;
            }
            Change::TaskStarted { task, .. } | Change::TaskRequeued { task } | Change::TaskEnded { task, .. } => task,
            _ => return,
        };
        // A snapshot from before this projection can still hold the open task.
        let index = match self.tasks.iter().position(|t| t.id == *id) {
            Some(i) => i,
            None => {
                let Some(t) = items.task(id) else { return };
                self.tasks.push(Assignment::given(t));
                self.tasks.len() - 1
            }
        };
        let task = &mut self.tasks[index];
        match item {
            Change::TaskStarted { at, .. } => {
                task.starts += 1;
                task.first_started.get_or_insert(*at);
                task.last_started = Some(*at);
                task.state = "working".into();
            }
            Change::TaskRequeued { .. } => {
                task.requeues += 1;
                task.requeued = Some(now);
                task.state = "queued".into();
            }
            Change::TaskEnded { at, state, .. } => {
                task.state = state.clone();
                task.finished = Some(*at);
                // Keep outcomes in completion order, including a long-running first task.
                let ended = self.tasks.remove(index);
                self.tasks.push(ended);
                if let Some((index, _)) = self.tasks.iter().enumerate().rev().filter(|(_, t)| t.finished.is_some() || t.state == "moved").nth(RECENT) {
                    self.tasks.remove(index);
                    self.truncated = true;
                }
            }
            _ => unreachable!(),
        }
    }

    pub fn moved(&mut self) {
        // Preserve observed starts in the old track. Movement is not completion.
        for task in self.tasks.iter_mut().filter(|t| t.finished.is_none()) {
            task.state = "moved".into();
        }
        if self.tasks.len() > RECENT {
            self.tasks.drain(..self.tasks.len() - RECENT);
            self.truncated = true;
        }
    }
}

impl State {
    /// Called only for a member selected by the current store. No traversal of
    /// historical relationships, run participants or the track's other members.
    pub fn work_status(&self, member: &str, session: &str, key: Option<&str>) -> Result<Option<Value>, String> {
        let m = self.live(member).filter(|m| m.session() == Some(session)).ok_or("Session changed, retry work_status")?;
        Ok(self.work_row(member, m, session, key))
    }

    /// The caller must have the same whole-track access as track_read.
    pub fn previous_work(&self, key: &str) -> Vec<Value> {
        self.members.iter().filter_map(|(id, m)| {
            let at = m.left?;
            let mut row = self.work_row(id, m, m.session()?, Some(key))?;
            row["left"] = json!(at);
            row["lastState"] = row["state"].take();
            row["state"] = json!(if m.moved_to.is_some() { "moved" } else { "left" });
            Some(row)
        }).collect()
    }

    fn work_row(&self, member: &str, m: &super::track::Member, session: &str, key: Option<&str>) -> Option<Value> {
        let work = &m.work;
        let mut tasks = work.tasks.clone();
        for given in self.items.tasks.values().filter(|g| g.author == member) {
            if !tasks.iter().any(|t| t.id == given.task.id) {
                tasks.push(Assignment::given(&given.task));
            }
        }
        let run = m.run.as_ref().and_then(|id| self.runs.get(id));
        let issue = run.and_then(|r| r.issue.as_deref());
        if let Some(key) = key {
            tasks.retain(|t| t.refs.iter().any(|r| r == key));
            if tasks.is_empty()
                && !work.refs.has(key)
                && !work.changes.iter().any(|c| c.refs.has(key))
                && !issue.is_some_and(|i| i == key || Some(i) == key.strip_prefix("jira:"))
            {
                return None;
            }
        }
        let unit = m.run.as_ref().map(|id| {
            json!({
                "run": id, "member": m.seat, "issue": issue, "started": run.and_then(|r| r.started),
                "outcome": run.and_then(|r| r.outcome), "gap": run.is_none_or(|r| r.gap || r.late),
            })
        });
        Some(json!({
            "session": session, "state": m.state, "since": m.since, "joined": m.joined,
            "assigned": work.refs.assigned, "linked": work.refs.linked, "changes": work.changes,
            "tasks": tasks, "unit": unit, "truncated": work.truncated,
            "gap": self.lost != 0 || m.came || work.incomplete,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_work_retains_attempts_without_claiming_completion() {
        let mut work = Work::default();
        let items = Items::default();
        let task = Task { id: "t".into(), refs: vec!["demo/w-1".into()], state: "queued".into(), ..Task::default() };
        work.task(&Change::TaskGiven { task: Box::new(task) }, 1, &items);
        work.task(&Change::TaskStarted { task: "t".into(), at: 2 }, 2, &items);
        work.task(&Change::TaskRequeued { task: "t".into() }, 3, &items);
        work.moved();
        let t = &work.tasks[0];
        assert_eq!((t.first_started, t.requeues, t.finished, t.state.as_str()), (Some(2), 1, None, "moved"));
    }

    #[test]
    fn bounded_history_keeps_open_tasks_and_the_latest_completion() {
        let mut work = Work::default();
        let items = Items::default();
        for n in 0..RECENT + 3 {
            let id = n.to_string();
            let task = Task { id: id.clone(), state: "queued".into(), ..Task::default() };
            work.task(&Change::TaskGiven { task: Box::new(task) }, 1, &items);
            if n > 1 {
                work.task(&Change::TaskEnded { task: id, at: 2, state: "completed".into(), result: None }, 2, &items);
            }
        }
        work.task(&Change::TaskEnded { task: "0".into(), at: 3, state: "failed".into(), result: None }, 3, &items);
        assert!(work.truncated);
        assert_eq!(work.tasks.len(), RECENT + 1);
        assert_eq!(work.tasks.first().unwrap().id, "1");
        assert_eq!(work.tasks.last().unwrap().state, "failed");
        let copy: Work = serde_json::from_value(serde_json::to_value(&work).unwrap()).unwrap();
        assert_eq!(copy, work);
    }
}
