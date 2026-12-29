//! The watchdog's hands (D20, MCR-726). `tracker/watchdog.rs` judges; here the
//! store says what it knows of a session, and what was judged becomes a flag
//! on it and a message in an inbox. Nothing here writes to a terminal, ends a
//! session or answers a prompt: `nudge` announces the message, with its own
//! rules, in the session that receives it.
use super::*;
use crate::tracker::watchdog::{judge, may_act, Clock, Entered, Flag, Member, Rule, Spans, OWING_MS};
use crate::tracker::Change;

pub(super) const SILENT_DEFAULT_S: u64 = 1800;
pub(super) const SILENT_RANGE_S: std::ops::RangeInclusive<u64> = 600..=14_400;
/// A session that ends this long after its end was asked for ended by itself
const END_ASKED_MS: u64 = 5 * 60_000;

/// A flag that this build cannot read costs the flag, never the session.
pub(super) fn lenient_flags<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Flag>, D::Error> {
    let all = Value::deserialize(d)?;
    Ok(all.as_array().into_iter().flatten().filter_map(|f| Flag::deserialize(f).ok()).collect())
}

pub(super) fn lenient_acts<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

impl Store {
    pub(super) fn ending(&self, id: &str) -> bool {
        let now = now_ms();
        self.sessions.get(id).is_some_and(|t| t.state != ENDED && t.end_asked.is_some_and(|at| now.saturating_sub(self.clock.real(at, now)) < END_ASKED_MS))
    }

    pub(super) fn silent_ms(&self) -> u64 {
        let seconds = if self.silent_seconds == 0 { SILENT_DEFAULT_S } else { self.silent_seconds };
        seconds.clamp(*SILENT_RANGE_S.start(), *SILENT_RANGE_S.end()) * 1000
    }

    /// Also while it restarts: its messages go over to its new id.
    pub(super) fn lives(&self, id: &str) -> bool {
        self.restarting.contains(id) || self.sessions.get(id).is_some_and(|t| t.state != ENDED)
    }

    /// What the rules get to know of a session.
    fn member(&self, id: &str, t: &Tracked, unsure: &[String], now: u64) -> Member {
        let real = |at: u64| self.clock.real(at, now);
        let of_task = |what: &str| (what == "task").then(|| self.tasks.values().find(|x| x.session == id && x.state == "working")).flatten();
        let mail = || self.messages.values().filter(|m| m.to == id && m.read == 0);
        let tasks = || self.tasks.values().filter(|x| x.session == id);
        // Since when it could take something. A session at work takes nothing, and of one without
        // hooks nobody can say that it does not work: there what holds it is the only witness
        let could = match t.state.as_str() {
            "idle" | "waiting" | "starting" => Some(real(t.since)),
            "working" => None,
            _ => t.draft.then_some(t.typed).into_iter().chain(prompt_mark(t).map(|a| a.since)).map(real).min(),
        };
        let undelivered = mail().filter(|m| !m.notified).map(|m| m.created).chain(tasks().filter(|x| x.state == "queued").map(|x| x.created)).min();
        let below = if t.state == "working" { self.below(id) } else { BTreeSet::new() };
        let tells = |a: &Attention| !untaken_mark(a) && a.kind != "notification";
        Member {
            possible_stop: t.lost_stop(now).map(|(_, at)| at),
            working: t.state == "working" && t.attempt.is_none() && prompt_mark(t).is_none(),
            idle: t.state == "idle",
            since: t.since,
            // A Codex that only notifies says nothing until its turn ends (`awaits_sign`)
            hooks: t.hooked && adapter(&t.profile).is_agent() && (adapter(&t.profile).reports_from_start() || t.own_hooks),
            heard: below.iter().filter_map(|b| self.sessions.get(b)).map(|b| b.heard_at).fold(t.heard_at, u64::max),
            asks: t.attention.as_ref().is_some_and(tells) || self.open_report(id).is_some(),
            entered: t.awaits.iter().map(|a| Entered { since: a.since, task: of_task(&a.what).map(|x| x.id.clone()), told: a.told }).collect(),
            uncertain: t.attempt.as_ref().filter(|_| unsure.iter().any(|u| u == id)).and_then(|a| match of_task(&a.what) {
                // Its assigner is told that it failed
                Some(task) if !task.by.is_empty() => None,
                task => Some((a.at, task.map(|x| x.id.clone()))),
            }),
            unread: mail().next().is_some(),
            undelivered: undelivered.zip(could).map(|(created, could)| real(created).max(could)),
            task: tasks().find(|x| x.state == "working").map(|x| (x.id.clone(), x.started)),
            // It is woken when a task it gave ends, and when its question is answered
            waits: !self.open_waits(id).is_empty() || self.tasks.values().any(|x| x.by == id && x.open()) || !self.awaiting(id).is_empty(),
        }
    }

    /// Who hears of a flag, and the fixed words: ids, and nothing an agent wrote.
    fn word_of(&self, id: &str, flag: &Flag) -> Option<(String, String)> {
        let t = self.sessions.get(id)?;
        let assigner = || flag.task.as_ref().and_then(|x| self.tasks.get(x)).map(|x| x.by.clone()).filter(|by| !by.is_empty());
        let task = flag.task.as_deref().unwrap_or_default();
        let (to, text) = match (flag.rule, &flag.task) {
            (Rule::Untaken, Some(_)) => (assigner(), format!("Task {task} was entered in the session mcr:{id}, which has not taken it. The operator was told. Nothing is typed there again: look at the session.")),
            (Rule::Untaken, None) => (listener(t), format!("A message notice was entered in the session mcr:{id}, which has not taken it: its messages wait in its inbox. The operator was told. Nothing is typed there again: look at the session.")),
            (Rule::Uncertain, None) => (listener(t), format!("It is not known whether a message notice was typed in the session mcr:{id}. Its messages wait unread in its inbox, and no notice of them is typed again: look at the session.")),
            (Rule::Silent, _) => {
                let advice = if t.unit_run.is_some() {
                    " The unit manages this member. Check its run status and final handoff with the unit tool."
                } else if adapter(&t.profile).id() == "claude" {
                    " For a possible lost Stop, review the result and use executor_end with check_lost_stop."
                } else {
                    ""
                };
                (listener(t), format!("The session mcr:{id} has worked for more than {} minutes with no sign of it. It may be stuck, or in one long tool call. Check terminal_read and supervision_status. Use task_cancel for your queued tasks.{advice}", self.silent_ms() / 60_000))
            }
            (Rule::IdleOwing, _) => (listener(t), format!("The session mcr:{id} has been idle for more than {} minutes with task {task} not finished, and it registered no wait: look at the session.", OWING_MS / 60_000)),
            _ => return None,
        };
        to.filter(|to| to != id && self.lives(to)).map(|to| (to, text))
    }

    /// The sessions whose flags changed, and those with a message that can go
    /// now, with their flags as they are to be.
    fn flags_now(&self, now: u64) -> Vec<(String, Vec<Flag>)> {
        let spans = Spans { untaken: self.turn_wait_ms(), silent: self.silent_ms() };
        let unsure = self.unsure_over(now);
        let live = self.sessions.iter().filter(|(id, t)| t.state != ENDED && !self.restarting.contains(*id));
        live.filter_map(|(id, t)| {
            let flags = judge(&self.member(id, t, &unsure, now), &t.flags, spans, &self.clock, now);
            let goes = flags.iter().any(|f| f.owed) && self.can_act(id, now);
            (goes || flags != t.flags).then(|| (id.clone(), flags))
        })
        .collect()
    }

    /// Puts the flags on, and posts what they owe as far as the hour allows.
    /// Returns the receivers. The flag and its message are one write of the
    /// state file, so a service that ends here sends it once or not at all.
    fn flag(&mut self, now: u64) -> BTreeSet<String> {
        let mut told = BTreeSet::new();
        for (id, mut flags) in self.flags_now(now) {
            for flag in flags.iter_mut().filter(|f| f.owed) {
                let word = self.word_of(&id, flag);
                if let Some((to, text)) = word {
                    if !self.act(&id, now) {
                        continue;
                    }
                    self.tell_judged(&id, flag.rule, &to, text);
                    told.insert(to);
                }
                flag.owed = false;
            }
            if let Some(t) = self.sessions.get_mut(&id) {
                t.flags = flags;
            }
        }
        told
    }

    /// The same, asked before the state file is written for it.
    pub(super) fn can_act(&self, id: &str, now: u64) -> bool {
        self.sessions.get(id).is_none_or(|t| may_act(&mut t.acts.clone(), &self.clock, now))
    }

    /// Whether this session may cause one more message or banner this hour.
    pub(super) fn act(&mut self, id: &str, now: u64) -> bool {
        self.sessions.get_mut(id).is_none_or(|t| may_act(&mut t.acts, &self.clock, now))
    }

    /// Posts a rule's message about `id`, and has the journal say why.
    pub(super) fn tell_judged(&mut self, id: &str, rule: Rule, to: &str, text: String) {
        let sent = self.post(Message { to: to.into(), text, ..Message::default() });
        self.judged(id, rule, Some(&sent));
    }

    pub(super) fn judged(&mut self, id: &str, rule: Rule, sent: Option<&Message>) {
        let change = Change::Judged { rule, at: now_ms(), to: sent.map(|m| m.to.clone()), message: sent.map(|m| m.id.clone()) };
        self.remarks.push((id.to_owned(), change));
    }

    /// `id` ends now and nobody asked for it, or it could not be restarted
    /// (`how`): who registered a wait on it is told (MCR-517). Not about a
    /// task of theirs, which `tell_assigners` says
    /// failed, nor about a validator to its lead (`tell_lost_validators`).
    pub(super) fn lost(&mut self, id: &str, how: &str) {
        let now = now_ms();
        let Some(t) = self.sessions.get(id) else { return };
        if self.restarting.contains(id) || t.end_asked.is_some_and(|at| now.saturating_sub(self.clock.real(at, now)) < END_ASKED_MS) {
            return;
        }
        let names = |on: &str| {
            let on = on.trim();
            let on = on.strip_prefix("mcr:").unwrap_or(on);
            on == id || t.former_ids.iter().any(|f| f == on)
        };
        let run = t.unit_run.as_ref().filter(|_| t.unit_member.as_deref() == Some("validator"));
        let leads = |h: &Tracked| h.unit_run.as_ref() == run && h.unit_member.as_deref() == Some("supervisor");
        let knows = |who: &str| {
            self.tasks.values().any(|x| x.session == id && x.by == who && !x.told) || (run.is_some() && self.sessions.get(who).is_some_and(leads))
        };
        // One message to a session, however many waits it has
        let waits: BTreeMap<String, String> =
            self.waits.values().filter(|w| w.cleared == 0 && w.session != id && names(&w.reference) && self.lives(&w.session) && !knows(&w.session)).map(|w| (w.session.clone(), w.id.clone())).collect();
        for (holder, wait) in waits {
            self.tell_judged(id, Rule::LostMember, &holder, format!("The session mcr:{id} {how}. Your wait {wait} is on it and stays open: look at what it left, then end the wait with wait_clear."));
        }
    }
}

impl Harness {
    /// One look of the watchdog at each live session. `now` is the pass's:
    /// what comes due later in the pass waits for the next, or `judge_attempts`
    /// and `check_notices` would take it before it was flagged.
    pub(super) fn raise_flags(&self, now: u64) {
        if lock(&self.store).flags_now(now).is_empty() {
            return;
        }
        for to in self.update(|s| s.flag(now)) {
            self.nudge(&to);
        }
    }

    /// The service's loop begins. The clock may have been set back since the
    /// service before this one.
    pub(super) fn begin(&self, now: u64) {
        lock(&self.store).clock = Clock::begin(now);
        self.cut_times(now);
    }

    /// One turn of that loop begins: whether it stood still (`Clock::pass`).
    pub(super) fn pass(&self, now: u64) -> bool {
        let back = lock(&self.store).clock.is_back(now);
        if back {
            self.cut_times(now);
        }
        lock(&self.store).clock.pass(now)
    }

    /// Cuts times ahead of a clock that was set back to its new time: they
    /// would look new when it gets to them again, and one hang would be told
    /// twice (MCR-770). Only times that say how long ago something was: one
    /// that something is known by is left as it is.
    fn cut_times(&self, now: u64) {
        self.update(|s| {
            for t in s.sessions.values_mut() {
                t.heard_at = t.heard_at.min(now);
                t.end_asked = t.end_asked.map(|at| at.min(now));
                t.acts.iter_mut().for_each(|at| *at = (*at).min(now));
            }
        });
    }

    /// Hangs a session up because an agent, or the harness for a finished
    /// unit, asked for its end: said before the signal, which may end it at once.
    pub(super) fn hang_up(&self, id: &str) -> Result<Value, String> {
        self.hang_up_checked(id, |_| Ok(()))
    }

    /// Check the review and reserve the end in one write. Never wait for the runner under the store lock.
    pub(super) fn hang_up_checked(&self, id: &str, check: impl FnOnce(&mut Store) -> Result<(), String>) -> Result<Value, String> {
        self.update(|s| {
            check(s)?;
            if let Some(t) = s.sessions.get_mut(id) {
                t.end_asked = Some(now_ms());
            }
            Ok::<_, String>(())
        })?;
        self.runner(json!({"op": "signal", "id": id, "signal": "HUP"})).inspect_err(|_| {
            self.update(|s| {
                if let Some(t) = s.sessions.get_mut(id) {
                    t.end_asked = None;
                    t.closing_lost_stop = false;
                }
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::Tracker;

    const MIN: u64 = 60_000;
    const HOUR: u64 = 60 * MIN;

    fn agent(state: &str, supervisor: Option<&str>) -> Tracked {
        Tracked { profile: "claude".into(), state: state.into(), hooked: true, launched: 1, supervisor: supervisor.map(str::to_owned), since: now_ms(), ..Tracked::default() }
    }

    /// `lead`, idle, with the executor `ex`; what is typed anywhere is kept in `typed`
    fn rig(ex: Tracked) -> (tempfile::TempDir, Harness) {
        let dir = tempfile::tempdir().unwrap();
        let h = Harness::open(dir.path());
        h.track(Tracker::open(dir.path()));
        *lock(&h.typed) = Some(Vec::new());
        h.update(|s| {
            s.sessions.insert("lead".into(), agent("idle", None));
            s.sessions.insert("ex".into(), ex);
        });
        (dir, h)
    }

    fn rules(h: &Harness, id: &str) -> Vec<(Rule, bool)> {
        lock(&h.store).sessions[id].flags.iter().map(|f| (f.rule, f.owed)).collect()
    }

    fn inbox(h: &Harness, id: &str) -> Vec<String> {
        lock(&h.store).messages.values().filter(|m| m.to == id).map(|m| m.text.clone()).collect()
    }

    fn working_task(by: &str, started: u64) -> Task {
        Task { id: "t1".into(), session: "ex".into(), by: by.into(), text: "the secret words of a task".into(), state: "working".into(), created: started, started, ..Task::default() }
    }

    #[test]
    fn a_session_that_shows_no_sign_is_flagged_and_its_supervisor_told_once() {
        let (_dir, h) = rig(Tracked { since: now_ms() - 31 * MIN, ..agent("working", Some("lead")) });
        for _ in 0..3 {
            h.raise_flags(now_ms());
        }
        assert_eq!(rules(&h, "ex"), [(Rule::Silent, false)]);
        let told = inbox(&h, "lead");
        assert!(told.len() == 1 && told[0].contains("mcr:ex") && told[0].contains("30 minutes"), "{told:?}");
        assert_eq!(inbox(&h, "ex"), Vec::<String>::new());
        // Nothing to say is nothing to write: every write is the whole state file
        assert!(lock(&h.store).flags_now(now_ms()).is_empty());
        // A sign of it, and the flag is gone
        lock(&h.store).sessions.get_mut("ex").unwrap().heard_at = now_ms() + 1;
        h.raise_flags(now_ms());
        assert_eq!(rules(&h, "ex"), []);
    }

    #[test]
    fn a_silent_unit_member_needs_unit_review() {
        let (_dir, h) = rig(Tracked { unit_run: Some("a".repeat(32)), since: now_ms() - 31 * MIN, ..agent("working", Some("lead")) });
        h.raise_flags(now_ms());
        let told = inbox(&h, "lead");
        assert!(told[0].contains("unit tool") && !told[0].contains("check_lost_stop"));
    }

    /// Codex with its default settings says nothing before its turn ends.
    #[test]
    fn a_codex_that_only_notifies_is_not_taken_for_silent() {
        for own_hooks in [false, true] {
            let (_dir, h) = rig(Tracked { profile: "codex".into(), own_hooks, since: now_ms() - 31 * MIN, ..agent("working", Some("lead")) });
            h.raise_flags(now_ms());
            assert_eq!((rules(&h, "ex").len(), inbox(&h, "lead").len()), if own_hooks { (1, 1) } else { (0, 0) });
        }
    }

    /// What comes due while a pass runs is judged in the next one.
    #[test]
    fn a_notice_is_flagged_before_its_mark_is_made() {
        let (_dir, h) = rig(agent("idle", Some("lead")));
        let now = now_ms();
        let wait = lock(&h.store).turn_wait_ms();
        h.update(|s| arm(s.sessions.get_mut("ex").unwrap(), "notice", now - wait + 1));
        for (at, flags) in [(now, 0), (now + 1, 1)] {
            h.raise_flags(at);
            h.check_notices(at);
            assert_eq!((rules(&h, "ex").len(), lock(&h.store).sessions["ex"].attention.is_some()), (flags, flags == 1));
        }
        assert_eq!(inbox(&h, "lead").len(), 1);
    }

    #[test]
    fn work_below_a_session_is_a_sign_of_it() {
        let (_dir, h) = rig(Tracked { heard_at: now_ms(), ..agent("working", Some("lead")) });
        h.update(|s| {
            let t = s.sessions.get_mut("lead").unwrap();
            (t.state, t.since) = ("working".into(), now_ms() - 2 * HOUR);
        });
        h.raise_flags(now_ms());
        assert_eq!(rules(&h, "lead"), []);
        lock(&h.store).sessions.get_mut("ex").unwrap().heard_at = now_ms() - 31 * MIN;
        h.raise_flags(now_ms());
        // Nobody supervises it: the operator reads the flag, and no message is owed
        assert_eq!(rules(&h, "lead"), [(Rule::Silent, false)]);
        assert!(lock(&h.store).messages.is_empty());
    }

    #[test]
    fn an_idle_session_that_owes_a_task_and_waits_for_nothing_is_flagged() {
        let (_dir, h) = rig(Tracked { since: now_ms() - 6 * MIN, ..agent("idle", Some("lead")) });
        h.update(|s| {
            s.tasks.insert("t1".into(), working_task("lead", now_ms() - 9 * MIN));
            s.waits.insert("w".into(), Wait { id: "w".into(), session: "ex".into(), expect_by: u64::MAX, ..Wait::default() });
        });
        h.raise_flags(now_ms());
        assert_eq!(rules(&h, "ex"), []);
        h.update(|s| s.waits.get_mut("w").unwrap().cleared = 1);
        h.raise_flags(now_ms());
        assert_eq!(rules(&h, "ex"), [(Rule::IdleOwing, false)]);
        let told = inbox(&h, "lead");
        // Ids, and nothing that an agent wrote
        assert!(told.len() == 1 && told[0].contains("task t1") && !told[0].contains("secret words"), "{told:?}");
        // `lead` waits for that task: its own idleness is no flag
        h.update(|s| s.tasks.insert("t2".into(), Task { id: "t2".into(), session: "lead".into(), ..working_task("", 1) }));
        h.update(|s| s.sessions.get_mut("lead").unwrap().since = 1);
        h.raise_flags(now_ms());
        assert_eq!(rules(&h, "lead"), []);
    }

    #[test]
    fn what_was_entered_and_not_taken_is_told_to_the_assigner_or_the_supervisor() {
        for what in ["task", "notice"] {
            let (_dir, h) = rig(agent("idle", Some("lead")));
            h.update(|s| {
                s.sessions.insert("boss".into(), agent("idle", None));
                s.tasks.insert("t1".into(), working_task("boss", now_ms()));
                arm(s.sessions.get_mut("ex").unwrap(), what, now_ms() - 6 * MIN);
            });
            h.raise_flags(now_ms());
            assert_eq!(rules(&h, "ex"), [(Rule::Untaken, false)], "{what}");
            let told = [inbox(&h, "boss").len(), inbox(&h, "lead").len()];
            assert_eq!(told, if what == "task" { [1, 0] } else { [0, 1] }, "{what}");
        }
    }

    /// D6, MCR-85: a flag types nothing where it is raised, whatever stands there.
    #[test]
    fn at_a_prompt_or_an_unsent_line_there_is_a_flag_and_nothing_typed() {
        let asks = Attention { kind: "permission".into(), text: "Run it?".into(), since: 1, ..Attention::default() };
        for ex in [Tracked { attention: Some(asks), since: 1, ..agent("waiting", Some("lead")) }, Tracked { draft: true, since: 1, ..agent("idle", Some("lead")) }] {
            let (_dir, h) = rig(ex);
            h.update(|s| {
                s.messages.insert("m".into(), Message { id: "m".into(), to: "ex".into(), created: now_ms() - 2 * MIN, ..Message::default() });
            });
            let before = lock(&h.store).sessions["ex"].clone();
            h.raise_flags(now_ms());
            assert_eq!(rules(&h, "ex"), [(Rule::Held, false)]);
            let store = lock(&h.store);
            let after = &store.sessions["ex"];
            assert_eq!((&after.state, after.draft, json!(after.attention)), (&before.state, before.draft, json!(before.attention)));
            assert!(!store.messages["m"].notified && store.messages.len() == 1);
            assert_eq!(lock(&h.typed).clone().unwrap().len(), 0);
        }
    }

    #[test]
    fn a_fifth_message_in_an_hour_waits_and_is_not_lost() {
        let (_dir, h) = rig(Tracked { since: now_ms() - 31 * MIN, acts: vec![now_ms() - 59 * MIN; 4], ..agent("working", Some("lead")) });
        h.raise_flags(now_ms());
        assert_eq!((rules(&h, "ex"), inbox(&h, "lead").len()), (vec![(Rule::Silent, true)], 0));
        assert!(lock(&h.store).flags_now(now_ms()).is_empty(), "it is not written again while it waits");
        h.update(|s| s.sessions.get_mut("ex").unwrap().acts[0] = now_ms() - HOUR);
        h.raise_flags(now_ms());
        assert_eq!((rules(&h, "ex"), inbox(&h, "lead").len()), (vec![(Rule::Silent, false)], 1));
        // The same for the other rules' messages: nothing is written while they wait
        h.update(|s| {
            s.sessions.get_mut("ex").unwrap().acts = vec![now_ms(); 4];
            s.waits.insert("w".into(), Wait { id: "w".into(), session: "ex".into(), created: 1, expect_by: 2, ..Wait::default() });
        });
        h.escalate_waits();
        assert_eq!(lock(&h.store).waits["w"].escalated, 0);
    }

    #[test]
    fn who_waits_for_a_session_that_is_lost_hears_of_it() {
        let wait = |id: &str, holder: &str, on: &str| Wait { id: id.into(), session: holder.into(), reference: on.into(), expect_by: u64::MAX, ..Wait::default() };
        let lost = |change: &dyn Fn(&mut Store)| {
            let (_dir, h) = rig(Tracked { former_ids: vec!["old".into()], ..agent("working", None) });
            h.update(|s| {
                s.waits.extend([("w1".to_string(), wait("w1", "lead", "mcr:ex")), ("w2".into(), wait("w2", "lead", " old ")), ("w3".into(), wait("w3", "lead", "other"))]);
                change(s);
            });
            h.update(|s| s.end("ex"));
            inbox(&h, "lead")
        };
        // Two waits on it, under two of its ids: one message
        let told = lost(&|_| ());
        assert!(told.len() == 1 && told[0].contains("mcr:ex"), "{told:?}");
        assert_eq!(lost(&|s| s.sessions.get_mut("ex").unwrap().end_asked = Some(now_ms())).len(), 0);
        // Asked for, and it did not end: this end is another
        assert_eq!(lost(&|s| s.sessions.get_mut("ex").unwrap().end_asked = Some(now_ms() - HOUR)).len(), 1);
        assert_eq!(lost(&|s| s.restarting.extend(["ex".to_string()])).len(), 0);
        // Who waits is just being restarted: its messages go over to its new id
        assert_eq!(lost(&|s| { s.restarting.insert("lead".into()); s.sessions.get_mut("lead").unwrap().state = ENDED.into(); }).len(), 1);
        assert_eq!(lost(&|s| s.waits.values_mut().for_each(|w| w.cleared = 1)).len(), 0);
        // A unit's lead hears of its validator from `tell_lost_validators`, and nobody else does
        for (member, told) in [("supervisor", 0), ("implementer", 1)] {
            let run = |s: &mut Store| {
                for (id, member) in [("ex", "validator"), ("lead", member)] {
                    let t = s.sessions.get_mut(id).unwrap();
                    (t.unit_run, t.unit_member) = (Some("r".into()), Some(member.into()));
                }
            };
            assert_eq!(lost(&run).len(), told, "{member}");
        }
        // Its task fails, and the assigner is told of that (`tell_assigners`)
        assert_eq!(lost(&|s| s.tasks.extend([("t1".to_string(), working_task("lead", 1))])).len(), 0);
    }

    #[test]
    fn a_restart_that_fails_is_told_once_to_who_waits_for_the_session() {
        use crate::upgrade::RunnerRestart;
        // The exit was heard before the restart was given up, or only then
        for ended in [true, false] {
            let (_dir, h) = rig(agent("working", None));
            h.update(|s| {
                s.waits.insert("w".into(), Wait { id: "w".into(), session: "lead".into(), reference: "ex".into(), expect_by: u64::MAX, ..Wait::default() });
                s.restarting.insert("ex".into());
                if ended {
                    s.end("ex");
                }
            });
            assert_eq!(inbox(&h, "lead"), Vec::<String>::new());
            h.give_up("ex");
            h.give_up("ex");
            let told = inbox(&h, "lead");
            assert!(told.len() == 1 && told[0].contains("mcr:ex") && told[0].contains("wait w"), "{told:?}");
        }
    }

    /// Its message is not lost with the old process (MCR-770).
    #[test]
    fn a_supervisor_that_is_being_restarted_is_told_in_its_new_session() {
        let (_dir, h) = rig(Tracked { since: now_ms() - 31 * MIN, ..agent("working", Some("lead")) });
        h.update(|s| {
            s.restarting.insert("lead".into());
            s.end("lead");
        });
        h.raise_flags(now_ms());
        assert_eq!(rules(&h, "ex"), [(Rule::Silent, false)]);
        h.update(|s| {
            s.sessions.insert("lead2".into(), agent("idle", None));
            s.restarting.remove("lead");
            s.move_messages("lead", "lead2");
        });
        assert_eq!(inbox(&h, "lead2").len(), 1);
    }

    /// The clock reaches its old time again, where what was heard before it
    /// was set back would look like a new sign (MCR-770).
    #[test]
    fn a_session_that_hangs_is_told_of_once_also_when_the_clock_was_set_back() {
        let (_dir, h) = rig(agent("working", Some("lead")));
        let old = now_ms() + 9 * HOUR;
        h.pass(old);
        h.update(|s| {
            let t = s.sessions.get_mut("ex").unwrap();
            (t.since, t.heard_at, t.acts) = (old - MIN, old - 2_000, vec![old; 4]);
        });
        let back = old - HOUR;
        let mut raised = Vec::new();
        for now in (0..3 * 60).map(|n| back + n * MIN) {
            // Each minute in steps in which the loop does not stand still
            for step in 0..3 {
                h.pass(now + step * MIN / 3);
            }
            h.raise_flags(now + 2 * MIN / 3);
            let flags = lock(&h.store).sessions["ex"].flags.iter().map(|f| f.at).collect::<Vec<_>>();
            assert!(flags.len() <= 1);
            raised.extend(flags);
        }
        raised.dedup();
        assert_eq!(raised.len(), 1);
        // The four messages from before the step count for an hour from it
        assert_eq!(inbox(&h, "lead").len(), 1);
    }

    /// Asked for long ago, by a clock that was set back since: it does not
    /// count as asked for when the clock gets there again.
    #[test]
    fn an_end_asked_for_before_the_clock_was_set_back_is_soon_forgotten() {
        // Seen by the running service, or by the next one as it starts
        for (after, restart, told) in [(MIN, false, 0), (HOUR, false, 1), (MIN, true, 0), (HOUR, true, 1)] {
            let (_dir, h) = rig(agent("idle", None));
            let now = now_ms();
            h.pass(now + HOUR - after);
            h.update(|s| {
                s.waits.insert("w".into(), Wait { id: "w".into(), session: "lead".into(), reference: "ex".into(), expect_by: u64::MAX, ..Wait::default() });
                s.sessions.get_mut("ex").unwrap().end_asked = Some(now + HOUR - after);
            });
            if restart {
                h.begin(now - after);
            } else {
                h.pass(now - after);
            }
            h.update(|s| s.end("ex"));
            assert_eq!(inbox(&h, "lead").len(), told);
        }
    }

    /// One write: a service that stops between two would tell it again, or not at all.
    #[test]
    fn the_mark_and_the_message_of_a_held_session_are_one_write() {
        let (_dir, h) = rig(Tracked { draft: true, typed: now_ms() - 9 * MIN, since: 1, ..agent("idle", Some("lead")) });
        h.update(|s| {
            s.messages.insert("m".into(), Message { id: "m".into(), to: "ex".into(), created: now_ms() - 9 * MIN, ..Message::default() });
        });
        let before = lock(&h.store).version;
        h.tell_held();
        let store = lock(&h.store);
        assert!(store.sessions["ex"].attention.is_some());
        assert_eq!((store.version - before, store.messages.values().filter(|m| m.to == "lead").count()), (1, 1));
    }

    /// The signal did not go out: an end that comes now is one nobody asked for.
    #[test]
    fn an_end_that_could_not_be_asked_for_is_not_remembered() {
        let (_dir, h) = rig(agent("working", None));
        assert!(h.hang_up("ex").is_err());
        assert_eq!(lock(&h.store).sessions["ex"].end_asked, None);
    }

    /// A task of the operator's own: the flag is the one place that says it.
    #[test]
    fn a_task_with_no_assigner_whose_typing_is_not_known_fails_and_leaves_the_flag() {
        let (_dir, h) = rig(agent("working", Some("lead")));
        let now = now_ms();
        h.update(|s| {
            s.tasks.insert("t1".into(), working_task("", now - MIN));
            let t = s.sessions.get_mut("ex").unwrap();
            t.attempt = Attempt::new("task").map(|a| Attempt { at: now - UNSURE_MS, unsure: true, ..a });
        });
        h.raise_flags(now);
        h.judge_attempts(now);
        h.raise_flags(now);
        assert_eq!(rules(&h, "ex"), [(Rule::Uncertain, false)]);
        let store = lock(&h.store);
        assert_eq!((store.tasks["t1"].state.as_str(), store.tasks["t1"].result.as_deref()), ("failed", Some(NOT_KNOWN)));
        assert_eq!(store.messages.len(), 0);
    }

    /// The operator's mark is one, and other marks take its place: neither
    /// says whether the notice or the task was taken (MCR-770).
    #[test]
    fn an_untaken_flag_stands_until_that_very_thing_is_taken() {
        let (_dir, h) = rig(agent("idle", Some("lead")));
        let now = now_ms();
        h.update(|s| {
            s.tasks.insert("t1".into(), working_task("lead", now));
            for (what, ago) in [("task", 7), ("notice", 6)] {
                arm(s.sessions.get_mut("ex").unwrap(), what, now - ago * MIN);
            }
        });
        let flags = || lock(&h.store).sessions["ex"].flags.iter().map(|f| f.task.clone()).collect::<Vec<_>>();
        h.raise_flags(now);
        h.check_notices(now);
        assert_eq!(flags(), [Some("t1".into()), None]);
        // A prompt in place of the mark takes nothing
        let mark = lock(&h.store).sessions["ex"].attention.clone();
        assert!(mark.as_ref().is_some_and(untaken_mark));
        h.update(|s| s.sessions.get_mut("ex").unwrap().attention = Some(Attention { kind: "permission".into(), since: now, ..Attention::default() }));
        h.raise_flags(now);
        assert_eq!(flags().len(), 2);
        // The inbox is read: the notice is taken, and the task is not
        h.update(|s| {
            s.sessions.get_mut("ex").unwrap().attention = mark;
            s.take_unread("ex");
        });
        h.raise_flags(now);
        assert_eq!(flags(), [Some("t1".into())]);
        let left = lock(&h.store).sessions["ex"].flags.clone();
        h.update(|s| took(s.sessions.get_mut("ex").unwrap(), true));
        h.raise_flags(now);
        assert_eq!(flags(), []);
        // The operator's line there ends it too, also right after another and with no mark left
        h.update(|s| {
            let t = s.sessions.get_mut("ex").unwrap();
            (t.flags, t.attention, t.operator_sent) = (left, None, now_ms());
        });
        h.control(&json!({"op": "operator_input", "id": "ex", "draft": false, "one": false})).unwrap();
        assert_eq!(flags(), []);
    }

    /// Of an agent whose state is not known only what holds the message is
    /// seen, so the minute begins with that.
    #[test]
    fn an_unsent_line_holds_a_message_a_minute_before_there_is_a_flag() {
        let (_dir, h) = rig(Tracked { draft: true, typed: now_ms(), since: 1, ..agent("unknown", None) });
        h.update(|s| {
            s.messages.insert("m".into(), Message { id: "m".into(), to: "ex".into(), created: now_ms() - 9 * MIN, ..Message::default() });
        });
        h.raise_flags(now_ms());
        assert_eq!(rules(&h, "ex"), []);
        h.raise_flags(now_ms() + MIN);
        assert_eq!(rules(&h, "ex"), [(Rule::Held, false)]);
    }

    #[test]
    fn the_journal_has_each_flag_and_what_was_sent_for_it() {
        let (_dir, h) = rig(Tracked { since: now_ms() - 31 * MIN, ..agent("working", Some("lead")) });
        let track = lock(&h.store).track_of("ex").unwrap();
        let pass = || {
            assert!(h.tracker.get().unwrap().emptied());
            h.check_items(&mut Default::default());
            assert!(h.tracker.get().unwrap().emptied());
            h.tracker.get().unwrap().state(&track).items.flags.len()
        };
        h.raise_flags(now_ms());
        assert_eq!((pass(), pass()), (1, 1));
        // An executor of `lead` that ends takes its flag with it
        h.update(|s| s.sessions.get_mut("ex").unwrap().state = "idle".into());
        h.raise_flags(now_ms());
        assert_eq!((pass(), pass()), (0, 0));
        let page = h.track_history(&json!({ "track": track })).unwrap();
        let events: Vec<Value> = page["events"].as_array().unwrap().iter().map(|e| e["what"]["item"].clone()).collect();
        let of = |kind: &str| events.iter().filter(|e| e["change"] == kind).count();
        assert_eq!((of("flagged"), of("judged"), of("flagEnded")), (1, 1, 1), "{events:?}");
        let sent = lock(&h.store).messages.keys().next().unwrap().clone();
        let judged = events.iter().find(|e| e["change"] == "judged").unwrap();
        assert!(judged.to_string().contains("silent") && judged.to_string().contains(&sent), "{judged}");
    }

    /// What the watchdog wrote is there after a restart of the service, and an
    /// entry of a later build costs that entry only.
    #[test]
    fn flags_and_what_was_told_survive_a_restart_of_the_service() {
        let (dir, h) = rig(Tracked { since: now_ms() - 31 * MIN, ..agent("working", Some("lead")) });
        h.raise_flags(now_ms());
        h.update(|s| {
            s.silent_seconds = 1200;
            s.told_outdated.insert(("lead".into(), false, "n".into(), 5, true));
        });
        drop(h);
        let h = Harness::open(dir.path());
        assert_eq!(rules(&h, "ex"), [(Rule::Silent, false)]);
        assert_eq!(lock(&h.store).silent_ms(), 1_200_000);
        assert_eq!(lock(&h.store).told_outdated.len(), 1);
        h.raise_flags(now_ms());
        assert_eq!(inbox(&h, "lead").len(), 1);
        let mut row = json!(lock(&h.store).sessions["ex"]);
        row["flags"].as_array_mut().unwrap().push(json!({ "rule": "of-a-later-build", "since": 1, "at": 1 }));
        row["acts"] = json!("?");
        let t = Tracked::deserialize(&row).unwrap();
        assert_eq!((t.flags.len(), t.acts.len()), (1, 0));
    }

    #[test]
    fn the_time_without_a_sign_is_a_setting() {
        let (_dir, h) = rig(agent("idle", None));
        let set = |v: Value| h.control(&json!({ "op": "settings", "silentSeconds": v })).map(|r| r["silentSeconds"].as_u64().unwrap());
        assert_eq!(set(Value::Null), Ok(SILENT_DEFAULT_S));
        assert_eq!(set(json!(3600)), Ok(3600));
        assert!(set(json!(5)).is_err() && set(json!("600")).is_err());
        assert_eq!(set(json!(0)), Ok(SILENT_DEFAULT_S));
    }
}
