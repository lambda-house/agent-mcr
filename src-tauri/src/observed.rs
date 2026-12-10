//! Which session works on which work item (MCR-427): the `mcr-memory`
//! passthrough sees every `work_*` call with the session that made it, and
//! this keeps, of the calls that succeeded, the least that says so.
//!
//! Every hosted session calls memory with the one sign-in of the install,
//! so memory names one holder for all of them ("Agent MCR (name)"); this is
//! how the Work pane and the session row tell which session it is.
//!
//! - **Where.** `Harness::memory_mcp`, the passthrough's edge, around
//!   `Memory::handle`, which is unchanged: `Seen::of` looks at the request
//!   before it is handled, `Observed::record` at the reply after it was
//!   written to the agent. Nothing here changes, delays or fails the call or
//!   its reply: a record that cannot be made is dropped and counted.
//! - **What.** Session, project, item, verb, time and the claim's end: no
//!   text, body or comment. Only calls to the agents' memory
//!   (`DEFAULT_MEMORY`, the one the Work pane reads), and only ids of the
//!   strict forms of `refs.rs`; what memory answered is read for success and
//!   for a created item's id, nothing else.
//! - **Under which sign-in.** The sign-in number is read before and after the
//!   call; a call across a change is not recorded. Everything kept is of one
//!   sign-in (`work::identity`: the run of the service and its number), and a
//!   record under another drops it all first. Kept in memory only: a restart
//!   of the service starts a new identity, under which none of it would show.
//! - **Bounded.** At most `MAX_ITEMS` items, the least recently touched go.

use crate::memory::DEFAULT_MEMORY;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, TryLockError};

/// At most this many items are kept per sign-in
pub const MAX_ITEMS: usize = 1000;
/// A claim's length when the call names none, as memory's own default
const CLAIM_MINUTES: u64 = 30;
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
    minutes: u64,
    /// The sign-in number before the call
    sign_in: u64,
}

impl Seen {
    /// The call in `frame` from `me`, when it is one to record: a
    /// `tools/call` with an id of a work tool above, by a hosted session, to
    /// the agents' memory, naming a project and an item of the strict forms.
    /// Anything else is not looked at again
    pub fn of(me: &Result<String, String>, frame: &Value, sign_in: u64) -> Option<Seen> {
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
        let minutes = args.get("minutes").and_then(Value::as_u64).filter(|m| (1..=1440).contains(m)).unwrap_or(CLAIM_MINUTES);
        Some(Seen { session: session.clone(), verb, project: project.to_string(), item, minutes, sign_in })
    }
}

/// The latest claim of an item that this install's sessions made and did not give up since
#[derive(Debug, Clone, PartialEq)]
pub struct Claim {
    pub session: String,
    /// When the call that claimed or renewed it was answered (ms)
    pub at: u64,
    /// When it runs out unless renewed: `at` and the minutes the call asked for
    pub until: u64,
}

/// The latest recorded call on an item
#[derive(Debug, Clone, PartialEq)]
pub struct Act {
    pub session: String,
    pub verb: &'static str,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub claim: Option<Claim>,
    pub last: Act,
    /// When it was last touched, for the bound
    touched: u64,
}

#[derive(Default)]
struct Inner {
    /// The sign-in all of it was recorded under (`work::identity`)
    sign_in: String,
    /// By project and item
    items: BTreeMap<(String, String), Item>,
    /// A counter, for the least recently touched
    tick: u64,
}

/// What the passthrough observed, of one sign-in
#[derive(Default)]
pub struct Observed {
    inner: Mutex<Inner>,
    /// Records that could not be made: the lock was busy, the sign-in changed
    /// during the call, or a created item's id could not be read
    dropped: AtomicU64,
}

impl Observed {
    /// Record `seen` if `reply` says it succeeded and the sign-in is still the
    /// one it started under. Never fails, never waits: a lock that is busy
    /// drops the record and counts it.
    pub fn record(&self, seen: Seen, reply: &Value, sign_in_after: u64, now: u64) {
        let result = &reply["result"];
        // A refusal, of the passthrough or of memory, is no record
        if !result.is_object() || result["isError"] == true {
            return;
        }
        if sign_in_after != seen.sign_in {
            self.drop_one();
            return;
        }
        let item = match seen.item {
            Some(item) => item,
            None => match result["structuredContent"]["item"]["id"].as_str().filter(|id| crate::refs::item_ok(id)) {
                Some(id) => id.to_string(),
                None => {
                    self.drop_one();
                    return;
                }
            },
        };
        let mut inner = match self.inner.try_lock() {
            Ok(inner) => inner,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => {
                self.drop_one();
                return;
            }
        };
        let identity = crate::work::identity(seen.sign_in);
        if inner.sign_in != identity {
            inner.items.clear();
            inner.sign_in = identity;
        }
        inner.tick += 1;
        let touched = inner.tick;
        let last = Act { session: seen.session.clone(), verb: seen.verb, at: now };
        let key = (seen.project, item);
        let entry = inner.items.entry(key).or_insert_with(|| Item { claim: None, last: last.clone(), touched });
        entry.last = last;
        entry.touched = touched;
        match seen.verb {
            "claim" => entry.claim = Some(Claim { session: seen.session, at: now, until: now.saturating_add(seen.minutes * 60_000) }),
            // Memory takes a release from its holder only, and every session is that holder: the claim is gone
            "release" | "close" => entry.claim = None,
            _ => {}
        }
        if inner.items.len() > MAX_ITEMS {
            if let Some(oldest) = inner.items.iter().min_by_key(|(_, i)| i.touched).map(|(k, _)| k.clone()) {
                inner.items.remove(&oldest);
            }
        }
    }

    fn drop_one(&self) {
        self.dropped.fetch_add(1, Ordering::Relaxed);
    }

    /// How many records could not be made
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    fn of_sign_in<T>(&self, sign_in: &str, take: impl FnOnce(&Inner) -> T) -> Option<T> {
        let inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (inner.sign_in == sign_in).then(|| take(&inner))
    }

    /// What was recorded of `project`'s items under `sign_in`, by item
    pub fn project(&self, sign_in: &str, project: &str) -> BTreeMap<String, Item> {
        self.of_sign_in(sign_in, |inner| inner.items.iter().filter(|((p, _), _)| p == project).map(|((_, id), item)| (id.clone(), item.clone())).collect()).unwrap_or_default()
    }

    /// The items each session holds under `sign_in` (`<project>/<item>`, as a
    /// ref): claimed, not given up since, and not run out by `now`
    pub fn held(&self, sign_in: &str, now: u64) -> BTreeMap<String, Vec<String>> {
        self.of_sign_in(sign_in, |inner| {
            let mut held: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for ((project, id), item) in &inner.items {
                if let Some(claim) = item.claim.as_ref().filter(|c| c.until > now) {
                    held.entry(claim.session.clone()).or_default().push(format!("{project}/{id}"));
                }
            }
            held
        })
        .unwrap_or_default()
    }

    /// A session restarted under a new id (`restart_launch`): what it did is the new one's
    pub fn moved(&self, from: &str, to: &str) {
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for item in inner.items.values_mut() {
            if item.last.session == from {
                item.last.session = to.to_string();
            }
            if let Some(claim) = item.claim.as_mut().filter(|c| c.session == from) {
                claim.session = to.to_string();
            }
        }
    }

    /// The counts, for the service's stats
    pub fn stats(&self) -> Value {
        let inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        json!({"items": inner.items.len(), "dropped": self.dropped()})
    }
}

/// How far a recorded claim may be older than memory's `since` and still be
/// the claim memory shows: the two clocks are not the same
pub const CLOCKS_APART_MS: u64 = 60_000;

/// The Work pane's join (MCR-427), for one read of a project (`work::read`'s
/// answer, `state: ok`): per item it lists, `bound.<id>` with
/// - `holder`: this install's session behind memory's live claim: a recorded
///   claim not given up since, not run out, and not older than the claim
///   memory shows (`CLOCKS_APART_MS`); else none, and the row shows the
///   holder memory gives, as from another install;
/// - `last`: the latest recorded call on it, by which session, what and when;
/// - `named`: the sessions whose refs name it (`<project>/<id>`).
///
/// `recorded` is what was observed under the answer's own sign-in; session
/// ids are shown with the names in `names`. Only items of the answer, and
/// nothing of memory's but the claim's `since`, is looked at
pub fn join(answer: &mut Value, recorded: &BTreeMap<String, Item>, named: &BTreeMap<String, Vec<String>>, names: &BTreeMap<String, String>, now: u64) {
    if answer["state"] != "ok" {
        return;
    }
    let project = answer["project"].as_str().unwrap_or("").to_string();
    let who = |session: &str| json!({"session": session, "name": names.get(session).cloned().unwrap_or_default()});
    let since: BTreeMap<&str, u64> = answer["blocked"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| Some((b["id"].as_str()?, b["claim"]["since"].as_u64()?)))
        .collect();
    let mut bound = serde_json::Map::new();
    for id in answer["items"].as_array().into_iter().flatten().filter_map(|i| i["id"].as_str()) {
        let mut entry = serde_json::Map::new();
        if let Some(item) = recorded.get(id) {
            let holder = item.claim.as_ref().filter(|c| c.until > now && since.get(id).is_some_and(|s| c.at.saturating_add(CLOCKS_APART_MS) >= *s));
            if let Some(claim) = holder {
                entry.insert("holder".into(), who(&claim.session));
            }
            let mut last = who(&item.last.session);
            last["verb"] = json!(item.last.verb);
            last["at"] = json!(item.last.at);
            entry.insert("last".into(), last);
        }
        if let Some(sessions) = named.get(&format!("{project}/{id}")) {
            entry.insert("named".into(), json!(sessions.iter().map(|s| who(s)).collect::<Vec<_>>()));
        }
        if !entry.is_empty() {
            bound.insert(id.to_string(), Value::Object(entry));
        }
    }
    answer["bound"] = Value::Object(bound);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}})
    }

    fn ok() -> Value {
        json!({"jsonrpc": "2.0", "id": 1, "result": {"content": [{"type": "text", "text": "done"}], "isError": false}})
    }

    #[test]
    fn only_a_work_write_of_a_session_to_the_agents_memory_with_strict_names_is_looked_at() {
        let me = Ok("s1".to_string());
        let seen = Seen::of(&me, &call("work_claim", json!({"project": "demo", "id": "w-3", "minutes": 90})), 7).unwrap();
        assert_eq!(seen, Seen { session: "s1".into(), verb: "claim", project: "demo".into(), item: Some("w-3".into()), minutes: 90, sign_in: 7 });
        // Memory's defaults: project main, a claim of 30 minutes; memory named as the default or not at all
        let seen = Seen::of(&me, &call("work_claim", json!({"id": "w-3", "memory": "mcr-agents", "minutes": 0})), 7).unwrap();
        assert_eq!((seen.project.as_str(), seen.minutes), ("main", 30));
        assert_eq!(Seen::of(&me, &call("work_claim", json!({"id": "w-3", "release": true})), 7).unwrap().verb, "release");
        assert_eq!(Seen::of(&me, &call("work_create", json!({"title": "x"})), 7).unwrap().item, None);
        for (name, verb) in [("work_close", "close"), ("work_comment", "comment"), ("work_update", "update")] {
            assert_eq!(Seen::of(&me, &call(name, json!({"id": "w-1", "memory": null, "project": null})), 7).unwrap().verb, verb);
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
            assert_eq!(Seen::of(&me, &frame, 7), None, "{frame}");
        }
        assert_eq!(Seen::of(&Err("no session".into()), &call("work_claim", json!({"id": "w-1"})), 7), None);
    }

    #[test]
    fn a_success_is_recorded_and_a_refusal_or_a_change_of_sign_in_is_not() {
        let o = Observed::default();
        let me = Ok("s1".to_string());
        let claim = Seen::of(&me, &call("work_claim", json!({"project": "demo", "id": "w-3", "minutes": 10})), 4).unwrap();
        let signed = crate::work::identity(4);
        // Refused by memory, by the passthrough, or as a JSON-RPC error: nothing, and nothing dropped
        for refused in [json!({"id": 1, "result": {"content": [], "isError": true}}), json!({"id": 1, "error": {"code": -32000, "message": "no"}})] {
            o.record(claim.clone(), &refused, 4, 1_000);
        }
        assert!(o.project(&signed, "demo").is_empty() && o.dropped() == 0);
        // Across a sign-in change: dropped, counted
        o.record(claim.clone(), &ok(), 5, 1_000);
        assert!(o.project(&signed, "demo").is_empty() && o.dropped() == 1);
        o.record(claim, &ok(), 4, 1_000);
        let item = &o.project(&signed, "demo")["w-3"];
        assert_eq!(item.claim, Some(Claim { session: "s1".into(), at: 1_000, until: 601_000 }));
        assert_eq!((item.last.session.as_str(), item.last.verb), ("s1", "claim"));
        assert_eq!(o.held(&signed, 2_000), BTreeMap::from([("s1".to_string(), vec!["demo/w-3".to_string()])]));
        // Run out by its own end
        assert!(o.held(&signed, 601_000).is_empty());
        // Nothing of it under another sign-in
        assert!(o.project(&crate::work::identity(5), "demo").is_empty() && o.held(&crate::work::identity(5), 2_000).is_empty());
    }

    #[test]
    fn a_comment_keeps_the_claim_and_a_release_or_close_ends_it() {
        let o = Observed::default();
        let signed = crate::work::identity(1);
        let step = |session: &str, name: &str, args: Value, at: u64| o.record(Seen::of(&Ok(session.to_string()), &call(name, args), 1).unwrap(), &ok(), 1, at);
        step("a", "work_claim", json!({"id": "w-1"}), 10);
        step("a", "work_comment", json!({"id": "w-1", "text": "found it"}), 20);
        let item = &o.project(&signed, "main")["w-1"];
        assert_eq!((item.claim.as_ref().unwrap().session.as_str(), item.last.verb), ("a", "comment"));
        step("a", "work_claim", json!({"id": "w-1", "release": true}), 30);
        assert_eq!(o.project(&signed, "main")["w-1"].claim, None);
        step("b", "work_claim", json!({"id": "w-1"}), 40);
        step("b", "work_close", json!({"id": "w-1", "reason": "done"}), 50);
        let item = &o.project(&signed, "main")["w-1"];
        assert_eq!((item.claim.clone(), item.last.session.as_str(), item.last.verb), (None, "b", "close"));
    }

    #[test]
    fn a_created_item_is_named_by_memorys_answer_in_the_strict_form_only() {
        let o = Observed::default();
        let signed = crate::work::identity(1);
        let create = Seen::of(&Ok("s".to_string()), &call("work_create", json!({"project": "demo", "title": "t"})), 1).unwrap();
        let answered = |id: Value| json!({"id": 1, "result": {"content": [], "structuredContent": {"item": {"id": id}}, "isError": false}});
        for bad in [json!("w-1; rm"), json!(5), json!(null), json!("W-1")] {
            o.record(create.clone(), &answered(bad), 1, 1);
        }
        o.record(create.clone(), &ok(), 1, 1);
        assert!(o.project(&signed, "demo").is_empty());
        assert_eq!(o.dropped(), 5);
        o.record(create, &answered(json!("w-70")), 1, 2);
        assert_eq!(o.project(&signed, "demo")["w-70"].last.verb, "create");
    }

    #[test]
    fn another_sign_in_drops_all_that_was_kept_and_the_bound_drops_the_least_recent() {
        let o = Observed::default();
        let step = |id: String, sign_in: u64, at: u64| o.record(Seen::of(&Ok("s".to_string()), &call("work_comment", json!({"id": id})), sign_in).unwrap(), &ok(), sign_in, at);
        for n in 1..=MAX_ITEMS + 1 {
            step(format!("w-{n}"), 1, n as u64);
        }
        let kept = o.project(&crate::work::identity(1), "main");
        assert_eq!(kept.len(), MAX_ITEMS);
        assert!(!kept.contains_key("w-1") && kept.contains_key("w-2") && kept.contains_key(&format!("w-{}", MAX_ITEMS + 1)));
        step("w-5".into(), 2, 9);
        assert!(o.project(&crate::work::identity(1), "main").is_empty());
        assert_eq!(o.project(&crate::work::identity(2), "main").len(), 1);
    }

    #[test]
    fn a_busy_lock_drops_the_record_and_never_waits() {
        let o = Observed::default();
        let seen = Seen::of(&Ok("s".to_string()), &call("work_claim", json!({"id": "w-1"})), 1).unwrap();
        let held = o.inner.lock().unwrap();
        let started = std::time::Instant::now();
        o.record(seen.clone(), &ok(), 1, 1);
        assert!(started.elapsed() < std::time::Duration::from_millis(50));
        drop(held);
        assert_eq!(o.dropped(), 1);
        assert!(o.project(&crate::work::identity(1), "main").is_empty());
        o.record(seen, &ok(), 1, 1);
        assert_eq!(o.project(&crate::work::identity(1), "main").len(), 1);
    }

    #[test]
    fn a_restarted_session_keeps_what_it_did_under_its_new_id() {
        let o = Observed::default();
        let signed = crate::work::identity(1);
        o.record(Seen::of(&Ok("old".to_string()), &call("work_claim", json!({"id": "w-1"})), 1).unwrap(), &ok(), 1, 1);
        o.record(Seen::of(&Ok("other".to_string()), &call("work_comment", json!({"id": "w-2"})), 1).unwrap(), &ok(), 1, 1);
        o.moved("old", "new");
        let kept = o.project(&signed, "main");
        assert_eq!((kept["w-1"].claim.as_ref().unwrap().session.as_str(), kept["w-1"].last.session.as_str()), ("new", "new"));
        assert_eq!(kept["w-2"].last.session, "other");
        assert_eq!(o.held(&signed, 2).keys().collect::<Vec<_>>(), vec!["new"]);
    }

    #[test]
    fn the_pane_names_the_session_behind_memorys_claim_only_when_the_record_matches_it() {
        let o = Observed::default();
        let signed = crate::work::identity(1);
        let step = |session: &str, name: &str, args: Value, at: u64| o.record(Seen::of(&Ok(session.to_string()), &call(name, args), 1).unwrap(), &ok(), 1, at);
        let now = 10_000_000;
        step("a", "work_claim", json!({"project": "demo", "id": "w-1"}), now - 1_000);
        step("b", "work_claim", json!({"project": "demo", "id": "w-2"}), now - 3_000_000);
        step("c", "work_claim", json!({"project": "demo", "id": "w-3"}), now - 120_000);
        step("d", "work_comment", json!({"project": "demo", "id": "w-4"}), now - 5);
        let mut answer = json!({
            "state": "ok", "project": "demo", "signIn": signed,
            "items": [{"id": "w-1"}, {"id": "w-2"}, {"id": "w-3"}, {"id": "w-4"}, {"id": "w-5"}],
            "blocked": [
                {"id": "w-1", "claim": {"holder": "Agent MCR (mac)", "since": now - 1_000 + 30_000, "until": now + 60_000}},
                // Our claim ran out long ago: whoever holds it now is not ours
                {"id": "w-2", "claim": {"holder": "Agent MCR (other)", "since": now - 10_000, "until": now + 60_000}},
                // Memory's claim began well after ours: another install took it
                {"id": "w-3", "claim": {"holder": "Agent MCR (other)", "since": now - 10_000, "until": now + 60_000}},
            ],
        });
        let names = BTreeMap::from([("a".to_string(), "lead".to_string()), ("e".to_string(), "validator".to_string())]);
        let named = BTreeMap::from([("demo/w-5".to_string(), vec!["e".to_string()]), ("other/w-1".to_string(), vec!["x".to_string()])]);
        join(&mut answer, &o.project(&signed, "demo"), &named, &names, now);
        let bound = &answer["bound"];
        assert_eq!(bound["w-1"]["holder"], json!({"session": "a", "name": "lead"}));
        assert!(bound["w-2"]["holder"].is_null() && bound["w-3"]["holder"].is_null());
        assert_eq!(bound["w-2"]["last"]["session"], "b");
        // Memory shows no claim: nobody is named as its holder
        assert!(bound["w-4"]["holder"].is_null());
        assert_eq!((bound["w-4"]["last"]["verb"].as_str(), bound["w-4"]["last"]["at"].as_u64()), (Some("comment"), Some(now - 5)));
        assert_eq!(bound["w-5"]["named"], json!([{"session": "e", "name": "validator"}]));
        assert_eq!(bound.as_object().unwrap().len(), 5);
        // Another project's ref is not this one's
        assert!(bound["w-1"]["named"].is_null());
        // A state other than ok is left as it is
        let mut away = json!({"state": "changed", "project": "demo"});
        join(&mut away, &o.project(&signed, "demo"), &named, &names, now);
        assert!(away["bound"].is_null());
    }
}
