//! The Work pane reads one work graph and connected delivery records (MCR-798),
//! read for the app through the service's own sign-in (`Memory::read_for_app_under`).
//! Read only: no tool that writes is ever called from here.
//!
//! The memory is the service's own choice, `DEFAULT_MEMORY`: the page names
//! a board project or an allowed delivery class or entity within that memory.
//! `read` asks `work_list` (every item, open and closed), then `work_blocked`
//! (each open item that is not ready, with what it waits for and who holds
//! it), both within one wait inside the control client's ten seconds. The
//! app's reads ask memory one at a time (`Cache::one_read`): a read that comes
//! while another asks waits for it and takes what it kept. The two answers
//! carry every item's full body today (MEM-753): only the fields a row shows
//! go on to the app (`ROW`, `slim`), closed items only from the last seven
//! days. An answer that does not have the work graph's shape is refused
//! whole (`checked`), never shown in part. The answer is kept `FRESH` per
//! sign-in and project, a failure `AFTER_FAIL`, so a pane that polls asks the
//! memory service at most twice a minute. The page names the sign-in it chose
//! the project under (`signIn` of an earlier answer: this run of the service
//! and its sign-in number); under another, and for a read across a change of
//! sign-in, the answer is `changed`, memory is asked nothing more and the page
//! drops the project (WorkPane.tsx). `item` reads one item with `work_show`
//! when the person opens its row, under its rows' sign-in only, not kept.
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
/// How long a failed read is said again without asking (a pane polls; a slow
/// service is not asked again while it is still slow)
const AFTER_FAIL: Duration = Duration::from_secs(10);
/// Each read is answered inside the control client's ten seconds
/// (`runner::CONTROL_WAIT`), connections included: no request to memory starts
/// after `WAIT`, and none is waited for after it (`RemoteMcp::signed_under`, `within`)
pub(crate) const WAIT: Duration = if cfg!(test) { Duration::from_secs(2) } else { WAIT_LIVE };
const WAIT_LIVE: Duration = Duration::from_secs(5);
/// Closed items are shown for this long after they closed
const CLOSED_FOR_MS: u64 = 7 * 24 * 3600 * 1000;
/// The most items one list asks for and takes; memory says how many more matched (`omitted`)
const MAX_ITEMS: usize = 1000;
/// The most answers kept at once (projects the person typed)
const KEPT: usize = 16;
/// What a row shows of an item; a body never goes to the app with the list
const ROW: [&str; 8] = ["id", "title", "kind", "status", "disposition", "source", "outcome", "superseded_by"];
/// The gate kinds of the work graph (`GateCondition`); an answer with another is refused
const GATES: [&str; 4] = ["Webhook", "Timer", "Approval", "Poll"];
const TEXT_MAX: usize = 500;
const LABELS_MAX: usize = 40;
const BODY_MAX: usize = 64 * 1024;
const COMMENT_MAX: usize = 8 * 1024;
const COMMENTS_MAX: usize = 100;
const LINKS_MAX: usize = 200;
/// The most bytes of rows and reasons one answer takes to the app (and the
/// cache): rows past it count as omitted. Each remote answer is itself at most
/// `MAX_ANSWER` (4 MB) in memory.rs
const ANSWER_BYTES: usize = 1024 * 1024;

/// The answers read for the app, by sign-in and project
pub struct Cache {
    kept: Mutex<Vec<Kept>>,
    /// Held while the app's reads ask memory: one at a time, so at most one
    /// call, and one token renewal behind it, is under way for the app
    reading: Mutex<()>,
    /// How long an answer is fresh, ms (`FRESH`; tests shorten it)
    fresh: AtomicU64,
    /// How long a failure is said again, ms (`AFTER_FAIL`; tests shorten it)
    after_fail: AtomicU64,
    /// How many reads found the turn taken and wait for it (`one_read`), for the tests to wait on
    #[cfg(test)]
    pub(crate) waiting: AtomicU64,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            kept: Mutex::new(Vec::new()),
            reading: Mutex::new(()),
            fresh: AtomicU64::new(FRESH.as_millis() as u64),
            after_fail: AtomicU64::new(AFTER_FAIL.as_millis() as u64),
            #[cfg(test)]
            waiting: AtomicU64::new(0),
        }
    }
}

struct Kept {
    sign_in: u64,
    project: String,
    at: Instant,
    answer: Result<Value, String>,
}

impl Cache {
    /// The right to ask memory for the app, waited for until `until`
    fn one_read(&self, until: Instant) -> Option<std::sync::MutexGuard<'_, ()>> {
        // Counted once the turn was found taken, until the wait ends
        #[cfg(test)]
        let mut met = false;
        let turn = loop {
            match self.reading.try_lock() {
                Ok(held) => break Some(held),
                Err(std::sync::TryLockError::Poisoned(e)) => break Some(e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) if Instant::now() >= until => break None,
                Err(std::sync::TryLockError::WouldBlock) => {
                    #[cfg(test)]
                    if !met {
                        met = true;
                        self.waiting.fetch_add(1, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(10))
                }
            }
        };
        #[cfg(test)]
        if met {
            self.waiting.fetch_sub(1, Ordering::SeqCst);
        }
        turn
    }
    fn get(&self, sign_in: u64, project: &str) -> Option<Result<Value, String>> {
        let fresh = Duration::from_millis(self.fresh.load(Ordering::Relaxed));
        let after_fail = Duration::from_millis(self.after_fail.load(Ordering::Relaxed));
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.iter()
            .find(|k| k.sign_in == sign_in && k.project == project && k.at.elapsed() < if k.answer.is_ok() { fresh } else { after_fail })
            .map(|k| k.answer.clone())
    }
    fn put(&self, sign_in: u64, project: &str, answer: &Result<Value, String>) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        // Only this sign-in's answers stay
        kept.retain(|k| k.sign_in == sign_in && k.project != project);
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push(Kept { sign_in, project: project.to_string(), at: Instant::now(), answer: answer.clone() });
    }
}

/// A project's name as the work tools take it (teob memory's `ProjectName`:
/// lower-case letters, digits and `. _ -`, starting with a letter or digit,
/// at most 40). Anything else is refused before memory is asked.
pub(crate) fn project_ok(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty() && b.len() <= 40 && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit()) && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(c))
}

/// An item's id: letters, digits and `. _ -`, starting with a letter or digit, at most 64
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.as_bytes()[0].is_ascii_alphanumeric() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The project the page asks for; the memory is the service's own
fn project_of(req: &Value) -> Result<String, String> {
    let project = req["project"].as_str().map(str::trim).unwrap_or("");
    if !project_ok(project) {
        return Err("A project's name has lower-case letters, digits and . _ - only, at most 40".into());
    }
    Ok(project.to_string())
}

/// The pane's answer when memory cannot be asked at all: a state, not an error
fn away(fail: &Fail, project: &str) -> Option<Value> {
    let state = match fail {
        Fail::Off => "off",
        Fail::NotConnected => "not_connected",
        Fail::SignedOut => "signed_out",
        _ => return None,
    };
    Some(json!({"state": state, "memory": DEFAULT_MEMORY, "project": project}))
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

/// At most `max` bytes of `text`, cut before the character that does not fit,
/// with an ellipsis where it was cut (MCR-433)
fn cut_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let at = (0..=max).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
    format!("{}…", &text[..at])
}

fn text(value: &Value, max: usize) -> Value {
    value.as_str().map(|t| json!(cut(t, max))).unwrap_or(Value::Null)
}

/// Milliseconds since 1970 of an RFC 3339 instant, as the work graph writes them
fn ms(value: &Value) -> Value {
    value.as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).and_then(|t| u64::try_from(t.timestamp_millis()).ok()).map(Value::from).unwrap_or(Value::Null)
}

/// The refusal of an answer that does not have the work graph's shape
fn malformed(tool: &str, what: &str) -> String {
    format!("Memory answered {tool} with {what}: this version shows nothing of it")
}

/// An item as the work graph writes it: an object with a usable id and an open or closed status
fn item_checked(item: &Value, tool: &str) -> Result<(), String> {
    let id = item["id"].as_str().filter(|id| id_ok(id)).ok_or_else(|| malformed(tool, "an item without a usable id"))?;
    match item["status"].as_str() {
        Some("open" | "closed") => Ok(()),
        _ => Err(malformed(tool, &format!("{id} in a status this version does not know"))),
    }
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

/// A claim as the work graph writes it (`holder`, `since`, `until`): none, or all three
fn claim(lease: &Value, tool: &str) -> Result<Value, String> {
    if lease.is_null() {
        return Ok(Value::Null);
    }
    let holder = lease["holder"].as_str().filter(|h| !h.trim().is_empty());
    let (since, until) = (ms(&lease["since"]), ms(&lease["until"]));
    if holder.is_none() || since.is_null() || until.is_null() {
        return Err(malformed(tool, "a claim without its holder or its times"));
    }
    Ok(json!({"holder": text(&lease["holder"], TEXT_MAX), "since": since, "until": until}))
}

/// A list of item ids: absent is none; anything but ids is refused
fn ids(list: &Value, tool: &str) -> Result<Vec<Value>, String> {
    if list.is_null() {
        return Ok(Vec::new());
    }
    let all = list.as_array().ok_or_else(|| malformed(tool, "a list of items that is no list"))?;
    if all.len() > LINKS_MAX {
        return Err(malformed(tool, "more than this version shows"));
    }
    all.iter().map(|i| i.as_str().filter(|i| id_ok(i)).map(|i| json!(i)).ok_or_else(|| malformed(tool, "an item id that is none"))).collect()
}

/// Why an open item is not ready: what it waits for, who holds it, its gates
fn why_not_ready(blocked: &Value) -> Result<Value, String> {
    const TOOL: &str = "work_blocked";
    let item = &blocked["item"];
    item_checked(item, TOOL)?;
    // Only an open item is blocked: a closed one here could lend its claim to an open row
    if item["status"] != "open" {
        return Err(malformed(TOOL, "an entry for an item that is not open"));
    }
    let gates = match &blocked["gates"] {
        Value::Null => Vec::new(),
        Value::Array(gates) if gates.len() > LINKS_MAX => return Err(malformed(TOOL, "more than this version shows")),
        Value::Array(gates) => gates
            .iter()
            .map(|g| {
                let id = g["id"].as_str().filter(|id| !id.is_empty()).ok_or_else(|| malformed(TOOL, "a gate without its id"))?;
                let kind = g["condition"]["type"].as_str().filter(|k| !k.trim().is_empty()).ok_or_else(|| malformed(TOOL, "a gate without its kind"))?;
                // A kind this version does not know is refused, never said as another
                if !GATES.contains(&kind) {
                    return Err(malformed(TOOL, "a gate of a kind this version does not know"));
                }
                Ok(json!({"id": cut(id, 120), "type": kind, "deadline": ms(&g["deadline"])}))
            })
            .collect::<Result<Vec<_>, String>>()?,
        _ => return Err(malformed(TOOL, "gates that are no list")),
    };
    let failed = match &blocked["failed"] {
        Value::Null => Vec::new(),
        Value::Array(failed) if failed.len() > LINKS_MAX => return Err(malformed(TOOL, "more than this version shows")),
        Value::Array(failed) => failed.iter().map(|f| f.as_str().map(|f| json!(cut(f, TEXT_MAX))).ok_or_else(|| malformed(TOOL, "a failed gate that is no text"))).collect::<Result<Vec<_>, String>>()?,
        _ => return Err(malformed(TOOL, "failed gates that are no list")),
    };
    Ok(json!({
        "id": item["id"],
        "parked": item["disposition"] == "parked",
        "waitingFor": ids(&blocked["waitingFor"], TOOL)?,
        "claim": claim(&blocked["claimedBy"], TOOL)?,
        "gates": gates,
        "failed": failed,
    }))
}

/// The project for the Work pane: `{state: "ok", items, blocked, ...}`, the
/// state of a memory that cannot be asked (`off`, `not_connected`,
/// `signed_out`), or `changed`: the project was chosen under another sign-in
/// (`signIn`), or the sign-in changed during the read. An error is a read that
/// failed or an answer of another shape.
pub fn read(memory: &Memory, req: &Value) -> Result<Value, String> {
    let project = project_of(req)?;
    // A memory that is off or not connected says so at once, kept answers or not
    if let Err(fail) = memory.app_connected() {
        return away(&fail, &project).ok_or_else(|| failed("The project could not be read", fail));
    }
    let sign_in = memory.sign_in_number();
    // The sign-in the page chose the project under, which it binds a choice to
    // before keeping or reading it (`sign_in_now`). Under another, or none, as
    // from a page that lost it, memory is asked nothing and nothing kept is
    // given: a read is never taken as a fresh choice under the sign-in there
    // is (review 19220 P2, round 8)
    if req["signIn"].as_str() != Some(identity(sign_in).as_str()) {
        return Ok(rows_changed(&project));
    }
    let kept = |sign_in| kept_under(memory, sign_in, &project);
    if let Some(kept) = kept(sign_in) {
        return kept;
    }
    let until = Instant::now() + WAIT;
    let Some(_one) = memory.work.one_read(until) else {
        return Err("Memory is still answering an earlier read: the project shows at the next look".into());
    };
    // The read this one waited for may have kept the answer
    if let Some(kept) = kept(sign_in) {
        return kept;
    }
    // Asked under the sign-in it was looked up under, after the wait: a sign-in
    // since then gets nothing of it (`read_for_app_under`)
    let asked = asked(memory, &project, until, sign_in);
    // Read across a disconnect or another sign-in: not shown and not kept, under
    // either, and said so whatever the read answered
    if memory.sign_in_number() != sign_in {
        return Ok(rows_changed(&project));
    }
    let answer = match asked {
        // Memory that cannot be asked says so at once, every time
        Ok(Err(state)) => return Ok(state),
        Ok(Ok(answer)) => Ok(answer),
        Err(error) => Err(error),
    };
    let answer = answer.map(|mut a| {
        // Which sign-in it was read under, so the page closes what it opened under another
        a["signIn"] = json!(identity(sign_in));
        a
    });
    memory.work.put(sign_in, &project, &answer);
    answer
}

/// What is kept for `sign_in`, given only while that is still the sign-in:
/// a disconnect between reading the number and the lookup shows nothing of it
fn kept_under(memory: &Memory, sign_in: u64, project: &str) -> Option<Result<Value, String>> {
    let kept = memory.work.get(sign_in, project)?;
    Some(if memory.sign_in_number() == sign_in { kept } else { Ok(rows_changed(project)) })
}

/// A call to memory only while some of the read's time is left
fn within(until: Instant, call: impl FnOnce() -> Result<Value, Fail>) -> Result<Value, Fail> {
    if until.saturating_duration_since(Instant::now()).is_zero() {
        return Err(Fail::Unreachable("this read's time ran out before memory was asked again".into()));
    }
    call()
}

/// The sign-in an answer was read under, as the page compares it: this run
/// of the service and its sign-in number. The number starts again at each
/// start of the service, so the run is named too: two accounts on two runs
/// never match
pub(crate) fn identity(sign_in: u64) -> String {
    format!("{}:{sign_in}", RUN.get_or_init(crate::runner::random_id))
}

/// This run of the service, made once per process (`identity`; the service
/// makes it as it opens, MCR-427)
static RUN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Whether this process has made its run yet
#[cfg(test)]
pub(crate) fn run_made() -> bool {
    RUN.get().is_some()
}

/// The sign-in the page binds a project it chooses to, before it keeps or
/// reads it (op `work_sign_in`): this run of the service and its sign-in
/// number, or the state of a memory that cannot be asked. Asks memory nothing
pub fn sign_in_now(memory: &Memory) -> Result<Value, String> {
    if let Err(fail) = memory.app_connected() {
        return away(&fail, "").ok_or_else(|| failed("Memory's sign-in could not be looked up", fail));
    }
    Ok(json!({"state": "ok", "memory": DEFAULT_MEMORY, "signIn": identity(memory.sign_in_number())}))
}

/// The answer for a read or a row under another sign-in than the page's: the
/// page drops the project chosen under its own, its rows and its opened row
pub(crate) fn rows_changed(project: &str) -> Value {
    json!({"state": "changed", "memory": DEFAULT_MEMORY, "project": project})
}

/// The two reads, one after the other, both answered by `until`, and the
/// answer made of them; `Ok(Err(state))` for a memory that cannot be asked
fn asked(memory: &Memory, project: &str, until: Instant, sign_in: u64) -> Result<Result<Value, Value>, String> {
    let list_args = json!({"memory": DEFAULT_MEMORY, "project": project, "status": "all", "limit": MAX_ITEMS});
    let blocked_args = json!({"memory": DEFAULT_MEMORY, "project": project});
    let left = || until.saturating_duration_since(Instant::now());
    let list = within(until, || memory.read_for_app_under("work_list", list_args, left(), sign_in));
    let blocked = match &list {
        Ok(_) => within(until, || memory.read_for_app_under("work_blocked", blocked_args, left(), sign_in)),
        // Not asked once the first read failed
        Err(_) => Ok(Value::Null),
    };
    let (list, blocked) = match (list, blocked) {
        (Err(fail), _) | (_, Err(fail)) if away(&fail, project).is_some() => return Ok(Err(away(&fail, project).unwrap_or_default())),
        (Err(fail), _) => return Err(failed("The project's items could not be read", fail)),
        (_, Err(fail)) => return Err(failed("What the project's items wait for could not be read", fail)),
        (Ok(list), Ok(blocked)) => (structured(list, "work_list")?, structured(blocked, "work_blocked")?),
    };
    let all = list["items"].as_array().ok_or_else(|| malformed("work_list", "no list of items"))?;
    let not_ready = blocked["blocked"].as_array().ok_or_else(|| malformed("work_blocked", "no list"))?;
    // No more than was asked for is taken, whatever came back; the rest counts as omitted
    let (all, beyond) = (&all[..all.len().min(MAX_ITEMS)], all.len().saturating_sub(MAX_ITEMS));
    // Why each open item is not ready is taken whole or not at all: an entry left out would show its row as ready
    if not_ready.len() > MAX_ITEMS {
        return Err(malformed("work_blocked", "more than this version shows"));
    }
    let now = crate::runner::now_ms();
    // Why each open item is not ready, all of it or nothing: a row whose reason
    // were left out would show as ready
    let blocked = not_ready.iter().map(why_not_ready).collect::<Result<Vec<_>, String>>()?;
    // The page keeps one entry for an item: of two, a reason would be left out (MCR-433)
    let mut named = std::collections::HashSet::new();
    if !blocked.iter().all(|b| named.insert(b["id"].as_str())) {
        return Err(malformed("work_blocked", "two entries for one item"));
    }
    let mut bytes: usize = blocked.iter().map(|b| b.to_string().len()).sum();
    if bytes > ANSWER_BYTES {
        return Err(malformed("work_blocked", "more than this version shows"));
    }
    // Closed items of the last seven days only; the others are counted. Rows past the budget count as omitted
    let (mut items, mut closed_earlier, mut beyond) = (Vec::new(), 0u64, beyond);
    for (n, item) in all.iter().enumerate() {
        item_checked(item, "work_list")?;
        let row = slim(item);
        if item["status"] == "closed" && row["closed"].as_u64().is_none_or(|at| now.saturating_sub(at) > CLOSED_FOR_MS) {
            closed_earlier += 1;
            continue;
        }
        bytes += row.to_string().len();
        if bytes > ANSWER_BYTES {
            beyond += all.len() - n;
            break;
        }
        items.push(row);
    }
    Ok(Ok(json!({
        "state": "ok",
        "memory": DEFAULT_MEMORY,
        "project": project,
        "readAt": now,
        "items": items,
        "blocked": blocked,
        "matched": list["matched"].as_u64().unwrap_or(all.len() as u64),
        "omitted": list["omitted"].as_u64().unwrap_or(0).saturating_add(beyond as u64),
        "closedEarlier": closed_earlier,
    })))
}

/// One item for the opened row (`work_show`): its body, comments, links and
/// claim, each cut to a bound; no other field of the item, and no close
/// reason. Not kept: it is asked when the person opens it.
pub fn item(memory: &Memory, req: &Value) -> Result<Value, String> {
    item_until(memory, req, Instant::now() + WAIT)
}

/// The same for a caller that reads several items in the time of one (`WAIT`)
pub(crate) fn item_until(memory: &Memory, req: &Value, until: Instant) -> Result<Value, String> {
    const TOOL: &str = "work_show";
    let project = project_of(req)?;
    let id = req["id"].as_str().map(str::trim).unwrap_or("");
    if !id_ok(id) {
        return Err("An item's id has letters, digits and . _ - only, such as w-12".into());
    }
    let args = json!({"memory": DEFAULT_MEMORY, "project": project, "id": id});
    read_detail(memory, req, &project, TOOL, args, until, |result, sign_in| show_item(&project, id, structured(result, TOOL)?, sign_in))
}

/// Both detail views share the same deadline, serialisation and sign-in checks.
/// `render` gets the tool's result as it came, an `isError` answer included.
fn read_detail(memory: &Memory, req: &Value, project: &str, tool: &str, args: Value, until: Instant, render: impl FnOnce(Value, u64) -> Result<Value, String>) -> Result<Value, String> {
    // A memory that is off or not connected says so, whatever the row was read under
    if let Err(fail) = memory.app_connected() {
        return away(&fail, project).ok_or_else(|| failed("The record could not be read", fail));
    }
    // The sign-in the row was read under (`signIn` of its project): asked under
    // that one only, and nothing memory says, answer or error, is given under another
    let rows_under = req["signIn"].as_str().unwrap_or("");
    let Some(_one) = memory.work.one_read(until) else {
        return Err("Memory is still answering an earlier read: try again".into());
    };
    // Looked at after the wait for the turn, and the call is made under that
    // sign-in only, to its credentials, a renewal's included: one that comes
    // since gets nothing, not even the item's id (`read_for_app_under`)
    let sign_in = memory.sign_in_number();
    if identity(sign_in) != rows_under {
        return Ok(rows_changed(project));
    }
    let answer = within(until, || memory.read_for_app_under(tool, args, until.saturating_duration_since(Instant::now()), sign_in));
    if memory.sign_in_number() != sign_in {
        return Ok(rows_changed(project));
    }
    match answer {
        Err(fail) => away(&fail, project).ok_or_else(|| failed("The record could not be read", fail)),
        Ok(result) => render(result, sign_in),
    }
}

/// MCR-798. The board is per project. A delivery record need not name a
/// project at all, so the four delivery views explicitly span DEFAULT_MEMORY.
fn delivery_fields(class: &str) -> Option<&'static [&'static str]> {
    Some(match class {
        "pull_request" => &["repository", "number", "title", "status", "ci_run", "merge_commit"],
        "commit" => &["sha", "subject", "repository", "branch"],
        "release" => &["version", "environment", "status", "commit", "image", "run", "at"],
        "environment" => &["name", "software", "running", "release", "version"],
        "pipeline" => &["name", "status", "run", "commit", "at"],
        _ => return None,
    })
}

fn delivery_id(id: &str) -> bool {
    id.len() <= 512 && !id.chars().any(char::is_control)
        && id.split_once(':').is_some_and(|(class, key)| delivery_fields(class).is_some() && !key.trim().is_empty())
}

pub fn entries(memory: &Memory, req: &Value) -> Result<Value, String> {
    let project = project_of(req)?;
    let scope = req["scope"].as_str().unwrap_or("");
    if delivery_fields(scope).is_some() {
        let args = json!({"memory": DEFAULT_MEMORY, "class": scope, "limit": 500});
        return read_detail(memory, req, &project, "memory_entities", args, Instant::now() + WAIT, |result, sign_in| {
            let shown = structured(result, "memory_entities")?;
            let bad = || malformed("memory_entities", "an invalid delivery list");
            let list = shown["entities"].as_array().filter(|l| l.len() <= 500).ok_or_else(bad)?;
            let prefix = format!("{scope}:");
            let mut ids = Vec::new();
            for entry in list {
                let id = entry["id"].as_str().filter(|id| id.starts_with(&prefix) && delivery_id(id)).ok_or_else(bad)?;
                if entry["class"] != scope || ids.contains(&id) {
                    return Err(bad());
                }
                ids.push(id);
            }
            Ok(json!({"state": "ok", "project": project, "signIn": identity(sign_in), "scope": scope, "ids": ids}))
        });
    }
    // A board item can ask for its typed co-mentions only within this project.
    let board_item = scope.strip_prefix(&format!("work_item:project={project}|id=")).is_some_and(id_ok);
    if !board_item && !delivery_id(scope) {
        return Err("Invalid delivery record".into());
    }
    let args = json!({"memory": DEFAULT_MEMORY, "entity": scope});
    read_detail(memory, req, &project, "memory_entity", args, Instant::now() + WAIT, |result, sign_in| {
        // `record: null`: memory answered, and has nothing under this ID
        let record = if no_entity(&result, scope) { Value::Null } else { delivery_record(&structured(result, "memory_entity")?, scope, &project)? };
        Ok(json!({"state": "ok", "project": project, "signIn": identity(sign_in), "scope": scope, "record": record}))
    })
}

/// Whether memory answered that it has no such entity, which its tool says as
/// an error. Its exact words for the ID asked for: any other refusal stays one
fn no_entity(result: &Value, id: &str) -> bool {
    result["isError"] == true
        && result["content"].as_array().is_some_and(|c| matches!(c.as_slice(), [part] if part["text"].as_str().is_some_and(|t| t.trim() == format!("no entity {id} in this memory"))))
}

/// State is taken solely from typed attributes. Never forward evidence, URLs,
/// arbitrary fact bodies or unrelated classes to the page.
fn delivery_record(shown: &Value, id: &str, project: &str) -> Result<Value, String> {
    let bad = || malformed("memory_entity", "an incomplete or unrelated delivery record");
    let (class, _) = id.split_once(':').ok_or_else(bad)?;
    if shown["entity"]["id"] != id || shown["entity"]["class"] != class || shown["complete"] == false {
        return Err(bad());
    }
    let mut fields = Map::new();
    let attrs = &shown["attributes"];
    if !attrs.is_null() && !attrs.is_object() {
        return Err(bad());
    }
    let allowed = if class == "work_item" { &[][..] } else { delivery_fields(class).ok_or_else(bad)? };
    for &key in allowed {
        let value = &attrs[key];
        if let Some(t) = value.as_str() {
            fields.insert(key.into(), json!(cut(t, TEXT_MAX)));
        } else if value.is_number() {
            fields.insert(key.into(), json!(value.to_string()));
        }
    }
    let mut related = std::collections::BTreeSet::new();
    let mut items = std::collections::BTreeSet::new();
    let prefix = format!("work_item:project={project}|id=");
    let mut last = None;
    let facts = shown["facts"].as_array().ok_or_else(bad)?;
    // Memory lists a part of the entries of a record that many name
    let unlisted = shown["facts_naming"].as_u64().is_some_and(|n| n > facts.len() as u64);
    let mut more = unlisted;
    // `attributes` keep the last value also once its statement ended, and no
    // entry says which attribute it states. So: the ends of the lasting
    // statements about the record itself, and whether one may still hold
    let (mut ended, mut open) = (None, unlisted);
    let subject = format!("{id} (subject)");
    for fact in facts {
        let named: Vec<_> = fact["mentions"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let mentions: Vec<_> = named.iter().map(|m| m.rsplit_once(" (").map_or(*m, |(name, _)| name)).collect();
        if !mentions.contains(&id) {
            continue;
        }
        last = last.max(ms(&fact["valid_from"]).as_u64());
        // One that names a work item says what the record delivers, not its state
        if fact["nature"] == "state" && named.contains(&subject.as_str()) && !mentions.iter().any(|m| m.starts_with("work_item:")) {
            match ms(&fact["ended"]).as_u64() {
                Some(at) => ended = ended.max(Some(at)),
                None => open = true,
            }
        }
        for name in mentions {
            if name != id && delivery_id(name) {
                more |= !add(&mut related, name.to_owned());
            }
            if let Some(item) = name.strip_prefix(&prefix).filter(|key| id_ok(key) && class != "work_item") {
                more |= !add(&mut items, item);
            }
        }
    }
    // Observed refs can be present without co-mentions. Preserve their keys
    // exactly, including compound release keys. Never infer a pipeline from a run.
    for (field, target, key) in [
        ("running", "commit", "sha="), ("commit", "commit", "sha="),
        ("merge_commit", "commit", "sha="), ("environment", "environment", "name="),
        ("release", "release", ""),
    ] {
        if let Some(value) = attrs[field].as_str().filter(|v| allowed.contains(&field) && !v.is_empty() && v.len() <= 512) {
            let value = value.strip_prefix(&format!("{target}:")).unwrap_or(value);
            let value = value.strip_prefix(key).unwrap_or(value);
            let link = format!("{target}:{key}{value}");
            if delivery_id(&link) && link != id {
                related.insert(link);
            }
        }
    }
    Ok(json!({"fields": fields, "last": last, "ended": ended, "endedPartly": ended.is_some() && open, "related": related, "items": items, "more": more}))
}

/// Add to a list of links that takes `LINKS_MAX`; false when it has no room for this one
fn add<T: Ord>(links: &mut std::collections::BTreeSet<T>, link: T) -> bool {
    links.contains(&link) || (links.len() < LINKS_MAX && links.insert(link))
}

/// Which text an item has, for a unit's manifest (MCR-796): over its whole title and body, not the cut ones. The length
/// stands before each, so text that moves from one to the other is another text. None is an empty one
fn text_digest(raw: &Value) -> Result<String, String> {
    let mut bytes = Vec::new();
    for field in ["title", "body"] {
        let text = match &raw[field] {
            Value::Null => "",
            Value::String(text) => text,
            _ => return Err(malformed("work_show", &format!("a {field} that is no text"))),
        };
        bytes.extend((text.len() as u64).to_be_bytes());
        bytes.extend(text.as_bytes());
    }
    Ok(crate::profiles::digest(&bytes))
}

fn show_item(project: &str, id: &str, shown: Value, sign_in: u64) -> Result<Value, String> {
    const TOOL: &str = "work_show";
    let raw = &shown["item"];
    item_checked(raw, TOOL)?;
    if raw["id"] != id {
        return Err(malformed(TOOL, "another item than the one asked for"));
    }
    // The issue's "opening a row reads work_show (body, comments, links)": the
    // body, never the close reason. Its status, as the item may be closed since
    // the row was read (MCR-677). Its title and labels, cut as in a row, for the
    // start form of a draft, which has no row (MCR-822)
    let row = slim(raw);
    let item = json!({"id": raw["id"], "title": row["title"], "labels": row["labels"], "status": raw["status"], "body": raw["body"].as_str().map(|t| cut_bytes(t, BODY_MAX)), "textDigest": text_digest(raw)?});
    // The work graph writes both as lists: one that is not there is none; one
    // that is there and is no list, `null` included, is refused, never read as
    // empty (review 19220 P3)
    let list = |field: &str| match shown.get(field) {
        None => Ok(Vec::new()),
        Some(Value::Array(all)) => Ok(all.clone()),
        Some(_) => Err(malformed(TOOL, &format!("{field} that are no list"))),
    };
    // Each entry too (review round 8 P3): a comment is an object with its text,
    // and who wrote it as text if said; a link an object with its two ends and
    // its kind as text. Anything else is refused, never shown as blank or "null"
    let comments = list("comments")?;
    if !comments.iter().all(|c| c["text"].is_string() && (c["by"].is_null() || c["by"].is_string())) {
        return Err(malformed(TOOL, "a comment without its text"));
    }
    let earlier = comments.len().saturating_sub(COMMENTS_MAX);
    // Every link is checked, then the first LINKS_MAX are shown (review round 9)
    let mut links = list("links")?
        .iter()
        .map(|l| match (l["from"].as_str(), l["kind"].as_str(), l["to"].as_str()) {
            (Some(from), Some(kind), Some(to)) => Ok(json!({"from": cut(from, 120), "kind": cut(kind, 40), "to": cut(to, 120)})),
            _ => Err(malformed(TOOL, "a link without its two ends and its kind")),
        })
        .collect::<Result<Vec<_>, String>>()?;
    links.truncate(LINKS_MAX);
    Ok(json!({
        "state": "ok",
        "memory": DEFAULT_MEMORY,
        "project": project,
        "signIn": identity(sign_in),
        "item": item,
        "claim": claim(&shown["claim"], TOOL)?,
        "waitingFor": ids(&shown["waitingFor"], TOOL)?,
        "links": links,
        // The latest ones; how many earlier ones are not shown
        "comments": comments[earlier..].iter().map(|c| json!({"at": ms(&c["at"]), "by": text(&c["by"], 200), "text": c["text"].as_str().map(|t| cut_bytes(t, COMMENT_MAX))})).collect::<Vec<_>>(),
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
        let answer = read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(answer["state"], "ok", "{answer}");
        // The default memory is named by the service itself: it is added to agents' calls only
        assert_eq!(rig.calls("work_list"), vec![json!({"memory": "mcr-agents", "project": "main", "status": "all", "limit": 1000})]);
        assert_eq!(rig.calls("work_blocked"), vec![json!({"memory": "mcr-agents", "project": "main"})]);
        // A memory the page names is not taken: the service reads its own
        let other = read_now(&rig.memory, &json!({"project": "teob-lean", "memory": "worker/w1"})).unwrap();
        assert_eq!(other["memory"], "mcr-agents");
        assert_eq!(rig.calls("work_list")[1]["memory"], "mcr-agents");
        assert_eq!(rig.calls("work_blocked")[1]["memory"], "mcr-agents");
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
        let first = read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        let again = read_now(&rig.memory, &json!({"project": " main "})).unwrap();
        assert_eq!(first, again);
        assert_eq!((rig.calls("work_list").len(), rig.calls("work_blocked").len()), (1, 1));
        // Another project is asked for
        read_now(&rig.memory, &json!({"project": "teob-lean"})).unwrap();
        assert_eq!(rig.calls("work_list").len(), 2);
        // A new sign-in asks again: it may reach other memories
        rig.memory.disconnect();
        assert_eq!(read_now(&rig.memory, &json!({"project": "main"})).unwrap()["state"], "not_connected");
        rig.sign_in();
        read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(rig.calls("work_list").len(), 3);
        // Once it is no longer fresh, memory is asked again
        rig.memory.work.fresh.store(0, Ordering::Relaxed);
        read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(rig.calls("work_list").len(), 4);
    }

    #[test]
    fn a_memory_that_is_off_or_not_connected_is_a_state_and_asks_nothing() {
        let rig = Rig::new();
        project(&rig);
        let answer = read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(answer, json!({"state": "not_connected", "memory": "mcr-agents", "project": "main"}));
        assert_eq!(item(&rig.memory, &json!({"project": "main", "id": "w-1"})).unwrap()["state"], "not_connected");
        rig.memory.switch(false);
        assert_eq!(read_now(&rig.memory, &json!({"project": "main"})).unwrap()["state"], "off");
        assert!(rig.calls("work_list").is_empty() && rig.calls("work_show").is_empty());
    }

    #[test]
    fn names_that_are_not_names_are_refused_before_memory_is_asked() {
        let rig = connected();
        // teob memory's own rule for a project's name: lower case, at most 40
        for req in [json!({}), json!({"project": ""}), json!({"project": "../x"}), json!({"project": "a b"}), json!({"project": "x".repeat(41)}), json!({"project": "-x"}), json!({"project": "Main"}), json!({"project": "a/b"}), json!({"project": "ü"})] {
            assert!(read(&rig.memory, &req).is_err(), "{req}");
        }
        for id in ["", "w 1", "w-1;x", "../w-1"] {
            assert!(item(&rig.memory, &json!({"project": "main", "id": id})).is_err(), "{id:?}");
        }
        assert!(rig.calls("work_list").is_empty() && rig.calls("work_show").is_empty());
        assert!(project_ok("teob-lean") && project_ok(&"x".repeat(40)) && project_ok("0.a_b") && id_ok("w-12"));
    }

    #[test]
    fn a_failing_remote_is_an_error_said_again_for_ten_seconds() {
        let rig = connected();
        rig.answer("work_blocked", json!({"content": [{"type": "text", "text": "no such project"}], "isError": true}));
        let error = read_now(&rig.memory, &json!({"project": "main"})).unwrap_err();
        assert!(error.contains("no such project"), "{error}");
        // A pane that polls does not ask a failing service again at once
        assert_eq!(read_now(&rig.memory, &json!({"project": "main"})).unwrap_err(), error);
        assert_eq!(rig.calls("work_blocked").len(), 1);
        rig.memory.work.after_fail.store(0, Ordering::Relaxed);
        // An answer of another shape
        rig.answer("work_blocked", json!({"content": [{"type": "text", "text": "17 blocked"}], "isError": false}));
        assert!(read_now(&rig.memory, &json!({"project": "main"})).unwrap_err().contains("shape"));
        rig.answer("work_blocked", ok(json!({"items": []})));
        assert!(read_now(&rig.memory, &json!({"project": "main"})).unwrap_err().contains("work_blocked with no list"));
        // Once memory answers, it is read
        project(&rig);
        assert_eq!(read_now(&rig.memory, &json!({"project": "main"})).unwrap()["state"], "ok");
        assert_eq!(rig.calls("work_list").len(), 4);
    }

    #[test]
    fn a_slow_remote_is_an_error_within_the_apps_time() {
        let rig = connected();
        rig.hang(true);
        let start = Instant::now();
        let error = read_now(&rig.memory, &json!({"project": "main"})).unwrap_err();
        // Both reads share one wait, inside the control client's ten seconds
        assert!(start.elapsed() < WAIT + Duration::from_millis(1500), "{:?}", start.elapsed());
        assert!(error.starts_with("The project's items could not be read") || error.starts_with("What the project's items wait for"), "{error}");
        assert_eq!(rig.memory.status()["state"], "connected");
        rig.hang(false);
    }

    /// `read` as the page asks it: under the sign-in there is now, unless the request names one
    fn read_now(memory: &Memory, req: &Value) -> Result<Value, String> {
        let mut req = req.clone();
        if req.get("signIn").is_none() {
            req["signIn"] = json!(identity(memory.sign_in_number()));
        }
        read(memory, &req)
    }

    /// Wait for `done`, for five seconds at most
    fn until(done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < end, "waited in vain");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The request to open a row, under the sign-in its rows were read with
    fn opened(rig: &Rig, id: &str) -> Value {
        json!({"project": "main", "id": id, "signIn": identity(rig.memory.sign_in_number())})
    }

    #[test]
    fn an_opened_row_says_nothing_of_memory_under_another_sign_in_than_its_rows() {
        let rig = connected();
        // The rows were read under another sign-in (or another run of the service): memory is not asked
        let rows_under = identity(rig.memory.sign_in_number());
        rig.memory.disconnect();
        rig.sign_in();
        let asked = rig.calls("work_show").len();
        for under in [json!(rows_under), json!("another-run:0"), Value::Null] {
            let answer = item(&rig.memory, &json!({"project": "main", "id": "w-12", "signIn": under})).unwrap();
            assert_eq!(answer, rows_changed("main"));
        }
        assert_eq!(rig.calls("work_show").len(), asked);
        // The sign-in changes while memory answers: neither its refusal nor its error text is given
        rig.answer("work_show", json!({"content": [{"type": "text", "text": "the other account's words"}], "isError": true}));
        for change in [false, true] {
            // The answer is held at the service through the switch (review round 9: no timing)
            let (came, go) = rig.hold_tool("work_show");
            let memory = rig.memory.clone();
            let req = opened(&rig, "w-12");
            let reading = std::thread::spawn(move || item(&memory, &req));
            came.recv_timeout(crate::memory::tests::HEARD).expect("the row's read never came");
            // A disconnect alone, or a new sign-in
            rig.memory.disconnect();
            if change {
                rig.sign_in();
            }
            let _ = go.send(());
            let answer = reading.join().unwrap();
            assert!(!format!("{answer:?}").contains("other account"), "{answer:?}");
            if change {
                assert_eq!(answer.unwrap(), rows_changed("main"));
            } else {
                rig.sign_in();
            }
        }
    }

    #[test]
    fn a_row_opened_while_another_read_asks_sends_nothing_to_a_sign_in_that_came_meanwhile() {
        let rig = connected();
        rig.memory.work.fresh.store(0, Ordering::Relaxed);
        // A read of the rows holds the turn: its work_list is held at the service through the switch
        let (came, go) = rig.hold_tool("work_list");
        let memory = rig.memory.clone();
        let rows = std::thread::spawn(move || read_now(&memory, &json!({"project": "main"})));
        came.recv_timeout(crate::memory::tests::HEARD).expect("the rows' read never came");
        // The row is opened under account A; B connects only once it has met the rows' read at the turn
        let memory = rig.memory.clone();
        let req = opened(&rig, "w-12");
        let row = std::thread::spawn(move || item(&memory, &req));
        until(|| rig.memory.work.waiting.load(Ordering::SeqCst) == 1);
        rig.memory.disconnect();
        rig.sign_in();
        let _ = go.send(());
        let _ = rows.join().unwrap();
        assert_eq!(row.join().unwrap().unwrap(), rows_changed("main"));
        // Nothing of the row reached the memory service, with B's token or A's: counted before authentication
        assert_eq!(rig.sent("work_show"), 0);
        // The rows read meanwhile were not shown either; read again, they are B's
        assert_eq!(read_now(&rig.memory, &json!({"project": "main"})).unwrap()["state"], "ok");
    }

    #[test]
    fn an_opened_item_with_comments_or_links_that_are_no_lists_is_refused() {
        let rig = connected();
        let item_ok = json!({"id": "w-12", "title": "t", "status": "open", "labels": []});
        for (field, value) in [("comments", json!("none")), ("comments", json!({"a": 1})), ("links", json!(3)), ("links", json!("w-21"))] {
            let mut shown = json!({"item": item_ok, "comments": [], "links": []});
            shown[field] = value;
            rig.answer("work_show", ok(shown));
            let error = item(&rig.memory, &opened(&rig, "w-12")).unwrap_err();
            assert!(error.contains(&format!("{field} that are no list")), "{error}");
        }
        // There and null: refused too (review 19220 P3). The work graph writes both as lists
        for field in ["comments", "links"] {
            let mut shown = json!({"item": item_ok, "comments": [], "links": []});
            shown[field] = Value::Null;
            rig.answer("work_show", ok(shown));
            let error = item(&rig.memory, &opened(&rig, "w-12")).unwrap_err();
            assert!(error.contains(&format!("{field} that are no list")), "{error}");
        }
        // Each entry is checked too (review round 8 P3): a link is an object with its
        // two ends and its kind as text, a comment an object with its text
        for (field, value) in [("links", json!([null])), ("links", json!([{"from": "w-12", "kind": "blocks"}])), ("links", json!(["w-12 blocks w-21"])), ("comments", json!(["a scalar"])), ("comments", json!([{"by": "Codex"}])), ("comments", json!([{"text": "t", "by": 3}]))] {
            let mut shown = json!({"item": item_ok, "comments": [], "links": []});
            shown[field] = value.clone();
            rig.answer("work_show", ok(shown));
            assert!(item(&rig.memory, &opened(&rig, "w-12")).is_err(), "{field}: {value}");
        }
        // Every entry is checked, also past the ones shown (review round 9): LINKS_MAX good links, then a null
        let mut links: Vec<Value> = (0..LINKS_MAX).map(|n| json!({"from": "w-12", "kind": "blocks", "to": format!("w-{n}")})).collect();
        rig.answer("work_show", ok(json!({"item": item_ok, "comments": [], "links": links.clone()})));
        assert_eq!(item(&rig.memory, &opened(&rig, "w-12")).unwrap()["links"].as_array().unwrap().len(), LINKS_MAX);
        links.push(Value::Null);
        rig.answer("work_show", ok(json!({"item": item_ok, "comments": [], "links": links})));
        assert!(item(&rig.memory, &opened(&rig, "w-12")).is_err(), "a null past the links shown");
        // Not there at all: none
        rig.answer("work_show", ok(json!({"item": item_ok})));
        let shown = item(&rig.memory, &opened(&rig, "w-12")).unwrap();
        assert_eq!((shown["comments"].clone(), shown["links"].clone()), (json!([]), json!([])));
    }

    #[test]
    fn delivery_reads_are_scoped_to_the_sign_in_and_allowed_classes() {
        let rig = connected();
        let mut req = opened(&rig, "unused");
        req["scope"] = json!("environment");
        rig.answer("memory_entities", ok(json!({"entities":[{"class":"environment","id":"environment:name=test"}]})));
        let index = entries(&rig.memory, &req).unwrap();
        assert_eq!(rig.calls("memory_entities")[0], json!({"memory":"mcr-agents","class":"environment","limit":500}));
        req["scope"] = index["ids"][0].clone();
        rig.answer("memory_entity", ok(json!({"entity":{"class":"environment","id":"environment:name=test"},
            "attributes":{"running":"abc","release":"commit=abc|environment=test","url":"private"},
            "facts":[{"mentions":["environment:name=test (subject)"],"valid_from":"2026-01-01T00:00:00Z","content":"private"}]})));
        let record = entries(&rig.memory, &req).unwrap();
        assert_eq!(record["record"]["related"], json!(["commit:sha=abc","release:commit=abc|environment=test"]));
        assert!(record["record"]["last"].is_number());
        assert!(!record.to_string().contains("private"));
        req["scope"] = json!("environment:name=other");
        assert!(entries(&rig.memory, &req).is_err());
        for scope in ["", "work_item", "work_item:project=other|id=w-1", "person", "person:name=x", "commit:", "release:x\n"] {
            req["scope"] = json!(scope);
            assert!(entries(&rig.memory, &req).is_err());
        }
        req["signIn"] = json!("old");
        req["scope"] = json!("pipeline");
        assert_eq!(entries(&rig.memory, &req).unwrap()["state"], "changed");
        assert_eq!(rig.calls("memory_entities").len(), 1);
    }

    #[test]
    fn board_items_expose_only_delivery_links_in_their_mentions() {
        let rig = connected();
        let mut req = opened(&rig, "w-1");
        let id = "work_item:project=main|id=w-1";
        req["scope"] = json!(id);
        rig.answer("memory_entity", ok(json!({"entity":{"class":"work_item","id":id},
            "attributes":{"title":"private","release":"bad"},
            "facts":[{"mentions":[id,"commit:sha=abc (object)","person:name=private (about)"]}]})));
        let record = entries(&rig.memory, &req).unwrap();
        assert_eq!(record["record"]["related"], json!(["commit:sha=abc"]));
        assert_eq!(record["record"]["items"], json!([]));
        assert!(!record.to_string().contains("private"));
    }

    #[test]
    fn only_typed_delivery_state_and_links_are_shown() {
        let id = "pull_request:repository=example|number=1";
        let shown = json!({"entity":{"class":"pull_request","id":id},
            "attributes":{"status":"open","ci_run":"1234","merge_commit":"abc"},
            "facts":[{"content":"merged and deployed", "mentions":[id,"work_item:project=main|id=w-1 (object)","work_item:project=other|id=w-2 (object)"]}]});
        let record = delivery_record(&shown, id, "main").unwrap();
        assert_eq!(record["fields"]["status"], "open");
        assert_eq!(record["related"], json!(["commit:sha=abc"]));
        assert_eq!(record["items"], json!(["w-1"]));
        assert_eq!(record["last"], Value::Null);
    }

    #[test]
    fn only_the_answer_that_memory_has_no_such_entity_is_an_empty_record() {
        let rig = connected();
        let mut req = opened(&rig, "w-1");
        let says = |text: &str| json!({"content": [{"type": "text", "text": text}], "isError": true});
        for id in ["work_item:project=main|id=w-1", "commit:sha=abc"] {
            req["scope"] = json!(id);
            let missing = format!("no entity {id} in this memory");
            rig.answer("memory_entity", says(&missing));
            let answer = entries(&rig.memory, &req).unwrap();
            assert_eq!((&answer["state"], &answer["scope"]), (&json!("ok"), &json!(id)));
            assert_eq!(answer.get("record"), Some(&Value::Null));
            // Another ID, other words around it, no error, or a second part: a refusal as any other
            for refused in [says("no entity commit:sha=other in this memory"), says(&format!("not allowed: {missing}")), says("no such memory"),
                json!({"content": [{"type": "text", "text": missing}], "isError": false}),
                json!({"content": [{"type": "text", "text": missing}, {"type": "text", "text": "timed out"}], "isError": true})] {
                rig.answer("memory_entity", refused.clone());
                assert!(entries(&rig.memory, &req).is_err(), "{refused}");
            }
        }
        // An index that is refused is never an empty list
        req["scope"] = json!("release");
        rig.answer("memory_entities", says("no entity release in this memory"));
        assert!(entries(&rig.memory, &req).is_err());
    }

    #[test]
    fn a_state_whose_statement_ended_says_when() {
        // The shape memory answers for a release that another one replaced
        let id = "release:commit=abc|environment=test";
        let fact = |ended: Value, nature: &str, other: &str| json!({"content": "private", "ended": ended, "nature": nature, "status": "active",
            "happened": "2026-01-01T00:00:00Z", "valid_from": "2026-01-02T00:00:00Z", "mentions": [format!("{id} (subject)"), other]});
        let read = |facts: Vec<Value>, naming: usize| {
            let shown = json!({"entity": {"class": "release", "id": id}, "attributes": {"commit": "abc", "status": "live"}, "facts": facts, "facts_listed": facts.len(), "facts_naming": naming});
            let record = delivery_record(&shown, id, "main").unwrap();
            assert_eq!(record["fields"]["status"], "live");
            assert!(!record.to_string().contains("private"));
            (record["ended"].clone(), record["endedPartly"].clone())
        };
        let end = json!("2026-01-03T00:00:00Z");
        let at = ms(&end);
        let delivers = fact(Value::Null, "state", "work_item:project=main|id=w-1 (object)");
        let deploys = |ended: &Value| fact(ended.clone(), "state", "commit:sha=abc (object)");
        assert_eq!(read(vec![delivers.clone(), deploys(&end)], 2), (at.clone(), json!(false)));
        assert_eq!(read(vec![delivers.clone(), deploys(&Value::Null)], 2), (Value::Null, json!(false)));
        // What it delivered, or an event, neither ends its state nor keeps it
        assert_eq!(read(vec![fact(end.clone(), "state", "work_item:project=main|id=w-1 (object)"), deploys(&Value::Null)], 2), (Value::Null, json!(false)));
        assert_eq!(read(vec![fact(Value::Null, "event", "commit:sha=abc (object)"), deploys(&end)], 2), (at.clone(), json!(false)));
        // One of two ended, or some entries not listed: which one states the status is not known
        assert_eq!(read(vec![deploys(&end), deploys(&Value::Null)], 2), (at.clone(), json!(true)));
        assert_eq!(read(vec![deploys(&end)], 2), (at, json!(true)));
        // A statement about something else that names the release
        let mut other = deploys(&end);
        other["mentions"] = json!(["environment:name=test (subject)", format!("{id} (object)")]);
        assert_eq!(read(vec![other], 1), (Value::Null, json!(false)));
    }

    #[test]
    fn a_record_says_when_more_names_it_than_is_shown() {
        let id = "release:commit=abc|environment=test";
        let read = |links: usize, unlisted: usize, class: &str| {
            let facts: Vec<Value> = (0..links).map(|n| json!({"mentions": [id, format!("{class}{n}")]})).collect();
            let shown = json!({"entity": {"class": "release", "id": id}, "attributes": {}, "facts": facts, "facts_naming": links + unlisted});
            delivery_record(&shown, id, "main").unwrap()
        };
        for (class, field) in [("commit:sha=", "related"), ("work_item:project=main|id=w-", "items")] {
            let full = read(LINKS_MAX, 0, class);
            assert_eq!((full[field].as_array().unwrap().len(), &full["more"]), (LINKS_MAX, &json!(false)));
            let cut = read(LINKS_MAX + 1, 0, class);
            assert_eq!((cut[field].as_array().unwrap().len(), &cut["more"]), (LINKS_MAX, &json!(true)));
        }
        assert_eq!(read(1, 1, "commit:sha=")["more"], true);
    }

    #[test]
    fn an_opened_item_has_its_body_comments_and_links_cut_to_bounds() {
        let rig = connected();
        let now = crate::runner::now_ms();
        let comments: Vec<Value> = (0..120).map(|n| json!({"at": iso(now), "by": "Claude Code", "text": format!("comment {n} {}", "c".repeat(9000))})).collect();
        rig.answer("work_show", ok(json!({
            "item": {"id": "w-12", "title": "Re-entry read", "kind": "task", "priority": 2, "status": "open", "labels": ["jira:MEM-519"], "body": "x".repeat(70_000), "closeReason": "kept with memory", "createdAt": iso(now)},
            "links": [{"from": "w-12", "kind": "blocks", "to": "w-21"}],
            "waitingFor": ["w-32"],
            "comments": comments,
            "claim": null,
        })));
        let shown = item(&rig.memory, &opened(&rig, "w-12")).unwrap();
        assert_eq!(rig.calls("work_show"), vec![json!({"memory": "mcr-agents", "project": "main", "id": "w-12"})]);
        assert_eq!(shown["item"]["body"].as_str().unwrap().chars().count(), BODY_MAX + 1);
        // The body, the id, whether it is open (MCR-677), and the title and labels (MCR-822): the close reason and the rest stay with memory
        assert_eq!(shown["item"].as_object().unwrap().keys().collect::<Vec<_>>(), ["body", "id", "labels", "status", "textDigest", "title"]);
        assert_eq!((&shown["item"]["title"], &shown["item"]["labels"]), (&json!("Re-entry read"), &json!(["jira:MEM-519"])));
        assert_eq!(shown["item"]["status"], "open");
        assert_eq!((shown["comments"].as_array().unwrap().len(), shown["commentsEarlier"].as_u64()), (COMMENTS_MAX, Some(20)));
        assert!(shown["comments"][0]["text"].as_str().unwrap().starts_with("comment 20 "));
        assert_eq!(shown["comments"][0]["text"].as_str().unwrap().chars().count(), COMMENT_MAX + 1);
        assert_eq!(shown["links"], json!([{"from": "w-12", "kind": "blocks", "to": "w-21"}]));
        // The bounds are bytes, cut before the character that does not fit (MCR-433)
        rig.answer("work_show", ok(json!({
            "item": {"id": "w-12", "status": "open", "body": format!("x{}", "ü".repeat(BODY_MAX / 2))},
            "comments": [{"text": "€".repeat(COMMENT_MAX / 3 + 1)}, {"text": "ü".repeat(COMMENT_MAX / 2)}],
        })));
        let wide = item(&rig.memory, &opened(&rig, "w-12")).unwrap();
        assert_eq!(wide["item"]["body"], format!("x{}…", "ü".repeat(BODY_MAX / 2 - 1)));
        assert_eq!(wide["comments"][0]["text"], format!("{}…", "€".repeat(COMMENT_MAX / 3)));
        // Exactly at the bound: nothing is cut
        assert_eq!(wide["comments"][1]["text"], "ü".repeat(COMMENT_MAX / 2));
        assert_eq!((shown["waitingFor"].clone(), shown["claim"].clone()), (json!(["w-32"]), Value::Null));
        // Not kept: a second open asks again
        item(&rig.memory, &opened(&rig, "w-12")).unwrap();
        assert_eq!(rig.calls("work_show").len(), 3);
        // An answer for another item than the one opened
        assert!(item(&rig.memory, &opened(&rig, "w-13")).unwrap_err().contains("another item"));
        // An item memory does not know
        rig.answer("work_show", json!({"content": [{"type": "text", "text": "no item w-99"}], "isError": true}));
        assert!(item(&rig.memory, &opened(&rig, "w-99")).unwrap_err().contains("no item w-99"));
    }

    /// MCR-796: a unit's approval is held to the item's text by this digest
    #[test]
    fn an_items_text_digest_is_of_the_whole_title_and_body() {
        let rig = connected();
        let of = |item: Value| {
            let mut whole = json!({"id": "w-12", "status": "open"});
            whole.as_object_mut().unwrap().extend(item.as_object().unwrap().clone());
            rig.answer("work_show", ok(json!({"item": whole})));
            item_digest(&rig)
        };
        fn item_digest(rig: &Rig) -> Result<Value, String> {
            item(&rig.memory, &opened(rig, "w-12")).map(|shown| shown["item"]["textDigest"].clone())
        }
        let plain = of(json!({"title": "Re-entry", "body": "read"})).unwrap();
        assert_eq!(plain.as_str().unwrap().len(), 64);
        // What else changes on an item is no change of its text
        assert_eq!(of(json!({"title": "Re-entry", "body": "read", "status": "closed", "labels": ["x"], "priority": 1})).unwrap(), plain);
        for other in [json!({"title": "Re-entry", "body": "Read"}), json!({"title": "Re-entryr", "body": "ead"}), json!({"title": "Re-entryread"})] {
            assert_ne!(of(other.clone()).unwrap(), plain, "{other}");
        }
        assert_eq!(of(json!({"title": "t"})).unwrap(), of(json!({"title": "t", "body": ""})).unwrap());
        // A change past what the pane shows is a change
        let long = |end: &str| json!({"title": "t", "body": format!("{}{end}", "x".repeat(BODY_MAX + 10))});
        assert_ne!(of(long("a")).unwrap(), of(long("b")).unwrap());
        for bad in [json!({"title": "t", "body": ["x"]}), json!({"title": 7, "body": "x"})] {
            assert!(of(bad.clone()).unwrap_err().contains("no text"), "{bad}");
        }
    }

    #[test]
    fn an_answer_without_the_work_graphs_shape_is_refused_whole() {
        let rig = connected();
        rig.memory.work.after_fail.store(0, Ordering::Relaxed);
        let now = crate::runner::now_ms();
        let open = |id: &str| json!({"id": id, "title": "t", "status": "open", "labels": []});
        let refused = |blocked: Value| {
            rig.answer("work_list", ok(json!({"items": [open("w-1")], "matched": 1, "omitted": 0})));
            rig.answer("work_blocked", ok(json!({"blocked": [blocked]})));
            read_now(&rig.memory, &json!({"project": "main"})).unwrap_err()
        };
        // An entry whose item has no id would leave its row ready
        assert!(refused(json!({"item": {"title": "t", "status": "open"}, "waitingFor": []})).contains("without a usable id"));
        assert!(refused(json!({"item": open("w-1"), "claimedBy": {"holder": "Codex"}})).contains("claim without"));
        assert!(refused(json!({"item": open("w-1"), "claimedBy": {"holder": "", "since": iso(now), "until": iso(now)}})).contains("claim without"));
        assert!(refused(json!({"item": open("w-1"), "gates": [{"condition": {"type": "Timer"}}]})).contains("gate without its id"));
        assert!(refused(json!({"item": open("w-1"), "gates": "w-1:1"})).contains("no list"));
        assert!(refused(json!({"item": open("w-1"), "waitingFor": [3]})).contains("item id"));
        assert!(refused(json!({"item": {"id": "w-1", "status": "doing"}})).contains("status"));
        // A closed item could lend its claim to an open row of the same id
        assert!(refused(json!({"item": {"id": "w-1", "status": "closed"}, "claimedBy": {"holder": "Codex", "since": iso(now), "until": iso(now)}})).contains("not open"));
        assert!(refused(json!({"item": open("w-1"), "gates": [{"id": "w-1:1", "condition": {"type": " "}}]})).contains("gate without its kind"));
        // An item of the list without an id
        rig.answer("work_list", ok(json!({"items": [{"title": "t", "status": "open"}], "matched": 1, "omitted": 0})));
        rig.answer("work_blocked", ok(json!({"blocked": []})));
        assert!(read_now(&rig.memory, &json!({"project": "main"})).unwrap_err().contains("work_list"));
        // A gate kind this version does not know is refused, never relabelled
        assert!(refused(json!({"item": open("w-1"), "gates": [{"id": "w-1:1", "condition": {"type": "<b>Oracle</b>"}}]})).contains("kind this version does not know"));
        // Reasons over their bound are refused, never cut
        let many = |make: fn(usize) -> Value| (0..=LINKS_MAX).map(make).collect::<Vec<_>>();
        assert!(refused(json!({"item": open("w-1"), "waitingFor": many(|n| json!(format!("w-{n}")))})).contains("more than"));
        assert!(refused(json!({"item": open("w-1"), "gates": many(|n| json!({"id": format!("g-{n}"), "condition": {"type": "Timer"}}))})).contains("more than"));
        assert!(refused(json!({"item": open("w-1"), "failed": many(|n| json!(format!("g-{n}")))})).contains("more than"));
        // Two entries for one item: which one says why it waits is not known (MCR-433)
        rig.answer("work_blocked", ok(json!({"blocked": [{"item": open("w-1"), "waitingFor": ["w-2"]}, {"item": open("w-1"), "failed": ["g-1"]}]})));
        assert!(read_now(&rig.memory, &json!({"project": "main"})).unwrap_err().contains("work_blocked with two entries for one item"));
        // At the bound, all of it is taken
        rig.answer("work_list", ok(json!({"items": [open("w-1")], "matched": 1, "omitted": 0})));
        rig.answer("work_blocked", ok(json!({"blocked": [{"item": open("w-1"), "failed": (0..LINKS_MAX).map(|n| format!("g-{n}")).collect::<Vec<_>>()}]})));
        assert_eq!(read_now(&rig.memory, &json!({"project": "main"})).unwrap()["blocked"][0]["failed"].as_array().unwrap().len(), LINKS_MAX);
    }

    #[test]
    fn no_more_items_than_asked_for_are_taken() {
        let rig = connected();
        let items: Vec<Value> = (0..MAX_ITEMS + 500).map(|n| json!({"id": format!("w-{n}"), "title": "t", "status": "open", "labels": []})).collect();
        rig.answer("work_list", ok(json!({"items": items, "matched": MAX_ITEMS + 500, "omitted": 0})));
        rig.answer("work_blocked", ok(json!({"blocked": []})));
        let answer = read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(answer["items"].as_array().unwrap().len(), MAX_ITEMS);
        assert_eq!(answer["omitted"], 500);
        // Nor more bytes than the budget: long titles and labels fill it first, the rest is omitted
        rig.memory.work.fresh.store(0, Ordering::Relaxed);
        rig.memory.work.after_fail.store(0, Ordering::Relaxed);
        // A remote answer over 4 MB is not read at all (memory.rs, `MAX_ANSWER`)
        let huge: Vec<Value> = (0..MAX_ITEMS).map(|n| json!({"id": format!("w-{n}"), "title": "t".repeat(5000), "status": "open", "labels": []})).collect();
        rig.answer("work_list", ok(json!({"items": huge, "matched": MAX_ITEMS, "omitted": 0})));
        assert!(read_now(&rig.memory, &json!({"project": "main"})).unwrap_err().contains("larger than 4 MB"));
        let items: Vec<Value> = (0..600).map(|n| json!({"id": format!("w-{n}"), "title": "t".repeat(500), "status": "open", "labels": vec!["l".repeat(120); 40]})).collect();
        rig.answer("work_list", ok(json!({"items": items, "matched": 600, "omitted": 0})));
        let answer = read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        let rows = answer["items"].as_array().unwrap().len();
        assert!(rows > 100 && rows < 600, "{rows}");
        assert_eq!(answer["omitted"].as_u64().unwrap() as usize, 600 - rows);
        assert!(answer.to_string().len() < ANSWER_BYTES + 64 * 1024);
        // Reasons past the budget are refused whole: a row without its reason would show ready
        let blocked: Vec<Value> = (0..400).map(|n| json!({"item": {"id": format!("w-{n}"), "status": "open"}, "failed": vec!["f".repeat(500); 6]})).collect();
        rig.answer("work_blocked", ok(json!({"blocked": blocked})));
        assert!(read_now(&rig.memory, &json!({"project": "main"})).unwrap_err().contains("more than this version shows"));
        // More entries than items asked for are refused, never cut: entry 1001 would leave its row ready
        let blocked: Vec<Value> = (0..=MAX_ITEMS).map(|n| json!({"item": {"id": format!("w-{n}"), "status": "open"}})).collect();
        rig.answer("work_blocked", ok(json!({"blocked": blocked})));
        assert!(read_now(&rig.memory, &json!({"project": "main"})).unwrap_err().contains("more than this version shows"));
    }

    /// MCR-777: the size of project the pane must carry, 310 items as an import
    /// from a tracker makes them. Both remote answers bring every body and say
    /// each item again in words (`content`), as the memory service does
    #[test]
    fn a_project_of_310_items_is_read_whole_within_the_limits() {
        let rig = Rig::new();
        rig.sign_in();
        let now = crate::runner::now_ms();
        let fill = |start: String, chars: usize| start.chars().chain("Zeile \"zwei\" – größer\n".chars().cycle()).take(chars).collect::<String>();
        let items: Vec<Value> = (0..310u64)
            .map(|n| {
                let closed = match n {
                    0..=209 => None,
                    210..=308 => Some(now - (n - 210) * 6 * DAY / 99),
                    _ => Some(now - 30 * DAY),
                };
                let mut labels = vec![format!("jira:DEMO-{n}"), format!("jira-status:{}", if closed.is_some() { "done" } else { "in-progress" })];
                labels.extend((0..4 + n % 5).map(|l| format!("component-{l}-of-the-demo")));
                json!({
                    "id": format!("w-{n}"), "title": fill(format!("Title {n} "), 40 + (n as usize * 7) % 161), "kind": "task", "priority": n % 5,
                    "status": if closed.is_some() { "closed" } else { "open" }, "labels": labels, "source": format!("jira:DEMO-{n}"),
                    "body": fill(format!("Body {n} "), if n % 40 == 7 { 12 * 1024 } else { 2800 }),
                    "closeReason": closed.map(|_| "done, at length"), "createdAt": iso(now - 40 * DAY), "closedAt": closed.map(iso),
                })
            })
            .collect();
        // Two of three open items are not ready: they wait for others, are held, or stand at a gate
        let blocked: Vec<Value> = (0..210usize)
            .filter(|n| n % 3 != 0)
            .map(|n| {
                let held = (n % 15 == 1).then(|| json!({"holder": "Claude Code (demo)", "since": iso(now - 3_600_000), "until": iso(now + 1_800_000)}));
                let gates = if n % 10 == 2 { json!([{"id": format!("w-{n}:1"), "condition": {"type": "Approval", "approvers": []}, "openedAt": iso(now), "deadline": null}]) } else { json!([]) };
                json!({"item": items[n], "waitingFor": [format!("w-{}", n - 1), format!("w-{}", (n + 9) % 210)], "claimedBy": held, "gates": gates, "failed": []})
            })
            .collect();
        let words = |items: &mut dyn Iterator<Item = &Value>| items.map(|i| format!("{} P{} task: {} {}", i["id"], i["priority"], i["title"], i["labels"])).collect::<Vec<_>>().join("\n");
        let said = |text: String, content: Value| json!({"content": [{"type": "text", "text": text}], "structuredContent": content, "isError": false});
        let list = said(words(&mut items.iter()), json!({"items": items, "matched": 310, "omitted": 0}));
        let waits = said(words(&mut blocked.iter().map(|b| &b["item"])), json!({"blocked": blocked}));
        // The project is as large as it should be, and leaves half of what one remote answer may have
        let (list_bytes, waits_bytes) = (list.to_string().len(), waits.to_string().len());
        assert!(list_bytes > 900 * 1024 && waits_bytes > 400 * 1024, "{list_bytes} {waits_bytes}");
        assert!(list_bytes.max(waits_bytes) < crate::memory::MAX_ANSWER as usize / 2, "{list_bytes} {waits_bytes}");
        rig.answer("work_list", list);
        rig.answer("work_blocked", waits);
        let start = Instant::now();
        let answer = read_now(&rig.memory, &json!({"project": "demo"})).unwrap();
        assert!(start.elapsed() < WAIT, "{:?}", start.elapsed());
        // Every row and every reason, none cut
        let rows = answer["items"].as_array().unwrap();
        assert_eq!((rows.len(), answer["matched"].as_u64(), answer["omitted"].as_u64(), answer["closedEarlier"].as_u64()), (309, Some(310), Some(0), Some(1)));
        for (row, item) in rows.iter().zip(&items) {
            assert_eq!((&row["id"], &row["title"], &row["labels"]), (&item["id"], &item["title"], &item["labels"]));
        }
        let why = answer["blocked"].as_array().unwrap();
        assert_eq!(why.len(), blocked.len());
        for (why, of) in why.iter().zip(&blocked) {
            assert_eq!((&why["id"], &why["waitingFor"], why["claim"].is_null()), (&of["item"]["id"], &of["waitingFor"], of["claimedBy"].is_null()));
        }
        // With no body, and with half of the budget to the app left
        let sent = answer.to_string();
        assert!(!sent.contains("Body ") && sent.len() < ANSWER_BYTES / 2, "{}", sent.len());
        assert_eq!((rig.calls("work_list").len(), rig.calls("work_blocked").len(), rig.calls("work_show").len()), (1, 1, 0));
    }

    #[test]
    fn a_kept_answer_is_given_while_a_renewal_is_out() {
        let rig = connected();
        let first = read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        let _out = rig.renewal_out();
        let asked = Instant::now();
        assert_eq!(read_now(&rig.memory, &json!({"project": "main"})).unwrap(), first);
        assert!(asked.elapsed() < Duration::from_millis(100), "{:?}", asked.elapsed());
    }

    #[test]
    fn the_whole_read_fits_the_control_clients_time() {
        // No request is waited for after the deadline; a second of margin
        assert!(WAIT_LIVE + Duration::from_secs(1) <= crate::runner::CONTROL_WAIT);
    }

    #[test]
    fn a_second_read_is_asked_with_the_time_left_and_none_once_it_ran_out() {
        let rig = connected();
        read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        rig.memory.work.fresh.store(0, Ordering::Relaxed);
        // The first read leaves less than a connection's time: the second, on the open connection, still answers
        rig.slow_tool("work_list", WAIT - crate::memory::TO_CONNECT + Duration::from_millis(100));
        let blocked = rig.calls("work_blocked").len();
        let answer = read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        assert_eq!(answer["state"], "ok", "{answer}");
        assert_eq!(rig.calls("work_blocked").len(), blocked + 1);
        // Nothing of the time left: the second is not asked
        rig.memory.work.fresh.store(0, Ordering::Relaxed);
        rig.memory.work.after_fail.store(0, Ordering::Relaxed);
        let until = Instant::now();
        assert!(within(until, || panic!("asked after the read's time ran out")).unwrap_err().text().contains("ran out"));
        rig.slow_tool("work_list", Duration::ZERO);
    }

    #[test]
    fn the_apps_reads_ask_memory_one_at_a_time() {
        let rig = connected();
        rig.slow(Duration::from_millis(300));
        let reads: Vec<_> = (0..3)
            .map(|_| {
                let memory = rig.memory.clone();
                std::thread::spawn(move || read_now(&memory, &json!({"project": "main"})))
            })
            .collect();
        let answers: Vec<Value> = reads.into_iter().map(|r| r.join().unwrap().unwrap()).collect();
        // One read asked; the others waited for it and took what it kept
        assert_eq!((rig.calls("work_list").len(), rig.calls("work_blocked").len()), (1, 1));
        assert!(answers.iter().all(|a| *a == answers[0]));
        rig.slow(Duration::ZERO);
    }

    #[test]
    fn an_answer_says_its_sign_in_and_a_kept_one_needs_the_same() {
        let rig = connected();
        let first = read_now(&rig.memory, &json!({"project": "main"})).unwrap()["signIn"].as_str().unwrap().to_string();
        // This run of the service is named with the number, which starts again at the next run
        let (run, number) = first.split_once(':').unwrap();
        assert!(run.len() >= 16, "{first}");
        assert_eq!(number, rig.memory.sign_in_number().to_string());
        rig.memory.disconnect();
        // Kept or not, a memory that is not connected says so
        assert_eq!(read_now(&rig.memory, &json!({"project": "main"})).unwrap()["state"], "not_connected");
        rig.sign_in();
        let second_answer = read_now(&rig.memory, &json!({"project": "main"})).unwrap();
        let second_text = second_answer["signIn"].as_str().unwrap();
        assert_ne!(first, second_text);
        assert!(second_text.starts_with(&format!("{run}:")));
        let second = rig.memory.sign_in_number();
        // A sign-in that changes between reading its number and the lookup: what was kept is not given
        assert!(kept_under(&rig.memory, second, "main").unwrap().is_ok());
        rig.memory.disconnect();
        rig.sign_in();
        assert_eq!(kept_under(&rig.memory, second, "main").unwrap().unwrap(), rows_changed("main"));
    }

    /// Review 19220 P2: the page names the sign-in its project was chosen
    /// under, which it binds to before keeping or reading the project
    /// (`work_sign_in`); under another, memory is asked nothing, kept answers included
    #[test]
    fn a_project_chosen_under_another_sign_in_is_not_read() {
        let rig = connected();
        let a = sign_in_now(&rig.memory).unwrap()["signIn"].clone();
        assert_eq!(read(&rig.memory, &json!({"project": "a-secret-plan", "signIn": a})).unwrap()["state"], "ok");
        rig.memory.disconnect();
        assert_eq!(sign_in_now(&rig.memory).unwrap()["state"], "not_connected");
        rig.sign_in();
        let sent = rig.sent("work_list");
        assert_eq!(read(&rig.memory, &json!({"project": "a-secret-plan", "signIn": a})).unwrap(), rows_changed("a-secret-plan"));
        // Another run of the service, or a sign-in the page made up
        assert_eq!(read(&rig.memory, &json!({"project": "a-secret-plan", "signIn": "another-run:0"})).unwrap(), rows_changed("a-secret-plan"));
        assert_eq!(rig.sent("work_list"), sent);
        // A project chosen now is bound to B's sign-in first
        let b = sign_in_now(&rig.memory).unwrap()["signIn"].clone();
        assert_ne!(a, b);
        assert_eq!(read(&rig.memory, &json!({"project": "main", "signIn": b})).unwrap()["state"], "ok");
    }

    /// Review round 8 P2, the exact sequence: a poll fails; A chooses another
    /// project and its first read fails too; B connects; the next poll comes
    /// without a sign-in, as from a page that lost it. The service refuses it
    /// (`changed`) and asks memory nothing: a read is never taken as a fresh
    /// choice under the sign-in there is
    #[test]
    fn a_poll_that_lost_its_sign_in_is_refused_after_another_sign_in_came() {
        let rig = connected();
        rig.memory.work.after_fail.store(0, Ordering::Relaxed);
        let a = sign_in_now(&rig.memory).unwrap()["signIn"].clone();
        assert_eq!(read(&rig.memory, &json!({"project": "main", "signIn": a})).unwrap()["state"], "ok");
        // (1) A poll fails
        rig.memory.work.fresh.store(0, Ordering::Relaxed);
        rig.answer("work_list", json!({"content": [{"type": "text", "text": "down"}], "isError": true}));
        assert!(read(&rig.memory, &json!({"project": "main", "signIn": a})).is_err());
        // (2) A chooses another project; its first read fails too
        assert!(read(&rig.memory, &json!({"project": "a-secret-plan", "signIn": a})).is_err());
        project(&rig);
        // (3) B connects
        rig.memory.disconnect();
        rig.sign_in();
        let sent = (rig.sent("work_list"), rig.sent("work_blocked"));
        // (4) The next poll names no sign-in, or an empty or a made-up one
        for lost in [json!({"project": "a-secret-plan"}), json!({"project": "a-secret-plan", "signIn": null}), json!({"project": "a-secret-plan", "signIn": ""}), json!({"project": "a-secret-plan", "signIn": 7})] {
            assert_eq!(read(&rig.memory, &lost).unwrap(), rows_changed("a-secret-plan"), "{lost}");
        }
        // The one it was chosen under: refused too
        assert_eq!(read(&rig.memory, &json!({"project": "a-secret-plan", "signIn": a})).unwrap(), rows_changed("a-secret-plan"));
        assert_eq!((rig.sent("work_list"), rig.sent("work_blocked")), sent);
    }

    #[test]
    fn an_answer_read_across_a_new_sign_in_is_not_shown_or_kept() {
        let rig = connected();
        // A's sign-in, taken before the read starts; its work_list held at the service through the switch (review round 9)
        let a = json!({"project": "main", "signIn": identity(rig.memory.sign_in_number())});
        let (came, go) = rig.hold_tool("work_list");
        let memory = rig.memory.clone();
        let reading = std::thread::spawn(move || read(&memory, &a));
        came.recv_timeout(crate::memory::tests::HEARD).expect("A's read never came");
        rig.memory.disconnect();
        rig.sign_in();
        let _ = go.send(());
        // The page drops the project it chose under the other sign-in
        assert_eq!(reading.join().unwrap().unwrap(), rows_changed("main"));
        // Nothing of it was kept for the new sign-in
        let asked = rig.calls("work_list").len();
        assert_eq!(read_now(&rig.memory, &json!({"project": "main"})).unwrap()["state"], "ok");
        assert_eq!(rig.calls("work_list").len(), asked + 1);
    }

    #[test]
    fn text_is_cut_by_characters() {
        assert_eq!(cut("äöü", 2), "äö…");
        assert_eq!(cut("abc", 3), "abc");
        assert_eq!(ms(&json!("2026-12-09T14:18:27.422041Z")), json!(1796825907422u64));
        assert_eq!(ms(&json!("yesterday")), Value::Null);
    }
}
