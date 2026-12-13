//! Counts the app process keeps about its own work (MCR-155, performance
//! round MCR-329), read through the one command `app_counters`. Numbers
//! only: no session id, name or terminal text. They are never sent anywhere,
//! written to a store or logged; they live as long as the process.
//!
//! Each part of the answer is one entry of `parts`. A part another module
//! keeps is one more entry there: the sessions index's scan counts (MCR-332)
//! are the `index` part, null until the app's index has scanned.

use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The answers of `harness_list_since` (the Live list poll): the full list
/// sent, or "unchanged" against the page's stamp.
pub struct ListCounts {
    full: AtomicU64,
    unchanged: AtomicU64,
    /// Bytes of the full lists as hashed for the stamp
    full_bytes: AtomicU64,
}

impl ListCounts {
    pub const fn new() -> Self {
        Self { full: AtomicU64::new(0), unchanged: AtomicU64::new(0), full_bytes: AtomicU64::new(0) }
    }

    /// One answer: `Some(bytes)` when the full list went out, `None` for "unchanged".
    pub fn record(&self, full: Option<usize>) {
        match full {
            Some(bytes) => {
                self.full.fetch_add(1, Relaxed);
                self.full_bytes.fetch_add(bytes as u64, Relaxed);
            }
            None => {
                self.unchanged.fetch_add(1, Relaxed);
            }
        }
    }

    pub fn read(&self) -> Value {
        json!({"full": self.full.load(Relaxed), "unchanged": self.unchanged.load(Relaxed), "fullBytes": self.full_bytes.load(Relaxed)})
    }
}

/// Terminal attaches (`terminal_attach`), all panes together. The window
/// keeps each pane's last attach itself (`utils/attachCount.ts`).
pub struct AttachCounts {
    /// Without `since`: a new terminal, the whole replay
    fresh: AtomicU64,
    /// With `since`, and the runner started there
    since: AtomicU64,
    /// With `since`, and the runner started elsewhere (it no longer held it, or did not say)
    fell_back: AtomicU64,
    /// Replay bytes the runner said it wrote, summed
    replay_bytes: AtomicU64,
    /// Attaches whose runner did not say its replay (a runner before MCR-155)
    replay_unknown: AtomicU64,
}

impl AttachCounts {
    pub const fn new() -> Self {
        Self {
            fresh: AtomicU64::new(0),
            since: AtomicU64::new(0),
            fell_back: AtomicU64::new(0),
            replay_bytes: AtomicU64::new(0),
            replay_unknown: AtomicU64::new(0),
        }
    }

    /// One attach: the `since` asked, and the runner's `from` and `replay`.
    pub fn record(&self, since: Option<u64>, from: Option<u64>, replay: Option<u64>) {
        let kind = match since {
            None => &self.fresh,
            Some(at) if from == Some(at) => &self.since,
            Some(_) => &self.fell_back,
        };
        kind.fetch_add(1, Relaxed);
        match replay {
            Some(bytes) => self.replay_bytes.fetch_add(bytes, Relaxed),
            None => self.replay_unknown.fetch_add(1, Relaxed),
        };
    }

    pub fn read(&self) -> Value {
        json!({
            "fresh": self.fresh.load(Relaxed),
            "since": self.since.load(Relaxed),
            "fellBack": self.fell_back.load(Relaxed),
            "replayBytes": self.replay_bytes.load(Relaxed),
            "replayUnknown": self.replay_unknown.load(Relaxed),
        })
    }
}

pub static LIVE_LIST: ListCounts = ListCounts::new();
pub static ATTACH: AttachCounts = AttachCounts::new();

/// The parts of the answer, in order. Add a part here, never a second command.
fn parts() -> Vec<(&'static str, Value)> {
    vec![
        ("liveList", LIVE_LIST.read()),
        ("attach", ATTACH.read()),
        // MCR-332: the app index's scan counts as it published them after its
        // last scan; the index lock is not taken
        ("index", crate::sessions::published().map_or(Value::Null, |c| part(&c))),
    ]
}

/// A part kept as a struct of plain numbers (`Serialize`, as MCR-332's
/// `ScanCounters`): its fields as they serialise; null if it cannot.
pub fn part(counts: &impl serde::Serialize) -> Value {
    serde_json::to_value(counts).unwrap_or(Value::Null)
}

fn answer(parts: Vec<(&'static str, Value)>) -> Value {
    Value::Object(parts.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Map<_, _>>())
}

/// The app process's counters as they are now. Reads atomics and the index's
/// published copy (a lock held only to copy it): no service call, never the
/// index lock.
#[tauri::command]
pub fn app_counters() -> Value {
    answer(parts())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_live_list_counts_full_answers_with_their_bytes_and_unchanged_ones() {
        let counts = ListCounts::new();
        counts.record(Some(1200));
        counts.record(None);
        counts.record(None);
        counts.record(Some(800));
        assert_eq!(counts.read(), json!({"full": 2, "unchanged": 2, "fullBytes": 2000}));
    }

    #[test]
    fn an_attach_is_fresh_since_or_fell_back_and_its_replay_said_or_not() {
        let counts = AttachCounts::new();
        counts.record(None, Some(0), Some(4096));
        counts.record(Some(500), Some(500), Some(20));
        // A `since` the ring no longer held: the runner answered with the ring's start
        counts.record(Some(500), Some(100), Some(900));
        // A runner that says neither `from` nor `replay`
        counts.record(Some(500), None, None);
        assert_eq!(counts.read(), json!({"fresh": 1, "since": 1, "fellBack": 2, "replayBytes": 5016, "replayUnknown": 1}));
    }

    /// The profiling build turns on Tauri's Web Inspector: a feature of its own,
    /// never a default, never on the `tauri` dependency, never named by a release
    /// job or the owner's build scripts (MCR-155).
    #[test]
    fn the_profiling_build_is_never_the_default_or_a_release() {
        let manifest: toml::Table = toml::from_str(include_str!("../Cargo.toml")).unwrap();
        let features = manifest["features"].as_table().unwrap();
        let names = |v: &toml::Value| v.as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(&features["profiling"]), ["tauri/devtools"]);
        for (name, enables) in features {
            if name != "profiling" {
                let enables = names(enables);
                assert!(!enables.iter().any(|f| f == "profiling" || f.ends_with("/devtools")), "{name} = {enables:?}");
            }
        }
        let tauri = &manifest["dependencies"]["tauri"]["features"];
        assert!(!names(tauri).iter().any(|f| f == "devtools"), "{tauri:?}");
        for (file, text) in [
            ("release.yml", include_str!("../../.github/workflows/release.yml")),
            ("windows-installer.yml", include_str!("../../.github/workflows/windows-installer.yml")),
            ("build-and-smoke.ps1", include_str!("../../packaging/windows/build-and-smoke.ps1")),
            ("linux-packages.yml", include_str!("../../.github/workflows/linux-packages.yml")),
            ("build-and-smoke.sh", include_str!("../../packaging/linux/build-and-smoke.sh")),
            ("package.json", include_str!("../../package.json")),
            ("rebuild.sh", include_str!("../../scripts/rebuild.sh")),
        ] {
            assert!(!text.contains("profiling") && !text.contains("devtools"), "{file} names the profiling build");
        }
    }

    /// The `index` slot takes the sessions index's counters as MCR-332 keeps
    /// them: a `Serialize` struct of plain numbers, camelCase.
    #[test]
    fn a_struct_of_plain_numbers_fills_a_part() {
        #[derive(serde::Serialize, Default)]
        #[serde(rename_all = "camelCase")]
        struct ScanLike {
            scans: u64,
            walks: u64,
            bytes_read: u64,
        }
        let scans = ScanLike { scans: 3, walks: 1, bytes_read: 4096 };
        let all = answer(vec![("liveList", LIVE_LIST.read()), ("index", part(&scans))]);
        assert_eq!(all["index"], json!({"scans": 3, "walks": 1, "bytesRead": 4096}));
        assert!(all["index"].as_object().unwrap().values().all(Value::is_u64));
    }

    /// After the app's index scanned, the `index` part is its counters
    /// (MCR-332). The home has no transcript folders: nothing is created.
    #[test]
    fn the_index_part_is_the_app_index_counters() {
        let home = std::env::temp_dir().join(format!("agent-mcr-app-counters-{}", std::process::id()));
        crate::sessions::Index::shared().scan(&home, None);
        let index = &app_counters()["index"];
        assert!(index["scans"].as_u64().is_some_and(|n| n >= 1), "{index}");
        assert!(index.as_object().unwrap().values().all(Value::is_u64));
    }

    #[test]
    fn the_answer_has_one_key_per_part_and_a_slot_for_the_index() {
        let all = app_counters();
        let mut keys: Vec<_> = all.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["attach", "index", "liveList"]);
        // Null until the app's index scanned; tests in parallel may have scanned one
        assert!(all["index"].is_null() || all["index"].as_object().unwrap().values().all(Value::is_u64));
        assert_eq!(answer(vec![("a", json!(1)), ("b", json!({"n": 2}))]), json!({"a": 1, "b": {"n": 2}}));
    }
}
