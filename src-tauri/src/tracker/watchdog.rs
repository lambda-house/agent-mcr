//! The watchdog's rules (D20, MCR-726): what the store knows of a member and
//! the time in, what to say of it out. Pure, and rules only: nothing here
//! types, interrupts, ends or answers, and `Harness::watch` cannot either. A
//! flag is one condition of one session; it stands while the condition does.
use crate::harness::Wait;
use serde::{Deserialize, Serialize};

/// A loop that comes back later than this stood still (the Mac slept, the
/// service hung), and no agent worked meanwhile
pub const STOOD_MS: u64 = 60_000;
/// A delivery that something holds
pub const HELD_MS: u64 = 60_000;
/// Idle with a task
pub const OWING_MS: u64 = 5 * 60_000;
/// Messages and banners that one member causes in an hour (D15's figure)
pub const ACTS_PER_HOUR: usize = 4;
/// The least time between telling the supervisor and telling the operator
pub const MIN_ESCALATION_MS: u64 = 5 * 60_000;
const HOUR_MS: u64 = 3_600_000;
/// How long a time of standing still counts for a deadline before it
const STOOD_KEPT_MS: u64 = 48 * HOUR_MS;

/// The names are in the state file and the journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rule {
    Untaken,
    Uncertain,
    Held,
    Silent,
    LostStop,
    IdleOwing,
    WaitLate,
    LostMember,
    Outdated,
}

impl Rule {
    /// What the operator reads of a flag
    pub fn says(self) -> &'static str {
        match self {
            Rule::Untaken => "A notice or a task was entered and not taken",
            Rule::Uncertain => "It is not known whether a notice or a task was typed",
            Rule::Held => "A message or a task waits and cannot be delivered",
            Rule::LostStop => "Possible lost Stop: the transcript suggests the turn ended. Check the terminal",
            Rule::Silent => "May be stuck: working for a long time with no sign of it",
            Rule::IdleOwing => "Idle with a task that is not finished",
            Rule::WaitLate => "A wait is late",
            Rule::LostMember => "A member ended before its result",
            Rule::Outdated => "A question may be answered",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flag {
    pub rule: Rule,
    /// When what it is about began: with the rule, what it is known by
    pub since: u64,
    pub at: u64,
    /// The task it is about
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Its message is still to be sent
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owed: bool,
}

/// The time an agent had: without what passed before the service ran, and
/// while its loop stood still.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    began: u64,
    last: u64,
    /// When it was last set back, or began: a time that is ahead of it by more
    /// than a pass is from before that, and counts from here
    back: u64,
    /// When each ended, and how long it was
    stood: Vec<(u64, u64)>,
}

impl Clock {
    pub fn begin(now: u64) -> Self {
        Self { began: now, last: now, back: now, stood: Vec::new() }
    }

    /// Another pass of the loop. True when it stood still before this one,
    /// which then judges nobody.
    pub fn pass(&mut self, now: u64) -> bool {
        let last = std::mem::replace(&mut self.last, now);
        if now < last {
            self.back = now;
            self.began = self.began.min(now);
            // What is left of each lies before the new time
            self.stood.retain_mut(|(end, long)| {
                let ahead = end.saturating_sub(now);
                (*end, *long) = (*end - ahead, long.saturating_sub(ahead));
                *long > 0
            });
        }
        let away = now.saturating_sub(last);
        let stood = self.began != 0 && away > STOOD_MS;
        if stood {
            self.stood.retain(|(end, _)| now.saturating_sub(*end) < STOOD_KEPT_MS);
            self.stood.push((now, away));
        }
        stood
    }

    /// Whether the clock was set back since the last pass.
    pub fn is_back(&self, now: u64) -> bool {
        now < self.last
    }

    /// A recorded time as this clock counts it. Of two times, ask for each
    /// before the later is taken: one from before the clock was set back
    /// would hide the other.
    pub fn real(&self, at: u64, now: u64) -> u64 {
        if at > now + STOOD_MS { self.back } else { at }
    }

    pub fn spent(&self, since: u64, now: u64) -> u64 {
        let since = self.real(since, now).max(self.began);
        let stood: u64 = self.stood.iter().filter(|(end, _)| *end > since).map(|(end, long)| (*long).min(end - since)).sum();
        now.saturating_sub(since).saturating_sub(stood)
    }
}

/// A notice or a task whose Enter was written and that nothing has taken yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entered {
    pub since: u64,
    pub task: Option<String>,
    /// Told already, behind another mark
    pub told: bool,
}

/// What the store knows of a live session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub working: bool,
    pub possible_stop: Option<u64>,
    pub idle: bool,
    /// Of that state
    pub since: u64,
    /// Its hooks speak during a turn, not only at its end
    pub hooks: bool,
    /// The last hook of it or of a session below it, in this run of the service
    pub heard: u64,
    /// The operator has to answer it: a prompt, a question, a report
    pub asks: bool,
    pub entered: Vec<Entered>,
    /// An attempt whose end is not known, for as long as is waited for a sign:
    /// the task, or none for a notice
    pub uncertain: Option<(u64, Option<String>)>,
    /// Messages that it did not read
    pub unread: bool,
    /// Since when the oldest message or task that was not typed could have been
    pub undelivered: Option<u64>,
    /// The task it works on, and since when it could
    pub task: Option<(String, u64)>,
    /// It registered a wait, or a task it gave or a question it asked is open
    pub waits: bool,
}

/// The two times that are set in Settings
#[derive(Clone, Copy, Debug)]
pub struct Spans {
    pub untaken: u64,
    pub silent: u64,
}

/// Whether what `flag` says is still so.
fn stands(m: &Member, flag: &Flag, clock: &Clock, now: u64) -> bool {
    let [heard, since, at] = [m.heard, m.since, flag.at].map(|t| clock.real(t, now));
    match flag.rule {
        // The sign that takes it ends it (`end_untaken`), or the end of that task: the mark is
        // no witness, for another can take its place, and a notice and a task share it
        Rule::Untaken => flag.task.as_ref().is_none_or(|id| m.task.as_ref().is_some_and(|(open, _)| open == id)),
        // A task that failed is not read anywhere: a sign of the session ends it, or its next work
        Rule::Uncertain if flag.task.is_some() => heard <= at && !(m.working && since > at),
        Rule::Uncertain => m.unread,
        Rule::Held => m.undelivered.is_some(),
        Rule::LostStop => m.working && m.possible_stop == Some(flag.since),
        Rule::Silent => m.working && m.since == flag.since && heard <= at,
        Rule::IdleOwing => owes(m) == Some(flag.since),
        Rule::WaitLate | Rule::LostMember | Rule::Outdated => false,
    }
}

/// Since when it owes, as recorded: the flag is known by it.
fn owes(m: &Member) -> Option<u64> {
    let (_, since) = m.task.as_ref().filter(|_| m.idle && !m.waits && !m.asks)?;
    Some(m.since.max(*since))
}

/// The flags of a session after this pass. The ones that stay keep their
/// place, so equal lists are nothing to write down.
pub fn judge(m: &Member, flags: &[Flag], spans: Spans, clock: &Clock, now: u64) -> Vec<Flag> {
    let mut all: Vec<Flag> = flags.iter().filter(|f| stands(m, f, clock, now)).cloned().collect();
    let mut raise = |rule: Rule, since: u64, task: Option<String>, owed: bool| {
        // A notice and a task can both lie there, and not the same session is told of them
        if !all.iter().any(|f| f.rule == rule && (rule != Rule::Untaken || f.since == since)) {
            all.push(Flag { rule, since, at: now, task, owed });
        }
    };
    let over = |since: u64, span: u64| clock.spent(since, now) >= span;
    let later = |a: u64, b: u64| clock.real(a, now).max(clock.real(b, now));
    for e in m.entered.iter().filter(|e| !e.told && over(e.since, spans.untaken)) {
        raise(Rule::Untaken, e.since, e.task.clone(), true);
    }
    // Read meanwhile, a notice has nothing more to say
    if let Some((since, task)) = m.uncertain.as_ref().filter(|(_, task)| task.is_some() || m.unread) {
        // The assigner is told of the failed task as of any
        raise(Rule::Uncertain, *since, task.clone(), task.is_none());
    }
    if let Some(since) = m.undelivered.filter(|since| over(*since, HELD_MS)) {
        // The supervisor is told where only the operator can end it (`tell_held`)
        raise(Rule::Held, since, None, false);
    }
    // A file can raise a flag only. No inbox message or typing.
    if let Some(at) = m.possible_stop.filter(|_| m.working) {
        raise(Rule::LostStop, at, None, false);
    }
    // Also after a report that asks: it went on working, and can hang
    if m.working && m.hooks && over(later(m.since, m.heard), spans.silent) {
        raise(Rule::Silent, m.since, None, true);
    }
    if let Some(since) = owes(m).filter(|_| over(later(m.since, m.task.as_ref().map_or(0, |(_, at)| *at)), OWING_MS)) {
        raise(Rule::IdleOwing, since, m.task.as_ref().map(|(id, _)| id.clone()), true);
    }
    all
}

/// What the operator reads of a session's flags: each rule once.
pub fn said(flags: &[Flag]) -> Vec<(u64, &'static str)> {
    let first = |(i, f): &(usize, &Flag)| !flags[..*i].iter().any(|g| g.rule == f.rule);
    flags.iter().enumerate().filter(first).map(|(_, f)| (f.since, f.rule.says())).collect()
}

/// Who is to be told now that a wait is late: 1 the supervisor, 2 the
/// operator, as long again after it. The holder set this time itself, so a
/// Mac that slept does not move it.
pub fn late(w: &Wait, now: u64) -> Option<u8> {
    match (w.cleared, w.escalated) {
        (0, 0) => (w.expect_by <= now).then_some(1),
        (0, 1) => (now.saturating_sub(w.escalated_at) >= w.expect_by.saturating_sub(w.created).max(MIN_ESCALATION_MS)).then_some(2),
        _ => None,
    }
}

/// Another message or banner because of this member: `acts` holds the times
/// of the last hour's. False: it has to wait.
pub fn may_act(acts: &mut Vec<u64>, clock: &Clock, now: u64) -> bool {
    acts.retain(|at| now.saturating_sub(clock.real(*at, now)) < HOUR_MS);
    let may = acts.len() < ACTS_PER_HOUR;
    if may {
        acts.push(now);
    }
    may
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPANS: Spans = Spans { untaken: 300_000, silent: 1_800_000 };
    const T: u64 = 100_000_000;

    fn rules(m: &Member, now: u64) -> Vec<(Rule, u64, bool)> {
        judge(m, &[], SPANS, &Clock::default(), now).into_iter().map(|f| (f.rule, f.since, f.owed)).collect()
    }

    /// Raised at `after` and not before, once, and over with `ended`.
    fn case(m: &Member, after: u64, (rule, owed): (Rule, bool), ended: &[Member]) {
        assert_eq!(rules(m, T + after - 1), [], "{rule:?} too early");
        let flags = judge(m, &[], SPANS, &Clock::default(), T + after);
        assert_eq!(flags.iter().map(|f| (f.rule, f.since, f.at, f.owed)).collect::<Vec<_>>(), [(rule, T, T + after, owed)]);
        for later in [1, 3_600_000, 90_000_000] {
            assert_eq!(judge(m, &flags, SPANS, &Clock::default(), T + after + later), flags, "{rule:?} fires twice");
        }
        for m in ended {
            assert_eq!(judge(m, &flags, SPANS, &Clock::default(), T + after + 1), [], "{rule:?} outlives {m:?}");
        }
    }

    #[test]
    fn untaken() {
        let entered = |task: Option<&str>| vec![Entered { since: T, task: task.map(str::to_owned), told: false }];
        let idle = Member { idle: true, since: T, task: Some(("t1".into(), T)), waits: true, ..Member::default() };
        for task in [None, Some("t1")] {
            let m = Member { entered: entered(task), ..idle.clone() };
            case(&m, 300_000, (Rule::Untaken, true), &[]);
        }
        // Two deliveries are two flags, each with its own message, and one line for the operator
        let both = Member { entered: vec![Entered { since: T, ..Entered::default() }, Entered { since: T + 5, task: Some("t1".into()), told: false }], ..idle.clone() };
        let flags = judge(&both, &[], SPANS, &Clock::default(), T + 400_000);
        assert_eq!(flags.iter().map(|f| (f.task.as_deref(), f.owed)).collect::<Vec<_>>(), [(None, true), (Some("t1"), true)]);
        assert_eq!(said(&flags), [(T, Rule::Untaken.says())]);
        // The later one also when the first one's flag stands already
        assert_eq!(judge(&both, &flags[..1], SPANS, &Clock::default(), T + 400_000), flags);
        // A mark took the entry's place, and the flag stands until something takes what was entered
        assert_eq!(judge(&idle, &flags, SPANS, &Clock::default(), T + 400_001), flags);
        // The task ended in some other way: nobody has to take it
        assert_eq!(judge(&Member { task: None, ..idle.clone() }, &flags, SPANS, &Clock::default(), T + 400_002), flags[..1]);
        // Told behind another mark by an earlier build: no news
        let told = Member { entered: vec![Entered { since: T, told: true, ..Entered::default() }], ..idle };
        assert_eq!(rules(&told, T + 400_000), []);
    }

    #[test]
    fn uncertain() {
        let notice = Member { uncertain: Some((T, None)), unread: true, ..Member::default() };
        let flags = judge(&notice, &[], SPANS, &Clock::default(), T + 30_000);
        assert_eq!(flags.iter().map(|f| (f.rule, f.owed)).collect::<Vec<_>>(), [(Rule::Uncertain, true)]);
        let unread = Member { unread: true, ..Member::default() };
        assert_eq!(judge(&unread, &flags, SPANS, &Clock::default(), T + 90_000), flags);
        assert_eq!(judge(&Member::default(), &flags, SPANS, &Clock::default(), T + 90_000), []);
        // Its messages were read before anybody could be told
        assert_eq!(rules(&Member { unread: false, ..notice.clone() }, T + 30_000), []);
        // A task's assigner hears that it failed: the flag sends nothing
        let task = Member { uncertain: Some((T, Some("t1".into()))), ..Member::default() };
        let flags = judge(&task, &[], SPANS, &Clock::default(), T + 30_000);
        assert_eq!(flags.iter().map(|f| (f.rule, f.owed)).collect::<Vec<_>>(), [(Rule::Uncertain, false)]);
        assert_eq!(judge(&Member::default(), &flags, SPANS, &Clock::default(), T + 90_000), flags);
        let heard = Member { heard: T + 60_000, ..Member::default() };
        assert_eq!(judge(&heard, &flags, SPANS, &Clock::default(), T + 90_000), []);
        // An agent without hooks: its next work is the sign
        for (since, stands) in [(T, 1), (T + 60_000, 0)] {
            let works = Member { working: true, since, ..Member::default() };
            assert_eq!(judge(&works, &flags, SPANS, &Clock::default(), T + 90_000).len(), stands);
        }
    }

    #[test]
    fn held() {
        let m = Member { idle: true, since: T, undelivered: Some(T), ..Member::default() };
        case(&m, HELD_MS, (Rule::Held, false), &[Member { undelivered: None, ..m.clone() }]);
        // Also at a prompt, which it does not touch
        let prompt = Member { idle: false, asks: true, ..m };
        case(&prompt, HELD_MS, (Rule::Held, false), &[]);
    }

    #[test]
    fn silent() {
        let m = Member { working: true, hooks: true, since: T, ..Member::default() };
        let ended = [Member { working: false, idle: true, ..m.clone() }, Member { heard: T + 1_800_001, ..m.clone() }, Member { since: T + 1_800_001, ..m.clone() }];
        case(&m, 1_800_000, (Rule::Silent, true), &ended);
        // Each sign of it, or of one below it, starts the time again
        assert_eq!(rules(&Member { heard: T + 600_000, ..m.clone() }, T + 2_399_999), []);
        assert_eq!(rules(&Member { heard: T + 600_000, ..m.clone() }, T + 2_400_000), [(Rule::Silent, T, true)]);
        assert_eq!(rules(&Member { hooks: false, ..m }, T + 90_000_000), []);
    }

    #[test]
    fn idle_owing() {
        let m = Member { idle: true, since: T, task: Some(("t1".into(), T - 9)), ..Member::default() };
        let waits = Member { waits: true, ..m.clone() };
        let asks = Member { asks: true, ..m.clone() };
        let works = Member { idle: false, working: true, ..m.clone() };
        let done = Member { task: None, ..m.clone() };
        case(&m, OWING_MS, (Rule::IdleOwing, true), &[waits.clone(), asks.clone(), works, done]);
        for never in [waits, asks] {
            assert_eq!(rules(&never, T + 90_000_000), [], "{never:?}");
        }
    }

    #[test]
    fn a_wait_is_late_for_the_supervisor_and_then_for_the_operator() {
        let w = Wait { created: T, expect_by: T + 600_000, ..Wait::default() };
        assert_eq!([599_999, 600_000].map(|after| late(&w, T + after)), [None, Some(1)]);
        let told = Wait { escalated: 1, escalated_at: T + 700_000, ..w.clone() };
        assert_eq!([1_299_999, 1_300_000].map(|after| late(&told, T + after)), [None, Some(2)]);
        // At least five minutes, however short the wait was
        let short = Wait { expect_by: T + 1, ..told.clone() };
        assert_eq!([999_999, 1_000_000].map(|after| late(&short, T + after)), [None, Some(2)]);
        for over in [Wait { escalated: 2, ..told }, Wait { cleared: T + 1, ..w }] {
            assert_eq!(late(&over, T + 90_000_000), None);
        }
    }

    #[test]
    fn a_time_the_loop_stood_still_is_nobodys() {
        let mut clock = Clock::begin(T);
        assert!(!clock.pass(T + STOOD_MS));
        assert!(clock.pass(T + 8 * HOUR_MS));
        assert!(!clock.pass(T + 8 * HOUR_MS + 3_000));
        let now = T + 8 * HOUR_MS + 3_000;
        // Before the sleep, in it, after it, and before the service ran
        assert_eq!(clock.spent(T, now), STOOD_MS + 3_000);
        assert_eq!(clock.spent(T + HOUR_MS, now), 3_000);
        assert_eq!(clock.spent(now - 1_000, now), 1_000);
        assert_eq!(clock.spent(1, now), STOOD_MS + 3_000);
        let m = Member { idle: true, since: T, task: Some(("t1".into(), T)), ..Member::default() };
        assert_eq!(judge(&m, &[], SPANS, &clock, now), []);
        assert_eq!(judge(&m, &[], SPANS, &clock, now + OWING_MS).len(), 1);
    }

    #[test]
    fn a_clock_that_is_set_back_stops_no_deadline() {
        let mut clock = Clock::begin(T);
        clock.pass(T + 3_000);
        let now = T - HOUR_MS;
        assert!(!clock.pass(now));
        // From before it was set back, and after
        for since in [T - 1_000, T + 3_000, now] {
            assert_eq!(clock.spent(since, now + OWING_MS), OWING_MS, "{since}");
        }
        // What came in during this very pass is new, not old
        assert_eq!(clock.spent(now + OWING_MS + 5, now + OWING_MS), 0);
        // The service began after it was set back
        assert_eq!(Clock::begin(now).spent(T, now + OWING_MS), OWING_MS);
    }

    /// A clock at T that was set back by `by`, and its new time.
    fn set_back(by: u64) -> (Clock, u64) {
        let mut clock = Clock::begin(T - 9 * HOUR_MS);
        clock.last = T;
        assert!(!clock.pass(T - by));
        (clock, T - by)
    }

    #[test]
    fn after_the_clock_is_set_back_each_sign_still_counts() {
        let (clock, back) = set_back(3 * HOUR_MS);
        let silent = |heard: u64, flags: &[Flag], now: u64| judge(&Member { working: true, hooks: true, since: T - 5_000, heard, ..Member::default() }, flags, SPANS, &clock, now);
        // At work since before, and heard a moment ago
        let now = back + HOUR_MS;
        assert_eq!(silent(now - 1_000, &[], now), []);
        assert_eq!(silent(back + 1_000, &[], now).len(), 1);
        // A flag from before ends with the next sign, and not without one
        let flag = Flag { rule: Rule::Silent, since: T - 5_000, at: T, task: None, owed: false };
        assert_eq!(silent(T - 2_000, std::slice::from_ref(&flag), back + 9_000), std::slice::from_ref(&flag));
        assert_eq!(silent(back + 3_000, &[flag], back + 9_000), []);
        // Idle since after it, with a task from before it
        let owes = Member { idle: true, since: now, task: Some(("t1".into(), T - 5_000)), ..Member::default() };
        assert_eq!([OWING_MS - 1, OWING_MS].map(|after| judge(&owes, &[], SPANS, &clock, now + after).len()), [0, 1]);
    }

    #[test]
    fn a_small_step_back_after_a_sleep_leaves_the_sleep_out() {
        let mut clock = Clock::begin(T);
        assert!(clock.pass(T + 8 * HOUR_MS));
        let now = T + 8 * HOUR_MS - 2_000;
        assert!(!clock.pass(now));
        assert_eq!(clock.spent(T, now + 3_000), 3_000);
        assert_eq!(clock.spent(now, now + 3_000), 3_000);
        // Set back to before it: nothing is left of it
        clock.pass(T - 1_000);
        assert_eq!(clock.spent(T - 1_000, T + 4_000), 5_000);
        // Two that end ahead of the new time are not counted twice
        let mut clock = Clock::begin(T);
        for at in [10, 12, 20] {
            clock.pass(T + at * 60_000);
        }
        clock.pass(T + 15 * 60_000);
        assert_eq!(clock.spent(T, T + 16 * 60_000), 60_000);
    }

    #[test]
    fn four_acts_an_hour_and_the_next_waits() {
        let mut acts = Vec::new();
        let clock = Clock::default();
        assert!((0..4).all(|n| may_act(&mut acts, &clock, T + n)));
        assert!(!may_act(&mut acts, &clock, T + 10));
        assert!(!may_act(&mut acts, &clock, T + HOUR_MS - 1));
        assert!(may_act(&mut acts, &clock, T + HOUR_MS));
        assert!(!may_act(&mut acts, &clock, T + HOUR_MS));
        // The clock is set back: they count for an hour from there, not until their own time comes again
        let (clock, back) = set_back(3 * HOUR_MS);
        let mut acts = vec![T; 4];
        assert!(!may_act(&mut acts, &clock, back + HOUR_MS - 1));
        assert!(may_act(&mut acts, &clock, back + HOUR_MS));
    }
}
