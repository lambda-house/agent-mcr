//! macOS banners under the app's own name, and the banner hold (MCR-180).
//!
//! Posting (the harness service, `post`): a banner about a session names it
//! in its request identifier, `session/<id>/<random>`, and groups by it. No
//! prompt or command text is in the identifier.
//!
//! The hold (the app, `Hold`): a click on a banner that macOS hands to the
//! app issues a token, stamped with a monotonic clock. While it stands, the
//! two commands the page sends without the operator doing anything ask it
//! before anything leaves (`gate`): `harness_ack` is refused, and
//! `terminal_input` refuses the reports that speak for the operator's
//! presence (focus and mouse reports). Keys pass: a key after the click comes
//! with a key-down that ended the hold first, so a key that meets the hold was
//! typed before the click. That holds only until the first scroll after the
//! click: xterm turns a wheel over a full-screen program that does not track
//! the mouse (less, man) into Up and Down keys, so from that scroll until the
//! hold ends keys are refused too, quietly (`Scrolled`); the terminal's
//! answers still go. A newer click replaces the token and keeps the hold.
//! Only the operator's own input ends it, as an `NSEvent` local monitor sees
//! it (`input_of`): a key-down ends it for acknowledgements, and keys still
//! reach no session until a mouse button goes down (`Unclicked`), so a key
//! that ended the hold, and the Enter after it, cannot answer a menu in a
//! terminal nobody clicked into. A mouse-down ends it whole. A scroll ends
//! nothing: momentum after a scroll made before the click, and fingers resting
//! on a trackpad, come as scroll events too. Without the monitor the app
//! issues no token at all (`Hold::armed`): a hold nothing could end must never
//! stand.
//!
//! Everything here but the AppKit and notification calls (`platform`) is
//! compiled and tested on every platform; elsewhere there is no monitor, so
//! the hold is never armed and the gate lets everything through.
//!
//! The token is the app process's memory only: it is never written to a
//! store, and neither the runner's nor the service's protocol carries it.

use serde::Serialize;
use std::sync::Mutex;

/// The refusal of an automatic acknowledgement or a presence report while a
/// banner's hold stands. The page takes it quietly where it sent on its own,
/// and shows it where the operator asked (`isHeldRefusal` in bannerHold.ts).
pub const HELD: &str = "Held: a banner brought Agent MCR forward. Nothing is sent on your behalf until you click or type in the app.";
/// The refusal of a key typed after the hold ended without a click.
pub const CLICK_FIRST: &str = "Click into the terminal to type there: a banner brought Agent MCR forward, and keys reach a session only after a click.";
/// The page's event: a `Snapshot` of the hold whenever it changes.
pub const EVENT: &str = "harness-banner";

/// Request identifiers of banners about a session: `session/<id>/<random>`.
const SESSION_PREFIX: &str = "session/";

/// The request identifier of a banner, naming its session if it has one.
fn identifier(session: Option<&str>, random: &str) -> String {
    match session.filter(|s| !s.is_empty() && !s.contains('/')) {
        Some(s) => format!("{SESSION_PREFIX}{s}/{random}"),
        None => random.to_string(),
    }
}

/// The session a banner's request identifier names.
fn session_of(identifier: &str) -> Option<&str> {
    let rest = identifier.strip_prefix(SESSION_PREFIX)?;
    let (session, _) = rest.split_once('/')?;
    (!session.is_empty()).then_some(session)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A monotonic time in nanoseconds (macOS: `CLOCK_UPTIME_RAW`, since boot;
/// the clock a later service route can share). No wall clock: one set back
/// would misorder the clicks.
pub fn stamp() -> u64 {
    #[cfg(target_os = "macos")]
    {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        if unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut t) } == 0 {
            return t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64;
        }
    }
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64 + 1
}

/// What xterm sends by itself, nobody having typed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    /// Focus reports (`CSI I`, `CSI O`) and mouse reports (`CSI <`, `CSI M`):
    /// they say the operator is there and looking
    Presence,
    /// Answers to the agent's questions: cursor position `CSI … R`, device
    /// attributes `CSI … c`, mode and status reports `CSI … y` and `CSI … n`,
    /// window reports `CSI … t`, and a whole `OSC` or `DCS` string (to its
    /// `BEL` or `ST`: Option+] alone sends `ESC ]`, Option+Shift+P `ESC P`)
    Answer,
    /// An answer a key sends too: a cursor position at row 1, column 2 to 16,
    /// `CSI 1;m R`, is also F3 with a modifier (Shift+F3 `CSI 1;2R`, Ctrl+F3
    /// `CSI 1;5R`). Nobody can tell the two apart from the bytes
    KeyShaped,
}

/// Whether one chunk of terminal input is a report xterm made, and which.
pub fn report_kind(data: &str) -> Option<Report> {
    let whole_string = (data.starts_with("\x1b]") || data.starts_with("\x1bP")) && data.len() > 2 && (data.ends_with('\x07') || data.ends_with("\x1b\\"));
    if data == "\x1b[I" || data == "\x1b[O" || data.starts_with("\x1b[<") || data.starts_with("\x1b[M") {
        Some(Report::Presence)
    } else if data.strip_prefix("\x1b[1;").and_then(|rest| rest.strip_suffix('R')).and_then(|m| m.parse::<u8>().ok()).is_some_and(|m| (2..=16).contains(&m)) {
        Some(Report::KeyShaped)
    } else if whole_string || (data.starts_with("\x1b[") && data.len() > 3 && data.ends_with(['R', 'c', 'y', 'n', 't'])) {
        Some(Report::Answer)
    } else {
        None
    }
}

/// Whether a piece of a view's input is whole terminal reports and nothing
/// else (MCR-170): a focus or mouse report, or an answer of xterm's to the
/// program. Stricter than `report_kind`, which is given one chunk of xterm's:
/// a piece of a stream can hold a report and a key, or a report's start, and
/// whatever is not matched to its last byte is a key. A report cut in two is
/// then one too: it costs a wait or, between a text and its Enter, that Enter
/// (the text stays unsent, the task fails), never a line. `CSI 1;2 R` counts as
/// a report though Shift+F3 sends it: that key puts nothing into a line
pub fn only_reports(mut bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    while !bytes.is_empty() {
        let Some(len) = report_len(bytes) else { return false };
        bytes = &bytes[len..];
    }
    true
}

/// The length of the whole report that `bytes` begin with.
fn report_len(bytes: &[u8]) -> Option<usize> {
    let body = bytes.get(2..)?;
    // A string's answer begins with a number (`OSC 11;`, `DCS 1$r`), or `>` or `!`
    // (`DCS >|`, `DCS !|`), and has no control character before its end
    let string = |starts: bool| {
        let end = body.iter().position(|b| *b < b' ').filter(|_| starts)?;
        match body[end..] {
            [0x07, ..] => Some(end + 3),
            [0x1b, b'\\', ..] => Some(end + 4),
            _ => None,
        }
    };
    match bytes[1] {
        _ if bytes[0] != 0x1b => None,
        b']' => string(body.first().is_some_and(u8::is_ascii_digit)),
        b'P' => string(body.first().is_some_and(|b| b.is_ascii_digit() || b">!".contains(b))),
        // The old mouse report: a button, a column and a row, one byte each from a space on
        b'[' if body.first() == Some(&b'M') => body.get(1..4)?.iter().all(|b| *b >= b' ').then_some(6),
        b'[' => {
            let end = body.iter().position(|b| !(b' '..=b'?').contains(b))?;
            let (mark, numbers) = match body[..end].first() {
                Some(mark @ b'<'..=b'?') => (*mark, &body[1..end]),
                _ => (0, &body[..end]),
            };
            let (numbers, dollar) = numbers.strip_suffix(b"$").map_or((numbers, false), |rest| (rest, true));
            let count = match numbers {
                b"" => 0,
                _ if numbers.split(|b| *b == b';').all(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit)) => numbers.split(|b| *b == b';').count(),
                _ => return None,
            };
            let whole = match (body[end], mark, dollar) {
                // Focus
                (b'I' | b'O', 0, false) => count == 0,
                // The mouse
                (b'M' | b'm', b'<', false) => count == 3,
                // Where the cursor is, in row 1 as in any other
                (b'R', 0 | b'?', false) => count >= 2,
                // What the terminal is
                (b'c', b'?' | b'>' | b'=', false) => count >= 1,
                // Its state, a mode, its window, kitty's keyboard flags
                (b'n', 0 | b'?', false) | (b'y', 0 | b'?', true) | (b't', 0, false) => count >= 1,
                (b'u', b'?', false) => count == 1,
                _ => false,
            };
            whole.then_some(end + 3)
        }
        _ => None,
    }
}

/// What the app's `NSEvent` monitor sees: the operator's own input, and
/// scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Key,
    Click,
    /// Not the operator's word (momentum and resting fingers come as scrolls
    /// too), so it ends nothing; but xterm may turn it into keys
    Scroll,
}

/// The input an `NSEvent` type is, by its raw value (`NSEventType`): a
/// key-down, a mouse button down or a scroll. None for anything else: a
/// move, a drag, a button going up, a modifier alone, app-defined events.
pub fn input_of(event_type: usize) -> Option<Input> {
    match event_type {
        10 => Some(Input::Key),
        // left, right and other mouse down
        1 | 3 | 25 => Some(Input::Click),
        22 => Some(Input::Scroll),
        _ => None,
    }
}

/// What hears a click: the banner's request identifier and the click's stamp.
type Clicked = Box<dyn Fn(&str, u64) + Send + Sync>;

/// An exit the gate is asked about.
#[derive(Clone, Copy, Debug)]
pub enum Exit<'a> {
    /// `harness_ack`
    Ack,
    /// `terminal_input`, with its bytes
    Write(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// No hold
    Open,
    /// A banner click stands, and the operator has not acted since
    Held,
    /// As `Held`, and a scroll came since the click: xterm may have made keys
    /// of it, so keys reach no session either until the hold ends
    Scrolled,
    /// The operator typed since, and has not clicked: keys reach no session yet
    Unclicked,
}

/// The hold as the page is told it: `held` while acknowledgements and focus
/// are held, with the session the click is about. `at` grows with every change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub at: u64,
    pub held: bool,
    pub session: Option<String>,
}

/// The app's banner hold. One per process (`HOLD`); tests make their own.
#[derive(Debug)]
pub struct Hold {
    /// The input monitor is installed: without it nothing could end a hold
    armed: bool,
    state: State,
    session: Option<String>,
    at: u64,
}

impl Hold {
    pub const fn new() -> Self {
        Hold { armed: false, state: State::Open, session: None, at: 0 }
    }

    /// The operator's input can be seen: clicks may issue a token from now on.
    pub fn arm(&mut self) {
        self.armed = true;
    }

    /// A click on a banner at `at`, about `session` or none: the token, or
    /// nothing when no monitor could end it or a newer click came first.
    pub fn click(&mut self, session: Option<String>, at: u64) -> Option<Snapshot> {
        if !self.armed || at <= self.at {
            return None;
        }
        // A scroll seen while the hold stands counts until the hold ends: keys it made may still be on their way
        self.state = if self.state == State::Scrolled { State::Scrolled } else { State::Held };
        self.session = session;
        self.at = at;
        Some(self.snapshot())
    }

    /// The operator's own input, or a scroll, at `at`: the page's word when
    /// the hold on acknowledgements and focus ended with it.
    pub fn input(&mut self, input: Input, at: u64) -> Option<Snapshot> {
        let held = self.held();
        self.state = match (self.state, input) {
            (State::Open, _) => return None,
            // A scroll ends nothing; while the hold stands, it closes keys too
            (State::Held | State::Scrolled, Input::Scroll) => State::Scrolled,
            (state, Input::Scroll) => state,
            (_, Input::Click) => State::Open,
            (_, Input::Key) => State::Unclicked,
        };
        if self.held() {
            return None;
        }
        if !held {
            return None;
        }
        self.session = None;
        self.at = at.max(self.at + 1);
        Some(self.snapshot())
    }

    fn held(&self) -> bool {
        matches!(self.state, State::Held | State::Scrolled)
    }

    pub fn snapshot(&self) -> Snapshot {
        let held = self.held();
        Snapshot { at: self.at, held, session: if held { self.session.clone() } else { None } }
    }

    /// Whether `exit` may leave now; the refusal's words when not.
    pub fn check(&self, exit: Exit) -> Result<(), &'static str> {
        match (self.state, exit) {
            (State::Open, _) => Ok(()),
            (State::Held | State::Scrolled, Exit::Ack) => Err(HELD),
            (State::Unclicked, Exit::Ack) => Ok(()),
            (state, Exit::Write(data)) => match (state, report_kind(data)) {
                (_, Some(Report::Presence)) => Err(HELD),
                // A key that meets the hold was typed before the click; the terminal's answers go as ever
                (State::Held, _) | (_, Some(Report::Answer)) => Ok(()),
                // After a scroll, a key may be one xterm made of the wheel: refused quietly. A key-shaped
                // write is no wheel's (xterm makes only Up and Down of it): an answer, or a key typed before the click
                (State::Scrolled, Some(Report::KeyShaped)) => Ok(()),
                (State::Scrolled, _) => Err(HELD),
                // After a key and before a click: keys, and what a key may have sent
                _ => Err(CLICK_FIRST),
            },
        }
    }
}

impl Default for Hold {
    fn default() -> Self {
        Self::new()
    }
}

/// The app's hold. The service never issues or reads one.
static HOLD: Mutex<Hold> = Mutex::new(Hold::new());

/// The one check before an exit leaves the app: `harness_ack` and `terminal_input` ask it first.
pub fn gate(exit: Exit) -> Result<(), String> {
    lock(&HOLD).check(exit).map_err(str::to_owned)
}

/// The hold as it is now, for the page (`harness_banner`, and every list read).
pub fn current() -> Snapshot {
    lock(&HOLD).snapshot()
}

/// After a token was issued: the page hears of it first, and only then does
/// the window come forward, for a click about a session. So whatever the
/// window's coming forward makes the page send meets the token.
pub fn present(snapshot: &Snapshot, tell: impl FnOnce(&Snapshot), bring_forward: impl FnOnce()) {
    tell(snapshot);
    if snapshot.session.is_some() {
        bring_forward();
    }
}

/// What became of the input monitor. Three answers, not an `Option`: a
/// monitor that could not be installed must not read as "no banners here"
/// (17684 P3.1), and `?` on AppKit's answer cannot pass for either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Watch {
    /// Outside a macOS app bundle: no banners, nothing is installed
    NotHere,
    Installed,
    /// AppKit gave no monitor
    Failed,
}

/// What installing the monitor came to, on every platform: nothing where
/// there are no banners (`here` false), else whether `install` gave a monitor,
/// which is kept for the life of the process.
fn watched<T>(here: bool, install: impl FnOnce() -> Option<T>) -> Watch {
    if !here {
        return Watch::NotHere;
    }
    match install() {
        Some(monitor) => {
            std::mem::forget(monitor);
            Watch::Installed
        }
        None => Watch::Failed,
    }
}

/// The line the app writes when the monitor could not be installed (addition
/// B; the live check looks for it).
pub const NO_MONITOR: &str = "banner hold: the input monitor could not be installed; a banner click opens no session";

/// In the app, on the main thread at setup: watch the operator's input,
/// telling the page when it ends the hold, then hear clicks, handing each
/// token to `clicked` (on the notification centre's queue). The hold is armed
/// only when the monitor is in place; otherwise a click issues no token and
/// opens nothing, as before MCR-180, and one line says why. Where there are
/// no banners (outside a macOS app bundle) nothing is installed.
pub fn listen_in_app(tell: impl Fn(&Snapshot) + 'static, clicked: impl Fn(Snapshot) + Send + Sync + 'static) {
    listen_with(&HOLD, platform::watch, platform::listen, |line| eprintln!("{line}"), tell, clicked);
}

/// `listen_in_app` with its hold, the platform's two calls and the log as
/// arguments, so the tests can take each way through it.
fn listen_with(
    hold: &'static Mutex<Hold>,
    watch: impl FnOnce(Box<dyn Fn(usize)>) -> Watch,
    listen: impl FnOnce(Clicked),
    log: impl FnOnce(&str),
    tell: impl Fn(&Snapshot) + 'static,
    clicked: impl Fn(Snapshot) + Send + Sync + 'static,
) {
    let monitor = move |event_type: usize| {
        let ended = input_of(event_type).and_then(|input| lock(hold).input(input, stamp()));
        if let Some(snapshot) = ended {
            tell(&snapshot);
        }
    };
    match watch(Box::new(monitor)) {
        Watch::NotHere => return,
        Watch::Installed => lock(hold).arm(),
        Watch::Failed => log(NO_MONITOR),
    }
    listen(Box::new(move |identifier: &str, at: u64| {
        let issued = lock(hold).click(session_of(identifier).map(str::to_owned), at);
        if let Some(snapshot) = issued {
            clicked(snapshot);
        }
    }));
}

/// Ask macOS whether Agent MCR may post banners (MCR-251 S2). The app asks
/// right after the person allowed the background processes, so the question
/// does not come in the middle of their first session; macOS asks once per
/// app and later calls get the stored answer. `post` still asks before each
/// banner, for an install whose app never did. This touches nothing of the
/// hold: no token, no gate, no delegate, no monitor.
pub fn ask() {
    platform::ask();
}

/// The characters of a banner's text that `post` keeps; the rest is cut.
pub const TEXT_MAX: usize = 200;

/// Post a banner; `session` is the one a click on it opens.
pub fn post(title: &str, text: &str, session: Option<&str>) {
    let id = identifier(session, &crate::runner::random_id());
    platform::post(title, &text.chars().take(TEXT_MAX).collect::<String>(), session, &id);
}

/// What only macOS has: the notification centre and its delegate, and the
/// `NSEvent` monitor.
#[cfg(target_os = "macos")]
mod platform {
    use block2::{DynBlock, RcBlock};
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass};
    use objc2_app_kit::{NSEvent, NSEventMask};
    use objc2_foundation::{NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions, UNNotificationRequest,
        UNNotificationResponse, UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };
    use std::ptr::NonNull;

    /// The notification centre raises an exception in a process outside an app bundle
    fn bundled() -> bool {
        crate::peer::current_exe().ok().is_some_and(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"))
    }

    pub struct Ivars {
        clicked: super::Clicked,
    }

    define_class!(
        // The centre calls it on a queue of its own, not on the main thread
        #[unsafe(super(NSObject))]
        #[name = "AgentMcrBannerDelegate"]
        #[ivars = Ivars]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
                // A click on the banner itself; a dismissal or another action opens nothing
                let default = unsafe { UNNotificationDefaultActionIdentifier };
                if response.actionIdentifier().isEqualToString(default) {
                    let at = super::stamp();
                    (self.ivars().clicked)(&response.notification().request().identifier().to_string(), at);
                }
                done.call(());
            }

            // A delegate without this hides a banner while the app is in front
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(&self, _center: &UNUserNotificationCenter, _notification: &UNNotification, show: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
                show.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
            }
        }
    );

    /// Hear clicks on this bundle's banners that macOS hands to this process.
    /// Call it early: a click that launches the app is handed over at launch.
    pub fn listen(clicked: super::Clicked) {
        let this = Delegate::alloc().set_ivars(Ivars { clicked });
        let delegate: Retained<Delegate> = unsafe { msg_send![super(this), init] };
        UNUserNotificationCenter::currentNotificationCenter().setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The centre holds its delegate weakly: this one lives as long as the process
        std::mem::forget(delegate);
    }

    /// See the operator's key-downs and mouse-downs, and scrolls, in every
    /// window of the app, before AppKit hands them on; main thread only.
    pub fn watch(input: Box<dyn Fn(usize)>) -> super::Watch {
        super::watched(bundled(), || {
            let mask = NSEventMask::KeyDown | NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown | NSEventMask::ScrollWheel;
            let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                input(unsafe { event.as_ref() }.r#type().0);
                // Every event goes on as it came
                event.as_ptr()
            });
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) }
        })
    }

    #[allow(unused_unsafe)]
    pub fn ask() {
        if !bundled() {
            return;
        }
        unsafe {
            let decided = RcBlock::new(|granted: Bool, _error: *mut NSError| {
                eprintln!("notifications {}for Agent MCR", if granted.as_bool() { "allowed " } else { "not allowed " });
            });
            UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &decided);
        }
    }

    #[allow(unused_unsafe)]
    pub fn post(title: &str, text: &str, session: Option<&str>, id: &str) {
        if !bundled() {
            return;
        }
        unsafe {
            let center = UNUserNotificationCenter::currentNotificationCenter();
            let content = UNMutableNotificationContent::new();
            content.setTitle(&NSString::from_str(title));
            content.setBody(&NSString::from_str(text));
            content.setSound(Some(&UNNotificationSound::defaultSound()));
            // One session's banners stay together in Notification Centre
            if let Some(session) = session {
                content.setThreadIdentifier(&NSString::from_str(session));
            }
            let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(id), &content, None);
            let adder = center.clone();
            // macOS asks the person once; later calls return the stored answer
            let decided = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
                if granted.as_bool() {
                    adder.addNotificationRequest_withCompletionHandler(&request, None);
                } else {
                    eprintln!("harness: notifications are not allowed for Agent MCR");
                }
            });
            center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &decided);
        }
    }
}

/// No banners and no input monitor outside macOS: the hold is never armed.
#[cfg(not(target_os = "macos"))]
mod platform {
    pub fn listen(_clicked: super::Clicked) {}

    pub fn watch(_input: Box<dyn Fn(usize)>) -> super::Watch {
        super::watched(false, || None::<()>)
    }

    pub fn ask() {}

    pub fn post(_title: &str, _text: &str, _session: Option<&str>, _id: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// The app's notification question (MCR-251 S2) issues no token and
    /// changes nothing the gate asks: outside an app bundle it does nothing
    #[test]
    fn asking_for_notifications_leaves_the_hold_as_it_was() {
        let before = current();
        ask();
        assert_eq!(current(), before);
        assert!(gate(Exit::Ack).is_ok() || before.held);
    }

    #[test]
    fn a_banner_about_a_session_names_it_in_its_identifier() {
        let id = identifier(Some("29cc09974512"), "r1");
        assert_eq!(id, "session/29cc09974512/r1");
        assert_eq!(session_of(&id), Some("29cc09974512"));
        // One about no session, or about a name that would not parse back, opens nothing
        assert_eq!(identifier(None, "r2"), "r2");
        assert_eq!(identifier(Some(""), "r3"), "r3");
        assert_eq!(identifier(Some("a/b"), "r4"), "r4");
        assert_eq!(session_of("r2"), None);
        assert_eq!(session_of("session//r5"), None);
        assert_eq!(session_of("session/x"), None);
    }

    fn table() -> Value {
        serde_json::from_str(include_str!("banner_cases.json")).unwrap()
    }

    /// MCR-170: what the runner reads is a piece of a stream, so a report may
    /// come with another, with a key, or cut. Only whole reports are no key
    #[test]
    fn a_piece_of_input_is_reports_only_to_its_last_byte() {
        let cases = table();
        let writes: Vec<(&str, &str)> = cases["writes"].as_array().unwrap().iter().map(|w| (w[0].as_str().unwrap(), w[1].as_str().unwrap())).collect();
        for (bytes, kind) in &writes {
            assert_eq!(only_reports(bytes.as_bytes()), *kind != "key", "{bytes:?}");
        }
        let mut reports: Vec<&str> = writes.iter().filter(|(_, kind)| *kind != "key").map(|(bytes, _)| *bytes).collect();
        reports.extend(["\x1b[?0u", "\x1b[?997;1n", "\x1b[4;2$y", "\x1b[?12;40R", "\x1b[<35;120;48M", "\x1bP>|xterm.js(5.5.0)\x1b\\", "\x1bP!|00000000\x1b\\", "\x1b]4;1;rgb:aaaa/0000/0000\x07"]);
        assert!(only_reports(reports.concat().as_bytes()), "any number of them in one piece");
        for report in &reports {
            for cut in 1..report.len() {
                assert!(!only_reports(&report.as_bytes()[..cut]), "{report:?} cut at {cut}");
            }
            for key in ["h", "hello", "\r", "\x1b", "\x7f", "\x1b[A", "\x1b[200~text\x1b[201~"] {
                assert!(!only_reports(format!("{report}{key}").as_bytes()) && !only_reports(format!("{key}{report}").as_bytes()), "{report:?} with {key:?}");
            }
        }
        // Keys of kitty's protocol, F3, pasted text and what a person can type after Option+[ or Option+]
        for keys in ["\x1b[97u", "\x1b[97;5u", "\x1b[?u", "\x1b[R", "\x1b[5R", "\x1b[c", "\x1b[1;2A", "\x1b[3~", "\x1b[0c", "\x1b[Mhi", "\x1b[<1;2M", "\x1b[<1;;2M", "\x1b[t", "\x1b]hello\x07", "\x1b]11;a\rb\x07", "\x1bPhello\x1b\\", "\x1b[200~\x1b[I\x1b[201~", "é", ""] {
            assert!(!only_reports(keys.as_bytes()), "{keys:?}");
        }
    }

    fn kind_name(kind: Option<Report>) -> &'static str {
        match kind {
            Some(Report::Presence) => "presence",
            Some(Report::Answer) => "answer",
            Some(Report::KeyShaped) => "key-shaped",
            None => "key",
        }
    }

    /// The shared table (banner_cases.json): the page's fake hold runs the same events, writes and cases
    #[test]
    fn the_operators_input_is_what_the_shared_table_says() {
        for pair in table()["events"].as_array().unwrap() {
            let (raw, expect) = (pair[0].as_u64().unwrap() as usize, pair[1].as_str());
            let got = input_of(raw).map(|input| match input { Input::Key => "key", Input::Click => "click", Input::Scroll => "scroll" });
            assert_eq!(got, expect, "NSEventType {raw}");
        }
    }

    #[test]
    fn reports_are_told_from_keys_as_the_shared_table_says() {
        for pair in table()["writes"].as_array().unwrap() {
            let (data, expect) = (pair[0].as_str().unwrap(), pair[1].as_str().unwrap());
            assert_eq!(kind_name(report_kind(data)), expect, "{data:?}");
        }
    }

    #[test]
    fn the_hold_follows_the_shared_cases() {
        for case in table()["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let mut hold = Hold::new();
            if case["armed"] != false {
                hold.arm();
            }
            let mut clock = 0;
            for (i, step) in case["steps"].as_array().unwrap().iter().enumerate() {
                clock += 10;
                let at = step["at"].as_u64().unwrap_or(clock);
                let place = format!("{name}, step {i}: {step}");
                if let Some(click) = step.get("click") {
                    let issued = hold.click(click.as_str().map(str::to_owned), at);
                    assert_eq!(issued.is_some(), step["issued"] != false, "{place}");
                } else if let Some(event) = step["event"].as_u64() {
                    if let Some(input) = input_of(event as usize) {
                        hold.input(input, at);
                    }
                } else if step["ack"] == true || step.get("write").is_some() {
                    let exit = if step["ack"] == true { Exit::Ack } else { Exit::Write(step["write"].as_str().unwrap()) };
                    let got = match hold.check(exit) { Ok(()) => "allow", Err(HELD) => "held", Err(CLICK_FIRST) => "click", Err(other) => panic!("{other}") };
                    assert_eq!(got, step["expect"].as_str().unwrap(), "{place}");
                }
                if let Some(snapshot) = step.get("snapshot") {
                    assert_eq!(serde_json::to_value(hold.snapshot()).unwrap(), *snapshot, "{place}");
                }
            }
        }
    }

    /// What `listen_with` did: the hold, the lines logged, whether it armed, the monitor and the delegate
    type Listened = (&'static Mutex<Hold>, Vec<String>, bool, Option<Box<dyn Fn(usize)>>, Option<Clicked>);

    /// Each answer of the platform's monitor, through `listen_with`, with a hold of the test's own
    fn listen_as(watched: Watch) -> Listened {
        let hold: &'static Mutex<Hold> = Box::leak(Box::new(Mutex::new(Hold::new())));
        let logged = std::cell::RefCell::new(Vec::new());
        let monitor = std::cell::RefCell::new(None);
        let heard = std::cell::RefCell::new(None);
        listen_with(
            hold,
            |input| {
                *monitor.borrow_mut() = Some(input);
                watched
            },
            |clicked| *heard.borrow_mut() = Some(clicked),
            |line| logged.borrow_mut().push(line.to_owned()),
            |_| {},
            |_| {},
        );
        let armed = lock(hold).armed;
        (hold, logged.into_inner(), armed, monitor.into_inner(), heard.into_inner())
    }

    /// 17684 P3.1: AppKit giving no monitor is not "no banners here"
    #[test]
    fn a_monitor_appkit_did_not_give_is_a_failure_of_its_own() {
        assert_eq!(watched(true, || None::<()>), Watch::Failed);
        assert_eq!(watched(true, || Some(())), Watch::Installed);
        assert_eq!(watched(false, || -> Option<()> { panic!("nothing is installed where there are no banners") }), Watch::NotHere);
    }

    /// Addition B, and 17684 P3.1: a monitor AppKit did not give says so in the log, arms nothing,
    /// and a click then issues no token
    #[test]
    fn a_monitor_that_could_not_be_installed_is_logged_and_a_click_then_opens_nothing() {
        let (hold, logged, armed, _, heard) = listen_as(Watch::Failed);
        assert_eq!(logged, [NO_MONITOR]);
        assert!(!armed);
        let heard = heard.expect("clicks are still heard, and issue nothing");
        heard("session/r2/x", 10);
        assert_eq!(lock(hold).snapshot(), Snapshot { at: 0, held: false, session: None });
        // In place: armed, nothing logged, and a click holds
        let (hold, logged, armed, monitor, heard) = listen_as(Watch::Installed);
        assert!(logged.is_empty() && armed);
        heard.unwrap()("session/r2/x", 10);
        assert_eq!(lock(hold).snapshot(), Snapshot { at: 10, held: true, session: Some("r2".into()) });
        // The monitor's mouse-down ends it
        monitor.unwrap()(1);
        assert!(!lock(hold).snapshot().held);
        // Not here: nothing installed, nothing logged, no delegate
        let (_, logged, armed, _, heard) = listen_as(Watch::NotHere);
        assert!(logged.is_empty() && !armed && heard.is_none());
    }

    #[test]
    fn a_click_issues_nothing_without_the_monitor_so_no_hold_stands_that_nothing_can_end() {
        let mut hold = Hold::new();
        assert_eq!(hold.click(Some("r2".into()), 5), None);
        assert_eq!(hold.snapshot(), Snapshot { at: 0, held: false, session: None });
        assert_eq!(hold.check(Exit::Ack), Ok(()));
        assert_eq!(hold.check(Exit::Write("\x1b[I")), Ok(()));
    }

    #[test]
    fn a_window_comes_forward_only_after_the_page_has_the_token() {
        let mut hold = Hold::new();
        hold.arm();
        let order = std::cell::RefCell::new(Vec::new());
        let snapshot = hold.click(Some("r2".into()), 10).unwrap();
        present(&snapshot, |s| order.borrow_mut().push(format!("tell {}", s.at)), || order.borrow_mut().push("forward".into()));
        assert_eq!(*order.borrow(), ["tell 10", "forward"]);
        // A click about no session tells the page and leaves the window where it is
        order.borrow_mut().clear();
        let snapshot = hold.click(None, 20).unwrap();
        present(&snapshot, |s| order.borrow_mut().push(format!("tell {}", s.at)), || order.borrow_mut().push("forward".into()));
        assert_eq!(*order.borrow(), ["tell 20"]);
    }

    #[test]
    fn the_refusals_say_whether_the_page_may_take_them_quietly() {
        // bannerHold.ts takes a refusal that starts with "Held:" quietly where the page sent on its own
        assert!(HELD.starts_with("Held:"));
        assert!(!CLICK_FIRST.starts_with("Held:"));
    }
}
