//! The engine beside the harness (D20): `teob-local` on a runtime of its own,
//! its journal in the service's folder, and one thread that sends the store's
//! facts in the order the store made them.
use super::track::{self, Ack, Command, Event, Seen, Track};
use super::Numbered;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use teob::runtime::dedup::{self, DedupWindow, Deduplicated};
use teob::runtime::{CommandId, CommandProvenance, Config, SnapshotPolicy};
use teob_local::{Builder, Class, ClassHandle, HostError, LocalHost};

const CLASS: &str = "track";
/// The journal is one file on a local disk: past this it is not coming
const OPEN: Duration = Duration::from_secs(10);
const ASK: Duration = Duration::from_secs(5);
/// Waits before a failed append is tried again, under the same id
const AGAIN: [Duration; 2] = [Duration::from_millis(200), Duration::from_secs(1)];
/// Facts that wait for the journal at once. Past it they are dropped and
/// counted, and the track records the gap.
const QUEUE: u64 = 10_000;
/// Answers kept for repeated ids. They are part of the state and of every
/// snapshot. Only the feeder sends an id again, right after it failed, so
/// this covers more than it needs.
const ANSWERS: usize = 256;
pub const PAGE: usize = 200;

/// What the store holds of one track when the service starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sweep {
    pub track: String,
    pub root: String,
    pub facts: u64,
    pub members: Vec<Seen>,
    pub unread: bool,
}

/// The id of a command that writes. Every such command has one, made here: the
/// engine runs a command without an id each time it comes.
struct Id(String);

impl Id {
    fn fact(track: &str, number: u64) -> Self {
        Id(format!("fact:{track}:{number}"))
    }

    fn sweep(run: &str, track: &str) -> Self {
        Id(format!("sweep:{run}:{track}"))
    }

    fn provenance(&self) -> CommandProvenance {
        let hash = Sha256::digest(self.0.as_bytes());
        let half = |at: usize| uuid::Uuid::from_slice(&hash[at..at + 16]).expect("16 bytes of a hash");
        CommandProvenance::new(CommandId { client: half(0), request: half(16) })
    }
}

struct Write {
    id: Id,
    track: String,
    command: Command,
}

enum Job {
    Fact(Numbered),
    Sweep(Sweep, u64, mpsc::Sender<(String, u64)>),
}

#[derive(Default)]
struct Counters {
    appends: AtomicU64,
    append_micros: AtomicU64,
    longest_append_micros: AtomicU64,
    /// Facts that did not reach the journal
    failed: AtomicU64,
    /// Of these, the ones dropped because too many waited
    dropped: AtomicU64,
    waiting: AtomicU64,
    longest_queue: AtomicU64,
}

struct Engine {
    // Before the runtime, which ends its tasks when it goes
    tracks: ClassHandle<Deduplicated<Track>>,
    host: LocalHost,
    runtime: tokio::runtime::Runtime,
}

struct Shared {
    /// This run of the service, in the ids of its sweeps
    run: String,
    engine: OnceLock<Engine>,
    /// Why there is no engine
    refused: OnceLock<String>,
    /// The last append failed: the next is tried once, so that a full disk does not hold the queue
    failing: AtomicBool,
    count: Counters,
}

pub struct Tracker {
    shared: Arc<Shared>,
    queue: Mutex<mpsc::Sender<Job>>,
}

/// The journal's address. The path is encoded, as a space, a `?`, a `%` and a
/// drive letter each mean something in an address; `sqlite://C:\...` reads the
/// drive as a host with a port (CORE-1038).
fn url(file: &Path) -> Result<String, String> {
    let path = file.to_str().ok_or("The path of the journal is not Unicode")?;
    let mut out = String::from("sqlite:");
    for b in path.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    Ok(out + "?mode=rwc")
}

impl Tracker {
    /// The tracker on its journal below `dir`. It always comes back: a journal
    /// that cannot be opened is left as it is, facts are counted as failed and
    /// the store goes on numbering, so that the gap shows once it opens again.
    pub fn open(dir: &Path) -> Self {
        let folder = dir.join("tracker");
        let builder = crate::ipc::private_dir(&folder).and_then(|()| url(&folder.join("journal.sqlite"))).map(LocalHost::sqlite);
        Self::with(builder)
    }

    #[cfg(test)]
    pub fn memory() -> Self {
        Self::with(Ok(LocalHost::memory()))
    }

    fn with(builder: Result<Builder, String>) -> Self {
        let shared = Arc::new(Shared {
            run: crate::runner::random_id(),
            engine: OnceLock::new(),
            refused: OnceLock::new(),
            failing: AtomicBool::new(false),
            count: Counters::default(),
        });
        match builder.and_then(start) {
            Ok(engine) => drop(shared.engine.set(engine)),
            Err(why) => {
                eprintln!("harness: the session tracker records nothing: {why}");
                let _ = shared.refused.set(why);
            }
        }
        let (queue, jobs) = mpsc::channel();
        let feeder = shared.clone();
        if let Err(e) = std::thread::Builder::new().name("tracker".into()).spawn(move || jobs.into_iter().for_each(|job| feeder.run(job))) {
            eprintln!("harness: the session tracker's thread did not start: {e}");
        }
        Self { shared, queue: Mutex::new(queue) }
    }

    /// Takes facts in the store's order. Called with the store locked, so it
    /// only queues: nothing here waits for the journal.
    pub fn push(&self, facts: Vec<Numbered>) {
        for fact in facts {
            let waiting = self.shared.count.waiting.fetch_add(1, Relaxed) + 1;
            if waiting > QUEUE || !self.send(Job::Fact(fact)) {
                self.shared.count.waiting.fetch_sub(1, Relaxed);
                self.shared.count.dropped.fetch_add(1, Relaxed);
                self.shared.count.failed.fetch_add(1, Relaxed);
                continue;
            }
            self.shared.count.longest_queue.fetch_max(waiting, Relaxed);
        }
    }

    fn send(&self, job: Job) -> bool {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).send(job).is_ok()
    }

    /// Gives each open track what the store holds, and returns the last fact
    /// each has. Through the same queue as the facts, or an older look at the
    /// store could undo a newer fact. What is not answered in `budget` still
    /// runs, but its number does not come back.
    pub fn sweep(&self, sweeps: Vec<Sweep>, at: u64, budget: Duration) -> Vec<(String, u64)> {
        let until = Instant::now() + budget;
        let (reply, answers) = mpsc::channel();
        for sweep in sweeps {
            self.shared.count.waiting.fetch_add(1, Relaxed);
            if !self.send(Job::Sweep(sweep, at, reply.clone())) {
                self.shared.count.waiting.fetch_sub(1, Relaxed);
            }
        }
        drop(reply);
        let mut found = Vec::new();
        while let Ok(one) = answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
            found.push(one);
        }
        found
    }

    /// Waits until the queue is empty; whether it is.
    pub fn drain(&self, budget: Duration) -> bool {
        let until = Instant::now() + budget;
        while self.shared.count.waiting.load(Relaxed) > 0 {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// Waits as long as the queue moves, however slow the disk (MCR-757);
    /// whether it is empty.
    #[cfg(test)]
    pub fn emptied(&self) -> bool {
        loop {
            let before = self.shared.count.waiting.load(Relaxed);
            if self.drain(Duration::from_secs(30)) {
                return true;
            }
            if self.shared.count.waiting.load(Relaxed) == before {
                return false;
            }
        }
    }

    /// A page of a track's events, oldest first. `next` is the `after` of the
    /// page that follows, null on the last one.
    pub fn history(&self, track: &str, after: u64, limit: usize) -> Result<Value, String> {
        let engine = self.shared.engine()?;
        let page = engine.host.journal();
        let page = engine.wait(async { page.events(CLASS, track, after, limit.clamp(1, PAGE)).await })?.map_err(|e| e.to_string())?;
        let mut events = Vec::with_capacity(page.events.len());
        for stored in page.events {
            let Some(record) = dedup::inner_record(&stored.record).map_err(|e| e.to_string())? else { continue };
            let event: Event = teob::codec::decode(track::MANIFEST, &record).map_err(|e| e.to_string())?;
            let mut event = serde_json::to_value(event).map_err(|e| e.to_string())?;
            event["seq"] = json!(stored.seq);
            events.push(event);
        }
        Ok(json!({ "track": track, "events": events, "head": page.head, "next": page.next }))
    }

    /// Numbers only: `stats` is answered without a session's names in it.
    pub fn stats(&self) -> Value {
        let c = &self.shared.count;
        let n = |v: &AtomicU64| v.load(Relaxed);
        json!({
            "open": u8::from(self.shared.engine.get().is_some()),
            "appends": n(&c.appends),
            "appendMicros": n(&c.append_micros),
            "longestAppendMicros": n(&c.longest_append_micros),
            "failed": n(&c.failed),
            "dropped": n(&c.dropped),
            "waiting": n(&c.waiting),
            "longestQueue": n(&c.longest_queue),
        })
    }

    #[cfg(test)]
    pub fn state(&self, track: &str) -> track::State {
        assert!(self.emptied(), "the queue did not empty");
        let engine = self.shared.engine().unwrap();
        let folded = engine.runtime.block_on(engine.tracks.fold_as_of(track, teob_local::AsOf::Head)).unwrap();
        folded.state.inner
    }
}

fn start(builder: Builder) -> Result<Engine, String> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).thread_name("tracker-engine").enable_all().build().map_err(|e| e.to_string())?;
    let window = DedupWindow { max_entries: Some(ANSWERS), max_age: None };
    // Refused only for a window without a bound
    Deduplicated::new(Track, window)?;
    let config = Config { snapshots: SnapshotPolicy { every: Some(1000), keep: 2 }, ..Config::default() };
    let class = Class::new(CLASS, move |_| Deduplicated::new(Track, window).expect("the window was checked")).entity(config);
    let started = runtime.block_on(async { tokio::time::timeout(OPEN, builder.class(class).start()).await });
    let host = started.map_err(|_| "The journal did not open in time")?.map_err(|e| e.to_string())?;
    let tracks = host.class(CLASS).map_err(|e| e.to_string())?;
    Ok(Engine { tracks, host, runtime })
}

impl Engine {
    fn wait<T>(&self, work: impl std::future::Future<Output = T>) -> Result<T, String> {
        self.runtime.block_on(async { tokio::time::timeout(ASK, work).await }).map_err(|_| "The journal did not answer in time".into())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.runtime.block_on(self.host.shutdown(Duration::from_secs(2)));
    }
}

impl Shared {
    fn engine(&self) -> Result<&Engine, String> {
        self.engine.get().ok_or_else(|| format!("The session tracker has no journal: {}", self.refused.get().map_or("it did not start", String::as_str)))
    }

    fn run(&self, job: Job) {
        match job {
            Job::Fact(f) => {
                let write = Write { id: Id::fact(&f.track, f.number), track: f.track, command: Command::Fact { number: f.number, at: f.at, root: f.root, fact: f.fact } };
                if !self.append(&write).is_some_and(|ack| !ack.behind) {
                    self.count.failed.fetch_add(1, Relaxed);
                }
            }
            Job::Sweep(s, at, reply) => {
                let write = Write {
                    id: Id::sweep(&self.run, &s.track),
                    track: s.track,
                    command: Command::Sweep { at, root: s.root, facts: s.facts, members: s.members, unread: s.unread },
                };
                match self.append(&write) {
                    Some(ack) => drop(reply.send((write.track, ack.facts))),
                    None => drop(self.count.failed.fetch_add(1, Relaxed)),
                }
            }
        }
        self.count.waiting.fetch_sub(1, Relaxed);
    }

    /// One command, again under its id when the answer did not come: the engine
    /// then gives the first answer or runs it for the first time.
    fn append(&self, write: &Write) -> Option<Ack> {
        let engine = self.engine.get()?;
        let waits: &[Duration] = if self.failing.load(Relaxed) { &[] } else { &AGAIN };
        for again in waits.iter().map(Some).chain([None]) {
            let began = Instant::now();
            let answer = engine.runtime.block_on(engine.tracks.ask_with(&write.track, write.command.clone(), write.id.provenance(), ASK));
            let why = match answer {
                Ok(answer) => {
                    let took = began.elapsed().as_micros() as u64;
                    self.count.appends.fetch_add(1, Relaxed);
                    self.count.append_micros.fetch_add(took, Relaxed);
                    self.count.longest_append_micros.fetch_max(took, Relaxed);
                    self.failing.store(false, Relaxed);
                    return answer.reply;
                }
                Err(HostError::Reply(e)) if dedup::is_refused_repeat(&e.to_string()) => {
                    eprintln!("harness: the session tracker refused {}: {e}", write.id.0);
                    return None;
                }
                Err(HostError::Reply(e)) => e.to_string(),
                Err(HostError::NotAdmitted { refusal, .. }) => format!("{refusal:?}"),
            };
            match again {
                Some(wait) => std::thread::sleep(*wait),
                // Said once, not for each fact that follows
                None if !self.failing.swap(true, Relaxed) => eprintln!("harness: the session tracker could not write its journal: {why}"),
                None => {}
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Fact, Leaving};
    use super::*;

    fn seen(member: &str, state: &str) -> Seen {
        Seen { member: member.into(), session: member.into(), state: state.into(), profile: "claude".into(), under: None, seat: None, run: None }
    }

    fn numbered(track: &str, number: u64, fact: Fact) -> Numbered {
        Numbered { track: track.into(), root: "a".into(), number, at: number * 10, fact }
    }

    fn joined(track: &str) -> Numbered {
        numbered(track, 1, Fact::Joined { seen: seen("a", "working"), from: None })
    }

    fn state(track: &str, number: u64) -> Numbered {
        numbered(track, number, Fact::State { member: "a".into(), to: if number % 2 == 0 { "idle" } else { "working" }.into(), evidence: None })
    }

    fn kinds(page: &Value) -> Vec<&str> {
        page["events"].as_array().unwrap().iter().map(|e| e["what"]["kind"].as_str().unwrap()).collect()
    }

    #[test]
    fn the_journal_is_read_in_pages_and_outlives_the_service() {
        // Each of these means something in an address; Windows allows no `?` in a name
        let name = if cfg!(windows) { "Application Support % # é" } else { "Application Support % ? # é" };
        let dir = tempfile::Builder::new().prefix(name).tempdir().unwrap();
        let tracker = Tracker::open(dir.path());
        tracker.push(vec![joined("t"), state("t", 2), state("t", 3)]);
        assert!(tracker.emptied());
        assert_eq!(tracker.stats()["failed"], 0, "{:?}", tracker.shared.refused.get());
        let first = tracker.history("t", 0, 3).unwrap();
        assert_eq!((kinds(&first), &first["head"], &first["next"]), (vec!["opened", "joined", "state"], &json!(4), &json!(3)));
        drop(tracker);
        assert!(dir.path().join("tracker/journal.sqlite").is_file());

        let tracker = Tracker::open(dir.path());
        let rest = tracker.history("t", 3, 3).unwrap();
        assert_eq!((kinds(&rest), &rest["events"][0]["seq"], &rest["next"]), (vec!["state"], &json!(4), &Value::Null));
        let sweep = Sweep { track: "t".into(), root: "a".into(), facts: 1, members: vec![], unread: false };
        assert_eq!(tracker.sweep(vec![sweep], 99, Duration::from_secs(30)), [("t".to_string(), 3)]);
        assert_eq!(tracker.state("t").ended, Some(99));
    }

    #[test]
    fn a_repeat_of_a_fact_is_recorded_once() {
        let tracker = Tracker::memory();
        tracker.push(vec![joined("t"), state("t", 2), state("t", 2), joined("t")]);
        assert_eq!(tracker.state("t").rev, 3);
        assert_eq!(tracker.stats()["failed"], 0);
        // The same id for another fact is refused, and counted
        tracker.push(vec![numbered("t", 2, Fact::Left { member: "a".into(), leaving: Leaving::Ended })]);
        assert_eq!(tracker.state("t").rev, 3);
        assert_eq!(tracker.stats()["failed"], 1);
    }

    #[test]
    fn a_track_past_its_snapshot_is_the_whole_history() {
        let tracker = Tracker::memory();
        tracker.push(std::iter::once(joined("t")).chain((2..=1100).map(|n| state("t", n))).collect());
        let state = tracker.state("t");
        assert_eq!((state.facts, state.lost, state.members["a"].entered["idle"]), (1100, 0, 550));
    }

    /// The files of the journal's folder with their bytes.
    fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut all: Vec<_> = std::fs::read_dir(dir.join("tracker")).unwrap().flatten().map(|f| (f.file_name().into_string().unwrap(), std::fs::read(f.path()).unwrap())).collect();
        all.sort();
        all
    }

    /// A journal this build cannot read stays as it is; its facts are counted.
    fn stays(dir: &Path) {
        let before = files(dir);
        let tracker = Tracker::open(dir);
        tracker.push(vec![joined("t")]);
        assert!(tracker.emptied());
        assert_eq!((&tracker.stats()["open"], &tracker.stats()["failed"]), (&json!(0), &json!(1)));
        assert!(tracker.history("t", 0, 1).unwrap_err().contains("no journal"));
        assert!(tracker.sweep(vec![Sweep { track: "t".into(), root: "a".into(), facts: 0, members: vec![], unread: false }], 1, Duration::from_secs(30)).is_empty());
        drop(tracker);
        assert_eq!(files(dir), before);
    }

    #[test]
    fn a_file_that_is_no_journal_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("tracker")).unwrap();
        std::fs::write(dir.path().join("tracker/journal.sqlite"), "not a database, but somebody's file".repeat(200)).unwrap();
        stays(dir.path());
    }

    #[test]
    fn a_journal_of_a_later_engine_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let tracker = Tracker::open(dir.path());
        tracker.push(vec![joined("t")]);
        assert!(tracker.emptied());
        drop(tracker);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            use sqlx::Connection;
            let mut db = sqlx::SqliteConnection::connect(&url(&dir.path().join("tracker/journal.sqlite")).unwrap()).await.unwrap();
            let raised = sqlx::query("UPDATE teob_schema SET version = version + 1000").execute(&mut db).await.unwrap();
            assert!(raised.rows_affected() > 0);
            db.close().await.unwrap();
        });
        stays(dir.path());
    }
}
