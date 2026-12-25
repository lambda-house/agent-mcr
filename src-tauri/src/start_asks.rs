//! What a start menu says before a start (MCR-703): the codes of `willAsk`
//! that are known for a profile in a folder without a launch. It runs in the
//! app and only reads the operator's own files: no program is started, nothing
//! is written, and the service is not asked. No agent can reach it, over MCP
//! or the service's socket (security review, condition 3).

use crate::agents::{adapter, known_adapter, AskFacts, Launch, WILL_ASK};
use crate::auto_mode::RootMatch;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// How long a menu waits for the folder: a share that went away may never answer
pub const WAIT: Duration = Duration::from_secs(2);
/// Questions that may stand unanswered at once. A stuck read can't be
/// stopped, so past these nothing more is asked until one returns
const MAX_PENDING: usize = 4;
static PENDING: AtomicUsize = AtomicUsize::new(0);
/// Profiles of one question: more than a menu holds
pub const MAX_PROFILES: usize = 128;

/// For each profile `{ willAsk, mayAsk }` for a new session of the operator's
/// in `dir`, a canonical folder, or null where it isn't known. `willAsk` holds
/// `no_root` at most. What only Codex can answer at a launch is a `mayAsk`;
/// `trust` is never guessed
pub fn asks(config_dir: &Path, home: &Path, dir: &Path, profiles: &[String], os: &str) -> Value {
    asks_with(config_dir, dir, profiles, os, &|agent| crate::auto_mode::matching_root(config_dir, home, dir, agent, false).ok())
}

/// `read` is asked once for all profiles, and only if one of them can have a
/// root: the answer is the same for each such agent, and every read of a
/// faulty auto-mode.json writes to the log
fn asks_with(config_dir: &Path, dir: &Path, profiles: &[String], os: &str, read: &dyn Fn(&str) -> Option<RootMatch>) -> Value {
    let once = std::cell::OnceCell::new();
    let root = |agent: &str| once.get_or_init(|| read(agent)).as_ref();
    Value::Object(profiles.iter().map(|id| (id.clone(), ask(config_dir, dir, id, os, &root).unwrap_or(Value::Null))).collect::<Map<_, _>>())
}

fn ask<'a>(config_dir: &Path, dir: &Path, id: &str, os: &str, root: &dyn Fn(&str) -> Option<&'a RootMatch>) -> Option<Value> {
    let chosen = match crate::profiles::is_profile_id(id) {
        true => Some(crate::profiles::choose(config_dir, id).ok()?),
        false => None,
    };
    let agent = known_adapter(chosen.as_ref().map_or(id, |c| c.profile.adapter.as_str()))?.id();
    if !adapter(agent).envelope().surface.uses_auto_root() {
        return Some(json!({"willAsk": [], "mayAsk": []}));
    }
    let wanted = chosen.as_ref().map(|c| &c.profile.inference);
    let inference = match crate::inference::Settings::applies(agent, wanted) {
        true => crate::inference::Settings::load(config_dir).ok()?.resolve(agent, wanted).ok()?,
        false => None,
    };
    // An unreadable file is not "no root": the launch says what is wrong with it
    let root = root(agent)?.root.as_deref();
    let launch = Launch {
        profile: agent,
        agent: chosen.as_ref().map(|c| &c.profile),
        auto_root: root,
        inference: inference.as_ref(),
        cwd: dir.to_str(),
        ..Default::default()
    };
    let review_open = chosen.as_ref().is_none_or(|c| c.profile.role != crate::profiles::Role::Implementer && c.reference().allows_auto_review());
    let known = launch.will_ask(&AskFacts { os, unit: false, review_open, trust_failed: false, roots_unread: false });
    let may = [("operator_reviews", known.contains(&"operator_reviews")), ("sandbox_plain", root.is_some() && launch.codex_could_take_sockets(os))];
    Some(json!({
        "willAsk": known.into_iter().filter(|code| *code == WILL_ASK[0]).collect::<Vec<_>>(),
        "mayAsk": may.into_iter().filter_map(|(code, holds)| holds.then_some(code)).collect::<Vec<_>>(),
    }))
}

/// `ask`'s answer if it comes within `wait`. It runs on a thread of its own,
/// so a folder that never answers holds neither the menu nor the app's pool
pub fn within(wait: Duration, ask: impl FnOnce() -> Option<Value> + Send + 'static) -> Option<Value> {
    bounded(&PENDING, wait, ask)
}

fn bounded(pending: &'static AtomicUsize, wait: Duration, ask: impl FnOnce() -> Option<Value> + Send + 'static) -> Option<Value> {
    struct Asked(&'static AtomicUsize);
    impl Drop for Asked {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    pending.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n < MAX_PENDING).then_some(n + 1)).ok()?;
    let asked = Asked(pending);
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("start-asks".into())
        .spawn(move || {
            let _asked = asked;
            let _ = done.send(ask());
        })
        .ok()?;
    answer.recv_timeout(wait).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    struct Folders {
        _temp: tempfile::TempDir,
        config: PathBuf,
        home: PathBuf,
        work: PathBuf,
        elsewhere: PathBuf,
    }

    fn folders() -> Folders {
        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        let (config, home) = (base.join("config"), base.join("home"));
        let (work, elsewhere) = (home.join("work"), home.join("elsewhere"));
        for dir in [&config, &work.join("repo"), &elsewhere] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(config.join("auto-mode.json"), br#"{"roots":["~/work"]}"#).unwrap();
        std::fs::write(config.join(crate::roles::FILE), format!("{}  codex-ro:\n    agent: codex\n    permissions:\n      mode: read-only\n  claude-plan:\n    agent: claude\n    permissions:\n      mode: plan\n", crate::roles::SEED.split("\nskills:").next().unwrap().trim_end_matches('\n').to_string() + "\n")).unwrap();
        Folders { _temp: temp, config, home, work: work.join("repo"), elsewhere }
    }

    fn told(f: &Folders, dir: &Path, id: &str, os: &str) -> Value {
        asks(&f.config, &f.home, dir, &[id.to_string()], os)[id].clone()
    }

    #[test]
    fn a_menu_says_what_is_known_without_a_launch() {
        let f = folders();
        let says = |will: &[&str], may: &[&str]| json!({"willAsk": will, "mayAsk": may});
        for (id, outside, below) in [
            ("claude", says(&["no_root"], &[]), says(&[], &[])),
            ("implementer@claude-opus", says(&["no_root"], &[]), says(&[], &[])),
            ("custom@claude-plan", says(&[], &[]), says(&[], &[])),
            ("codex", says(&["no_root"], &[]), says(&[], &["operator_reviews", "sandbox_plain"])),
            ("implementer@codex", says(&["no_root"], &["operator_reviews"]), says(&[], &["operator_reviews", "sandbox_plain"])),
            ("custom@codex-ro", says(&[], &["operator_reviews"]), says(&[], &["operator_reviews"])),
            ("qwen", says(&[], &[]), says(&[], &[])),
            ("shell", says(&[], &[]), says(&[], &[])),
        ] {
            assert_eq!(told(&f, &f.elsewhere, id, "macos"), outside, "{id} outside a root");
            assert_eq!(told(&f, &f.work, id, "macos"), below, "{id} below a root");
        }
        // Off macOS a root gives no sockets, so an implementer would gain nothing
        assert_eq!(told(&f, &f.elsewhere, "implementer@codex", "linux"), says(&[], &["operator_reviews"]));
        assert_eq!(told(&f, &f.work, "codex", "linux"), says(&[], &["operator_reviews"]));
        // Several at once, each under its own id
        let both = asks(&f.config, &f.home, &f.elsewhere, &["claude".into(), "qwen".into()], "macos");
        assert_eq!(both, json!({"claude": says(&["no_root"], &[]), "qwen": says(&[], &[])}));
    }

    #[test]
    fn the_roots_are_read_once_for_all_profiles_and_only_if_needed() {
        let f = folders();
        let reads = std::cell::Cell::new(0);
        let asked = |ids: &[&str], found: fn() -> Option<RootMatch>| {
            reads.set(0);
            let ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
            let answer = asks_with(&f.config, &f.work, &ids, "macos", &|_| {
                reads.set(reads.get() + 1);
                found()
            });
            (reads.get(), answer)
        };
        let all = ["claude", "codex", "implementer@codex", "qwen", "lead@claude-opus"];
        let (read, answer) = asked(&all, || Some(RootMatch::default()));
        assert_eq!((read, &answer["claude"]["willAsk"], &answer["codex"]["willAsk"]), (1, &json!(["no_root"]), &json!(["no_root"])));
        // A file that can't be used is not read again for each either
        let (read, answer) = asked(&all, || None);
        assert_eq!((read, &answer["claude"], &answer["codex"]), (1, &Value::Null, &Value::Null));
        assert_eq!(asked(&["qwen", "shell"], || None).0, 0);
    }

    #[test]
    fn what_a_menu_cannot_know_is_null_and_not_empty() {
        let f = folders();
        assert_eq!(told(&f, &f.work, "nobody@nowhere", "macos"), Value::Null);
        assert_eq!(told(&f, &f.work, "no-such-agent", "macos"), Value::Null);
        std::fs::write(f.config.join("auto-mode.json"), b"{\"roots\":").unwrap();
        assert_eq!(told(&f, &f.work, "claude", "macos"), Value::Null);
        assert_eq!(told(&f, &f.work, "codex", "macos"), Value::Null);
        // Not about them, whatever the file holds
        assert_eq!(told(&f, &f.work, "qwen", "macos"), json!({"willAsk": [], "mayAsk": []}));
    }

    #[test]
    fn a_menu_writes_nothing_and_its_code_starts_nothing() {
        fn files(dir: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                match entry.is_dir() {
                    true => files(&entry, into),
                    false => drop(into.insert(entry.clone(), std::fs::read(&entry).unwrap())),
                }
            }
        }
        let f = folders();
        let all = || {
            let mut found = BTreeMap::new();
            files(&f.config, &mut found);
            files(&f.home, &mut found);
            found
        };
        let before = all();
        for id in ["claude", "codex", "lead@codex", "implementer@claude-opus"] {
            told(&f, &f.work, id, "macos");
        }
        assert_eq!(all(), before);
        // Neither Codex's checks, a program, the trust record nor the service
        let source = include_str!("start_asks.rs").split("#[cfg(test)]").next().unwrap();
        for call in ["codex_sockets::", "codex_review::", "codex_review_check", "Command", "trust_cwd", "harness::", "runner::", "fs::"] {
            assert!(!source.contains(call), "{call}");
        }
    }

    #[test]
    fn a_folder_that_never_answers_holds_no_menu_and_few_threads() {
        static PENDING: AtomicUsize = AtomicUsize::new(0);
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Arc::new(std::sync::Mutex::new(held));
        let quick = || bounded(&PENDING, Duration::from_secs(20), || Some(json!(1)));
        assert_eq!(quick(), Some(json!(1)));
        for _ in 0..MAX_PENDING {
            let held = held.clone();
            assert_eq!(bounded(&PENDING, Duration::from_millis(20), move || { let _ = held.lock().unwrap().recv(); Some(json!(1)) }), None);
        }
        // Each still stuck: the next question isn't asked at all
        assert_eq!(quick(), None);
        drop(release);
        let begun = std::time::Instant::now();
        while PENDING.load(Ordering::SeqCst) > 0 {
            assert!(begun.elapsed() < Duration::from_secs(20), "a returned read did not free its place");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(quick(), Some(json!(1)));
    }
}
