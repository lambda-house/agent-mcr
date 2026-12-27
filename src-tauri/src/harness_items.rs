//! What the store tells the session tracker about reports, needs and waits
//! (D20, MCR-724), and about messages and tasks (MCR-725). The store decides what happens to an item and keeps the
//! ones it shows; the journal keeps all. Every update compares the store's
//! items with what the tracks have, so a change that did not arrive is told
//! again, whatever lost it.
use super::tracks::{new_track, Mark, Place};
use super::*;
use crate::tracker::{Change, End, Fact, Items, State};

/// The member the service's own track belongs to
const DESK: &str = "service";
/// A track that lacks a fact is asked to take it again at most this often
const AGAIN: Duration = Duration::from_secs(30);
const WITHHELD: &str = "The text is not kept: it looks as if it holds a token or a key.";
/// For a record the harness made: its text names sessions and folders
const OWN: &str = "The harness ended or closed this session. Reports has the details.";
/// For a message of the harness itself, which names them too
const OWN_MESSAGE: &str = "The harness told this session something that is not kept here: see `overview`.";
/// The store let go of an item that was open
const GONE: &str = "gone";

/// A track's items, with all that was told to it.
#[derive(Default)]
pub(super) struct Mirror {
    items: Items,
    /// Taken from the track since the last pass: every item is compared, not
    /// only what can still change
    whole: bool,
}

enum Item<'a> {
    Report(&'a Report),
    /// With the part it is in
    Need(&'a str, &'a cockpit::Need),
    Wait(&'a Wait),
    Message(&'a Message),
    Task(&'a Task),
}

impl Item<'_> {
    fn open(&self) -> bool {
        match self {
            Item::Report(r) => r.asks(),
            Item::Need(_, n) => n.open(),
            Item::Wait(w) => w.cleared == 0,
            Item::Message(m) => m.open(),
            Item::Task(t) => t.open(),
        }
    }

    /// The session, or the Supervisor's part. A message or a task is of the
    /// one that takes it.
    fn by(&self) -> &str {
        match self {
            Item::Report(r) => &r.session,
            Item::Need(part, _) => part,
            Item::Wait(w) => &w.session,
            Item::Message(m) => &m.to,
            Item::Task(t) => &t.session,
        }
    }

    fn key(&self, author: &str) -> String {
        match self {
            Item::Report(r) => format!("report:{}", r.id),
            Item::Need(_, n) => need_key(author, &n.id),
            Item::Wait(w) => format!("wait:{}", w.id),
            Item::Message(m) => message_key(&m.id),
            Item::Task(t) => task_key(&t.id),
        }
    }

    fn known(&self, author: &str, items: &Items) -> bool {
        match self {
            Item::Report(r) => items.report(&r.id).is_some(),
            Item::Need(_, n) => items.need(author, &n.id).is_some_and(|known| known.need.updated == n.updated),
            Item::Wait(w) => items.wait(&w.id).is_some(),
            Item::Message(m) => items.message(&m.id).is_some(),
            Item::Task(t) => items.task(&t.id).is_some(),
        }
    }

    /// The item as the journal gets it: never a token, a plan's text or its
    /// call, nor what the report or the message took from a session: a name
    /// can be the terminal's title.
    fn told(&self) -> Change {
        match self {
            Item::Report(r) => {
                let mut report = Box::new(Report { tool_use: None, name: String::new(), cwd: String::new(), supervisor: None, executors: Vec::new(), ..(*r).clone() });
                if r.kind == "plan" && !plan_line(&r.text) {
                    report.text = PLAN_UNSAVED.into();
                }
                if r.is_record() {
                    report.text = OWN.into();
                }
                clean(&mut report.text);
                Change::ReportFiled { report }
            }
            Item::Need(_, n) => {
                let mut need = Box::new((*n).clone());
                [&mut need.text, &mut need.detail, &mut need.why].into_iter().for_each(clean);
                need.closed.iter_mut().for_each(|c| clean(&mut c.note));
                Change::NeedAsked { need }
            }
            Item::Wait(w) => {
                let mut wait = Box::new((*w).clone());
                [&mut wait.on, &mut wait.reference, &mut wait.outcome].into_iter().for_each(clean);
                Change::WaitRegistered { wait }
            }
            Item::Message(m) => {
                let mut message = Box::new(Message { from_name: String::new(), to_name: String::new(), ..(*m).clone() });
                if m.from.is_empty() && m.slack.is_none() {
                    message.text = OWN_MESSAGE.into();
                }
                clean(&mut message.text);
                if let Some(about) = message.slack.as_mut().and_then(Value::as_object_mut) {
                    ["userName", "channelName"].iter().for_each(|name| drop(about.remove(*name)));
                }
                Change::MessagePosted { message }
            }
            Item::Task(t) => {
                let mut task = Box::new((*t).clone());
                clean(&mut task.text);
                Change::TaskGiven { task }
            }
        }
    }

    /// What happened to it since it was told.
    fn since(&self) -> Vec<Change> {
        match self {
            Item::Report(r) => {
                let closed = r.closed.clone().map(|end| Change::ReportClosed { report: r.id.clone(), end });
                closed.into_iter().chain(r.approved.map(|at| Change::PlanApproved { report: r.id.clone(), at })).collect()
            }
            Item::Need(_, n) => {
                let how = n.closed.clone().map(|mut c| {
                    clean(&mut c.note);
                    c
                });
                how.into_iter().map(|how| Change::NeedClosed { need: n.id.clone(), how }).collect()
            }
            Item::Wait(w) => {
                let late = (w.escalated > 0).then(|| Change::WaitLate { wait: w.id.clone(), level: w.escalated, at: w.escalated_at, marked: w.raised_attention });
                let cleared = (w.cleared != 0).then(|| {
                    let mut outcome = w.outcome.clone();
                    clean(&mut outcome);
                    Change::WaitCleared { wait: w.id.clone(), at: w.cleared, outcome, by: w.resolved_by.clone() }
                });
                late.into_iter().chain(cleared).collect()
            }
            Item::Message(m) => {
                let id = || m.id.clone();
                let answered = m.answered.then(|| Change::MessageAnswered { message: id() });
                [Change::MessageRead { message: id(), at: m.read }, Change::MessageTold { message: id(), told: m.notified }].into_iter().chain(answered).collect()
            }
            Item::Task(t) => vec![match t.state.as_str() {
                "queued" => Change::TaskRequeued { task: t.id.clone() },
                "working" => Change::TaskStarted { task: t.id.clone(), at: t.started },
                _ => {
                    let mut result = t.result.clone();
                    result.iter_mut().for_each(clean);
                    Change::TaskEnded { task: t.id.clone(), at: t.finished, state: t.state.clone(), result }
                }
            }],
        }
    }
}

fn need_key(author: &str, id: &str) -> String {
    format!("need:{author}/{id}")
}

fn message_key(id: &str) -> String {
    format!("message:{id}")
}

fn task_key(id: &str) -> String {
    format!("task:{id}")
}

/// A line break inside a token hides it from `looks_secret` alone.
fn clean(text: &mut String) {
    if crate::secret_shape::looks_secret(text) || wait_secret(text) {
        *text = WITHHELD.into();
    }
}

/// What changed, and for which track.
struct Pass {
    mirrors: BTreeMap<String, Mirror>,
    at: u64,
    facts: Vec<(String, Fact)>,
}

impl Pass {
    fn tell(&mut self, track: &str, author: &str, change: Change) {
        let items = &mut self.mirrors.entry(track.to_owned()).or_default().items;
        if items.changes(author, &change, self.at) {
            items.apply(author, &change, self.at);
            self.facts.push((track.to_owned(), Fact::Item { author: author.to_owned(), item: Box::new(change) }));
        }
    }
}

impl Store {
    /// Oldest first: a track keeps the latest of what it is told. Of the
    /// messages and tasks only the open ones that a session can still take:
    /// `gone` tells how the others ended.
    fn items(&self) -> impl Iterator<Item = Item<'_>> {
        let mut waits: Vec<&Wait> = self.waits.values().collect();
        waits.sort_by_key(|w| (w.created, &w.id));
        let needs = self.cockpit.parts.iter().flat_map(|(part, p)| p.needs.iter().map(move |n| Item::Need(part, n)));
        let messages = self.messages.values().filter(|m| m.open() && self.takes_mail(&m.to)).map(Item::Message);
        let tasks = self.tasks.values().filter(|t| t.open() && self.takes_mail(&t.session)).map(Item::Task);
        self.reports.iter().map(Item::Report).chain(needs).chain(waits.into_iter().map(Item::Wait)).chain(messages).chain(tasks)
    }

    fn takes_mail(&self, session: &str) -> bool {
        self.sessions.contains_key(session) || self.restarting.contains(session)
    }

    /// The member an item is of: whatever session id it runs under, it stays
    fn author(&self, by: &str) -> String {
        let live = self.sessions.get(by).and_then(|t| t.track.as_ref());
        live.or_else(|| self.ended.get(by)?.track.as_ref()).map_or_else(|| by.to_owned(), |m| m.member.clone())
    }

    /// The session a member runs in, or ran in last
    fn session_of(&self, member: &str) -> Option<&str> {
        let of = |mark: &Option<Mark>| mark.as_ref().is_some_and(|m| m.member == member);
        let live = self.sessions.iter().filter(|(_, t)| of(&t.track)).max_by_key(|(_, t)| t.launched).map(|(id, _)| id.as_str());
        live.or_else(|| self.ended.iter().filter(|(_, e)| of(&e.track)).max_by_key(|(_, e)| e.at).map(|(id, _)| id.as_str()))
    }

    fn track_for(&mut self, by: &str, author: &str, places: &BTreeMap<String, Place>) -> String {
        let live = places.get(author).map(|p| p.track.clone());
        let found = live.or_else(|| self.track_of(by)).or_else(|| self.ended.get(by)?.track.as_ref()?.track.clone());
        found.unwrap_or_else(|| {
            let desk = self.desk.get_or_insert_with(|| Mark { member: DESK.into(), track: None, facts: 0 });
            desk.track.get_or_insert_with(new_track).clone()
        })
    }

    /// What this update did to the items. An item stays in the track that has
    /// it, but an open one goes with a member that `moved` out of that track.
    pub(super) fn item_facts(&mut self, places: &BTreeMap<String, Place>, moved: &BTreeMap<&str, &str>, at: u64) -> Vec<(String, Fact)> {
        let mut pass = Pass { mirrors: std::mem::take(&mut self.mirrors), at, facts: Vec::new() };
        let mut homes = std::mem::take(&mut self.homes);
        let marks = self.sessions.values().filter_map(|t| t.track.as_ref()).chain(self.ended.values().filter_map(|e| e.track.as_ref())).chain(self.desk.as_ref());
        let held: BTreeSet<String> = marks.filter_map(|m| m.track.clone()).collect();
        let mut present = BTreeSet::new();
        // An item without a home, or an open one whose track nobody can write to any more
        let mut homeless = Vec::new();
        for item in self.items() {
            let author = self.author(item.by());
            let key = item.key(&author);
            let home = homes.get(&key).filter(|t| held.contains(*t)).cloned();
            match home {
                Some(home) => {
                    let mirror = pass.mirrors.get(&home);
                    // Whether anything of it can be news. A closed item of a track that ended long ago has none.
                    let look = mirror.is_some_and(|m| m.whole || item.known(&author, &m.items));
                    if look || item.open() {
                        if !mirror.is_some_and(|m| item.known(&author, &m.items)) {
                            pass.tell(&home, &author, item.told());
                        }
                        item.since().into_iter().for_each(|change| pass.tell(&home, &author, change));
                    }
                    if let Some(new) = places.get(&author).filter(|_| item.open() && moved.get(author.as_str()) == Some(&home.as_str())) {
                        pass.tell(&new.track, &author, item.told());
                        homes.insert(key.clone(), new.track.clone());
                    }
                }
                None if item.open() || !homes.contains_key(&key) => homeless.push((key.clone(), author, item.by().to_owned(), item.told(), item.since())),
                None => {}
            }
            present.insert(key);
        }
        for (key, author, by, told, since) in homeless {
            let track = self.track_for(&by, &author, places);
            pass.tell(&track, &author, told);
            // The track can have it from before
            since.into_iter().for_each(|change| pass.tell(&track, &author, change));
            homes.insert(key, track);
        }
        for (part, change) in std::mem::take(&mut self.remarks) {
            let author = self.author(&part);
            let track = match &change {
                Change::NeedOutdated { need, .. } => homes.get(&need_key(&author, need)).cloned(),
                _ => Some(self.track_for(&part, &author, places)),
            };
            if let Some(track) = track {
                pass.tell(&track, &author, change);
            }
        }
        for (member, from) in moved {
            if let Some(m) = pass.mirrors.get_mut(*from) {
                m.items.part(member);
            }
        }
        for (track, author, change) in self.flag_changes(&pass.mirrors, places, at) {
            pass.tell(&track, &author, change);
        }
        homes.retain(|key, _| present.contains(key));
        for (track, author, change) in self.gone(&pass.mirrors, &present, at) {
            pass.tell(&track, &author, change);
        }
        pass.mirrors.retain(|track, m| {
            m.whole = false;
            held.contains(track) || homes.values().any(|t| t == track)
        });
        (self.mirrors, self.homes) = (pass.mirrors, homes);
        pass.facts
    }

    /// The tracks that hold something open
    pub(super) fn owing(&self) -> BTreeSet<String> {
        self.items().filter(Item::open).filter_map(|item| self.homes.get(&item.key(&self.author(item.by()))).cloned()).collect()
    }

    /// The items of the tracks as the journal has them, when the service
    /// starts. The state file and the journal are not written in one step, and
    /// the file can have been unreadable: what is closed in either is closed,
    /// and what is open in the journal and not in the file comes back.
    pub(super) fn adopt(&mut self, known: Vec<(String, Items)>) {
        let mut closed = BTreeSet::new();
        // Closed in the track its member went to, it can still be open in the one before
        let mut over = BTreeSet::new();
        for (_, items) in &known {
            over.extend(items.reports.iter().filter(|r| r.report.closed.is_some()).map(|r| (r.report.id.clone(), 0)));
            over.extend(items.waits.iter().filter(|w| !w.open()).map(|w| (w.wait.id.clone(), 0)));
            over.extend(items.needs.iter().filter(|n| !n.need.open()).map(|n| (need_key(&n.author, &n.need.id), n.need.updated)));
        }
        for (track, items) in known {
            for filed in &items.reports {
                let r = &filed.report;
                match self.reports.iter_mut().find(|own| own.id == r.id) {
                    Some(own) if own.asks() && r.closed.is_some() => {
                        own.closed = r.closed.clone();
                        closed.insert(own.session.clone());
                    }
                    Some(_) => {}
                    None if r.asks() && !over.contains(&(r.id.clone(), 0)) => {
                        let session = self.session_of(&filed.author).unwrap_or(&r.session).to_owned();
                        let place = self.reports.partition_point(|own| own.created <= r.created);
                        let mut back = Report { session, ..r.clone() };
                        if let Some(t) = self.sessions.get(&back.session) {
                            (back.name, back.cwd, back.supervisor) = (label(t), t.cwd.clone(), t.supervisor.clone());
                        }
                        self.reports.insert(place, back);
                    }
                    None => continue,
                }
                self.homes.entry(format!("report:{}", r.id)).or_insert_with(|| track.clone());
            }
            for waiting in &items.waits {
                let w = &waiting.wait;
                match self.waits.get_mut(&w.id) {
                    Some(own) if own.cleared == 0 && w.cleared != 0 => {
                        (own.cleared, own.outcome, own.resolved_by) = (w.cleared, w.outcome.clone(), w.resolved_by.clone());
                    }
                    Some(_) => {}
                    None if waiting.open() && !over.contains(&(w.id.clone(), 0)) => {
                        let session = self.session_of(&waiting.author).unwrap_or(&w.session).to_owned();
                        self.waits.insert(w.id.clone(), Wait { session, ..w.clone() });
                    }
                    None => continue,
                }
                self.homes.entry(format!("wait:{}", w.id)).or_insert_with(|| track.clone());
            }
            for asked in &items.needs {
                let part = if asked.author == cockpit::ROOT { cockpit::ROOT.to_owned() } else { self.session_of(&asked.author).unwrap_or(&asked.author).to_owned() };
                let own = self.cockpit.parts.get_mut(&part).and_then(|p| p.needs.iter_mut().find(|n| n.id == asked.need.id));
                match own {
                    Some(own) if own.updated == asked.need.updated && own.open() => own.closed = asked.need.closed.clone(),
                    Some(_) => {}
                    None if asked.need.open() && !over.contains(&(need_key(&asked.author, &asked.need.id), asked.need.updated)) => self.cockpit.parts.entry(part).or_default().needs.push(asked.need.clone()),
                    None => continue,
                }
                self.homes.entry(need_key(&asked.author, &asked.need.id)).or_insert_with(|| track.clone());
            }
            self.adopt_mail(&track, &items);
            self.mirrors.insert(track, Mirror { items, whole: true });
        }
        // The mark was the closed report's; an open one puts its own there (`raise_open`)
        for (_, t) in self.sessions.iter_mut().filter(|(id, _)| closed.contains(*id)) {
            t.attention.take_if(|a| a.report.is_some());
        }
    }

    /// The watchdog's flags as the sessions have them, against the tracks'.
    fn flag_changes(&self, mirrors: &BTreeMap<String, Mirror>, places: &BTreeMap<String, Place>, at: u64) -> Vec<(String, String, Change)> {
        let flags = |place: &Place| self.sessions.get(place.session()).map_or(&[][..], |t| &t.flags);
        let mut changes = Vec::new();
        for (track, mirror) in mirrors {
            for f in &mirror.items.flags {
                let stands = places.get(&f.author).filter(|p| p.track == *track).is_some_and(|p| flags(p).iter().any(|own| (own.rule, own.since) == (f.rule, f.since)));
                if !stands {
                    changes.push((track.clone(), f.author.clone(), Change::FlagEnded { rule: f.rule, since: f.since, at }));
                }
            }
        }
        let raised = places.iter().flat_map(|(member, p)| flags(p).iter().map(move |f| (p.track.clone(), member.clone(), Change::Flagged { rule: f.rule, since: f.since, at: f.at })));
        changes.extend(raised);
        changes
    }

    /// What the tracks have open and the store has no more.
    fn gone(&self, mirrors: &BTreeMap<String, Mirror>, present: &BTreeSet<String>, at: u64) -> Vec<(String, String, Change)> {
        let mut gone = Vec::new();
        for (track, Mirror { items, .. }) in mirrors {
            let mut close = |author: &str, change| gone.push((track.clone(), author.to_owned(), change));
            for r in items.reports.iter().filter(|r| r.report.asks() && !present.contains(&format!("report:{}", r.report.id))) {
                close(&r.author, Change::ReportClosed { report: r.report.id.clone(), end: End { at, outcome: GONE.into() } });
            }
            for n in items.needs.iter().filter(|n| n.need.open() && !present.contains(&need_key(&n.author, &n.need.id))) {
                close(&n.author, Change::NeedClosed { need: n.need.id.clone(), how: cockpit::Closed { outcome: "obsolete".into(), at, ..Default::default() } });
            }
            for w in items.waits.iter().filter(|w| w.open() && !present.contains(&format!("wait:{}", w.wait.id))) {
                close(&w.author, Change::WaitCleared { wait: w.wait.id.clone(), at, outcome: GONE.into(), by: String::new() });
            }
            for (id, m) in items.messages.iter().filter(|(id, _)| !present.contains(&message_key(id))) {
                match self.messages.get(id).filter(|own| !own.open()) {
                    Some(own) => Item::Message(own).since().into_iter().for_each(|change| close(&m.author, change)),
                    None => close(&m.author, Change::MessageDropped { message: id.clone() }),
                }
            }
            for (id, t) in items.tasks.iter().filter(|(id, _)| !present.contains(&task_key(id))) {
                match self.tasks.get(id).filter(|own| !own.open()) {
                    Some(own) => Item::Task(own).since().into_iter().for_each(|change| close(&t.author, change)),
                    None => close(&t.author, Change::TaskEnded { task: id.clone(), at, state: GONE.into(), result: None }),
                }
            }
        }
        gone
    }

    /// The messages and tasks of a journal at the start. What the file has is
    /// as the file says, but for a task that the journal saw go to the
    /// terminal: nothing is typed again on the word of an older file, and
    /// nothing at all on the journal's word (D20).
    fn adopt_mail(&mut self, track: &str, items: &Items) {
        for (id, posted) in &items.messages {
            if !self.messages.contains_key(id) {
                let Some(to) = self.session_of(&posted.author).filter(|id| self.takes_mail(id)).map(str::to_owned) else { continue };
                let name = |id: &str| self.sessions.get(id).map(label).unwrap_or_default();
                let back = Message { from_name: name(&posted.message.from), to_name: name(&to), to, ..posted.message.clone() };
                self.messages.insert(id.clone(), back);
            }
            self.homes.entry(message_key(id)).or_insert_with(|| track.to_owned());
        }
        for (id, given) in &items.tasks {
            let failed = |task: Task| Task { state: "failed".into(), finished: now_ms(), result: Some(NOT_KNOWN.into()), told: false, ..task };
            match self.tasks.get_mut(id) {
                Some(own) if own.state == "queued" && given.task.state == "working" => *own = failed(own.clone()),
                Some(_) => {}
                None => {
                    let Some(session) = self.session_of(&given.author).filter(|id| self.takes_mail(id)).map(str::to_owned) else { continue };
                    self.tasks.insert(id.clone(), failed(Task { session, ..given.task.clone() }));
                }
            }
            self.homes.entry(task_key(id)).or_insert_with(|| track.to_owned());
        }
    }

    /// Whether the track has something else than was told to it
    fn differs(&self, track: &str, state: &State) -> bool {
        self.mirrors.get(track).is_none_or(|m| m.items != state.items)
    }

    fn behind(&mut self, track: &str, state: &State) -> bool {
        self.holders(track).iter().any(|m| m.facts > state.facts)
    }
}

/// The tracks the service has yet to compare with what it told them.
#[derive(Default)]
pub(super) struct Looked {
    pub(super) states: BTreeMap<String, State>,
    pub(super) again: Option<Instant>,
}

impl Harness {
    /// Compares the tracks that changed with what the store told them, and
    /// tells again what one lacks. A track that is behind can still be on its
    /// way: it waits until nothing is, and not more than once in `AGAIN`.
    pub(super) fn check_items(&self, looked: &mut Looked) {
        let Some(tracker) = self.tracker.get() else { return };
        // Asked first: what was on its way then is in `fresh` or behind it
        let idle = tracker.idle();
        looked.states.extend(tracker.fresh());
        let again = idle && looked.again.is_none_or(|at| at.elapsed() >= AGAIN);
        let mut lacking = Vec::new();
        let mut ahead = Vec::new();
        let mut runs = Vec::new();
        {
            let mut store = lock(&self.store);
            for (track, state) in &looked.states {
                if store.holders(track).iter().map(|m| m.facts).max().is_some_and(|facts| facts < state.facts) {
                    ahead.push((track.clone(), state.facts));
                }
            }
            looked.states.retain(|track, state| {
                let behind = store.behind(track, state);
                if behind && !again {
                    return true;
                }
                let lacking_runs = store.runs_lacking(track, state);
                if behind && !lacking_runs.is_empty() {
                    looked.again = Some(Instant::now());
                }
                runs.extend(lacking_runs);
                if !store.differs(track, state) {
                    store.unlearned.remove(track);
                } else {
                    if behind {
                        looked.again = Some(Instant::now());
                    }
                    lacking.push((track.clone(), state.items.clone()));
                }
                false
            });
        }
        // The start learned nothing of a track: the journal has more than the
        // store counted, and would refuse each number it already has
        if !ahead.is_empty() {
            self.update(|s| ahead.iter().for_each(|(track, facts)| s.holders(track).into_iter().for_each(|m| m.facts = m.facts.max(*facts))));
        }
        if !runs.is_empty() {
            self.update(|s| runs.iter().for_each(|run| s.tell_run_again(run)));
        }
        if !lacking.is_empty() {
            self.update(|s| {
                // What the start would have done, had the track answered then
                let (late, told): (Vec<_>, Vec<_>) = lacking.into_iter().partition(|(track, _)| s.unlearned.remove(track));
                s.adopt(late);
                s.mirrors.extend(told.into_iter().map(|(track, items)| (track, Mirror { items, whole: true })));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::Tracker;

    fn harness(dir: &Path) -> Harness {
        let h = Harness::open(dir);
        h.track(Tracker::open(dir));
        h
    }

    fn row(supervisor: Option<&str>, launched: u64) -> Tracked {
        Tracked { profile: "claude".into(), state: "working".into(), launched, supervisor: supervisor.map(str::to_owned), ..Tracked::default() }
    }

    fn report(id: &str, session: &str, kind: &str, created: u64) -> Report {
        Report { id: id.into(), session: session.into(), kind: kind.into(), text: format!("text of {id}"), created, ..Report::default() }
    }

    fn wait(id: &str, session: &str, created: u64) -> Wait {
        Wait { id: id.into(), session: session.into(), kind: "pipeline".into(), on: "CI".into(), created, expect_by: u64::MAX, ..Wait::default() }
    }

    fn need(id: &str, updated: u64) -> cockpit::Need {
        cockpit::Need { id: id.into(), ask: "question".into(), text: "Which one?".into(), since: updated, updated, ..Default::default() }
    }

    fn message(id: &str, from: &str, to: &str, created: u64) -> Message {
        Message { id: id.into(), from: from.into(), to: to.into(), text: format!("text of {id}"), created, ..Message::default() }
    }

    fn task(id: &str, session: &str, created: u64) -> Task {
        Task { id: id.into(), session: session.into(), text: format!("text of {id}"), state: "queued".into(), created, by: "lead".into(), ..Task::default() }
    }

    fn settle(h: &Harness) {
        let mut looked = Looked::default();
        for _ in 0..3 {
            assert!(h.tracker.get().unwrap().emptied());
            looked.again = None;
            h.check_items(&mut looked);
        }
        assert!(h.tracker.get().unwrap().emptied());
    }

    #[test]
    fn a_store_the_start_told_nothing_learns_how_far_its_journal_is() {
        let dir = tempfile::tempdir().unwrap();
        let h = harness(dir.path());
        h.update(|s| drop(s.sessions.insert("a".into(), row(None, 1))));
        let track = lock(&h.store).track_of("a").unwrap();
        for state in ["idle", "working", "idle"] {
            h.update(|s| s.sessions.get_mut("a").unwrap().state = state.into());
        }
        settle(&h);
        let before = state(&h, &track).facts;
        assert!(before >= 4);
        lock(&h.store).holders(&track).into_iter().for_each(|m| m.facts = 0);
        // Its number is one the journal has
        h.update(|s| s.reports.push(report("r1", "a", "needs_human", 5)));
        settle(&h);
        let after = state(&h, &track);
        assert_eq!((after.items.reports.len(), after.lost), (1, 0));
        assert_eq!(after.facts, before + 1);
        assert_eq!(lock(&h.store).holders(&track)[0].facts, after.facts);
    }

    fn home(h: &Harness, key: &str) -> Option<String> {
        lock(&h.store).homes.get(key).cloned()
    }

    fn state(h: &Harness, track: &str) -> State {
        h.tracker.get().unwrap().state(track)
    }

    /// What is open, as the store has it
    fn open(h: &Harness) -> BTreeSet<(String, String)> {
        let s = lock(&h.store);
        s.items().filter(Item::open).map(|i| (s.author(i.by()), i.key(&s.author(i.by())))).collect()
    }

    /// What is open, as the journals have it: each in the one track that is its home
    fn recorded(h: &Harness) -> BTreeSet<(String, String)> {
        let tracks: BTreeSet<String> = lock(&h.store).mirrors.keys().cloned().collect();
        let mut found = Vec::new();
        for track in tracks {
            let items = state(h, &track).items;
            found.extend(items.reports.iter().filter(|r| r.report.asks()).map(|r| (r.author.clone(), format!("report:{}", r.report.id))));
            found.extend(items.waits.iter().filter(|w| w.open()).map(|w| (w.author.clone(), format!("wait:{}", w.wait.id))));
            found.extend(items.needs.iter().filter(|n| n.need.open()).map(|n| (n.author.clone(), need_key(&n.author, &n.need.id))));
            found.extend(items.messages.iter().map(|(id, m)| (m.author.clone(), message_key(id))));
            found.extend(items.tasks.iter().map(|(id, t)| (t.author.clone(), task_key(id))));
        }
        let all: BTreeSet<_> = found.iter().cloned().collect();
        assert_eq!(all.len(), found.len(), "open in two tracks: {found:?}");
        all
    }

    fn check(h: &Harness) {
        settle(h);
        assert_eq!(open(h), recorded(h));
        let s = lock(&h.store);
        for (track, mirror) in &s.mirrors {
            assert_eq!(mirror.items, state(h, track).items, "{track}");
        }
    }

    #[test]
    fn what_is_filed_asked_and_awaited_is_in_the_track_of_its_session() {
        let d = tempfile::tempdir().unwrap();
        let h = harness(d.path());
        h.update(|s| {
            s.sessions.insert("lead".into(), row(None, 1));
            s.sessions.insert("exec".into(), row(Some("lead"), 2));
            s.reports.push(report("r1", "exec", "needs_human", 10));
            s.reports.push(report("s1", "lead", "status", 11));
            s.waits.insert("w1".into(), wait("w1", "exec", 12));
            s.cockpit.parts.entry("lead".into()).or_default().needs.push(need("n1", 13));
            s.cockpit.parts.entry(cockpit::ROOT.into()).or_default().needs.push(need("n1", 14));
        });
        check(&h);
        let lead = lock(&h.store).track_of("lead").unwrap();
        for key in ["report:r1", "report:s1", "wait:w1", "need:lead/n1"] {
            assert_eq!(home(&h, key).as_deref(), Some(lead.as_str()), "{key}");
        }
        // The Supervisor's part is of no session: the service's own track has it
        let desk = home(&h, "need:supervisor/n1").unwrap();
        assert_ne!(desk, lead);
        h.update(|s| {
            s.close_report("r1", ANSWERED);
            s.waits.get_mut("w1").unwrap().cleared = 20;
            s.cockpit.parts.get_mut("lead").unwrap().needs[0].closed = Some(cockpit::Closed { outcome: "done".into(), at: now_ms(), ..Default::default() });
        });
        check(&h);
        assert_eq!(open(&h).into_iter().map(|(_, key)| key).collect::<Vec<_>>(), ["need:supervisor/n1"]);
        assert_eq!(state(&h, &lead).items.reports[0].report.closed.as_ref().map(|e| e.outcome.as_str()), Some(ANSWERED));
        // Nobody is ever in the service's own track, and it does not end by that
        h.update(|s| s.cockpit.parts.get_mut(cockpit::ROOT).unwrap().needs[0].closed = Some(cockpit::Closed { outcome: "done".into(), at: now_ms(), ..Default::default() }));
        check(&h);
        assert!(open(&h).is_empty() && !lock(&h.store).ended_tracks.contains_key(&desk));
    }

    #[test]
    fn no_plan_and_no_token_reaches_the_journal() {
        let d = tempfile::tempdir().unwrap();
        let h = harness(d.path());
        let token = format!("ghp_{}", "a1B2".repeat(9));
        assert!(crate::secret_shape::looks_secret(&token));
        h.update(|s| {
            s.sessions.insert("a".into(), row(None, 1));
            s.reports.push(Report { text: "the plan itself".into(), tool_use: Some("call-7".into()), ..report("p", "a", "plan", 10) });
            s.reports.push(Report { text: format!("use {token}"), name: "a terminal title".into(), cwd: "/secret/place".into(), ..report("r", "a", "needs_human", 11) });
            s.reports.push(Report { text: "Ended by its supervisor \"a lead's title\". Removed worktree /secret/tree".into(), closed: Report::recorded(12), ..report("own", "a", "done", 12) });
            s.waits.insert("w".into(), Wait { on: token.clone(), reference: token.clone(), ..wait("w", "a", 12) });
            s.messages.insert("m1".into(), Message { text: format!("use {token}"), from_name: "a sender's title".into(), to_name: "a reader's title".into(), ..message("m1", "b", "a", 13) });
            s.messages.insert("m2".into(), Message { text: "The session \"a third title\" waits".into(), ..message("m2", "", "a", 14) });
            s.messages.insert("m3".into(), Message { slack: Some(json!({ "ref": "slack-ref", "userName": "a person's name" })), ..message("m3", "", "a", 15) });
            s.tasks.insert("t".into(), Task { text: token.clone(), ..task("t", "a", 16) });
        });
        h.update(|s| {
            let t = s.tasks.get_mut("t").unwrap();
            (t.state, t.result) = ("completed".into(), Some(token.clone()));
            let w = s.waits.get_mut("w").unwrap();
            (w.cleared, w.outcome) = (20, token.clone());
        });
        // Broken by a line break, as a terminal wraps it
        let (half, rest) = token.split_at(12);
        let broken = format!("use {half}\n{rest}");
        assert!(!crate::secret_shape::looks_secret(&broken));
        h.update(|s| {
            s.messages.insert("m4".into(), Message { text: broken.clone(), ..message("m4", "b", "a", 17) });
            s.tasks.insert("t2".into(), Task { text: broken.clone(), ..task("t2", "a", 18) });
        });
        h.update(|s| {
            let t = s.tasks.get_mut("t2").unwrap();
            (t.state, t.result) = ("completed".into(), Some(broken.clone()));
        });
        check(&h);
        let track = home(&h, "report:p").unwrap();
        let journal = h.track_history(&json!({ "track": track })).unwrap().to_string();
        for text in ["the plan itself", "call-7", "a terminal title", "/secret/place", "a lead's title", "/secret/tree", "a sender's title", "a reader's title", "a third title", "a person's name", token.as_str(), half] {
            assert!(!journal.contains(text), "{text} is in {journal}");
        }
        assert!([WITHHELD, OWN, PLAN_UNSAVED, OWN_MESSAGE, "text of m3", "slack-ref"].iter().all(|kept| journal.contains(kept)));
    }

    /// The first start with a file of a build before MCR-724, and the next one.
    #[test]
    fn the_items_of_an_old_state_file_are_recorded_once() {
        let d = tempfile::tempdir().unwrap();
        {
            let h = Harness::open(d.path());
            h.update(|s| {
                s.sessions.insert("a".into(), row(None, 1));
                for i in 0..300 {
                    s.reports.push(Report { closed: Report::recorded(i), ..report(&format!("d{i}"), if i % 2 == 0 { "a" } else { "gone" }, "done", i + 1) });
                }
                s.reports.push(report("open", "a", "needs_human", 400));
                s.waits.insert("w".into(), wait("w", "a", 401));
            });
        }
        let events = |h: &Harness| {
            let track = home(h, "report:open").unwrap();
            h.track_history(&json!({ "track": track })).unwrap()["head"].as_u64().unwrap()
        };
        let before = {
            let h = harness(d.path());
            check(&h);
            // The latest of the closed ones are kept; the journal has them all
            assert_eq!(state(&h, &home(&h, "report:open").unwrap()).items.reports.len(), 60 + 1);
            assert_ne!(home(&h, "report:d1"), home(&h, "report:d0"), "a session nobody knows any more has no track");
            events(&h)
        };
        assert!(before > 150);
        let h = harness(d.path());
        check(&h);
        h.update(|_| ());
        settle(&h);
        assert_eq!(events(&h), before);
        assert_eq!(lock(&h.store).reports.len(), 301);
    }

    /// The journal and the state file are written one after the other.
    #[test]
    fn the_journal_and_the_state_file_repair_each_other_at_the_start() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join(STATE_FILE);
        let older = {
            let h = harness(d.path());
            h.update(|s| {
                s.sessions.insert("a".into(), row(None, 1));
                s.reports.push(report("r1", "a", "done", 10));
                s.waits.insert("w1".into(), wait("w1", "a", 10));
            });
            check(&h);
            let older = std::fs::read(&file).unwrap();
            h.update(|s| {
                s.close_report("r1", SEEN);
                s.waits.get_mut("w1").unwrap().cleared = 30;
                s.reports.push(report("r2", "a", "needs_human", 31));
                s.waits.insert("w2".into(), wait("w2", "a", 32));
                s.cockpit.parts.entry("a".into()).or_default().needs.push(need("n", 33));
            });
            check(&h);
            older
        };
        std::fs::write(&file, older).unwrap();
        let h = harness(d.path());
        check(&h);
        assert_eq!(open(&h).into_iter().map(|(_, key)| key).collect::<Vec<_>>(), ["need:a/n", "report:r2", "wait:w2"]);
        assert_eq!(lock(&h.store).sessions["a"].attention.as_ref().and_then(|a| a.report.as_deref()), Some("needs_human"));
    }

    /// How a message and a task went, in the order the store had it
    fn steps(h: &Harness, track: &str, id: &str) -> Vec<String> {
        let page = h.track_history(&json!({ "track": track })).unwrap();
        let of = |e: &Value| {
            let item = e.pointer("/what/item")?;
            let (what, about) = (item["change"].as_str()?, item.get("message").or(item.get("task"))?);
            (about.as_str().or(about["id"].as_str()) == Some(id)).then(|| what.to_owned())
        };
        page["events"].as_array().unwrap().iter().filter_map(of).collect()
    }

    #[test]
    fn a_message_and_a_task_are_followed_to_their_end_across_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let h = harness(d.path());
        h.update(|s| {
            s.sessions.insert("lead".into(), row(None, 1));
            s.sessions.insert("exec".into(), row(Some("lead"), 2));
            s.messages.insert("m1".into(), Message { expects_reply: true, ..message("m1", "lead", "exec", 10) });
            s.messages.insert("m2".into(), message("m2", "lead", "exec", 11));
            s.tasks.insert("t1".into(), task("t1", "exec", 12));
        });
        let track = lock(&h.store).track_of("lead").unwrap();
        // The notice of m1 and m2 is claimed, the task is claimed and not typed
        h.update(|s| {
            s.messages.values_mut().for_each(|m| m.notified = true);
            s.tasks.values_mut().for_each(|t| (t.state, t.started) = ("working".into(), 13));
        });
        h.update(|s| s.tasks.values_mut().for_each(|t| (t.state, t.started) = ("queued".into(), 0)));
        // m1 is read, and the session restarts with m2 unread
        h.update(|s| s.messages.get_mut("m1").unwrap().read = 14);
        h.update(|s| {
            let old = s.sessions.remove("exec").unwrap();
            s.sessions.insert("exec2".into(), old);
            s.move_messages("exec", "exec2");
            s.tasks.values_mut().for_each(|t| t.session = "exec2".into());
        });
        check(&h);
        assert_eq!(open(&h).len(), 3);
        h.update(|s| {
            s.messages.get_mut("m1").unwrap().answered = true;
            s.take_unread("exec2");
        });
        // The answer with m2 did not reach the agent
        h.update(|s| s.untake(&["m2".into()]));
        h.update(|s| s.tasks.values_mut().for_each(|t| (t.state, t.started) = ("working".into(), 15)));
        h.update(|s| s.tasks.values_mut().for_each(|t| (t.state, t.finished) = ("completed".into(), 16)));
        check(&h);
        assert_eq!(open(&h).into_iter().map(|(_, key)| key).collect::<Vec<_>>(), ["message:m2"]);
        assert_eq!(steps(&h, &track, "m1"), ["messagePosted", "messageTold", "messageRead", "messageAnswered"]);
        assert_eq!(steps(&h, &track, "m2"), ["messagePosted", "messageTold", "messageTold", "messageRead", "messagePosted"]);
        assert_eq!(steps(&h, &track, "t1"), ["taskGiven", "taskStarted", "taskRequeued", "taskStarted", "taskEnded"]);
        // Its receiver goes: nobody will read it
        h.update(|s| drop(s.sessions.remove("exec2")));
        check(&h);
        assert_eq!(steps(&h, &track, "m2").last().map(String::as_str), Some("messageDropped"));
        assert_eq!(state(&h, &track).items, Items { ..Items::default() });
    }

    /// The state file is from before the messages and tasks the journal has.
    /// What can be typed is never typed on the journal's word.
    #[test]
    fn a_message_comes_back_from_the_journal_and_a_task_is_never_typed_from_it() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join(STATE_FILE);
        let older = {
            let h = harness(d.path());
            h.update(|s| {
                s.sessions.insert("lead".into(), row(None, 1));
                s.sessions.insert("exec".into(), row(Some("lead"), 2));
                s.tasks.insert("queued".into(), task("queued", "exec", 5));
                s.tasks.insert("claimed".into(), task("claimed", "exec", 6));
                s.messages.insert("both".into(), message("both", "lead", "exec", 7));
            });
            check(&h);
            let older = std::fs::read(&file).unwrap();
            h.update(|s| {
                let t = s.tasks.get_mut("claimed").unwrap();
                (t.state, t.started) = ("working".into(), 8);
                s.tasks.insert("later".into(), task("later", "exec", 9));
                s.messages.insert("told".into(), Message { notified: true, ..message("told", "lead", "exec", 10) });
                s.messages.insert("new".into(), message("new", "lead", "exec", 11));
                s.messages.insert("read".into(), Message { read: 13, ..message("read", "lead", "exec", 12) });
            });
            check(&h);
            older
        };
        std::fs::write(&file, older).unwrap();
        let h = harness(d.path());
        check(&h);
        let s = lock(&h.store);
        let mail: Vec<_> = s.messages.values().map(|m| (m.id.as_str(), m.read, m.notified)).collect();
        assert_eq!(mail, [("both", 0, false), ("new", 0, false), ("told", 0, true)]);
        let tasks: Vec<_> = s.tasks.values().map(|t| (t.id.as_str(), t.state.as_str(), t.result.as_deref(), t.told)).collect();
        assert_eq!(tasks, [("claimed", "failed", Some(NOT_KNOWN), false), ("later", "failed", Some(NOT_KNOWN), false), ("queued", "queued", None, false)]);
    }

    /// The start got no answer from a track, and the state file was lost: what
    /// is open in the journal comes back when the track is read, not closed.
    #[test]
    fn a_track_the_start_did_not_learn_repairs_the_store_later() {
        let d = tempfile::tempdir().unwrap();
        let h = harness(d.path());
        h.update(|s| {
            s.sessions.insert("a".into(), Tracked { cwd: "/w".into(), ..row(None, 1) });
            s.reports.push(report("r1", "a", "needs_human", 10));
            s.waits.insert("w1".into(), wait("w1", "a", 11));
        });
        check(&h);
        let track = lock(&h.store).track_of("a").unwrap();
        {
            let mut s = lock(&h.store);
            s.reports.clear();
            s.waits.clear();
            s.homes.clear();
            s.mirrors.clear();
            s.unlearned.insert(track.clone());
        }
        // What the sweep that answers late brings
        let mut looked = Looked { states: BTreeMap::from([(track.clone(), state(&h, &track))]), again: None };
        h.check_items(&mut looked);
        check(&h);
        assert_eq!(open(&h).into_iter().map(|(_, key)| key).collect::<Vec<_>>(), ["report:r1", "wait:w1"]);
        let s = lock(&h.store);
        assert_eq!((s.reports[0].cwd.as_str(), s.unlearned.len()), ("/w", 0));
    }

    /// A member went to another track, and the service ended between the two writes.
    #[test]
    fn an_item_closed_in_one_of_two_tracks_does_not_come_back() {
        let items = |closed: bool| {
            let mut items = Items::default();
            let mut asked = need("n", 3);
            items.apply("a", &Change::ReportFiled { report: Box::new(report("r", "a", "needs_human", 1)) }, 1);
            items.apply("a", &Change::WaitRegistered { wait: Box::new(wait("w", "a", 2)) }, 2);
            if closed {
                items.apply("a", &Change::ReportClosed { report: "r".into(), end: End { at: 5, outcome: ANSWERED.into() } }, 5);
                items.apply("a", &Change::WaitCleared { wait: "w".into(), at: 5, outcome: "green".into(), by: "a".into() }, 5);
                asked.closed = Some(cockpit::Closed { outcome: "done".into(), at: 5, ..Default::default() });
            }
            items.apply("a", &Change::NeedAsked { need: Box::new(asked) }, 5);
            items
        };
        for (first, count) in [(true, 0), (false, 3)] {
            let mut s = Store::default();
            s.adopt(vec![("one".into(), items(false)), ("two".into(), items(first))]);
            assert_eq!(s.items().filter(Item::open).count(), count);
        }
    }

    #[test]
    fn a_fact_that_was_lost_is_told_again() {
        let d = tempfile::tempdir().unwrap();
        let h = harness(d.path());
        h.update(|s| {
            s.sessions.insert("a".into(), row(None, 1));
            s.reports.push(report("r1", "a", "needs_human", 10));
        });
        check(&h);
        // Told, as the store believes, and never recorded
        h.update(|s| {
            s.reports[0].closed = Report::recorded(20);
            s.reports.push(report("r2", "a", "needs_human", 21));
            let track = s.homes["report:r1"].clone();
            s.homes.insert("report:r2".into(), track.clone());
            let items = &mut s.mirrors.get_mut(&track).unwrap().items;
            for change in [Change::ReportClosed { report: "r1".into(), end: Report::recorded(20).unwrap() }, Change::ReportFiled { report: Box::new(report("r2", "a", "needs_human", 21)) }] {
                items.apply("a", &change, 22);
            }
        });
        assert_eq!(recorded(&h).len(), 1);
        // The next change of the track shows what it lacks
        h.update(|s| s.waits.insert("w".into(), wait("w", "a", 30)));
        check(&h);
        assert_eq!(open(&h).len(), 2);
    }

    /// Any order of what sessions and the operator do: what is open in the
    /// store is open in one track, by the same member, and nothing else is.
    #[test]
    fn the_tracks_hold_what_the_store_holds_after_any_changes() {
        for seed in 1..=6u64 {
            let d = tempfile::tempdir().unwrap();
            let mut h = harness(d.path());
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut pick = move |n: u64| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x % n
            };
            for step in 1..=120u64 {
                let (a, b, what) = (pick(5), pick(5), pick(20));
                let (sa, sb) = (format!("s{a}"), format!("s{b}"));
                h.update(|s| match what {
                    0 | 1 => {
                        s.sessions.entry(sa).or_insert_with(|| row(None, step));
                    }
                    2 | 3 if a != b && s.sessions.contains_key(&sb) => {
                        s.sessions.entry(sa).or_insert_with(|| row(None, step)).supervisor = Some(sb);
                    }
                    4 => {
                        s.sessions.entry(sa).and_modify(|t| t.supervisor = None);
                    }
                    5 if s.sessions.contains_key(&sa) => s.set_state_as(&sa, ENDED, seq::Source::Exit),
                    6 if s.sessions.get(&sa).is_some_and(|t| t.state == ENDED) => {
                        s.remember_ended(&sa, now_ms());
                        s.sessions.remove(&sa);
                    }
                    7 | 8 if s.sessions.contains_key(&sa) => s.reports.push(report(&format!("r{step}"), &sa, ["needs_human", "done", "status"][b as usize % 3], step)),
                    9 => {
                        let open = s.reports.iter().find(|r| r.asks()).map(|r| r.id.clone());
                        open.iter().for_each(|id| s.close_report(id, ANSWERED));
                    }
                    10 if s.sessions.contains_key(&sa) => {
                        s.waits.insert(format!("w{step}"), wait(&format!("w{step}"), &sa, step));
                    }
                    11 => s.waits.values_mut().filter(|w| w.cleared == 0).take(1).for_each(|w| w.cleared = step),
                    12 if s.sessions.contains_key(&sa) => {
                        let needs = &mut s.cockpit.parts.entry(sa).or_default().needs;
                        needs.retain(|n| n.id != sb);
                        needs.push(need(&sb, step));
                    }
                    13 => {
                        for n in s.cockpit.parts.get_mut(&sa).into_iter().flat_map(|p| &mut p.needs).filter(|n| n.open()).take(1) {
                            n.closed = Some(cockpit::Closed { outcome: "answered".into(), at: now_ms(), ..Default::default() });
                        }
                    }
                    14 | 15 if s.sessions.contains_key(&sa) => {
                        let id = format!("m{step}");
                        s.messages.insert(id.clone(), Message { expects_reply: b == 0, ..message(&id, &sb, &sa, step) });
                    }
                    16 => drop(s.take_unread(&sa)),
                    // A read that is taken back, and an answer, whichever came first
                    17 => {
                        let some: Vec<String> = s.messages.values().filter(|m| m.to == sa).map(|m| m.id.clone()).take(2).collect();
                        s.untake(&some);
                        s.messages.values_mut().filter(|m| m.to == sb && m.expects_reply).for_each(|m| m.answered = true);
                    }
                    18 if s.sessions.contains_key(&sa) => drop(s.tasks.insert(format!("t{step}"), task(&format!("t{step}"), &sa, step))),
                    19 => {
                        for t in s.tasks.values_mut().filter(|t| t.session == sa && t.open()).take(1) {
                            (t.state, t.started) = if t.state == "queued" { ("working".into(), step) } else { (["queued", "completed", "failed"][b as usize % 3].into(), 0) };
                        }
                    }
                    _ => {}
                });
                if step % 40 == 0 {
                    check(&h);
                    drop(h);
                    h = harness(d.path());
                    check(&h);
                }
            }
        }
    }
}
