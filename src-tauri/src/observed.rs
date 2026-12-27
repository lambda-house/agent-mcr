//! Which session called which work tool on which item, and when (MCR-427):
//! the `mcr-memory` passthrough sees every `work_*` call with the session
//! that made it, and this keeps, of the calls that succeeded, the least that
//! says so.
//!
//! **Dated events, never state** (review r1). What the harness sees is not
//! what is true now: other installs write to memory too, replies arrive
//! late, the pane's rows are kept 30 s. So nothing here says who holds an
//! item (memory's own row says that, as memory gives it); what is kept is
//! "session X called claim on demo/w-5 at T", which stays true. Per item the
//! latest call; "latest" is by the order the calls were sent in (`seq`, one
//! counter of the service, taken before memory is asked), so a reply that
//! comes in late never replaces a later call, whatever the wall clock says.
//! The wall time is for display only (review r2, P2-3).
//!
//! **One sign-in** (`work::identity`: this run of the service and memory's
//! sign-in number). A record takes the lock, then reads the sign-in number
//! under it, and is dropped and counted unless it is the number read before
//! the call; a record under another sign-in than the store's clears the
//! store first. A read takes the lock and the number under it, and gets the
//! events only of the sign-in there is then, named in the `Snapshot`.
//! Nothing samples the number before the lock and uses it after.
//!
//! **Two doors** (review r2, MCR-727): what is kept leaves the service only
//! through the Work read (`join`, `Harness::bound`), never with the session
//! list; and each call goes to the session's track as `tracker::Call`, which
//! tool on which item, and stays there as the track does.
//!
//! - **Where.** `Harness::memory_mcp`, around `Memory::handle`, which is
//!   unchanged: `Seen::of` looks at the request before it is handled,
//!   `Observed::record` at the reply after it was written to the agent.
//!   Nothing here changes, delays or fails the call or its reply: a record
//!   that cannot be made is dropped and counted, never waited for.
//! - **What.** Session, project, item, verb, when: no text, body or comment.
//!   Only calls to the agents' memory (`DEFAULT_MEMORY`, the one the Work
//!   pane reads), only ids of the strict forms of `refs.rs`, and only an
//!   item whose ref passes `refs::ok`, as a declared ref must (a project
//!   with a credential's shape is not kept); of memory's answer only
//!   whether it succeeded and a created item's id.
//! - **Bounded, in memory only.** At most `MAX_ITEMS` items, the earliest
//!   sent goes; a restart of the service is a new run, under which none of it
//!   would show.

use crate::memory::DEFAULT_MEMORY;
use crate::tracker;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, TryLockError};

/// At most this many items are kept
pub const MAX_ITEMS: usize = 1000;
/// The project when the call names none, as memory's own default
const DEFAULT_PROJECT: &str = "main";

/// A call about to be handled that is recorded if it succeeds
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    session: String,
    /// claim | release | close | comment | create | update
    verb: &'static str,
    project: String,
    /// None for `work_create`: memory names it
    item: Option<String>,
    /// The sign-in number before the call
    sign_in: u64,
    /// When the passthrough sent it (ms), for display
    at: u64,
    /// The order it was sent in, of all the calls the service passed on
    seq: u64,
}

impl Seen {
    /// The call in `frame` from `me`, sent at `at` as the `seq`th, when it is one to record:
    /// a `tools/call` with an id of a work tool above, by a hosted session,
    /// to the agents' memory, naming a project and an item of the strict
    /// forms. Anything else is not looked at again
    pub fn of(me: &Result<String, String>, frame: &Value, sign_in: u64, at: u64, seq: u64) -> Option<Seen> {
        let session = me.as_ref().ok()?;
        if frame["method"] != "tools/call" || !(frame["id"].is_string() || frame["id"].is_number()) {
            return None;
        }
        let name = frame["params"]["name"].as_str()?;
        let verb = match name {
            "work_claim" if frame["params"]["arguments"]["release"] == true => "release",
            "work_claim" => "claim",
            "work_close" => "close",
            "work_comment" => "comment",
            "work_create" => "create",
            "work_update" => "update",
            _ => return None,
        };
        let args = frame["params"]["arguments"].as_object()?;
        // As `Memory::handle` defaults it: none, or null, is the agents' memory
        match args.get("memory") {
            None | Some(Value::Null) => {}
            Some(m) if m == DEFAULT_MEMORY => {}
            Some(_) => return None,
        }
        let project = match args.get("project") {
            None | Some(Value::Null) => DEFAULT_PROJECT,
            Some(p) => p.as_str().filter(|p| crate::work::project_ok(p))?,
        };
        let item = match verb {
            "create" => None,
            _ => Some(args.get("id")?.as_str().filter(|id| crate::refs::item_ok(id))?.to_string()),
        };
        Some(Seen { session: session.clone(), verb, project: project.to_string(), item, sign_in, at, seq })
    }
}

/// A recorded call on an item: who, what, when it was sent (`at`, shown)
/// and in which order (`seq`, compared)
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub session: String,
    pub verb: &'static str,
    pub at: u64,
    pub seq: u64,
}

#[derive(Default)]
struct Inner {
    /// The sign-in all of it was recorded under (`work::identity`)
    sign_in: String,
    /// The latest call per project and item
    items: BTreeMap<(String, String), Call>,
}

/// What a read got, all of one sign-in: the one there was when it was taken
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Snapshot {
    pub sign_in: String,
    pub items: BTreeMap<(String, String), Call>,
}

/// What the passthrough observed, of one sign-in
#[derive(Default)]
pub struct Observed {
    inner: Mutex<Inner>,
    /// Records that could not be made: the lock was busy, the sign-in changed
    /// since the call was sent, or a created item's id could not be read
    dropped: AtomicU64,
    /// The last order number a sent call took (`next_seq`)
    seq: AtomicU64,
    /// Run once at the start of `record`, before its lock, for a test of a
    /// change of sign-in in that moment
    #[cfg(test)]
    pub(crate) before_lock: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

/// Keeps the earliest sent of `map` out once it holds more than `MAX_ITEMS`
fn bound(map: &mut BTreeMap<(String, String), Call>) {
    if map.len() > MAX_ITEMS {
        if let Some(oldest) = map.iter().min_by_key(|(_, c)| c.seq).map(|(k, _)| k.clone()) {
            map.remove(&oldest);
        }
    }
}

impl Observed {
    /// The order number of a call being sent now: taken by the passthrough
    /// before memory is asked, one counter for every session and every id a
    /// session had, so it orders sends whatever the clock does
    pub fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Record `seen` if `reply` says it succeeded and the sign-in, read with
    /// `sign_in_now` under the lock this writes with, is still the one it was
    /// sent under. Never fails, never waits: a busy lock drops the record and
    /// counts it. Gives the call for the session's track, also when only the
    /// lock was busy: the track is no read of one sign-in.
    pub fn record(&self, seen: Seen, reply: &Value, sign_in_now: impl Fn() -> u64) -> Option<tracker::Call> {
        let result = &reply["result"];
        // A refusal, of the passthrough or of memory, is no record
        if !result.is_object() || result["isError"] == true {
            return None;
        }
        let item = match seen.item {
            Some(item) => item,
            None => match result["structuredContent"]["item"]["id"].as_str().filter(|id| crate::refs::item_ok(id)) {
                Some(id) => id.to_string(),
                None => {
                    self.drop_one();
                    return None;
                }
            },
        };
        // Kept only as a declared ref would be (review r4, P3-3): a project
        // with a credential's shape is not kept, and not counted either
        let named = format!("{}/{item}", seen.project);
        if !crate::refs::ok(&named) {
            return None;
        }
        // A release is an argument of the claim: the tool alone is told
        let tool = if seen.verb == "release" { "work_claim".into() } else { format!("work_{}", seen.verb) };
        let call = tracker::Call { tool, item: named, class: DEFAULT_MEMORY.into() };
        #[cfg(test)]
        {
            let run = self.before_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            if let Some(run) = run {
                run();
            }
        }
        let mut inner = match self.inner.try_lock() {
            Ok(inner) => inner,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => {
                self.drop_one();
                return Some(call);
            }
        };
        // Under the lock: the sign-in there is now, never one read before it
        if sign_in_now() != seen.sign_in {
            drop(inner);
            self.drop_one();
            return None;
        }
        let identity = crate::work::identity(seen.sign_in);
        if inner.sign_in != identity {
            *inner = Inner { sign_in: identity, ..Inner::default() };
        }
        let key = (seen.project, item);
        // The later sent is the latest, whenever its reply came and whatever the clock said
        if inner.items.get(&key).is_none_or(|kept| seen.seq > kept.seq) {
            inner.items.insert(key, Call { session: seen.session, verb: seen.verb, at: seen.at, seq: seen.seq });
            bound(&mut inner.items);
        }
        Some(call)
    }

    fn drop_one(&self) {
        self.dropped.fetch_add(1, Ordering::Relaxed);
    }

    /// How many records could not be made
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// What was recorded under the sign-in there is now: the number is read
    /// with `sign_in_now` under the lock this reads with, and the snapshot
    /// names it; empty when what is kept is of another sign-in
    pub fn snapshot(&self, sign_in_now: impl Fn() -> u64) -> Snapshot {
        let inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let sign_in = crate::work::identity(sign_in_now());
        if inner.sign_in != sign_in {
            return Snapshot { sign_in, ..Snapshot::default() };
        }
        Snapshot { sign_in, items: inner.items.clone() }
    }

    /// The counts, for the service's stats
    pub fn stats(&self) -> Value {
        let inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        json!({"items": inner.items.len(), "dropped": self.dropped()})
    }
}

/// The session a recorded id is now: itself, or the session that has it
/// among its former ids (a restart, a resume) in `current_of`
fn now_named<'a>(session: &'a str, current_of: &'a BTreeMap<String, String>) -> &'a str {
    current_of.get(session).map(String::as_str).unwrap_or(session)
}

/// The Work pane's join (MCR-427), for one read of a project (`work::read`'s
/// answer, `state: ok`): per item it lists, `bound.<id>` with
/// - `last`: the latest call this install's sessions made on it, by which
///   session (as it is now, through `current_of`), what and when it was sent;
/// - `named`: the sessions whose refs, declared under this sign-in, name it.
///
/// Only when `snap` is of the sign-in the answer names: else it is left as
/// it is and this says false, and the caller gives no rows at all
/// (`Harness::bound`). Never a holder: memory's row says that. An answer
/// other than `ok` is left as it is.
#[must_use]
pub fn join(answer: &mut Value, snap: &Snapshot, named: &BTreeMap<String, Vec<String>>, linked: &BTreeMap<String, Vec<String>>, names: &BTreeMap<String, String>, current_of: &BTreeMap<String, String>) -> bool {
    if answer["state"] != "ok" {
        return true;
    }
    if answer["signIn"].as_str() != Some(snap.sign_in.as_str()) {
        return false;
    }
    let mut bound = serde_json::Map::new();
    let project = answer["project"].as_str().unwrap_or("").to_string();
    let who = |session: &str| json!({"session": session, "name": names.get(session).cloned().unwrap_or_default()});
    for item in answer["items"].as_array().into_iter().flatten() {
        let Some(id) = item["id"].as_str() else { continue };
        let mut entry = serde_json::Map::new();
        if let Some(call) = snap.items.get(&(project.clone(), id.to_string())) {
            let mut last = who(now_named(&call.session, current_of));
            last["verb"] = json!(call.verb);
            last["at"] = json!(call.at);
            entry.insert("last".into(), last);
        }
        // Join only identities already on this project row. Source and
        // labels are data, never URLs, claims or instructions to import.
        let key = format!("{project}/{id}");
        let mut keys = vec![key.as_str()];
        keys.extend(item["source"].as_str().filter(|r| crate::refs::external(r)));
        keys.extend(item["labels"].as_array().into_iter().flatten().filter_map(Value::as_str)
            .filter(|r| r.starts_with("jira:") && crate::refs::external(r)));
        let mut shown = BTreeSet::new();
        for (field, index) in [("named", named), ("linked", linked)] {
            let sessions: BTreeSet<_> = keys.iter().filter_map(|k| index.get(*k)).flatten().collect();
            let rows: Vec<_> = sessions.into_iter().filter(|s| shown.insert(*s)).map(|s| who(s)).collect();
            if !rows.is_empty() {
                entry.insert(field.into(), Value::Array(rows));
            }
        }
        if !entry.is_empty() {
            bound.insert(id.to_string(), Value::Object(entry));
        }
    }
    answer["bound"] = Value::Object(bound);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;

    fn call(name: &str, args: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}})
    }

    fn ok() -> Value {
        json!({"jsonrpc": "2.0", "id": 1, "result": {"content": [{"type": "text", "text": "done"}], "isError": false}})
    }

    /// A call sent as the `seq`th, at the wall time `at`
    fn sent(session: &str, name: &str, args: Value, sign_in: u64, at: u64, seq: u64) -> Seen {
        Seen::of(&Ok(session.to_string()), &call(name, args), sign_in, at, seq).unwrap()
    }

    /// A call sent as the `seq`th, its wall time in step with it
    fn seen(session: &str, name: &str, args: Value, sign_in: u64, seq: u64) -> Seen {
        sent(session, name, args, sign_in, seq * 10, seq)
    }

    fn item(o: &Observed, sign_in: u64, project: &str, id: &str) -> Option<Call> {
        o.snapshot(|| sign_in).items.get(&(project.to_string(), id.to_string())).cloned()
    }

    #[test]
    fn only_a_work_write_of_a_session_to_the_agents_memory_with_strict_names_is_looked_at() {
        let me = Ok("s1".to_string());
        let one = Seen::of(&me, &call("work_claim", json!({"project": "demo", "id": "w-3", "minutes": 90})), 7, 11, 4).unwrap();
        assert_eq!(one, Seen { session: "s1".into(), verb: "claim", project: "demo".into(), item: Some("w-3".into()), sign_in: 7, at: 11, seq: 4 });
        // Memory's default project; memory named as the default or not at all
        assert_eq!(Seen::of(&me, &call("work_claim", json!({"id": "w-3", "memory": "mcr-agents"})), 7, 1, 1).unwrap().project, "main");
        assert_eq!(Seen::of(&me, &call("work_claim", json!({"id": "w-3", "release": true})), 7, 1, 1).unwrap().verb, "release");
        assert_eq!(Seen::of(&me, &call("work_create", json!({"title": "x"})), 7, 1, 1).unwrap().item, None);
        for (name, verb) in [("work_close", "close"), ("work_comment", "comment"), ("work_update", "update")] {
            assert_eq!(Seen::of(&me, &call(name, json!({"id": "w-1", "memory": null, "project": null})), 7, 1, 1).unwrap().verb, verb);
        }
        for frame in [
            call("work_show", json!({"id": "w-1"})),
            call("work_ready", json!({})),
            call("memory_add", json!({"id": "w-1"})),
            call("work_claim", json!({"id": "w-1", "memory": "worker"})),
            call("work_claim", json!({"id": "w-1", "memory": "mcr-agents/other"})),
            call("work_claim", json!({"id": "w-1", "project": "Demo"})),
            call("work_claim", json!({"id": "w-1", "project": 3})),
            call("work_claim", json!({"id": "1"})),
            call("work_claim", json!({"id": "w-1 or anything"})),
            call("work_claim", json!({})),
            call("work_claim", json!("w-1")),
            json!({"jsonrpc": "2.0", "method": "tools/call", "params": {"name": "work_claim", "arguments": {"id": "w-1"}}}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        ] {
            assert_eq!(Seen::of(&me, &frame, 7, 1, 1), None, "{frame}");
        }
        assert_eq!(Seen::of(&Err("no session".into()), &call("work_claim", json!({"id": "w-1"})), 7, 1, 1), None);
    }

    #[test]
    fn a_success_is_recorded_and_a_refusal_or_a_change_of_sign_in_is_not() {
        let o = Observed::default();
        let claim = sent("s1", "work_claim", json!({"project": "demo", "id": "w-3"}), 4, 1_000, 1);
        // Refused by memory, by the passthrough, or as a JSON-RPC error: nothing, and nothing dropped
        for refused in [json!({"id": 1, "result": {"content": [], "isError": true}}), json!({"id": 1, "error": {"code": -32000, "message": "no"}})] {
            o.record(claim.clone(), &refused, || 4);
        }
        assert!(o.snapshot(|| 4).items.is_empty() && o.dropped() == 0);
        // The sign-in changed since it was sent: dropped, counted
        o.record(claim.clone(), &ok(), || 5);
        assert!(o.snapshot(|| 4).items.is_empty() && o.dropped() == 1);
        o.record(claim, &ok(), || 4);
        let snap = o.snapshot(|| 4);
        assert_eq!(snap.sign_in, crate::work::identity(4));
        assert_eq!(snap.items[&("demo".to_string(), "w-3".to_string())], Call { session: "s1".into(), verb: "claim", at: 1_000, seq: 1 });
        // Read under another sign-in: nothing, and the snapshot names the sign-in it is of
        let other = o.snapshot(|| 5);
        assert_eq!((other.sign_in, other.items.len()), (crate::work::identity(5), 0));
    }

    /// Review r1, P2-6: the later sent is the latest call, whenever its reply came
    #[test]
    fn the_later_sent_call_is_the_latest_whatever_order_the_replies_come_in() {
        let o = Observed::default();
        o.record(seen("b", "work_claim", json!({"id": "w-1", "release": true}), 1, 2), &ok(), || 1);
        // The claim was sent before the release; its reply comes after
        o.record(seen("a", "work_claim", json!({"id": "w-1"}), 1, 1), &ok(), || 1);
        assert_eq!(item(&o, 1, "main", "w-1").unwrap(), Call { session: "b".into(), verb: "release", at: 20, seq: 2 });
        o.record(seen("c", "work_comment", json!({"id": "w-1"}), 1, 3), &ok(), || 1);
        assert_eq!(item(&o, 1, "main", "w-1").unwrap().session, "c");
    }

    /// Review r2, P2-3: the order is the order of sending, never the wall
    /// clock. Two calls on an item sent in one millisecond, or with the clock
    /// stepped back between them, keep the one sent later, in either reply
    /// order; the time sent stays what is shown
    #[test]
    fn sends_are_ordered_by_their_sequence_whatever_the_clock_says() {
        // (claim's wall time, release's wall time): the same ms, and a clock stepped back
        for (claim_at, release_at) in [(500, 500), (900, 400)] {
            for claim_first in [true, false] {
                let o = Observed::default();
                let claim = sent("a", "work_claim", json!({"id": "w-1"}), 1, claim_at, 1);
                let release = sent("b", "work_claim", json!({"id": "w-1", "release": true}), 1, release_at, 2);
                let replies = if claim_first { [claim, release] } else { [release, claim] };
                for one in replies {
                    o.record(one, &ok(), || 1);
                }
                assert_eq!(item(&o, 1, "main", "w-1").unwrap(), Call { session: "b".into(), verb: "release", at: release_at, seq: 2 }, "claim at {claim_at}, release at {release_at}, claim replied first: {claim_first}");
            }
        }
    }

    /// The sequence is one counter: each send takes the next, whichever
    /// session or id sends it
    #[test]
    fn each_send_takes_the_next_number() {
        let o = Observed::default();
        let taken: Vec<u64> = (0..4).map(|_| o.next_seq()).collect();
        assert_eq!(taken, [1, 2, 3, 4]);
    }

    /// Review r1, P2-3: the sign-in is read under the lock the record writes
    /// with: a record paused before its lock while another sign-in recorded
    /// neither clears that one's records nor brings back its own
    #[test]
    fn a_record_reads_the_sign_in_under_its_own_lock() {
        let o = Arc::new(Observed::default());
        let now = Arc::new(AtomicU64::new(1));
        let late = seen("a", "work_claim", json!({"id": "w-1"}), 1, 1);
        {
            let (o2, now2) = (o.clone(), now.clone());
            *o.before_lock.lock().unwrap() = Some(Box::new(move || {
                // Another sign-in, and its record, while this one waits for the lock
                now2.store(2, Ordering::SeqCst);
                let n = now2.clone();
                o2.record(seen("b", "work_comment", json!({"id": "w-2"}), 2, 3), &ok(), move || n.load(Ordering::SeqCst));
            }));
        }
        let n = now.clone();
        o.record(late, &ok(), move || n.load(Ordering::SeqCst));
        let snap = o.snapshot(|| 2);
        assert_eq!(snap.items.keys().map(|(_, id)| id.as_str()).collect::<Vec<_>>(), vec!["w-2"]);
        assert_eq!(o.dropped(), 1);
        assert!(o.snapshot(|| 1).items.is_empty());
    }

    #[test]
    fn a_created_item_is_named_by_memorys_answer_in_the_strict_form_only() {
        let o = Observed::default();
        let create = seen("s", "work_create", json!({"project": "demo", "title": "t"}), 1, 1);
        let answered = |id: Value| json!({"id": 1, "result": {"content": [], "structuredContent": {"item": {"id": id}}, "isError": false}});
        for bad in [json!("w-1; rm"), json!(5), json!(null), json!("W-1")] {
            o.record(create.clone(), &answered(bad), || 1);
        }
        o.record(create.clone(), &ok(), || 1);
        assert!(o.snapshot(|| 1).items.is_empty());
        assert_eq!(o.dropped(), 5);
        o.record(create, &answered(json!("w-70")), || 1);
        assert_eq!(item(&o, 1, "demo", "w-70").unwrap().verb, "create");
    }

    #[test]
    fn another_sign_in_drops_all_that_was_kept_and_the_bound_drops_the_earliest_sent() {
        let o = Observed::default();
        for n in 1..=MAX_ITEMS + 1 {
            o.record(seen(&format!("s{n}"), "work_comment", json!({"id": format!("w-{n}")}), 1, n as u64), &ok(), || 1);
        }
        let snap = o.snapshot(|| 1);
        assert_eq!(snap.items.len(), MAX_ITEMS);
        assert!(!snap.items.contains_key(&("main".to_string(), "w-1".to_string())));
        o.record(seen("s", "work_comment", json!({"id": "w-5"}), 2, 9), &ok(), || 2);
        assert!(o.snapshot(|| 1).items.is_empty());
        assert_eq!(o.snapshot(|| 2).items.len(), 1);
        assert_eq!(o.stats(), json!({"items": 1, "dropped": 0}));
    }

    /// Review r4, P3-3: a call on a project with a credential's shape is
    /// not kept: the check of a declared ref (`refs::ok`), made once the
    /// item is known, a created one's too. Nothing is counted
    #[test]
    fn a_project_shaped_like_a_credential_is_not_kept() {
        let o = Observed::default();
        let token = crate::refs::tests::token_shaped();
        o.record(seen("a", "work_claim", json!({"project": token, "id": "w-1"}), 1, 1), &ok(), || 1);
        let created = json!({"id": 1, "result": {"content": [], "structuredContent": {"item": {"id": "w-2"}}, "isError": false}});
        o.record(seen("a", "work_create", json!({"project": token, "title": "t"}), 1, 2), &created, || 1);
        assert!(o.snapshot(|| 1).items.is_empty());
        assert_eq!(o.stats(), json!({"items": 0, "dropped": 0}));
        o.record(seen("a", "work_claim", json!({"project": "demo", "id": "w-1"}), 1, 3), &ok(), || 1);
        assert_eq!(o.stats(), json!({"items": 1, "dropped": 0}));
    }

    #[test]
    fn a_busy_lock_drops_the_record_and_never_waits() {
        let o = Observed::default();
        let one = seen("s", "work_claim", json!({"id": "w-1"}), 1, 1);
        let held = o.inner.lock().unwrap();
        o.record(one.clone(), &ok(), || 1);
        drop(held);
        assert_eq!(o.dropped(), 1);
        assert!(o.snapshot(|| 1).items.is_empty());
        o.record(one, &ok(), || 1);
        assert_eq!(o.snapshot(|| 1).items.len(), 1);
    }

    #[test]
    fn the_pane_gets_the_last_call_and_the_named_sessions_of_its_own_sign_in_only() {
        let o = Observed::default();
        o.record(seen("old", "work_claim", json!({"project": "demo", "id": "w-1"}), 1, 1), &ok(), || 1);
        o.record(seen("d", "work_comment", json!({"project": "demo", "id": "w-4"}), 1, 2), &ok(), || 1);
        o.record(seen("x", "work_comment", json!({"project": "other", "id": "w-2"}), 1, 3), &ok(), || 1);
        let snap = o.snapshot(|| 1);
        let names = BTreeMap::from([("a".to_string(), "lead".to_string()), ("e".to_string(), "validator".to_string())]);
        let named = BTreeMap::from([("demo/w-5".to_string(), vec!["e".to_string()]), ("other/w-1".to_string(), vec!["x".to_string()])]);
        let current_of = BTreeMap::from([("old".to_string(), "a".to_string())]);
        let answer = |sign_in: String| json!({
            "state": "ok", "project": "demo", "signIn": sign_in,
            "items": [{"id": "w-1"}, {"id": "w-2"}, {"id": "w-4"}, {"id": "w-5"}],
            "blocked": [{"id": "w-1", "claim": {"holder": "Agent MCR (mac)", "since": 1, "until": 99}}],
        });
        let mut mine = answer(snap.sign_in.clone());
        assert!(join(&mut mine, &snap, &named, &BTreeMap::new(), &names, &current_of));
        let bound = &mine["bound"];
        // The restarted session is named as it is now; never a holder
        assert_eq!(bound["w-1"], json!({"last": {"session": "a", "name": "lead", "verb": "claim", "at": 10}}));
        assert_eq!(bound["w-4"]["last"]["verb"], "comment");
        assert_eq!(bound["w-5"], json!({"named": [{"session": "e", "name": "validator"}]}));
        // Another project's call and ref are not this one's
        assert!(bound["w-2"].is_null());
        assert_eq!(bound.as_object().unwrap().len(), 3);
        // An answer of another sign-in than the snapshot's is refused whole: the caller gives no rows
        let mut theirs = answer(crate::work::identity(2));
        assert!(!join(&mut theirs, &snap, &named, &BTreeMap::new(), &names, &current_of));
        assert!(theirs.get("bound").is_none());
        // A state other than ok is left as it is
        let mut away = json!({"state": "changed", "project": "demo", "signIn": snap.sign_in});
        assert!(join(&mut away, &snap, &named, &BTreeMap::new(), &names, &current_of));
        assert!(away["bound"].is_null());
    }
}
