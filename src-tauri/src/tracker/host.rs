//! The engine beside the harness (D20): `teob-local` on a runtime of its own,
//! its journal in the service's folder, and one thread that sends the store's
//! facts in the order the store made them.
use super::track::{self, Ack, Command, Event, Seen, State, Track};
use super::Numbered;
use std::collections::{BTreeMap, BTreeSet};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use teob::runtime::dedup::{self, DedupWindow, Deduplicated};
use teob::runtime::{CommandId, CommandProvenance, Config, SnapshotPolicy};
use teob_local::{Builder, Class, ClassHandle, HostError, LocalHost, PurgeError};

const CLASS: &str = "track";
/// The journal is one file on a local disk: past this it is not coming
const OPEN: Duration = Duration::from_secs(10);
const ASK: Duration = Duration::from_secs(5);
/// What a track may take to finish its turns before it is deleted: less than `ASK`
const FINISH: Duration = Duration::from_secs(2);
/// Waits before a failed append is tried again, under the same id
const AGAIN: [Duration; 2] = [Duration::from_millis(200), Duration::from_secs(1)];
/// A track nobody asks for this long is let go, and read again when it is next asked
const IDLE: Duration = if cfg!(test) { Duration::from_secs(1) } else { Duration::from_secs(30) };
const IDLE_CHECK: Duration = if cfg!(test) { Duration::from_millis(200) } else { Duration::from_secs(5) };
/// How long a track is left alone after the journal failed it. The engine
/// keeps a failed write and answers with it, also once the disk is well again,
/// until it lets the track go; each question would put that off (CORE-1049).
/// So this is longer than `IDLE` and `IDLE_CHECK` together.
const REST: Duration = if cfg!(test) { Duration::from_secs(2) } else { Duration::from_secs(45) };
/// Facts that wait for the journal at once. Past it they are dropped and
/// counted, and the track records the gap.
const QUEUE: u64 = 10_000;
/// Answers kept for repeated ids. They are part of the state and of every
/// snapshot. Only the feeder sends an id again, right after it failed, so
/// this covers more than it needs.
const ANSWERS: usize = 256;
pub const PAGE: usize = 200;

/// Which part of a track is read, by sequence number
#[derive(Clone, Copy, Debug)]
pub enum Page {
    After(u64),
    /// The events right before this one, or the newest
    Before(Option<u64>),
}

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
    Sweep(Sweep, u64, mpsc::Sender<(String, State)>),
    Read(String),
    Delete(String, mpsc::Sender<String>),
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
    /// Tracks as they are after their last write, until the service takes them
    fresh: Mutex<BTreeMap<String, State>>,
    /// Tracks that could not be read after a change of their items
    unread: Mutex<BTreeSet<String>>,
    /// Tracks the journal failed, each with the time it may be asked again
    resting: Mutex<BTreeMap<String, Instant>>,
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
            fresh: Mutex::default(),
            unread: Mutex::default(),
            resting: Mutex::default(),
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
            let track = fact.track.clone();
            let waiting = self.shared.count.waiting.fetch_add(1, Relaxed) + 1;
            if waiting > QUEUE || !self.send(Job::Fact(fact)) {
                self.shared.count.waiting.fetch_sub(1, Relaxed);
                self.shared.count.dropped.fetch_add(1, Relaxed);
                self.shared.count.failed.fetch_add(1, Relaxed);
                // What it does not have is told again once it is read back
                crate::runner::lock(&self.shared.unread).insert(track);
                continue;
            }
            self.shared.count.longest_queue.fetch_max(waiting, Relaxed);
        }
    }

    fn send(&self, job: Job) -> bool {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).send(job).is_ok()
    }

    /// Gives each open track what the store holds, and returns the tracks as
    /// they are then. Through the same queue as the facts, or an older look at
    /// the store could undo a newer fact. What is not answered in `budget`
    /// still runs, but does not come back.
    pub fn sweep(&self, sweeps: Vec<Sweep>, at: u64, budget: Duration) -> Vec<(String, State)> {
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

    /// Deletes the whole history of each track, and returns the ones that are
    /// gone. The caller no longer tells them anything: the next command to a
    /// deleted track would begin an empty one. Through the same queue as the
    /// facts, so all that was told before is deleted too. One that is not
    /// answered in `budget` can be gone all the same: to delete it again is safe.
    pub fn delete(&self, tracks: Vec<String>, budget: Duration) -> Vec<String> {
        let until = Instant::now() + budget;
        let (reply, answers) = mpsc::channel();
        for track in tracks {
            self.shared.count.waiting.fetch_add(1, Relaxed);
            if !self.send(Job::Delete(track, reply.clone())) {
                self.shared.count.waiting.fetch_sub(1, Relaxed);
            }
        }
        drop(reply);
        let mut gone = Vec::new();
        while let Ok(one) = answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
            gone.push(one);
        }
        gone
    }

    /// The tracks that changed since this was asked last, as they are now.
    /// From memory. Two callers can each hold a state of the same track, so
    /// whoever keeps one compares `rev`. One that could not be read is read again.
    pub fn fresh(&self) -> BTreeMap<String, State> {
        for track in std::mem::take(&mut *crate::runner::lock(&self.shared.unread)) {
            self.shared.count.waiting.fetch_add(1, Relaxed);
            if !self.send(Job::Read(track)) {
                self.shared.count.waiting.fetch_sub(1, Relaxed);
            }
        }
        std::mem::take(&mut *crate::runner::lock(&self.shared.fresh))
    }

    /// Nothing waits for the journal.
    pub fn idle(&self) -> bool {
        self.shared.count.waiting.load(Relaxed) == 0
    }

    /// The journal did not open, or did not take the last thing it was given.
    pub fn down(&self) -> bool {
        self.shared.refused.get().is_some() || self.shared.failing.load(Relaxed)
    }

    /// Waits until the queue is empty; whether it is.
    pub fn drain(&self, budget: Duration) -> bool {
        let until = Instant::now() + budget;
        while !self.idle() {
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
    /// page that follows, null on the last one; `prev` the `before` of the one
    /// ahead of it, null on the first.
    pub fn history(&self, track: &str, page: Page, limit: usize) -> Result<Value, String> {
        let engine = self.shared.engine()?;
        let journal = engine.host.journal();
        let limit = limit.clamp(1, PAGE);
        let read = |after: u64, limit: usize| engine.wait(async { journal.events(CLASS, track, after, limit).await })?.map_err(|e| e.to_string());
        let (after, limit) = match page {
            Page::After(after) => (after, limit),
            Page::Before(before) => {
                let last = match before {
                    Some(before) => before.saturating_sub(1),
                    None => read(0, 1)?.head,
                };
                let after = last.saturating_sub(limit as u64);
                (after, (last - after) as usize)
            }
        };
        let page = read(after, limit.max(1))?;
        let prev = (after > 0).then_some(after + 1);
        let mut events = Vec::with_capacity(page.events.len());
        for stored in page.events {
            let Some(record) = dedup::inner_record(&stored.record).map_err(|e| e.to_string())? else { continue };
            let event: Event = teob::codec::decode(track::MANIFEST, &record).map_err(|e| e.to_string())?;
            let mut event = serde_json::to_value(event).map_err(|e| e.to_string())?;
            event["seq"] = json!(stored.seq);
            events.push(event);
        }
        Ok(json!({ "track": track, "events": events, "head": page.head, "next": page.next, "prev": prev }))
    }

    /// The track as folded by the engine. Not through `read`: only the feeder fills `fresh`.
    /// Nor is a track that rests asked, or it would never come back; and one
    /// that fails here is not put to rest, which would cost it facts.
    pub fn projection(&self, track: &str) -> Result<Box<State>, String> {
        let engine = self.shared.engine()?;
        if self.shared.rests(track) {
            return Err("The journal failed this track a moment ago. Try again in a minute".into());
        }
        let answer = engine.wait(engine.tracks.ask(track, Command::Read, ASK)).and_then(|answer| answer.map_err(|_| "The journal could not be read".into()));
        let state = answer?.reply.and_then(|ack| ack.state).ok_or("The journal gave no answer")?;
        if state.rev == 0 {
            return Err("There is no such track".into());
        }
        Ok(state)
    }

    pub fn numbers(&self, track: &str, now: u64) -> Result<Value, String> {
        let state = self.projection(track)?;
        Ok(super::summary(&state, now))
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

    /// As after a write that failed.
    #[cfg(test)]
    pub fn rest(&self, track: &str) {
        self.shared.rest(track);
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
    let builder = builder.idle_after(IDLE).sweep_every(IDLE_CHECK);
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
                let items = matches!(&write.command, Command::Fact { fact, .. } if fact.of_item());
                let recorded = self.append(&write).is_ok_and(|ack| !ack.behind);
                if !recorded {
                    self.count.failed.fetch_add(1, Relaxed);
                }
                // Also when it was not recorded: that is how the store learns of it
                if items || !recorded {
                    self.read(&write.track);
                }
            }
            Job::Read(track) => drop(self.read(&track)),
            Job::Delete(track, reply) => {
                if self.delete(&track) {
                    drop(reply.send(track));
                }
            }
            Job::Sweep(s, at, reply) => {
                let write = Write {
                    id: Id::sweep(&self.run, &s.track),
                    track: s.track,
                    command: Command::Sweep { at, root: s.root, facts: s.facts, members: s.members, unread: s.unread },
                };
                match self.append(&write) {
                    Ok(_) => {
                        if let Some(state) = self.read(&write.track) {
                            drop(reply.send((write.track, state)));
                        }
                    }
                    Err(_) => {
                        self.count.failed.fetch_add(1, Relaxed);
                        // The store needs its count of facts, later if not now
                        crate::runner::lock(&self.unread).insert(write.track);
                    }
                }
            }
        }
        self.count.waiting.fetch_sub(1, Relaxed);
    }

    fn rests(&self, track: &str) -> bool {
        let mut resting = crate::runner::lock(&self.resting);
        resting.retain(|_, until| *until > Instant::now());
        resting.contains_key(track)
    }

    fn rest(&self, track: &str) {
        crate::runner::lock(&self.resting).insert(track.to_owned(), Instant::now() + REST);
    }

    /// Puts the track's state where the service finds it. Only the feeder
    /// reads, so a later state never gives way to an earlier one.
    fn read(&self, track: &str) -> Option<State> {
        let engine = self.engine().ok()?;
        if self.rests(track) {
            crate::runner::lock(&self.unread).insert(track.to_owned());
            return None;
        }
        match engine.runtime.block_on(engine.tracks.ask(track, Command::Read, ASK)) {
            Ok(answer) => {
                let state = *answer.reply?.state?;
                crate::runner::lock(&self.fresh).insert(track.to_owned(), state.clone());
                Some(state)
            }
            Err(e) => {
                eprintln!("harness: the session tracker could not read a track: {e:?}");
                self.rest(track);
                crate::runner::lock(&self.unread).insert(track.to_owned());
                None
            }
        }
    }

    /// Whether the track is gone: its events, its snapshots and the answers kept for it.
    fn delete(&self, track: &str) -> bool {
        let Ok(engine) = self.engine() else { return false };
        if self.rests(track) {
            return false;
        }
        crate::runner::lock(&self.unread).remove(track);
        crate::runner::lock(&self.fresh).remove(track);
        // Past the time of `wait` the engine goes on with it by itself
        let why = match engine.wait(engine.tracks.purge(track, FINISH)) {
            Ok(Ok(_)) => return true,
            Ok(Err(PurgeError::Busy | PurgeError::Closed)) => return false,
            Ok(Err(e)) => e.to_string(),
            Err(e) => e,
        };
        eprintln!("harness: the session tracker could not delete a track: {why}");
        self.rest(track);
        false
    }

    /// One command, again under its id when the answer did not come: the engine
    /// then gives the first answer or runs it for the first time.
    fn append(&self, write: &Write) -> Result<Ack, String> {
        let engine = self.engine()?;
        if self.rests(&write.track) {
            return Err("the journal failed this track a moment ago".into());
        }
        let waits: &[Duration] = if self.failing.load(Relaxed) { &[] } else { &AGAIN };
        let mut last = String::new();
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
                    return answer.reply.ok_or_else(|| "the journal gave no answer".into());
                }
                Err(HostError::Reply(e)) if dedup::is_refused_repeat(&e.to_string()) => {
                    eprintln!("harness: the session tracker refused {}: {e}", write.id.0);
                    return Err(e.to_string());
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
            last = why;
        }
        self.rest(&write.track);
        Err(last)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Change, Fact, Leaving};
    use super::*;

    /// Ends only a test that hangs: each wait is over once its answer comes, which a slow disk makes late (MCR-788)
    const ANSWERED: Duration = Duration::from_secs(900);

    fn seen(member: &str, state: &str) -> Seen {
        Seen { member: member.into(), session: member.into(), state: state.into(), profile: "claude".into(), under: None, seat: None, run: None, prompt: None, refs: Default::default() }
    }

    fn numbered(track: &str, number: u64, fact: Fact) -> Numbered {
        Numbered { track: track.into(), root: "a".into(), number, at: number * 10, fact }
    }

    fn joined(track: &str) -> Numbered {
        numbered(track, 1, Fact::Joined { seen: Box::new(seen("a", "working")), from: None })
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
        let first = tracker.history("t", Page::After(0), 3).unwrap();
        assert_eq!((kinds(&first), &first["head"], &first["next"]), (vec!["opened", "joined", "state"], &json!(4), &json!(3)));
        drop(tracker);
        assert!(dir.path().join("tracker/journal.sqlite").is_file());

        let tracker = Tracker::open(dir.path());
        let rest = tracker.history("t", Page::After(3), 3).unwrap();
        assert_eq!((kinds(&rest), &rest["events"][0]["seq"], &rest["next"]), (vec!["state"], &json!(4), &Value::Null));
        // Back from the newest
        let page = |before| tracker.history("t", Page::Before(before), 3).unwrap();
        let seqs = |page: &Value| page["events"].as_array().unwrap().iter().map(|e| e["seq"].as_u64().unwrap()).collect::<Vec<_>>();
        assert_eq!((seqs(&page(None)), &page(None)["prev"]), (vec![2, 3, 4], &json!(2)));
        assert_eq!((seqs(&page(Some(2))), &page(Some(2))["prev"]), (vec![1], &Value::Null));
        // And the numbers, of which the service's own reading learns nothing
        let numbers = tracker.numbers("t", 50).unwrap();
        assert_eq!((&numbers["counts"]["turns"], &numbers["time"]["working"]), (&json!(2), &json!(10 + 20)));
        assert!(tracker.numbers("other", 50).is_err() && tracker.fresh().is_empty());
        let sweep = Sweep { track: "t".into(), root: "a".into(), facts: 1, members: vec![], unread: false };
        assert_eq!(tracker.sweep(vec![sweep], 99, ANSWERED).iter().map(|(t, s)| (t.as_str(), s.facts)).collect::<Vec<_>>(), [("t", 3)]);
        assert_eq!(tracker.state("t").ended, Some(99));
    }

    #[test]
    fn a_deleted_track_leaves_nothing_and_the_others_stay() {
        let dir = tempfile::tempdir().unwrap();
        let tracker = Tracker::open(dir.path());
        // Past a snapshot, which goes too
        tracker.push(std::iter::once(joined("t")).chain((2..=1100).map(|n| state("t", n))).chain([joined("u"), filed(1101)]).collect());
        let gone = tracker.delete(vec!["t".into(), "never".into()], ANSWERED);
        assert_eq!(gone, ["t", "never"]);
        assert!(tracker.fresh().is_empty(), "nothing of it is told back");
        drop(tracker);
        let tracker = Tracker::open(dir.path());
        assert_eq!(tracker.history("t", Page::After(0), 5).unwrap()["head"], 0);
        assert_eq!((tracker.state("t").facts, tracker.state("u").facts), (0, 1));
        // To delete it again is safe, and its number 1 is a new one
        assert_eq!(tracker.delete(vec!["t".into()], ANSWERED), ["t"]);
        tracker.push(vec![joined("t")]);
        assert_eq!((tracker.state("t").facts, &tracker.stats()["failed"]), (1, &json!(0)));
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

    fn filed(number: u64) -> Numbered {
        let report = crate::harness::Report { id: format!("r{number}"), kind: "needs_human".into(), text: "Which one?".into(), ..Default::default() };
        numbered("t", number, Fact::Item { author: "a".into(), item: Box::new(Change::ReportFiled { report: Box::new(report) }) })
    }

    fn sql(dir: &Path, text: &'static str) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            use sqlx::Connection;
            let mut db = sqlx::SqliteConnection::connect(&url(&dir.join("tracker/journal.sqlite")).unwrap()).await.unwrap();
            sqlx::query(text).execute(&mut db).await.unwrap();
            db.close().await.unwrap();
        })
    }

    #[test]
    fn numbers_that_fail_never_put_a_track_to_rest() {
        let dir = tempfile::tempdir().unwrap();
        let tracker = Tracker::open(dir.path());
        tracker.push(vec![joined("t"), joined("u")]);
        assert!(tracker.emptied());
        drop(tracker);
        let tracker = Tracker::open(dir.path());
        assert!(tracker.numbers("u", 9).is_ok());
        sql(dir.path(), "ALTER TABLE teob_flow_batches RENAME TO away");
        let why = tracker.numbers("t", 9).unwrap_err();
        assert!(!why.contains("no such track"), "{why}");
        // A rest would cost it the facts of the next minute
        assert!(!tracker.shared.rests("t"));
        // One the feeder started is kept
        tracker.shared.rest("u");
        assert!(tracker.numbers("u", 9).unwrap_err().contains("a moment ago"));
    }

    #[test]
    fn a_fact_the_journal_does_not_take_is_recorded_when_it_comes_again() {
        let dir = tempfile::tempdir().unwrap();
        let tracker = Tracker::open(dir.path());
        tracker.push(vec![joined("t"), joined("u")]);
        assert!(tracker.emptied());
        assert!(tracker.fresh().is_empty(), "only a change of an item is told back");
        let sql = |text| sql(dir.path(), text);
        sql("CREATE TRIGGER full BEFORE INSERT ON teob_flow_batches BEGIN SELECT RAISE(ABORT, 'the disk is full'); END");
        tracker.push(vec![filed(2)]);
        assert!(tracker.emptied());
        assert_eq!(tracker.stats()["failed"], 1);
        assert!(tracker.down());
        assert!(tracker.numbers("t", 9).unwrap_err().contains("a moment ago"));
        let sweep = Sweep { track: "u".into(), root: "a".into(), facts: 5, members: vec![], unread: true };
        assert!(tracker.sweep(vec![sweep], 9, ANSWERED).is_empty());
        // Nor can the track be read back meanwhile: it is asked for until it can
        assert!(tracker.fresh().is_empty());
        assert!(tracker.emptied());
        sql("DROP TRIGGER full");
        // The engine answers with the failed write until it let the track go. That
        // comes about although the track is asked for all the time
        let until = Instant::now() + ANSWERED;
        let mut back = BTreeMap::new();
        while back.len() < 2 {
            assert!(Instant::now() < until, "a track did not come back");
            // Neither does who asks for its numbers all the time keep it away
            let _ = tracker.numbers("t", 9);
            back.extend(tracker.fresh());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!((back["t"].facts, back["u"].facts), (1, 1));
        assert!(tracker.numbers("t", 9).is_ok());
        tracker.push(vec![filed(2), filed(2), state("t", 3)]);
        let state = tracker.state("t");
        assert_eq!((state.facts, state.lost, state.items.reports.len()), (3, 0, 1));
        assert_eq!(tracker.fresh()["t"].items, state.items);
        assert!(tracker.fresh().is_empty() && !tracker.down());
    }

    #[test]
    fn a_fact_past_the_queue_is_dropped_and_its_track_read_again() {
        let tracker = Tracker::memory();
        tracker.push(vec![joined("t")]);
        assert!(tracker.emptied());
        tracker.shared.count.waiting.fetch_add(QUEUE, Relaxed);
        tracker.push(vec![filed(2)]);
        tracker.shared.count.waiting.fetch_sub(QUEUE, Relaxed);
        assert_eq!((&tracker.stats()["dropped"], &tracker.stats()["failed"]), (&json!(1), &json!(1)));
        assert!(tracker.fresh().is_empty());
        assert!(tracker.emptied());
        assert_eq!(tracker.fresh()["t"].facts, 1);
        tracker.push(vec![state("t", 4)]);
        assert_eq!((tracker.state("t").facts, tracker.state("t").lost), (4, 2));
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
        assert!(tracker.down());
        assert!(tracker.history("t", Page::After(0), 1).unwrap_err().contains("no journal"));
        assert!(tracker.sweep(vec![Sweep { track: "t".into(), root: "a".into(), facts: 0, members: vec![], unread: false }], 1, ANSWERED).is_empty());
        drop(tracker);
        assert_eq!(files(dir), before);
    }

    /// `cargo test --release -- --ignored --nocapture a_start_with`: what a
    /// start costs with a week of ended tracks, and a fact on disk.
    #[test]
    #[ignore]
    fn a_start_with_many_tracks_is_measured() {
        const TRACKS: usize = 520;
        const LIVE: usize = 20;
        let dir = tempfile::tempdir().unwrap();
        let tracker = Tracker::open(dir.path());
        let mut facts = 0;
        for i in 0..TRACKS {
            let (track, last) = (format!("trk-{i:032}"), if i < LIVE { 200 } else { 10 });
            tracker.push(vec![joined(&track)]);
            tracker.push((2..last).map(|n| state(&track, n)).collect());
            tracker.push(vec![if i < LIVE { state(&track, last) } else { numbered(&track, last, Fact::Left { member: "a".into(), leaving: Leaving::Ended }) }]);
            facts += last;
        }
        assert!(tracker.emptied());
        let write = tracker.stats();
        drop(tracker);
        let bytes: usize = files(dir.path()).iter().map(|(_, b)| b.len()).sum();
        let began = Instant::now();
        let tracker = Tracker::open(dir.path());
        let opened = began.elapsed();
        let sweep = |i: usize| Sweep { track: format!("trk-{i:032}"), root: "a".into(), facts: if i < LIVE { 200 } else { 10 }, members: if i < LIVE { vec![seen("a", "idle")] } else { vec![] }, unread: false };
        let known = tracker.sweep((0..TRACKS).map(sweep).collect(), 9_999, ANSWERED);
        eprintln!("{facts} facts, {} bytes each on disk; {write}; open {opened:?}, open and sweep {:?}", bytes as u64 / facts, began.elapsed());
        assert_eq!((known.len(), &tracker.stats()["failed"]), (TRACKS, &json!(0)));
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
