//! The Work pane's reads (MCR-426): one work-graph project of teob memory,
//! read for the app through the service's own sign-in (`Memory::read_for_app`).
//! Read only: no tool that writes is ever called from here.
//!
//! `read` asks `work_list` (every item, open and closed) and `work_blocked`
//! (each open item that is not ready, with what it waits for and who holds
//! it) side by side, within the control client's ten seconds. The two answers
//! carry every item's full body today (MEM-753): only the fields a row shows
//! go on to the app (`ROW`, `slim`), closed items only from the last seven
//! days, and the answer is kept `FRESH` per sign-in, memory and project, so a
//! pane that polls asks the memory service at most twice a minute. `item`
//! reads one item with `work_show` when the person opens its row, not kept.
//!
//! What memory returns is data: plain text for the page, never a command, a
//! link or a click. Every string is cut to a bound, every list too.

use crate::memory::{Fail, Memory, DEFAULT_MEMORY};
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an answer is shown again without asking the memory service
const FRESH: Duration = Duration::from_secs(30);
/// Each read is answered inside the control client's ten seconds (`FOR_THE_APP` in memory.rs)
const WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 7 });
/// Closed items are shown for this long after they closed
const CLOSED_FOR_MS: u64 = 7 * 24 * 3600 * 1000;
/// The most items one list asks for; memory says how many more matched (`omitted`)
const MAX_ITEMS: u64 = 1000;
/// The most answers kept at once (memories and projects the person typed)
const KEPT: usize = 16;
/// What a row shows of an item; a body never goes to the app with the list
const ROW: [&str; 8] = ["id", "title", "kind", "status", "disposition", "source", "outcome", "superseded_by"];
const TEXT_MAX: usize = 500;
const LABELS_MAX: usize = 40;
const BODY_MAX: usize = 64 * 1024;
const COMMENT_MAX: usize = 8 * 1024;
const COMMENTS_MAX: usize = 100;
const LINKS_MAX: usize = 200;

/// The answers read for the app, by sign-in, memory and project
pub struct Cache {
    kept: Mutex<Vec<Kept>>,
    /// How long an answer is fresh, ms (`FRESH`; tests shorten it)
    fresh: AtomicU64,
}

impl Default for Cache {
    fn default() -> Self {
        Self { kept: Mutex::new(Vec::new()), fresh: AtomicU64::new(FRESH.as_millis() as u64) }
    }
}

struct Kept {
    sign_in: u64,
    memory: String,
    project: String,
    at: Instant,
    answer: Value,
}

impl Cache {
    fn get(&self, sign_in: u64, memory: &str, project: &str) -> Option<Value> {
        let fresh = Duration::from_millis(self.fresh.load(Ordering::Relaxed));
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.iter().find(|k| k.sign_in == sign_in && k.memory == memory && k.project == project && k.at.elapsed() < fresh).map(|k| k.answer.clone())
    }
    fn put(&self, sign_in: u64, memory: &str, project: &str, answer: &Value) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        // Only this sign-in's answers stay: a new sign-in may reach other memories
        kept.retain(|k| k.sign_in == sign_in && !(k.memory == memory && k.project == project));
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push(Kept { sign_in, memory: memory.to_string(), project: project.to_string(), at: Instant::now(), answer: answer.clone() });
    }
}

/// A memory, project or item name as the work tools take it: letters, digits
/// and `. _ -`, starting with a letter or a digit, at most 64; a memory may be
/// `class/id`. Anything else is refused before memory is asked.
fn name_ok(name: &str, slash: bool) -> bool {
    let part = |p: &str| !p.is_empty() && p.len() <= 64 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) && p.as_bytes()[0].is_ascii_alphanumeric();
    match name.split_once('/') {
        Some((class, id)) if slash => part(class) && part(id),
        Some(_) => false,
        None => part(name),
    }
}

fn names(req: &Value) -> Result<(String, String), String> {
    let memory = req["memory"].as_str().map(str::trim).filter(|m| !m.is_empty()).unwrap_or(DEFAULT_MEMORY);
    let project = req["project"].as_str().map(str::trim).unwrap_or("");
    if !name_ok(memory, true) {
        return Err("A memory's name has letters, digits and . _ - only, as class or class/id".into());
    }
    if !name_ok(project, false) {
        return Err("A project's name has letters, digits and . _ - only, at most 64".into());
    }
    Ok((memory.to_string(), project.to_string()))
}

/// The pane's answer when memory cannot be asked at all: a state, not an error
fn away(fail: &Fail, memory: &str, project: &str) -> Option<Value> {
    let state = match fail {
        Fail::Off => "off",
        Fail::NotConnected => "not_connected",
        Fail::SignedOut => "signed_out",
        _ => return None,
    };
    Some(json!({"state": state, "memory": memory, "project": project}))
}

/// Why a read failed, for the pane: memory's own words are data, cut short
fn failed(what: &str, fail: Fail) -> String {
    format!("{what}: {}", cut(&fail.text(), TEXT_MAX))
}

/// The structured part of a tool result, or why there is none
fn structured(result: Value, tool: &str) -> Result<Value, String> {
    if result["isError"] == true {
        let said: Vec<&str> = result["content"].as_array().map(|c| c.iter().filter_map(|p| p["text"].as_str()).collect()).unwrap_or_default();
        return Err(format!("Memory refused {tool}: {}", cut(&said.join(" "), TEXT_MAX)));
    }
    match result.get("structuredContent") {
        Some(content @ Value::Object(_)) => Ok(content.clone()),
        _ => Err(format!("Memory answered {tool} in a shape this version does not read")),
    }
}

/// At most `max` characters of `text`, with an ellipsis where it was cut
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

fn text(value: &Value, max: usize) -> Value {
    value.as_str().map(|t| json!(cut(t, max))).unwrap_or(Value::Null)
}

/// Milliseconds since 1970 of an RFC 3339 instant, as the work graph writes them
fn ms(value: &Value) -> Value {
    value.as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).and_then(|t| u64::try_from(t.timestamp_millis()).ok()).map(Value::from).unwrap_or(Value::Null)
}

/// What a row shows of an item: never its body or its close reason
fn slim(item: &Value) -> Value {
    let mut row = Map::new();
    for field in ROW {
        let value = text(&item[field], TEXT_MAX);
        if !value.is_null() {
            row.insert(field.to_string(), value);
        }
    }
    row.insert("priority".into(), item["priority"].as_i64().map(Value::from).unwrap_or(Value::Null));
    let labels: Vec<Value> = item["labels"].as_array().map(|l| l.iter().take(LABELS_MAX).map(|l| text(l, 120)).filter(|l| !l.is_null()).collect()).unwrap_or_default();
    row.insert("labels".into(), Value::Array(labels));
    row.insert("created".into(), ms(&item["createdAt"]));
    row.insert("closed".into(), ms(&item["closedAt"]));
    Value::Object(row)
}

/// A claim as the work graph writes it (`holder`, `since`, `until`)
fn claim(lease: &Value) -> Value {
    if !lease.is_object() {
        return Value::Null;
    }
    json!({"holder": text(&lease["holder"], TEXT_MAX), "since": ms(&lease["since"]), "until": ms(&lease["until"])})
}

fn ids(list: &Value) -> Vec<Value> {
    list.as_array().map(|l| l.iter().take(LINKS_MAX).map(|i| text(i, 120)).filter(|i| !i.is_null()).collect()).unwrap_or_default()
}

/// Why an open item is not ready: what it waits for, who holds it, its gates
fn why_not_ready(blocked: &Value) -> Value {
    let item = &blocked["item"];
    let gates: Vec<Value> = blocked["gates"].as_array().map(|g| g.iter().take(LINKS_MAX).map(|g| json!({"id": text(&g["id"], 120), "type": text(&g["condition"]["type"], 40), "deadline": ms(&g["deadline"])})).collect()).unwrap_or_default();
    let failed: Vec<Value> = blocked["failed"].as_array().map(|f| f.iter().take(LINKS_MAX).map(|f| text(f, TEXT_MAX)).filter(|f| !f.is_null()).collect()).unwrap_or_default();
    json!({
        "id": text(&item["id"], 120),
        "parked": item["disposition"] == "parked",
        "waitingFor": ids(&blocked["waitingFor"]),
        "claim": claim(&blocked["claimedBy"]),
        "gates": gates,
        "failed": failed,
    })
}

/// The project for the Work pane: `{state: "ok", items, blocked, ...}`, or the
/// state of a memory that cannot be asked (`off`, `not_connected`,
/// `signed_out`). An error is a read that failed or an answer of another shape.
pub fn read(memory: &Memory, req: &Value) -> Result<Value, String> {
    let (name, project) = names(req)?;
    let sign_in = memory.sign_in_number();
    if let Some(kept) = memory.work.get(sign_in, &name, &project) {
        return Ok(kept);
    }
    let list_args = json!({"memory": name, "project": project, "status": "all", "limit": MAX_ITEMS});
    let blocked_args = json!({"memory": name, "project": project});
    let (list, blocked) = std::thread::scope(|s| {
        let blocked = s.spawn(|| memory.read_for_app("work_blocked", blocked_args, WAIT));
        let list = memory.read_for_app("work_list", list_args, WAIT);
        (list, blocked.join().unwrap_or_else(|_| Err(Fail::Unreachable("the read stopped".into()))))
    });
    let (list, blocked) = match (list, blocked) {
        (Err(fail), _) | (_, Err(fail)) if away(&fail, &name, &project).is_some() => return Ok(away(&fail, &name, &project).unwrap_or_default()),
        (Err(fail), _) => return Err(failed("The project's items could not be read", fail)),
        (_, Err(fail)) => return Err(failed("What the project's items wait for could not be read", fail)),
        (Ok(list), Ok(blocked)) => (structured(list, "work_list")?, structured(blocked, "work_blocked")?),
    };
    let Some(all) = list["items"].as_array() else { return Err("Memory answered work_list without items".into()) };
    let Some(not_ready) = blocked["blocked"].as_array() else { return Err("Memory answered work_blocked without its list".into()) };
    let now = crate::runner::now_ms();
    // Closed items of the last seven days only; the others are counted
    let (mut items, mut closed_earlier) = (Vec::new(), 0u64);
    for item in all {
        let row = slim(item);
        if item["status"] == "closed" && row["closed"].as_u64().is_none_or(|at| now.saturating_sub(at) > CLOSED_FOR_MS) {
            closed_earlier += 1;
        } else {
            items.push(row);
        }
    }
    let answer = json!({
        "state": "ok",
        "memory": name,
        "project": project,
        "readAt": now,
        "items": items,
        "blocked": not_ready.iter().take(MAX_ITEMS as usize).map(why_not_ready).collect::<Vec<_>>(),
        "matched": list["matched"].as_u64().unwrap_or(all.len() as u64),
        "omitted": list["omitted"].as_u64().unwrap_or(0),
        "closedEarlier": closed_earlier,
    });
    memory.work.put(sign_in, &name, &project, &answer);
    Ok(answer)
}

/// One item for the opened row (`work_show`): its body, comments, links and
/// claim, each cut to a bound. Not kept: it is asked when the person opens it.
pub fn item(memory: &Memory, req: &Value) -> Result<Value, String> {
    let (name, project) = names(req)?;
    let id = req["id"].as_str().map(str::trim).unwrap_or("");
    if !name_ok(id, false) {
        return Err("An item's id has letters, digits and . _ - only, such as w-12".into());
    }
    let shown = match memory.read_for_app("work_show", json!({"memory": name, "project": project, "id": id}), WAIT) {
        Err(fail) => return away(&fail, &name, &project).ok_or_else(|| failed("The item could not be read", fail)),
        Ok(result) => structured(result, "work_show")?,
    };
    let raw = &shown["item"];
    if !raw.is_object() {
        return Err("Memory answered work_show without the item".into());
    }
    let mut item = slim(raw);
    item["body"] = text(&raw["body"], BODY_MAX);
    item["closeReason"] = text(&raw["closeReason"], COMMENT_MAX);
    let comments = shown["comments"].as_array().cloned().unwrap_or_default();
    let earlier = comments.len().saturating_sub(COMMENTS_MAX);
    let links: Vec<Value> = shown["links"].as_array().map(|l| l.iter().take(LINKS_MAX).map(|l| json!({"from": text(&l["from"], 120), "kind": text(&l["kind"], 40), "to": text(&l["to"], 120)})).collect()).unwrap_or_default();
    Ok(json!({
        "state": "ok",
        "memory": name,
        "project": project,
        "item": item,
        "claim": claim(&shown["claim"]),
        "waitingFor": ids(&shown["waitingFor"]),
        "links": links,
        // The latest ones; how many earlier ones are not shown
        "comments": comments[earlier..].iter().map(|c| json!({"at": ms(&c["at"]), "by": text(&c["by"], 200), "text": text(&c["text"], COMMENT_MAX)})).collect::<Vec<_>>(),
        "commentsEarlier": earlier,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::tests::Rig;

    fn ok(content: Value) -> Value {
        json!({"content": [{"type": "text", "text": "in words"}], "structuredContent": content, "isError": false})
    }

    fn iso(ms: u64) -> String {
        chrono::DateTime::from_timestamp_millis(ms as i64).unwrap().to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
    }

    const DAY: u64 = 24 * 3600 * 1000;

    /// A project as the work graph answers it: a ready item, one held by a
    /// claim, one waiting, one parked, one closed yesterday and one closed
    /// a month ago, each with a body of 3 KB
    fn project(rig: &Rig) {
        let now = crate::runner::now_ms();
        let body = "b".repeat(3000);
        let item = |id: &str, status: &str, closed: Option<u64>, extra: Value| {
            let mut i = json!({"id": id, "title": format!("Title of {id}"), "kind": "task", "priority": 2, "status": status, "labels": ["harness", "jira:MCR-426"], "source": "jira:MCR-426", "body": body, "closeReason": closed.map(|_| "done, at length"), "createdAt": iso(now - 3 * DAY), "closedAt": closed.map(iso)});
            for (k, v) in extra.as_object().cloned().unwrap_or_default() {
                i[k] = v;
            }
            i
        };
        let items = vec![
            item("w-1", "open", None, json!({})),
            item("w-2", "open", None, json!({})),
            item("w-3", "open", None, json!({})),
            item("w-4", "open", None, json!({"disposition": "parked"})),
            item("w-5", "closed", Some(now - DAY), json!({"outcome": "completed"})),
            item("w-6", "closed", Some(now - 30 * DAY), json!({})),
        ];
        let blocked = json!([
            {"item": items[1], "waitingFor": [], "claimedBy": {"holder": "Claude Code (mcr-426)", "since": iso(now - 3_600_000), "until": iso(now + 1_800_000)}, "gates": [], "failed": []},
            {"item": items[2], "waitingFor": ["w-1"], "claimedBy": null, "gates": [{"id": "w-3:1", "condition": {"type": "Approval", "approvers": []}, "openedAt": iso(now), "deadline": null}], "failed": []},
            {"item": items[3], "waitingFor": [], "claimedBy": null, "gates": [], "failed": []},
        ]);
        rig.answer("work_list", ok(json!({"items": items, "matched": 6, "omitted": 0})));
        rig.answer("work_blocked", ok(json!({"blocked": blocked})));
    }

    fn connected() -> Rig {
        let rig = Rig::new();
        rig.sign_in();
        project(&rig);
        rig
    }

    #[test]
    fn the_project_is_read_from_the_memory_named_with_bodies_left_out() {
        let rig = connected();
        let answer = read(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(answer["state"], "ok", "{answer}");
        // The default memory is named by the service itself: it is added to agents' calls only
        assert_eq!(rig.calls("work_list"), vec![json!({"memory": "mcr-agents", "project": "main", "status": "all", "limit": 1000})]);
        assert_eq!(rig.calls("work_blocked"), vec![json!({"memory": "mcr-agents", "project": "main"})]);
        // Another memory, as typed
        let other = read(&rig.memory, &json!({"project": "main", "memory": "worker/w1"})).unwrap();
        assert_eq!(other["memory"], "worker/w1");
        assert_eq!(rig.calls("work_list")[1]["memory"], "worker/w1");
        // No body and no close reason reach the app; a closed item of a month ago is counted, not sent
        let text = answer.to_string();
        assert!(!text.contains("bbbb") && !text.contains("at length") && !text.contains("body"), "{text}");
        let ids: Vec<&str> = answer["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["w-1", "w-2", "w-3", "w-4", "w-5"]);
        assert_eq!((answer["closedEarlier"].as_u64(), answer["matched"].as_u64(), answer["omitted"].as_u64()), (Some(1), Some(6), Some(0)));
        let row = &answer["items"][4];
        assert_eq!((row["title"].as_str(), row["kind"].as_str(), row["priority"].as_i64(), row["outcome"].as_str()), (Some("Title of w-5"), Some("task"), Some(2), Some("completed")));
        assert_eq!(row["labels"], json!(["harness", "jira:MCR-426"]));
        assert!(row["created"].as_u64().unwrap() < row["closed"].as_u64().unwrap());
        // What each open item that is not ready waits for, and who holds it
        let blocked = answer["blocked"].as_array().unwrap();
        assert_eq!(blocked[0]["claim"]["holder"], "Claude Code (mcr-426)");
        assert!(blocked[0]["claim"]["until"].as_u64().unwrap() > answer["readAt"].as_u64().unwrap());
        assert_eq!(blocked[1]["waitingFor"], json!(["w-1"]));
        assert_eq!(blocked[1]["gates"], json!([{"id": "w-3:1", "type": "Approval", "deadline": null}]));
        assert_eq!((blocked[2]["parked"].as_bool(), blocked[0]["parked"].as_bool()), (Some(true), Some(false)));
        assert!(text.len() < 3000, "{}", text.len());
    }

    #[test]
    fn an_answer_is_kept_thirty_seconds_for_its_sign_in_memory_and_project() {
        let rig = connected();
        let first = read(&rig.memory, &json!({"project": "main"})).unwrap();
        let again = read(&rig.memory, &json!({"project": " main "})).unwrap();
        assert_eq!(first, again);
        assert_eq!((rig.calls("work_list").len(), rig.calls("work_blocked").len()), (1, 1));
        // Another project is asked for
        read(&rig.memory, &json!({"project": "teob-lean"})).unwrap();
        assert_eq!(rig.calls("work_list").len(), 2);
        // A new sign-in asks again: it may reach other memories
        rig.memory.disconnect();
        assert_eq!(read(&rig.memory, &json!({"project": "main"})).unwrap()["state"], "not_connected");
        rig.sign_in();
        read(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(rig.calls("work_list").len(), 3);
        // Once it is no longer fresh, memory is asked again
        rig.memory.work.fresh.store(0, Ordering::Relaxed);
        read(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(rig.calls("work_list").len(), 4);
    }

    #[test]
    fn a_memory_that_is_off_or_not_connected_is_a_state_and_asks_nothing() {
        let rig = Rig::new();
        project(&rig);
        let answer = read(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(answer, json!({"state": "not_connected", "memory": "mcr-agents", "project": "main"}));
        assert_eq!(item(&rig.memory, &json!({"project": "main", "id": "w-1"})).unwrap()["state"], "not_connected");
        rig.memory.switch(false);
        assert_eq!(read(&rig.memory, &json!({"project": "main"})).unwrap()["state"], "off");
        assert!(rig.calls("work_list").is_empty() && rig.calls("work_show").is_empty());
    }

    #[test]
    fn names_that_are_not_names_are_refused_before_memory_is_asked() {
        let rig = connected();
        for req in [json!({}), json!({"project": ""}), json!({"project": "../x"}), json!({"project": "a b"}), json!({"project": "x".repeat(65)}), json!({"project": "-x"}), json!({"project": "main", "memory": "a/b/c"}), json!({"project": "main", "memory": "a/"}), json!({"project": "ü"})] {
            assert!(read(&rig.memory, &req).is_err(), "{req}");
        }
        for id in ["", "w 1", "w-1;x", "../w-1"] {
            assert!(item(&rig.memory, &json!({"project": "main", "id": id})).is_err(), "{id:?}");
        }
        assert!(rig.calls("work_list").is_empty() && rig.calls("work_show").is_empty());
        assert!(name_ok("teob-lean", false) && name_ok("mcr-agents/mcr-mem546-1794777907541", true) && name_ok("w-12", false));
    }

    #[test]
    fn a_failing_remote_is_an_error_and_nothing_is_kept() {
        let rig = connected();
        rig.answer("work_blocked", json!({"content": [{"type": "text", "text": "no such project"}], "isError": true}));
        let error = read(&rig.memory, &json!({"project": "main"})).unwrap_err();
        assert!(error.contains("no such project"), "{error}");
        // An answer of another shape
        rig.answer("work_blocked", json!({"content": [{"type": "text", "text": "17 blocked"}], "isError": false}));
        assert!(read(&rig.memory, &json!({"project": "main"})).unwrap_err().contains("shape"));
        rig.answer("work_blocked", ok(json!({"items": []})));
        assert!(read(&rig.memory, &json!({"project": "main"})).unwrap_err().contains("without its list"));
        // Nothing was kept: once memory answers, it is read
        project(&rig);
        assert_eq!(read(&rig.memory, &json!({"project": "main"})).unwrap()["state"], "ok");
        assert_eq!(rig.calls("work_list").len(), 4);
    }

    #[test]
    fn a_slow_remote_is_an_error_within_the_apps_time() {
        let rig = connected();
        rig.hang(true);
        let start = Instant::now();
        let error = read(&rig.memory, &json!({"project": "main"})).unwrap_err();
        // Both reads share one wait, inside the control client's ten seconds
        assert!(start.elapsed() < WAIT + Duration::from_millis(1500), "{:?}", start.elapsed());
        assert!(error.starts_with("The project's items could not be read") || error.starts_with("What the project's items wait for"), "{error}");
        assert_eq!(rig.memory.status()["state"], "connected");
        rig.hang(false);
    }

    #[test]
    fn an_opened_item_has_its_body_comments_and_links_cut_to_bounds() {
        let rig = connected();
        let now = crate::runner::now_ms();
        let comments: Vec<Value> = (0..120).map(|n| json!({"at": iso(now), "by": "Claude Code", "text": format!("comment {n} {}", "c".repeat(9000))})).collect();
        rig.answer("work_show", ok(json!({
            "item": {"id": "w-12", "title": "Re-entry read", "kind": "task", "priority": 2, "status": "open", "labels": ["jira:MEM-519"], "body": "x".repeat(70_000), "closeReason": null, "createdAt": iso(now)},
            "links": [{"from": "w-12", "kind": "blocks", "to": "w-21"}],
            "waitingFor": ["w-32"],
            "comments": comments,
            "claim": null,
        })));
        let shown = item(&rig.memory, &json!({"project": "main", "id": "w-12"})).unwrap();
        assert_eq!(rig.calls("work_show"), vec![json!({"memory": "mcr-agents", "project": "main", "id": "w-12"})]);
        assert_eq!(shown["item"]["body"].as_str().unwrap().chars().count(), BODY_MAX + 1);
        assert_eq!((shown["comments"].as_array().unwrap().len(), shown["commentsEarlier"].as_u64()), (COMMENTS_MAX, Some(20)));
        assert!(shown["comments"][0]["text"].as_str().unwrap().starts_with("comment 20 "));
        assert_eq!(shown["comments"][0]["text"].as_str().unwrap().chars().count(), COMMENT_MAX + 1);
        assert_eq!(shown["links"], json!([{"from": "w-12", "kind": "blocks", "to": "w-21"}]));
        assert_eq!((shown["waitingFor"].clone(), shown["claim"].clone()), (json!(["w-32"]), Value::Null));
        // Not kept: a second open asks again
        item(&rig.memory, &json!({"project": "main", "id": "w-12"})).unwrap();
        assert_eq!(rig.calls("work_show").len(), 2);
        // An item memory does not know
        rig.answer("work_show", json!({"content": [{"type": "text", "text": "no item w-99"}], "isError": true}));
        assert!(item(&rig.memory, &json!({"project": "main", "id": "w-99"})).unwrap_err().contains("no item w-99"));
    }

    #[test]
    fn text_is_cut_by_characters() {
        assert_eq!(cut("äöü", 2), "äö…");
        assert_eq!(cut("abc", 3), "abc");
        assert_eq!(ms(&json!("2026-12-09T14:18:27.422041Z")), json!(1796825907422u64));
        assert_eq!(ms(&json!("yesterday")), Value::Null);
    }
}
