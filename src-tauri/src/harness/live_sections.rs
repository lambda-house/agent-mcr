//! Folder metadata for Live. Only workers touch the filesystem. The list
//! reads the last answer and schedules stale folders on its existing cadence.
use super::{folder_there, lock, Harness, Resumable, FOLDER_CHECK_MS};
use crate::worktrees::{self, LiveTree};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_millis(FOLDER_CHECK_MS);
const WORKERS: usize = 4;

#[derive(Clone, Default, PartialEq)]
struct Answer {
    gone: bool,
    tree: Option<LiveTree>,
}

#[derive(Default)]
struct Entry {
    answer: Answer,
    // None while queued or being read. Even a failed look gets a cooldown.
    checked: Option<Instant>,
    earlier: bool,
}

#[derive(Default)]
struct State {
    entries: BTreeMap<String, Entry>,
    queue: VecDeque<String>,
    workers: usize,
    revision: u64,
    retry: Option<Instant>,
    #[cfg(test)]
    probe: Option<super::FolderProbe>,
}

#[derive(Default)]
pub(super) struct Folders(Mutex<State>);

impl Folders {
    fn get(self: &Arc<Self>, cwd: &str, earlier: bool) -> Answer {
        let mut state = lock(&self.0);
        if earlier {
            state.retry.get_or_insert_with(Instant::now);
        }
        let entry = state.entries.entry(cwd.to_owned()).or_insert_with(|| Entry {
            checked: Some(Instant::now() - REFRESH),
            ..Entry::default()
        });
        entry.earlier |= earlier;
        let answer = entry.answer.clone();
        if entry.checked.is_none_or(|at| at.elapsed() < REFRESH) {
            return answer;
        }
        entry.checked = None;
        state.queue.push_back(cwd.to_owned());
        if state.workers < WORKERS {
            let folders = self.clone();
            if std::thread::Builder::new().name("live-folders".into()).spawn(move || folders.run()).is_ok() {
                state.workers += 1;
            } else if state.workers == 0 {
                while let Some(path) = state.queue.pop_front() {
                    state.entries.get_mut(&path).unwrap().checked = Some(Instant::now());
                }
            }
        }
        answer
    }

    fn run(&self) {
        loop {
            let cwd = {
                let mut state = lock(&self.0);
                let Some(cwd) = state.queue.pop_front() else {
                    state.workers -= 1;
                    return;
                };
                cwd
            };
            #[cfg(test)]
            let probe = lock(&self.0).probe.clone();
            #[cfg(test)]
            let there = probe.map_or_else(|| folder_there(&cwd), |check| check(&cwd));
            #[cfg(not(test))]
            let there = folder_there(&cwd);
            let tree = if there { worktrees::live_tree(Path::new(&cwd)) } else { None };
            let mut state = lock(&self.0);
            let entry = state.entries.get_mut(&cwd).unwrap();
            let next = Answer { gone: !there, tree: tree.or_else(|| entry.answer.tree.clone()) };
            let changed = entry.earlier && entry.answer != next;
            entry.answer = next;
            entry.checked = Some(Instant::now());
            if changed {
                state.revision += 1;
            }
        }
    }

    // Earlier is normally read only on focus and session changes. Wake that
    // read on a new answer or when it can retry, even with no hosted rows.
    pub(super) fn revision(&self) -> u64 {
        let mut state = lock(&self.0);
        if state.retry.is_some_and(|at| at.elapsed() >= REFRESH) {
            state.retry = None;
            state.revision += 1;
        }
        state.entries.retain(|_, entry| entry.checked.is_none_or(|at| at.elapsed() < REFRESH * 5));
        state.revision
    }
}

impl Harness {
    pub(super) fn earlier_rows(&self, list: &[Resumable], live: bool) -> Vec<Value> {
        let mut ids = BTreeMap::new();
        let mut folders = BTreeMap::new();
        if live {
            let store = lock(&self.store);
            for e in store.ended.values() {
                if let Some(tree) = &e.live_tree {
                    for id in &e.conversations {
                        ids.insert(id.clone(), tree.clone());
                    }
                    if !e.cwd.is_empty() && folders.get(&e.cwd).is_none_or(|(at, _)| *at < e.at) {
                        folders.insert(e.cwd.clone(), (e.at, tree.clone()));
                    }
                }
            }
            for t in store.sessions.values() {
                if let Some(tree) = t.section_tree() {
                    folders.insert(t.cwd.clone(), (t.launched, tree));
                }
            }
        }
        list.iter().map(|r| {
            let mut out = json!(r);
            if !live {
                if !self.folder_there(&r.cwd) { out["gone"] = json!(true); }
                return out;
            }
            let answer = self.live_trees.get(&r.cwd, true);
            if answer.gone { out["gone"] = json!(true); }
            let tree = ids.get(&r.id).or(answer.tree.as_ref()).or_else(|| folders.get(&r.cwd).map(|(_, tree)| tree));
            if let Some(tree) = tree { out["liveTree"] = json!(tree); }
            out
        }).collect()
    }

    pub(super) fn live_sections(&self, rows: &mut [Value]) {
        let mut found = Vec::new();
        for row in rows {
            let managed = !row["harness"]["worktree"].is_null();
            if managed && row["exit"].is_null() { continue; }
            let Some(cwd) = row["cwd"].as_str() else { continue };
            let answer = self.live_trees.get(cwd, false);
            if answer.gone && !row["exit"].is_null() { row["cwdGone"] = json!(true); }
            if managed { continue; }
            if let Some(tree) = answer.tree {
                let value = json!(tree);
                if row["harness"]["liveTree"] == value { continue; }
                row["harness"]["liveTree"] = value;
                if let Some(id) = row["id"].as_str() {
                    found.push((id.to_owned(), tree));
                }
            }
        }
        if !found.is_empty() {
            self.update(|s| {
                for (id, tree) in found {
                    if let Some(t) = s.sessions.get_mut(&id) {
                        t.live_tree = Some(tree);
                    }
                }
            });
        }
    }
}

#[cfg(test)]
impl Folders {
    pub(super) fn wait(&self, cwd: &str) -> Option<LiveTree> {
        let start = Instant::now();
        loop {
            if let Some(entry) = lock(&self.0).entries.get(cwd).filter(|e| e.checked.is_some()) {
                return entry.answer.tree.clone();
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no answer for {cwd}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(unix)]
    pub(super) fn probe(&self, check: super::FolderProbe) {
        lock(&self.0).probe = Some(check);
    }

    fn expire(&self, cwd: &str) {
        lock(&self.0).entries.get_mut(cwd).unwrap().checked = Some(Instant::now() - REFRESH);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktrees::tests::{git, init};

    #[test]
    fn retries_an_unavailable_folder_only_after_the_cooldown() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        let repo = dir.join("repo");
        init(&repo);
        let side = dir.join("side");
        let cwd = side.to_str().unwrap();
        let folders = Arc::new(Folders::default());
        folders.get(cwd, true);
        assert!(folders.wait(cwd).is_none());
        let revision = folders.revision();
        git(&repo, &["worktree", "add", "-q", "--detach", "--no-checkout", cwd]);
        assert!(folders.get(cwd, true).gone);
        assert!(folders.wait(cwd).is_none());
        folders.expire(cwd);
        folders.get(cwd, true);
        assert!(folders.wait(cwd).is_some());
        assert!(folders.revision() > revision);
    }

    #[test]
    fn refreshes_a_detached_sessions_branch_without_losing_the_last_answer() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        let repo = dir.join("repo");
        init(&repo);
        let side = dir.join("side");
        let cwd = side.to_str().unwrap();
        git(&repo, &["worktree", "add", "-q", "--detach", "--no-checkout", cwd]);
        let h = Harness::open(&dir);
        h.update(|s| {
            s.sessions.insert("one".into(), super::super::Tracked { cwd: cwd.into(), ..Default::default() });
        });
        let mut rows = [json!({"id":"one","cwd":cwd,"harness":{}})];
        h.live_sections(&mut rows);
        h.live_trees.wait(cwd);
        h.live_sections(&mut rows);
        let first = rows[0]["harness"]["liveTree"].clone();
        assert_eq!(first["repo"], json!(repo));
        assert_eq!(first["branch"], Value::Null);
        git(&side, &["switch", "-q", "-c", "fix/new"]);
        h.live_trees.expire(cwd);
        h.live_sections(&mut rows);
        assert_eq!(rows[0]["harness"]["liveTree"], first);
        h.live_trees.wait(cwd);
        h.live_sections(&mut rows);
        assert_eq!(rows[0]["harness"]["liveTree"]["branch"], "fix/new");
    }
}
