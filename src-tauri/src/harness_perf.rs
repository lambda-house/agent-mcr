//! The harness service's own counters (MCR-330): how often it updates and
//! writes its store, builds the session list, reads screens, takes hooks,
//! runs `ps` and hears from the runner. In memory only and numbers only: no
//! text, title, path or command line goes in, nothing here is written to the
//! store, a log or a report, and nothing is sent anywhere. The control op
//! `stats` reads them (`Perf::stats`). They only count: no caller acts on them.

use crate::runner::{lock, now_ms};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// One call site of `Harness::update`: its calls, and how many of them
/// changed what is written to the state file.
#[derive(Clone, Copy, Default)]
pub(crate) struct Site {
    calls: u64,
    changed: u64,
}

/// The last serialisation, as `Perf::saved` keeps it.
#[derive(Default)]
struct Saved {
    /// Main's part: what a change is told by
    bytes: Option<Vec<u8>>,
    /// With state sequence numbers (MCR-293): the length of the image
    /// serialised with them, which `lastBytes` reports in place of main's part
    image_len: Option<usize>,
}

#[derive(Default)]
pub struct Perf {
    /// When the service started, in ms since 1970
    started: AtomicU64,
    /// State files written (the temporary file was written whole and renamed
    /// into place; a write skipped as unchanged, MCR-335, is not one). Read
    /// apart from the site table: a `stats` answer may count here the
    /// writes of updates still in flight, and the write of `open`
    /// for a file kept aside
    writes: AtomicU64,
    bytes_written: AtomicU64,
    /// Time to serialise the store, and to write and rename the file
    serialise_micros: AtomicU64,
    write_micros: AtomicU64,
    /// How long `update` held the store's lock, in all and at most
    hold_micros: AtomicU64,
    longest_hold_micros: AtomicU64,
    /// Per source line of a call to `update` in harness.rs (`#[track_caller]`):
    /// its calls and changes. The answer's totals of updates and changes
    /// are summed from the same copy of this table, so they always agree
    /// with its rows
    sites: Mutex<BTreeMap<u32, Site>>,
    /// The store as last serialised (by `saved` in harness.rs, so without the
    /// text of unsaved prompts), to tell a change from none, with the length
    /// of its image with numbers. Kept here only to count. Not the baseline
    /// of MCR-335's skip, `Store.written`: a failed write sets this one too.
    /// One mutex for both, so no two Perf locks ever nest (MCR-293 review
    /// 18637: `saved` runs under the store guard while `stats` may run)
    last_saved: Mutex<Saved>,
    /// `Harness::sessions` builds and their time
    session_builds: AtomicU64,
    session_micros: AtomicU64,
    /// Builds per source line of a call to `sessions` or `session` in
    /// harness.rs (`#[track_caller]`, MCR-333). A leaf lock, like `sites`
    session_sites: Mutex<BTreeMap<u32, u64>>,
    /// Screens read from the runner (its scrollback) and the bytes copied
    screen_reads: AtomicU64,
    screen_bytes: AtomicU64,
    /// Hooks received from hosted sessions
    hooks: AtomicU64,
    /// Refreshes of the service's process-table cache (`process_table`: one
    /// `ps` on Unix, a `sysinfo` read on Windows). Other `ps` runs, such as
    /// the caller lookup in peer.rs, are not counted
    process_tables: AtomicU64,
    /// Events read from the runner's watch stream
    runner_events: AtomicU64,
    /// Test only: the steps of `Harness::update`, each with the thread that
    /// took it, once `observe` has started the record (MCR-330 review 18360)
    #[cfg(test)]
    steps: Mutex<Option<Vec<(std::thread::ThreadId, &'static str)>>>,
}

fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

fn add(counter: &AtomicU64, n: u64) {
    counter.fetch_add(n, Ordering::Relaxed);
}

/// Adds the time from its start to its drop to a counter.
pub struct Timer<'a> {
    total: &'a AtomicU64,
    start: Instant,
}

impl Drop for Timer<'_> {
    fn drop(&mut self) {
        add(self.total, micros(self.start.elapsed()));
    }
}

impl Perf {
    pub fn new() -> Self {
        Self { started: AtomicU64::new(now_ms()), ..Self::default() }
    }

    /// Compares a serialised store with the one before and keeps it in its
    /// place: whether it changed. The first one after the start counts as a
    /// change only when `baseline` was not given (a run that kept its
    /// state file aside writes it at once, and that write is the baseline).
    /// `image_len`: the length of the image with state sequence numbers
    /// (MCR-293), which `lastBytes` then reports; the comparison stays on
    /// main's part. Takes one lock.
    pub fn saved(&self, bytes: Vec<u8>, image_len: Option<usize>, took: Duration) -> bool {
        add(&self.serialise_micros, micros(took));
        let mut last = lock(&self.last_saved);
        let changed = last.bytes.as_deref() != Some(bytes.as_slice());
        *last = Saved { bytes: Some(bytes), image_len };
        changed
    }

    /// The store as `Harness::open` holds it, serialised as `saved` would
    /// write it: what the first update is compared with. Not counted.
    pub fn baseline(&self, bytes: Vec<u8>) {
        *lock(&self.last_saved) = Saved { bytes: Some(bytes), image_len: None };
    }

    pub fn written(&self, bytes: usize, took: Duration) {
        add(&self.writes, 1);
        add(&self.bytes_written, bytes as u64);
        add(&self.write_micros, micros(took));
    }

    /// One `update` at a source line: whether it changed the store (None:
    /// not known, the store was not serialised) and how long it held the lock.
    pub fn update(&self, line: u32, changed: Option<bool>, held: Duration) {
        #[cfg(test)]
        self.step("counting");
        let changed = changed == Some(true);
        let held = micros(held);
        add(&self.hold_micros, held);
        self.longest_hold_micros.fetch_max(held, Ordering::Relaxed);
        let mut sites = lock(&self.sites);
        let site = sites.entry(line).or_default();
        site.calls += 1;
        site.changed += u64::from(changed);
    }

    /// The site table held, as a `stats` reader holds it while it answers
    #[cfg(test)]
    pub(crate) fn hold_sites(&self) -> std::sync::MutexGuard<'_, BTreeMap<u32, Site>> {
        lock(&self.sites)
    }

    /// Starts the record of `step`s.
    #[cfg(test)]
    pub(crate) fn observe(&self) {
        *lock(&self.steps) = Some(Vec::new());
    }

    /// One step of `Harness::update`, on the thread that takes it; nothing
    /// before `observe`.
    #[cfg(test)]
    pub(crate) fn step(&self, what: &'static str) {
        let mut steps = lock(&self.steps);
        if let Some(steps) = steps.as_mut() {
            steps.push((std::thread::current().id(), what));
        }
    }

    /// The steps one thread took since `observe`, in their order.
    #[cfg(test)]
    pub(crate) fn steps_of(&self, thread: std::thread::ThreadId) -> Vec<&'static str> {
        lock(&self.steps).iter().flatten().filter(|(t, _)| *t == thread).map(|(_, what)| *what).collect()
    }

    /// One build of the session list, asked at `line`.
    pub fn session_build(&self, line: u32) -> Timer<'_> {
        add(&self.session_builds, 1);
        *lock(&self.session_sites).entry(line).or_default() += 1;
        Timer { total: &self.session_micros, start: Instant::now() }
    }

    pub fn screen_read(&self, bytes: usize) {
        add(&self.screen_reads, 1);
        add(&self.screen_bytes, bytes as u64);
    }

    pub fn hook(&self) {
        add(&self.hooks, 1);
    }

    pub fn process_table(&self) {
        add(&self.process_tables, 1);
    }

    pub fn runner_event(&self) {
        add(&self.runner_events, 1);
    }

    /// The `stats` answer: numbers and source line numbers only. The
    /// totals of updates and changes come from one copy of the site table;
    /// the other counters are read one by one and may include updates in
    /// flight.
    ///
    /// `lastBytes` is the length of the store as last serialised (what
    /// `saved` and `baseline` keep), not of the file: `open` sets it before
    /// the first write, also when there was no state file, and a later
    /// serialisation sets it even when the temporary file cannot be written
    /// or renamed. So it can be above zero with no write, and differ from
    /// the file's size. With state sequence numbers it is the length of the
    /// image with them (`saved`'s `image_len`), the last one serialised: a
    /// skipped write keeps the length of the last image (MCR-293).
    ///
    /// Each lock is taken and released in its own statement, before the
    /// answer is built: none is held while another is taken.
    pub fn stats(&self) -> Value {
        let get = |c: &AtomicU64| c.load(Ordering::Relaxed);
        let last_bytes = {
            let last = lock(&self.last_saved);
            last.image_len.unwrap_or_else(|| last.bytes.as_ref().map_or(0, Vec::len))
        };
        let copied: Vec<(u32, Site)> = lock(&self.sites).iter().map(|(line, s)| (*line, *s)).collect();
        let updates: u64 = copied.iter().map(|(_, s)| s.calls).sum();
        let changed: u64 = copied.iter().map(|(_, s)| s.changed).sum();
        let sites: Vec<Value> = copied.iter().map(|(line, s)| json!({"line": line, "calls": s.calls, "changed": s.changed})).collect();
        let session_sites: Vec<Value> = lock(&self.session_sites).iter().map(|(line, builds)| json!({"line": line, "builds": builds})).collect();
        json!({
            "started": get(&self.started),
            "now": now_ms(),
            "store": {
                "updates": updates,
                "changed": changed,
                "writes": get(&self.writes),
                "bytesWritten": get(&self.bytes_written),
                // The retained serialisation, not the file (see above)
                "lastBytes": last_bytes,
                "serialiseMicros": get(&self.serialise_micros),
                "writeMicros": get(&self.write_micros),
                "holdMicros": get(&self.hold_micros),
                "longestHoldMicros": get(&self.longest_hold_micros),
                "sites": sites,
            },
            // Builds per call site, read apart from the total: a build in flight may be in one and not yet the other
            "sessions": {"builds": get(&self.session_builds), "micros": get(&self.session_micros), "sites": session_sites},
            "screens": {"reads": get(&self.screen_reads), "bytes": get(&self.screen_bytes)},
            "hooks": get(&self.hooks),
            "processTables": get(&self.process_tables),
            "runnerEvents": get(&self.runner_events),
        })
    }
}

/// Every number of a value as 0; anything else as it is.
#[cfg(test)]
fn zeroed(v: &Value) -> Value {
    match v {
        Value::Number(_) => json!(0),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), zeroed(v))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(zeroed).collect()),
        other => other.clone(),
    }
}

/// A `stats` answer has the fixed keys of `Perf::stats` and numbers in
/// every leaf, source lines included: no text can be in it, neither as a
/// value nor as a key.
#[cfg(test)]
pub fn fixed_numbers_only(stats: &Value) -> bool {
    let mut shape = zeroed(stats);
    let sites = shape["store"]["sites"].take();
    let site = json!({"line": 0, "calls": 0, "changed": 0});
    let builds = shape["sessions"]["sites"].take();
    let build = json!({"line": 0, "builds": 0});
    // MCR-427: the service adds the passthrough's record of work calls (`observed.rs`) to `Perf`'s
    let observed = shape.as_object_mut().and_then(|o| o.remove("observed"));
    // D20: and the session tracker's, once it runs
    let tracker = shape.as_object_mut().and_then(|o| o.remove("tracker"));
    let counters = json!({"open": 0, "appends": 0, "appendMicros": 0, "longestAppendMicros": 0, "failed": 0, "dropped": 0, "waiting": 0, "longestQueue": 0});
    observed.is_none_or(|o| o == json!({"items": 0, "dropped": 0}))
        && tracker.is_none_or(|t| t == counters)
        && sites.as_array().is_some_and(|all| all.iter().all(|s| *s == site))
        && builds.as_array().is_some_and(|all| all.iter().all(|s| *s == build))
        && shape
            == json!({
                "started": 0, "now": 0,
                "store": {"updates": 0, "changed": 0, "writes": 0, "bytesWritten": 0, "lastBytes": 0, "serialiseMicros": 0, "writeMicros": 0, "holdMicros": 0, "longestHoldMicros": 0, "sites": null},
                "sessions": {"builds": 0, "micros": 0, "sites": null},
                "screens": {"reads": 0, "bytes": 0},
                "hooks": 0, "processTables": 0, "runnerEvents": 0,
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_told_from_none_by_the_bytes() {
        let perf = Perf::new();
        assert!(perf.saved(b"{\"a\":1}".to_vec(), None, Duration::ZERO), "the first has nothing to compare with");
        assert!(!perf.saved(b"{\"a\":1}".to_vec(), None, Duration::ZERO));
        assert!(perf.saved(b"{\"a\":2}".to_vec(), None, Duration::ZERO));
        perf.update(7, Some(false), Duration::from_micros(5));
        perf.update(7, Some(true), Duration::from_micros(9));
        perf.update(9, None, Duration::from_micros(1));
        let stats = perf.stats();
        assert!(fixed_numbers_only(&stats), "{stats}");
        // A key or a value that is text is refused
        let mut keyed = stats.clone();
        keyed["store"]["sites"][0] = json!({"line": 7, "calls": 2, "/Users/someone/title": 1});
        let mut texted = stats.clone();
        texted["hooks"] = json!("hooks");
        assert!(!fixed_numbers_only(&keyed) && !fixed_numbers_only(&texted));
        assert_eq!(stats["store"]["updates"], 3);
        assert_eq!(stats["store"]["changed"], 1);
        assert_eq!(stats["store"]["holdMicros"], 15);
        assert_eq!(stats["store"]["longestHoldMicros"], 9);
        assert_eq!(stats["store"]["lastBytes"], 7);
        assert_eq!(stats["store"]["sites"], json!([{"line": 7, "calls": 2, "changed": 1}, {"line": 9, "calls": 1, "changed": 0}]));
    }

    #[test]
    fn a_baseline_makes_the_same_bytes_no_change() {
        let perf = Perf::new();
        perf.baseline(b"{}".to_vec());
        assert!(!perf.saved(b"{}".to_vec(), None, Duration::ZERO));
        assert_eq!(perf.stats()["store"]["serialiseMicros"], 0);
    }

    /// MCR-293 review 18637 (P1): `saved` runs under the store guard and a
    /// `stats` reader at any time; no two Perf locks nest, so neither waits
    /// on the other. On the nested locks of 82cb89c (`saved` then `image`
    /// for the numbers) this stops within the timeout and fails instead of
    /// hanging the run.
    #[test]
    fn saved_and_stats_never_wait_on_each_other() {
        let perf = std::sync::Arc::new(Perf::new());
        let (done, finished) = std::sync::mpsc::channel();
        for reader in [false, true] {
            let (perf, done) = (perf.clone(), done.clone());
            // Detached: a deadlocked pair is left behind, and the test fails below
            std::thread::spawn(move || {
                let image = vec![0u8; 1 << 14];
                for i in 0..20_000usize {
                    if reader {
                        let _ = perf.stats();
                    } else {
                        let mut bytes = image.clone();
                        bytes[0] = (i % 2) as u8;
                        // Every third with numbers, the rest without: `stats` reads both forms
                        perf.saved(bytes, (i % 3 == 0).then_some(i), Duration::ZERO);
                    }
                }
                let _ = done.send(());
            });
        }
        for _ in 0..2 {
            finished.recv_timeout(Duration::from_secs(30)).expect("saved and stats waited on each other");
        }
    }

    #[test]
    fn a_timer_adds_its_time_when_dropped() {
        let perf = Perf::new();
        {
            let _t = perf.session_build(40);
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = perf.session_build(12);
        let _ = perf.session_build(40);
        let stats = perf.stats();
        assert!(fixed_numbers_only(&stats), "{stats}");
        assert_eq!(stats["sessions"]["builds"], 3);
        assert!(stats["sessions"]["micros"].as_u64().unwrap() >= 2000);
        // Per call site, by source line (MCR-333)
        assert_eq!(stats["sessions"]["sites"], json!([{"line": 12, "builds": 1}, {"line": 40, "builds": 2}]));
        // A text in a build site is refused
        let mut texted = stats.clone();
        texted["sessions"]["sites"][0]["line"] = json!("/Users/someone");
        assert!(!fixed_numbers_only(&texted));
    }
}
