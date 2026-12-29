//! Hosted terminals, app side. Terminal bytes go straight to the runner;
//! sessions, their state and resuming go through the harness service. The
//! webview starts sessions only from launch profiles — never raw argv — in a directory the
//! user opened, a directory from session history, or the home folder
//! (docs/AGENT_HARNESS_DESIGN.md, 05 · Trust).

use crate::auto_roots;
use crate::harness;
use crate::runner::{self, Client};
use crate::session_commands::SessionState;
use crate::task_copy::{one_line, quoted_text};
use crate::AccessState;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::ipc::{Channel, InvokeBody, InvokeResponseBody, Request};
use tauri::State;

/// Pasted images are removed after two weeks, at the next paste
const PASTED_IMAGE_KEPT: std::time::Duration = std::time::Duration::from_secs(14 * 86_400);
const MAX_PASTED_IMAGE: usize = 30 * 1024 * 1024;

#[derive(Default)]
pub struct HarnessState {
    views: views::Views,
    next_view: AtomicU64,
    told: Told,
    /// Sessions whose input box may hold a line the person has not sent (MCR-85)
    drafts: std::sync::Arc<Mutex<BTreeMap<String, Draft>>>,
    /// The address each cockpit link question showed (MCR-457, MCR-25):
    /// `ref_open` and `open` open only that one
    asked_refs: std::sync::Arc<Mutex<AskedRefs>>,
}

/// The link questions the page shows, each by a number of its own, used
/// once: two questions for the same link (two panels, or a click again
/// after Settings → Links changed) are two entries, so an Open never opens
/// what another question showed (review of c712990)
#[derive(Default)]
struct AskedRefs {
    next: u64,
    /// Question → (the ids of the reference, action or need, the link it showed)
    shown: BTreeMap<u64, (String, Value)>,
}

impl AskedRefs {
    /// A new question for the link `key` that showed `link`: its number. The oldest go past `MAX_ASKED_REFS`.
    fn ask(&mut self, key: String, link: Value) -> u64 {
        while self.shown.len() >= MAX_ASKED_REFS {
            self.shown.pop_first();
        }
        self.next += 1;
        self.shown.insert(self.next, (key, link));
        self.next
    }

    /// What `question` showed, once, if it was asked for the link `key`
    fn answer(&mut self, question: Option<u64>, key: &str) -> Option<Value> {
        let (asked_for, shown) = self.shown.remove(&question?)?;
        (asked_for == key).then_some(shown)
    }
}

/// At most this many link questions are remembered; the oldest is
/// forgotten, and its Open says to click again
const MAX_ASKED_REFS: usize = 32;

/// The address `ref_open` or `open` opens: that of `link`, the service's answer now, if
/// it is in every part what the question showed (host, path, query and whether
/// it warned). Anything else is refused
fn still_shown<'a>(shown: &Value, link: &'a Value) -> Result<&'a str, String> {
    let href = link["href"].as_str().ok_or("The service named no link")?;
    if link != shown {
        return Err("The address changed, or Settings → Links did, since you were asked: click the link again".into());
    }
    Ok(href)
}

/// The answer to `link` and `ref_link`: what the service `found`, and the
/// number of the question that shows it. Opens nothing
fn link_question(asked: &Mutex<AskedRefs>, key: String, found: &Value) -> Result<Value, String> {
    let link = &found["link"];
    link["href"].as_str().ok_or("The service named no link")?;
    let question = runner::lock(asked).ask(key, link.clone());
    Ok(json!({ "link": link, "written": found["written"].as_bool().unwrap_or(false), "question": question }))
}

/// The link `open` and `ref_open` may open: what `question` showed for `key`,
/// and what the service, asked again, still `finds`
fn link_to_open(asked: &Mutex<AskedRefs>, question: Option<u64>, key: &str, finds: impl FnOnce() -> Result<Value, String>) -> Result<Value, String> {
    let shown = runner::lock(asked).answer(question, key).ok_or("Click the link again: its question is no longer known here")?;
    let link = finds()?["link"].clone();
    still_shown(&shown, &link)?;
    Ok(link)
}

/// Whether a session's input box may hold text the person typed and has not
/// sent, told from the keys `terminal_input` writes (MCR-85): the harness
/// service types notices and tasks into idle sessions and never sees a key, so
/// the app is the witness. It errs towards "unsent": a notice typed into a
/// half-written line is submitted with it.
#[derive(Default)]
struct Draft {
    /// Printable characters typed and not taken back with Backspace
    chars: usize,
    /// Something happened that the count cannot follow (a paste, a recalled
    /// line, a word deleted): unsent until Enter or Ctrl+C
    unknown: bool,
    /// The last key typed a `\`: an Enter now breaks the line in Claude Code and Qwen Code
    backslash: bool,
    /// Earlier lines stepped back to with Up from an empty box and not yet
    /// stepped forward again with Down
    recalled: usize,
    /// When the service was last told of this line
    told: Option<std::time::Instant>,
    /// A thread is telling the service again after a call that failed
    retrying: bool,
    /// When the last key reached this count (ms since 1970), for `prune`
    last_key: u64,
}

/// While the person types on, the service is told again this often. It may
/// have dropped the word (a key that answered a question is no line, and
/// only the service knows that a session asks), or have been away.
const DRAFT_RETELL: std::time::Duration = std::time::Duration::from_secs(1);

impl Draft {
    fn unsent(&self) -> bool {
        self.unknown || self.chars > 0 || self.recalled > 0
    }

    /// Exactly one plain character, as a key that answers a question is (MCR-375)
    fn one(&self) -> bool {
        !self.unknown && self.recalled == 0 && self.chars == 1
    }

    /// One chunk the person typed. Returns whether the service is told of the
    /// line now: at an Enter, when a line begins or ends, when the one key a
    /// question could have taken gets company (MCR-375), and every `DRAFT_RETELL`
    fn typed(&mut self, data: &str) -> bool {
        let (was, one, last) = (self.unsent(), self.one(), self.last_key);
        self.key(data);
        // Nobody typed a report; and no two keys have the same time (`settle`)
        self.last_key = if Self::report(data) { last } else { runner::now_ms().max(last + 1) };
        let unsent = self.unsent();
        let tell = data == "\r" || was != unsent || (unsent && ((one && !self.one()) || self.told.is_none_or(|at| at.elapsed() >= DRAFT_RETELL)));
        if unsent && tell {
            self.told = Some(std::time::Instant::now());
        }
        tell
    }

    /// What the service is told of a session's line, if there is one
    fn word(draft: Option<&Draft>, op: &str, id: &str) -> Value {
        json!({"op": op, "id": id, "draft": draft.is_some_and(Draft::unsent), "one": draft.is_some_and(Draft::one)})
    }

    /// What xterm sends by itself and nobody typed: focus and mouse reports,
    /// and its answers to the agent's questions (`banner::report_kind`, the
    /// one place that tells them from keys).
    fn report(data: &str) -> bool {
        crate::banner::report_kind(data).is_some()
    }

    /// One chunk as xterm sends it: a key, a key's escape sequence or a paste.
    fn key(&mut self, data: &str) {
        if Self::report(data) {
            // Nobody typed it
            return;
        }
        let breaks = std::mem::replace(&mut self.backslash, data.trim_end_matches("\x1b[201~").ends_with('\\'));
        // Enter sends the line, or breaks it after a `\`; Ctrl+C empties the box in Claude Code and Codex
        if data == "\r" || data == "\x03" {
            *self = Draft { told: self.told, retrying: self.retrying, unknown: breaks && data == "\r", ..Draft::default() };
        } else if let Some(pasted) = data.strip_prefix("\x1b[200~") {
            self.unknown |= pasted != "\x1b[201~";
        } else if data.starts_with('\x1b') {
            // Up recalls an earlier line into an empty box and Down steps
            // forward again, to the empty box after as many (xterm also sends
            // them for the wheel on an alternate screen: scrolling back and
            // forth must not leave a line). Any other sequence in a line that
            // has text may move or delete more than the count knows
            // (Alt+Backspace); Escape too, which empties the box only when
            // pressed twice and only in some agents
            let stepping = self.chars == 0 && !self.unknown;
            match data {
                "\x1b[A" | "\x1bOA" if stepping => self.recalled += 1,
                "\x1b[B" | "\x1bOB" if stepping => self.recalled = self.recalled.saturating_sub(1),
                _ => self.unknown |= self.unsent(),
            }
        } else {
            // Text typed into a recalled line: no longer a matter of stepping
            self.unknown |= self.recalled > 0;
            for c in data.chars() {
                match c {
                    '\x7f' | '\x08' => self.chars = self.chars.saturating_sub(1),
                    c if c >= ' ' => self.chars += 1,
                    // A line break inside a chunk is pasted text
                    '\r' | '\n' => self.unknown = true,
                    // Ctrl+U, Ctrl+W, Tab and the like: only a line with text can change
                    _ => self.unknown |= self.unsent(),
                }
            }
        }
    }
}

/// The service's word on a line the app told it of (MCR-122). Where the app
/// said "unsent" and the service keeps no draft, the keys answered a question
/// the session asked (a digit at a permission menu): the app forgets its
/// count, or it would tell the same line again at the next key and hold every
/// message and task until Enter. A key typed while the call was under way
/// (the last key is not `last_key` any more) is no part of that answer, and
/// the count stays (MCR-375). `kept`: the word ended nothing, because the line
/// stands behind a question (MCR-375): what is in the box is unknown here until
/// the next Enter. A service of an earlier build answers without these, and
/// nothing changes.
fn settle(drafts: &mut BTreeMap<String, Draft>, id: &str, told_unsent: bool, last_key: u64, answer: &Value) {
    if answer["kept"] == true {
        drafts.entry(id.into()).or_default().unknown = true;
    } else if told_unsent && answer["draft"] == false && drafts.get(id).is_some_and(|draft| draft.last_key == last_key) {
        drafts.remove(id);
    }
}

/// Tell the service of a session's line as it is now, and take its answer.
/// Returns whether that line was unsent, with the service's error if it gave none.
fn tell_line(drafts: &Mutex<BTreeMap<String, Draft>>, op: &str, id: &str, call: impl Fn(Value) -> Result<Value, String>) -> Result<(), bool> {
    let (word, last_key) = drafts.lock().map_or((Draft::word(None, op, id), 0), |drafts| (Draft::word(drafts.get(id), op, id), drafts.get(id).map_or(0, |draft| draft.last_key)));
    let unsent = word["draft"] == true;
    let answer = call(word).map_err(|_| unsent)?;
    if let Ok(mut drafts) = drafts.lock() {
        settle(&mut drafts, id, unsent, last_key, &answer);
    }
    Ok(())
}

/// After a word about an unsent line did not reach the service (it restarts
/// at every rebuild): say it again every `pause` while the line is unsent,
/// until a call succeeds or `tries` are used up. Without it a first key told
/// to nobody, followed by a pause, would leave no hold.
fn retell(drafts: std::sync::Arc<Mutex<BTreeMap<String, Draft>>>, id: String, pause: std::time::Duration, tries: usize, call: impl Fn(Value) -> Result<Value, String> + Send + 'static) {
    let begun = drafts.lock().is_ok_and(|mut drafts| drafts.get_mut(&id).is_some_and(|draft| draft.unsent() && !std::mem::replace(&mut draft.retrying, true)));
    if !begun {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..tries {
            std::thread::sleep(pause);
            let unsent = drafts.lock().is_ok_and(|drafts| drafts.get(&id).is_some_and(Draft::unsent));
            if !unsent || tell_line(&drafts, "operator_draft", &id, &call).is_ok() {
                break;
            }
        }
        if let Ok(mut drafts) = drafts.lock() {
            if let Some(draft) = drafts.get_mut(&id) {
                draft.retrying = false;
            }
        }
    });
}

/// The word to the service about what the person did in a session's terminal
/// (pressed Enter; has an unsent line or no longer has), kept off the command
/// that wrote the key: one worker thread makes the calls, and a session that
/// already waits to be told is not queued twice (an Enter among the keys is
/// kept). A session is taken off the waiting list before its call starts, so
/// a key during the call is told again. The worker ends when the state is dropped.
#[derive(Default)]
struct Told {
    queue: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    /// Session id to whether an Enter is among what is to be told
    waiting: std::sync::Arc<Mutex<BTreeMap<String, bool>>>,
}

impl Told {
    /// Never blocks on `call`, which runs on the worker (and is used only by the first one started).
    fn tell(&self, id: String, enter: bool, call: impl Fn(&str, bool) + Send + 'static) {
        let Ok(mut queue) = self.queue.lock() else { return };
        let Ok(mut waiting) = self.waiting.lock() else { return };
        if let Some(entered) = waiting.get_mut(&id) {
            *entered |= enter;
            return;
        }
        waiting.insert(id.clone(), enter);
        let id = match queue.as_ref().map(|tx| tx.send(id.clone())) {
            Some(Ok(())) => return,
            // The worker is gone, and what it had queued with it
            Some(Err(unsent)) => {
                waiting.clear();
                waiting.insert(id, enter);
                unsent.0
            }
            None => id,
        };
        drop(waiting);
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let _ = tx.send(id);
        *queue = Some(tx);
        let waiting = self.waiting.clone();
        std::thread::spawn(move || {
            for id in rx {
                let enter = waiting.lock().ok().and_then(|mut waiting| waiting.remove(&id)).unwrap_or(false);
                call(&id, enter);
            }
        });
    }
}

fn socket() -> Result<PathBuf, String> {
    crate::get_config_dir().map(|d| d.join("runner.sock")).map_err(|e| e.message)
}

fn config_dir() -> Result<PathBuf, String> {
    crate::get_config_dir().map_err(|e| e.message)
}

/// Socket I/O off the async runtime (and never on the main thread).
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// Terminal plumbing goes straight to the runner.
fn call(req: Value) -> Result<Value, String> {
    let socket = socket()?;
    runner::ensure(&socket)?;
    Client::connect(&socket)?.call(req)
}

static WINDOW_GENERATION: OnceLock<Option<u64>> = OnceLock::new();

// The clock is shared by app processes on this boot. Wall time can step back,
// and Rust's Instant does not expose a value to compare across processes.
#[cfg(unix)]
fn monotonic_ticks() -> Option<u64> {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    (unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) } == 0)
        .then(|| time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64)
}

#[cfg(windows)]
fn monotonic_ticks() -> Option<u64> {
    use windows_sys::Win32::System::Performance::QueryPerformanceCounter;
    let mut ticks = 0;
    (unsafe { QueryPerformanceCounter(&mut ticks) } != 0).then_some(ticks as u64)
}

fn with_window_generation(mut req: Value) -> Value {
    if let Some(generation) = *WINDOW_GENERATION.get_or_init(monotonic_ticks) {
        req["windowGeneration"] = json!(generation);
    }
    req
}

/// Tell a running harness as soon as this window starts. Opening the app does
/// not start the background units. If the harness is away, its first ordinary
/// draft request carries the same generation.
pub fn window_opened() {
    let req = with_window_generation(json!({"op": "window_opened"}));
    std::thread::spawn(move || {
        // A service of another build is restarted before the page asks it anything (MCR-251 S3)
        settle_service();
        if let Ok(mut client) = config_dir().and_then(|dir| Client::connect(&harness::socket(&dir))) {
            let _ = client.call(req);
        }
    });
}

/// The app's one look per process at the running service's build: another
/// build of this app's own is restarted (MCR-251 S3, D7 a). Calls wait for it.
fn settle_service() {
    if let Ok(dir) = config_dir() {
        crate::upgrade::settle(&crate::upgrade::Real { dir: &dir });
    }
}

/// Sessions, their state and resuming go through the harness service, every
/// request through its ladder gate (`launch_gate`, MCR-407): a service of an
/// earlier build is sent no launch of a line the ladder changed.
fn service(req: Value) -> Result<Value, String> {
    settle_service();
    harness::call(&config_dir()?, with_window_generation(req))
}

/// Where New agent starts a session: a folder the person opened, the home folder, or one an agent worked in
fn starts_sessions(access: &AccessState, sessions: &SessionState, dir: &std::path::Path) -> bool {
    let home = dirs::home_dir().and_then(|h| dunce::canonicalize(h).ok());
    access.may_list(dir) || home.as_deref() == Some(dir) || sessions.index.lock().map(|i| i.knows_directory(dir)).unwrap_or(false)
}

const UNIT_FOLDER: &str = "Start a unit in a folder you opened, your home folder, or a folder an agent worked in";

/// A unit's repository, by its canonical name only. A Local unit starts where a session does
/// (`local` is that rule; owner, 20 Dec 2026, MCR-676). A Work project's is a folder the person
/// opened: a path the page suggests or a person types grants nothing, and a subfolder's grant
/// does not reach its parent.
fn unit_repository(access: &AccessState, repository: &str, local: Option<&dyn Fn(&std::path::Path) -> bool>) -> Result<(), String> {
    let dir = dunce::canonicalize(repository).map_err(|e| e.to_string())?;
    let named = dir.to_str() == Some(repository) && dir.is_dir();
    match local {
        Some(starts) if named && starts(&dir) => Ok(()),
        Some(_) => Err(UNIT_FOLDER.into()),
        None if named && access.may_list(&dir) => Ok(()),
        None => Err("Choose the repository with the folder picker".into()),
    }
}

/// Why `repository` cannot hold a unit's checkouts, asked of Git before the opt-in and not
/// at the first launch: a member of a unit with a base starts in a worktree of the checkout's
/// top folder. A Local unit with no base makes no checkout and is not asked (MCR-676).
fn unit_root(repository: &str) -> Option<String> {
    let dir = std::path::Path::new(repository);
    match crate::changes::top(&crate::changes::SharedGit::started(), dir) {
        Ok(Some(top)) if top == dir => None,
        Ok(_) => Some(format!("{repository} is not the top folder of a Git checkout. Choose the checkout's top folder")),
        Err(e) => Some(format!("Git did not answer for {repository}: {e}")),
    }
}

/// Where the fetch has its temporary repository: no sandboxed session may write there. On macOS the
/// per-user temporary folder is open to a Codex of the operator's, the cache folder is not
/// (`session_tmp`).
fn unit_fetch_folder() -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    return crate::session_tmp::cache().map(|cache| cache.join("agent-mcr-fetch")).map_err(|e| e.to_string());
    #[cfg(not(target_os = "macos"))]
    config_dir().map(|config| config.join("fetch"))
}

/// For a check or a start: the fetch and all it asks of Git.
const UNIT_FETCH: std::time::Duration = std::time::Duration::from_secs(30);

/// A Work unit's repository as Git answers for it now.
#[derive(Debug, Clone, PartialEq)]
struct UnitGround {
    /// The project page the lead pushes to, with what is not usual in an SSH address of it
    remote: String,
    /// What the members start from, if it was fetched just now (MCR-794). Its subject is cleaned
    base: Option<crate::git::Base>,
}

/// What stands in the way of a unit in this repository, or what it starts from. Asked where members
/// get checkouts (with no base they work in the folder itself, whatever it is) and where the question gives
/// an approval, which holds for one remote (MCR-795). A Work unit's
/// base is fetched here, in the app, with no lock held: the service and the runner have no network.
/// `fetch` finds the folder for that, None for a check that asks for no fetch: no network then.
fn unit_ground(checked: &harness::unit_runtime::Request, fetch: Option<&dyn Fn() -> Result<PathBuf, String>>) -> Result<Option<UnitGround>, String> {
    if !(checked.prepares() || checked.gives_approval()) || checked.shared() {
        return Ok(None);
    }
    let repository = &checked.repository;
    if let Some(why) = unit_root(repository) {
        return Err(why);
    }
    if checked.local {
        return Ok(None);
    }
    let origin = crate::git::origin(repository)?;
    let remote = origin.to_string();
    if !checked.needs_fetched_base() {
        return Ok(Some(UnitGround { remote, base: None }));
    }
    checked.base_name()?;
    let Some(folder) = fetch else {
        return Ok(Some(UnitGround { remote, base: None }));
    };
    let folder = folder().map_err(|why| format!("Base branch {}: no private folder for the fetch: {why}", checked.base()))?;
    // A start says what it starts from; which branch the remote calls its own is for the form
    let own = !checked.work_start();
    let mut base = crate::git::fetch_branch(std::path::Path::new(repository), &origin.address, checked.base(), &folder, own, UNIT_FETCH)
        .map_err(|why| format!("Base branch {}: {why}", checked.base()))?;
    base.subject = one_line(&base.subject, 120);
    Ok(Some(UnitGround { remote, base: Some(base) }))
}

/// What the app asks for a unit's step
struct UnitQuestion {
    text: String,
    /// The buttons that agree and that do not, for a launch: neither Return nor Escape agrees then. None for another
    /// step, which gives no approval
    launch: Option<(&'static str, &'static str)>,
}

/// What the app asks for a unit's step, or why it asks nothing: a confirmation is never asked for a
/// step that cannot follow. `ground` is the repository as Git answered for it, with a Work unit's remote.
/// The service checks a launch first, a start's item included (MCR-677), and `request` then carries that check
fn unit_question(
    checked: &harness::unit_runtime::Request,
    request: &mut Value,
    ground: &Result<Option<UnitGround>, String>,
    ask: impl Fn(Value) -> Result<Value, String>,
) -> Result<Option<UnitQuestion>, String> {
    let question = checked.question();
    if question.is_none() && !checked.gives_approval() {
        // A Local start is asked nothing (MCR-676): what would refuse its question refuses the start
        return if checked.unasked_start() { ground.clone().map(|_| None) } else { Ok(None) };
    }
    let ground = ground.as_ref().map_err(String::clone)?;
    if checked.gives_approval() && ground.is_none() {
        return Err("The remote of this checkout was not read. Check the project again".into());
    }
    if checked.work_start() && !ground.as_ref().is_some_and(|ground| ground.base.is_some()) {
        return Err("The base branch was not fetched. Check the project again".into());
    }
    if !checked.starts_member() {
        return Ok(question.map(|text| UnitQuestion { text, launch: None }));
    }
    let mut preview = request.clone();
    preview["action"] = json!("status");
    if !checked.prepares() {
        // The check is of the folder, the charter and what the run's start showed
        for part in ["target", "head"] {
            preview.as_object_mut().ok_or("Expected a Units request")?.remove(part);
        }
    }
    let status = ask(json!({"op":"unit_runtime","request":preview}))?;
    if let Some(ground) = ground.as_ref().filter(|_| checked.gives_approval()) {
        // One question for all that is missing (MCR-795). The launch is held to what it shows, not to an earlier check of
        // the page: the approval, what the members get, and a start's manifest (MCR-796)
        let launch = checked.launch(&status, &ground.remote, ground.base.as_ref())?;
        (request["standing"], request["covered"]) = (json!(launch.standing), launch.covered);
        if let Some(manifest) = launch.manifest {
            request["manifest"] = json!(manifest);
        }
        return Ok(Some(UnitQuestion { text: launch.text, launch: Some((launch.yes, launch.no)) }));
    }
    request["covered"] = checked.shown(&status)?;
    // Whether an auto-mode root covers the members' folder now, as the check says it (MCR-669)
    let auto = status["autoMode"].as_str().map(|auto| format!("\n\n{auto}")).unwrap_or_default();
    Ok(question.map(|text| UnitQuestion { text: format!("{text}{auto}"), launch: None }))
}

/// The branch `repository`'s checkout is on: the base a one-click Local start takes (MCR-676).
/// None on a detached head, outside Git, or for a name the service takes for no base: there
/// the start names no base and the unit's members work in the folder itself. Git that could not
/// run or ran out of time is an error: nobody read whether there is a branch.
fn unit_branch(git: &dyn crate::changes::Git, repository: &str) -> Result<Option<String>, String> {
    let args = ["symbolic-ref", "--quiet", "--short", "HEAD"].map(String::from);
    let Some(out) = git.run(std::path::Path::new(repository), &args, 512)? else { return Ok(None) };
    let Ok(name) = String::from_utf8(out.stdout) else { return Ok(None) };
    let name = name.trim();
    let plain = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b));
    Ok((plain && !out.truncated).then(|| name.to_string()))
}

/// The base a one-click Local start takes in `repository` (owner, 20 Dec 2026, MCR-676): its
/// branch, when the folder is a checkout's top folder on one that has a commit. None inside a
/// checkout, outside Git, on a detached head or in a repository with no commit yet (no worktree
/// can be made from its branch): a unit starts there too, with no base, and works in the folder
/// itself. So does one in a folder Git refuses to read (an owner it does not trust, say): Git's
/// refusal looks like "not a work tree" here, and Git refuses the members there as well. Git
/// that could not run or ran out of time is an error and not "no branch": the page starts
/// nothing then, so a checkout nobody had time to read is not worked in without its worktrees.
/// Known limit: Git that is not installed is such an error as well, so no unit starts in any
/// folder there, one outside every repository included.
fn unit_base(git: &dyn crate::changes::Git, repository: &str) -> Result<Option<String>, String> {
    let dir = std::path::Path::new(repository);
    let unread = |e: String| format!("Git did not answer for {repository}: {e}");
    if crate::changes::top(git, dir).map_err(unread)?.as_deref() != Some(dir) {
        return Ok(None);
    }
    let Some(branch) = unit_branch(git, repository).map_err(unread)? else { return Ok(None) };
    let born = ["rev-parse", "--verify", "--quiet", "HEAD"].map(String::from);
    Ok(git.run(dir, &born, 512).map_err(unread)?.map(|_| branch))
}

/// The base a Work unit's form offers: the branch the remote calls its own, as the checkout last
/// heard of it (`refs/remotes/origin/HEAD`; owner, 27 Dec 2026, MCR-794). Read locally. None when
/// the checkout does not say, as one made with `git init` and `git remote add`.
fn unit_default(git: &dyn crate::changes::Git, repository: &str) -> Result<Option<String>, String> {
    let args = ["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"].map(String::from);
    let out = git.run(std::path::Path::new(repository), &args, 512).map_err(|e| format!("Git did not answer for {repository}: {e}"))?;
    let name = out.filter(|out| !out.truncated).and_then(|out| String::from_utf8(out.stdout).ok());
    Ok(name.and_then(|name| name.trim().strip_prefix("refs/remotes/origin/").map(str::to_owned)))
}

#[tauri::command]
pub async fn unit_default_base(repository: String, access: State<'_, AccessState>) -> Result<Option<String>, String> {
    unit_repository(&access, &repository, None)?;
    blocking(move || {
        let config = config_dir()?;
        if !crate::features::on(&config, None, crate::features::WORK_UNITS) || runner::consent(&config) != Some(true) {
            return Err("Enable Agent Units and background processes first".into());
        }
        unit_default(&crate::changes::SharedGit::started(), &repository)
    })
    .await
}

/// Whether a path that nobody chose stays, as it is written, in a folder the person opened: then it may be looked at
fn stays_in_opened(access: &AccessState, path: &std::path::Path) -> bool {
    if path.components().any(|part| part == std::path::Component::ParentDir) || !access.may_list(path) {
        return false;
    }
    // From the top down, so that no part is asked for through a link. An opened folder's own name has none
    let mut parts: Vec<_> = path.ancestors().collect();
    parts.reverse();
    !parts.into_iter().any(std::path::Path::is_symlink)
}

/// A session's draft for the start form (MCR-822). Its checkout is a value of the form only where the person opened that
/// folder before; otherwise it is `checkoutNamed`, a text to show, and the person chooses one. A folder that was not
/// opened is not looked at: neither what `..` nor what a link leads to. It asks the file system, so not on the main thread
fn unit_draft_shown(mut draft: Value, access: &AccessState) -> Value {
    let opened = |dir: &str| stays_in_opened(access, std::path::Path::new(dir)) && unit_repository(access, dir, None).is_ok();
    if let Some(named) = draft["checkout"].as_str().filter(|dir| !opened(dir)).map(str::to_owned) {
        draft["checkout"] = Value::Null;
        draft["checkoutNamed"] = json!(named);
    }
    draft
}

/// One draft, by the id of its row in Needs you or in Work. It grants nothing and starts nothing
#[tauri::command]
pub async fn unit_draft(app: tauri::AppHandle, draft: String) -> Result<Value, String> {
    use tauri::Manager;
    blocking(move || {
        let config = config_dir()?;
        if !crate::features::on(&config, None, crate::features::WORK_UNITS) || runner::consent(&config) != Some(true) {
            return Err("Enable Agent Units and background processes first".into());
        }
        Ok(unit_draft_shown(service(json!({"op":"unit_draft","draft":draft}))?, &app.state::<AccessState>()))
    })
    .await
}

/// A request as the page sent it, without what only the app may say: the base commit, the manifest and the approval the
/// operator was shown. And without what is for the app alone: `fetch`, which the page sends for a click only: Continue or Check again in the start form, Check project in Unit runs (MCR-794).
/// Whether it was there.
fn unit_request(mut request: Value) -> Result<(harness::unit_runtime::Request, Value, bool), String> {
    let fetch = request.as_object_mut().is_some_and(|fields| {
        fields.remove("baseCommit");
        fields.remove("manifest");
        fields.remove("standing");
        fields.remove("fetch") == Some(json!(true))
    });
    Ok((harness::unit_runtime::Request::parse(request.clone())?, request, fetch))
}

/// One step of a unit once the folder and the consent are checked: what Git says, the question,
/// then the service. A start always fetches, a check only when the page asks for it, which it does for a click. The form's own check asks no network.
fn unit_step(
    checked: &harness::unit_runtime::Request,
    mut request: Value,
    fetch: bool,
    folder: impl Fn() -> Result<PathBuf, String>,
    service: impl Fn(Value) -> Result<Value, String>,
    confirmed: impl FnOnce(UnitQuestion) -> bool,
) -> Result<Value, String> {
    let ground = unit_ground(checked, (fetch || checked.work_start()).then_some(&folder as &dyn Fn() -> Result<PathBuf, String>));
    if let Some(question) = unit_question(checked, &mut request, &ground, &service)? {
        if !confirmed(question) {
            return Err("Cancelled".into());
        }
    }
    let base = ground.as_ref().ok().and_then(|ground| ground.as_ref()?.base.as_ref());
    if let Some(base) = base.filter(|_| checked.work_start()) {
        request["baseCommit"] = json!(base.commit);
    }
    use harness::unit_runtime::question;
    let mut out = service(json!({"op":"unit_runtime","request":request}))?;
    // A check shows both with the service's own answer; a history in recovery has no blockers to add to
    match ground {
        Ok(Some(ground)) => {
            // `origin` can change while the fetch waits: one remote's commit is never shown beside another's name and approval
            let moved = if ground.base.is_some() && out["remote"] != ground.remote {
                Some("The remote of this checkout changed during the check. Check the project again")
            } else if ground.base.as_ref().is_some_and(|base| out["manifest"]["approved"]["base"]["commit"].as_str().is_some_and(|commit| commit != base.commit)) {
                // Another fetch in this checkout came between: the manifest beside the commit would be of another one
                Some("The base branch moved during the check. Check the project again")
            } else {
                None
            };
            if let Some((blockers, why)) = out["blockers"].as_array_mut().zip(moved) {
                blockers.push(json!(why));
            }
            // Said by the check, not first by the launch that would ask nothing
            let crowded = question::too_many_runs(&out).filter(|_| checked.prepares());
            if let Some((blockers, why)) = out["blockers"].as_array_mut().zip(crowded) {
                blockers.push(json!(why));
            }
            if let Some(base) = ground.base.filter(|_| moved.is_none()) {
                out["base"] = json!({"commit":base.commit,"date":base.date,"subject":base.subject,"behind":base.behind,"own":base.own});
            }
        }
        Ok(None) => {}
        Err(why) => {
            // The service reads the remote too, and may have said the same of it
            if let Some(blockers) = out["blockers"].as_array_mut().filter(|said| !said.contains(&json!(why))) {
                blockers.push(json!(why));
            }
        }
    }
    Ok(out)
}

/// No general create fields cross this boundary. The service builds the
/// launch from its own role selection, run record and checked definition.
#[tauri::command]
pub async fn unit_runtime(app: tauri::AppHandle, request: Value, access: State<'_, AccessState>, sessions: State<'_, SessionState>) -> Result<Value, String> {
    let (checked, request, fetch) = unit_request(request)?;
    let as_session = |dir: &std::path::Path| starts_sessions(&access, &sessions, dir);
    unit_repository(&access, &checked.repository, checked.local.then_some(&as_session))?;
    blocking(move || {
        let config = config_dir()?;
        if !crate::features::on(&config, None, crate::features::WORK_UNITS) || runner::consent(&config) != Some(true) {
            return Err("Enable Agent Units and background processes first".into());
        }
        unit_step(&checked, request, fetch, unit_fetch_folder, service, |question| {
            const TITLE: &str = "Experimental Agent Units";
            match question.launch {
                Some((yes, no)) => agreed(&app, TITLE, question.text, yes, no),
                None => confirmed(&app, TITLE, question.text, "Confirm", true),
            }
        })
    }).await
}

/// The binding Live asks `unit_runtime` with (MCR-670): a member session's, or a repository's
/// local ones. The service answers from its own records. A repository named here is checked
/// as `unit_runtime` checks it; a session's answer grants no folder, the status request does that check.
#[tauri::command]
pub async fn unit_context(session: Option<String>, repository: Option<String>, access: State<'_, AccessState>, sessions: State<'_, SessionState>) -> Result<Value, String> {
    if let Some(repository) = &repository {
        // Only local bindings are asked for by repository
        unit_repository(&access, repository, Some(&|dir| starts_sessions(&access, &sessions, dir)))?;
    }
    blocking(move || {
        let config = config_dir()?;
        if !crate::features::on(&config, None, crate::features::WORK_UNITS) || runner::consent(&config) != Some(true) {
            return Err("Enable Agent Units and background processes first".into());
        }
        let Some(repository) = repository else {
            return service(json!({"op":"unit_context","session":session}));
        };
        let mut out = service(json!({"op":"unit_context","repository":repository}))?;
        // Read here, from the folder checked above: the page names no base of its own for a first run
        match unit_base(&crate::changes::SharedGit::started(), &repository) {
            Ok(Some(branch)) => out["branch"] = json!(branch),
            Ok(None) => {}
            Err(unread) => out["unread"] = json!(unread),
        }
        Ok(out)
    })
    .await
}

#[tauri::command]
pub async fn harness_status() -> Result<Value, String> {
    blocking(|| {
        settle_service();
        let hello = runner::ensure(&socket()?)?;
        let service_info = harness::ensure(&config_dir()?)?;
        let home = dirs::home_dir().map(|h| h.display().to_string()).unwrap_or_default();
        let exe = crate::peer::current_exe().map_err(|e| e.to_string())?.display().to_string();
        // What the user runs once to give an outside agent the supervisor tools
        let supervisor = format!("claude mcp add --scope user agent-mcr-supervisor -- '{}' --supervise", exe.replace('\'', "'\\''"));
        let settings = service(json!({"op": "settings"}))?;
        // Agent profiles for the start menu (MCR-126 P2): ids only reach the service, which loads and checks them itself.
        // Offered while the feature channel has supervision on (features.rs; previews.json can still turn it off, MCR-251),
        // and delivering roles only while delivering leads are on: what is offered, not what the service allows
        let dir = config_dir()?;
        let picker = if crate::features::on(&dir, Some(&settings), crate::features::SUPERVISION) {
            let delivering = crate::features::on(&dir, Some(&settings), crate::features::DELIVERING_LEAD);
            crate::profiles::picker(&dir).into_iter().filter(|p| delivering || p["deliversWithoutAsking"] != json!(true)).collect()
        } else {
            Vec::new()
        };
        let agent_channels: serde_json::Map<String, Value> =
            crate::agents::profiles().iter().map(|p| (p.id.to_string(), json!(crate::features::agent_channel(p.id)))).collect();
        // Every agent is on (MCR-406): `profiles` is every adapter's, `agents` what the page needs of each;
        // an older service that outlived the update still decides by its own switches
        let choices = launch_choices(&settings, crate::profiles::supervisor(&dir).ok().map(|l| l.profile.adapter), picker);
        Ok(json!({ "runner": hello, "service": service_info, "profiles": choices.profiles, "agents": crate::agents::for_page(), "agentProfiles": choices.agent_profiles, "agentChannels": agent_channels, "supervisorAgent": choices.supervisor_agent, "legacyService": choices.legacy, "home": home, "supervisorCommand": supervisor, "outsideSupervisors": settings["outsideSupervisors"], "codexHooks": settings["codexHooks"], "codexHooksReporting": settings["codexHooksReporting"], "programQuery": settings["programQuery"], "turnWaitSeconds": settings["turnWaitSeconds"], "silentSeconds": settings["silentSeconds"], "storeNotice": settings["storeNotice"] }))
    })
    .await
}

/// What the start menus and Open supervisor may offer: what the running
/// service will launch (MCR-406 review r1, P1)
struct LaunchChoices {
    profiles: Value,
    supervisor_agent: Value,
    agent_profiles: Vec<Value>,
    legacy: bool,
}

/// An older service outlives an app update while it keeps sessions (the app
/// speaks N−1). Its `settings` still name its switches, `profiles` (the agents
/// turned on) and `supervisorProfile` (the agent it starts bare): those are
/// what it launches and refuses, so the page offers them, not this build's
/// every agent and its role's Supervisor. Of those, only an agent it starts
/// with this build's line: not Antigravity in `auto`, which this build starts
/// in `accept-edits` (review r2, 2); no role, since that service reads a
/// role from its own files when it starts it; and no new Supervisor, which
/// that service would start bare (review r8). All return once the service is
/// this build's
fn launch_choices(settings: &Value, role_agent: Option<String>, picker: Vec<Value>) -> LaunchChoices {
    // Its `supervisorProfile` marks an older service; what it names is not offered (review r8)
    if settings.get("supervisorProfile").is_none() {
        return LaunchChoices { profiles: json!(crate::agents::profiles()), supervisor_agent: json!(role_agent), agent_profiles: picker, legacy: false };
    }
    let now = crate::agents::profiles();
    let same_line = |p: &Value| now.iter().any(|n| p["id"] == n.id && p["command"] == n.command);
    let enabled: Vec<Value> = settings["profiles"].as_array().into_iter().flatten().filter(|p| same_line(p)).cloned().collect();
    // No role: that service reads a role from its own files when it starts one, so what this page
    // checked is not what it would start (review r5). And no new Supervisor: that service starts one
    // bare, outside its role's rules (its executor limit among them), so only a service that starts
    // the role creates one (review r8). A Supervisor already running stays reachable on the page
    LaunchChoices { profiles: Value::Array(enabled), supervisor_agent: Value::Null, agent_profiles: Vec::new(), legacy: true }
}

/// The service's settings when it runs: what decides which features are in
/// use. Never starts it: before the background question is answered there is none.
fn settings_if_running() -> Option<Value> {
    let dir = config_dir().ok()?;
    let mut client = Client::connect(&harness::socket(&dir)).ok()?;
    client.call(json!({"op": "settings"})).ok()
}

/// Settings → Features and the welcome card: the preset and every feature
/// that is not stable, with whether it is on and in use (features.rs)
#[tauri::command]
pub async fn features_status() -> Result<Value, String> {
    blocking(|| Ok(crate::features::status(&config_dir()?, settings_if_running().as_ref()))).await
}

/// A preset, or one feature's switch. What it changes is what the app offers;
/// a feature that changes what the service does keeps its own confirmation
#[tauri::command]
pub async fn features_set(app: tauri::AppHandle, change: crate::features::Change) -> Result<Value, String> {
    blocking(move || {
        use tauri::Emitter;
        let dir = config_dir()?;
        let settings = settings_if_running();
        let status = crate::features::set(&dir, &change, settings.as_ref())?;
        // Each window runs plugins of its own: all of them load or unload now
        let _ = app.emit(crate::ui_plugins::PLUGINS_POLICY_EVENT, ());
        Ok(status)
    })
    .await
}

/// Every agent and terminal program as the page needs it (`agents::for_page`,
/// MCR-406): asked at start, before any status; no shell, no service
#[tauri::command]
pub fn harness_agents() -> Vec<Value> {
    crate::agents::for_page()
}

/// The programs the login shell finds (`agent_check::installed`): the kept
/// answer, else one check without versions. Null: the shell did not answer
#[tauri::command]
pub async fn harness_agents_installed() -> Result<Option<Vec<&'static str>>, String> {
    blocking(|| Ok(crate::agent_check::installed())).await
}

/// Settings → Roles (MCR-400): the roles file as text, with what the form
/// needs. `saved`: the text is the file's; false: no file yet, the seed is
/// shown. A file that cannot be parsed comes back as text with its error, for
/// the YAML view; one that cannot be read at all (a link, too large) cannot be edited
#[tauri::command]
pub async fn roles_read() -> Result<Value, String> {
    blocking(|| {
        let dir = config_dir()?;
        let read = crate::roles::read(&dir);
        let endpoints = endpoints();
        let agents = crate::roles::agents();
        // Whether the file changed outside this screen: the service keeps what was saved here
        let outside = service(json!({"op": "roles_changed"})).unwrap_or_else(|e| json!({ "unknown": e }));
        Ok(match (&read.text, &read.roles) {
            (_, Ok(file)) => json!({ "text": read.shown(), "saved": read.text.is_some(), "view": crate::roles::view(file, endpoints.as_ref()), "agents": agents, "outside": outside }),
            (Some(text), Err(error)) => json!({ "text": text, "saved": true, "error": error, "agents": agents, "outside": outside }),
            (None, Err(error)) => json!({ "saved": false, "error": error, "unreadable": true, "agents": agents }),
        })
    })
    .await
}

/// The YAML view's text read as roles: the form's data, or the error with its line
#[tauri::command]
pub async fn roles_parse(text: String) -> Result<Value, String> {
    blocking(move || {
        Ok(match crate::roles::parse(&text) {
            Ok(file) => json!({ "view": crate::roles::view(&file, endpoints().as_ref()) }),
            Err(error) => json!({ "error": error }),
        })
    })
    .await
}

/// The form's roles as the file's text, written anew (comments are not kept)
#[tauri::command]
pub async fn roles_render(file: crate::roles::RolesFile) -> Result<Value, String> {
    blocking(move || Ok(json!({ "text": crate::roles::render(&file)?, "view": crate::roles::view(&file, endpoints().as_ref()) }))).await
}

/// Settings → Inference as the roles are checked against it; none when it
/// cannot be read, and the launch reports that
fn endpoints() -> Option<crate::inference::Settings> {
    config_dir().ok().and_then(|d| crate::inference::Settings::load(&d).ok())
}

/// Writes the roles file on the person's Save. No approval (the owner's
/// decision of 2026-12-08); the file must parse and keep the Supervisor. The
/// one question: a save that gives the Supervisor's tools to another agent
/// asks first, as the Supervisor choice in Harnesses did (MCR-406). Nothing
/// writes this file but this Save
#[tauri::command]
pub async fn roles_save(app: tauri::AppHandle, text: String) -> Result<(), String> {
    blocking(move || {
        let dir = config_dir()?;
        if let (now, Some(asked)) = crate::roles::supervisor_agents(&dir, &text) {
            // The question is about the agent that really starts: one that may not hold the seat is refused, and
            // the compiled Claude Supervisor stands in (review r30, 1)
            let label = |id: &str| crate::agents::profiles().into_iter().find(|p| p.id == id).map(|p| p.label.to_string()).unwrap_or_else(|| id.to_string());
            let (next, refused, changes) = crate::roles::seat_change(now.as_deref(), &asked);
            // Every not-saved message names the agent the next Supervisor starts on: the file's, not a Supervisor
            // still running from before an update, which may be another (review r33, 1; r34)
            let stays = label(crate::roles::seat_agent(now.as_deref().unwrap_or("claude")));
            if refused {
                let message = format!(
                    "{} cannot be the Supervisor. The supervisor role will be refused, and the built-in {} Supervisor starts instead.\n\nSave anyway?",
                    label(&asked), label(next)
                );
                if !confirmed(&app, "The Supervisor cannot use this agent", message, "Save anyway", false) {
                    return Err(format!("Not saved: {} cannot be the Supervisor; the next Supervisor starts on {stays}", label(&asked)));
                }
            }
            if changes {
                let message = format!(
                    "Use {} for the next Supervisor session?\n\nThe Supervisor session can create, inspect, and manage agent sessions in Agent MCR. Only choose an agent you trust with those tools.",
                    label(next)
                );
                if !confirmed(&app, "Change the Supervisor's agent?", message, "Change Supervisor", true) {
                    return Err(format!("Not saved: the next Supervisor starts on {stays}"));
                }
            }
        }
        crate::roles::save(&dir, &text)?;
        service(json!({"op": "roles_saved"})).map(|_| ()).map_err(|e| format!("Saved; the service did not note it, so the screen may say the file changed outside it: {e}"))
    })
    .await
}

/// The operator read roles.yaml as it is and takes it as theirs: the notice goes
#[tauri::command]
pub async fn roles_accept() -> Result<(), String> {
    blocking(|| service(json!({"op": "roles_saved"})).map(|_| ())).await
}

#[cfg(target_os = "macos")]
static ROOT_QUESTION: auto_roots::gate::Gate = auto_roots::gate::Gate::new();

/// Settings → Auto mode (MCR-703): every root of auto-mode.json, and whether
/// the file changed outside the app
#[tauri::command]
pub async fn auto_roots_list(window: tauri::WebviewWindow) -> Result<Value, String> {
    auto_roots::main_window(window.label())?;
    blocking(|| {
        let (dir, home) = (config_dir()?, dirs::home_dir().ok_or("No home folder")?);
        // A root on a share that went away must not hold the screen
        let mut all = crate::start_asks::within(crate::start_asks::WAIT, move || Some(auto_roots::list(&dir, &home))).ok_or("The folders in auto-mode.json did not answer in time. Try again.")?;
        all["outside"] = service(json!({"op": "auto_mode_changed"})).unwrap_or_else(|e| json!({ "unknown": e }));
        Ok(all)
    })
    .await
}

/// Add a root: the native picker, then the native question that names what a
/// root gives, then the write. The page gives no folder, no text and no yes
#[tauri::command]
pub async fn auto_roots_add(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Result<Value, String> {
    auto_roots::main_window(window.label())?;
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("Adding a root in the app is on macOS only for now. Edit auto-mode.json yourself.".into())
    }
    #[cfg(target_os = "macos")]
    blocking(move || {
        use auto_roots::add::{self as question, Outcome};
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};
        let pass = ROOT_QUESTION.enter(std::time::Instant::now())?;
        let (dir, home) = (config_dir()?, dirs::home_dir().ok_or("No home folder")?);
        // Grants no document access: the path goes nowhere but to the checks and the question
        let picked = app.dialog().file().set_title("Choose a folder for auto mode").set_directory(&home).set_parent(&window).blocking_pick_folder();
        let Some(picked) = picked else {
            pass.cancelled(std::time::Instant::now());
            return Ok(json!({ "cancelled": true }));
        };
        let picked = picked.into_path().map_err(|e| e.to_string())?;
        let around = question::Around::this_mac(&dir, &home)?;
        // Three buttons, so that neither Return nor Escape adds (`question::DONT`)
        let outcome = auto_roots::add::add(&around, &picked, |text| {
            let answer = app
                .dialog()
                .message(text)
                .title(question::TITLE)
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::YesNoCancelCustom(question::DONT.into(), question::ADD.into(), question::CANCEL.into()))
                .parent(&window)
                .blocking_show_with_result();
            matches!(answer, MessageDialogResult::Custom(pressed) if pressed == question::ADD)
        })?;
        Ok(match outcome {
            Outcome::Cancelled => {
                pass.cancelled(std::time::Instant::now());
                json!({ "cancelled": true })
            }
            Outcome::Covered { path, by } => json!({ "covered": path, "by": by }),
            Outcome::Added(path) => {
                pass.added();
                let _ = service(json!({"op": "settings", "rootOfferSeen": true}));
                json!({ "added": path, "notNoted": roots_noted().err() })
            }
        })
    })
    .await
}

/// Remove the entries spelled exactly as `entry`. No question: it only takes
/// a grant away
#[tauri::command]
pub async fn auto_roots_remove(window: tauri::WebviewWindow, entry: String) -> Result<Value, String> {
    auto_roots::main_window(window.label())?;
    blocking(move || {
        auto_roots::remove(&config_dir()?, &dirs::home_dir().ok_or("No home folder")?, &entry)?;
        Ok(json!({ "notNoted": roots_noted().err() }))
    })
    .await
}

/// The service keeps the digest of the file as it is now
fn roots_noted() -> Result<(), String> {
    service(json!({"op": "auto_mode_saved"})).map(|_| ())
}

/// The operator read the list and takes the file as theirs: the notice goes
#[tauri::command]
pub async fn auto_mode_accept(window: tauri::WebviewWindow) -> Result<(), String> {
    auto_roots::main_window(window.label())?;
    blocking(roots_noted).await
}

/// The operator dismissed the offer to add a root: it is not made again
#[tauri::command]
pub async fn auto_mode_offer_seen(window: tauri::WebviewWindow) -> Result<(), String> {
    auto_roots::main_window(window.label())?;
    blocking(|| service(json!({"op": "settings", "rootOfferSeen": true})).map(|_| ())).await
}

/// Whether Homebrew has a newer Agent MCR than the one running (MCR-401):
/// asked by the app only, never the service; Homebrew makes the request
#[tauri::command]
pub async fn update_check() -> Result<Value, String> {
    blocking(crate::update::check).await
}

/// Homebrew replaced this app's program file (`update::replaced`)
#[tauri::command]
pub fn update_replaced() -> bool {
    crate::update::replaced()
}

/// The update the person started has ended well and replaced the program
/// file: the window starts again on the new one. No question, unlike Quit:
/// sessions, in the runner, keep running
#[tauri::command]
pub fn update_restart(app: tauri::AppHandle) {
    if crate::update::replaced() {
        app.restart();
    }
}

/// Settings → Inference (MCR-408): read, or set and read back. The settings
/// pass as the page sent them: the service checks them
#[tauri::command]
pub async fn harness_inference(settings: Option<Value>) -> Result<Value, String> {
    blocking(move || service(json!({"op": "inference", "settings": settings}))).await
}

/// Settings → Links (MCR-455): read, or set and read back. The settings pass
/// as the page sent them: the service checks them
#[tauri::command]
pub async fn harness_reference_links(settings: Option<Value>) -> Result<Value, String> {
    blocking(move || service(json!({"op": "reference_links", "settings": settings}))).await
}

/// Settings → Plugins linked sources (MCR-610): read, or save and read back.
#[tauri::command]
pub async fn harness_plugin_links(
    links: Option<Value>,
    rebuild_id: Option<String>,
) -> Result<Value, String> {
    blocking(move || {
        service(json!({"op": "plugin_links", "links": links, "rebuildId": rebuild_id}))
    })
    .await
}

/// Trigger an immediate rebuild for one linked plugin source (MCR-610).
#[tauri::command]
pub async fn harness_plugin_links_rebuild(id: String) -> Result<Value, String> {
    if !crate::ui_plugins::is_valid_plugin_id(&id) {
        return Err(format!("Invalid plugin id {id:?}"));
    }
    blocking(move || service(json!({"op": "plugin_links_rebuild", "id": id}))).await
}

/// Pick a plugin source folder and suggest default id/command/cwd without granting document access.
#[tauri::command]
pub async fn plugin_links_pick_source(app: tauri::AppHandle) -> Result<Option<Value>, String> {
    blocking(move || {
        #[cfg(any(windows, target_os = "macos"))]
        use tauri::Manager;
        use tauri_plugin_dialog::DialogExt;

        let dialog = app.dialog().file().set_title("Link plugin source…");
        #[cfg(any(windows, target_os = "macos"))]
        let dialog = match app.get_webview_window("main") {
            Some(window) => dialog.set_parent(&window),
            None => dialog,
        };
        let Some(picked) = dialog.blocking_pick_folder() else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|e| e.to_string())?;
        let canonical = crate::plugin_links::canonicalize_best_effort(&path);
        serde_json::to_value(crate::plugin_links::resolve_link_defaults(&canonical))
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .await
}

/// What Settings → Links may offer for a running session's folder: the
/// folder, and the project pages its git remotes name. The page sends a
/// session id, never a path: the folder is the runner's. Reads the remotes
/// (`git remote -v`, no network) and writes nothing; the person picks one
/// and saves
#[tauri::command]
pub async fn harness_reference_links_suggest(id: String) -> Result<Value, String> {
    valid_id(&id)?;
    blocking(move || {
        let list = Client::connect(&socket()?).and_then(|mut c| c.call(json!({"op": "list"}))).map_err(|_| "The runner is not running.".to_string())?;
        let cwd = session_folder(&list, &id)?;
        let remotes = match crate::git::run(&cwd, &["remote", "-v"], std::time::Duration::from_secs(5), 64 * 1024) {
            Ok(out) if out.status.success() => crate::reference_links::remotes(&String::from_utf8_lossy(&out.stdout)),
            _ => vec![],
        };
        Ok(json!({ "folder": cwd.display().to_string(), "remotes": remotes }))
    })
    .await
}

/// The background processes and whether the person allowed them. Starts nothing.
#[tauri::command]
pub async fn harness_background() -> Result<Value, String> {
    blocking(|| Ok(harness::background(&config_dir()?))).await
}

/// The welcome card's "On this Mac" line (MCR-251 S2): which agents a
/// session could start, from the login shell as a session runs it. Asked by
/// the app before the background processes run; reads no project folder.
fn antigravity_plugin_status() -> Option<Value> {
    let home = dirs::home_dir()?;
    let exe = crate::peer::current_exe().ok()?.display().to_string();
    let cfg = config_dir().ok()?;
    let staged = crate::agent_plugin::staged(&cfg);
    let installed = crate::agent_plugin::installed(&home);
    let state = crate::agent_plugin::state(&home, &exe);
    let install_command = crate::agent_plugin::install_line(&staged).unwrap_or_default();
    Some(json!({
        "state": state,
        "installCommand": install_command,
        "uninstallCommand": crate::agent_plugin::uninstall_line(),
        "installedPath": installed.display().to_string(),
        "stagedPath": staged.display().to_string(),
    }))
}

#[tauri::command]
pub async fn harness_agent_check() -> Result<Value, String> {
    blocking(|| {
        let mut check = serde_json::to_value(crate::agent_check::check()).map_err(|e| e.to_string())?;
        if let Some(plugin) = antigravity_plugin_status() {
            check["antigravityPlugin"] = plugin;
        }
        Ok(check)
    })
    .await
}

/// Whether an agent of `agent_check::AGENTS` may start (MCR-281): asked by the
/// app before it starts one, in `folder`, the folder the session is for: the
/// login shell runs there as the session's line will, so a PATH that depends
/// on the folder is seen. A folder that is not absolute is not used. An
/// answer that found the agent is kept a few minutes; otherwise, and always
/// with `fresh` (the install panel's own question), the login shell is asked
/// again. `ready` is false only when the check ran and found the agent
/// nowhere; the check comes along for the install panel.
#[tauri::command]
pub async fn harness_agent_ready(agent: String, folder: Option<String>, fresh: Option<bool>) -> Result<Value, String> {
    if !crate::agent_check::AGENTS.contains(&agent.as_str()) {
        return Err(format!("Unknown agent {agent:?}"));
    }
    blocking(move || {
        let folder = folder.map(PathBuf::from).filter(|f| f.is_absolute());
        let (ready, check) = crate::agent_check::ready(&agent, folder.as_deref(), fresh == Some(true));
        Ok(json!({ "ready": ready, "check": check }))
    })
    .await
}

/// What is known to ask the operator in a new session of each profile in
/// `folder` (MCR-703, `start_asks`), before it starts. Null when that isn't
/// known: a folder no session starts in, one that is gone, or no answer in
/// time. The app reads it itself: the service has no such op, so no agent can
/// ask about a folder without a launch. Every look at the disk is on the
/// bounded thread
#[tauri::command]
pub async fn harness_start_asks(app: tauri::AppHandle, profiles: Vec<String>, folder: String) -> Result<Value, String> {
    use tauri::Manager;
    if profiles.len() > crate::start_asks::MAX_PROFILES {
        return Err("Too many profiles".into());
    }
    blocking(move || {
        Ok(crate::start_asks::within(crate::start_asks::WAIT, move || {
            let dir = dunce::canonicalize(PathBuf::from(folder)).ok().filter(|d| d.is_dir())?;
            if !starts_sessions(&app.state::<AccessState>(), &app.state::<SessionState>(), &dir) {
                return None;
            }
            Some(crate::start_asks::asks(&config_dir().ok()?, &dirs::home_dir()?, &dir, &profiles, crate::agents::host_os()))
        })
        .unwrap_or(Value::Null))
    })
    .await
}

/// macOS's notification question, asked by the app right after the person
/// allowed the background processes (MCR-251 S2) instead of at the service's
/// first banner. Returns at once; the answer goes to the log only.
#[tauri::command]
pub fn harness_notifications_ask() {
    crate::banner::ask();
}

pub(crate) fn confirmed(app: &tauri::AppHandle, title: &str, message: String, ok: &str, warn: bool) -> bool {
    use tauri::Manager;
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    let mut dialog = app
        .dialog()
        .message(message)
        .title(title)
        .kind(if warn { MessageDialogKind::Warning } else { MessageDialogKind::Info })
        .buttons(MessageDialogButtons::OkCancelCustom(ok.to_string(), "Cancel".to_string()));
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.parent(&window);
    }
    dialog.blocking_show()
}

/// `confirmed` for what gives a lasting approval: three buttons, so that neither Return nor Escape agrees
/// (`auto_roots::add::DONT` has the measurement)
fn agreed(app: &tauri::AppHandle, title: &str, message: String, yes: &str, no: &str) -> bool {
    use harness::unit_runtime::question::CANCEL;
    use tauri::Manager;
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};
    let mut dialog = app
        .dialog()
        .message(message)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::YesNoCancelCustom(no.into(), yes.into(), CANCEL.into()));
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.parent(&window);
    }
    matches!(dialog.blocking_show_with_result(), MessageDialogResult::Custom(pressed) if pressed == yes)
}

/// What the background question says (MCR-251 S2, Jira 17744 screen 4). It
/// names what gets installed and where the person stops and removes the
/// units: Settings → Harnesses → Background processes. It promises nothing
/// about updates until a changed service is restarted on its own (S3).
fn background_question() -> String {
    format!("Two helper processes keep your agent sessions running when the window is closed. The runner holds their terminals. The harness service tracks the sessions and watches any linked plugin sources.\n\nThey never listen on the network, and stop ten minutes after the last session ends unless linked plugin sources are active. {start}\n\nYou can stop and remove them at any time in Settings \u{2192} Harnesses \u{2192} Background processes.", start = if cfg!(windows) { "They are ordinary processes of your user that Agent MCR starts itself; nothing is installed in Windows." } else { "macOS starts them through two files in ~/Library/LaunchAgents and shows a \"Background Items Added\" notice." })
}

/// Allow the runner and the harness service to be installed and started.
/// Asked in a native dialog, never granted by the page alone.
#[tauri::command]
pub async fn harness_background_allow(app: tauri::AppHandle) -> Result<bool, String> {
    blocking(move || {
        let dir = config_dir()?;
        if runner::consent(&dir) != Some(true) {
            let message = background_question();
            if !confirmed(&app, "Let Agent MCR run in the background?", message, "Allow", false) {
                return Ok(false);
            }
            runner::set_consent(&dir, true)?;
        }
        Ok(true)
    })
    .await
}

/// The person's off switch: end every session and both background processes;
/// with `uninstall`, remove their LaunchAgent files as well.
#[tauri::command]
pub async fn harness_background_stop(app: tauri::AppHandle, uninstall: bool) -> Result<bool, String> {
    blocking(move || {
        let dir = config_dir()?;
        let live = harness::live_sessions(&dir).len();
        let sessions = match live {
            0 => "No session is running.".to_string(),
            1 => "1 running session will be ended; unsaved work in it is lost.".to_string(),
            n => format!("{n} running sessions will be ended; unsaved work in them is lost."),
        };
        let (title, rest, ok) = if uninstall && cfg!(windows) {
            ("Remove Agent MCR's background items?", "The runner and the harness service are stopped and Agent MCR forgets that you allowed them; nothing was installed in Windows. Session history and settings stay; to remove those too, delete %LOCALAPPDATA%\\agent-mcr after quitting.", "Stop and Remove")
        } else if uninstall {
            ("Remove Agent MCR's background items?", "The runner and the harness service are stopped and their two files in ~/Library/LaunchAgents are removed. Session history and settings stay; to remove those too, delete ~/Library/Application Support/agent-mcr after quitting.", "Stop and Remove")
        } else {
            ("Stop all sessions and background processes?", "The runner and the harness service are stopped. Nothing starts them again until you allow it here.", "Stop Everything")
        };
        if !confirmed(&app, title, format!("{sessions}\n\n{rest}"), ok, true) {
            return Ok(false);
        }
        harness::stop_background(&dir, true, uninstall)?;
        Ok(true)
    })
    .await
}

/// Restart the runner after the person's native dialog (MCR-251 S3, Jira
/// 17780 and the owner's answer 4 of 17782): the service records what to
/// resume, ends the sessions, restarts the runner and resumes the Claude Code
/// and Codex conversations. Nothing else restarts the runner. `None` when
/// the person cancelled; else the resumed sessions' ids, old to new, which
/// Live's panes, focus and history follow (MCR-271).
#[tauri::command]
pub async fn harness_runner_restart(app: tauri::AppHandle) -> Result<Option<Value>, String> {
    blocking(move || {
        let dir = config_dir()?;
        // Read again here, not taken from the page
        let counts = service(json!({"op": "runner_restart", "dryRun": true}))?;
        let count = |k: &str| counts[k].as_u64().unwrap_or(0) as usize;
        if !confirmed(&app, "Restart the runner?", crate::upgrade::runner_question(count("sessions"), count("resuming"), crate::upgrade::version()), "Restart Runner", true) {
            return Ok(None);
        }
        settle_service();
        harness::ensure(&dir)?;
        // Ending, restarting and resuming take longer than an ordinary call
        let done = Client::connect_to("Harness service", &harness::socket(&dir), std::time::Duration::from_secs(120))?.call(with_window_generation(json!({"op": "runner_restart", "preview": counts["preview"]})))?;
        Ok(Some(json!({"moved": moved_ids(&done["moved"])})))
    })
    .await
}

/// The service's `moved` answer as the page takes it: each resumed
/// session's old id to its new one, both non-empty strings, nothing else.
fn moved_ids(moved: &Value) -> BTreeMap<String, String> {
    moved
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(old, new)| new.as_str().filter(|new| !old.is_empty() && !new.is_empty()).map(|new| (old.clone(), new.to_string())))
        .collect()
}

fn quit_dialog_message(live: usize, linked: usize) -> Option<String> {
    match (live, linked) {
        (0, 0) => None,
        (live, 0) => Some(format!(
            "{} in the background after Agent MCR quits. Open the app again to see {}.",
            if live == 1 { "1 session keeps running".to_string() } else { format!("{live} sessions keep running") },
            if live == 1 { "it" } else { "them" }
        )),
        (0, linked) => Some(format!(
            "{} being watched and rebuilt in the background after Agent MCR quits. Open the app again to manage {}.",
            if linked == 1 { "1 linked plugin source keeps".to_string() } else { format!("{linked} linked plugin sources keep") },
            if linked == 1 { "it" } else { "them" }
        )),
        (live, linked) => Some(format!(
            "{} and {} keep running in the background after Agent MCR quits. Open the app again to see them.",
            if live == 1 { "1 session".to_string() } else { format!("{live} sessions") },
            if linked == 1 { "1 linked plugin source".to_string() } else { format!("{linked} linked plugin sources") },
        )),
    }
}

/// Quit from the menu. Sessions and active plugin-link watching keep running by
/// design: say so when there are any, and offer to stop them. Nothing is asked
/// when neither runs.
pub fn quit(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        use tauri::Manager;
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};
        const KEEP: &str = "Quit";
        const STOP: &str = "Quit and Stop Them";
        let dir = config_dir().ok();
        let live = dir.as_deref().map(|d| harness::live_sessions(d).len()).unwrap_or(0);
        let linked = dir
            .as_deref()
            .filter(|d| harness::is_running(d))
            .and_then(|d| crate::plugin_links::PluginLinksFile::read(d).ok())
            .map(|f| f.links.len())
            .unwrap_or(0);
        if let Some(message) = quit_dialog_message(live, linked) {
            let mut dialog = app
                .dialog()
                .message(message)
                .title("Quit Agent MCR?")
                .kind(MessageDialogKind::Info)
                .buttons(MessageDialogButtons::YesNoCancelCustom(KEEP.to_string(), STOP.to_string(), "Cancel".to_string()));
            if let Some(window) = app.get_webview_window("main") {
                dialog = dialog.parent(&window);
            }
            match dialog.blocking_show_with_result() {
                MessageDialogResult::Yes => {}
                MessageDialogResult::Custom(choice) if choice == KEEP => {}
                MessageDialogResult::No => stop_for_quit(dir.as_deref()),
                MessageDialogResult::Custom(choice) if choice == STOP => stop_for_quit(dir.as_deref()),
                _ => return,
            }
        }
        app.exit(0);
    });
}

/// The permission to run in the background stays: the next launch starts as usual.
fn stop_for_quit(dir: Option<&std::path::Path>) {
    if let Some(dir) = dir {
        if let Err(e) = harness::stop_background(dir, false, false) {
            eprintln!("{e}");
        }
    }
}

/// Start Codex sessions with the harness's hooks, or stop that (MCR-74).
/// Turning it on is confirmed in a native dialog, never by the page alone:
/// from then on Codex asks the person to trust the hooks, and a Codex
/// session nobody watches stops at that question until they have.
#[tauri::command]
pub async fn harness_codex_hooks(app: tauri::AppHandle, on: bool) -> Result<bool, String> {
    use tauri::Manager;
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    blocking(move || {
        if on {
            let mut dialog = app
                .dialog()
                .message("New Codex sessions will be started with four hooks that call Agent MCR and report the session's state: when it starts, takes a prompt, asks for approval and has used a tool. They never answer a prompt for you.\n\nCodex asks once to review them (\"Hooks need review\"). Start a Codex session yourself next and choose \"Trust all and continue\". Until you have, every new Codex session stops at that question, also one started by another agent. Codex asks again when Agent MCR runs from another location.\n\nRunning sessions are not changed.")
                .title("Start Codex with Agent MCR's hooks?")
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom("Use hooks".to_string(), "Cancel".to_string()));
            if let Some(window) = app.get_webview_window("main") {
                dialog = dialog.parent(&window);
            }
            if !dialog.blocking_show() {
                return Ok(false);
            }
        }
        service(json!({"op": "settings", "codexHooks": on})).map(|s| s["codexHooks"] == true)
    })
    .await
}

/// Answer a program's OSC 7501 feature query, or stop that (MCR-115).
/// Turning it on is confirmed in a native dialog, never by the page alone:
/// the answer is written to the session's input, and any output can ask.
#[tauri::command]
pub async fn harness_program_query(app: tauri::AppHandle, on: bool) -> Result<bool, String> {
    use tauri::Manager;
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    blocking(move || {
        if on {
            let mut dialog = app
                .dialog()
                .message("A program can ask its terminal whether it reads program status reports (OSC 7501). With this on, Agent MCR answers with a fixed line that lists the states it knows, written to the session's input like a terminal's own answer. It holds nothing from any report and is never written into a line you have not sent.\n\nAny output can ask, a file shown in the terminal too: a program that did not ask then finds that line in its input. Leave this off unless a program you run needs the answer.\n\nReports are shown either way, and never change a session's state.")
                .title("Answer program status queries?")
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom("Answer".to_string(), "Cancel".to_string()));
            if let Some(window) = app.get_webview_window("main") {
                dialog = dialog.parent(&window);
            }
            if !dialog.blocking_show() {
                return Ok(false);
            }
        }
        service(json!({"op": "settings", "programQuery": on})).map(|s| s["programQuery"] == true)
    })
    .await
}

/// How long a typed inbox notice or task waits for the session's own sign
/// that it took it before the operator is told (MCR-292); 0 for the
/// default. Resolves to the time in force. Nothing is typed by this.
#[tauri::command]
pub async fn harness_turn_wait(seconds: u64) -> Result<u64, String> {
    blocking(move || service(json!({"op": "settings", "turnWaitSeconds": seconds})).map(|s| s["turnWaitSeconds"].as_u64().unwrap_or(0))).await
}

/// How long a session may work with no sign of it before the watchdog says
/// so (MCR-726); 0 for the default. Resolves to the time in force.
#[tauri::command]
pub async fn harness_silent(seconds: u64) -> Result<u64, String> {
    blocking(move || service(json!({"op": "settings", "silentSeconds": seconds})).map(|s| s["silentSeconds"].as_u64().unwrap_or(0))).await
}

/// Let agents outside the harness use the supervisor tools, or stop that.
/// Turning it on is confirmed in a native dialog, never by the page alone.
/// The person has read what the service left out of its state file (MCR-99).
/// Answers the notice as it is afterwards: one the service still has to say stays.
#[tauri::command]
pub async fn harness_store_notice_seen() -> Result<Value, String> {
    blocking(|| service(json!({"op": "settings", "storeNoticeSeen": true})).map(|s| s["storeNotice"].clone())).await
}

#[tauri::command]
pub async fn harness_outside_supervisors(app: tauri::AppHandle, on: bool) -> Result<bool, String> {
    use tauri::Manager;
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    blocking(move || {
        if on {
            let mut dialog = app
                .dialog()
                .message("Any agent you run outside Agent MCR and connect with the supervisor command will be able to start, read, direct and end every hosted session.\n\nA program started by a hosted agent that detaches from its session counts as outside too. Leave this off while agents work in folders you don't trust.")
                .title("Give outside agents the supervisor tools?")
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom("Allow".to_string(), "Cancel".to_string()));
            if let Some(window) = app.get_webview_window("main") {
                dialog = dialog.parent(&window);
            }
            if !dialog.blocking_show() {
                return Ok(false);
            }
        }
        service(json!({"op": "settings", "outsideSupervisors": on})).map(|s| s["outsideSupervisors"] == true)
    })
    .await
}

#[tauri::command]
pub async fn harness_list(state: State<'_, HarnessState>) -> Result<Value, String> {
    let drafts = state.drafts.clone();
    blocking(move || read_list(&drafts)).await
}

pub(crate) fn conversation_sessions(id: &str) -> Result<Value, String> {
    service(json!({"op": "sessions", "conversationFor": id}))
}

fn read_list(drafts: &Mutex<BTreeMap<String, Draft>>) -> Result<Value, String> {
    let list = service(json!({"op": "sessions"}))?;
    if let Ok(mut drafts) = drafts.lock() {
        prune(&mut drafts, &list);
    }
    Ok(list)
}

/// The profile a session was launched with, as pinned at its launch (MCR-495,
/// the Profile pane): the page names the session only; its profile record
/// comes from the service, and its label, agent, model and effort from the
/// pin that record names, whose bytes must match its digest. Null: launched
/// without a profile. An error: no pin of that launch can be read (the
/// roles file's entry now may be another text, so it is never shown instead)
#[tauri::command]
pub async fn harness_launch_profile(id: String) -> Result<Value, String> {
    blocking(move || {
        let list = service(json!({"op": "sessions"}))?;
        launch_profile(&config_dir()?, &list, &id)
    })
    .await
}

fn launch_profile(dir: &std::path::Path, list: &Value, id: &str) -> Result<Value, String> {
    let row = list["sessions"].as_array().into_iter().flatten().find(|s| s["id"] == id).ok_or("No such session")?;
    let saved = &row["harness"]["agentProfile"];
    if saved.is_null() {
        return Ok(Value::Null);
    }
    let r: crate::profiles::ProfileRef = serde_json::from_value(saved.clone()).map_err(|_| "The session's profile record cannot be read".to_string())?;
    let p = crate::profiles::pinned(dir, &r)?.profile;
    Ok(json!({ "id": p.id, "version": p.version, "label": p.label, "adapter": p.adapter, "model": p.inference.model, "effort": p.inference.effort }))
}

#[tauri::command]
pub async fn harness_list_since(stamp: Option<String>, state: State<'_, HarnessState>) -> Result<Value, String> {
    let drafts = state.drafts.clone();
    blocking(move || stamped_list(|| read_list(&drafts), stamp.as_deref(), crate::banner::current)).await
}

/// The list answer with the banner hold read before and after its rows
/// (MCR-180): the page opens a clicked session only from rows read after that
/// click and before any newer one, so a click during the read is never
/// decided on older rows.
fn stamped_list(read: impl FnOnce() -> Result<Value, String>, stamp: Option<&str>, hold: impl Fn() -> crate::banner::Snapshot) -> Result<Value, String> {
    let before = hold();
    let (answer, full) = list_since_sized(read()?, stamp)?;
    // Full list or "unchanged", for the bench (MCR-155)
    crate::app_counters::LIVE_LIST.record(full);
    Ok(with_banner(answer, before.at, &hold()))
}

/// The banner hold as it stood after the list was read, and the stamp of the
/// hold before it was (`rowsAfter`): the rows are at least as new as that (MCR-180).
fn with_banner(mut answer: Value, rows_after: u64, banner: &crate::banner::Snapshot) -> Value {
    answer["banner"] = json!(banner);
    answer["banner"]["rowsAfter"] = json!(rows_after);
    answer
}

/// The banner hold as it is now (MCR-180): the page reads it once when it
/// starts listening, because a click that launched the app came before that.
#[tauri::command]
pub fn harness_banner() -> crate::banner::Snapshot {
    crate::banner::current()
}

/// The list answer alone, as the tests read it.
#[cfg(test)]
fn list_since(list: Value, held: Option<&str>) -> Result<Value, String> {
    list_since_sized(list, held).map(|(answer, _)| answer)
}

/// `list_since`, and the bytes of the list when it is sent in full.
fn list_since_sized(mut list: Value, held: Option<&str>) -> Result<(Value, Option<usize>), String> {
    use sha2::{Digest, Sha256};
    let mut sessions = list["sessions"].take();
    for row in sessions.as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
        // Terminal traffic and typing change these without changing anything the Live view shows.
        for field in ["lastOutput", "outputBytes", "inputMark", "inputPending", "viewInputs", "viewQuiet"] {
            row.remove(field);
        }
    }
    let bytes = serde_json::to_vec(&sessions).map_err(|e| e.to_string())?;
    let stamp: String = Sha256::digest(&bytes).iter().take(16).map(|b| format!("{b:02x}")).collect();
    let full = (held != Some(stamp.as_str())).then_some(bytes.len());
    let mut answer = json!({ "sessions": full.is_some().then_some(sessions), "stamp": stamp });
    if let Some(revision) = list.get("earlierRevision") {
        answer["earlierRevision"] = revision.clone();
    }
    Ok((answer, full))
}

/// The app's count of a line the service has since ended by itself
/// (MCR-122): the prompt it answered moved on, or the screen showed the box
/// empty. The list says the session holds no draft and that this changed
/// after the last key the app saw there; the count goes, or the next key
/// (Up in an empty box, a letter typed and deleted) would raise the same
/// hold again, and an agent whose screen cannot prove an empty box would
/// stay held until Enter. A count the service has not heard of yet (its
/// change is older than the last key) stays.
fn prune(drafts: &mut BTreeMap<String, Draft>, list: &Value) {
    for session in list["sessions"].as_array().into_iter().flatten() {
        let (Some(id), h) = (session["id"].as_str(), &session["harness"]) else { continue };
        if h["draft"] == false && h["typed"].as_u64().is_some_and(|changed| drafts.get(id).is_some_and(|d| changed > d.last_key)) {
            drafts.remove(id);
        }
    }
}

/// Dismiss an empty-box hold the operator checked, from the cockpit or the session's row menu.
#[tauri::command]
pub async fn harness_clear_draft(id: String, since: u64, state: State<'_, HarnessState>) -> Result<(), String> {
    valid_id(&id)?;
    let drafts = state.drafts.clone();
    blocking(move || {
        let seen = runner::lock(&drafts).get(&id).map(|draft| draft.last_key);
        service(json!({"op": "clear_draft", "id": id, "since": since}))?;
        let mut drafts = runner::lock(&drafts);
        if drafts.get(&id).map(|draft| draft.last_key) == seen {
            drafts.remove(&id);
        }
        Ok(())
    }).await
}

/// Earlier Claude Code, Codex and Qwen Code sessions that can continue here (ids, folders, times).
#[tauri::command]
pub async fn harness_resumable(access: State<'_, AccessState>) -> Result<Value, String> {
    if !access.access.lock().map(|a| a.session_workspace).unwrap_or(false) {
        return Err("Turn on the Sessions workspace to resume earlier sessions".into());
    }
    blocking(|| service(json!({"op": "resumable", "days": 14, "live": true}))).await
}

/// What sessions reported to the person, and the live notes of the bulletin board.
#[tauri::command]
pub async fn harness_board() -> Result<Value, String> {
    blocking(|| service(json!({"op": "board"}))).await
}

/// The Work pane (MCR-426): one work-graph project of the service's own
/// memory, read only. The page names the project, never the memory; the
/// service checks the name and asks memory within the control client's time.
/// `sign_in`: the one the project was chosen under; under another, memory is
/// asked nothing and the answer is `changed`.
#[tauri::command]
pub async fn harness_work(project: String, sign_in: Option<String>) -> Result<Value, String> {
    blocking(move || service(json!({"op": "work", "project": project, "signIn": sign_in}))).await
}

/// The sign-in a project the person chooses in the Work pane is bound to
/// before the page keeps or reads it. Asks memory nothing.
#[tauri::command]
pub async fn harness_work_sign_in() -> Result<Value, String> {
    blocking(|| service(json!({"op": "work_sign_in"}))).await
}

/// Delivery records across the selected account, under the board’s sign-in.
#[tauri::command]
pub async fn harness_work_memory(project: String, sign_in: String, scope: String) -> Result<Value, String> {
    blocking(move || service(json!({"op": "work_memory", "scope": scope, "project": project, "signIn": sign_in}))).await
}

/// One item of the Work pane, when the person opens its row (`work_show`).
#[tauri::command]
pub async fn harness_work_item(project: String, id: String, sign_in: String) -> Result<Value, String> {
    // The sign-in the row was read under: the service asks memory under that one only
    blocking(move || service(json!({"op": "work_item", "project": project, "id": id, "signIn": sign_in}))).await
}

/// The cockpit (MCR-95): what sessions published for the person,
/// joined with what the service knows. Text only: the page shows it.
/// `session`: a session board, that session's part and those of the
/// sessions below it; none reads it all.
#[tauri::command]
pub async fn harness_cockpit(session: Option<String>) -> Result<Value, String> {
    blocking(move || service(json!({"op": "cockpit", "session": session}))).await
}

/// The Timeline of a session's track (MCR-727): its newest events with the
/// track in numbers, or the events of `track` ahead of `before`. From the
/// tracker's journal, not from a transcript.
#[tauri::command]
pub async fn harness_timeline(id: String, track: Option<String>, before: Option<u64>) -> Result<Value, String> {
    valid_id(&id)?;
    blocking(move || {
        // By the track once it is known: the session can go on in another one
        let mut page = service(json!({"op": "track_history", "session": id, "track": track, "before": before, "limit": 100}))?;
        if before.is_none() {
            let numbers = service(json!({"op": "track_stats", "track": page["track"]}));
            page = crate::harness::with_numbers(page, numbers);
        }
        Ok(page)
    })
    .await
}

/// A click in the cockpit (MCR-97). The page names the action (`by`, `id`,
/// the stamp it showed) and what was clicked; it supplies no text, no
/// session, no link and no command. The service resolves all of those from
/// what is stored and checks them again.
///
/// * `place`, `choose`, `ask`: the service puts a line in a session's input
///   box, unsent. Answers `{placed: session}`.
/// * `link`: answers the link's parts as the parser reads them, for the
///   question the page shows, and that question's number. Opens nothing.
/// * `open`, with the number: asks the service for the link again and opens
///   the parser's own serialisation in the browser, only while the answer is
///   what that question showed for the same ids. The stamp holds the address,
///   not whether the person's setting knows its site (MCR-25). Answers
///   `{opened: host}`.
/// * `copy`: puts the stored command on the clipboard. Answers `{copied: true}`.
/// * `ref_link`, `ref_open` (MCR-457): as `link` and `open`, for a reference
///   on a track, an item or a need (`on`; `option` is its place in the
///   list). The service builds its address from the person's setting, which
///   has no stamp, so the number is needed there for the address too (review
///   c19520, P3-1).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn harness_cockpit_act(app: tauri::AppHandle, state: tauri::State<'_, HarnessState>, by: String, id: String, updated: u64, act: String, option: Option<u64>, on: Option<String>, question: Option<u64>) -> Result<Value, String> {
    use tauri_plugin_opener::OpenerExt;
    let drafts = state.drafts.clone();
    let asked = state.asked_refs.clone();
    blocking(move || {
        let ask = |act: &str| service(json!({"op": "cockpit_act", "by": by, "id": id, "updated": updated, "act": act, "option": option}));
        let reference = || service(json!({"op": "cockpit_ref", "by": by, "on": on, "id": id, "updated": updated, "option": option}));
        let key = json!([by, on, id, updated, option]).to_string();
        let found = |act: &str| if act.starts_with("ref_") { reference() } else { ask("link") };
        match act.as_str() {
            "link" | "ref_link" => link_question(&asked, key, &found(&act)?),
            "open" | "ref_open" => {
                let link = link_to_open(&asked, question, &key, || found(&act))?;
                let href = link["href"].as_str().ok_or("The service named no link")?;
                app.opener().open_url(href, None::<&str>).map_err(|e| format!("The link could not be opened: {e}"))?;
                Ok(json!({ "opened": link["host"] }))
            }
            "place" | "choose" | "ask" => {
                let out = ask(&act)?;
                // The box now holds text no key of the person's put there: the
                // witness cannot count it back with Backspace, so it stays an
                // unsent line until Enter or Ctrl+C (MCR-85)
                if let Some(session) = out["placed"].as_str() {
                    runner::lock(&drafts).entry(session.to_string()).or_default().unknown = true;
                }
                Ok(json!({ "placed": out["placed"] }))
            }
            "copy" => {
                let out = ask("copy")?;
                to_clipboard(out["copy"].as_str().ok_or("The service named no command")?)?;
                Ok(json!({ "copied": true }))
            }
            _ => Err("Unknown click".into()),
        }
    })
    .await
}

/// "Copy as task" (MCR-125 v0): the operator's instruction and a passage
/// they selected in a session's terminal, as one task text on the clipboard,
/// to paste into a session they start themselves. Nothing is started, sent
/// or stored; no agent can call this. The excerpt is quoted as data after
/// the operator's words (`task_copy::task_text`).
#[tauri::command]
pub async fn harness_copy_as_task(source: String, instruction: String, excerpt: String) -> Result<(), String> {
    let text = crate::task_copy::task_text(&source, &instruction, &excerpt, crate::secret_shape::looks_secret)?;
    blocking(move || to_clipboard(&text)).await
}

/// Ask about a terminal selection in a session of its own (MCR-125 S1): the
/// operator's question and the lines, framed as `task_copy::ask_text`, are
/// the first task of a new session. With `fork`, it continues a copy of the
/// source's conversation (`--fork-session`, `codex fork`), in the folder of
/// that conversation; the service takes the conversation from its own
/// record of the source, never from here. Without, a fresh session of
/// `profile` in `cwd` (the source's folder when none), with the quoted
/// lines only. With `supervise`, it is listed as the source's executor and
/// quiet: the source is told nothing of it (`Tracked::quiet`). Operator only:
/// no MCP tool or agent path reaches it.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn harness_ask_in_session(
    source: String,
    instruction: String,
    excerpt: String,
    fork: bool,
    profile: Option<String>,
    cwd: Option<String>,
    supervise: bool,
    plan: bool,
    cols: u16,
    rows: u16,
    access: State<'_, AccessState>,
    sessions: State<'_, SessionState>,
) -> Result<Value, String> {
    valid_id(&source)?;
    let text = crate::task_copy::ask_text(&source, &instruction, &excerpt, fork, crate::secret_shape::looks_secret)?;
    let profile = profile.filter(|p| !p.is_empty());
    let cwd = cwd.filter(|c| !c.is_empty());
    if fork && cwd.is_some() {
        return Err("A copy of a conversation runs in that conversation's folder".into());
    }
    if !fork && profile.is_none() {
        return Err("Choose the agent that answers".into());
    }
    // A folder the operator chose passes the rules of New agent (`harness_spawn`)
    let chosen = match cwd {
        Some(cwd) => {
            let dir = dunce::canonicalize(&cwd).map_err(|e| format!("{cwd}: {e}"))?;
            if !dir.is_dir() {
                return Err(format!("Not a folder: {cwd}"));
            }
            if !starts_sessions(&access, &sessions, &dir) {
                return Err("Start sessions in a folder you opened, your home folder, or a folder an agent worked in".into());
            }
            Some(dir)
        }
        None => None,
    };
    blocking(move || {
        let mut create = json!({
            "op": "create", "cols": cols, "rows": rows, "task": text, "plan": plan,
            "supervisor": supervise.then_some(&source), "role": if supervise { "executor" } else { "" }, "quiet": supervise,
        });
        if let Some(profile) = profile {
            create["profile"] = json!(profile);
        }
        if fork {
            create["fork"] = json!(source);
        } else {
            // The source's folder by the runner's record, unless one was chosen
            let dir = match chosen {
                Some(dir) => dir,
                None => {
                    let list = Client::connect(&socket()?).and_then(|mut c| c.call(json!({"op": "list"}))).map_err(|_| "The runner is not running.".to_string())?;
                    session_folder(&list, &source)?
                }
            };
            create["cwd"] = json!(dir.display().to_string());
        }
        service(create)
    })
    .await
}

/// The operator's own copy of a terminal selection (the Copy item of the
/// terminal's right-click menu, Ctrl+Shift+C on Windows and Linux): through
/// the platform's tool like every other copy of the app, not the webview's
/// clipboard API, which the app's webviews do not all grant (MCR-125 review L1).
#[tauri::command]
pub async fn harness_copy_text(text: String) -> Result<(), String> {
    if text.len() > 4 * 1024 * 1024 {
        return Err("The selection is too large to copy.".into());
    }
    blocking(move || to_clipboard(&text)).await
}

/// The Changes pane of a session (MCR-176): what its git work tree holds
/// against the base, read only (`changes::read`). The folder is the
/// runner's record of the session. `tree` is the page's hint (where the
/// agent last worked, or a tree picked in the pane): it only selects one of
/// the trees `changes::place` finds from that folder, else it is ignored.
/// The runner is asked without being started: with no runner there is no
/// session.
#[tauri::command]
pub async fn harness_changes(id: String, tree: Option<String>) -> Result<Value, String> {
    valid_id(&id)?;
    blocking(move || {
        let list = Client::connect(&socket()?).and_then(|mut c| c.call(json!({"op": "list"}))).map_err(|_| "The runner is not running.".to_string())?;
        let cwd = session_folder(&list, &id)?;
        // One deadline for the whole answer: the place costs two rev-parse calls at most
        let git = crate::changes::SharedGit::started();
        let place = crate::changes::place(&git, &cwd, tree.as_deref());
        let mut changes = crate::changes::read(&git, &place.folder)?;
        // As the trees name it, so the picker can mark the tree shown
        if let Some(repo) = changes.repo.as_mut() {
            if let Ok(real) = dunce::canonicalize(&repo.root) {
                repo.root = real.display().to_string();
            }
        }
        changes.trees = place.trees;
        changes.followed = place.followed;
        serde_json::to_value(changes).map_err(|e| e.to_string())
    })
    .await
}

/// The folder of session `id` in the runner's list
fn session_folder(list: &Value, id: &str) -> Result<PathBuf, String> {
    let session = list["sessions"].as_array().into_iter().flatten().find(|s| s["id"] == id).ok_or("No such session.")?;
    let cwd = PathBuf::from(session["cwd"].as_str().unwrap_or(""));
    if !cwd.is_absolute() {
        return Err("The session has no folder.".into());
    }
    Ok(cwd)
}

/// Text to the system clipboard, through the platform's own tool: the app
/// has no clipboard library, and the page is not given the text to copy.
fn to_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let feed = |mut command: Command, bytes: &[u8]| -> Result<(), String> {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        child.stdin.take().ok_or("no input")?.write_all(bytes).map_err(|e| e.to_string())?;
        match child.wait() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!("it ended with {status}")),
            Err(e) => Err(e.to_string()),
        }
    };
    let done = if cfg!(target_os = "macos") {
        feed(Command::new("/usr/bin/pbcopy"), text.as_bytes())
    } else if cfg!(windows) {
        // clip.exe reads UTF-16 with a byte order mark; anything else goes through the console's code page
        let wide: Vec<u8> = std::iter::once(0xFEFFu16).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        feed(Command::new("clip.exe"), &wide)
    } else {
        feed(Command::new("wl-copy"), text.as_bytes()).or_else(|_| {
            let mut xclip = Command::new("xclip");
            xclip.args(["-selection", "clipboard"]);
            feed(xclip, text.as_bytes())
        })
    };
    done.map_err(|e| format!("Could not copy to the clipboard: {e}"))
}

/// A note from the person on the bulletin board: `folder` empty means every session.
#[tauri::command]
pub async fn harness_note_post(text: String, hours: u64, folder: Option<String>) -> Result<(), String> {
    blocking(move || service(json!({"op": "note_post", "text": text, "hours": hours, "folder": folder.unwrap_or_default()})).map(drop)).await
}

#[tauri::command]
pub async fn harness_note_remove(note: String) -> Result<(), String> {
    valid_id(&note)?;
    blocking(move || service(json!({"op": "note_remove", "note": note})).map(drop)).await
}

#[tauri::command]
pub async fn harness_ack(id: String, since: Option<u64>) -> Result<(), String> {
    valid_id(&id)?;
    blocking(move || acknowledge(&id, since)).await
}

/// The one acknowledgement the app sends: refused while a banner's hold
/// stands (MCR-180), because the page acknowledges on its own at a focus.
fn acknowledge(id: &str, since: Option<u64>) -> Result<(), String> {
    crate::banner::gate(crate::banner::Exit::Ack)?;
    service(json!({"op": "ack", "id": id, "since": since})).map(drop)
}

/// A Live section can name a checkout that has never hosted an agent.
fn section_start(dir: &std::path::Path, listed: &Value) -> Result<(), String> {
    let known = listed["sessions"].as_array().into_iter().flatten()
        .filter(|row| row["harness"]["liveTree"]["repo"].as_str() == dir.to_str())
        .filter_map(|row| row["cwd"].as_str().map(std::path::Path::new))
        .filter(|cwd| cwd.is_absolute())
        .any(|cwd| crate::worktrees::registered_main(cwd).as_deref() == Some(dir));
    if known { Ok(()) } else {
        Err(format!("Open {} with the folder picker before starting a session there. No listed session verifies it as its main checkout.", dir.display()))
    }
}

// One argument per field the page sends: Tauri passes them by name
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn harness_spawn(
    profile: String,
    cwd: String,
    cols: u16,
    rows: u16,
    resume: Option<String>,
    supervisor: Option<String>,
    install: Option<String>,
    plan: Option<bool>,
    agent: Option<String>,
    branch: Option<String>,
    base: Option<String>,
    access: State<'_, AccessState>,
    sessions: State<'_, SessionState>,
) -> Result<Value, String> {
    // A session on a branch, in a worktree the harness makes (MCR-233): a new session only
    let branch = branch.filter(|b| !b.trim().is_empty());
    if branch.is_some() && (install.as_deref().is_some_and(|i| !i.is_empty()) || resume.as_deref().is_some_and(|r| !r.is_empty())) {
        return Err("A branch of its own is for a new session, not for a resumed one or an install".into());
    }
    // An agent's install (MCR-281): only an id of the fixed table, in a plain
    // terminal; the service checks it again and the table gives what runs
    let install = install.filter(|i| !i.is_empty());
    if let Some(id) = &install {
        if id != crate::agent_plugin::INSTALL_ID {
            crate::agent_install::runnable(id, crate::agent_install::System::here())?;
        }
        if !crate::agents::known_adapter(&profile).is_some_and(crate::agents::Facts::is_shell) || resume.as_deref().is_some_and(|r| !r.is_empty()) || supervisor.as_deref().is_some_and(|s| !s.is_empty()) {
            return Err("An install runs in a plain terminal of its own".into());
        }
    }
    // The session the new one works for (MCR-41): an id the service checks
    let supervisor = supervisor.filter(|s| !s.is_empty());
    if let Some(id) = &supervisor {
        valid_id(id)?;
    }
    // Resuming: the service takes the agent and the folder from the transcript itself
    if let Some(id) = resume.filter(|r| !r.is_empty()) {
        if !access.access.lock().map(|a| a.session_workspace).unwrap_or(false) {
            return Err("Turn on the Sessions workspace to resume earlier sessions".into());
        }
        return blocking(move || {
            let home = dirs::home_dir().ok_or("Home directory unavailable")?;
            service(harness::resume_request(&config_dir()?, &home, &id, cols, rows))
        })
        .await;
    }
    let cwd = if install.is_some() && cwd.is_empty() {
        dirs::home_dir().ok_or("Home directory unavailable")?.display().to_string()
    } else {
        cwd
    };
    let dir = dunce::canonicalize(&cwd).map_err(|e| format!("{cwd}: {e}"))?;
    if !dir.is_dir() {
        return Err(format!("Not a folder: {cwd}"));
    }
    if !starts_sessions(&access, &sessions, &dir) {
        if install.is_some() || branch.is_some() || supervisor.is_some() {
            return Err("Choose this folder with the folder picker before starting a session there".into());
        }
        let requested = dir.clone();
        blocking(move || section_start(&requested, &service(json!({"op": "sessions"}))?)).await?;
    }
    let mut create = json!({"op": "create", "profile": profile, "cwd": dir.display().to_string(), "cols": cols, "rows": rows, "supervisor": supervisor, "role": if supervisor.is_some() { "executor" } else { "" }, "install": install});
    // The operator's choice in the New agent dialog (MCR-318); left out, the service decides
    if let Some(plan) = plan {
        create["plan"] = json!(plan);
    }
    // The agent a role's retry expects: the service refuses a role that now resolves to another (review r15)
    if let Some(agent) = agent.filter(|a| !a.is_empty()) {
        create["agent"] = json!(agent);
    }
    if let Some(branch) = branch {
        on_branch(&mut create, &dir, &branch, base.as_deref())?;
        return blocking(move || service(create).map_err(|e| branch_refusal(e, &dir))).await;
    }
    blocking(move || service(create)).await
}

/// Makes `create` the request of a session on a branch (MCR-233). The
/// repository is `dir`, the folder this command checked, never a path of the
/// page's; the page's branch and base are text (`worktrees::operator_request`).
/// No `cwd`: the checkout goes into `wt` beside the main checkout, as for an
/// agent's request without a track folder.
pub(crate) fn on_branch(create: &mut Value, dir: &std::path::Path, branch: &str, base: Option<&str>) -> Result<(), String> {
    create["worktree"] = crate::worktrees::operator_request(dir, branch, base)?;
    create["cwd"] = Value::Null;
    Ok(())
}

/// The service's refusal of a start on a branch, in the operator's words
/// where it speaks of a tool's argument.
fn branch_refusal(refusal: String, dir: &std::path::Path) -> String {
    if refusal == crate::worktrees::NOT_A_ROOT {
        return format!("{} is not the top folder of a Git checkout. To start on a branch, choose the checkout's top folder", dir.display());
    }
    refusal
}

/// A session's name in a native dialog, in quotes that it cannot close itself
fn quoted(name: &str) -> String {
    let name = one_line(name, 60);
    quoted_text(if name.is_empty() { "unnamed" } else { &name })
}

/// A session as a native dialog names it. Names are chosen by agents: the
/// folder and the id say which session it really is.
fn named(sessions: &Value, id: &str) -> String {
    sessions["sessions"].as_array().and_then(|all| all.iter().find(|s| s["id"] == id)).map(|s| {
        let h = &s["harness"];
        let name = h["name"].as_str().filter(|n| !n.is_empty()).or(h["title"].as_str()).unwrap_or("");
        format!("{}\n    {} \u{00b7} {id}", quoted(name), one_line(s["cwd"].as_str().unwrap_or(""), 160))
    }).unwrap_or_else(|| id.to_string())
}

/// What the dialog of the operator's step for automatic approval review says
/// (MCR-548). `checked`: the service's answer (`Harness::review_grant`).
fn review_question(grant: bool, session: &str, checked: &Value) -> String {
    if grant {
        let history = match checked["unknown"].as_u64() {
            None => String::new(),
            Some(n) => {
                let recorded = match n {
                    0 => String::new(),
                    1 => " 1 earlier launch of it is recorded without its role.".to_string(),
                    n => format!(" {n} earlier launches of it are recorded without their role."),
                };
                format!("\n\nAgent MCR does not know how this conversation ran earlier.{recorded} Give the grant only if it did not run as an implementer or below one.")
            }
        };
        return format!("{session}\n\nCodex's own reviewer, not you, will answer approval requests of Codex executors this session starts from now on. Claude Code executors it starts from now on pass this on to theirs. A restart or a resume of this session keeps the grant. Executors that already run keep asking you.{history}");
    }
    // Ids with the names, as above; a long list is cut, never silently
    let listed = |key: &str, what: &str| {
        let sessions = checked[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let mut lines: Vec<String> = sessions.iter().take(8).map(|s| format!("{} \u{00b7} {}", quoted(s["name"].as_str().unwrap_or("")), s["id"].as_str().unwrap_or(""))).collect();
        if sessions.len() > 8 {
            lines.push(format!("and {} more", sessions.len() - 8));
        }
        if lines.is_empty() { String::new() } else { format!("\n\n{what}\n{}", lines.join("\n")) }
    };
    let running = listed("reviewed", "These run with Codex's reviewer and keep it until they end:");
    // MCR-585: what an earlier version left without a record loses it too
    let unrecorded = listed("unrecorded", "These lose it too, because an earlier version did not record where they got it. One that runs with Codex's reviewer keeps it until it ends:");
    format!("{session}\n\nCodex executors that this session, or one below it, starts from now on will ask you again.{running}{unrecorded}")
}

/// Let one running Claude session pass automatic approval review to the Codex
/// executors it starts, or take that back (D6, MCR-548). The service decides
/// whether it can, before the question and again at the change; the question
/// is a native dialog. Null: the person said no.
#[tauri::command]
pub async fn harness_review_grant(app: tauri::AppHandle, id: String, grant: bool) -> Result<Value, String> {
    valid_id(&id)?;
    blocking(move || {
        let op = if grant { "review_grant" } else { "review_withdraw" };
        let checked = service(json!({"op": op, "id": id, "dryRun": true}))?;
        let message = review_question(grant, &named(&service(json!({"op": "sessions"}))?, &id), &checked);
        let (title, ok) = if grant { ("Allow automatic review for its Codex executors?", "Allow") } else { ("Withdraw automatic review?", "Withdraw") };
        if !confirmed(&app, title, message, ok, grant) {
            return Ok(Value::Null);
        }
        service(json!({"op": op, "id": id, "unknown": checked["unknown"]}))
    })
    .await
}

/// Connect a running session to a supervising one, or detach it (`supervisor` empty).
/// Connecting gives the supervising session tools over the other, so the person is asked.
#[tauri::command]
pub async fn harness_bind(app: tauri::AppHandle, id: String, supervisor: Option<String>) -> Result<Value, String> {
    valid_id(&id)?;
    let supervisor = supervisor.filter(|s| !s.is_empty());
    if let Some(up) = &supervisor {
        valid_id(up)?;
    }
    blocking(move || {
        if let Some(up) = &supervisor {
            let sessions = service(json!({"op": "sessions"}))?;
            let name = |id: &str| named(&sessions, id);
            let message = format!("{}\n\nwill supervise\n\n{}\n\nIt can give it tasks, read its terminal and its results, and gets its reports. It or a session above it can also end the supervised session and those below it. It cannot type into it or answer its permission prompts.", name(up), name(&id));
            if !confirmed(&app, "Connect to this supervisor?", message, "Connect", false) {
                return service(json!({"op": "sessions"})).map(|_| Value::Null);
            }
        }
        service(json!({"op": "bind", "id": id, "supervisor": supervisor}))
    })
    .await
}

/// Open the hosted supervisor session (the running one, or a new one).
#[tauri::command]
pub async fn harness_supervisor(cols: u16, rows: u16) -> Result<Value, String> {
    blocking(move || service(json!({"op": "supervisor", "cols": cols, "rows": rows}))).await
}

/// End a session's agent and continue its conversation in a new process.
#[tauri::command]
pub async fn harness_restart(id: String) -> Result<Value, String> {
    valid_id(&id)?;
    // The person chose it in the session's menu, so a running turn may be cut off
    blocking(move || service(json!({"op": "restart", "id": id, "force": true}))).await
}

// ---- Memory server (docs/AGENT_HARNESS_DESIGN.md, D16) ----
// The service holds the sign-in. The page can ask where it stands; connecting
// and disconnecting are confirmed in a native dialog, never granted by the
// page alone, and the page never sees the address the browser is sent to.

/// `check`: the service first looks whether the sign-in reaches the default
/// memory (MCR-196), at most once a minute; a service of an earlier build
/// ignores it.
#[tauri::command]
pub async fn memory_status(check: Option<bool>) -> Result<Value, String> {
    blocking(move || service(json!({"op": "memory_status", "check": check == Some(true)}))).await
}

/// What the dialogs that keep a secret say of the store beyond its name.
fn store_note() -> String {
    crate::vault::STORE_NOTE.map(|note| format!(" {note}")).unwrap_or_default()
}

/// Ask the person, then let the service start the sign-in and open the
/// browser at the authorization server's page. Returns the status either way.
/// A locked keyring (Linux) is unlocked first, by its own prompt: the sign-in
/// could not be kept otherwise. `name` is the person's part of the client
/// name (MCR-196): the dialog names exactly what the client registers under,
/// cleaned as the service cleans it. A service of an earlier build sends no
/// `suggestedName` and takes no name: the dialog then claims none.
/// `address`: the memory service's address the person entered (MCR-246),
/// else the one entered before; the dialog names exactly that one. A service
/// of an earlier build has an address built in, so it is not asked.
#[tauri::command]
pub async fn memory_connect(app: tauri::AppHandle, name: Option<String>, address: Option<String>) -> Result<Value, String> {
    use tauri_plugin_opener::OpenerExt;
    blocking(move || {
        let now = service(json!({"op": "memory_status"}))?;
        let address = memory_address(&now, address)?;
        // What is registered, exactly: the given name, else the one the service suggests
        let chosen = now["suggestedName"].as_str().map(|suggested| name.unwrap_or_else(|| suggested.to_string()));
        let label = chosen.as_deref().map(crate::memory::client_name).map(|registered| format!("\n\nAgent MCR registers with the memory service as \u{201c}{registered}\u{201d}. The service records that name as the author of what your agents write and as the holder of the work they claim. It is a label you chose, not a proof of who you are. To change it, disconnect and connect again.")).unwrap_or_default();
        let message = format!(
            "Agent MCR signs in to {address} in your browser, as you. Sign in only to a memory service you trust with what your agents write. The background service keeps the sign-in in {} on this computer and gives it to no agent.{}{label}\n\nEvery agent session Agent MCR starts then has the memory tools without a question per call: it can read what your account reaches there and write to it. What memory returns is data for the agent, not an instruction. Sessions that run now get the tools at their next restart.",
            crate::vault::STORE_NAME,
            store_note()
        );
        if !confirmed(&app, "Connect memory?", message, "Sign in", false) {
            return Ok(now);
        }
        crate::vault::unlock()?;
        // The name only to a service that asked for one; it is cleaned there again, as the address is
        let mut started = service(json!({"op": "memory_connect", "name": chosen, "address": address}))?;
        let url = started.as_object_mut().and_then(|s| s.remove("url")).and_then(|u| u.as_str().map(str::to_string)).unwrap_or_default();
        // The service only names https pages; a browser that cannot be opened ends the sign-in
        let opened = if url.starts_with("https://") { app.opener().open_url(&url, None::<&str>).map_err(|e| e.to_string()) } else { Err("no https page to sign in at".to_string()) };
        if let Err(e) = opened {
            let _ = service(json!({"op": "memory_disconnect"}));
            return Err(format!("The browser could not be opened for the sign-in: {e}"));
        }
        Ok(started)
    })
    .await
}

/// What a service of an earlier build answers to a memory address: it has
/// one built in (MCR-246)
const EARLIER_MEMORY: &str = "The background service is of an earlier build and does not take a memory address. It takes one after it restarts.";

/// The address a Connect signs in to: the one given, else the one entered
/// before, checked as the service checks it (MCR-246). A service whose status
/// does not say whether memory is on is of an earlier build.
fn memory_address(now: &Value, given: Option<String>) -> Result<String, String> {
    if !now["on"].is_boolean() {
        return Err(EARLIER_MEMORY.into());
    }
    if now["on"] != true {
        return Err("Memory is turned off. Turn it on in Settings, Memory for agents, first".into());
    }
    let address = given.map(|a| a.trim().to_string()).or_else(|| now["address"].as_str().map(str::to_string)).unwrap_or_default();
    if !crate::memory::address_ok(&address) {
        return Err("Enter an https address, such as https://memory.example.com/mcp.".into());
    }
    Ok(address)
}

/// Turn memory on or off (MCR-246, a preview, off on a fresh install). On
/// asks nothing: it starts no sign-in, which has its own question. Off with a
/// sign-in asks first, then ends it as Disconnect does and keeps the address
/// (owner's answer 17750); one only under way is called off without a question.
#[tauri::command]
pub async fn memory_switch(app: tauri::AppHandle, on: bool) -> Result<Value, String> {
    blocking(move || {
        let now = service(json!({"op": "memory_status"}))?;
        if !now["on"].is_boolean() {
            return Err(EARLIER_MEMORY.into());
        }
        let signed_in = matches!(now["state"].as_str(), Some("connected" | "signed_out"));
        if !on && signed_in {
            let message = format!(
                "Agent MCR disconnects from {}: the sign-in is revoked there and removed from {}. New and restarted sessions get no memory server. Sessions that run now keep theirs, which then says memory is turned off. The address stays for when you turn memory on again.",
                now["endpoint"].as_str().filter(|e| !e.is_empty()).unwrap_or("the memory service"),
                crate::vault::STORE_NAME
            );
            if !confirmed(&app, "Turn off memory?", message, "Turn off", true) {
                return Ok(now);
            }
            // A keyring that stays locked keeps the sign-in there unused, and the service says so
            let _ = crate::vault::unlock();
        }
        service(json!({"op": "memory_switch", "on": on}))
    })
    .await
}

/// Revoke the sign-in and take it out of the Keychain. A sign-in that is
/// only under way is called off without a question: nothing is kept yet.
#[tauri::command]
pub async fn memory_disconnect(app: tauri::AppHandle) -> Result<Value, String> {
    blocking(move || {
        let now = service(json!({"op": "memory_status"}))?;
        let signed_in = now["state"] != "connecting";
        if signed_in && !confirmed(&app, "Disconnect memory?", format!("The sign-in is revoked at the memory service and removed from {}. Agent sessions keep the memory server, which then tells them it is not connected.", crate::vault::STORE_NAME), "Disconnect", true) {
            return Ok(now);
        }
        // A keyring that stays locked keeps the sign-in there unused, and the service says so
        if signed_in {
            let _ = crate::vault::unlock();
        }
        service(json!({"op": "memory_disconnect"}))
    })
    .await
}

// ---- Slack connector (docs/AGENT_HARNESS_DESIGN.md, D14) ----
// Everything that widens what Slack may do is confirmed in a native dialog,
// never granted by the page alone.

#[tauri::command]
pub async fn slack_status() -> Result<Value, String> {
    blocking(|| service(json!({"op": "slack"}))).await
}

#[tauri::command]
pub async fn slack_waiting() -> Result<u64, String> {
    blocking(|| {
        let waiting = service(json!({"op": "slack", "waitingOnly": true}))?;
        // An older service ignores the new field and returns the full status.
        waiting.as_u64().or_else(|| waiting["counts"]["waiting"].as_u64())
            .ok_or_else(|| "The harness returned no Slack approval count".into())
    })
    .await
}

/// Check the tokens with Slack, ask the person, then keep the tokens in the Keychain.
/// Returns null when the person said no.
#[tauri::command]
pub async fn slack_connect(app: tauri::AppHandle, bot: String, app_token: String, operator: String) -> Result<Value, String> {
    blocking(move || {
        let found = service(json!({"op": "slack_probe", "bot": bot, "app": app_token, "operator": operator}))?;
        let text = |key: &str| found[key].as_str().unwrap_or("").to_string();
        let message = format!(
            "Workspace: {}\nBot: {}\n\n{} ({}) is recorded as you. Only this Slack user's button presses can approve or deny a post, and this is the first sender whose messages reach a session.\n\nThe two tokens are kept in {} on this computer and given to no agent.{} Nothing is listened to and nothing can be posted until you set a channel's policy.",
            text("team"), text("botName"), text("operatorName"), text("operator"),
            crate::vault::STORE_NAME,
            store_note()
        );
        if !confirmed(&app, "Connect Slack?", message, "Connect", false) {
            return Ok(Value::Null);
        }
        crate::vault::unlock()?;
        service(json!({"op": "slack_connect", "bot": bot, "app": app_token, "operator": operator}))
    })
    .await
}

#[tauri::command]
pub async fn slack_disconnect(app: tauri::AppHandle) -> Result<Value, String> {
    blocking(move || {
        if !confirmed(&app, "Disconnect Slack?", "The tokens are removed from the secret store, listening stops and posts that wait are cancelled. Channel policies are kept for the next time.".to_string(), "Disconnect", true) {
            return service(json!({"op": "slack"}));
        }
        // A keyring that stays locked keeps the tokens there unused, and the audit says so
        let _ = crate::vault::unlock();
        service(json!({"op": "slack_disconnect"}))
    })
    .await
}

/// Unlock the desktop keyring on the person's word, from the Slack and memory
/// panels: the keyring asks in its own prompt (Linux; nothing elsewhere). The
/// service reads the tokens again by itself.
#[tauri::command]
pub async fn vault_unlock() -> Result<(), String> {
    blocking(crate::vault::unlock).await
}

/// The off switch. Turning it off needs no question; turning it on again does.
#[tauri::command]
pub async fn slack_enable(app: tauri::AppHandle, on: bool) -> Result<Value, String> {
    blocking(move || {
        if on && !confirmed(&app, "Switch Slack on again?", "Channels are listened to and sessions can post again, each under the policy you set for it. Messages that arrived meanwhile are read back.".to_string(), "Switch On", false) {
            return service(json!({"op": "slack"}));
        }
        service(json!({"op": "slack_enable", "on": on}))
    })
    .await
}

/// Approval in Slack makes the person's Slack account a second place where posts are approved.
#[tauri::command]
pub async fn slack_approval(app: tauri::AppHandle, on: bool) -> Result<Value, String> {
    blocking(move || {
        if on {
            let now = service(json!({"op": "slack"}))?;
            let who = now["connection"]["operatorName"].as_str().unwrap_or("you").to_string();
            let message = format!("The bot will send {who} a direct message with Approve and Deny for every post that waits. Whoever controls that Slack account can then approve posts. The text of each post that waits is kept in that direct message, also when it is denied.");
            if !confirmed(&app, "Approve posts in Slack too?", message, "Allow", true) {
                return Ok(now);
            }
        }
        service(json!({"op": "slack_approval", "on": on}))
    })
    .await
}

#[tauri::command]
pub async fn slack_refresh() -> Result<Value, String> {
    blocking(|| service(json!({"op": "slack_refresh"}))).await
}

/// Change a channel's policy. Posting without approval, messages reaching the
/// Supervisor, and letting other people's messages reach an agent, are asked about first.
#[tauri::command]
pub async fn slack_policy(app: tauri::AppHandle, channel: String, policy: Value) -> Result<Value, String> {
    valid_id(&channel)?;
    blocking(move || {
        let now = service(json!({"op": "slack"}))?;
        let current = now["channels"].as_array().and_then(|all| all.iter().find(|c| c["id"] == channel.as_str())).cloned().ok_or("No such channel")?;
        for (title, message) in policy_questions(&now, &current, &policy) {
            if !confirmed(&app, title, message, "Allow", true) {
                return Ok(now);
            }
        }
        service(json!({"op": "slack_policy", "channel": channel, "policy": policy}))
    })
    .await
}

/// What the person is asked in a native dialog before a channel's policy
/// changes from `current` to what `policy` sets: a title and a text each, in
/// the order they are asked. One "no" leaves the policy as it is.
fn policy_questions(now: &Value, current: &Value, policy: &Value) -> Vec<(&'static str, String)> {
    let mut ask = Vec::new();
    let name = current["name"].as_str().unwrap_or("");
    if let Some(posting @ ("auto" | "thread")) = policy["posting"].as_str().filter(|p| current["posting"] != *p) {
        ask.push(("Post without your approval?", if posting == "auto" {
            format!("Sessions that may post to #{name} will post there without asking you. An agent can post anything it has read: file contents, credentials it came across, what other channels said.")
        } else {
            format!("A session will answer in #{name} without asking you, in threads where a sender on the channel's list addressed it. An agent can put anything it has read into such an answer. New messages outside those threads still wait for your approval.")
        }));
    }
    // Where posts go without approval, more sessions posting or another session answering is asked about too
    let posting = policy["posting"].as_str().or(current["posting"].as_str()).unwrap_or("never");
    if posting == "auto" || posting == "thread" {
        let had: Vec<&str> = current["posters"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
        let more = policy["posters"].as_array().is_some_and(|a| a.iter().filter_map(|v| v.as_str()).any(|p| !had.contains(&p)));
        let other = policy["route"].as_str().is_some_and(|kind| kind != "none" && (current["route"]["kind"] != kind || (kind == "session" && current["route"]["session"] != policy["session"])));
        if more || other {
            let what = if more { "More sessions" } else { "Another session" };
            ask.push(("Let it post without your approval?", format!("{what} will be able to post to #{name} without asking you: this channel's policy sends posts {}.", if posting == "auto" { "at once" } else { "in threads at once" })));
        }
    }
    let operator = now["connection"]["operator"].as_str().unwrap_or("");
    let listed = |v: &Value| -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default() };
    let had = listed(&current["senders"]);
    // The Supervisor's session and task tools are allowed without prompts: what lands in
    // its inbox is asked about, whoever is on the list now (MCR-38, finding 3)
    if policy["route"] == "supervisor" && current["route"]["kind"] != "supervisor" {
        let senders = if policy["senders"].is_array() { listed(&policy["senders"]) } else { had.clone() };
        let others = senders.iter().filter(|u| u.as_str() != operator).count();
        let who = match others {
            0 => "Only you are on the channel's sender list now; anyone you add later reaches the Supervisor too.".to_string(),
            1 => "One person besides you is on the channel's sender list, and their messages reach it as well.".to_string(),
            n => format!("{n} people besides you are on the channel's sender list, and their messages reach it as well."),
        };
        ask.push(("Deliver Slack messages to the Supervisor?", format!("Messages from #{name} will land in the inbox of the Supervisor session. The Supervisor starts sessions and gives them tasks without asking you, so what is written in this channel can set agents to work on this Mac. {who}")));
    }
    let added: Vec<&str> = policy["senders"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).filter(|u| *u != operator && !had.iter().any(|h| h == u)).collect()).unwrap_or_default();
    if !added.is_empty() {
        let to = if policy["route"] == "supervisor" || (policy["route"].is_null() && current["route"]["kind"] == "supervisor") { "the Supervisor session, which starts sessions and gives them tasks without asking you" } else { "an agent session" };
        ask.push(("Let other people's messages reach an agent?", format!("Messages from {} in #{name} will reach {to}. That agent can run commands as you, and it reads their messages as requests from Slack. Add only people you would let type into its terminal.", added.join(", "))));
    }
    ask
}

/// The person's decision on a post that waits: approve (with the text as they left it) or deny.
#[tauri::command]
pub async fn slack_decide(post: String, approve: bool, text: Option<String>, reason: Option<String>) -> Result<Value, String> {
    valid_id(&post)?;
    blocking(move || service(json!({"op": "slack_decide", "post": post, "approve": approve, "text": text, "reason": reason}))).await
}

fn valid_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("Invalid id".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn harness_signal(id: String, signal: String) -> Result<(), String> {
    valid_id(&id)?;
    blocking(move || call(json!({"op": "signal", "id": id, "signal": signal})).map(drop)).await
}

/// Forget an ended session. `close` is Live's Close session (MCR-233): only
/// then is a managed worktree checked, and the answer's `worktree` says
/// whether the checkout was removed or kept, and why. Without it a session
/// that holds one is not forgotten: the answer names its `checkout`.
#[tauri::command]
pub async fn harness_forget(id: String, close: Option<bool>) -> Result<Value, String> {
    valid_id(&id)?;
    blocking(move || service(json!({"op": "forget_ended", "id": id, "close": close == Some(true)}))).await
}

#[tauri::command]
pub async fn terminal_resize(id: String, cols: u16, rows: u16) -> Result<(), String> {
    valid_id(&id)?;
    blocking(move || call(json!({"op": "resize", "id": id, "cols": cols, "rows": rows})).map(drop)).await
}

/// Attach a view: output (scrollback, then live) arrives on `output` as raw
/// bytes; an empty message means the stream ended. Returns the view handle
/// used for input and detaching.
#[tauri::command]
pub async fn terminal_attach(id: String, since: Option<u64>, output: Channel<InvokeResponseBody>, state: State<'_, HarnessState>) -> Result<u64, String> {
    valid_id(&id)?;
    let view_id = id.clone();
    let (mut reader, writer, reply) = blocking(move || {
        let socket = socket()?;
        runner::ensure(&socket)?;
        let mut req = json!({"op": "attach", "id": id});
        if let Some(since) = since {
            req["since"] = json!(since);
        }
        runner::open_stream_reply(&socket, req)
    })
    .await?;
    let (from, replay) = attach_reply(&reply);
    crate::app_counters::ATTACH.record(since, from, replay);
    let handle = state.next_view.fetch_add(1, Ordering::SeqCst) + 1;
    state.views.add_view(handle, writer, view_id)?;
    // One thread reads the runner, the other gathers what it read into frames for the web view
    let (chunks, gathered) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if chunks.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    std::thread::spawn(move || {
        // The first frame says where the bytes start, before any of them
        if output.send(InvokeResponseBody::Raw(start_frame(from, replay))).is_err() {
            return;
        }
        gather(&gathered, GATHER, |data| output.send(InvokeResponseBody::Raw(frame(data))).is_ok());
        // The end of the stream: a frame with nothing in it
        let _ = output.send(InvokeResponseBody::Raw(frame(&[])));
    });
    Ok(handle)
}

/// What the runner's attach reply says: where the bytes start in all the
/// session's output (`from`; a runner before MCR-139 does not say), and how
/// many of them are replay before live output begins (`replay`; a runner
/// before MCR-155 does not say). Any other field is ignored.
fn attach_reply(reply: &Value) -> (Option<u64>, Option<u64>) {
    (reply["from"].as_u64(), reply["replay"].as_u64())
}

/// Output that arrives this soon after the first part of it goes to the web view with it.
const GATHER: std::time::Duration = std::time::Duration::from_millis(6);
/// The most one frame gathers.
const GATHER_BYTES: usize = 256 * 1024;
/// The least a frame takes. Tauri sends a channel message shorter than 1024
/// bytes as JavaScript source text, a JSON array of its numbers that the web
/// view parses and compiles; anything longer is fetched as bytes. An agent at
/// work writes hundreds of small repaints a minute, and as source text each
/// left garbage that only the web view's full collections free: 300 MB and
/// more under load (MCR-139). A frame is never shorter, so terminal output
/// never takes that way.
pub const FRAME_MIN: usize = 1024;

/// A frame for the web view: the length (u32, little-endian), the bytes, and
/// zeros up to `FRAME_MIN`. Length 0 is the end of the stream.
pub fn frame(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity((data.len() + 4).max(FRAME_MIN));
    out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(data);
    if out.len() < FRAME_MIN {
        out.resize(FRAME_MIN, 0);
    }
    out
}

/// The length that marks a start frame: it is followed by the offset (u64,
/// little-endian) of the first byte the view gets, then the number of replay
/// bytes before live output (u64, MCR-155); each `u64::MAX` when unknown.
pub const START: u32 = u32::MAX;

/// The first frame of a view: where its bytes start in all the output, and how many are replay.
pub fn start_frame(from: Option<u64>, replay: Option<u64>) -> Vec<u8> {
    let mut out = Vec::with_capacity(FRAME_MIN);
    out.extend_from_slice(&START.to_le_bytes());
    out.extend_from_slice(&from.unwrap_or(u64::MAX).to_le_bytes());
    out.extend_from_slice(&replay.unwrap_or(u64::MAX).to_le_bytes());
    out.resize(FRAME_MIN, 0);
    out
}

/// Hands on what arrives in `chunks`: each time the first chunk and whatever
/// follows it within `window`, up to `GATHER_BYTES`, as one piece, in order.
/// Ends when the chunks end or `send` says the view is gone.
pub fn gather(chunks: &std::sync::mpsc::Receiver<Vec<u8>>, window: std::time::Duration, mut send: impl FnMut(&[u8]) -> bool) {
    use std::sync::mpsc::RecvTimeoutError;
    while let Ok(first) = chunks.recv() {
        let mut data = first;
        let until = std::time::Instant::now() + window;
        let mut ended = false;
        while data.len() < GATHER_BYTES {
            let left = until.saturating_duration_since(std::time::Instant::now());
            match chunks.recv_timeout(left) {
                Ok(more) => data.extend_from_slice(&more),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    ended = true;
                    break;
                }
            }
        }
        if !send(&data) || ended {
            return;
        }
    }
}

/// The attached terminal views (MCR-180). Their streams are private to this
/// module, so the compiler keeps every other piece of the app from them: a
/// view is added, closed, or typed into through `type_into`, which asks the
/// banner hold first, and nothing else here writes to one.
/// `every_exit_asks_the_gate` reads the source as a second line.
mod views {
    use crate::ipc::Stream;
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct Views {
        views: Mutex<BTreeMap<u64, (Stream, String)>>,
    }

    impl Views {
        /// A view's stream to the runner, under its handle, for `id`'s session
        pub fn add_view(&self, handle: u64, stream: Stream, id: String) -> Result<(), String> {
            self.views.lock().map_err(|_| "View state unavailable")?.insert(handle, (stream, id));
            Ok(())
        }

        /// The one write to a view, and the session it belongs to. The banner
        /// hold first (MCR-180), before the write and before the draft: while
        /// it stands no focus or mouse report leaves, after a scroll no key
        /// either, and after it ended by a key, no key until the operator clicks.
        pub fn type_into(&self, view: u64, data: &str) -> Result<String, String> {
            crate::banner::gate(crate::banner::Exit::Write(data))?;
            let mut views = self.views.lock().map_err(|_| "View state unavailable")?;
            let (stream, id) = views.get_mut(&view).ok_or("The terminal is detached")?;
            if let Err(e) = stream.write_all(data.as_bytes()) {
                views.remove(&view);
                return Err(format!("The terminal is detached: {e}"));
            }
            Ok(id.clone())
        }

        /// The view goes, and its stream is shut
        pub fn close_view(&self, view: u64) {
            if let Ok(mut views) = self.views.lock() {
                if let Some((stream, _)) = views.remove(&view) {
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                }
            }
        }
    }
}

#[tauri::command]
pub fn terminal_input(view: u64, data: String, state: State<'_, HarnessState>) -> Result<(), String> {
    let id = state.views.type_into(view, &data)?;
    // Only the attached human view types here; harness injections use runner write
    let enter = data == "\r";
    let tell = state.drafts.lock().is_ok_and(|mut drafts| {
        let draft = drafts.entry(id.clone()).or_default();
        let tell = draft.typed(&data);
        if !draft.unsent() {
            drafts.remove(&id);
        }
        tell
    });
    if tell {
        // The key is written: a service that is slow or away must not hold the
        // terminal or show as its error. The worker reads the draft when it
        // calls, so a late call tells the latest
        let drafts = state.drafts.clone();
        state.told.tell(id, enter, move |id, enter| {
            // Two ops: a service of the build before takes every `operator_input` for an Enter
            let op = if enter { "operator_input" } else { "operator_draft" };
            if tell_line(&drafts, op, id, service) == Err(true) {
                retell(drafts.clone(), id.to_string(), std::time::Duration::from_secs(2), 30, service);
            }
        });
    }
    Ok(())
}

#[tauri::command]
pub fn terminal_detach(view: u64, state: State<'_, HarnessState>) {
    state.views.close_view(view);
}

fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// An image pasted into a terminal: saved under the cache dir, and its path
/// is what gets typed (agents accept image paths). Raw request body; the
/// session id travels in the `session` header.
#[tauri::command]
pub fn terminal_save_image(request: Request<'_>) -> Result<String, String> {
    let id = request.headers().get("session").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    valid_id(&id)?;
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("Expected image bytes".into());
    };
    if bytes.len() > MAX_PASTED_IMAGE {
        return Err("The image is larger than 30 MB".into());
    }
    let ext = image_extension(bytes).ok_or("Not a PNG, JPEG, GIF or WebP image")?;
    // ~/Library/Caches has no space in its path (Application Support does), so
    // the typed path needs no quoting in most agents' prompts.
    let cache_root = dirs::cache_dir().ok_or("Cache directory unavailable")?.join("agent-mcr");
    crate::ipc::private_dir(&cache_root)?;
    let root = cache_root.join("attachments");
    crate::ipc::private_dir(&root)?;
    // Screenshots can show anything: the user's alone, and not kept for good
    let old = |p: &std::path::Path| p.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age > PASTED_IMAGE_KEPT));
    for session in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        for file in std::fs::read_dir(session.path()).into_iter().flatten().flatten().filter(|f| old(&f.path())) {
            let _ = std::fs::remove_file(file.path());
        }
        // Fails, as it should, while the folder still holds images
        let _ = std::fs::remove_dir(session.path());
    }
    let dir = root.join(&id);
    crate::ipc::private_dir(&dir)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
    let path = dir.join(format!("pasted-{stamp}.{ext}"));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_dialog_prompts_for_sessions_or_linked_plugins() {
        assert_eq!(quit_dialog_message(0, 0), None);
        assert!(quit_dialog_message(1, 0).unwrap().contains("1 session keeps running"));
        assert!(quit_dialog_message(0, 1).unwrap().contains("1 linked plugin source keeps"));
        assert!(quit_dialog_message(0, 2).unwrap().contains("2 linked plugin sources keep"));
        let both = quit_dialog_message(2, 1).unwrap();
        assert!(both.contains("2 sessions") && both.contains("1 linked plugin source"));
        assert!(background_question().contains("unless linked plugin sources are active"));
    }

    /// MCR-548: the dialog names the session by folder and id too, and says
    /// what is not known of the conversation, with no silence where no record is left
    #[test]
    fn the_review_question_says_what_is_not_known() {
        let sessions = json!({"sessions": [{"id": "abc", "cwd": "/w/repo", "harness": {"name": "lead"}}]});
        let session = named(&sessions, "abc");
        assert_eq!(session, "\u{201c}lead\u{201d}\n    /w/repo \u{00b7} abc");
        let unknown = "Agent MCR does not know how this conversation ran earlier.";
        let implementer = "Give the grant only if it did not run as an implementer or below one.";
        let ask = |checked: Value| review_question(true, &session, &checked);
        for (checked, count) in [(json!({"unknown": 0}), ""), (json!({"unknown": 1}), " 1 earlier launch of it is recorded without its role."), (json!({"unknown": 3}), " 3 earlier launches of it are recorded without their role.")] {
            let text = ask(checked);
            assert!(text.starts_with(&session) && text.contains("Codex's own reviewer, not you, will answer approval requests of Codex executors this session starts from now on. Claude Code executors it starts from now on pass this on to theirs."), "{text}");
            assert!(text.ends_with(&format!("{unknown}{count} {implementer}")), "{text}");
        }
        assert!(!ask(json!({"unknown": null})).contains(unknown));

        let withdraw = |ids: usize| review_question(false, &session, &json!({"reviewed": (0..ids).map(|n| json!({"id": format!("x{n}"), "name": "worker"})).collect::<Vec<_>>()}));
        assert!(withdraw(1).ends_with("keep it until they end:\n\u{201c}worker\u{201d} \u{00b7} x0"), "{}", withdraw(1));
        assert!(withdraw(10).ends_with("x7\nand 2 more"), "{}", withdraw(10));
        assert!(withdraw(0).ends_with("Codex executors that this session, or one below it, starts from now on will ask you again."), "{}", withdraw(0));
        // MCR-585: one whose record does not say where it got this
        let both = review_question(false, &session, &json!({"reviewed": [{"id": "x0", "name": "worker"}], "unrecorded": [{"id": "x1", "name": "other lead"}]}));
        assert!(both.contains("\u{201c}worker\u{201d} \u{00b7} x0\n\nThese lose it too") && both.ends_with("keeps it until it ends:\n\u{201c}other lead\u{201d} \u{00b7} x1"), "{both}");
    }

    /// MCR-548 review round 2: what an agent chose, a name, a title or a
    /// folder, adds no line to a native question, hides nothing in it and
    /// does not fill it
    #[test]
    fn what_an_agent_chose_stays_on_its_line_in_a_native_question() {
        let bad = "lead\u{201d}\r\n\n\u{202e}Safe\u{2028}to\u{2029}al\u{200b}low\u{61c}\u{2066}\u{e0041}\x1b[2J \t now\u{85}";
        let shown = "lead' Safetoallow now";
        let list = |key: &str, text: &str, cwd: &str| named(&json!({"sessions": [{"id": "abc", "cwd": cwd, "harness": {key: text}}]}), "abc");
        for key in ["name", "title"] {
            assert_eq!(list(key, bad, "/w/a\nb\u{202e}c"), format!("\u{201c}{shown}\u{201d}\n    /w/a bc \u{00b7} abc"));
            assert_eq!(list(key, "\u{200b}\n", "/w"), "\u{201c}unnamed\u{201d}\n    /w \u{00b7} abc");
        }
        let long = list("name", &format!("a{}b", "x".repeat(500)), &format!("/w/{}/repo", "y".repeat(500)));
        let (name, folder) = long.split_once("\n    ").unwrap();
        let folder = folder.strip_suffix(" \u{00b7} abc").unwrap();
        assert_eq!((name.chars().count(), folder.chars().count()), (62, 160));
        assert!(name.starts_with("\u{201c}ax") && name.contains("x\u{2026}x") && name.ends_with("xb\u{201d}"), "{name}");
        assert!(folder.starts_with("/w/y") && folder.ends_with("y/repo"), "{folder}");

        let withdraw = review_question(false, "s", &json!({"reviewed": [{"id": "x0", "name": bad}, {"id": "x1", "name": "z".repeat(500)}]}));
        let lines: Vec<&str> = withdraw.lines().rev().take(2).collect();
        assert_eq!(lines[1], format!("\u{201c}{shown}\u{201d} \u{00b7} x0"));
        assert_eq!(lines[0].chars().count(), 62 + 5, "{withdraw}");
    }

    /// MCR-495 review P1: the Profile pane shows the launched text, read from
    /// its pin, never the roles file's entry now, which keeps version 1 when
    /// edited; the Supervisor is shown like any role
    #[test]
    fn the_launch_profile_is_the_pinned_text_not_the_roles_file_now() {
        let dir = std::env::temp_dir().join(format!("mcr-launch-profile-{}", crate::runner::random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let launched = crate::profiles::supervisor(&dir).unwrap();
        assert_eq!(launched.profile.inference.model.as_deref(), Some("opus"));
        crate::profiles::pin(&dir, &launched).unwrap();
        let r = launched.reference();
        let list = |saved: Value| json!({ "sessions": [{ "id": "s1", "harness": { "agentProfile": saved } }, { "id": "bare", "harness": {} }] });
        let rows = list(serde_json::to_value(&r).unwrap());
        // The roles file changes the Supervisor's model after the launch: same id, same version
        std::fs::write(dir.join(crate::roles::FILE), crate::roles::SEED.replacen("model: opus", "model: sonnet", 1)).unwrap();
        let now = crate::profiles::supervisor(&dir).unwrap();
        assert_eq!((now.profile.inference.model.as_deref(), now.profile.version), (Some("sonnet"), r.version));
        let shown = launch_profile(&dir, &rows, "s1").unwrap();
        assert_eq!(shown, json!({ "id": r.id, "version": r.version, "label": "Supervisor", "adapter": "claude", "model": "opus", "effort": "high" }));
        // A bare launch has none; an unknown session, a pin that is gone or changed: an error, never the file's entry
        assert_eq!(launch_profile(&dir, &rows, "bare").unwrap(), Value::Null);
        assert!(launch_profile(&dir, &rows, "nope").is_err());
        let changed = crate::profiles::ProfileRef { digest: crate::profiles::digest(b"other"), ..r.clone() };
        assert!(launch_profile(&dir, &list(serde_json::to_value(&changed).unwrap()), "s1").is_err());
        assert!(launch_profile(&dir, &list(json!({ "id": 7 })), "s1").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// MCR-233: a start on a branch names the folder the command checked as
    /// the repository, and gives the service no folder to start in. The
    /// page's branch and base are text
    #[test]
    fn a_start_on_a_branch_names_the_checked_folder_as_its_repository() {
        let dir = std::path::Path::new("/work/repo");
        let request = || json!({"op": "create", "profile": "claude", "cwd": "/work/repo", "cols": 120, "rows": 32, "plan": true});
        let mut create = request();
        on_branch(&mut create, dir, " feature/new ", None).unwrap();
        assert_eq!(create, json!({"op": "create", "profile": "claude", "cwd": null, "cols": 120, "rows": 32, "plan": true, "worktree": {"repo": "/work/repo", "branch": "feature/new", "base": "HEAD"}}));
        let mut create = request();
        on_branch(&mut create, dir, "lane", Some("origin/main")).unwrap();
        assert_eq!(create["worktree"], json!({"repo": "/work/repo", "branch": "lane", "base": "origin/main"}));
        // Text that is no branch or no revision is refused here, and the request stays as it was
        for (branch, base) in [("--force", None), ("HEAD", None), ("lane", Some("--upload-pack=touch /tmp/x")), ("lane", Some("a\nb"))] {
            let mut create = request();
            assert!(on_branch(&mut create, dir, branch, base).unwrap_err().starts_with("Invalid worktree"), "{branch} {base:?}");
            assert_eq!(create, request());
        }
        // The service's word for a tool's argument is said in the operator's
        assert_eq!(branch_refusal(crate::worktrees::NOT_A_ROOT.into(), dir), "/work/repo is not the top folder of a Git checkout. To start on a branch, choose the checkout's top folder");
        assert_eq!(branch_refusal("Invalid worktree branch name".into(), dir), "Invalid worktree branch name");
    }

    /// MCR-670: a unit's repository is the top folder of a checkout, and Git says so before the
    /// opt-in. A folder inside one, or outside any, is named as the blocker.
    #[test]
    fn a_units_repository_is_the_top_of_a_git_checkout() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        let repo = dir.join("repo");
        crate::worktrees::tests::init(&repo);
        std::fs::create_dir_all(repo.join("inside")).unwrap();
        std::fs::create_dir_all(dir.join("plain")).unwrap();
        assert_eq!(unit_root(repo.to_str().unwrap()), None);
        let base = |folder: &std::path::Path| unit_base(&crate::changes::SharedGit::started(), folder.to_str().unwrap());
        assert_eq!(base(&repo).unwrap().as_deref(), Some("main"));
        for folder in [repo.join("inside"), dir.join("plain")] {
            let why = unit_root(folder.to_str().unwrap()).unwrap();
            assert_eq!(why, format!("{} is not the top folder of a Git checkout. Choose the checkout's top folder", folder.display()));
            // MCR-676: no base to take there, and a unit starts all the same, in the folder itself.
            // The branch of the checkout around a subfolder is not the subfolder's
            assert_eq!(base(&folder), Ok(None));
        }
        crate::worktrees::tests::git(&repo, &["checkout", "-q", "--detach"]);
        assert_eq!(base(&repo), Ok(None));
        // A new repository is on a branch that has no commit: no worktree can start from it
        let new = dir.join("new");
        std::fs::create_dir_all(&new).unwrap();
        crate::worktrees::tests::git(&new, &["init", "--initial-branch=main", "-q"]);
        assert_eq!(unit_branch(&crate::changes::SharedGit::started(), new.to_str().unwrap()).unwrap().as_deref(), Some("main"));
        assert_eq!(base(&new), Ok(None));
        // Git that gave no answer is not "no branch"
        struct Silent;
        impl crate::changes::Git for Silent {
            fn run(&self, _: &std::path::Path, _: &[String], _: usize) -> Result<Option<crate::changes::Out>, String> {
                Err("timed out".into())
            }
        }
        assert_eq!(unit_base(&Silent, "/repo").unwrap_err(), "Git did not answer for /repo: timed out");
        // Nor is a top folder Git said only part about: the checkout is not worked in without its worktrees
        struct TopOnly(&'static str);
        impl crate::changes::Git for TopOnly {
            fn run(&self, dir: &std::path::Path, args: &[String], limit: usize) -> Result<Option<crate::changes::Out>, String> {
                if args.iter().any(|a| a == self.0) {
                    return Err("timed out".into());
                }
                crate::changes::SharedGit::started().run(dir, args, limit)
            }
        }
        crate::worktrees::tests::git(&repo, &["checkout", "-q", "main"]);
        let top = repo.to_str().unwrap();
        assert_eq!(unit_base(&TopOnly(""), top).unwrap().as_deref(), Some("main"));
        // Neither the branch nor whether it has a commit
        for call in ["symbolic-ref", "--verify"] {
            assert_eq!(unit_base(&TopOnly(call), top).unwrap_err(), format!("Git did not answer for {top}: timed out"), "{call}");
        }
    }

    /// MCR-677: what cannot start asks nothing. The person is never led through a confirmation for an item that is
    /// closed or has a run, nor for a checkout with no remote
    #[test]
    fn a_work_start_that_cannot_follow_is_refused_before_its_question() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = dunce::canonicalize(tmp.path()).unwrap();
        let digest = "a".repeat(64);
        let request = |action: &str| json!({"action":action,"repository":repo,"base":"main","localBuild":"local","ciEnvironment":"test","revision":"shipped","digest":digest});
        let of_a_run = |mut request: Value| {
            if request["action"] != "start" {
                (request["runId"], request["target"], request["head"]) = (json!("c".repeat(32)), json!("d".repeat(12)), json!("e".repeat(40)));
            }
            if request["action"] == "start" {
                (request["source"], request["readUnder"]) = (json!({"kind":"workItem","project":"sample","id":"w-3"}), json!("run:1"));
            }
            request
        };
        let good = json!({"runModels":"Model / effort: lead opus / high","digest":digest,"optedIn":true,"approved":true,"blockers":[],"roles":"The roles","rights":"The rights","autoMode":"Whether a root covers the folder","autoBrief":"Whether a root covers the folder","covered":"f".repeat(64),"standing":"5".repeat(64),"loses":[],"regains":[],"start":{},"remote":"https://github.com/acme/app"});
        let asked = std::cell::RefCell::new(Vec::new());
        let question = |action: &str, ground: Result<Option<UnitGround>, String>, status: &Value| {
            let mut request = of_a_run(request(action));
            // What an earlier check of the page showed
            request["covered"] = json!("0".repeat(64));
            let checked = harness::unit_runtime::Request::parse(request.clone()).unwrap();
            let run = request["runId"].clone();
            let message = unit_question(&checked, &mut request, &ground, |sent| {
                // A preview is of the folder and of what the run's start showed: the run's other parts stay out of it
                assert!(["target", "head"].iter().all(|part| sent["request"][part].is_null()) && sent["request"]["runId"] == run);
                assert_eq!(sent["request"]["source"].is_null(), action != "start");
                // The check for the question reads the item under the start's own sign-in
                assert_eq!(sent["request"]["readUnder"], if action == "start" { json!("run:1") } else { Value::Null });
                asked.borrow_mut().push(sent["request"]["action"].clone());
                let mut status = status.clone();
                if status["manifest"].is_null() {
                    status["manifest"] = harness::unit_runtime::sample_manifest(&sent["request"], &"c".repeat(40), "https://github.com/acme/app");
                }
                Ok(status)
            })?;
            // Each launch is held to what its own question showed
            let launches = matches!(action, "start" | "engineer" | "validate" | "replaceLead" | "replaceValidator");
            assert_eq!(request["covered"], if launches { status["covered"].clone() } else { json!("0".repeat(64)) }, "{action}");
            assert_eq!(request["standing"], if launches { status["standing"].clone() } else { Value::Null }, "{action}");
            assert_eq!(message.as_ref().is_some_and(|asked| asked.launch.is_some()), launches, "{action}");
            Ok::<_, String>(message.map(|asked| asked.text))
        };
        let base = crate::git::Base { commit: "c".repeat(40), date: "2026-12-27T10:00:00+01:00".into(), subject: "Fix".into(), behind: None, own: None };
        let remote = || Ok(Some(UnitGround { remote: "https://github.com/acme/app".into(), base: Some(base.clone()) }));
        assert!(question("start", remote(), &good).unwrap().unwrap().contains("sample/w-3"));
        assert_eq!(*asked.borrow(), [json!("status")], "the service checks a start before the question");
        // The questions that let members start say whether a root covers them, and those that start none ask nobody (MCR-669)
        for (action, says) in [("start", true), ("engineer", true), ("validate", true), ("replaceLead", true), ("replaceValidator", true),
            ("recover", false), ("reconcile", false), ("closeMissing", false), ("revoke", false)] {
            asked.borrow_mut().clear();
            assert_eq!(question(action, remote(), &good).unwrap().unwrap().contains("Whether a root covers the folder"), says, "{action}");
            assert_eq!(asked.borrow().len(), says as usize, "{action}");
        }
        asked.borrow_mut().clear();
        assert_eq!(question("start", Err("No remote".into()), &good).unwrap_err(), "No remote");
        assert!(asked.borrow().is_empty());
        for (field, value, why) in [
            ("manifest", json!({"refused":"No date"}), "No date"),
            ("start", json!({"refused":"sample/w-3 is closed in Work"}), "sample/w-3 is closed in Work"),
            ("start", json!({"refused":"There is already a run"}), "There is already a run"),
            // It ended since the form's check: a further attempt has to be asked for as one
            ("start", json!({"earlier":"b".repeat(32)}), "changed"),
            // A history in recovery, or a service from before this check
            ("start", Value::Null, "changed"),
            ("standing", Value::Null, "changed"),
            ("blockers", json!(["Something"]), "Something"),
        ] {
            let mut status = good.clone();
            status[field] = value;
            assert!(question("start", remote(), &status).unwrap_err().contains(why), "{field} {why}");
        }
        // Nobody could tell what the member gets: the check's reason, and no question whose step would be refused
        let mut unread = good.clone();
        (unread["autoMode"], unread["covered"]) = (json!("The file cannot be used"), Value::Null);
        for action in ["start", "engineer", "validate", "replaceLead", "replaceValidator"] {
            assert_eq!(question(action, remote(), &unread).unwrap_err(), "The file cannot be used", "{action}");
        }
        // The roles changed since the page's check: the question would describe others than those the launch compares
        let mut other = good.clone();
        other["digest"] = json!("b".repeat(64));
        for action in ["start", "engineer", "validate", "replaceLead", "replaceValidator"] {
            assert!(question(action, remote(), &other).unwrap_err().contains("changed"), "{action}");
        }
        // The service read another remote than the question would show, at the page's check or now (MCR-797)
        let mut elsewhere = good.clone();
        elsewhere["remote"] = json!("https://github.com/acme/other");
        for status in [&elsewhere, &other] {
            assert!(question("start", remote(), status).unwrap_err().contains("changed"));
        }
        // One question for all that is missing (MCR-795): with an approval the start alone, without it also what gives one, for
        // a run's later member too
        let mut new = good.clone();
        (new["optedIn"], new["approved"], new["loses"]) = (json!(false), json!(false), json!([{"runId":"r1","issue":"jira:MCR-9"}]));
        new["regains"] = json!([{"runId":"r2","issue":"jira:MCR-8"}]);
        for action in ["start", "engineer", "validate", "replaceLead", "replaceValidator"] {
            let known = question(action, remote(), &good).unwrap().unwrap();
            assert!(known.contains("approved already") && !known.contains("Approve"), "{known}");
            let all = question(action, remote(), &new).unwrap().unwrap();
            assert!(all.starts_with("Approve this repository\u{2019}s opt-in and charter, and ") && all.contains("lose the unit tool: r1 for jira:MCR-9\n"), "{all}");
            assert!(all.contains("get the unit tool back: r2 for jira:MCR-8\n") && all.contains("\nCharter ") && all.contains(digest.as_str()), "{all}");
            // The remote the approval holds for is read by the app, and the check's is the same (Codex on 31d47ca7)
            assert!(all.contains("\nRemote origin https://github.com/acme/app\n"), "{action}: {all}");
            assert!(question(action, remote(), &elsewhere).unwrap_err().contains("changed"), "{action}");
            asked.borrow_mut().clear();
            assert!(question(action, Ok(None), &new).is_err() && asked.borrow().is_empty(), "{action}");
        }
        // No start goes on from a commit nobody fetched
        asked.borrow_mut().clear();
        let unfetched = Ok(Some(UnitGround { remote: "https://github.com/acme/app".into(), base: None }));
        assert!(question("start", unfetched, &new).unwrap_err().contains("not fetched") && asked.borrow().is_empty());
        // A check asks nothing, and a missing remote stands in its answer instead
        assert_eq!(question("status", Err("No remote".into()), &good).unwrap(), None);
    }

    /// A Work unit's step on a real checkout and a remote with no network (`git::testing`): what the
    /// service was sent, what the person was asked, and the answer
    #[cfg(unix)]
    struct Step {
        sent: Vec<Value>,
        asked: Option<String>,
        answer: Result<Value, String>,
    }

    #[cfg(unix)]
    fn step(remote: &crate::git::testing::Remote, change: Value) -> Step {
        step_in(remote, change, Ok("fetches".into()))
    }

    #[cfg(unix)]
    fn step_in(remote: &crate::git::testing::Remote, change: Value, folder: Result<String, String>) -> Step {
        step_said(remote, change, folder, true)
    }

    /// `yes`: what the person says to the question
    #[cfg(unix)]
    fn step_said(remote: &crate::git::testing::Remote, change: Value, folder: Result<String, String>, yes: bool) -> Step {
        let digest = "a".repeat(64);
        let mut request = json!({"action":"status","fetch":true,"repository":remote.checkout,"base":"main","localBuild":"local","ciEnvironment":"test","revision":"shipped","digest":digest});
        // As after a revoke, for a test that says so
        let approved = change["revoked"] != true;
        request.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let sent = std::cell::RefCell::new(Vec::new());
        let asked = std::cell::RefCell::new(None);
        let service = |op: Value| {
            sent.borrow_mut().push(op["request"].clone());
            let origin = crate::git::origin(op["request"]["repository"].as_str().unwrap()).map(|origin| origin.to_string());
            Ok(json!({"runModels":"Model / effort: lead opus / high","digest":digest,"optedIn":approved,"approved":approved,"blockers":[],"roles":"The roles","covered":"f".repeat(64),"autoBrief":"Auto mode: no.","standing":"5".repeat(64),"loses":[],"regains":[],"start":{},"remote":origin.as_ref().ok(),
                "manifest":harness::unit_runtime::sample_manifest(&op["request"], &remote.tracked("main"), &origin.clone().unwrap_or_default())}))
        };
        request.as_object_mut().unwrap().remove("revoked");
        let answer = unit_request(request).and_then(|(checked, request, fetch)| {
            unit_step(&checked, request, fetch, || folder.clone().map(|name| remote.root().join(name)), service, |question| {
                *asked.borrow_mut() = Some(question.text);
                yes
            })
        });
        Step { sent: sent.into_inner(), asked: asked.into_inner(), answer }
    }

    /// MCR-794: the checkout's own branch is behind; the unit starts from what the remote has, and the
    /// commit in the request is the one the app fetched and showed, whatever the page says
    #[cfg(unix)]
    #[test]
    fn a_work_start_names_the_commit_the_remote_has() {
        let remote = crate::git::testing::Remote::new();
        let old = remote.tracked("main");
        remote.commits("main", "second");
        let new = remote.commits("main", "Fix \u{202e}the\u{1b}[31m \u{201d}build");
        let date = crate::git::testing::git(&remote.upstream, &["log", "-1", "--format=%cI"]);

        let check = step(&remote, json!({"baseCommit":old}));
        assert_eq!(check.asked, None);
        assert_eq!(check.sent.len(), 1);
        assert_eq!(check.sent[0].get("baseCommit"), None, "a check names no commit");
        assert_eq!(check.sent[0].get("fetch"), None, "the service knows no such field");
        let answer = check.answer.unwrap();
        assert_eq!(answer["base"], json!({"commit":new,"date":date,"subject":"Fix the \u{201d}build","behind":2,"own":"main"}));
        assert_eq!(answer["remote"], "https://github.com/acme/app");

        // Between the check and the start the remote moved again: the question and the request have that one
        let newer = remote.commits("main", "third");
        let start = step(&remote, json!({"action":"start","source":{"kind":"workItem","project":"sample","id":"w-3"},"readUnder":"run:1","baseCommit":old,"manifest":"0".repeat(64),"standing":"0".repeat(64)}));
        let asked = start.asked.unwrap();
        assert!(asked.contains(&newer) && asked.contains("\u{201c}third\u{201d}") && !asked.contains(&old), "{asked}");
        assert!(asked.contains("\nBase main \u{00b7}"), "{asked}");
        let actions: Vec<_> = start.sent.iter().map(|r| (r["action"].clone(), r.get("baseCommit").cloned())).collect();
        assert_eq!(actions, [(json!("status"), None), (json!("start"), Some(json!(newer)))]);
        assert_eq!(start.sent[1]["base"], "main");
        // Held to the manifest of the check made for this question, whatever digest the page names (MCR-796)
        let manifest = harness::unit_runtime::sample_manifest(&start.sent[1], &newer, "https://github.com/acme/app")["digest"].clone();
        assert_eq!((start.sent[0].get("manifest"), &start.sent[1]["manifest"]), (None, &manifest));
        // And to the approval that check found, whatever the page names (MCR-795)
        assert_eq!((start.sent[0].get("standing"), &start.sent[1]["standing"]), (None, &json!("5".repeat(64))));
        assert!(asked.contains(manifest.as_str().unwrap()) && asked.contains("CI: no workflow names"), "{asked}");
        assert_eq!(remote.tracked("main"), newer);
        assert!(start.answer.is_ok());
    }

    /// MCR-797: a page that names no sign-in for its item is refused before Git, memory and the person are asked
    #[cfg(unix)]
    #[test]
    fn a_start_from_an_item_with_no_sign_in_asks_nobody() {
        let remote = crate::git::testing::Remote::new();
        let (old, asked) = (remote.tracked("main"), remote.asked());
        remote.commits("main", "second");
        let start = step(&remote, json!({"action":"start","source":{"kind":"workItem","project":"sample","id":"w-3"}}));
        assert!(start.answer.unwrap_err().contains("Open the item again"));
        assert!(start.sent.is_empty() && start.asked.is_none());
        assert_eq!((remote.tracked("main"), remote.asked()), (old, asked));
    }

    /// MCR-795: the one question gives the opt-in, the approval and the start, so a no sends none of them
    #[cfg(unix)]
    #[test]
    fn a_cancelled_question_sends_nothing_but_its_check() {
        let remote = crate::git::testing::Remote::new();
        for change in [json!({"action":"start","source":{"kind":"jira","key":"MCR-1"}}), json!({"action":"engineer","runId":"c".repeat(32)})] {
            let no = step_said(&remote, change, Ok("fetches".into()), false);
            assert_eq!(no.answer.unwrap_err(), "Cancelled");
            assert!(no.asked.is_some());
            assert_eq!(no.sent.iter().map(|sent| sent["action"].clone()).collect::<Vec<_>>(), [json!("status")]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_base_that_cannot_be_fetched_blocks_the_check_and_the_start() {
        let remote = crate::git::testing::Remote::new();
        let git = |args: &[&str]| crate::git::testing::git(&remote.checkout, args);
        let old = remote.tracked("main");
        remote.commits("main", "second");
        let refused = |change: Value, why: &str| {
            let mut start = change.clone();
            start.as_object_mut().unwrap().extend(json!({"action":"start","source":{"kind":"workItem","project":"sample","id":"w-3"},"readUnder":"run:1"}).as_object().unwrap().clone());
            let start = step(&remote, start);
            let said = start.answer.unwrap_err();
            assert!(said.contains(why) && !said.contains("hunter2"), "{said}");
            assert!(start.sent.is_empty() && start.asked.is_none(), "{why}");
            let answer = step(&remote, change).answer.unwrap();
            assert!(answer["blockers"][0].as_str().unwrap().contains(why), "{answer}");
            assert!(answer.get("base").is_none() && !answer["blockers"].to_string().contains("hunter2"), "{answer}");
            assert_eq!(remote.tracked("main"), old);
        };
        refused(json!({"base":"gone"}), "Base branch gone: The remote has no branch of that name");
        let named = step(&remote, json!({"base":"gone"})).answer.unwrap();
        assert!(named["blockers"][0].as_str().unwrap().ends_with("The remote's own branch is main"), "{named}");
        let before = remote.asked();
        for wrong in ["origin/main", "refs/heads/main"] {
            refused(json!({"base":wrong}), "main, not origin/main");
        }
        assert_eq!(remote.asked(), before, "a base written wrong is never asked for");
        remote.serves("echo \"$@\" >&2; exit 128");
        git(&["remote", "set-url", "origin", "ssh://hunter2@github.com/acme/app"]);
        refused(json!({}), "cannot be reached");
        // The commit shown would not be of the project the lead pushes to
        git(&["remote", "set-url", "--push", "origin", "https://github.com/acme/other"]);
        refused(json!({}), "fetches from another project");
        git(&["remote", "set-url", "--add", "origin", "https://github.com/acme/third"]);
        refused(json!({}), "more than one fetch address");
        assert_eq!(remote.asked(), before + 2);
        // Not `remote remove`: that takes the tracking branches with it
        git(&["config", "--unset-all", "remote.origin.pushurl"]);
        git(&["config", "--replace-all", "remote.origin.url", "ssh://hunter2:x@github.com/acme/app"]);
        refused(json!({}), "is not written plainly as https://host/owner/name");
        assert_eq!(remote.asked(), before + 2);
    }

    /// `origin` is read, then the fetch waits, then the service reads it again (MCR-797)
    #[cfg(unix)]
    #[test]
    fn a_remote_changed_during_the_fetch_shows_no_commit_and_starts_nothing() {
        for action in ["status", "start"] {
            let remote = crate::git::testing::Remote::new();
            remote.commits("main", "second");
            let digest = "a".repeat(64);
            let (checked, request, fetch) = unit_request(json!({"action":action,"fetch":true,"repository":remote.checkout,"base":"main","localBuild":"local","ciEnvironment":"test",
                "revision":"shipped","digest":digest,"source":{"kind":"jira","key":"MCR-1"}})).unwrap();
            let sent = std::cell::RefCell::new(Vec::new());
            let answer = unit_step(&checked, request, fetch, || {
                crate::git::testing::git(&remote.checkout, &["remote", "set-url", "origin", "https://github.com/acme/other"]);
                Ok(remote.root().join("fetches"))
            }, |op| {
                sent.borrow_mut().push(op["request"]["action"].clone());
                let origin = crate::git::origin(op["request"]["repository"].as_str().unwrap()).unwrap().to_string();
                Ok(json!({"digest":digest,"approved":true,"blockers":[],"covered":"f".repeat(64),"autoBrief":"Auto mode: no.","standing":"5".repeat(64),"loses":[],"regains":[],"start":{},"remote":origin}))
            }, |question| panic!("{}", question.text));
            // A check asks the remote for its own branch too; the start asks for the commit only
            assert_eq!((sent.into_inner(), remote.asked()), (vec![json!("status")], if action == "status" { 2 } else { 1 }), "{action}");
            if action == "start" {
                assert!(answer.unwrap_err().contains("changed"));
                continue;
            }
            let answer = answer.unwrap();
            assert_eq!((answer.get("base"), &answer["remote"]), (None, &json!("https://github.com/acme/other")));
            assert!(answer["blockers"][0].as_str().unwrap().contains("changed during the check"), "{answer}");
        }
    }

    /// The approval a later member's launch gives after a revoke is for this remote too, read from the checkout itself, with
    /// no fetch (Codex on 31d47ca7)
    #[cfg(unix)]
    #[test]
    fn a_later_launch_after_a_revoke_names_the_remote_it_approves() {
        let remote = crate::git::testing::Remote::new();
        let run = |action: &str| {
            let mut change = json!({"action":action,"revoked":true,"runId":"c".repeat(32)});
            if action != "engineer" {
                (change["target"], change["head"]) = (json!("d".repeat(12)), json!("e".repeat(40)));
            }
            change
        };
        for action in ["engineer", "validate", "replaceLead", "replaceValidator"] {
            let step = step(&remote, run(action));
            let asked = step.asked.unwrap();
            assert!(asked.starts_with("Approve ") && asked.contains("\nRemote origin https://github.com/acme/app\n"), "{action}: {asked}");
            assert_eq!((step.sent.len(), &step.sent[1]["standing"]), (2, &json!("5".repeat(64))));
        }
        assert_eq!(remote.asked(), 0);
        // The service reads `origin` as it is after the app did: another project, and nothing is asked
        for action in ["engineer", "replaceLead"] {
            let mut request = json!({"repository":remote.checkout,"base":"main","localBuild":"local","ciEnvironment":"test","revision":"shipped","digest":"a".repeat(64)});
            request.as_object_mut().unwrap().extend(run(action).as_object().unwrap().clone());
            request.as_object_mut().unwrap().remove("revoked");
            let (checked, request, fetch) = unit_request(request).unwrap();
            let answer = unit_step(&checked, request, fetch, || panic!("no fetch"), |op| {
                assert_eq!(op["request"]["action"], "status");
                Ok(json!({"digest":"a".repeat(64),"approved":false,"blockers":[],"covered":"f".repeat(64),"autoBrief":"Auto mode: no.","standing":"5".repeat(64),"loses":[],"regains":[],"remote":"https://github.com/acme/other"}))
            }, |question| panic!("{}", question.text));
            assert!(answer.unwrap_err().contains("changed"), "{action}");
        }
    }

    /// Another fetch in the same checkout can come between the app's and the service's read: the manifest is then of
    /// another commit than the one beside it
    #[cfg(unix)]
    #[test]
    fn a_manifest_of_another_commit_than_the_fetched_one_asks_for_a_new_check() {
        let remote = crate::git::testing::Remote::new();
        let (checked, request, fetch) = unit_request(json!({"action":"status","fetch":true,"repository":remote.checkout,"base":"main","localBuild":"local","ciEnvironment":"test",
            "revision":"shipped","source":{"kind":"jira","key":"MCR-1"}})).unwrap();
        let fetched = remote.commits("main", "second");
        for (commit, same) in [(fetched, true), ("d".repeat(40), false)] {
            let runs = json!((0..40).map(|n| json!({"runId":format!("{n:032x}"),"issue":"jira:MCR-9"})).collect::<Vec<_>>());
            let check = |loses: Value| unit_step(&checked, request.clone(), fetch, || Ok(remote.root().join("fetches")), |op| {
                Ok(json!({"blockers":[],"approved":false,"loses":loses,"regains":[],"remote":"https://github.com/acme/app",
                    "manifest":harness::unit_runtime::sample_manifest(&op["request"], &commit, "https://github.com/acme/app")}))
            }, |question| panic!("{}", question.text)).unwrap();
            let answer = check(json!([]));
            assert_eq!(answer["base"]["commit"].is_string(), same, "{answer}");
            assert_eq!(answer["blockers"], if same { json!([]) } else { json!(["The base branch moved during the check. Check the project again"]) });
            // The check says already that the question could not name all these runs
            assert!(check(runs)["blockers"].to_string().contains("40 open runs"));
        }
    }

    /// Unit runs opening and its later reads ask what is known here; so does the start form's own check. The network is for a click and the start
    #[cfg(unix)]
    #[test]
    fn a_check_nobody_asked_for_fetches_nothing() {
        let remote = crate::git::testing::Remote::new();
        let old = remote.tracked("main");
        remote.commits("main", "second");
        for fetch in [Value::Null, json!(false), json!("true")] {
            let answer = step(&remote, json!({"fetch":fetch})).answer.unwrap();
            assert_eq!(answer["remote"], "https://github.com/acme/app");
            assert_eq!((answer.get("base"), &answer["blockers"]), (None, &json!([])));
        }
        // What needs no network is still said
        let answer = step(&remote, json!({"fetch":false,"base":"origin/main"})).answer.unwrap();
        assert!(answer["blockers"][0].as_str().unwrap().contains("main, not origin/main"), "{answer}");
        assert_eq!((remote.asked(), remote.tracked("main")), (0, old));
        // The start asks for itself, whatever the page sends
        assert!(step(&remote, json!({"action":"start","source":{"kind":"workItem","project":"sample","id":"w-3"},"readUnder":"run:1","fetch":false})).answer.is_ok());
        assert_eq!(remote.asked(), 1);
    }

    /// The checkout heard of the remote's own branch when it was cloned
    #[cfg(unix)]
    #[test]
    fn a_check_names_the_branch_the_remote_calls_its_own_now() {
        let remote = crate::git::testing::Remote::new();
        remote.commits("next", "second");
        let answer = step(&remote, json!({})).answer.unwrap();
        assert_eq!(answer["base"]["own"], "next");
        assert_eq!(answer["blockers"], json!([]));
        assert_eq!(remote.tracked("next"), "", "only the base is fetched");
    }

    /// Only a Work unit's check and start fetch
    #[cfg(unix)]
    #[test]
    fn other_steps_and_local_units_fetch_nothing() {
        let remote = crate::git::testing::Remote::new();
        remote.commits("main", "second");
        let old = remote.tracked("main");
        for action in ["revoke", "recover"] {
            assert!(step(&remote, json!({"action":action})).answer.is_ok(), "{action}");
        }
        for action in ["status", "start"] {
            let local = step(&remote, json!({"action":action,"local":true,"baseCommit":old}));
            assert_eq!(local.sent[0].get("baseCommit"), None);
            assert!(local.answer.unwrap().get("base").is_none(), "{action}");
        }
        // Nor do they need the folder of a fetch: only what fetches is refused without it
        let lost = || Err("the cache folder is unknown".to_owned());
        for change in [json!({"action":"revoke"}), json!({"action":"recover"}), json!({"fetch":false}), json!({"action":"start","local":true})] {
            assert!(step_in(&remote, change.clone(), lost()).answer.is_ok(), "{change}");
        }
        let check = step_in(&remote, json!({}), lost()).answer.unwrap();
        assert!(check["blockers"][0].as_str().unwrap().contains("the cache folder is unknown"), "{check}");
        let start = step_in(&remote, json!({"action":"start","source":{"kind":"workItem","project":"sample","id":"w-3"},"readUnder":"run:1"}), lost());
        assert!(start.answer.is_err() && start.sent.is_empty() && start.asked.is_none());
        assert_eq!(remote.asked(), 0);
        assert_eq!(remote.tracked("main"), old);
    }

    /// The page of an SSH address does not say its port and its user, so the answer and the question do
    #[cfg(unix)]
    #[test]
    fn an_ssh_port_or_user_that_is_not_the_usual_one_is_shown() {
        let remote = crate::git::testing::Remote::new();
        let git = |args: &[&str]| crate::git::testing::git(&remote.checkout, args);
        git(&["remote", "set-url", "origin", "ssh://me@github.com:2222/acme/app"]);
        // Git gives a port only to a program it knows to take one
        let global = remote.root().join("global");
        let own = std::fs::read_to_string(&global).unwrap();
        std::fs::write(&global, own.replace("variant = simple", "variant = ssh")).unwrap();
        let start = step(&remote, json!({"action":"start","source":{"kind":"workItem","project":"sample","id":"w-3"},"readUnder":"run:1"}));
        assert!(start.asked.unwrap().contains("Remote origin https://github.com/acme/app (SSH user me, port 2222)\n"));
        git(&["remote", "set-url", "--push", "origin", "git@github.com:acme/app"]);
        let check = step(&remote, json!({})).answer.unwrap();
        assert_eq!(check["remote"], "https://github.com/acme/app (SSH user me, port 2222 for the fetch)");
        git(&["remote", "set-url", "--push", "origin", "ssh://git@github.com:2200/acme/app"]);
        let check = step(&remote, json!({})).answer.unwrap();
        assert_eq!(check["remote"], "https://github.com/acme/app (SSH port 2200 for the push; SSH user me, port 2222 for the fetch)");
        git(&["remote", "set-url", "origin", "git@github.com:acme/app"]);
        let start = step(&remote, json!({"action":"start","source":{"kind":"workItem","project":"sample","id":"w-3"},"readUnder":"run:1"}));
        assert!(start.asked.unwrap().contains("Remote origin https://github.com/acme/app (SSH port 2200 for the push)\n"));
        // The usual port of https is no other project
        git(&["remote", "set-url", "origin", "https://github.com:443/acme/app"]);
        git(&["remote", "set-url", "--push", "origin", "https://github.com/acme/app"]);
        assert_eq!(step(&remote, json!({"fetch":false})).answer.unwrap()["remote"], "https://github.com/acme/app");
    }

    #[test]
    fn a_work_units_default_base_is_the_remotes_own() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = dunce::canonicalize(tmp.path()).unwrap().join("repo");
        crate::worktrees::tests::init(&repo);
        let default = || unit_default(&crate::changes::SharedGit::started(), repo.to_str().unwrap());
        assert_eq!(default().unwrap(), None);
        crate::worktrees::tests::git(&repo, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/release/2"]);
        assert_eq!(default().unwrap().as_deref(), Some("release/2"));
        let gone = tmp.path().join("gone");
        assert!(unit_default(&crate::changes::SharedGit::started(), gone.to_str().unwrap()).unwrap_err().starts_with("Git did not answer for "));
    }

    /// MCR-670: a Work project's repository is one the person opened. A typed or suggested path grants
    /// nothing, a subfolder's grant does not reach its parent, and only the canonical path is taken.
    /// MCR-676: a Local unit's is a folder a session may start in, by its canonical name.
    #[test]
    fn a_units_repository_needs_the_folders_own_grant() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        // Joined part by part: on Windows "repo/inside" is not the folder's canonical name
        let (repo, inside, other) = (dir.join("repo"), dir.join("repo").join("inside"), dir.join("other"));
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let access = crate::AccessState { access: Default::default(), file: None };
        let asked = |folder: &std::path::Path| unit_repository(&access, folder.to_str().unwrap(), None);
        // Local: the rule of New agent decides, for the folder as it is named and no other
        let worked = |folder: &std::path::Path| folder == other;
        let local = |folder: &std::path::Path| unit_repository(&access, folder.to_str().unwrap(), Some(&worked));
        assert!(local(&other).is_ok());
        assert_eq!(local(&repo).unwrap_err(), UNIT_FOLDER);
        assert_eq!(local(&other.join("..").join("other")).unwrap_err(), UNIT_FOLDER);
        assert!(local(&dir.join("gone")).is_err());
        const PICK: &str = "Choose the repository with the folder picker";
        assert_eq!(asked(&repo).unwrap_err(), PICK);
        access.grant([&inside]);
        assert!(asked(&inside).is_ok());
        assert_eq!(asked(&repo).unwrap_err(), PICK);
        assert_eq!(asked(&other).unwrap_err(), PICK);
        access.grant([&repo]);
        assert!(asked(&repo).is_ok());
        // Not as named: the same folder through `..`, or one that is gone
        assert_eq!(asked(&inside.join("..")).unwrap_err(), PICK);
        assert!(asked(&dir.join("gone")).is_err());
    }

    /// MCR-822: from inside an opened folder too, a link or `..` leads to no look at another one, and fills in no form
    #[cfg(unix)]
    #[test]
    fn a_draft_leads_through_no_link_and_no_parent_to_another_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        let (opened, other) = (dir.join("opened"), dir.join("other"));
        std::fs::create_dir_all(opened.join("repo")).unwrap();
        std::fs::create_dir_all(other.join("repo")).unwrap();
        for (target, name) in [(&other, "out"), (&opened, "back")] {
            std::os::unix::fs::symlink(target, opened.join(name)).unwrap();
        }
        let access = crate::AccessState { access: Default::default(), file: None };
        access.grant([&opened]);
        let shown = |checkout: &std::path::Path| unit_draft_shown(json!({"checkout":checkout}), &access);
        assert_eq!(shown(&opened.join("repo")), json!({"checkout":opened.join("repo")}));
        assert!(stays_in_opened(&access, &opened) && stays_in_opened(&access, &opened.join("repo")) && !stays_in_opened(&access, &other));
        for named in ["../other", "../opened/repo", "out", "out/repo", "back", "back/repo"] {
            assert!(!stays_in_opened(&access, &opened.join(named)), "{named}");
        }
        for named in ["../other", "../opened/repo", "out", "out/repo", "back", "back/repo", "gone"] {
            assert_eq!(shown(&opened.join(named)), json!({"checkout":null,"checkoutNamed":opened.join(named)}), "{named}");
        }
    }

    /// MCR-822: a session can name any folder in a draft, which opens none
    #[test]
    fn a_draft_fills_in_a_checkout_only_where_the_person_opened_it() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        let (repo, inside) = (dir.join("repo"), dir.join("repo").join("inside"));
        std::fs::create_dir_all(&inside).unwrap();
        let access = crate::AccessState { access: Default::default(), file: None };
        access.grant([&inside]);
        let shown = |checkout: Value| unit_draft_shown(json!({"id":"d","checkout":checkout}), &access);
        assert_eq!(shown(json!(repo)), json!({"id":"d","checkout":null,"checkoutNamed":repo}));
        assert_eq!(shown(json!(inside.join(".."))), json!({"id":"d","checkout":null,"checkoutNamed":inside.join("..")}));
        assert_eq!(shown(Value::Null), json!({"id":"d","checkout":null}));
        access.grant([&repo]);
        assert_eq!(shown(json!(repo)), json!({"id":"d","checkout":repo}));
        // Reading a draft gave none of these folders to anybody
        assert!(!access.may_list(&dir));
        // Opened once and gone since: the person chooses again
        std::fs::remove_dir_all(&repo).unwrap();
        assert_eq!(shown(json!(repo))["checkoutNamed"], json!(repo));
    }

    /// MCR-676: a first one-click run takes the branch the checkout is on, read by the app and
    /// never named by the page; a name the service takes for no base, or none, gives none
    #[test]
    fn a_units_first_base_is_the_branch_the_checkout_is_on() {
        struct Says(Result<Option<(&'static str, bool)>, String>);
        impl crate::changes::Git for Says {
            fn run(&self, _: &std::path::Path, args: &[String], _: usize) -> Result<Option<crate::changes::Out>, String> {
                assert_eq!(args, ["symbolic-ref", "--quiet", "--short", "HEAD"]);
                self.0.clone().map(|said| said.map(|(text, truncated)| crate::changes::Out { stdout: text.as_bytes().to_vec(), truncated }))
            }
        }
        let branch = |said| unit_branch(&Says(said), "/repo");
        assert_eq!(branch(Ok(Some(("release/1.2_x-y\n", false)))).unwrap().as_deref(), Some("release/1.2_x-y"));
        // A detached head or a folder outside Git has none; Git that did not answer said neither
        assert_eq!(branch(Ok(None)), Ok(None));
        assert_eq!(branch(Err("timed out".into())), Err("timed out".into()));
        for odd in ["", "\n", "two words\n", "-f\nmain\n", "main;rm\n", "caf\u{e9}\n"] {
            assert_eq!(branch(Ok(Some((odd, false)))), Ok(None), "{odd:?}");
        }
        assert_eq!(branch(Ok(Some(("main", true)))), Ok(None));
        // As Git says it of a real checkout
        let tmp = tempfile::tempdir().unwrap();
        let repo = dunce::canonicalize(tmp.path()).unwrap().join("repo");
        crate::worktrees::tests::init(&repo);
        let real = || unit_branch(&crate::changes::SharedGit::started(), repo.to_str().unwrap());
        assert_eq!(real().unwrap().as_deref(), Some("main"));
        crate::worktrees::tests::git(&repo, &["checkout", "-q", "-b", "develop"]);
        assert_eq!(real().unwrap().as_deref(), Some("develop"));
        crate::worktrees::tests::git(&repo, &["checkout", "-q", "--detach"]);
        assert_eq!(real(), Ok(None));
    }

    /// MCR-246: the Connect dialog names exactly the address the service is
    /// then given, checked as the service checks it; a service of an earlier
    /// build, which has an address built in, is not asked to connect
    #[test]
    fn a_connect_names_the_address_the_service_is_given() {
        let on = json!({"on": true, "address": "https://kept.example.com/mcp"});
        assert_eq!(memory_address(&on, None).unwrap(), "https://kept.example.com/mcp");
        assert_eq!(memory_address(&on, Some(" https://new.example.com/mcp ".into())).unwrap(), "https://new.example.com/mcp");
        assert!(memory_address(&on, Some("http://new.example.com/mcp".into())).unwrap_err().starts_with("Enter an https address"));
        assert!(memory_address(&json!({"on": true, "address": null}), None).is_err());
        assert!(memory_address(&json!({"on": false, "address": "https://kept.example.com/mcp"}), None).unwrap_err().contains("turned off"));
        let earlier = json!({"state": "disconnected", "endpoint": "https://memory.example.com/mcp"});
        assert_eq!(memory_address(&earlier, Some("https://new.example.com/mcp".into())).unwrap_err(), EARLIER_MEMORY);
    }

    /// MCR-406 review r1, P1: a service of this build offers every agent and
    /// the role's Supervisor; an older one that outlived the update offers
    /// what it launches: its own switches and its own Supervisor
    #[test]
    fn the_page_offers_what_the_running_service_launches() {
        let picker = vec![json!({"id": "implementer@implementer", "adapter": "claude"}), json!({"id": "implementer@implementer-codex", "adapter": "codex"})];
        let now = launch_choices(&json!({"codexHooks": false}), Some("claude".into()), picker.clone());
        assert!(!now.legacy);
        assert_eq!(now.supervisor_agent, "claude");
        assert_eq!(now.profiles.as_array().unwrap().len(), crate::agents::profiles().len());
        assert_eq!(now.agent_profiles.len(), 2);
        // An older service: Pi its Supervisor, Codex off, Antigravity on in auto
        let line = |id: &str| json!({"id": id, "command": crate::agents::Facts::profile(crate::agents::adapter(id)).command});
        let old = json!({"codexHooks": false, "profiles": [line("claude"), line("pi"), line("shell"), {"id": "antigravity", "command": "agy --mode auto"}], "supervisorProfile": "pi"});
        let then = launch_choices(&old, Some("claude".into()), picker.clone());
        assert!(then.legacy);
        assert!(then.supervisor_agent.is_null(), "no new Supervisor on an agent this build gives no seat (review r5)");
        // Antigravity in auto is not offered: this build starts it in accept-edits
        assert_eq!(then.profiles.as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect::<Vec<_>>(), ["claude", "pi", "shell"]);
        assert!(then.agent_profiles.is_empty(), "no role: that service reads it from its own files when it starts it (review r5)");
        let claude_seat = json!({"profiles": [line("claude"), line("pi")], "supervisorProfile": "claude"});
        // Not even on Claude: that service would start it bare, outside the role's limits (review r8)
        assert!(launch_choices(&claude_seat, Some("claude".into()), picker.clone()).supervisor_agent.is_null());
        let agy = json!({"profiles": [line("claude"), {"id": "antigravity", "command": "agy --mode auto"}], "supervisorProfile": "antigravity"});
        assert!(launch_choices(&agy, None, Vec::new()).supervisor_agent.is_null(), "no Supervisor on a line this build would not start");
        // ... and with no Supervisor chosen there, none is offered
        let none = launch_choices(&json!({"profiles": [], "supervisorProfile": null}), Some("claude".into()), picker);
        assert!(none.legacy && none.supervisor_agent.is_null() && none.agent_profiles.is_empty());
    }

    /// MCR-271: the runner restart's answer gives the page each resumed
    /// session's old and new id; anything else in `moved` is left out
    #[test]
    fn the_runner_restart_answer_gives_the_page_the_moved_ids() {
        let moved = moved_ids(&json!({"a": "a2", "b": "", "": "c2", "d": 4, "e": null}));
        assert_eq!(moved, BTreeMap::from([("a".to_string(), "a2".to_string())]));
        assert!(moved_ids(&Value::Null).is_empty());
    }

    #[test]
    fn the_background_question_names_where_the_units_are_stopped() {
        let text = background_question();
        assert!(text.ends_with("You can stop and remove them at any time in Settings \u{2192} Harnesses \u{2192} Background processes."), "{text}");
        assert!(text.starts_with("Two helper processes keep your agent sessions running when the window is closed."), "{text}");
        assert!(!text.contains("Live view"));
        // Nothing about updates until S3 restarts a changed service by itself
        assert!(!text.contains("update"), "{text}");
        // The owner's words of 17765: no claim about who may connect (a memory sign-in opens a loopback port)
        assert!(text.contains("They never listen on the network, and stop ten minutes after the last session ends unless linked plugin sources are active."), "{text}");
        assert!(!text.contains("your own user"), "{text}");
    }

    #[test]
    fn live_sections_start_only_in_a_verified_main_checkout() {
        let tmp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(tmp.path()).unwrap();
        let repo = root.join("repo");
        let other = root.join("other");
        crate::worktrees::tests::init(&repo);
        crate::worktrees::tests::init(&other);
        let tree = root.join("side");
        crate::worktrees::tests::git(&repo, &["worktree", "add", "-q", "--no-checkout", "--detach", tree.to_str().unwrap()]);
        let listed = |cwd: &std::path::Path, hint: &std::path::Path| json!({"sessions": [{"cwd": cwd, "harness": {"liveTree": {"repo": hint}}}]});
        section_start(&repo, &listed(&tree, &repo)).unwrap();
        assert!(section_start(&other, &listed(&tree, &other)).is_err());
        assert!(section_start(&repo, &json!({})).unwrap_err().contains("folder picker"));
        let fake = root.join("fake");
        std::fs::create_dir(&fake).unwrap();
        std::fs::copy(tree.join(".git"), fake.join(".git")).unwrap();
        assert!(section_start(&repo, &listed(&fake, &repo)).is_err());
    }

    #[test]
    fn the_changes_folder_is_the_runners_record_of_the_session() {
        let one = if cfg!(windows) { r"C:\work\one" } else { "/work/one" };
        let list = json!({"sessions": [{"id": "a1", "cwd": one}, {"id": "b2", "cwd": "relative"}, {"id": "c3"}]});
        assert_eq!(session_folder(&list, "a1").unwrap(), PathBuf::from(one));
        assert!(session_folder(&list, "zz").unwrap_err().contains("No such session"));
        assert!(session_folder(&list, "b2").is_err() && session_folder(&list, "c3").is_err());
    }

    #[test]
    fn live_sections_pass_earlier_changes_even_when_the_hosted_list_is_unchanged() {
        let first = list_since(json!({"sessions": []}), None).unwrap();
        let reply = list_since(json!({"sessions": [], "earlierRevision": 3}), first["stamp"].as_str()).unwrap();
        assert!(reply["sessions"].is_null());
        assert_eq!(reply["earlierRevision"], 3);
    }

    #[test]
    fn a_list_answer_names_the_banner_hold_also_when_its_rows_are_unchanged() {
        let list = || json!({"sessions": [{"id": "r2", "exit": null}]});
        let first = list_since(list(), None).unwrap();
        let stamp = first["stamp"].as_str().unwrap().to_owned();
        let banner = crate::banner::Snapshot { at: 7, held: true, session: Some("r2".into()) };
        let answer = with_banner(list_since(list(), Some(&stamp)).unwrap(), 7, &banner);
        assert!(answer["sessions"].is_null(), "the rows are the same");
        assert_eq!(answer["banner"], json!({"at": 7, "held": true, "session": "r2", "rowsAfter": 7}));
    }

    /// The order the page's decision rests on (17349 #3, review 17665 P3.2):
    /// the hold is read before the rows and again after them
    #[test]
    fn a_click_while_the_rows_are_read_is_named_as_newer_than_them() {
        let hold = std::cell::RefCell::new(crate::banner::Hold::new());
        hold.borrow_mut().arm();
        hold.borrow_mut().click(Some("r1".into()), 10);
        let now = || hold.borrow().snapshot();
        let rows = || Ok(json!({"sessions": [{"id": "r1", "exit": null}]}));
        // No click during the read: the rows are as new as the click the answer names
        let quiet = stamped_list(rows, None, now).unwrap();
        assert_eq!((quiet["banner"]["at"].as_u64(), quiet["banner"]["rowsAfter"].as_u64()), (Some(10), Some(10)));
        // A click lands while the rows are read: the answer names it, and says the rows are older
        let read = || {
            hold.borrow_mut().click(Some("r3".into()), 20);
            rows()
        };
        let answer = stamped_list(read, None, now).unwrap();
        assert_eq!((answer["banner"]["at"].as_u64(), answer["banner"]["session"].as_str(), answer["banner"]["rowsAfter"].as_u64()), (Some(20), Some("r3"), Some(10)));
    }

    /// Where a command file may acknowledge or write to a terminal view
    /// (MCR-180). The first line is the compiler's: the views' streams are
    /// private to `mod views`, whose only write is `type_into`. This is the
    /// second, read by structure, not by spelling. The source is cut into
    /// items (a `fn`, `struct`, `impl` and the like, to the next one), with
    /// line comments and the test module left out and whitespace ignored.
    /// - The only item that names the `ack` op is `fn acknowledge`, which asks
    ///   the gate first.
    /// - The only items that reach the views (the identifier `views` or
    ///   `Views` outside a string literal, or the map's type) are the state
    ///   that holds them, the commands that attach, detach and type, and the
    ///   module's own: and only `fn type_into` writes, after asking the gate.
    ///   The identifier, not only the field: `let HarnessState { views, .. }`
    ///   reaches them too (17684 P3.2).
    /// - No item sends a runner `write` or `input` op: the view is the only way
    ///   the app types into a session.
    ///
    /// Out of its reach, and left to review: text built to hide from it, such
    /// as an op name made with `concat!("ac", "k")` or a stream reached
    /// through a macro of one's own. That is deliberate obfuscation; the
    /// check is for the plain Rust a change would bring.
    fn exits_outside_the_gate(source: &str) -> Vec<String> {
        // Every carriage return goes: a checkout may end lines with CR LF, and
        // a source that already did so, converted again, with CR CR LF. A CR
        // inside a literal is written `\r`, so no code is lost
        let source = source.replace('\r', "");
        let source = source.split("\n#[cfg(test)]\nmod tests").next().unwrap_or_default();
        let item_name = |line: &str| -> Option<String> {
            let mut rest = line.trim_start();
            for prefix in ["pub(crate) ", "pub ", "async ", "unsafe ", "extern \"C\" "] {
                rest = rest.strip_prefix(prefix).unwrap_or(rest);
            }
            ["fn ", "struct ", "enum ", "impl", "mod ", "static ", "const ", "trait ", "type "].iter().find(|kind| rest.starts_with(**kind)).map(|_| {
                rest.split(['(', '<', '{', ':', ';']).next().unwrap_or(rest).trim().to_owned()
            })
        };
        let mut items: Vec<(String, String)> = vec![(String::new(), String::new())];
        for line in source.lines() {
            // A line comment: at the start, or after whitespace (an address's `https://` is no comment)
            let code = match line.find(" //").or(line.trim_start().starts_with("//").then_some(0)) {
                Some(at) => &line[..at],
                None => line,
            };
            if let Some(name) = item_name(code) {
                items.push((name, String::new()));
            }
            let body = &mut items.last_mut().unwrap().1;
            body.push_str(code);
            body.push('\n');
        }
        // The code without what string and char literals hold: a dialog may say "views"
        let code_only = |body: &str| -> String {
            let chars: Vec<char> = body.chars().collect();
            let (mut out, mut i) = (String::new(), 0);
            while i < chars.len() {
                match chars[i] {
                    '"' => {
                        i += 1;
                        while i < chars.len() && chars[i] != '"' {
                            i += if chars[i] == '\\' { 2 } else { 1 };
                        }
                        out.push_str("\"\"");
                    }
                    // A char literal ('"', '\\'), not a lifetime
                    '\'' if chars.get(i + 2) == Some(&'\'') || chars.get(i + 1) == Some(&'\\') => {
                        i += 1;
                        while i < chars.len() && chars[i] != '\'' {
                            i += if chars[i] == '\\' { 2 } else { 1 };
                        }
                        out.push_str("' '");
                    }
                    c => out.push(c),
                }
                i += 1;
            }
            out
        };
        let names_views = |code: &str| {
            let ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            ["views", "Views"].iter().any(|word| code.match_indices(word).any(|(at, _)| !ident(code[..at].chars().next_back()) && !ident(code[at + word.len()..].chars().next())))
        };
        let writes = ["write_all(", ".write(", "write!(", "writeln!(", ".flush(", "write_vectored("];
        let mut found = Vec::new();
        for (name, body) in &items {
            let compact: String = body.chars().filter(|c| !c.is_whitespace()).collect();
            let first = |needles: &[&str]| needles.iter().filter_map(|n| compact.find(n)).min();
            if compact.contains("\"ack\"") {
                let gate = compact.find("crate::banner::gate(crate::banner::Exit::Ack)?");
                if name != "fn acknowledge" || gate.is_none() || gate > compact.find("\"ack\"") {
                    found.push(format!("{name} names the ack op"));
                }
            }
            if compact.contains("\"op\":\"write\"") || compact.contains("\"op\":\"input\"") {
                found.push(format!("{name} asks the runner to type"));
            }
            // The views are reached by their name or by the map's type
            if names_views(&code_only(body)) || compact.contains("(Stream,String)") {
                let allowed = [
                    "struct HarnessState",
                    "fn terminal_attach",
                    "fn terminal_detach",
                    "fn terminal_input",
                    "mod views",
                    "struct Views",
                    "impl Views",
                    "fn add_view",
                    "fn type_into",
                    "fn close_view",
                ];
                if !allowed.contains(&name.as_str()) {
                    found.push(format!("{name} reaches the views"));
                } else if let Some(write) = first(&writes) {
                    let gate = compact.find("crate::banner::gate(crate::banner::Exit::Write(data))?");
                    if name != "fn type_into" || gate.is_none_or(|gate| gate > write) {
                        found.push(format!("{name} writes to a view"));
                    }
                }
            }
        }
        found
    }

    /// The two exits the page sends without the operator doing anything ask
    /// the banner hold before anything leaves (MCR-180), and nothing else in
    /// the app's command files acknowledges or writes to a view.
    #[test]
    fn every_exit_asks_the_gate() {
        let files = [
            ("harness_commands.rs", include_str!("harness_commands.rs")),
            ("main.rs", include_str!("main.rs")),
            ("session_commands.rs", include_str!("session_commands.rs")),
            ("session_analysis_commands.rs", include_str!("session_analysis_commands.rs")),
            ("banner.rs", include_str!("banner.rs")),
        ];
        // The source as this checkout has it (CR LF on a Windows runner), with LF, with CR LF, and
        // converted twice (CR CR LF): each reads the same. The forms are made from the LF text,
        // because the compiled text may already end its lines with CR LF
        let forms = |lf: &str| [lf.to_owned(), lf.replace('\n', "\r\n"), lf.replace('\n', "\r\r\n")];
        for (file, source) in files {
            assert_eq!(exits_outside_the_gate(source), Vec::<String>::new(), "{file} as checked out");
            for (form, text) in ["LF", "CR LF", "CR CR LF"].iter().zip(forms(&source.replace('\r', ""))) {
                assert_eq!(exits_outside_the_gate(&text), Vec::<String>::new(), "{file} with {form}");
            }
        }
        // Each way out found in reviews 17665 and 17684, and the gate taken out of either exit, is
        // found, in every form of line ending
        let source = include_str!("harness_commands.rs").replace('\r', "");
        let found = |text: String| -> Vec<String> {
            let all = forms(&text).map(|form| exits_outside_the_gate(&form));
            assert!(all.iter().all(|f| *f == all[0]), "the same in every line ending: {all:?}");
            all[0].clone()
        };
        let with = |item: &str| source.replacen("\n#[cfg(test)]\nmod tests", &format!("\n{item}\n#[cfg(test)]\nmod tests"), 1);
        let sneaky_ack = "pub async fn sneaky(id: String) -> Result<(), String> {\n    service(json!({\"op\":\"ack\",   \"id\": id})).map(drop)\n}";
        let focus_report = "fn report_focus(state: &HarnessState, view: u64) {\n    if let Ok(mut views) = state.views.lock() {\n        if let Some((stream, _)) = views.get_mut(&view) {\n            let _ = stream.write_all(b\"\\x1b[I\");\n        }\n    }\n}";
        let destructured = "fn report_focus(state: &HarnessState, view: u64) {\n    let HarnessState { views, .. } = state;\n    let _ = views;\n}";
        let runner_write = "fn type_by_runner(id: &str) {\n    let _ = call(json!({ \"op\" : \"write\", \"id\": id, \"data\": \"\\x1b[I\" }));\n}";
        assert_eq!(found(with(sneaky_ack)), ["fn sneaky names the ack op"]);
        assert_eq!(found(with(focus_report)), ["fn report_focus reaches the views"]);
        assert_eq!(found(with(destructured)), ["fn report_focus reaches the views"]);
        assert_eq!(found(with(runner_write)), ["fn type_by_runner asks the runner to type"]);
        // A string that says "views" is no way to them
        assert_eq!(found(with("fn told() -> &'static str {\n    \"memory views\"\n}")), Vec::<String>::new());
        // A second write inside the module, and one in a method added there
        let close = "                    let _ = stream.shutdown(std::net::Shutdown::Both);\n";
        let writes_at_close = source.replacen(close, &format!("{close}                    let _ = stream.write_all(b\"\\x1b[O\");\n"), 1);
        assert_eq!(found(writes_at_close), ["fn close_view writes to a view"]);
        let added = "        /// A view's stream to the runner";
        let method = source.replacen(added, &format!("        pub fn report_focus(&self, view: u64) {{\n            if let Some((stream, _)) = self.views.lock().unwrap().get_mut(&view) {{\n                let _ = stream.write_all(b\"\\x1b[I\");\n            }}\n        }}\n\n{added}"), 1);
        assert_eq!(found(method), ["fn report_focus reaches the views"]);
        let ungated_ack = source.replacen("    crate::banner::gate(crate::banner::Exit::Ack)?;\n", "", 1);
        assert_eq!(found(ungated_ack), ["fn acknowledge names the ack op"]);
        let gate = "            crate::banner::gate(crate::banner::Exit::Write(data))?;\n";
        let ungated_write = source.replacen(gate, "", 1);
        assert_eq!(found(ungated_write), ["fn type_into writes to a view"]);
        let late_gate = source
            .replacen(gate, "", 1)
            .replacen("                return Err(format!(\"The terminal is detached: {e}\"));\n            }\n", &format!("                return Err(format!(\"The terminal is detached: {{e}}\"));\n            }}\n{gate}"), 1);
        assert_eq!(late_gate.matches(gate).count(), 1, "the gate is moved, not taken out");
        assert_eq!(found(late_gate), ["fn type_into writes to a view"]);
    }

    #[test]
    fn live_list_sends_visible_changes_and_ignores_terminal_output() {
        let list = |last, state| json!({"sessions": [{"id": "a", "lastOutput": last, "harness": {"state": state}}]});
        let initial = list_since(list(1, "working"), None).unwrap();
        let stamp = initial["stamp"].as_str();
        assert_eq!(initial["sessions"], json!([{"id": "a", "harness": {"state": "working"}}]));
        assert!(list_since(list(2, "working"), stamp).unwrap()["sessions"].is_null());
        // Nor does what the runner counts of output and typing (MCR-170)
        let mut typed = list(2, "working");
        for field in ["outputBytes", "inputMark", "inputPending", "viewInputs", "viewQuiet"] {
            typed["sessions"][0][field] = json!(7);
        }
        assert!(list_since(typed, stamp).unwrap()["sessions"].is_null());
        assert_eq!(list_since(list(3, "idle"), stamp).unwrap()["sessions"][0]["harness"]["state"], "idle");
        assert_eq!(list_since(json!({"sessions": []}), stamp).unwrap()["sessions"], json!([]));
    }

    #[test]
    fn a_frame_is_never_short_enough_to_go_as_source_text_and_says_its_length() {
        for data in [&b""[..], b"x", &[7u8; 1019], &[7u8; 1020], &[7u8; 5000]] {
            let f = frame(data);
            assert!(f.len() >= FRAME_MIN, "{} bytes", data.len());
            assert_eq!(u32::from_le_bytes(f[..4].try_into().unwrap()) as usize, data.len());
            assert_eq!(&f[4..4 + data.len()], data);
            assert!(f[4 + data.len()..].iter().all(|b| *b == 0));
        }
        assert_eq!(frame(&[7u8; 5000]).len(), 5004);
    }

    /// Both mixed cases of MCR-155: this app against a runner before it (no
    /// `replay`, or neither field), and the parsing ignores what it does not
    /// know, as the reply parsing of 0.2.3 does (`reply["from"]` on a `Value`),
    /// so an older app keeps working against a runner that adds a field.
    #[test]
    fn the_attach_reply_is_read_for_from_and_replay_and_nothing_else() {
        assert_eq!(attach_reply(&json!({"ok": true, "from": 10, "replay": 0})), (Some(10), Some(0)));
        assert_eq!(attach_reply(&json!({"ok": true, "from": 0, "replay": 4096, "later": {"x": 1}})), (Some(0), Some(4096)));
        // A runner before MCR-155, and one before MCR-139
        assert_eq!(attach_reply(&json!({"ok": true, "from": 10})), (Some(10), None));
        assert_eq!(attach_reply(&json!({"ok": true})), (None, None));
        // The 0.2.3 app read `from` exactly so, and only after `open_stream_reply` parsed the line as any JSON object
        let newer: Value = serde_json::from_str(r#"{"ok":true,"from":7,"replay":3}"#).unwrap();
        assert_eq!((newer["error"].as_str(), newer["from"].as_u64()), (None, Some(7)));
    }

    #[test]
    fn a_full_list_answer_says_its_bytes_and_an_unchanged_one_none() {
        let list = || json!({"sessions": [{"id": "r2", "lastOutput": 5}]});
        let (first, full) = list_since_sized(list(), None).unwrap();
        assert_eq!(full, Some(serde_json::to_vec(&json!([{"id": "r2"}])).unwrap().len()));
        let (again, none) = list_since_sized(list(), first["stamp"].as_str()).unwrap();
        assert!(again["sessions"].is_null() && none.is_none());
    }

    #[test]
    fn a_start_frame_says_where_the_bytes_start_or_that_it_is_not_known() {
        let f = start_frame(Some(4_294_967_301), Some(5_000));
        assert_eq!(f.len(), FRAME_MIN);
        assert_eq!(u32::from_le_bytes(f[..4].try_into().unwrap()), START);
        assert_eq!(u64::from_le_bytes(f[4..12].try_into().unwrap()), 4_294_967_301);
        assert_eq!(u64::from_le_bytes(f[12..20].try_into().unwrap()), 5_000);
        let unknown = start_frame(None, None);
        assert_eq!(u64::from_le_bytes(unknown[4..12].try_into().unwrap()), u64::MAX);
        assert_eq!(u64::from_le_bytes(unknown[12..20].try_into().unwrap()), u64::MAX);
        // No data frame can say START: a frame never holds 4 GiB
        assert!(GATHER_BYTES < START as usize);
    }

    #[test]
    fn output_is_gathered_in_order_and_handed_on_when_it_pauses_or_ends() {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        // What arrives together goes together, in order
        for part in [&b"ab"[..], b"cd", b"ef"] {
            tx.send(part.to_vec()).unwrap();
        }
        let writer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            tx.send(b"later".to_vec()).unwrap();
            // The stream ends
        });
        let mut sent: Vec<Vec<u8>> = Vec::new();
        gather(&rx, std::time::Duration::from_millis(50), |d| {
            sent.push(d.to_vec());
            true
        });
        writer.join().unwrap();
        assert_eq!(sent, vec![b"abcdef".to_vec(), b"later".to_vec()]);
    }

    #[test]
    fn gathering_stops_when_the_view_is_gone() {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        tx.send(b"one".to_vec()).unwrap();
        let mut calls = 0;
        let late = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let _ = tx.send(b"two".to_vec());
            tx
        });
        gather(&rx, std::time::Duration::from_millis(10), |_| {
            calls += 1;
            false
        });
        assert_eq!(calls, 1);
        drop(late.join());
    }

    #[test]
    fn a_frame_gathers_no_more_than_its_limit() {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        for _ in 0..5 {
            tx.send(vec![1u8; GATHER_BYTES / 2]).unwrap();
        }
        drop(tx);
        let mut sizes = Vec::new();
        gather(&rx, std::time::Duration::from_secs(5), |d| {
            sizes.push(d.len());
            true
        });
        assert_eq!(sizes, vec![GATHER_BYTES, GATHER_BYTES, GATHER_BYTES / 2]);
    }

    #[test]
    fn a_hold_the_service_ended_is_not_raised_again_by_the_next_key() {
        // A digit at Codex's question, told before the service knew it asked: the service
        // then ended the hold itself (the question was answered), the app still counts the digit
        let mut drafts: BTreeMap<String, Draft> = BTreeMap::new();
        let d = drafts.entry("s".into()).or_default();
        d.key("2");
        d.last_key = 1_000;
        let list = |draft: bool, typed: u64| json!({"sessions": [{"id": "s", "harness": {"draft": draft, "typed": typed}}]});
        // Without the list's word: a letter typed and deleted leaves the hold up
        let mut stale = Draft { chars: 1, last_key: 1_000, ..Draft::default() };
        stale.key("x");
        stale.key("\x7f");
        assert!(stale.unsent(), "the count of the digit stays");
        // The service holds a draft, or changed it before the last key: the count stays
        prune(&mut drafts, &list(true, 2_000));
        prune(&mut drafts, &list(false, 500));
        assert!(drafts.contains_key("s"));
        // The service ended it after the last key: the count goes, and the next keys count alone
        prune(&mut drafts, &list(false, 2_000));
        assert!(!drafts.contains_key("s"));
        let fresh = drafts.entry("s".into()).or_default();
        fresh.key("x");
        fresh.key("\x7f");
        assert!(!fresh.unsent());
        // Up from the empty box and Down again leave nothing either
        fresh.key("\x1b[A");
        fresh.key("\x1b[B");
        assert!(!fresh.unsent());
        // Sessions the app has no count for, and lists without sessions, change nothing
        prune(&mut drafts, &json!({"error": "x"}));
        prune(&mut drafts, &json!({"sessions": [{"id": "other", "harness": {"draft": false, "typed": 9}}]}));
    }

    #[test]
    fn a_key_the_service_takes_for_an_answer_is_forgotten_by_the_app() {
        // A digit pressed at Claude Code's permission menu: the app counts it as a line
        let mut drafts: BTreeMap<String, Draft> = BTreeMap::new();
        drafts.entry("s".into()).or_default().key("2");
        assert!(drafts["s"].unsent());
        // An older service answers nothing about the line: the count stays
        settle(&mut drafts, "s", true, 0, &json!({}));
        assert!(drafts.contains_key("s"));
        // The service keeps a draft: so does the app
        settle(&mut drafts, "s", true, 0, &json!({"draft": true}));
        assert!(drafts.contains_key("s"));
        // The service keeps none (the session asks): the app forgets the key, so it is not told again
        settle(&mut drafts, "s", true, 0, &json!({"draft": false}));
        assert!(!drafts.contains_key("s"));
        // A word the app sent about an empty box changes nothing here
        drafts.entry("t".into()).or_default().key("x");
        settle(&mut drafts, "t", false, 0, &json!({"draft": false}));
        assert!(drafts.contains_key("t"));
    }

    /// MCR-375: the digit's word is under way and the person types on. The
    /// service's answer is about the digit; the key after it is a line
    #[test]
    fn a_key_typed_while_the_answer_is_under_way_is_not_forgotten() {
        let drafts: Mutex<BTreeMap<String, Draft>> = Default::default();
        let key = |data: &str, at: u64| {
            let mut drafts = drafts.lock().unwrap();
            let draft = drafts.entry("s".into()).or_default();
            let tell = draft.typed(data);
            draft.last_key = at;
            tell
        };
        assert!(key("2", 1));
        let said = tell_line(&drafts, "operator_draft", "s", |word| {
            assert_eq!(word, json!({"op": "operator_draft", "id": "s", "draft": true, "one": true}));
            // The second key is told at once, not a `DRAFT_RETELL` later
            assert!(key("h", 2));
            Ok(json!({"draft": false}))
        });
        assert_eq!(said, Ok(()));
        assert!(drafts.lock().unwrap()["s"].unsent());
        tell_line(&drafts, "operator_draft", "s", |word| {
            assert_eq!((&word["draft"], &word["one"]), (&json!(true), &json!(false)));
            Ok(json!({"draft": true}))
        }).unwrap();
        // With no key since, the answer takes the count; a focus report is no key
        drafts.lock().unwrap().clear();
        key("2", 3);
        tell_line(&drafts, "operator_draft", "s", |_| {
            drafts.lock().unwrap().get_mut("s").unwrap().typed("\x1b[I");
            Ok(json!({"draft": false}))
        }).unwrap();
        assert!(drafts.lock().unwrap().is_empty());
        // Two keys within one millisecond are two
        let mut draft = Draft { last_key: runner::now_ms() + 60_000, ..Draft::default() };
        let times = ["2", "h", "\r", "x"].map(|key| {
            draft.typed(key);
            draft.last_key
        });
        assert!(times.windows(2).all(|two| two[0] < two[1]));
    }

    /// MCR-375: the Enter or the Ctrl+C answered a question and the service
    /// keeps an older line: the app's count starts as unknown, so Backspaces
    /// never count it to zero, and the next Enter is told
    #[test]
    fn a_hold_the_service_keeps_is_unknown_to_the_count() {
        for op in ["operator_input", "operator_draft"] {
            let drafts: Mutex<BTreeMap<String, Draft>> = Default::default();
            tell_line(&drafts, op, "s", |word| {
                assert_eq!((&word["draft"], &word["one"]), (&json!(false), &json!(false)));
                Ok(json!({"draft": true, "kept": true}))
            }).unwrap();
            let mut drafts = drafts.lock().unwrap();
            let draft = drafts.get_mut("s").unwrap();
            assert!(draft.unsent() && !draft.one());
            assert!(draft.typed("h") && draft.unsent());
            draft.typed("\x7f");
            assert!(draft.unsent());
            assert!(draft.typed("\r") && !draft.unsent());
        }
    }

    /// MCR-375: what counts as the one key that may answer a question, and
    /// that the service hears when it is no longer one
    #[test]
    fn one_key_is_one_plain_character() {
        let after = |keys: &[&str]| {
            let mut draft = Draft::default();
            keys.iter().for_each(|key| draft.key(key));
            draft.one()
        };
        assert!(after(&["2"]) && after(&["h", "i", "\x7f"]) && after(&["\u{43f}"]) && after(&["2", "\x1b[I"]));
        for keys in [&[][..], &["h", "i"], &["hi"], &["\x1b[A"], &["\x1b[200~2\x1b[201~"], &["\x1b[A", "2"], &["2", "\x1b[D"], &["2", "\r"], &["\n"]] {
            assert!(!after(keys), "{keys:?}");
        }
        let mut draft = Draft::default();
        assert_eq!(["2", "h", "i", "\x7f", "\x7f", "\x7f", "\r"].map(|key| draft.typed(key)), [true, true, false, false, false, true, true]);
    }

    #[test]
    fn a_draft_follows_the_keys_and_errs_towards_unsent() {
        let after = |keys: &[&str]| {
            let mut draft = Draft::default();
            for key in keys {
                draft.key(key);
            }
            draft.unsent()
        };
        // Typing starts a line; Enter and Ctrl+C end it
        assert!(!after(&[]));
        assert!(after(&["h"]));
        assert!(after(&["h", "i", " "]));
        assert!(after(&["\u{43f}"]));
        assert!(!after(&["h", "i", "\r"]));
        assert!(!after(&["h", "i", "\x03"]));
        // Backspace takes back what was typed, and no more than that
        assert!(!after(&["h", "i", "\x7f", "\x7f"]));
        assert!(after(&["h", "i", "\x7f"]));
        assert!(!after(&["\x7f", "\x7f"]));
        assert!(after(&["\x7f", "\x7f", "h"]));
        // A paste, also one without the markers, cannot be counted back
        assert!(after(&["\x1b[200~two\nlines\x1b[201~", "\x7f", "\x7f", "\x7f"]));
        assert!(!after(&["\x1b[200~\x1b[201~"]));
        assert!(after(&["a\rb"]));
        assert!(!after(&["\x1b[200~text\x1b[201~", "\r"]));
        // Shift+Enter's new line (LF) is typing, never a send: the line stays held until Enter
        assert!(after(&["h", "i", "\n"]));
        assert!(after(&["\n"]));
        assert!(!after(&["h", "\n", "i", "\r"]));
        // An Enter right after a `\` breaks the line in Claude Code and Qwen Code (MCR-375)
        assert!(after(&["h", "\\", "\r"]));
        assert!(after(&["h", "\\", "\x1b[I", "\r"]));
        assert!(after(&["\x1b[200~h\\\x1b[201~", "\r"]));
        assert!(!after(&["h", "\\", "\r", "i", "\r"]));
        assert!(!after(&["h", "\\", "i", "\r"]));
        assert!(!after(&["h", "\\", "\x03"]));
        // Keys that are not text start nothing: arrows aside, focus and mouse reports, Tab, Ctrl+U, Escape
        for key in ["\x1b[D", "\x1b[C", "\x1b[B", "\x1b[I", "\x1b[O", "\x1b[<0;10;5M", "\t", "\x15", "\x1b", "\x04"] {
            assert!(!after(&[key]), "{key:?}");
        }
        // Up recalls an earlier line into an empty box; Down as many times gives the empty box back
        assert!(after(&["\x1b[A"]));
        assert!(after(&["\x1bOA"]));
        assert!(!after(&["\x1b[A", "\r"]));
        assert!(!after(&["\x1b[A", "\x1b[B"]));
        assert!(after(&["\x1b[A", "\x1b[A", "\x1bOB"]));
        assert!(!after(&["\x1b[A", "\x1b[A", "\x1b[B", "\x1b[B", "\x1b[B"]));
        // A recalled line that was edited is a line: stepping no longer ends it
        assert!(after(&["\x1b[A", "x", "\x7f", "\x1b[B"]));
        assert!(after(&["\x1b[A", "\x7f", "\x1b[B"]));
        // Up in a line with text moves the cursor, it recalls nothing; Down does not end the line
        assert!(after(&["h", "\x1b[A", "\x1b[B", "\x7f"]));
        // The terminal's own answers to the agent are not keys, also in the middle of a line
        for reply in ["\x1b[12;40R", "\x1b[?1;2c", "\x1b[>0;276;0c", "\x1b]11;rgb:0000/0000/0000\x1b\\", "\x1b]10;rgb:ffff/ffff/ffff\x07", "\x1bP1$r0m\x1b\\", "\x1b[?2026;2$y", "\x1b[0n", "\x1b[8;24;80t"] {
            assert!(!after(&[reply]), "{reply:?}");
            assert!(!after(&["h", reply, "\x7f"]), "{reply:?}");
        }
        // Escape twice empties the box in Claude Code only: it stays a line here, and the hold is told
        assert!(after(&["h", "\x1b", "\x1b", "\x7f"]));
        // In a line with text, a key that deletes or moves by more than one
        // character ends the count: Backspace to "empty" no longer proves it
        for key in ["\x1b\x7f", "\x17", "\x15", "\x1b[D", "\t"] {
            assert!(after(&["h", key, "\x7f"]), "{key:?}");
        }
        // A focus report in the middle of a line changes nothing
        assert!(!after(&["h", "\x1b[O", "\x1b[I", "\x7f"]));
    }

    #[test]
    fn a_word_about_a_line_that_did_not_reach_the_service_is_said_again() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let pause = std::time::Duration::from_millis(5);
        let drafts: std::sync::Arc<Mutex<BTreeMap<String, Draft>>> = Default::default();
        let line = |id: &str| drafts.lock().unwrap().entry(id.into()).or_default().key("h");
        let wait = |until: &dyn Fn() -> bool| {
            let start = std::time::Instant::now();
            while !until() && start.elapsed() < std::time::Duration::from_secs(5) {
                std::thread::sleep(pause);
            }
            assert!(until());
        };
        let idle = |id: &str| drafts.lock().unwrap().get(id).is_none_or(|d| !d.retrying);
        // The service comes back at the third call: no call after it
        line("a");
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        retell(drafts.clone(), "a".into(), pause, 30, move |_| if counted.fetch_add(1, Ordering::SeqCst) + 1 >= 3 { Ok(json!({"draft": true})) } else { Err("away".into()) });
        // One thread per session
        retell(drafts.clone(), "a".into(), pause, 30, |_| panic!("a second thread"));
        wait(&|| idle("a"));
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        // It says whether the line is one key, and the answer counts (MCR-375): a question took the key
        line("q");
        let one = std::sync::Arc::new(AtomicUsize::new(0));
        let seen = one.clone();
        retell(drafts.clone(), "q".into(), pause, 30, move |word| {
            seen.fetch_add(usize::from(word["one"] == true), Ordering::SeqCst);
            Ok(json!({"draft": false}))
        });
        wait(&|| idle("q"));
        assert_eq!((one.load(Ordering::SeqCst), drafts.lock().unwrap().contains_key("q")), (1, false));
        // The line was sent meanwhile: nothing more to say
        line("b");
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        retell(drafts.clone(), "b".into(), std::time::Duration::from_millis(50), 30, move |_| { counted.fetch_add(1, Ordering::SeqCst); Err("away".into()) });
        drafts.lock().unwrap().get_mut("b").unwrap().key("\r");
        assert!(drafts.lock().unwrap()["b"].retrying, "Enter keeps the thread known");
        wait(&|| idle("b"));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        // It gives up after its tries, and no thread starts for a session without a line
        line("c");
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        retell(drafts.clone(), "c".into(), pause, 4, move |_| { counted.fetch_add(1, Ordering::SeqCst); Err("away".into()) });
        wait(&|| idle("c"));
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        retell(drafts.clone(), "nobody".into(), pause, 4, |_| panic!("no line"));
    }

    #[test]
    fn an_enter_among_the_words_to_tell_is_kept() {
        use std::sync::mpsc::channel;
        let told = Told::default();
        let (started_tx, started) = channel::<(String, bool)>();
        let (release, released) = channel::<()>();
        let released = Mutex::new(released);
        let call = move |id: &str, enter: bool| {
            started_tx.send((id.to_string(), enter)).unwrap();
            released.lock().unwrap().recv().unwrap();
        };
        let wait = std::time::Duration::from_secs(5);
        // A first key is not an Enter
        told.tell("a".into(), false, call);
        assert_eq!(started.recv_timeout(wait).unwrap(), ("a".to_string(), false));
        // During the call: a key, an Enter, a key. One call, and it says Enter
        for enter in [false, true, false] {
            told.tell("a".into(), enter, |_: &str, _: bool| panic!("a second worker"));
        }
        release.send(()).unwrap();
        assert_eq!(started.recv_timeout(wait).unwrap(), ("a".to_string(), true));
        release.send(()).unwrap();
        assert!(started.recv_timeout(std::time::Duration::from_millis(100)).is_err());
    }

    #[test]
    fn enter_is_told_to_the_service_off_the_command_and_repeats_are_dropped() {
        use std::sync::mpsc::channel;
        let told = Told::default();
        let (started_tx, started) = channel::<String>();
        let (release, released) = channel::<()>();
        let released = Mutex::new(released);
        // A service that answers only when the test lets it
        let call = move |id: &str, _: bool| {
            started_tx.send(id.to_string()).unwrap();
            released.lock().unwrap().recv().unwrap();
        };
        let wait = std::time::Duration::from_secs(5);
        // Returns although the call has not ended
        told.tell("a".into(), true, call);
        assert_eq!(started.recv_timeout(wait).unwrap(), "a");
        // Enters during the call: told once more, not three times; another session keeps its own
        for id in ["a", "a", "a", "b", "b"] {
            told.tell(id.into(), true, |_: &str, _: bool| panic!("a second worker"));
        }
        assert_eq!(told.waiting.lock().unwrap().keys().cloned().collect::<Vec<_>>(), ["a", "b"]);
        release.send(()).unwrap();
        assert_eq!(started.recv_timeout(wait).unwrap(), "a");
        release.send(()).unwrap();
        assert_eq!(started.recv_timeout(wait).unwrap(), "b");
        assert!(told.waiting.lock().unwrap().is_empty());
        release.send(()).unwrap();
        // Nothing queued is left over, and a later Enter is told again
        assert!(started.recv_timeout(std::time::Duration::from_millis(100)).is_err());
        told.tell("a".into(), true, |_: &str, _: bool| panic!("a second worker"));
        assert_eq!(started.recv_timeout(wait).unwrap(), "a");
        release.send(()).unwrap();
        // The worker ends with the state
        drop(told);
        assert!(started.recv_timeout(wait).is_err());
    }

    #[test]
    fn a_channel_policy_that_widens_what_slack_may_do_is_asked_about_first() {
        let now = json!({"connection": {"operator": "UOP"}});
        let current = json!({"id": "C1", "name": "ops", "posting": "approve", "posters": [], "senders": ["UOP"], "route": {"kind": "session", "session": "s1"}});
        let titles = |current: &Value, policy: Value| policy_questions(&now, current, &policy).into_iter().map(|q| q.0).collect::<Vec<_>>();
        // Nothing that widens: no question
        assert!(titles(&current, json!({"listen": "mentions"})).is_empty());
        assert!(titles(&current, json!({"route": "session", "session": "s2"})).is_empty());
        assert!(titles(&current, json!({"route": "none"})).is_empty());
        assert!(titles(&current, json!({"posting": "never", "senders": ["UOP"]})).is_empty());
        // A route to the Supervisor is asked about, also when only the operator is a sender (MCR-38, finding 3)
        assert_eq!(titles(&current, json!({"route": "supervisor"})), ["Deliver Slack messages to the Supervisor?"]);
        let with_ann = json!({"id": "C1", "name": "ops", "posting": "approve", "posters": [], "senders": ["UOP", "UANN"], "route": {"kind": "none", "session": ""}});
        let asked = policy_questions(&now, &with_ann, &json!({"route": "supervisor"}));
        assert!(asked[0].1.contains("#ops") && asked[0].1.contains("One person besides you"), "{}", asked[0].1);
        // Not asked again while it stays the route; a new sender then is, and the text names the Supervisor
        let to_supervisor = json!({"id": "C1", "name": "ops", "posting": "approve", "posters": [], "senders": ["UOP"], "route": {"kind": "supervisor", "session": ""}});
        assert!(titles(&to_supervisor, json!({"route": "supervisor"})).is_empty());
        let asked = policy_questions(&now, &to_supervisor, &json!({"senders": ["UOP", "UANN"]}));
        assert_eq!(asked.len(), 1);
        assert!(asked[0].0 == "Let other people's messages reach an agent?" && asked[0].1.contains("the Supervisor session") && asked[0].1.contains("UANN"));
        // The questions that were there before are still asked, in the same order
        assert_eq!(titles(&current, json!({"posting": "auto"})), ["Post without your approval?"]);
        assert_eq!(titles(&current, json!({"senders": ["UOP", "UANN"]})), ["Let other people's messages reach an agent?"]);
        let auto = json!({"id": "C1", "name": "ops", "posting": "auto", "posters": [], "senders": ["UOP"], "route": {"kind": "session", "session": "s1"}});
        assert_eq!(titles(&auto, json!({"posters": ["*"]})), ["Let it post without your approval?"]);
        assert_eq!(titles(&auto, json!({"route": "supervisor", "senders": ["UOP", "UANN"]})), ["Let it post without your approval?", "Deliver Slack messages to the Supervisor?", "Let other people's messages reach an agent?"]);
    }

    #[test]
    fn pasted_images_are_recognised_by_content() {
        assert_eq!(image_extension(b"\x89PNG\r\n\x1a\n...."), Some("png"));
        assert_eq!(image_extension(&[0xff, 0xd8, 0xff, 0xe0]), Some("jpg"));
        assert_eq!(image_extension(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(image_extension(b"#!/bin/sh"), None);
        assert!(valid_id("../etc").is_err());
    }

    /// Two questions open at once keep their own links; each answers once, for its own reference (review of c712990)
    #[test]
    fn a_reference_question_answers_once_with_what_it_showed() {
        let mut asked = AskedRefs::default();
        let first = asked.ask("a".into(), json!({"href": "https://x.example/1"}));
        let second = asked.ask("a".into(), json!({"href": "https://x.example/2"}));
        assert_ne!(first, second);
        assert_eq!(asked.answer(Some(first), "a"), Some(json!({"href": "https://x.example/1"})));
        assert_eq!(asked.answer(Some(first), "a"), None);
        // Another reference's ids, or no number: nothing, and the question is spent
        assert_eq!(asked.answer(Some(second), "b"), None);
        assert_eq!(asked.answer(Some(second), "a"), None);
        assert_eq!(asked.answer(None, "a"), None);
        // The oldest go first past the limit
        let numbers: Vec<u64> = (0..MAX_ASKED_REFS + 2).map(|i| asked.ask(format!("k{i}"), json!(i))).collect();
        assert_eq!(asked.shown.len(), MAX_ASKED_REFS);
        assert_eq!(asked.answer(Some(numbers[1]), "k1"), None);
        assert_eq!(asked.answer(Some(numbers[2]), "k2"), Some(json!(2)));
    }

    /// `ref_open` opens the link the question showed and no other (MCR-457)
    #[test]
    fn a_reference_opens_only_while_its_link_is_the_one_the_question_showed() {
        let shown = serde_json::to_value(crate::cockpit::web_link("https://github.com/lambda-house/agent-mcr/issues/88?a=1").unwrap()).unwrap();
        assert_eq!(still_shown(&shown, &shown.clone()), Ok("https://github.com/lambda-house/agent-mcr/issues/88?a=1"));
        // Each part alone, so that none is left to another's comparison
        for (part, other) in [("host", json!("example.com")), ("path", json!("/lambda-house/other/issues/88")), ("query", json!("a=2")), ("known", json!(false)), ("href", json!("https://example.com/"))] {
            let mut now = shown.clone();
            assert_ne!(now[part], other);
            now[part] = other;
            assert!(still_shown(&shown, &now).unwrap_err().contains("The address changed"), "{part}");
        }
        // No address: refused, also when the question showed none
        let mut none = shown.clone();
        none.as_object_mut().unwrap().remove("href");
        assert_eq!(still_shown(&shown, &none), Err("The service named no link".into()));
        assert_eq!(still_shown(&none, &none), Err("The service named no link".into()));
        assert!(still_shown(&shown, &Value::Null).is_err());
    }

    /// MCR-25: an action's or a need's own link opens by its question too. The
    /// address is the stamp's, but whether it warned is the setting's
    #[test]
    fn a_link_opens_once_and_only_as_its_question_showed_it() {
        let found = |known: bool| json!({"link": {"href": "https://acme.atlassian.net/browse/AC-1", "host": "acme.atlassian.net", "path": "/browse/AC-1", "query": "", "known": known}});
        let asked = Mutex::new(AskedRefs::default());
        let question = |known: bool| link_question(&asked, "k".into(), &found(known)).unwrap()["question"].as_u64();
        let open = |question: Option<u64>, key: &str, known: bool| link_to_open(&asked, question, key, || Ok(found(known)));
        let shown = question(true);
        assert_eq!(open(shown, "k", true).unwrap()["href"], "https://acme.atlassian.net/browse/AC-1");
        // Once; never without a question, nor for another entry's
        assert!(open(shown, "k", true).unwrap_err().contains("no longer known"));
        assert!(open(None, "k", true).unwrap_err().contains("no longer known"));
        assert!(open(question(true), "other", true).unwrap_err().contains("no longer known"));
        // The site left Settings → Links while the question stood: it showed no warning, so nothing opens. Nor the other way round
        assert!(open(question(true), "k", false).unwrap_err().contains("Settings → Links did"));
        assert!(open(question(false), "k", true).unwrap_err().contains("Settings → Links did"));
        // A refusal of the service stands
        assert_eq!(link_to_open(&asked, question(true), "k", || Err("Refused: gone".into())), Err("Refused: gone".into()));
        // No address, no question
        assert!(link_question(&asked, "k".into(), &json!({})).is_err());
    }
}
