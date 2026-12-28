//! State sequence numbers (MCR-293): durable numbers that mirror the
//! decisions the service already makes, so that a waiter (MCR-294) can pin a
//! number and learn of at least one qualifying entry into `idle`, `waiting` or
//! `exited` after it. The design, its decisions D1 to D6 and what it does not
//! cover (N1 to N21) are in docs/architecture/sequence-numbers.md. Nothing here
//! decides anything main decides: the numbering pass runs after `trim` and
//! reads what the writers did.
//!
//! A child module of `harness`, so that it reads the store's own fields.

use super::{Attention, Store, Tracked, ENDED, UNSAVED_PROMPT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The highest number given: 2^53 − 1, exact in every JSON reader.
pub(super) const MAX_SEQ: u64 = (1 << 53) - 1;
/// What one open reserves (D3): the mark only ever holds multiples of it.
pub(super) const BLOCK: u64 = 1 << 32;
/// The mark (D2): the epoch and the highest number this or a later run may give.
pub(super) const MARK_FILE: &str = "harness-numbers.json";
/// The owner lock (D1): one service per state folder.
pub(super) const OWNER_LOCK: &str = "harness.lock";

/// What decided a session's latest entry (§2).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(super) enum Source {
    Created,
    Start,
    Agent,
    TurnEnd,
    Dialog,
    Child,
    Guess,
    Harness,
    Screen,
    Restored,
    Exit,
    Carried,
}

impl Source {
    pub(super) fn name(self) -> &'static str {
        match self {
            Source::Created => "created",
            Source::Start => "start",
            Source::Agent => "agent",
            Source::TurnEnd => "turn_end",
            Source::Dialog => "dialog",
            Source::Child => "child",
            Source::Guess => "guess",
            Source::Harness => "harness",
            Source::Screen => "screen",
            Source::Restored => "restored",
            Source::Exit => "exit",
            Source::Carried => "carried",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Via {
    Reveal,
}

/// A foreground or harness decision that `trim` hid under a subagent's dialog.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Hidden {
    pub state: String,
    pub source: Source,
}

/// A session's numbers (`Tracked.numbers`): storage only. They go into the
/// state file and nowhere else; outbound they come from the projection.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Numbers {
    pub born: u64,
    pub entered: u64,
    pub source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
    pub idle: u64,
    pub waiting: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<Hidden>,
}

/// The store's numbers: the epoch (`None`: the disabled form, D4) and the
/// highest number given.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct StoreNumbers {
    pub epoch: Option<String>,
    pub seq: u64,
}

impl StoreNumbers {
    pub(super) fn disabled() -> Self {
        StoreNumbers { epoch: None, seq: 0 }
    }
}

/// What the writers of one update did to a session (§2), in memory only and
/// for that update only: the numbering pass reads and clears them.
#[derive(Clone, Debug, Default)]
pub(super) struct Tags {
    /// The last guarded state writer that ran: the state it decided, and its source
    pub state: Option<(String, Source)>,
    /// The writer that replaced the session's permission mark
    pub mark: Option<Source>,
    /// `trim` hid this state under a subagent's dialog (`child_was` set)
    pub hid: Option<String>,
    /// `trim` restored `child_was` into this state
    pub restored: Option<String>,
    /// `child_was` was consumed (restored or cleared)
    pub consumed: bool,
}

thread_local! {
    /// Set only while the state file's image is serialised (`image`): the
    /// numbers are in no other serialisation of a store or a session.
    static IMAGE: Cell<bool> = const { Cell::new(false) };
}

/// `skip_serializing_if` of the numbers fields: left out unless the state
/// file's image is being serialised.
pub(super) fn left_out<T>(numbers: &Option<T>) -> bool {
    numbers.is_none() || !IMAGE.with(Cell::get)
}

/// Serialise the state file's image, numbers included.
pub(super) fn image<R>(f: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            IMAGE.with(|c| c.set(false));
        }
    }
    IMAGE.with(|c| c.set(true));
    let _reset = Reset;
    f()
}

/// Which latch an entry into `state` from `source` sets, if it qualifies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Latch {
    Idle,
    Waiting,
}

pub(super) fn latch_of(state: &str, source: Source) -> Option<Latch> {
    match (state, source) {
        ("idle", Source::Start | Source::TurnEnd) => Some(Latch::Idle),
        ("waiting", Source::Dialog | Source::Child) => Some(Latch::Waiting),
        _ => None,
    }
}

/// The valid (state, source) pairs of §2.
pub(super) fn valid_pair(state: &str, source: Source) -> bool {
    use Source::*;
    match state {
        "exited" => source == Exit,
        "waiting" => matches!(source, Child | Dialog | Guess | Harness | Carried),
        "idle" => matches!(source, Start | TurnEnd | Harness | Screen | Restored | Carried),
        "working" | "starting" | "unknown" => matches!(source, Created | Start | Agent | Harness | Screen | Restored | Carried),
        _ => source != Exit,
    }
}

/// The six reachable hidden decisions, which are also the only reveals (§2).
pub(super) fn hidden_pair(state: &str, source: Source) -> bool {
    matches!((state, source), ("idle", Source::Start | Source::TurnEnd | Source::Harness) | ("working", Source::Start | Source::Agent | Source::Harness))
}

/// The source no writer decided: never qualifies, valid for every state
/// (MCR-293 implementation, Q2 to the lead).
fn neutral(state: &str) -> Source {
    if state == ENDED { Source::Exit } else { Source::Carried }
}

/// A session's evidence: the part of main's record that decides its state,
/// as `saved` writes it (§2).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Evidence {
    state: String,
    attention: Option<Attention>,
    child_asks: BTreeSet<String>,
    child_was: Option<String>,
    turn_ended: u64,
}

fn redacted(attention: &Option<Attention>) -> Option<Attention> {
    let mut a = attention.clone();
    if let Some(a) = a.as_mut().filter(|a| a.unsaved) {
        a.text = UNSAVED_PROMPT.into();
    }
    a
}

fn evidence(t: &Tracked) -> Evidence {
    Evidence { state: t.state.clone(), attention: redacted(&t.attention), child_asks: t.child_asks.clone(), child_was: t.child_was.clone(), turn_ended: t.turn_ended }
}

/// A permission mark of the session's own (not a subagent's).
fn own_mark(attention: &Option<Attention>) -> bool {
    attention.as_ref().is_some_and(|a| a.kind == "permission" && !a.child)
}

/// A session as an update found it.
pub(super) struct Before {
    evidence: Evidence,
    born: Option<u64>,
}

/// The numbers part of the image last written successfully (§2): the only
/// source of what goes out.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Projection {
    pub numbers: StoreNumbers,
    pub rows: BTreeMap<String, Published>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Published {
    pub state: String,
    pub numbers: Numbers,
}

/// What a removed lifetime had published, kept for the waits admitted on it (§4).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Observation {
    idle: u64,
    waiting: u64,
    entered: u64,
    exited: bool,
}

/// A wait that passed admission and still waits (§4).
#[derive(Clone, Debug)]
pub(super) struct Admitted {
    pin: Pin,
    observation: Option<Observation>,
}

/// The numbering of this run, in memory only.
#[derive(Default)]
pub(super) struct Run {
    /// Numbers are given in this run (D3, D4)
    pub enabled: bool,
    /// The `reserved` installed at open: no number above it (D2)
    pub reserved: u64,
    /// Numbers start above it: the `reserved` the mark held at open (D3)
    pub floor: u64,
    pub projection: Option<Projection>,
    pub admitted: BTreeMap<u64, Admitted>,
    pub next_wait: u64,
    /// What `read_store` found of the numbers, until `open` decides (D3)
    pub read: Option<Found>,
    /// The length of the last image serialised with the numbers: what
    /// `Perf` reports as `lastBytes`, a skipped write included
    pub image_len: Option<usize>,
    /// Every number given, with its row, state and source (I2), for tests
    #[cfg(test)]
    pub journal: Vec<(String, String, Source, u64)>,
}

#[cfg(test)]
thread_local! {
    /// I9: this thread holds the store guard in `update`
    static HELD: Cell<bool> = const { Cell::new(false) };
}

/// I9: whether this thread holds the store guard in `update`.
#[cfg(test)]
pub(super) fn held() -> bool {
    HELD.with(Cell::get)
}

/// I9: the store guard of `update` is held while this lives.
#[cfg(test)]
pub(super) struct Held;

#[cfg(test)]
impl Held {
    pub(super) fn new() -> Self {
        HELD.with(|c| c.set(true));
        Held
    }
}

#[cfg(test)]
impl Drop for Held {
    fn drop(&mut self) {
        HELD.with(|c| c.set(false));
    }
}

/// I9: no file-system call of this change under the store guard.
fn no_guard() {
    #[cfg(test)]
    assert!(!held(), "a file-system call under the store guard");
}

impl Store {
    /// Each session as the update finds it; nothing when no numbers are given.
    pub(super) fn before(&mut self) -> BTreeMap<String, Before> {
        if !self.run.enabled {
            return BTreeMap::new();
        }
        self.sessions
            .iter_mut()
            .map(|(id, t)| {
                t.tags = Tags::default();
                (id.clone(), Before { evidence: evidence(t), born: t.numbers.as_ref().map(|n| n.born) })
            })
            .collect()
    }

    /// The numbering pass (§2), after `trim` and before `write`, under the
    /// update's guard. It decides nothing main decides.
    pub(super) fn number(&mut self, before: &BTreeMap<String, Before>) {
        if !self.run.enabled {
            self.sessions.values_mut().for_each(|t| t.tags = Tags::default());
            return;
        }
        // Lifetimes that went: what they published stays with the waits admitted on them
        for (id, b) in before {
            let Some(born) = b.born else { continue };
            if self.sessions.get(id).and_then(|t| t.numbers.as_ref()).map(|n| n.born) != Some(born) {
                self.retain_observations(id, born);
            }
        }
        let plans: Vec<(String, Plan)> = self.sessions.iter().filter_map(|(id, t)| plan(t, before.get(id)).map(|p| (id.clone(), p))).collect();
        let wanted = plans.iter().filter(|(_, p)| p.entry).count() as u64;
        let first = self.numbers.as_ref().map_or(0, |n| n.seq).max(self.run.floor);
        // All of one update's entries get a number, or none do (D4)
        if first.checked_add(wanted).is_none_or(|last| last > self.run.reserved || last > MAX_SEQ) {
            self.disable();
            return;
        }
        let mut next = first;
        for (id, p) in plans {
            let Some(t) = self.sessions.get_mut(&id) else { continue };
            let mut n = p.numbers;
            if p.entry {
                next += 1;
                if p.born {
                    n.born = next;
                }
                n.entered = next;
                match latch_of(&t.state, n.source) {
                    Some(Latch::Idle) => n.idle = next,
                    Some(Latch::Waiting) => n.waiting = next,
                    None => {}
                }
                #[cfg(test)]
                self.run.journal.push((id.clone(), t.state.clone(), n.source, next));
            }
            t.numbers = Some(n);
        }
        if let Some(numbers) = self.numbers.as_mut() {
            numbers.seq = numbers.seq.max(next);
        }
        self.sessions.values_mut().for_each(|t| t.tags = Tags::default());
    }

    /// D4: no numbers from here on. The projection is empty, and every
    /// write main makes carries the disabled form.
    pub(super) fn disable(&mut self) {
        self.run.enabled = false;
        self.run.projection = None;
        self.numbers = Some(StoreNumbers::disabled());
        for t in self.sessions.values_mut() {
            t.numbers = None;
            t.tags = Tags::default();
        }
    }

    /// A new epoch (D3): each row renumbered in id order, `carried` (an
    /// exited row `exit`), latches 0, no mark and nothing hidden.
    pub(super) fn new_epoch(&mut self, epoch: String, reserved: u64) {
        self.run = Run { enabled: true, reserved, floor: 0, ..Run::default() };
        let mut seq = 0;
        for t in self.sessions.values_mut() {
            seq += 1;
            t.numbers = Some(Numbers { born: seq, entered: seq, source: neutral(&t.state), via: None, idle: 0, waiting: 0, mark: None, hidden: None });
        }
        self.numbers = Some(StoreNumbers { epoch: Some(epoch), seq });
    }

    /// The numbers part of the store as a projection.
    fn projected(&self) -> Option<Projection> {
        let numbers = self.numbers.clone()?;
        let rows = self.sessions.iter().filter_map(|(id, t)| Some((id.clone(), Published { state: t.state.clone(), numbers: t.numbers.clone()? }))).collect();
        Some(Projection { numbers, rows })
    }

    /// A successful write (D5): its numbers become the projection. Whether
    /// any row's published numbers changed.
    pub(super) fn project(&mut self) -> bool {
        // Projection is allowed under the guard; file-system work is not (I9)
        let new = self.projected();
        let rows = |p: &Option<Projection>| p.as_ref().map(|p| p.rows.clone()).unwrap_or_default();
        let changed = rows(&new) != rows(&self.run.projection);
        self.run.projection = new;
        changed
    }

    /// Whether the numbers equal the projection: with main's part unchanged,
    /// the whole image equals the last successful one (D5).
    pub(super) fn as_projected(&self) -> bool {
        match (&self.run.projection, &self.numbers) {
            (None, None) => true,
            (Some(p), Some(n)) => p.numbers == *n && p.rows.len() == self.sessions.values().filter(|t| t.numbers.is_some()).count() && self.sessions.iter().all(|(id, t)| match &t.numbers {
                None => !p.rows.contains_key(id),
                Some(numbers) => p.rows.get(id).is_some_and(|r| r.numbers == *numbers && r.state == t.state),
            }),
            _ => false,
        }
    }

    fn retain_observations(&mut self, id: &str, born: u64) {
        let Some(projection) = &self.run.projection else { return };
        let published = projection.rows.get(id).filter(|r| r.numbers.born == born);
        let observation = Observation {
            idle: published.map_or(0, |r| r.numbers.idle),
            waiting: published.map_or(0, |r| r.numbers.waiting),
            entered: published.map_or(0, |r| r.numbers.entered),
            exited: published.is_some_and(|r| r.state == ENDED),
        };
        let epoch = projection.numbers.epoch.clone();
        for wait in self.run.admitted.values_mut().filter(|w| w.observation.is_none() && w.pin.id == id && w.pin.born == born && Some(&w.pin.epoch) == epoch.as_ref()) {
            wait.observation = Some(observation.clone());
        }
    }

    /// A row's public `seq` (§2), from the projection only. `shown`: the
    /// state the row shows (main's, or the runner's exit reconciled for
    /// display); `tracked`: the store has a record for it.
    pub(super) fn seq_view(&self, id: &str, shown: &str, tracked: bool) -> Value {
        let unavailable = |why: &str| json!({"available": false, "why": why, "epoch": null, "born": null, "enteredSeq": null, "state": null, "source": null, "via": null, "qualifies": null, "idleSeq": null, "waitingSeq": null});
        if !tracked {
            return unavailable("untracked");
        }
        let live = self.sessions.get(id).and_then(|t| t.numbers.as_ref());
        let (Some(live), true) = (live, self.run.enabled) else { return unavailable("no numbers") };
        let Some((epoch, row)) = self.run.projection.as_ref().and_then(|p| Some((p.numbers.epoch.clone()?, p.rows.get(id).filter(|r| r.numbers.born == live.born)?))) else { return unavailable("unpublished") };
        let available = self.on_disk && row.state == shown;
        let n = &row.numbers;
        json!({
            "available": available, "why": if available { Value::Null } else { json!("last published") },
            "epoch": epoch, "born": n.born, "enteredSeq": n.entered, "state": row.state, "source": n.source.name(),
            "via": n.via.map(|_| "reveal"), "qualifies": latch_of(&row.state, n.source).is_some(), "idleSeq": n.idle, "waitingSeq": n.waiting,
        })
    }

    /// I3: every row against the rules of §2 and §3, after every update in test builds.
    #[cfg(test)]
    pub(super) fn check_numbers(&self) {
        if !self.run.enabled {
            assert!(self.sessions.values().all(|t| t.numbers.is_none()), "numbers in a run without numbers");
            return;
        }
        let store = self.numbers.as_ref().expect("an enabled run has store numbers");
        assert!(store.epoch.is_some() && store.seq <= self.run.reserved && store.seq <= MAX_SEQ, "store numbers {store:?} past {}", self.run.reserved);
        let rows: Vec<(&String, Row)> = self
            .sessions
            .iter()
            .map(|(id, t)| {
                let n = t.numbers.clone().unwrap_or_else(|| panic!("row {id} has no numbers"));
                (id, Row { numbers: n, state: t.state.clone(), own_mark: own_mark(&t.attention), guess: t.attention.as_ref().is_some_and(|a| a.guess), child_was: t.child_was.as_ref().is_some_and(|w| !w.is_empty()) })
            })
            .collect();
        for (id, row) in &rows {
            if let Some(problem) = row.problem(store.seq) {
                panic!("row {id}: {problem}: {row:?}");
            }
        }
        if let Some(clash) = witnesses_clash(rows.iter().map(|(id, r)| (id.as_str(), &r.numbers))) {
            panic!("a number claimed by two rows: {clash}");
        }
    }
}

/// What the pass does to one row.
struct Plan {
    numbers: Numbers,
    /// It takes a number
    entry: bool,
    /// A new lifetime: its entry is its birth
    born: bool,
}

/// The resolution of §2 for one session.
fn plan(t: &Tracked, before: Option<&Before>) -> Option<Plan> {
    let tags = &t.tags;
    let current = t.numbers.as_ref().filter(|n| before.and_then(|b| b.born) == Some(n.born));
    let (Some(b), Some(n)) = (before, current) else {
        // A new lifetime: its creation entry, which never qualifies
        let source = if valid_pair(&t.state, Source::Created) { Source::Created } else { neutral(&t.state) };
        let mark = tags.mark.filter(|m| mark_fits(*m, &t.attention));
        return Some(Plan { numbers: Numbers { born: 0, entered: 0, source, via: None, idle: 0, waiting: 0, mark, hidden: None }, entry: true, born: true });
    };
    let after = evidence(t);
    // Evidence that is byte for byte the same keeps everything as it was
    if after == b.evidence {
        return None;
    }
    let mut n = n.clone();
    let state = t.state.as_str();
    let attention_changed = after.attention != b.evidence.attention;
    let mark_replaced = attention_changed && own_mark(&t.attention) && tags.mark.is_some();
    if !own_mark(&t.attention) {
        n.mark = None;
    } else if attention_changed {
        n.mark = tags.mark.filter(|m| mark_fits(*m, &t.attention));
    }
    if let Some(hid) = &tags.hid {
        n.hidden = tags.state.as_ref().filter(|(s, src)| s == hid && hidden_pair(s, *src)).map(|(s, src)| Hidden { state: s.clone(), source: *src });
    }
    let (mut source, mut via) = if state == "waiting" {
        if t.child_asks.iter().any(|a| !b.evidence.child_asks.contains(a)) {
            (Source::Child, None)
        } else if mark_replaced {
            (tags.mark.unwrap_or(Source::Carried), None)
        } else if !b.evidence.child_asks.is_empty() && t.child_asks.is_empty() {
            (n.mark.unwrap_or(Source::Carried), None)
        } else if b.evidence.state == "waiting" {
            (n.source, n.via)
        } else {
            (Source::Carried, None)
        }
    } else if tags.restored.as_deref() == Some(state) {
        match &n.hidden {
            Some(h) if h.state == state => (h.source, Some(Via::Reveal)),
            _ => (Source::Restored, None),
        }
    } else if let Some((_, src)) = tags.state.as_ref().filter(|(s, _)| s == state) {
        (*src, None)
    } else if state != b.evidence.state {
        // A changed state that no writer decided: it never qualifies, so it
        // can only under-report (review 18645, 4)
        (neutral(state), None)
    } else {
        (n.source, n.via)
    };
    if tags.consumed {
        n.hidden = None;
    }
    if !valid_pair(state, source) || (via.is_some() && !hidden_pair(state, source)) {
        (source, via) = (neutral(state), None);
    }
    let before_qualifies = latch_of(&b.evidence.state, n.source).is_some();
    let entry = state != b.evidence.state || latch_of(state, source).is_some() != before_qualifies;
    if entry {
        n.source = source;
        n.via = via;
    }
    Some(Plan { numbers: n, entry, born: false })
}

/// A mark's source fits main's mark: `guess` with a guessed prompt, `dialog`
/// and `harness` without.
fn mark_fits(source: Source, attention: &Option<Attention>) -> bool {
    let guess = attention.as_ref().is_some_and(|a| a.guess);
    own_mark(attention) && matches!(source, Source::Dialog | Source::Guess | Source::Harness) && guess == (source == Source::Guess)
}

/// One row as the checks of §3 see it.
#[derive(Debug)]
struct Row {
    numbers: Numbers,
    state: String,
    own_mark: bool,
    guess: bool,
    child_was: bool,
}

impl Row {
    fn problem(&self, seq: u64) -> Option<&'static str> {
        let n = &self.numbers;
        if n.born < 1 || n.born > n.entered || n.entered > seq {
            return Some("born and entered out of order");
        }
        for latch in [n.idle, n.waiting] {
            if latch != 0 && (latch <= n.born || latch > n.entered) {
                return Some("a latch outside its lifetime");
            }
        }
        if n.idle != 0 && n.idle == n.waiting {
            return Some("two equal latches");
        }
        let current = latch_of(&self.state, n.source);
        if (n.idle == n.entered) != (current == Some(Latch::Idle)) || (n.waiting == n.entered) != (current == Some(Latch::Waiting)) {
            return Some("a latch that disagrees with the current entry");
        }
        if n.entered == n.born && (n.idle != 0 || n.waiting != 0) {
            return Some("latches at birth");
        }
        if !valid_pair(&self.state, n.source) {
            return Some("an invalid state and source");
        }
        if n.via.is_some() && !hidden_pair(&self.state, n.source) {
            return Some("a reveal that cannot be");
        }
        if n.hidden.as_ref().is_some_and(|h| !hidden_pair(&h.state, h.source) || !self.child_was) {
            return Some("a hidden decision that cannot be");
        }
        if let Some(m) = n.mark {
            if !self.own_mark || !matches!(m, Source::Dialog | Source::Guess | Source::Harness) || self.guess != (m == Source::Guess) {
                return Some("a mark that does not fit");
            }
        }
        None
    }
}

/// The first number two rows claim, if any (§3: allocation witnesses).
fn witnesses_clash<'a>(rows: impl Iterator<Item = (&'a str, &'a Numbers)>) -> Option<String> {
    let mut owner: BTreeMap<u64, &str> = BTreeMap::new();
    for (id, n) in rows {
        let mine: BTreeSet<u64> = [n.born, n.entered, n.idle, n.waiting].into_iter().filter(|w| *w != 0).collect();
        for w in mine {
            if let Some(other) = owner.insert(w, id) {
                return Some(format!("{w} ({other}, {id})"));
            }
        }
    }
    None
}

/// What the state file held of the numbers (§3, `read_store`).
#[derive(Debug, PartialEq)]
pub(super) enum Found {
    /// No `numbers` part: a file of another layout, or one that a store
    /// without numbers wrote (Q5)
    Missing,
    /// The disabled form (D4)
    Disabled,
    Enabled { epoch: String, seq: u64 },
    /// A check failed: on the loss list, and a new epoch
    Bad,
}

/// Takes the numbers out of a state file's object before any session is
/// read, so that a bad numbers leaf never costs its session, and checks
/// them (§3). Rows' numbers come back by id, to be put on the sessions read.
pub(super) fn take(all: &mut serde_json::Map<String, Value>, lost: &mut Vec<String>) -> (Found, BTreeMap<String, Numbers>) {
    let store = all.remove("numbers");
    let mut raw: BTreeMap<String, Value> = BTreeMap::new();
    // What the checks read of each row: its state, its mark, whether it has a `child_was`
    let mut rows: BTreeMap<String, (String, Option<Attention>, bool)> = BTreeMap::new();
    if let Some(Value::Object(sessions)) = all.get_mut("sessions") {
        for (id, s) in sessions.iter_mut() {
            if let Some(fields) = s.as_object_mut() {
                if let Some(n) = fields.remove("numbers") {
                    raw.insert(id.clone(), n);
                }
                let state = s["state"].as_str().unwrap_or("").to_string();
                let attention = Attention::deserialize(&s["attention"]).ok();
                rows.insert(id.clone(), (state, attention, s["childWas"].as_str().is_some_and(|w| !w.is_empty())));
            }
        }
    }
    let mut fail = |what: String| {
        lost.push(format!("numbers: {what}"));
        (Found::Bad, BTreeMap::new())
    };
    let parsed = match store {
        None | Some(Value::Null) if raw.is_empty() => return (Found::Missing, BTreeMap::new()),
        None | Some(Value::Null) => return fail("sessions numbered in a file without numbers".into()),
        Some(v) => StoreNumbers::deserialize(&v),
    };
    let Ok(store) = parsed else { return fail("all of it".into()) };
    let Some(epoch) = store.epoch else {
        return if store.seq == 0 && raw.is_empty() { (Found::Disabled, BTreeMap::new()) } else { fail("all of it".into()) };
    };
    if !is_epoch(&epoch) || store.seq > MAX_SEQ {
        return fail("all of it".into());
    }
    let mut numbered = BTreeMap::new();
    for (id, (state, attention, child_was)) in &rows {
        let file_id = super::file_id(id);
        let Some(n) = raw.remove(id) else { return fail(file_id) };
        let Ok(n) = Numbers::deserialize(&n) else { return fail(file_id) };
        let checked = Row { numbers: n.clone(), state: state.clone(), own_mark: own_mark(attention), guess: attention.as_ref().is_some_and(|a| a.guess), child_was: *child_was };
        if checked.problem(store.seq).is_some() {
            return fail(file_id);
        }
        numbered.insert(id.clone(), n);
    }
    if !raw.is_empty() {
        return fail("numbers of no session".into());
    }
    if witnesses_clash(numbered.iter().map(|(id, n)| (id.as_str(), n))).is_some() {
        return fail("a number claimed by two sessions".into());
    }
    (Found::Enabled { epoch, seq: store.seq }, numbered)
}

fn is_epoch(epoch: &str) -> bool {
    epoch.len() == 16 && epoch.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The mark as the file holds it (D2): exactly these two fields.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Mark {
    epoch: String,
    reserved: u64,
}

/// What `open` found of the mark.
#[derive(Debug, PartialEq)]
enum MarkFound {
    Missing,
    Parsed(String, u64),
    /// Unparsable, and kept aside
    KeptAside,
    /// Cannot be opened, or unparsable and cannot be kept aside: no numbers this run
    Unusable,
}

fn read_mark(dir: &Path) -> MarkFound {
    no_guard();
    let file = dir.join(MARK_FILE);
    match std::fs::read(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => MarkFound::Missing,
        Err(_) => MarkFound::Unusable,
        Ok(bytes) => match serde_json::from_slice::<Mark>(&bytes) {
            Ok(m) if is_epoch(&m.epoch) && (1..=MAX_SEQ).contains(&m.reserved) => MarkFound::Parsed(m.epoch, m.reserved),
            _ => {
                let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
                let aside = (1..100).map(|n| dir.join(if n == 1 { format!("harness-numbers.unread-{stamp}.json") } else { format!("harness-numbers.unread-{stamp}-{n}.json") })).find(|p| !p.exists());
                match aside.map(|aside| std::fs::rename(&file, aside)) {
                    Some(Ok(())) => MarkFound::KeptAside,
                    _ => MarkFound::Unusable,
                }
            }
        },
    }
}

/// Writes the mark: a private temporary file, renamed into place.
fn install_mark(dir: &Path, epoch: &str, reserved: u64) -> bool {
    use std::io::Write;
    no_guard();
    let tmp = dir.join(format!("{MARK_FILE}.tmp"));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let Ok(bytes) = serde_json::to_vec(&Mark { epoch: epoch.into(), reserved }) else { return false };
    #[cfg(test)]
    if MARK_FAILS.with(Cell::get) {
        return false;
    }
    opts.open(&tmp).and_then(|mut f| f.write_all(&bytes)).and_then(|()| std::fs::rename(&tmp, dir.join(MARK_FILE))).is_ok()
}

#[cfg(test)]
thread_local! {
    /// A mark install that fails, for the tests of D3 and D4
    pub(super) static MARK_FAILS: Cell<bool> = const { Cell::new(false) };
    /// A randomness draw that fails
    pub(super) static DRAW_FAILS: Cell<bool> = const { Cell::new(false) };
}

/// 64 fresh random bits as an epoch, none if the system gives none.
fn draw() -> Option<String> {
    no_guard();
    #[cfg(test)]
    if DRAW_FAILS.with(Cell::get) {
        return None;
    }
    let mut bytes = [0u8; 8];
    #[cfg(unix)]
    let ok = {
        use std::io::Read;
        std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_ok()
    };
    #[cfg(windows)]
    let ok = {
        use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
        // SAFETY: `bytes` is an 8-byte writable buffer; the system-preferred RNG needs no handle.
        unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) == 0 }
    };
    #[cfg(not(any(unix, windows)))]
    let ok = false;
    ok.then(|| bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// D3 at open, before the store mutex exists: from the durable pair (the
/// state file as read, `found`, and the mark) to a continued epoch, a new
/// one, or a run without numbers. `clean`: the file is layout 4 to 6 and was
/// read with no loss. The mark is the only file written here.
pub(super) fn open(dir: &Path, store: &mut Store, found: Found, clean: bool, frozen: bool) {
    store.run = Run::default();
    if frozen {
        store.numbers = None;
        store.sessions.values_mut().for_each(|t| t.numbers = None);
        return;
    }
    let mark = read_mark(dir);
    if mark == MarkFound::Unusable {
        store.disable();
        return;
    }
    if let (true, Found::Enabled { epoch, seq }, MarkFound::Parsed(marked, reserved)) = (clean, &found, &mark) {
        let fits = marked == epoch && *reserved % BLOCK == 0 && *reserved >= *seq && reserved.checked_add(BLOCK).is_some_and(|r| r <= MAX_SEQ);
        if fits {
            if !install_mark(dir, epoch, reserved + BLOCK) {
                store.disable();
                return;
            }
            store.numbers = Some(StoreNumbers { epoch: Some(epoch.clone()), seq: *seq });
            store.run = Run { enabled: true, reserved: reserved + BLOCK, floor: *reserved, ..Run::default() };
            // Once the mark is installed, the file's image is the projection
            store.run.projection = store.projected();
            store.on_disk = true;
            return;
        }
    }
    let theirs: Vec<&str> = [if let Found::Enabled { epoch, .. } = &found { Some(epoch.as_str()) } else { None }, if let MarkFound::Parsed(e, _) = &mark { Some(e.as_str()) } else { None }].into_iter().flatten().collect();
    let epoch = (0..8).find_map(|_| draw().filter(|e| !theirs.contains(&e.as_str())));
    match epoch {
        Some(epoch) if install_mark(dir, &epoch, BLOCK) => store.new_epoch(epoch, BLOCK),
        _ => store.disable(),
    }
}

/// D1: the owner lock, taken before the socket is looked at or the store is
/// opened, and held for the life of the process. A contender retries for
/// 2 s and then refuses: there is no takeover.
pub(super) fn own(dir: &Path) -> Result<std::fs::File, String> {
    no_guard();
    let path: PathBuf = dir.join(OWNER_LOCK);
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(&path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(std::fs::TryLockError::WouldBlock) => return Err("Another harness service owns this state folder".into()),
            Err(std::fs::TryLockError::Error(e)) => return Err(format!("Cannot lock {}: {e}", path.display())),
        }
    }
}

// --- §4: the consumer's rules, for MCR-294. No tool calls them in this round.

/// The state a wait waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Until {
    Idle,
    Waiting,
    Exited,
}

fn until_of(v: &Value) -> Option<Until> {
    match v.as_str()? {
        "idle" => Some(Until::Idle),
        "waiting" => Some(Until::Waiting),
        "exited" => Some(Until::Exited),
        _ => None,
    }
}

/// (id, `born`, epoch, number n), as a result gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Pin {
    pub id: String,
    pub born: u64,
    pub epoch: String,
    pub n: u64,
}

impl Pin {
    fn value(&self) -> Value {
        json!({"id": self.id, "born": self.born, "epoch": self.epoch, "n": self.n})
    }
}

fn pin_of(v: &Value) -> Option<Pin> {
    let fields = v.as_object()?;
    if fields.len() != 4 {
        return None;
    }
    let pin = Pin { id: v["id"].as_str()?.to_string(), born: v["born"].as_u64()?, epoch: v["epoch"].as_str()?.to_string(), n: v["n"].as_u64()? };
    (good_id(&pin.id) && is_epoch(&pin.epoch) && pin.born >= 1 && pin.n <= MAX_SEQ).then_some(pin)
}

fn good_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

fn envelope(outcome: &str, why: &str, seq: Value, pin: Value) -> Value {
    json!({"outcome": outcome, "why": why, "seq": seq, "pin": pin})
}

fn bare(outcome: &str, why: &str) -> Value {
    envelope(outcome, why, Value::Null, Value::Null)
}

/// What the evaluation knows of the target besides the store: whether the
/// runner lists it, and whether the runner says it exited.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Listed {
    pub listed: bool,
    pub exited: bool,
}

/// A request's parts once it passed step 1.
pub(super) struct Request {
    id: String,
    until: Until,
    pin: Option<Pin>,
}

/// Step 1 and the fresh call's first row: malformed id or `until`, a malformed pin or one of another id.
pub(super) fn request(args: &Value) -> Result<Request, Value> {
    let id = args["session"].as_str().filter(|id| good_id(id)).map(str::to_owned);
    let until = until_of(&args["until"]);
    let (Some(id), Some(until)) = (id, until) else { return Err(bare("bad_request", "the session id or until is malformed")) };
    let pin = match &args["pin"] {
        Value::Null => None,
        v => Some(pin_of(v).filter(|p| p.id == id).ok_or_else(|| bare("bad_pin", "the pin is malformed or names another session"))?),
    };
    Ok(Request { id, until, pin })
}

impl Store {
    /// The row a wait sees: the state it shows, its public `seq`, whether it is tracked.
    fn target(&self, id: &str, listed: Listed) -> Option<(String, Value, bool)> {
        let tracked = self.sessions.get(id);
        if tracked.is_none() && !listed.listed {
            return None;
        }
        let shown = match tracked {
            Some(_) if listed.exited => ENDED.to_string(),
            Some(t) => t.state.clone(),
            None => "unknown".into(),
        };
        let view = self.seq_view(id, &shown, tracked.is_some());
        Some((shown, view, tracked.is_some()))
    }

    /// A fresh call (§4): a result, or the pin it is admitted with.
    pub(super) fn seq_fresh(&self, req: &Request, authorized: bool, listed: Listed) -> Result<Pin, Value> {
        if !authorized {
            return Err(bare("unauthorized", "the caller may not watch that session"));
        }
        let Some((shown, view, tracked)) = self.target(&req.id, listed) else { return Err(bare("unknown_target", "no session has that id")) };
        if !tracked {
            return Err(bare("untracked", "the harness does not track that session"));
        }
        if shown == ENDED {
            let available = view["available"] == true;
            return Err(envelope("ended", "the session has exited", if available { view.clone() } else { Value::Null }, if available { pin_from(&req.id, &view).map_or(Value::Null, |p| p.value()) } else { Value::Null }));
        }
        if view["available"] != true {
            let why = view["why"].as_str().unwrap_or("").to_string();
            return Err(envelope("unavailable", &why, view, Value::Null));
        }
        pin_from(&req.id, &view).ok_or_else(|| bare("unavailable", "unpublished"))
    }

    /// A continuation, or an admitted wait, at the call and after each
    /// publication (§4, steps 2 to 10): a result, or none to keep waiting.
    pub(super) fn seq_check(&self, req: &Request, pin: &Pin, authorized: bool, listed: Listed, admitted: Option<&Admitted>) -> Option<Value> {
        let target = self.target(&req.id, listed);
        // 2. Only a target that still exists can be revoked
        if target.is_some() && !authorized {
            return Some(bare("unauthorized", "the caller may not watch that session"));
        }
        // 3. The retained observation of a removed lifetime
        if let Some(o) = admitted.and_then(|a| a.observation.as_ref()) {
            let entered = match req.until {
                Until::Idle => o.idle > pin.n,
                Until::Waiting => o.waiting > pin.n,
                Until::Exited => o.exited && o.entered > pin.n,
            };
            return Some(if entered {
                bare("satisfied", "entered")
            } else if o.exited {
                bare("exited", "the session exited")
            } else {
                bare("target_gone", "the session was removed")
            });
        }
        // 4. Never compare stale fields
        let epoch = match &target {
            Some((_, view, _)) if view["available"] != true => return None,
            Some((_, view, _)) => view["epoch"].as_str().map(str::to_owned),
            None if !self.run.enabled || !self.on_disk => return None,
            None => self.run.projection.as_ref().and_then(|p| p.numbers.epoch.clone()),
        };
        let view = target.as_ref().map(|(_, v, _)| v.clone());
        let current = view.as_ref().and_then(|v| pin_from(&req.id, v)).map_or(Value::Null, |p| p.value());
        // 5. Another epoch, before any number is compared
        if epoch.as_deref() != Some(pin.epoch.as_str()) {
            return Some(match view {
                Some(view) => envelope("discontinuity", "the numbers began again", view, current),
                None => bare("discontinuity", "the numbers began again"),
            });
        }
        // 6. Forgotten, pruned or recreated
        let Some(view) = view.filter(|v| v["born"].as_u64() == Some(pin.born)) else { return Some(bare("target_gone", "the session was removed")) };
        let with = |outcome: &str, why: &str| envelope(outcome, why, view.clone(), current.clone());
        let (entered, state) = (view["enteredSeq"].as_u64().unwrap_or(0), view["state"].as_str().unwrap_or(""));
        // 7.
        if pin.n < pin.born || pin.n > entered {
            return Some(bare("bad_pin", "the pin is outside that session's numbers"));
        }
        let latch = |key: &str| view[key].as_u64().unwrap_or(0);
        let (entered_since, current_now) = match req.until {
            Until::Idle => (latch("idleSeq") > pin.n, latch("idleSeq") == entered),
            Until::Waiting => (latch("waitingSeq") > pin.n, latch("waitingSeq") == entered),
            Until::Exited => (state == ENDED && entered > pin.n, state == ENDED),
        };
        if entered_since {
            return Some(with("satisfied", "entered"));
        }
        if current_now {
            return Some(with("satisfied", "current"));
        }
        if state == ENDED {
            return Some(with("exited", "the session exited"));
        }
        None
    }

    /// Step 11: one final check at the deadline.
    pub(super) fn seq_deadline(&self, req: &Request, pin: &Pin, authorized: bool, listed: Listed, admitted: Option<&Admitted>) -> Value {
        if let Some(found) = self.seq_check(req, pin, authorized, listed, admitted) {
            return found;
        }
        match self.target(&req.id, listed) {
            Some((_, view, _)) if view["available"] != true => {
                let why = view["why"].as_str().unwrap_or("").to_string();
                envelope("unavailable", &why, view, Value::Null)
            }
            Some((_, view, _)) => {
                let current = pin_from(&req.id, &view).map_or(Value::Null, |p| p.value());
                envelope("timeout", "nothing qualifying before the deadline", view, current)
            }
            None => bare("timeout", "nothing qualifying before the deadline"),
        }
    }

    /// Registers an admitted wait; its key ends it with `release`.
    pub(super) fn admit(&mut self, pin: Pin) -> u64 {
        self.run.next_wait += 1;
        let key = self.run.next_wait;
        self.run.admitted.insert(key, Admitted { pin, observation: None });
        key
    }

    pub(super) fn admitted(&self, key: u64) -> Option<&Admitted> {
        self.run.admitted.get(&key)
    }

    pub(super) fn release(&mut self, key: u64) {
        self.run.admitted.remove(&key);
    }
}

/// The pin a published row gives: (id, born, epoch, enteredSeq).
fn pin_from(id: &str, view: &Value) -> Option<Pin> {
    Some(Pin { id: id.into(), born: view["born"].as_u64()?, epoch: view["epoch"].as_str()?.to_string(), n: view["enteredSeq"].as_u64()? })
}

impl super::Harness {
    /// The consumer's wait (§4) on the store: MCR-294 gives it a tool, its
    /// scope (`authorized`) and the runner's list (`listed`). No `update`
    /// runs under the held guard; the checks only read.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn seq_wait(&self, args: &Value, authorized: &dyn Fn(&Store, &str) -> bool, listed: &dyn Fn(&str) -> Listed, timeout: std::time::Duration) -> Value {
        let req = match request(args) {
            Ok(req) => req,
            Err(refused) => return refused,
        };
        let seen = listed(&req.id);
        let key = {
            let mut store = super::lock(&self.store);
            let allowed = authorized(&store, &req.id);
            let pin = match &req.pin {
                None => match store.seq_fresh(&req, allowed, seen) {
                    Ok(pin) => pin,
                    Err(result) => return result,
                },
                Some(pin) => pin.clone(),
            };
            if let Some(found) = store.seq_check(&req, &pin, allowed, seen, None) {
                return found;
            }
            (store.admit(pin.clone()), pin)
        };
        let (key, pin) = key;
        let found = self.wait_for(timeout, |store| {
            let allowed = authorized(store, &req.id);
            store.seq_check(&req, &pin, allowed, listed(&req.id), store.admitted(key))
        });
        let mut store = super::lock(&self.store);
        let result = found.unwrap_or_else(|| {
            let allowed = authorized(&store, &req.id);
            store.seq_deadline(&req, &pin, allowed, listed(&req.id), store.admitted(key))
        });
        store.release(key);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::super::{apply_hook, apply_look, keep_aside, lock, now_ms, read_store, saved, Harness, Seen, Store, Tracked, Attention, ENDED, STATE_FILE, STORE_SCHEMA};
    use super::*;
    use std::time::Duration;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("mcr-seq-{}", crate::runner::random_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn row(profile: &str, state: &str) -> Tracked {
        Tracked { profile: profile.into(), state: state.into(), hooked: true, precise: true, ..Tracked::default() }
    }

    /// A hook, a little after the last one: a hook that only stamps a time
    /// (a repeated `Stop`) then always writes, so a trace does not depend on
    /// whether two hooks fell in the same millisecond.
    fn hook(h: &Harness, id: &str, event: &str, payload: Value) {
        std::thread::sleep(Duration::from_millis(2));
        h.update(|s| {
            apply_hook(s, id, event, &payload);
        });
    }

    fn sub_asks(h: &Harness, id: &str, agent: &str) {
        hook(h, id, "Notification", json!({"agent_id": agent, "notification_type": "permission_prompt", "message": "a child asks"}));
    }

    fn sub_ends(h: &Harness, id: &str, agent: &str) {
        hook(h, id, "PostToolUse", json!({"agent_id": agent, "tool_name": "Bash"}));
    }

    fn dialog(h: &Harness, id: &str) {
        hook(h, id, "Notification", json!({"notification_type": "permission_prompt", "message": "Claude needs your permission to use Bash"}));
    }

    fn nums(h: &Harness, id: &str) -> Numbers {
        lock(&h.store).sessions[id].numbers.clone().unwrap()
    }

    fn epoch(h: &Harness) -> String {
        lock(&h.store).numbers.as_ref().unwrap().epoch.clone().unwrap()
    }

    /// The numbers given since the journal last had `from` entries, as (id, state, source, number).
    fn given(h: &Harness, from: &mut usize) -> Vec<(String, String, &'static str, u64)> {
        let s = lock(&h.store);
        let out = s.run.journal[*from..].iter().map(|(id, state, src, n)| (id.clone(), state.clone(), src.name(), *n)).collect();
        *from = s.run.journal.len();
        out
    }

    fn e(id: &str, state: &str, src: &'static str, n: u64) -> (String, String, &'static str, u64) {
        (id.into(), state.into(), src, n)
    }

    /// A state file as an earlier build (layout 0) wrote it, with these sessions.
    fn legacy(rows: Vec<(&str, Tracked)>) -> PathBuf {
        let d = dir();
        let mut store = Store::default();
        for (id, t) in rows {
            store.sessions.insert(id.into(), t);
        }
        std::fs::write(d.join(STATE_FILE), serde_json::to_vec(&store).unwrap()).unwrap();
        d
    }

    fn file(d: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(d.join(STATE_FILE)).unwrap()).unwrap()
    }

    fn mark(d: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(d.join(MARK_FILE)).unwrap()).unwrap()
    }

    fn kept(d: &Path, prefix: &str) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(prefix))).collect();
        found.sort();
        found
    }

    fn block(d: &Path) {
        let _ = std::fs::remove_file(d.join("harness-state.json.tmp"));
        std::fs::create_dir_all(d.join("harness-state.json.tmp").join("in")).unwrap();
    }

    fn unblock(d: &Path) {
        std::fs::remove_dir_all(d.join("harness-state.json.tmp")).unwrap();
    }

    fn writes(h: &Harness) -> u64 {
        h.control(&json!({"op": "stats"})).unwrap()["stats"]["store"]["writes"].as_u64().unwrap()
    }

    fn view(h: &Harness, id: &str) -> Value {
        let s = lock(&h.store);
        let shown = s.sessions[id].state.clone();
        s.seq_view(id, &shown, true)
    }

    /// The runner lists only the untracked session `free`.
    fn listed(id: &str) -> Listed {
        Listed { listed: id == "free", exited: false }
    }

    fn anyone(_: &Store, _: &str) -> bool {
        true
    }

    fn wait(h: &Harness, args: Value, ms: u64) -> Value {
        h.seq_wait(&args, &anyone, &listed, Duration::from_millis(ms))
    }

    /// I2: one number per entry and none otherwise, against a table of the
    /// expected entries per step: changes, upgrades, downgrades, repeated
    /// same-state evidence, a writer suppressed within its update and a
    /// metadata-only write. Numbers rise and the file carries them.
    #[test]
    fn each_entry_takes_one_number_and_nothing_else_does() {
        let d = dir();
        let h = Harness::open(&d);
        let mut at = 0;
        h.update(|s| {
            s.sessions.insert("a".into(), row("claude", "starting"));
        });
        assert_eq!(given(&h, &mut at), [e("a", "starting", "created", 1)]);
        hook(&h, "a", "SessionStart", json!({"source": "startup"}));
        assert_eq!(given(&h, &mut at), [e("a", "idle", "start", 2)]);
        hook(&h, "a", "UserPromptSubmit", json!({"prompt": "go"}));
        assert_eq!(given(&h, &mut at), [e("a", "working", "agent", 3)]);
        hook(&h, "a", "Stop", json!({"last_assistant_message": "done"}));
        assert_eq!(given(&h, &mut at), [e("a", "idle", "turn_end", 4)]);
        // N2: a repeated end on a qualifying idle, and a metadata-only write
        hook(&h, "a", "Stop", json!({}));
        h.update(|s| s.sessions.get_mut("a").unwrap().status = "reading".into());
        assert_eq!(given(&h, &mut at), []);
        // A harness writer, then the requeue's idle: a downgrade, then the end's upgrade
        h.update(|s| s.set_state_as("a", "working", Source::Harness));
        h.update(|s| s.requeue("a"));
        hook(&h, "a", "Stop", json!({}));
        assert_eq!(given(&h, &mut at), [e("a", "working", "harness", 5), e("a", "idle", "harness", 6), e("a", "idle", "turn_end", 7)]);
        // Two writers in one update: only the last one decides; the first takes no number
        h.update(|s| {
            s.set_state_as("a", "working", Source::Harness);
            s.set_state_as("a", "working", Source::Agent);
        });
        assert_eq!(given(&h, &mut at), [e("a", "working", "agent", 8)]);
        // Two writers that end where the row began: no evidence changed, no entry
        h.update(|s| {
            s.set_state_as("a", "idle", Source::Harness);
            s.set_state_as("a", "working", Source::Agent);
        });
        assert_eq!(given(&h, &mut at), []);
        let n = nums(&h, "a");
        assert_eq!((n.born, n.entered, n.idle, n.waiting, n.source), (1, 8, 7, 0, Source::Agent));
        // On disk, and read back whole
        let image = file(&d);
        assert_eq!(image["numbers"]["seq"], 8);
        assert_eq!(image["sessions"]["a"]["numbers"]["idle"], 7);
        assert_eq!(image["schema"], STORE_SCHEMA);
        let again = Harness::open(&d);
        assert!(lock(&again.store).notice.is_none());
        assert_eq!((epoch(&again), nums(&again, "a")), (epoch(&h), n));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I2, 18330-2: on a carried `waiting` row a foreground dialog that
    /// replaces the mark upgrades in that update; a repeated child dialog
    /// that leaves the mark makes no entry. After an epoch change, a hidden
    /// foreground Stop under an inherited child set makes no upgrade, and a
    /// second subagent's newly admitted ask does.
    #[test]
    fn carried_rows_upgrade_only_on_a_new_decision() {
        let asking = Attention { kind: "permission".into(), text: "old".into(), since: 1, ..Attention::default() };
        let mut waiting = row("claude", "waiting");
        waiting.attention = Some(asking);
        waiting.child_asks.insert("sub-1".into());
        let mut inherited = row("claude", "waiting");
        inherited.attention = Some(Attention { kind: "permission".into(), text: "child".into(), since: 1, child: true, ..Attention::default() });
        inherited.child_asks.insert("sub-1".into());
        inherited.child_was = Some("working".into());
        let d = legacy(vec![("c", inherited), ("w", waiting)]);
        let h = Harness::open(&d);
        let mut at = 0;
        assert_eq!(given(&h, &mut at), [], "an epoch change renumbers without the journal");
        assert_eq!((nums(&h, "c").source, nums(&h, "c").born, nums(&h, "w").source, nums(&h, "w").born), (Source::Carried, 1, Source::Carried, 2));
        dialog(&h, "w");
        assert_eq!(given(&h, &mut at), [e("w", "waiting", "dialog", 3)]);
        assert_eq!((nums(&h, "w").waiting, nums(&h, "w").mark), (3, Some(Source::Dialog)));
        sub_asks(&h, "w", "sub-1");
        assert_eq!(given(&h, &mut at), [], "a repeated child dialog");
        // The foreground's Stop under the inherited child set: hidden, no upgrade
        hook(&h, "c", "Stop", json!({}));
        assert_eq!(given(&h, &mut at), []);
        let state = lock(&h.store).sessions["c"].state.clone();
        assert_eq!((state, nums(&h, "c").hidden), ("waiting".to_string(), Some(Hidden { state: "idle".into(), source: Source::TurnEnd })));
        sub_asks(&h, "c", "sub-2");
        assert_eq!(given(&h, &mut at), [e("c", "waiting", "child", 4)]);
        sub_ends(&h, "c", "sub-1");
        assert_eq!(given(&h, &mut at), []);
        sub_ends(&h, "c", "sub-2");
        assert_eq!(given(&h, &mut at), [e("c", "idle", "turn_end", 5)]);
        let n = nums(&h, "c");
        assert_eq!((n.via, n.idle, n.waiting, n.hidden), (Some(Via::Reveal), 5, 4, None));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I2, 18579-2: the inherited ask on a healthy `child` row, and guess →
    /// child → guess with the latch kept at the child entry; a fresh wait
    /// after the downgrade is not `current`, a pin at the guess is `entered`.
    #[test]
    fn an_inherited_ask_decides_nothing_and_a_downgrade_keeps_the_latch() {
        let d = dir();
        let h = Harness::open(&d);
        let mut at = 0;
        h.update(|s| {
            s.sessions.insert("g".into(), row("claude", "starting"));
            s.sessions.insert("k".into(), row("claude", "starting"));
        });
        hook(&h, "k", "SessionStart", json!({"source": "startup"}));
        hook(&h, "k", "UserPromptSubmit", json!({}));
        sub_asks(&h, "k", "sub-1");
        assert_eq!(given(&h, &mut at)[2..], [e("k", "idle", "start", 3), e("k", "working", "agent", 4), e("k", "waiting", "child", 5)]);
        hook(&h, "k", "Stop", json!({}));
        assert_eq!(given(&h, &mut at), []);
        assert_eq!(nums(&h, "k").hidden, Some(Hidden { state: "idle".into(), source: Source::TurnEnd }));
        sub_ends(&h, "k", "sub-1");
        assert_eq!(given(&h, &mut at), [e("k", "idle", "turn_end", 6)]);
        assert_eq!((nums(&h, "k").via, nums(&h, "k").idle), (Some(Via::Reveal), 6));
        // guess → child → guess
        hook(&h, "g", "SessionStart", json!({"source": "startup"}));
        h.update(|s| {
            apply_look(s, "g", Seen::Asking("Allow?".into()), now_ms());
        });
        sub_asks(&h, "g", "sub-1");
        sub_ends(&h, "g", "sub-1");
        assert_eq!(given(&h, &mut at), [e("g", "idle", "start", 7), e("g", "waiting", "guess", 8), e("g", "waiting", "child", 9), e("g", "waiting", "guess", 10)]);
        assert_eq!((nums(&h, "g").waiting, nums(&h, "g").mark), (9, Some(Source::Guess)));
        let fresh = wait(&h, json!({"session": "g", "until": "waiting"}), 200);
        assert_eq!(fresh["outcome"], "timeout", "{fresh}");
        let pinned = wait(&h, json!({"session": "g", "until": "waiting", "pin": {"id": "g", "born": 1, "epoch": epoch(&h), "n": 8}}), 200);
        assert_eq!((pinned["outcome"].clone(), pinned["why"].clone()), (json!("satisfied"), json!("entered")));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I3 and I4: one `trim` that restores two sessions numbers both in id
    /// order; a write to an ended row does nothing; a legacy row with an
    /// empty state takes a later writer; a screen return and a child-only
    /// restore never qualify; a Qwen Code prompt that replaces `child_was`
    /// under its children is revealed as its own. The checks of §2 and §3
    /// run after every update (`check_numbers`).
    #[test]
    fn restores_qualify_only_as_what_they_reveal() {
        let mut blank = Tracked { name: "old".into(), ..Tracked::default() };
        blank.state = String::new();
        let d = legacy(vec![("blank", blank)]);
        let h = Harness::open(&d);
        let mut at = 0;
        assert_eq!(nums(&h, "blank").source, Source::Carried);
        hook(&h, "blank", "UserPromptSubmit", json!({}));
        assert_eq!(given(&h, &mut at), [e("blank", "working", "agent", 2)]);
        h.update(|s| {
            for id in ["p", "q", "r"] {
                s.sessions.insert(id.into(), row(if id == "q" { "qwen" } else { "claude" }, "starting"));
            }
        });
        for id in ["p", "q", "r"] {
            hook(&h, id, "SessionStart", json!({"source": "startup"}));
        }
        // A screen return
        h.update(|s| {
            apply_look(s, "r", Seen::Asking("Allow?".into()), now_ms());
        });
        h.update(|s| {
            apply_look(s, "r", Seen::Answered { announced: false }, now_ms());
        });
        let _ = given(&h, &mut at);
        let state = lock(&h.store).sessions["r"].state.clone();
        assert_eq!((state, nums(&h, "r").source, nums(&h, "r").idle), ("idle".to_string(), Source::Screen, 8));
        // A child-only restore over p, and a Qwen own prompt under q's child
        sub_asks(&h, "p", "sub-p");
        sub_asks(&h, "q", "sub-q");
        hook(&h, "q", "UserPromptSubmit", json!({}));
        assert_eq!(nums(&h, "q").hidden, Some(Hidden { state: "working".into(), source: Source::Agent }));
        let _ = given(&h, &mut at);
        // Both children end in one update: one trim, two restores
        h.update(|s| {
            apply_hook(s, "p", "PostToolUse", &json!({"agent_id": "sub-p", "tool_name": "Bash"}));
            apply_hook(s, "q", "PostToolUse", &json!({"agent_id": "sub-q", "tool_name": "Bash"}));
        });
        let both = given(&h, &mut at);
        assert_eq!(both, [e("p", "idle", "restored", both[0].3), e("q", "working", "agent", both[0].3 + 1)]);
        assert_eq!((nums(&h, "p").idle, nums(&h, "q").via), (6, Some(Via::Reveal)), "a child-only restore keeps the start's latch");
        // A write to an ended row does nothing
        h.update(|s| {
            s.end("p");
        });
        assert_eq!(given(&h, &mut at)[0].2, "exit");
        hook(&h, "p", "Stop", json!({}));
        h.update(|s| s.set_state_as("p", "idle", Source::Harness));
        assert_eq!(given(&h, &mut at), []);
        // Two more opens of the legacy row's file read back clean
        for _ in 0..2 {
            let again = Harness::open(&d);
            assert!(lock(&again.store).notice.is_none());
            assert_eq!(nums(&again, "blank"), nums(&h, "blank"));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The row of 18579-4: published in epoch E as born 3, entered 7,
    /// `idle`/`turn_end`, idle latch 7 and waiting latch 5.
    fn published_row(h: &Harness) {
        h.update(|s| {
            for id in ["a", "b", "t"] {
                s.sessions.insert(id.into(), row("claude", "starting"));
            }
        });
        hook(h, "t", "SessionStart", json!({"source": "startup"}));
        dialog(h, "t");
        hook(h, "t", "UserPromptSubmit", json!({}));
        // MCR-539: the hook alone cannot end the dialog. The next screen
        // restores working (6) before the turn end publishes idle (7).
        lock(&h.shown).insert("t".into(), super::super::tests::claude_idle_screen());
        h.look("t", "", Some(1));
        hook(h, "t", "Stop", json!({}));
        let n = nums(h, "t");
        assert_eq!((n.born, n.entered, n.idle, n.waiting, n.source), (3, 7, 7, 5, Source::TurnEnd));
    }

    /// I5, 18579-4: one shape for `unavailable`, at a fresh call and at the
    /// deadline of a wait admitted before the outage.
    #[test]
    fn an_outage_gives_the_last_published_values_in_one_shape() {
        let d = dir();
        let h = Harness::open(&d);
        published_row(&h);
        let e = epoch(&h);
        let expected = json!({"outcome": "unavailable", "why": "last published", "seq": {"available": false, "why": "last published", "epoch": e, "born": 3, "enteredSeq": 7, "state": "idle", "source": "turn_end", "via": null, "qualifies": true, "idleSeq": 7, "waitingSeq": 5}, "pin": null});
        // Before the outage: current idle
        let now = wait(&h, json!({"session": "t", "until": "idle"}), 100);
        assert_eq!((now["outcome"].clone(), now["why"].clone(), now["pin"]["n"].clone()), (json!("satisfied"), json!("current"), json!(7)));
        std::thread::scope(|s| {
            let admitted = s.spawn(|| wait(&h, json!({"session": "t", "until": "waiting"}), 1500));
            std::thread::sleep(Duration::from_millis(300));
            block(&d);
            h.update(|s| s.sessions.get_mut("a").unwrap().status = "changed".into());
            assert!(!lock(&h.store).on_disk);
            assert_eq!(wait(&h, json!({"session": "t", "until": "idle"}), 100), expected);
            assert_eq!(admitted.join().unwrap(), expected, "the deadline falls in the outage");
        });
        unblock(&d);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I5: admission and the continuation's steps: a qualifying transient
    /// then a return to S that does not qualify; a future pin; an ended
    /// target; another epoch (an authentic old pin numbered 100 against a
    /// new epoch whose seq is 2); a pin of another id; a denied
    /// continuation; untracked, malformed and absent targets.
    #[test]
    fn a_wait_answers_each_case_in_its_envelope() {
        let d = dir();
        let h = Harness::open(&d);
        published_row(&h);
        let e = epoch(&h);
        let pin = |n: u64| json!({"id": "t", "born": 3, "epoch": e, "n": n});
        // idle (turn_end) at 7, working at 8, idle (harness) at 9: a transient
        hook(&h, "t", "UserPromptSubmit", json!({}));
        h.update(|s| s.requeue("t"));
        h.update(|s| s.sessions.get_mut("t").unwrap().state = "working".into());
        h.update(|s| s.requeue("t"));
        let r = wait(&h, json!({"session": "t", "until": "idle", "pin": pin(8)}), 100);
        assert_eq!((r["outcome"].clone(), r["seq"]["state"].clone(), r["seq"]["qualifies"].clone()), (json!("timeout"), json!("idle"), json!(false)), "{r}");
        let r = wait(&h, json!({"session": "t", "until": "idle", "pin": pin(6)}), 100);
        assert_eq!((r["outcome"].clone(), r["why"].clone()), (json!("satisfied"), json!("entered")));
        assert_eq!(wait(&h, json!({"session": "t", "until": "idle", "pin": pin(99)}), 100)["outcome"], "bad_pin");
        assert_eq!(wait(&h, json!({"session": "t", "until": "idle", "pin": {"id": "a", "born": 1, "epoch": e, "n": 1}}), 100)["outcome"], "bad_pin");
        assert_eq!(wait(&h, json!({"session": "t", "until": "sleeping"}), 100), json!({"outcome": "bad_request", "why": "the session id or until is malformed", "seq": null, "pin": null}));
        assert_eq!(wait(&h, json!({"session": "nobody", "until": "idle"}), 100)["outcome"], "unknown_target");
        let untracked = h.seq_wait(&json!({"session": "free", "until": "idle"}), &anyone, &listed, Duration::from_millis(50));
        assert_eq!((untracked["outcome"].clone(), untracked["seq"].clone(), untracked["pin"].clone()), (json!("untracked"), Value::Null, Value::Null));
        let denied = h.seq_wait(&json!({"session": "t", "until": "idle", "pin": pin(7)}), &|_, _| false, &listed, Duration::from_millis(50));
        assert_eq!(denied, json!({"outcome": "unauthorized", "why": "the caller may not watch that session", "seq": null, "pin": null}));
        // An ended target refuses a fresh call
        h.update(|s| {
            s.end("b");
        });
        assert_eq!(wait(&h, json!({"session": "b", "until": "exited"}), 100)["outcome"], "ended");
        // Another epoch: an authentic old pin numbered 100
        h.update(|s| {
            s.sessions.remove("a");
            s.sessions.remove("b");
            s.sessions.remove("t");
            s.sessions.insert("t".into(), row("claude", "working"));
        });
        drop(h);
        std::fs::write(d.join(MARK_FILE), b"{}").unwrap();
        let h = Harness::open(&d);
        assert_ne!(epoch(&h), e);
        h.update(|s| s.sessions.get_mut("t").unwrap().status = "x".into());
        let old = h.seq_wait(&json!({"session": "t", "until": "idle", "pin": {"id": "t", "born": 1, "epoch": e, "n": 100}}), &anyone, &listed, Duration::from_millis(50));
        assert_eq!(old["outcome"], "discontinuity");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I5, 18330-3 and 18579-3: a removed lifetime. A pruned working target
    /// gives `target_gone`; an exit published, then `forget` and the id
    /// recreated, gives `satisfied`/`entered` for `until: exited` and
    /// `exited` for `until: idle`, whether the waiter looks before the
    /// removal or only after the recreation; an exit never published gives
    /// `target_gone`; a continuation with the old pin gets `target_gone`;
    /// a fresh call gets `unknown_target`, then the recreated row.
    #[test]
    fn a_removed_lifetime_answers_from_what_it_published() {
        let d = dir();
        let h = Harness::open(&d);
        published_row(&h);
        let e = epoch(&h);
        let pin = Pin { id: "t".into(), born: 3, epoch: e.clone(), n: 7 };
        let req = |until: &str| request(&json!({"session": "t", "until": until, "pin": pin.value()})).unwrap();
        let check = |key: u64, until: &str| {
            let s = lock(&h.store);
            s.seq_check(&req(until), &pin, true, listed("t"), s.admitted(key))
        };
        hook(&h, "t", "UserPromptSubmit", json!({}));
        let (exited, idle) = {
            let mut s = lock(&h.store);
            (s.admit(pin.clone()), s.admit(pin.clone()))
        };
        h.update(|s| {
            s.end("t");
        });
        // Woken before the removal
        assert_eq!(check(exited, "exited").unwrap()["why"], "entered");
        assert_eq!(check(idle, "idle").unwrap()["outcome"], "exited");
        h.update(|s| {
            s.sessions.remove("t");
        });
        assert_eq!(wait(&h, json!({"session": "t", "until": "idle"}), 50)["outcome"], "unknown_target");
        h.update(|s| {
            s.sessions.insert("t".into(), row("claude", "starting"));
        });
        // Woken only after the recreation: the same answers, never the new row
        assert_eq!(check(exited, "exited").unwrap(), json!({"outcome": "satisfied", "why": "entered", "seq": null, "pin": null}));
        assert_eq!(check(idle, "idle").unwrap(), json!({"outcome": "exited", "why": "the session exited", "seq": null, "pin": null}));
        // A continuation of the old lifetime, a reconnect included
        assert_eq!(wait(&h, json!({"session": "t", "until": "exited", "pin": pin.value()}), 50)["outcome"], "target_gone");
        // A fresh call is admitted on the recreated row
        assert_eq!(wait(&h, json!({"session": "t", "until": "idle"}), 50)["outcome"], "timeout");
        // A working target pruned with no exit, and an exit removed before it was ever written
        let born = nums(&h, "t").born;
        let gone = Pin { id: "t".into(), born, epoch: e.clone(), n: nums(&h, "t").entered };
        let pruned = lock(&h.store).admit(gone.clone());
        h.update(|s| {
            s.sessions.remove("t");
        });
        {
            let s = lock(&h.store);
            let r = request(&json!({"session": "t", "until": "exited", "pin": gone.value()})).unwrap();
            assert_eq!(s.seq_check(&r, &gone, true, listed("t"), s.admitted(pruned)).unwrap()["outcome"], "target_gone");
        }
        h.update(|s| {
            s.sessions.insert("u".into(), row("claude", "working"));
        });
        let u = Pin { id: "u".into(), born: nums(&h, "u").born, epoch: e.clone(), n: nums(&h, "u").entered };
        let unwritten = lock(&h.store).admit(u.clone());
        block(&d);
        h.update(|s| {
            s.end("u");
        });
        h.update(|s| {
            s.sessions.remove("u");
        });
        unblock(&d);
        let s = lock(&h.store);
        let r = request(&json!({"session": "u", "until": "exited", "pin": u.value()})).unwrap();
        assert_eq!(s.seq_check(&r, &u, true, listed("u"), s.admitted(unwritten)).unwrap()["outcome"], "target_gone", "an exit never written is never reported");
        drop(s);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The two extra cases of MCR-293 comment 18627 (D5): a store whose only
    /// change is in `numbers` is not written, and stays unpublished; after a
    /// failed write and then a reversal to the last image written, the
    /// entries stay pending and unavailable until main's next write.
    #[test]
    fn numbers_never_force_a_write_and_a_reversal_stays_pending() {
        let d = dir();
        let h = Harness::open(&d);
        published_row(&h);
        let before = writes(&h);
        {
            let mut s = lock(&h.store);
            s.sessions.get_mut("a").unwrap().numbers.as_mut().unwrap().source = Source::Carried;
            s.sessions.get_mut("a").unwrap().numbers.as_mut().unwrap().via = None;
        }
        h.update(|_| ());
        // The source was already `carried`: change the store's own seq instead
        lock(&h.store).numbers.as_mut().unwrap().seq += 1;
        h.update(|_| ());
        assert_eq!(writes(&h), before, "numbers alone never write");
        assert!(!lock(&h.store).on_disk, "and the store is not published");
        assert_eq!(view(&h, "t")["available"], false);
        // Main's next write publishes them
        h.update(|s| s.sessions.get_mut("b").unwrap().status = "on".into());
        let on_disk = lock(&h.store).on_disk;
        assert!(on_disk && view(&h, "t")["available"] == true);
        // A failed write, then the evidence changes back: pending, unavailable
        let published = view(&h, "t");
        block(&d);
        h.update(|s| s.sessions.get_mut("t").unwrap().state = "working".into());
        unblock(&d);
        let entered = nums(&h, "t").entered;
        h.update(|s| {
            let t = s.sessions.get_mut("t").unwrap();
            t.state = "idle".into();
        });
        assert_eq!(writes(&h), before + 1, "main's part is the last one written: skipped");
        assert!(!lock(&h.store).on_disk);
        assert_eq!(view(&h, "t")["enteredSeq"], published["enteredSeq"]);
        assert_eq!(view(&h, "t")["available"], false);
        assert!(nums(&h, "t").entered > entered, "the reversal is an entry of its own, pending");
        // A crash now loses the pending entries; the next numbers start above the floor
        drop(h);
        let again = Harness::open(&d);
        assert_eq!(nums(&again, "t").entered, published["enteredSeq"].as_u64().unwrap());
        again.update(|s| s.set_state_as("t", "working", Source::Agent));
        assert!(nums(&again, "t").entered > BLOCK, "above the reservation of the run before");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I6: `seq` changes only after a successful write and comes from the
    /// projection; the live display stays main's; `numbers` never leaves the
    /// store: not in a row's `harness` field, the control `sessions`
    /// response, `session_status`, `overview` or `whoami`.
    #[cfg(unix)]
    #[test]
    fn the_views_show_only_what_was_written() {
        use crate::ipc::Listener;
        use std::io::{BufRead, BufReader, Write};
        let d = crate::ipc::test_socket_dir(&format!("mcr-seq-{}", crate::runner::random_id()));
        std::fs::create_dir_all(&d).unwrap();
        let listener = Listener::bind(d.join("runner.sock")).unwrap();
        let ids = ["a", "b", "t"];
        let server = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
                let req: Value = serde_json::from_str(&line).unwrap();
                let out = match req["op"].as_str().unwrap() {
                    "stop-test" => break,
                    "hello" => json!({"protocol": crate::runner::PROTOCOL}),
                    "list" => json!({"sessions": ids.iter().map(|id| json!({"id": id, "cwd": "/w", "meta": {"profile": "claude"}})).collect::<Vec<_>>()}),
                    _ => json!({}),
                };
                writeln!(stream, "{out}").unwrap();
            }
        });
        let h = Harness::open(&d);
        published_row(&h);
        let seq_of = |out: &Value| out["seq"].clone();
        let status = |h: &Harness| h.tool("session_status", &json!({"session": "t"})).unwrap();
        assert_eq!(seq_of(&status(&h))["available"], true);
        block(&d);
        hook(&h, "t", "UserPromptSubmit", json!({}));
        let during = status(&h);
        assert_eq!((during["state"].clone(), during["seq"]["available"].clone(), during["seq"]["state"].clone(), during["seq"]["enteredSeq"].clone()), (json!("working"), json!(false), json!("idle"), json!(7)));
        let overview = h.tool("overview", &json!({})).unwrap();
        let shown = overview["sessions"].as_array().unwrap().iter().find(|s| s["id"] == "t").unwrap().clone();
        assert_eq!(shown["seq"], during["seq"]);
        let me = h.agent_tool("t", "whoami", &json!({})).unwrap();
        assert_eq!(me["seq"], during["seq"]);
        // A recreated lifetime during the outage: unpublished
        h.update(|s| {
            s.sessions.insert("b".into(), row("claude", "working"));
        });
        let all = h.control(&json!({"op": "sessions"})).unwrap();
        let b = all["sessions"].as_array().unwrap().iter().find(|s| s["id"] == "b").unwrap();
        assert_eq!((b["seq"]["available"].clone(), b["seq"]["why"].clone(), b["seq"]["born"].clone()), (json!(false), json!("unpublished"), Value::Null));
        assert!(!all.to_string().contains("\"numbers\""), "numbers never leave the store");
        unblock(&d);
        h.update(|_| ());
        let after = status(&h);
        assert_eq!((after["seq"]["available"].clone(), after["seq"]["state"].clone(), after["seq"]["enteredSeq"].clone()), (json!(true), json!("working"), json!(8)));
        for out in [after, h.tool("overview", &json!({})).unwrap(), h.agent_tool("t", "whoami", &json!({})).unwrap(), h.control(&json!({"op": "sessions"})).unwrap()] {
            assert!(!out.to_string().contains("\"numbers\""));
        }
        let _ = crate::runner::Client::connect(&d.join("runner.sock")).and_then(|mut c| c.call(json!({"op": "stop-test"})));
        let _ = server.join();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I7: the open rule and the crash cuts of §3, with real files.
    #[test]
    fn each_cut_reopens_by_the_open_rule() {
        // A healthy reopen continues, and installs the next block
        let d = dir();
        let h = Harness::open(&d);
        published_row(&h);
        let e = epoch(&h);
        assert_eq!(mark(&d), json!({"epoch": e, "reserved": BLOCK}));
        drop(h);
        let h = Harness::open(&d);
        assert_eq!((epoch(&h), mark(&d)["reserved"].as_u64(), lock(&h.store).on_disk), (e.clone(), Some(2 * BLOCK), true));
        // Admission in the same epoch after the owner died
        let r = wait(&h, json!({"session": "t", "until": "idle", "pin": {"id": "t", "born": 3, "epoch": e, "n": 6}}), 50);
        assert_eq!(r["why"], "entered");
        // A failed second rename, then a crash: the last file written, the entry lost
        block(&d);
        hook(&h, "t", "UserPromptSubmit", json!({}));
        drop(h);
        unblock(&d);
        let h = Harness::open(&d);
        let state = lock(&h.store).sessions["t"].state.clone();
        assert_eq!((epoch(&h), nums(&h, "t").entered, state), (e.clone(), 7, "idle".to_string()));
        // The mark cannot be installed at a continuing open: no numbers, and the disabled form is written
        MARK_FAILS.with(|c| c.set(true));
        let off = Harness::open(&d);
        MARK_FAILS.with(|c| c.set(false));
        drop(h);
        assert!(!lock(&off.store).run.enabled);
        off.update(|s| s.sessions.get_mut("a").unwrap().status = "x".into());
        assert_eq!(file(&d)["numbers"], json!({"epoch": null, "seq": 0}));
        assert!(file(&d)["sessions"]["t"]["numbers"].is_null());
        assert_eq!(view(&off, "t")["why"], "no numbers");
        drop(off);
        let h = Harness::open(&d);
        assert_ne!(epoch(&h), e, "a disabled write on disk is a new epoch");
        let e2 = epoch(&h);
        // A new mark installed, its first state write not done: the pair mismatches
        drop(h);
        let h = Harness::open(&d);
        assert_ne!(epoch(&h), e2, "the file still holds null: new again");
        h.update(|s| s.sessions.get_mut("a").unwrap().status = "y".into());
        let e3 = epoch(&h);
        drop(h);
        // A mark whose reserved is not a multiple of the block
        std::fs::write(d.join(MARK_FILE), serde_json::to_vec(&json!({"epoch": e3, "reserved": BLOCK + 1})).unwrap()).unwrap();
        let h = Harness::open(&d);
        assert_ne!(epoch(&h), e3);
        h.update(|s| s.sessions.get_mut("a").unwrap().status = "z".into());
        let e4 = epoch(&h);
        drop(h);
        // A disabled write that failed over a pair that already mismatched: still a new epoch
        std::fs::write(d.join(MARK_FILE), serde_json::to_vec(&json!({"epoch": "0123456789abcdef", "reserved": BLOCK})).unwrap()).unwrap();
        MARK_FAILS.with(|c| c.set(true));
        let off = Harness::open(&d);
        MARK_FAILS.with(|c| c.set(false));
        block(&d);
        off.update(|s| s.sessions.get_mut("a").unwrap().status = "w".into());
        unblock(&d);
        drop(off);
        let h = Harness::open(&d);
        assert!(![e4.as_str(), "0123456789abcdef"].contains(&epoch(&h).as_str()));
        drop(h);
        // An unparsable mark is kept aside
        std::fs::write(d.join(MARK_FILE), b"not json").unwrap();
        let h = Harness::open(&d);
        assert_eq!(kept(&d, "harness-numbers.unread-").len(), 1);
        assert!(lock(&h.store).run.enabled);
        drop(h);
        // A failed randomness draw: no numbers this run
        DRAW_FAILS.with(|c| c.set(true));
        std::fs::remove_file(d.join(MARK_FILE)).unwrap();
        let off = Harness::open(&d);
        DRAW_FAILS.with(|c| c.set(false));
        assert!(!lock(&off.store).run.enabled && !d.join(MARK_FILE).exists());
        drop(off);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I7: a frozen run gives no numbers and writes nothing, the mark
    /// included; once the file can be read the epoch continues.
    #[cfg(unix)]
    #[test]
    fn a_frozen_run_writes_no_mark_and_the_epoch_continues() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir();
        let h = Harness::open(&d);
        published_row(&h);
        let (e, before) = (epoch(&h), std::fs::read(d.join(MARK_FILE)).unwrap());
        drop(h);
        let state = d.join(STATE_FILE);
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&state).is_ok() {
            let _ = std::fs::remove_dir_all(&d);
            return;
        }
        let frozen = Harness::open(&d);
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(frozen.frozen && !lock(&frozen.store).run.enabled);
        assert_eq!(std::fs::read(d.join(MARK_FILE)).unwrap(), before);
        drop(frozen);
        let h = Harness::open(&d);
        assert_eq!(epoch(&h), e);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I8: one owner. Run as a child process of the test binary by
    /// `one_service_owns_a_state_folder`; does nothing otherwise. It takes
    /// `serve`'s own first steps (`start`: the owner lock, the socket, the
    /// store), so a `serve` that stops taking the lock fails the test
    /// (review 18637).
    #[test]
    fn owner_child_process() {
        let Ok(d) = std::env::var("MCR_SEQ_OWNER_DIR") else { return };
        let d = PathBuf::from(d);
        match super::super::start(&d) {
            Ok(started) => {
                let h = &started.harness;
                h.update(|s| {
                    s.sessions.insert("o".into(), row("claude", "working"));
                });
                println!("MCR-SEQ owned");
                std::io::Write::flush(&mut std::io::stdout()).unwrap();
                std::thread::sleep(Duration::from_secs(60));
            }
            Err(e) => println!("MCR-SEQ refused: {e}"),
        }
    }

    /// I8: two child processes run `serve`'s first steps (`start`); the
    /// contender refuses at the owner lock, before the socket, and changes
    /// no file; it owns the folder once the owner is killed (the owner's
    /// socket is then stale and replaced). The folder and the children's
    /// Unix sockets are below `ipc::test_socket_dir`; they serve nothing and
    /// reach no runner.
    #[cfg(unix)]
    #[test]
    fn one_service_owns_a_state_folder() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let d = crate::ipc::test_socket_dir(&format!("mcr-own-{}", crate::runner::random_id()));
        std::fs::create_dir_all(&d).unwrap();
        let child = || Command::new(crate::peer::current_exe().unwrap()).args(["--exact", "harness::seq::tests::owner_child_process", "--nocapture", "--test-threads=1"]).env("MCR_SEQ_OWNER_DIR", &d).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let read_until = |c: &mut std::process::Child| {
            let out = c.stdout.take().unwrap();
            BufReader::new(out).lines().map_while(Result::ok).find_map(|l| l.find("MCR-SEQ").map(|at| l[at..].to_string())).unwrap_or_default()
        };
        let mut owner = child();
        let first = {
            let out = owner.stdout.take().unwrap();
            let mut lines = BufReader::new(out).lines();
            let line = lines.by_ref().map_while(Result::ok).find_map(|l| l.find("MCR-SEQ").map(|at| l[at..].to_string())).unwrap_or_default();
            std::thread::spawn(move || lines.for_each(drop));
            line
        };
        assert_eq!(first, "MCR-SEQ owned");
        let files = |d: &Path| -> Vec<(PathBuf, Vec<u8>)> {
            let mut all: Vec<(PathBuf, Vec<u8>)> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).map(|p| (p.clone(), std::fs::read(&p).unwrap_or_default())).collect();
            all.sort();
            all
        };
        let before = files(&d);
        let mut contender = child();
        let refused = read_until(&mut contender);
        let _ = contender.wait();
        // The owner lock refuses, not the socket check behind it: without
        // the lock the contender would say "already listening"
        assert_eq!(refused, "MCR-SEQ refused: Another harness service owns this state folder");
        assert_eq!(files(&d), before, "the contender changed no file");
        owner.kill().unwrap();
        let _ = owner.wait();
        let mut later = child();
        assert_eq!(read_until(&mut later), "MCR-SEQ owned");
        later.kill().unwrap();
        let _ = later.wait();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I9: publication, then the wake, then the count (MCR-330's order); a
    /// nested update and a file-system call under the guard are caught.
    #[test]
    fn publication_comes_before_the_wake_and_nothing_runs_under_the_guard() {
        let d = dir();
        let h = Harness::open(&d);
        h.perf.observe();
        let updater = std::thread::scope(|s| {
            s.spawn(|| {
                h.update(|s| {
                    s.sessions.insert("a".into(), row("claude", "working"));
                });
                std::thread::current().id()
            })
            .join()
            .unwrap()
        });
        assert_eq!(h.perf.steps_of(updater), ["published", "notified", "counting"]);
        let nested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.update(|_| h.update(|_| ()))));
        assert!(nested.is_err(), "a nested update is caught before it blocks");
        let under = std::panic::catch_unwind(|| {
            let _held = Held::new();
            draw()
        });
        assert!(under.is_err() && !held());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I10: `read_store` catches each damaged numbers part, keeps the
    /// session, and the next open is a new epoch with the file kept aside.
    #[test]
    fn a_damaged_numbers_part_costs_the_numbers_and_never_the_session() {
        let d = dir();
        let h = Harness::open(&d);
        published_row(&h);
        hook(&h, "a", "SessionStart", json!({"source": "startup"}));
        let good = file(&d);
        drop(h);
        let (_, lost) = read_store(good.to_string().as_bytes()).unwrap();
        assert!(lost.is_empty(), "{lost:?}");
        // 18330-5: `a` is born 1, entered 8 (`idle`/`start`, idle latch 8);
        // `t` is born 3. A waiting latch of 3 on `a` passes every check of
        // its own row (above its birth, below its entry, not current), so
        // only the cross-row witness check can catch it (review 18645, 1)
        let mut claimed = good.clone();
        claimed["sessions"]["a"]["numbers"]["waiting"] = json!(3);
        let row_a = &claimed["sessions"]["a"]["numbers"];
        assert_eq!((row_a["born"].as_u64(), row_a["entered"].as_u64(), row_a["idle"].as_u64(), claimed["sessions"]["t"]["numbers"]["born"].as_u64()), (Some(1), Some(8), Some(8), Some(3)));
        let checked = Row { numbers: serde_json::from_value(row_a.clone()).unwrap(), state: "idle".into(), own_mark: false, guess: false, child_was: false };
        assert_eq!(checked.problem(8), None, "the row's own checks pass");
        let (_, lost) = read_store(claimed.to_string().as_bytes()).unwrap();
        assert_eq!(lost, ["numbers: a number claimed by two sessions"]);
        type Damage = Box<dyn Fn(&mut Value)>;
        let cases: Vec<(&str, Damage)> = vec![
            ("18330-5: a latch another row claims", Box::new(|v| v["sessions"]["a"]["numbers"]["waiting"] = json!(3))),
            ("a latch that disagrees with the current entry", Box::new(|v| v["sessions"]["a"]["numbers"]["idle"] = json!(3))),
            ("a latch at birth", Box::new(|v| v["sessions"]["t"]["numbers"]["waiting"] = json!(3))),
            ("two equal latches", Box::new(|v| v["sessions"]["t"]["numbers"]["waiting"] = json!(7))),
            ("entered past seq", Box::new(|v| v["numbers"]["seq"] = json!(2))),
            ("a bad epoch", Box::new(|v| v["numbers"]["epoch"] = json!("XYZ"))),
            ("an unknown field", Box::new(|v| v["sessions"]["t"]["numbers"]["extra"] = json!(1))),
            ("a hidden created", Box::new(|v| {
                v["sessions"]["t"]["childWas"] = json!("idle");
                v["sessions"]["t"]["numbers"]["hidden"] = json!({"state": "idle", "source": "created"});
            })),
            ("a reveal into starting", Box::new(|v| {
                v["sessions"]["b"]["numbers"]["via"] = json!("reveal");
                v["sessions"]["b"]["numbers"]["source"] = json!("start");
            })),
            ("18579-5", Box::new(|v| v["sessions"]["b"] = json!({"profile": "claude", "state": "working", "numbers": {"born": 2, "entered": 8, "source": "carried", "via": "reveal", "idle": 0, "waiting": 0}}))),
            ("a mark without a prompt", Box::new(|v| v["sessions"]["a"]["numbers"]["mark"] = json!("dialog"))),
            ("a row without numbers", Box::new(|v| { v["sessions"]["b"].as_object_mut().unwrap().remove("numbers"); })),
            ("a disabled store with numbered rows", Box::new(|v| v["numbers"] = json!({"epoch": null, "seq": 0}))),
            ("a numbers leaf of the wrong type", Box::new(|v| v["sessions"]["t"]["numbers"] = json!("seven"))),
        ];
        for (what, damage) in cases {
            let mut v = good.clone();
            damage(&mut v);
            let (store, lost) = read_store(v.to_string().as_bytes()).unwrap();
            assert!(lost.iter().any(|l| l.starts_with("numbers: ")), "{what}: {lost:?}");
            assert!(["a", "b", "t"].iter().all(|id| store.sessions.contains_key(*id)), "{what}: the sessions stay");
            let dd = dir();
            std::fs::copy(d.join(MARK_FILE), dd.join(MARK_FILE)).unwrap();
            std::fs::write(dd.join(STATE_FILE), v.to_string()).unwrap();
            let h = Harness::open(&dd);
            assert_eq!(kept(&dd, "harness-state.unread-").len(), 1, "{what}");
            assert_ne!(epoch(&h), good["numbers"]["epoch"].as_str().unwrap(), "{what}");
            let _ = std::fs::remove_dir_all(&dd);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I11: layouts. A file of layout 3 (main's, and one of `fdc56c0` with
    /// its own sequence fields) is copied aside byte for byte before the
    /// first write, its fields are dropped and main's carried; a downgrade
    /// and a re-upgrade keep both copies; every file read back is clean; an
    /// old exited row and a row created in a run without numbers renumber.
    #[test]
    fn older_layouts_migrate_and_are_kept() {
        // A fresh fixture for each layout: main's shape, and `fdc56c0`'s with
        // its private fields (review 18637: one fixture stripped for the
        // first and reused left the second without them)
        let layout3 = |extra: bool| {
            let mut v = json!({"schema": 3, "sessions": {
                "x": {"profile": "claude", "state": "exited", "launched": 5, "launchConversation": "c0", "planning": true},
                "y": {"profile": "claude", "state": "idle", "turnSeq": 4, "stateChangeSeq": 9, "completionSeq": 2, "promptSeq": 3, "turnAt": 1, "turnId": "t", "turnConversation": "c", "lastTurn": "019ae5b0-0000-7000-8000-000000000000", "threadVerified": true},
            }, "seq": 12});
            if !extra {
                for f in ["turnSeq", "stateChangeSeq", "completionSeq", "promptSeq", "turnAt", "turnId", "turnConversation", "lastTurn", "threadVerified"] {
                    v["sessions"]["y"].as_object_mut().unwrap().remove(f);
                }
                v.as_object_mut().unwrap().remove("seq");
            }
            v
        };
        for (name, extra) in [("main", false), ("fdc56c0", true)] {
            let bytes = layout3(extra).to_string();
            // Each shape is the one named: `fdc56c0`'s carries all the fields
            // it writes. Its `seqEpoch` is `#[serde(skip)]`, never in its file,
            // and its `lastTurn` is a string (review 18645, 8)
            assert!(!bytes.contains("seqEpoch"), "{name}");
            let private = ["\"seq\":12", "\"turnSeq\"", "\"stateChangeSeq\"", "\"completionSeq\"", "\"promptSeq\"", "\"turnAt\"", "\"turnId\"", "\"turnConversation\"", "\"lastTurn\"", "\"threadVerified\""];
            assert!(private.iter().all(|f| bytes.contains(f) == extra), "{name}: {bytes}");
            let d = dir();
            std::fs::write(d.join(STATE_FILE), &bytes).unwrap();
            std::fs::write(d.join("harness-seq.json"), b"untouched").unwrap();
            let h = Harness::open(&d);
            let aside = kept(&d, "harness-state.unread-");
            assert_eq!(aside.len(), 1, "{name}");
            assert_eq!(std::fs::read_to_string(&aside[0]).unwrap(), bytes, "{name}: byte for byte");
            assert!(lock(&h.store).notice.is_none(), "{name}: a migration is no loss");
            assert_eq!((nums(&h, "x").source, nums(&h, "y").source), (Source::Exit, Source::Carried));
            h.update(|s| s.sessions.get_mut("y").unwrap().status = "on".into());
            let image = file(&d);
            assert!(image["seq"].is_null() && image["seqEpoch"].is_null() && image["sessions"]["y"]["turnSeq"].is_null(), "{name}");
            assert_eq!((image["sessions"]["x"]["launchConversation"].clone(), image["sessions"]["x"]["planning"].clone()), (json!("c0"), json!(true)));
            assert_eq!(std::fs::read(d.join("harness-seq.json")).unwrap(), b"untouched");
            drop(h);
            // Read back clean, and no second copy
            let again = Harness::open(&d);
            assert!(lock(&again.store).notice.is_none() && kept(&d, "harness-state.unread-").len() == 1);
            drop(again);
            // A downgrade writes layout 3 again; the re-upgrade keeps its own copy
            let mut down = file(&d);
            down["schema"] = json!(3);
            down.as_object_mut().unwrap().remove("numbers");
            for s in down["sessions"].as_object_mut().unwrap().values_mut() {
                s.as_object_mut().unwrap().remove("numbers");
            }
            std::fs::write(d.join(STATE_FILE), down.to_string()).unwrap();
            let up = Harness::open(&d);
            assert_eq!(kept(&d, "harness-state.unread-").len(), 2, "{name}");
            drop(up);
            let _ = std::fs::remove_dir_all(&d);
        }
        // A row created in a run without numbers, and saved() of a bare store, read clean
        let d = dir();
        DRAW_FAILS.with(|c| c.set(true));
        let off = Harness::open(&d);
        DRAW_FAILS.with(|c| c.set(false));
        off.update(|s| {
            s.sessions.insert("n".into(), row("claude", "working"));
        });
        drop(off);
        let h = Harness::open(&d);
        assert!(lock(&h.store).notice.is_none());
        assert_eq!(nums(&h, "n").source, Source::Carried);
        let mut bare = Store { schema: STORE_SCHEMA, ..Store::default() };
        bare.sessions.insert("s".into(), row("claude", "idle"));
        let (_, lost) = read_store(&saved(&bare).unwrap()).unwrap();
        assert!(lost.is_empty());
        let _ = keep_aside;
        let _ = std::fs::remove_dir_all(&d);
    }

    /// I12, within this build: the same trace writes the same files with
    /// numbers as in a run without them (main's writes), with and without
    /// a failed write, and the recovery adds no rename.
    #[test]
    fn numbers_add_no_write() {
        let trace = |numbers: bool| {
            let d = dir();
            DRAW_FAILS.with(|c| c.set(!numbers));
            let h = Harness::open(&d);
            DRAW_FAILS.with(|c| c.set(false));
            assert_eq!(lock(&h.store).run.enabled, numbers);
            let mut steps = vec![writes(&h)];
            h.update(|s| {
                s.sessions.insert("a".into(), row("claude", "starting"));
                s.sessions.insert("b".into(), row("claude", "starting"));
            });
            steps.push(writes(&h));
            hook(&h, "a", "SessionStart", json!({"source": "startup"}));
            steps.push(writes(&h));
            hook(&h, "a", "Stop", json!({}));
            steps.push(writes(&h));
            hook(&h, "a", "Stop", json!({}));
            steps.push(writes(&h));
            sub_asks(&h, "b", "s1");
            steps.push(writes(&h));
            hook(&h, "b", "Stop", json!({}));
            steps.push(writes(&h));
            block(&d);
            dialog(&h, "a");
            steps.push(writes(&h));
            h.update(|_| ());
            steps.push(writes(&h));
            unblock(&d);
            h.update(|_| ());
            steps.push(writes(&h));
            block(&d);
            h.update(|s| s.sessions.get_mut("b").unwrap().status = "x".into());
            steps.push(writes(&h));
            h.update(|s| s.sessions.get_mut("b").unwrap().status = String::new());
            steps.push(writes(&h));
            unblock(&d);
            h.update(|_| ());
            steps.push(writes(&h));
            sub_ends(&h, "b", "s1");
            steps.push(writes(&h));
            let out = (steps, lock(&h.store).sessions.iter().map(|(id, t)| (id.clone(), t.state.clone())).collect::<Vec<_>>());
            let _ = std::fs::remove_dir_all(&d);
            out
        };
        assert_eq!(trace(true), trace(false));
    }

    const FIXTURE: &str = "src/harness_seq.layout4.json";

    /// I11: the layout-4 fixture that older builds open in a scratch
    /// checkout: sessions with numbers, a supervisor relation, an exited row,
    /// tasks, a wait and a message. `MCR_SEQ_FIXTURE_WRITE` writes it again;
    /// otherwise it must read back whole, with no loss.
    #[test]
    fn the_layout_4_fixture_reads_back_clean() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);
        if std::env::var("MCR_SEQ_FIXTURE_WRITE").is_ok() {
            let d = dir();
            let h = Harness::open(&d);
            h.update(|s| {
                s.sessions.insert("lead".into(), row("claude", "starting"));
                s.sessions.insert("worker".into(), Tracked { supervisor: Some("lead".into()), ..row("codex", "starting") });
                s.sessions.insert("gone".into(), row("claude", "working"));
            });
            hook(&h, "lead", "SessionStart", json!({"source": "startup"}));
            hook(&h, "worker", "UserPromptSubmit", json!({}));
            dialog(&h, "lead");
            h.update(|s| {
                s.end("gone");
                s.add_task_for_test("worker", "build it");
                s.waits.insert("w1".into(), super::super::Wait { id: "w1".into(), session: "worker".into(), kind: "peer".into(), on: "the lead".into(), reference: "lead".into(), created: 1, expect_by: 2, ..Default::default() });
                s.post(super::super::Message { from: "lead".into(), to: "worker".into(), text: "go".into(), ..Default::default() });
            });
            let mut image = file(&d);
            image["schema"] = json!(4); // This fixture represents the original sequence layout.
            for t in image["tasks"].as_object_mut().unwrap().values_mut() {
                t["created"] = json!(1);
            }
            std::fs::write(&path, serde_json::to_string_pretty(&image).unwrap()).unwrap();
            let _ = std::fs::remove_dir_all(&d);
            return;
        }
        let bytes = std::fs::read(&path).unwrap();
        let (store, lost) = read_store(&bytes).unwrap();
        assert!(lost.is_empty(), "{lost:?}");
        assert_eq!(store.schema, 4);
        assert!(store.sessions.values().all(|t| t.numbers.is_some()) && !store.tasks.is_empty() && !store.waits.is_empty() && !store.messages.is_empty());
        let d = dir();
        std::fs::write(d.join(STATE_FILE), &bytes).unwrap();
        let h = Harness::open(&d);
        assert_eq!(lock(&h.store).schema, STORE_SCHEMA);
        assert!(lock(&h.store).notice.is_none() && kept(&d, "harness-state.unread-").is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A file of layout 4 to 6 is read with nothing lost and keeps its epoch: this build only adds to it
    #[test]
    fn layouts_4_to_6_carry_over_whole() {
        for layout in [4, 5, 6] {
            let d = dir();
            let h = Harness::open(&d);
            published_row(&h);
            h.update(|s| {
                let member = Tracked { unit_run: Some("run".into()), unit_member: Some("engineer".into()), ..row("claude", "idle") };
                s.sessions.insert("m".into(), member);
                s.add_task_for_test("m", "build it");
                s.waits.insert("w".into(), super::super::Wait { id: "w".into(), session: "m".into(), created: 1, ..Default::default() });
                s.post(super::super::Message { from: "a".into(), to: "m".into(), text: "go".into(), ..Default::default() });
                // What layout 6 brought: the mark of a handover, and a member's open work in a message nobody read yet
                if layout == 6 {
                    s.sessions.get_mut("m").unwrap().handed_over = Some(7);
                    let open = json!({"run": "run", "session": "gone", "seat": "engineer", "state": "idle", "refs": [], "openTasks": ["t"], "waits": [], "questions": [], "unread": 0, "lastReport": null, "lastTask": null});
                    s.post(super::super::Message { from: "a".into(), to: "a".into(), text: "take over".into(), unit_handover: Some(serde_json::from_value(open).unwrap()), ..Default::default() });
                }
            });
            let e = epoch(&h);
            drop(h);
            let mut before = file(&d);
            assert_eq!(before["schema"], 6);
            before["schema"] = json!(layout);
            std::fs::write(d.join(STATE_FILE), before.to_string()).unwrap();
            let h = Harness::open(&d);
            assert_eq!(epoch(&h), e, "layout {layout}");
            assert!(lock(&h.store).notice.is_none() && kept(&d, "harness-state.unread-").is_empty(), "layout {layout}");
            {
                let s = lock(&h.store);
                assert_eq!(s.sessions["m"].handed_over, (layout == 6).then_some(7));
                assert_eq!(s.messages.values().filter(|m| m.unit_handover.is_some() && m.read == 0).count(), usize::from(layout == 6));
            }
            // The next write has all of it, in this build's layout
            h.update(|s| s.sessions.get_mut("a").unwrap().status = "on".into());
            let mut after = file(&d);
            assert_eq!(after["schema"], 6);
            for image in [&mut before, &mut after] {
                image["schema"].take();
                image["numbers"].take();
                image["sessions"]["a"].as_object_mut().unwrap().remove("status");
            }
            assert_eq!(before, after, "layout {layout}");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    /// I11: a folder in which an older build opened and updated the layout-4
    /// fixture (`MCR_SEQ_REOPEN`), reopened by this build: the history is
    /// there, the older build's own copy aside stays, and the numbers begin a
    /// new epoch. Does nothing without the variable.
    #[test]
    fn a_folder_an_older_build_wrote_reopens() {
        let Ok(d) = std::env::var("MCR_SEQ_REOPEN") else { return };
        let d = PathBuf::from(d);
        let fixture: Value = serde_json::from_slice(&std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE)).unwrap()).unwrap();
        let before = kept(&d, "harness-state.unread-");
        let old = file(&d);
        let h = Harness::open(&d);
        let s = lock(&h.store);
        println!("MCR-SEQ reopen: old schema {}, kept aside before {}, after {}, notice {:?}", old["schema"], before.len(), kept(&d, "harness-state.unread-").len(), s.notice.as_ref().map(|n| (n.kind.clone(), n.lost.clone())));
        for id in ["lead", "worker", "gone"] {
            assert!(s.sessions.contains_key(id), "{id}");
            assert!(s.sessions[id].numbers.is_some());
        }
        assert_eq!(s.sessions["worker"].supervisor.as_deref(), Some("lead"));
        assert_eq!(s.sessions["gone"].state, ENDED);
        assert_eq!((s.tasks.len(), s.waits.len(), s.messages.len()), (fixture["tasks"].as_object().unwrap().len(), fixture["waits"].as_object().unwrap().len(), fixture["messages"].as_object().unwrap().len()));
        assert_ne!(s.numbers.as_ref().and_then(|n| n.epoch.clone()), fixture["numbers"]["epoch"].as_str().map(str::to_owned), "the file an older build wrote has no numbers: a new epoch");
        assert!(kept(&d, "harness-state.unread-").len() >= before.len(), "copies aside stay");
    }

    #[test]
    fn an_ended_row_keeps_exit() {
        let d = dir();
        let h = Harness::open(&d);
        h.update(|s| {
            s.sessions.insert("a".into(), row("claude", "working"));
        });
        h.update(|s| s.sessions.get_mut("a").unwrap().state = ENDED.into());
        assert_eq!(nums(&h, "a").source, Source::Exit, "an untagged exit resolves to `exit` (Q2)");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// §2, review 18645 (4): a changed state that no tagged writer decided
    /// resolves to `carried` and never qualifies; it can only under-report.
    #[test]
    fn a_changed_state_that_no_writer_decided_never_qualifies() {
        let d = dir();
        let h = Harness::open(&d);
        let mut at = 0;
        h.update(|s| {
            s.sessions.insert("a".into(), row("claude", "starting"));
        });
        h.update(|s| s.set_state_as("a", "working", Source::Start));
        assert_eq!(given(&h, &mut at), [e("a", "starting", "created", 1), e("a", "working", "start", 2)]);
        // The repro of 18645: `idle` with no tag kept `start` and qualified
        h.update(|s| s.sessions.get_mut("a").unwrap().state = "idle".into());
        assert_eq!(given(&h, &mut at), [e("a", "idle", "carried", 3)]);
        let n = nums(&h, "a");
        assert_eq!((n.entered, n.source, n.idle), (3, Source::Carried, 0));
        assert_eq!(view(&h, "a")["qualifies"], false);
        // A writer's decision afterwards upgrades as usual
        hook(&h, "a", "Stop", json!({}));
        assert_eq!(given(&h, &mut at), [e("a", "idle", "turn_end", 4)]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// D3, review 18645 (2a): a layout-4 file read with any loss, its
    /// numbers whole, is a new epoch.
    #[test]
    fn any_loss_is_a_new_epoch() {
        let d = dir();
        let h = Harness::open(&d);
        published_row(&h);
        let e = epoch(&h);
        drop(h);
        let mut v = file(&d);
        v["tasks"] = json!({"broken": "not a task"});
        let (_, lost) = read_store(v.to_string().as_bytes()).unwrap();
        assert_eq!(lost, ["tasks: broken"], "the numbers themselves are whole");
        std::fs::write(d.join(STATE_FILE), v.to_string()).unwrap();
        let h = Harness::open(&d);
        let noticed = lock(&h.store).notice.as_ref().map(|n| n.lost.clone());
        assert_eq!(noticed, Some(vec!["tasks: broken".to_string()]));
        assert!(lock(&h.store).run.enabled);
        assert_ne!(epoch(&h), e);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// §Layout, review 18645 (2b): a layout-3 file that cannot be copied
    /// aside freezes the run, and the file stays as it was, also once the
    /// folder is writable again (MCR-99).
    #[cfg(unix)]
    #[test]
    fn a_layout_3_file_that_cannot_be_kept_aside_freezes_the_run() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir();
        let bytes = json!({"schema": 3, "sessions": {"y": {"profile": "claude", "state": "idle"}}}).to_string();
        std::fs::write(d.join(STATE_FILE), &bytes).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o500)).unwrap();
        if std::fs::write(d.join("probe"), b"").is_ok() {
            // Run with rights that ignore the folder's mode: nothing to show
            std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
            let _ = std::fs::remove_dir_all(&d);
            return;
        }
        let h = Harness::open(&d);
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        {
            let s = lock(&h.store);
            let notice = s.notice.as_ref().unwrap();
            assert!(h.frozen && notice.frozen && !s.run.enabled, "frozen");
            assert_eq!((notice.kind.as_str(), notice.lost.clone()), ("partial", vec!["layout 3: the file could not be kept aside before layout 4 is written over it".to_string()]));
        }
        h.update(|s| s.sessions.get_mut("y").unwrap().status = "on".into());
        assert_eq!(std::fs::read_to_string(d.join(STATE_FILE)).unwrap(), bytes, "the only copy stays");
        assert!(kept(&d, "harness-state.unread-").is_empty() && !d.join(MARK_FILE).exists());
        drop(h);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// D3, review 18645 (2c): a mark whose reservation is below the file's
    /// `seq` is a new epoch; at equality the epoch continues.
    #[test]
    fn a_reservation_below_the_file_is_a_new_epoch() {
        for (seq, continues) in [(BLOCK, true), (BLOCK + 1, false)] {
            let d = dir();
            let h = Harness::open(&d);
            published_row(&h);
            let e = epoch(&h);
            drop(h);
            assert_eq!(mark(&d)["reserved"].as_u64(), Some(BLOCK));
            let mut v = file(&d);
            v["numbers"]["seq"] = json!(seq);
            std::fs::write(d.join(STATE_FILE), v.to_string()).unwrap();
            let h = Harness::open(&d);
            assert!(lock(&h.store).notice.is_none(), "seq {seq}: read whole");
            assert_eq!(epoch(&h) == e, continues, "seq {seq}");
            drop(h);
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    /// D4, review 18645 (3): an update whose entries need more numbers than
    /// the reservation holds gives none; the run has no numbers from then on.
    #[test]
    fn an_update_past_the_reservation_gives_no_number() {
        let d = dir();
        let h = Harness::open(&d);
        let mut at = 0;
        h.update(|s| {
            for id in ["a", "b"] {
                s.sessions.insert(id.into(), row("claude", "starting"));
            }
        });
        assert_eq!(given(&h, &mut at).len(), 2);
        // One number left in the reservation: an update that needs one takes it
        h.update(|s| s.run.reserved = 3);
        hook(&h, "a", "SessionStart", json!({"source": "startup"}));
        assert_eq!(given(&h, &mut at), [e("a", "idle", "start", 3)]);
        // Two entries, none left: neither gets one
        h.update(|s| {
            s.set_state_as("a", "working", Source::Agent);
            s.set_state_as("b", "working", Source::Agent);
        });
        assert_eq!(given(&h, &mut at), []);
        {
            let s = lock(&h.store);
            assert!(!s.run.enabled && s.sessions.values().all(|t| t.numbers.is_none() && t.state == "working"));
        }
        assert_eq!(file(&d)["numbers"], json!({"epoch": null, "seq": 0}));
        assert_eq!(view(&h, "a")["why"], "no numbers");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// §2, review 18645 (3): a row whose exit the runner reconciles for
    /// display only (`sessions` passes the state it shows) gives its last
    /// published values, not available.
    #[test]
    fn an_exit_shown_for_display_only_is_last_published() {
        let d = dir();
        let h = Harness::open(&d);
        published_row(&h);
        {
            let s = lock(&h.store);
            assert_eq!(s.seq_view("t", "idle", true)["available"], true);
            let shown = s.seq_view("t", "exited", true);
            assert_eq!((shown["available"].clone(), shown["why"].clone(), shown["state"].clone(), shown["idleSeq"].clone()), (json!(false), json!("last published"), json!("idle"), json!(7)));
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
