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
const FIRST_READ: Duration = Duration::from_millis(350);
const RETAIN: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_ENTRIES: usize = 1024;
const WORKERS: usize = 8;

#[derive(Clone, PartialEq)]
struct Answer {
    gone: bool,
    tree: Option<LiveTree>,
}

struct Entry {
    answer: Option<Answer>,
    asked: Instant,
    // None while queued or being read. Even a failed look gets a cooldown.
    checked: Option<Instant>,
    earlier: bool,
}

#[derive(Default)]
struct State {
    entries: BTreeMap<String, Entry>,
    queue: VecDeque<String>,
    workers: usize,
    on_share: BTreeMap<String, usize>,
    revision: u64,
    #[cfg(test)]
    probe: Option<super::FolderProbe>,
}

// Scheduling only. Reserve half the pool for paths off a stalled mount.
// Never ask the filesystem where a mount starts.
fn share(cwd: &str) -> Option<String> {
    let path = cwd.replace('\\', "/");
    for prefix in ["/Volumes/", "/mnt/", "/media/", "/net/", "//"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            return Some(format!("{prefix}{}", rest.split('/').next()?));
        }
    }
    None
}

#[derive(Default)]
pub(super) struct Folders(Mutex<State>, std::sync::Condvar);

impl Folders {
    fn get(self: &Arc<Self>, cwd: &str) -> Option<Answer> {
        let mut state = lock(&self.0);
        let now = Instant::now();
        let answer = if let Some(entry) = state.entries.get_mut(cwd) {
            entry.asked = now;
            if entry.checked.is_none_or(|at| at.elapsed() < REFRESH) {
                return entry.answer.clone();
            }
            entry.checked = None;
            entry.answer.clone()
        } else {
            if state.entries.len() >= MAX_ENTRIES {
                let oldest = state.entries.iter().filter(|(_, e)| e.checked.is_some())
                    .min_by_key(|(_, e)| e.asked).map(|(path, _)| path.clone())?;
                state.entries.remove(&oldest);
            }
            state.entries.insert(cwd.into(), Entry { answer: None, asked: now, checked: None, earlier: false });
            None
        };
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
            let (cwd, mount) = {
                let mut state = lock(&self.0);
                let next = state.queue.iter().position(|path| {
                    share(path).is_none_or(|key| state.on_share.get(&key).copied().unwrap_or(0) < WORKERS / 2)
                });
                let Some(index) = next else {
                    state.workers -= 1;
                    return;
                };
                let cwd = state.queue.remove(index).unwrap();
                let mount = share(&cwd);
                if let Some(key) = &mount {
                    *state.on_share.entry(key.clone()).or_default() += 1;
                }
                (cwd, mount)
            };
            #[cfg(test)]
            let probe = lock(&self.0).probe.clone();
            #[cfg(test)]
            let there = probe.map_or_else(|| folder_there(&cwd), |check| check(&cwd));
            #[cfg(not(test))]
            let there = folder_there(&cwd);
            let result = if there { worktrees::live_tree(Path::new(&cwd)) } else { Ok(None) };
            let mut state = lock(&self.0);
            if let Some(key) = mount {
                let count = state.on_share.get_mut(&key).unwrap();
                *count -= 1;
                if *count == 0 { state.on_share.remove(&key); }
            }
            let entry = state.entries.get_mut(&cwd).unwrap();
            entry.checked = Some(Instant::now());
            if let Ok(tree) = result {
                let tree = if there { tree } else { entry.answer.as_ref().and_then(|a| a.tree.clone()) };
                let next = Answer { gone: !there, tree };
                let changed = entry.earlier && entry.answer.as_ref() != Some(&next);
                entry.answer = Some(next);
                if changed { state.revision += 1; }
            }
            self.1.notify_all();
        }
    }

    fn earlier(self: &Arc<Self>, list: &[Resumable]) -> BTreeMap<String, Answer> {
        let start = Instant::now();
        for r in list { self.get(&r.cwd); }
        // One deadline for the batch. The condition variable releases the cache
        // lock while waiting. The store guard was dropped before queuing work.
        let (mut state, _) = self.1.wait_timeout_while(lock(&self.0), FIRST_READ.saturating_sub(start.elapsed()), |state| {
            list.iter().any(|r| state.entries.get(&r.cwd).is_some_and(|e| e.answer.is_none() && e.checked.is_none()))
        }).unwrap_or_else(|e| e.into_inner());
        list.iter().filter_map(|r| {
            let entry = state.entries.get_mut(&r.cwd)?;
            entry.earlier = true;
            Some((r.cwd.clone(), entry.answer.clone()?))
        }).collect()
    }

    pub(super) fn revision(&self) -> u64 {
        let mut state = lock(&self.0);
        state.entries.retain(|_, entry| entry.checked.is_none() || entry.asked.elapsed() < RETAIN);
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
                        if ids.get(id).is_none_or(|(at, _)| *at < e.at) {
                            ids.insert(id.clone(), (e.at, tree.clone()));
                        }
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
        let answers = live.then(|| self.live_trees.earlier(list));
        list.iter().map(|r| {
            let mut out = json!(r);
            let Some(answers) = &answers else {
                if !self.folder_there(&r.cwd) { out["gone"] = json!(true); }
                return out;
            };
            let saved = ids.get(&r.id).or_else(|| folders.get(&r.cwd)).map(|(_, tree)| tree);
            let tree = match answers.get(&r.cwd) {
                Some(answer) if answer.gone => {
                    out["gone"] = json!(true);
                    saved.or(answer.tree.as_ref())
                }
                Some(answer) => answer.tree.as_ref(),
                None => {
                    out["folderPending"] = json!(true);
                    saved
                }
            };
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
            let Some(answer) = self.live_trees.get(cwd) else { continue };
            if answer.gone && !row["exit"].is_null() { row["cwdGone"] = json!(true); }
            if managed || answer.gone { continue; }
            let value = json!(answer.tree);
            if row["harness"]["liveTree"] == value { continue; }
            if value.is_null() {
                row["harness"].as_object_mut().unwrap().remove("liveTree");
            } else {
                row["harness"]["liveTree"] = value;
            }
            if let Some(id) = row["id"].as_str() {
                found.push((id.to_owned(), answer.tree));
            }
        }
        if !found.is_empty() {
            self.update(|s| {
                for (id, tree) in found {
                    if let Some(t) = s.sessions.get_mut(&id) {
                        t.live_tree = tree;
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
                return entry.answer.as_ref().and_then(|a| a.tree.clone());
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

    fn past(id: &str, cwd: &Path) -> Resumable {
        Resumable { agent: "claude", id: id.into(), cwd: cwd.display().to_string(), modified: 1, title: None, role: None, tags: vec![] }
    }

    #[test]
    fn earlier_has_one_deadline_for_a_cold_list_and_keeps_answers_after_a_long_absence() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        let repo = dir.join("repo");
        init(&repo);
        let side = dir.join("side");
        git(&repo, &["worktree", "add", "-q", "--detach", "--no-checkout", side.to_str().unwrap()]);
        let h = Harness::open(&dir);
        let mut list: Vec<_> = (0..12).map(|i| past(&format!("slow{i}"), Path::new(&format!("/Volumes/offline/{i}")))).collect();
        list.push(past("deleted", &dir.join("gone")));
        list.push(past("linked", &side));
        let barrier = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let held = barrier.clone();
        lock(&h.live_trees.0).probe = Some(Arc::new(move |cwd| {
            if cwd.starts_with("/Volumes/offline/") {
                let _wait = held.1.wait_timeout_while(lock(&held.0), Duration::from_secs(8), |open| !*open).unwrap();
                false
            } else {
                folder_there(cwd)
            }
        }));
        let start = Instant::now();
        let first = h.earlier_rows(&list, true);
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        assert!(first[..12].iter().all(|r| r["folderPending"] == true));
        assert_eq!(first[12]["gone"], true);
        assert_eq!(first[13]["liveTree"]["repo"], json!(repo));
        assert_eq!(lock(&h.live_trees.0).on_share["/Volumes/offline"], WORKERS / 2);
        // No worker can answer a second time during the return. The cached
        // results, including the negative one, must survive the absence.
        {
            let mut state = lock(&h.live_trees.0);
            for entry in state.entries.values_mut() {
                entry.asked -= Duration::from_secs(3600);
                if let Some(at) = &mut entry.checked { *at -= Duration::from_secs(3600); }
            }
            let held = barrier.clone();
            state.probe = Some(Arc::new(move |_| {
                let _wait = held.1.wait_timeout_while(lock(&held.0), Duration::from_secs(8), |open| !*open).unwrap();
                false
            }));
        }
        let revision = h.live_trees.revision();
        assert_eq!(revision, 0, "age alone never asks for another read");
        let returned = h.earlier_rows(&list, true);
        *lock(&barrier.0) = true;
        barrier.1.notify_all();
        assert_eq!(returned, first);
        for r in &list { h.live_trees.wait(&r.cwd); }
        assert!(h.live_trees.revision() > revision);
    }

    #[test]
    fn earlier_cache_is_bounded_by_last_use_and_age_does_not_trigger_a_read() {
        let cache = Arc::new(Folders::default());
        let now = Instant::now();
        {
            let mut state = lock(&cache.0);
            for i in 0..MAX_ENTRIES {
                state.entries.insert(i.to_string(), Entry {
                    asked: now - Duration::from_secs(i as u64),
                    checked: Some(now - REFRESH),
                    earlier: true,
                    answer: Some(Answer { gone: true, tree: None }),
                });
            }
            state.probe = Some(Arc::new(|_| false));
        }
        assert_eq!(cache.revision(), 0);
        assert!(lock(&cache.0).queue.is_empty());
        let oldest = (MAX_ENTRIES - 1).to_string();
        cache.get(&oldest);
        cache.wait(&oldest);
        cache.get("new");
        cache.wait("new");
        assert_eq!(cache.revision(), 0, "unchanged answers do not rearm Earlier");
        let state = lock(&cache.0);
        assert_eq!(state.entries.len(), MAX_ENTRIES);
        assert!(state.entries.contains_key(&oldest));
        assert!(!state.entries.contains_key(&(MAX_ENTRIES - 2).to_string()));
    }

    #[test]
    fn keeps_an_unreadable_or_removed_tree_but_clears_a_reused_checkout() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        let repo = dir.join("repo");
        init(&repo);
        let side = dir.join("side");
        let cwd = side.to_str().unwrap();
        git(&repo, &["worktree", "add", "-q", "--detach", "--no-checkout", cwd]);
        let h = Harness::open(&dir);
        let history = [past("old", &side)];
        let tree = h.earlier_rows(&history, true)[0]["liveTree"].clone();
        assert_eq!(tree["repo"], json!(repo));
        let mut rows = [json!({"id":"one","cwd":cwd,"harness":{}})];
        h.update(|s| {
            s.sessions.insert("one".into(), super::super::Tracked { cwd: cwd.into(), ..Default::default() });
        });
        h.live_sections(&mut rows);
        git(&repo, &["worktree", "remove", "--force", cwd]);
        let refresh = || {
            h.live_trees.expire(cwd);
            h.live_trees.get(cwd);
            h.live_trees.wait(cwd)
        };
        // Inspect the cache itself so the session's saved tree cannot mask a loss.
        assert_eq!(json!(refresh()), tree);
        assert_eq!(h.earlier_rows(&history, true)[0]["gone"], true);
        std::fs::create_dir(&side).unwrap();
        std::fs::write(side.join(".git"), "gitdir: missing").unwrap();
        assert_eq!(json!(refresh()), tree);
        std::fs::remove_file(side.join(".git")).unwrap();
        init(&side);
        assert!(refresh().is_none());
        assert!(h.earlier_rows(&history, true)[0]["liveTree"].is_null());
        h.live_sections(&mut rows);
        assert!(rows[0]["harness"]["liveTree"].is_null());
        assert!(lock(&h.store).sessions["one"].live_tree.is_none());
    }

    #[test]
    fn newest_end_wins_for_a_conversation_even_when_its_id_sorts_first() {
        let tmp = tempfile::tempdir().unwrap();
        let h = Harness::open(tmp.path());
        let side = tmp.path().join("gone");
        let now = super::super::now_ms();
        h.update(|s| {
            for (id, repo, at) in [("a", "new", now), ("z", "old", now - 1)] {
                s.ended.insert(id.into(), super::super::Ended {
                    at, conversations: vec!["past".into()],
                    live_tree: Some(serde_json::from_value(json!({"path":side, "repo":repo, "branch":"topic"})).unwrap()),
                    ..Default::default()
                });
            }
        });
        let rows = h.earlier_rows(&[past("past", &side)], true);
        assert_eq!(rows[0]["liveTree"]["repo"], "new");
    }

    #[test]
    fn retries_an_unavailable_folder_only_after_the_cooldown() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        let repo = dir.join("repo");
        init(&repo);
        let side = dir.join("side");
        let cwd = side.to_str().unwrap();
        let folders = Arc::new(Folders::default());
        folders.get(cwd);
        assert!(folders.wait(cwd).is_none());
        lock(&folders.0).entries.get_mut(cwd).unwrap().earlier = true;
        let revision = folders.revision();
        git(&repo, &["worktree", "add", "-q", "--detach", "--no-checkout", cwd]);
        assert!(folders.get(cwd).unwrap().gone);
        assert!(folders.wait(cwd).is_none());
        folders.expire(cwd);
        folders.get(cwd);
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
