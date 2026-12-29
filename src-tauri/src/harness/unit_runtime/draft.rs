//! A session's draft of a Work start (MCR-822): the Supervisor or a lead narrows the scope with the operator and writes down
//! what the start form asks for, and the operator opens the form filled in with it. A draft is a wish. It starts nothing and
//! gives no right, no folder and no approval: what the operator sends from the form goes the way of every start, checked
//! again value by value, and only the app's native question starts it.
//!
//! A draft never changes. Another one for the same source is a new one with a new id, so a start that names the draft its
//! form was filled from is refused once a later one took its place. `SERIAL` holds a start from its check to its end, and a
//! draft is stored or taken back under it too
use super::{CheckCommand, plan::{blank, unseen, Agreed}, question::LABEL, Harness, Request, RunSource, SERIAL};
use crate::harness::{current_of, label, registered, Message, Store, Tracked, ENDED};
use crate::runner::{self, lock, now_ms};
use crate::{refs, secret_shape::looks_secret};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

/// How long one stands, in ms
const LIFE: u64 = 7 * 24 * 60 * 60 * 1000;
/// Of one session, and in all
const EACH: usize = 5;
const ALL: usize = 20;
pub(super) const GONE: &str = "The draft this form was filled from was replaced, withdrawn or used, or it is over 7 days old. Nothing started. Close the form and open the draft that is there now, or start without one.";
const SAYS: &str = "A draft starts nothing and gives no rights. The operator finds it in Needs you and in Work, can change every value, and alone starts the unit from the form.";
/// Who may prepare one, as each refusal ends
const WHO: &str = "The Supervisor can, a lead directly under it, and a session the operator started in Live with a lead or supervisor profile or with none. The operator can also open the Work unit form in Work and fill it in there.";

/// Stored under its id. The text is checked before it gets here, and by the start again
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Draft {
    /// The session that prepared it. After a restart, or a resume from Past, it is one of the former ids of that session
    session: String,
    /// What that session was called then: a later name changes nothing the operator approves
    by: String,
    at: u64,
    source: RunSource,
    /// The memory a Work item is of (`Harness::sign_in_id`): the same name in another memory can be another item
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sign_in_id: Option<String>,
    /// None of these fields has to be named: the operator fills in what is missing
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    check_command: Option<CheckCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ci_environment: Option<String>,
    plan: Agreed,
    #[serde(default, skip_serializing_if = "super::Choices::is_empty")]
    choices: super::Choices,
}

type Proposal = (RunSource, [Option<String>; 4], Option<CheckCommand>, Agreed);

impl Draft {
    fn stands(&self, now: u64) -> bool {
        // One of the future is of a clock that was wrong: it would stay for as long
        self.at <= now && now - self.at < LIFE
    }

    fn is_of(&self, me: &str, t: Option<&Tracked>) -> bool {
        self.session == me || t.is_some_and(|t| t.former_ids.contains(&self.session))
    }

    pub(super) fn by(&self) -> &str {
        &self.by
    }

    /// Every value, for the form and for the session it is of. No reader takes it for more than text
    fn shown(&self, id: &str) -> Value {
        json!({"id":id,"by":self.by,"at":self.at,"until":self.at + LIFE,"reference":self.source.reference(),"source":self.source,
            "checkout":self.checkout,"base":self.base,"checkCommand":self.check_command,"localBuild":self.local_build,"ciEnvironment":self.ci_environment,
            "choices":self.choices,"scopeIn":self.plan.scope_in,"scopeOut":self.plan.scope_out,"criteria":self.plan.criteria})
    }

    /// The values of a call, each checked as one of the page: by the parse of the request the form would send
    fn asked(args: &Value) -> Result<Proposal, String> {
        let word = |name: &str| match &args[name] {
            Value::Null => Ok(None),
            Value::String(s) if !blank(s) && !s.chars().any(unseen) => Ok(Some(s.trim().to_owned())),
            _ => Err(format!("{name}: one plain line of text, or leave it out")),
        };
        let lines = |name: &str| serde_json::from_value::<Option<Vec<String>>>(args[name].clone()).map(Option::unwrap_or_default).map_err(|_| format!("{name}: a list of lines"));
        let jira_key = word("jira_key")?;
        let source = match (word("work_item")?, jira_key) {
            (None, Some(key)) => RunSource::Jira { key },
            (Some(item), jira_key) => {
                let (project, id) = item.rsplit_once('/').ok_or("work_item: a Work item with its project, like demo/w-12")?;
                RunSource::WorkItem { project: project.into(), id: id.into(), jira_key }
            }
            (None, None) => return Err("Name what the unit is for: jira_key, like MCR-1, or work_item, like demo/w-12".into()),
        };
        let plan = Agreed { scope_in: lines("scope_in")?, scope_out: lines("scope_out")?, criteria: lines("criteria")? };
        if plan.scope_in.is_empty() || plan.criteria.is_empty() {
            return Err("Narrow the scope with the operator first. A draft has at least one line in scope_in and one in criteria.".into());
        }
        let place = [word("checkout")?, word("base")?, word("local_build")?, word("ci_environment")?];
        // The app compares it with the opened folders by its text
        if place[0].as_ref().is_some_and(|dir| Path::new(dir).components().any(|part| part == std::path::Component::ParentDir)) {
            return Err("checkout: the full path of the folder, without ..".into());
        }
        // The lead reads them as the operator's own words, so a session names none that the app's question would cut
        for (name, value) in [("local_build", &place[2]), ("ci_environment", &place[3])] {
            if value.as_ref().is_some_and(|text| text.chars().count() > LABEL) {
                return Err(format!("{name}: at most {LABEL} characters, which is what the app's question shows whole. Put what else has to pass into criteria"));
            }
        }
        // What nobody named is checked as something plain, and stays unnamed
        let or = |n: usize, plain: &str| place[n].clone().unwrap_or_else(|| plain.to_owned());
        let checked = Request::parse(json!({"action":"status","revision":"draft","repository":or(0, if cfg!(windows) { r"C:\draft" } else { "/draft" }),
            "base":or(1, "main"),"localBuild":or(2, "local"),"ciEnvironment":or(3, "none"),"source":source,"checkCommand":args["check_command"],"plan":plan}))?;
        checked.base_name()?;
        Ok((source, place, checked.check_command, checked.plan.ok_or("Name the scope and the criteria")?))
    }
}

/// Whether this session may prepare a draft: the service's own row of the caller decides, never what the call says. An error
/// says why not and what the operator can do
fn may_prepare(t: Option<&Tracked>, me: &str, root: Option<&str>) -> Result<(), String> {
    let refused = |why: &str| Err(format!("Refused: {why}. {WHO}"));
    let Some(t) = t.filter(|t| registered(t) && t.state != ENDED) else { return refused("Agent MCR has no record of this session's start") };
    if t.unit_run.is_some() {
        return refused("this session is a member of an agent unit, which works to the manifest its own unit was started with");
    }
    if root == Some(me) {
        return Ok(());
    }
    let role = t.agent_profile.as_ref().map(|p| p.role.as_str());
    if let Some(above) = &t.supervisor {
        return match root == Some(above.as_str()) && role == Some("lead") {
            true => Ok(()),
            false => refused("this session works for another one, and is no lead directly under the Supervisor. Give the session you work for your proposal"),
        };
    }
    if !t.by_operator || t.created_by.is_some() {
        return refused("the operator did not start this session in Live, or did so before Agent MCR kept a mark of it. They can start a new one there, or connect a session with a lead profile to the Supervisor");
    }
    match role {
        None | Some("lead" | "supervisor") => Ok(()),
        Some(_) => refused("this session's profile is of another role than lead or supervisor"),
    }
}

impl Store {
    /// The draft with this id, while it stands
    pub(super) fn draft(&self, id: &str, now: u64) -> Option<&Draft> {
        self.drafts.get(id).filter(|d| d.stands(now))
    }

    pub(in crate::harness) fn drop_old_drafts(&mut self, now: u64) {
        self.drafts.retain(|_, d| d.stands(now));
    }

    /// Those of one session, the latest first
    fn drafts_of(&self, me: &str, now: u64) -> Vec<(&String, &Draft)> {
        let t = self.sessions.get(me);
        let mut own: Vec<_> = self.drafts.iter().filter(|(_, d)| d.stands(now) && d.is_of(me, t)).collect();
        own.sort_by_key(|(_, d)| std::cmp::Reverse(d.at));
        own
    }

    /// Stores a draft in place of the session's own for the same source. Answers its id, and whether it replaced one
    fn prepare(&mut self, me: &str, draft: Draft) -> Result<(String, bool), String> {
        let now = draft.at;
        self.drop_old_drafts(now);
        let own = self.drafts_of(me, now);
        let earlier: Vec<String> = own.iter().filter(|(_, d)| d.source.reference() == draft.source.reference()).map(|(id, _)| (*id).clone()).collect();
        if earlier.is_empty() && own.len() >= EACH {
            return Err(format!("Refused: this session has {EACH} drafts. Withdraw one that is no longer wanted: status lists them."));
        }
        if earlier.is_empty() && self.drafts.len() >= ALL {
            return Err(format!("Refused: there are {ALL} drafts, the most Agent MCR keeps. One ends when a unit is started from it, when its session withdraws it, or after 7 days."));
        }
        for id in &earlier {
            self.drafts.remove(id);
        }
        let id = runner::random_id();
        self.drafts.insert(id.clone(), draft);
        Ok((id, !earlier.is_empty()))
    }

    /// For the lists of the app: which drafts wait for the operator, and none of their text
    pub(in crate::harness) fn drafts_waiting(&self, now: u64) -> Value {
        let current = current_of(&self.sessions);
        let mut all: Vec<_> = self.drafts.iter().filter(|(_, d)| d.stands(now)).collect();
        all.sort_by_key(|(_, d)| d.at);
        json!(all.iter().map(|(id, d)| json!({"id":id,"by":d.by,"session":current.get(&d.session),"reference":d.source.reference(),"at":d.at})).collect::<Vec<_>>())
    }
}

impl Harness {
    /// The tool `unit_draft`. `me` is the caller as its process gave it
    pub(in crate::harness) fn unit_draft(&self, me: &str, args: &Value, under: &refs::Entered) -> Result<Value, String> {
        const FIELDS: [&str; 12] = ["check_command", "choices", "jira_key", "work_item", "checkout", "base", "local_build", "ci_environment", "scope_in", "scope_out", "criteria", "action"];
        self.check_units_on()?;
        let root = Self::root_of(&self.runner_sessions()?);
        let allowed = |s: &Store| {
            may_prepare(s.sessions.get(me), me, root.as_deref())?;
            if s.restarting.contains(me) {
                return Err("Session restarting. Retry in the replacement session".into());
            }
            Ok::<(), String>(())
        };
        allowed(&lock(&self.store))?;
        let fields = args.as_object().ok_or("Expected an object")?;
        let action = args["action"].as_str().unwrap_or_default();
        let known: &[&str] = match action {
            "prepare" => &FIELDS,
            "status" => &["action"],
            "withdraw" => &["action", "draft"],
            _ => return Err("action is one of prepare, status, withdraw".into()),
        };
        if let Some(other) = fields.keys().find(|k| !known.contains(&k.as_str())) {
            let other: String = other.chars().filter(|c| !c.is_control()).take(40).collect();
            return Err(format!("{action} takes no {other:?}. A draft is always this session's own"));
        }
        let own = |s: &Store| s.drafts_of(me, now_ms()).into_iter().map(|(id, d)| d.shown(id)).collect::<Vec<_>>();
        match action {
            "status" => Ok(json!({"drafts":own(&lock(&self.store)),"says":SAYS})),
            "withdraw" => {
                let id = args["draft"].as_str().ok_or("draft: the id that prepare or status gave")?;
                let _guard = SERIAL.lock().map_err(|_| "Units state unavailable")?;
                self.update(|s| {
                    allowed(s)?;
                    if !s.drafts_of(me, now_ms()).iter().any(|(mine, _)| *mine == id) {
                        return Err("This session has no such draft: it was replaced, used or withdrawn, or it is over 7 days old".to_owned());
                    }
                    s.drafts.remove(id);
                    Ok(json!({"withdrawn":id,"drafts":own(s)}))
                })
            }
            _ => {
                let (source, [checkout, base, local_build, ci_environment], check_command, plan) = Draft::asked(args)?;
                let choices: super::Choices = serde_json::from_value(args.get("choices").cloned().unwrap_or_else(|| json!({})))
                    .map_err(|_| "choices: model and effort by member")?;
                super::choices::check(&choices)?;
                // Before every lock: which memory the item is of
                let sign_in_id = match &source {
                    RunSource::Jira { .. } => None,
                    RunSource::WorkItem { .. } => Some(self.sign_in_id(&refs::Declared::of(&json!({}), under)?.under)
                        .ok_or("Memory is not connected, so nobody can say which item this is. Name the Jira issue instead with jira_key, or ask the operator to connect memory in Settings.")?),
                };
                let home = self.launch_home()?;
                let _guard = SERIAL.lock().map_err(|_| "Units state unavailable")?;
                let (id, replaced) = self.update(|s| {
                    allowed(s)?;
                    let by = s.sessions.get(me).map(|t| named(t, me, &home)).unwrap_or_default();
                    s.prepare(me, Draft { choices, session: me.to_owned(), by, at: now_ms(), source, sign_in_id, checkout, base, local_build, ci_environment, check_command, plan })
                })?;
                Ok(json!({"draft":lock(&self.store).draft(&id, now_ms()).map(|d| d.shown(&id)),"replaced":replaced,"says":SAYS}))
            }
        }
    }

    /// One draft for the start form, by the id of its row. The app takes the checkout out where it was not granted
    pub(in crate::harness) fn draft_for_form(&self, id: &str) -> Result<Value, String> {
        self.check_units_on()?;
        let draft = lock(&self.store).draft(id, now_ms()).cloned().ok_or("This draft was replaced, withdrawn or used, or it is over 7 days old.")?;
        let mut out = draft.shown(id);
        // The sign-in of now, where it is still the one the item was named under: the check needs it (`read_under`)
        if draft.sign_in_id.is_some() {
            let now = self.sign_in();
            out["signIn"] = json!((self.sign_in_id(&now) == draft.sign_in_id).then_some(now));
        }
        Ok(out)
    }

    /// Who prepared the draft a check or a start names, for its manifest. None for a start without one. For a start the
    /// caller holds `SERIAL`, so the draft is there until the start ends
    pub(super) fn prepared_by(&self, r: &Request) -> Result<Option<String>, String> {
        let Some(id) = &r.draft else { return Ok(None) };
        lock(&self.store).draft(id, now_ms()).map(|d| Some(d.by().to_owned())).ok_or_else(|| GONE.into())
    }

    /// A unit was started from the draft: it ends, and the session that prepared it is told which run it is. The caller
    /// holds `SERIAL`
    pub(super) fn draft_used(&self, r: &Request, run: &str) {
        let (Some(id), Some(source)) = (&r.draft, &r.source) else { return };
        let to = self.update(|s| {
            let draft = s.drafts.remove(id)?;
            let to = current_of(&s.sessions).get(&draft.session).cloned()?;
            s.sessions.get(&to).filter(|t| t.state != ENDED)?;
            // Fixed words around a reference and an id that the service checked and made
            let text = format!("The operator started a unit for {} from the work manifest you prepared: run {run}. This gives you no access to the run.", source.reference());
            s.post(Message { to: to.clone(), text, ..Message::default() });
            Some(to)
        });
        if let Some(to) = to {
            self.nudge(&to);
        }
    }
}

/// What the operator is told a draft is from. A name that the run's record may not keep is left out for the id
fn named(t: &Tracked, me: &str, home: &Path) -> String {
    let (name, home) = (label(t), home.to_string_lossy());
    let name: String = name.chars().filter(|c| !unseen(*c)).collect();
    match name.trim() {
        name if blank(name) => me.to_owned(),
        name if looks_secret(name) || home.len() > 1 && name.contains(&*home) => me.to_owned(),
        name => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call() -> Value {
        json!({"action":"prepare","jira_key":"MCR-1","scope_in":["The words of the form"],"scope_out":["The colours"],"criteria":["The form says Start","The old word is gone"]})
    }

    fn with(change: Value) -> Value {
        let mut args = call();
        for (key, value) in change.as_object().unwrap() {
            args[key] = value.clone();
        }
        args
    }

    fn draft(me: &str, key: &str, at: u64) -> Draft {
        let (source, [checkout, base, local_build, ci_environment], check_command, plan) = Draft::asked(&with(json!({"jira_key":key}))).unwrap();
        Draft { choices: Default::default(), session: me.into(), by: "Backlog lead".into(), at, source, sign_in_id: None, checkout, base, local_build, ci_environment, check_command, plan }
    }

    fn row(role: Option<&str>) -> Tracked {
        let agent_profile = role.map(|role| crate::profiles::ProfileRef { id: format!("{role}@claude"), version: 1, role: role.into(), digest: "d".into(), ..Default::default() });
        Tracked { profile: "claude".into(), state: "idle".into(), agent_profile, ..Tracked::default() }
    }

    #[test]
    fn each_class_of_session_may_prepare_or_is_told_why_not() {
        let own = |role| Tracked { by_operator: true, ..row(role) };
        let below = |above: &str, role| Tracked { supervisor: Some(above.into()), ..row(role) };
        for (what, t) in [
            ("the operator's own, with no profile", own(None)),
            ("the operator's own lead", own(Some("lead"))),
            ("the operator's own supervisor profile", own(Some("supervisor"))),
            ("a lead directly under the Supervisor", below("root", Some("lead"))),
            ("the operator's own lead, connected to the Supervisor later", Tracked { by_operator: true, ..below("root", Some("lead")) }),
        ] {
            assert_eq!(may_prepare(Some(&t), "me", Some("root")), Ok(()), "{what}");
        }
        assert_eq!(may_prepare(Some(&row(None)), "root", Some("root")), Ok(()), "the Supervisor");
        for (what, t, why) in [
            ("a lead under a lead", below("lead", Some("lead")), "works for another one"),
            ("an executor of the Supervisor", below("root", Some("implementer")), "works for another one"),
            ("an executor with no profile", below("root", None), "works for another one"),
            ("the operator's own session once it works for a lead", Tracked { by_operator: true, ..below("lead", None) }, "works for another one"),
            ("a member of a unit", Tracked { unit_run: Some("r".into()), ..below("root", Some("lead")) }, "member of an agent unit"),
            ("a member of a unit, with the operator's mark", Tracked { unit_run: Some("r".into()), ..own(Some("lead")) }, "member of an agent unit"),
            ("the operator's own implementer", own(Some("implementer")), "another role"),
            ("the operator's own validator", own(Some("validator")), "another role"),
            ("one the operator did not start", row(None), "did not start this session in Live"),
            ("a lead the operator did not start", row(Some("lead")), "did not start this session in Live"),
            ("one another session started", Tracked { created_by: Some("lead".into()), ..own(None) }, "did not start this session in Live"),
            ("one that ended", Tracked { state: ENDED.into(), ..own(None) }, "no record"),
            ("one with no record of its start", Tracked { by_operator: true, ..Tracked::default() }, "no record"),
        ] {
            let refused = may_prepare(Some(&t), "me", Some("root")).unwrap_err();
            assert!(refused.contains(why) && refused.ends_with(WHO), "{what}: {refused}");
        }
        assert!(may_prepare(None, "me", Some("root")).is_err());
        // With no Supervisor running nobody is a lead under it
        assert!(may_prepare(Some(&below("root", Some("lead"))), "me", None).is_err());
    }

    #[test]
    fn every_value_of_a_draft_is_checked_as_one_of_the_page() {
        let (source, place, command, plan) = Draft::asked(&with(json!({"base":" main ","work_item":"demo/w-12"}))).unwrap();
        assert_eq!(source, RunSource::WorkItem { project: "demo".into(), id: "w-12".into(), jira_key: Some("MCR-1".into()) });
        assert!(command.is_none());
        assert_eq!(place, [None, Some("main".to_owned()), None, None], "what nobody named stays unnamed");
        assert_eq!((plan.scope_in.len(), plan.scope_out.len(), plan.criteria.len()), (1, 1, 2));

        let long = "x".repeat(301);
        let secret = format!("the token is ghp_{}", "a1B2".repeat(9));
        for bad in ["", "two\nlines", "a\u{1b}[31mred", "a\u{202e}b", "a\u{200b}b", "a\u{3164}b", "\u{fe0f}", &long, &secret] {
            for list in ["scope_in", "scope_out", "criteria"] {
                let why = Draft::asked(&with(json!({list: ["fine", bad]}))).unwrap_err();
                assert!(!why.contains("ghp_") && !why.contains('\u{202e}'), "{why}");
            }
            for word in ["check_command", "jira_key", "work_item", "checkout", "base", "local_build", "ci_environment"] {
                let refused = Draft::asked(&with(json!({word: bad})));
                assert!(refused.is_err(), "{word}: {bad:?}");
            }
        }
        let lines = |n: usize| vec!["a line"; n];
        for (change, taken) in [
            (json!({"scope_in":lines(10),"scope_out":lines(10),"criteria":lines(20)}), true),
            (json!({"scope_in":lines(11)}), false),
            (json!({"scope_out":lines(11)}), false),
            (json!({"criteria":lines(21)}), false),
            (json!({"scope_in":[]}), false),
            (json!({"criteria":[]}), false),
            (json!({"criteria":null}), false),
            (json!({"criteria":"one"}), false),
            (json!({"scope_out":null}), true),
            (json!({"jira_key":null}), false),
            (json!({"jira_key":"not a key"}), false),
            (json!({"work_item":"w-12"}), false),
            (json!({"work_item":"demo/../w-12"}), false),
            (json!({"checkout":"relative/path"}), false),
            (json!({"checkout":if cfg!(windows) { r"C:\opened\repo" } else { "/opened/repo" }}), true),
            (json!({"checkout":if cfg!(windows) { r"C:\opened\..\other" } else { "/opened/../other" }}), false),
            (json!({"base":"--upload-pack=x"}), false),
            (json!({"local_build":7}), false),
            (json!({"check_command":"a".repeat(160)}), true),
            (json!({"check_command":"a".repeat(161)}), false),
            (json!({"check_command":" test"}), false),
            (json!({"check_command":false}), false),
        ] {
            assert_eq!(Draft::asked(&with(change.clone())).is_ok(), taken, "{change}");
        }
    }

    /// The operator may type a longer one in the form, which shows it whole. A session's own must fit the native question
    #[test]
    fn a_build_or_an_environment_of_a_draft_is_one_the_question_shows_whole() {
        for name in ["local_build", "ci_environment"] {
            let fits = "x".repeat(LABEL);
            assert!(Draft::asked(&with(json!({name: fits}))).is_ok());
            let why = Draft::asked(&with(json!({name: format!("{fits}x")}))).unwrap_err();
            assert!(why.starts_with(&format!("{name}: at most 50 characters")) && why.contains("the app's question shows whole"), "{why}");
        }
    }

    #[test]
    fn drafts_are_limited_replaced_and_over_after_seven_days() {
        let now = 10 * LIFE;
        let mut s = Store::default();
        let (first, replaced) = s.prepare("a", draft("a", "MCR-1", now)).unwrap();
        assert!(!replaced);
        // The same source of another session is another draft
        s.prepare("b", draft("b", "MCR-1", now)).unwrap();
        let (second, replaced) = s.prepare("a", draft("a", "MCR-1", now)).unwrap();
        assert!(replaced && first != second && s.draft(&first, now).is_none() && s.drafts.len() == 2);
        for n in 2..=EACH {
            s.prepare("a", draft("a", &format!("MCR-{n}"), now)).unwrap();
        }
        assert!(s.prepare("a", draft("a", "MCR-9", now)).unwrap_err().contains("this session has 5 drafts"));
        // At the limit a new one can still take the place of an old one
        let (last, replaced) = s.prepare("a", draft("a", "MCR-1", now)).unwrap();
        assert!(replaced && s.drafts_of("a", now).len() == EACH);
        // In all
        for n in s.drafts.len()..ALL {
            s.prepare(&format!("s{n}"), draft(&format!("s{n}"), "MCR-1", now)).unwrap();
        }
        assert!(s.prepare("z", draft("z", "MCR-1", now)).unwrap_err().contains("there are 20 drafts"));
        assert_eq!(s.drafts.len(), ALL);
        // Seven days later none is read, and the next one is stored in an empty list
        assert!(s.draft(&last, now + LIFE - 1).is_some() && s.draft(&last, now + LIFE).is_none());
        assert_eq!((s.drafts_of("a", now + LIFE).len(), s.drafts_waiting(now + LIFE)), (0, json!([])));
        s.prepare("z", draft("z", "MCR-1", now + LIFE)).unwrap();
        assert_eq!(s.drafts.len(), 1);
        // One dated in the future by a wrong clock does not stand for as long
        assert!(!draft("a", "MCR-1", now + 1).stands(now));
    }

    #[test]
    fn a_draft_stays_with_its_session_after_a_restart_of_it() {
        let mut s = Store::default();
        s.sessions.insert("new".into(), Tracked { former_ids: vec!["old".into()], ..row(None) });
        s.sessions.insert("other".into(), row(None));
        let (id, _) = s.prepare("old", draft("old", "MCR-1", 5)).unwrap();
        assert_eq!(s.drafts_of("new", 5).iter().map(|(id, _)| *id).collect::<Vec<_>>(), [&id]);
        assert!(s.drafts_of("other", 5).is_empty());
        // The list of the app names the session of now, and no text of the draft
        assert_eq!(s.drafts_waiting(5), json!([{"id":id,"by":"Backlog lead","session":"new","reference":"jira:MCR-1","at":5}]));
        let (_, replaced) = s.prepare("new", draft("new", "MCR-1", 6)).unwrap();
        assert!(replaced && s.drafts.len() == 1);
    }

    #[test]
    fn a_name_the_record_may_not_keep_is_not_what_the_operator_reads() {
        let called = |name: &str| named(&Tracked { name: name.into(), ..row(None) }, "me", Path::new("/Users/someone"));
        assert_eq!(called("Backlog \u{202e}lead"), "Backlog lead");
        assert_eq!(called("in /Users/someone/work"), "me");
        assert_eq!(called(&format!("ghp_{}", "a1B2".repeat(9))), "me");
        for nothing in ["\u{200b}", "\u{3164}", "\u{2800} \u{115f}", "\u{fe0f}"] {
            assert_eq!(called(nothing), "me", "{nothing:?}");
        }
        assert_eq!(called("Ship\u{3164} it \u{2764}\u{fe0f}"), "Ship it \u{2764}\u{fe0f}");
    }

    #[test]
    fn a_local_start_and_a_step_of_a_run_name_no_draft() {
        let ask = |change: Value| {
            let mut r = json!({"action":"status","revision":"shipped","repository":if cfg!(windows) { r"C:\draft" } else { "/draft" },"base":"main","localBuild":"local","ciEnvironment":"none","draft":"a".repeat(32)});
            for (key, value) in change.as_object().unwrap() {
                r[key] = value.clone();
            }
            Request::parse(r).map(|_| ())
        };
        assert_eq!(ask(json!({"source":{"kind":"jira","key":"MCR-1"}})), Ok(()));
        for bad in [json!({"local":true}), json!({}), json!({"source":{"kind":"jira","key":"MCR-1"},"draft":"../a"})] {
            assert!(ask(bad.clone()).is_err(), "{bad}");
        }
    }

    /// The tool over the real service, a runner that starts nothing and real unit code
    #[cfg(unix)]
    mod served {
        use super::super::super::tests::{checked, confirmed, fetched, jira};
        use super::*;
        use crate::harness::tests::{recording_runner, stop_test_runner};
        use std::path::PathBuf;
        use std::sync::{Arc, Mutex};

        struct Desk {
            h: Harness,
            dir: PathBuf,
            repo: PathBuf,
            spawned: Arc<Mutex<Vec<Value>>>,
            server: std::thread::JoinHandle<()>,
            _temp: tempfile::TempDir,
        }

        impl Desk {
            fn new(name: &str) -> Self {
                let base = crate::ipc::test_socket_dir(name);
                std::fs::create_dir_all(&base).unwrap();
                let temp = tempfile::tempdir_in(base).unwrap();
                let dir = dunce::canonicalize(temp.path()).unwrap();
                let repo = dir.join("track/repo");
                fetched(&repo, &crate::worktrees::tests::init(&repo));
                runner::set_consent(&dir, true).unwrap();
                std::fs::write(dir.join("features.json"), r#"{"preset":"alpha"}"#).unwrap();
                let (spawned, server) = recording_runner(&dir, Arc::default(), std::time::Duration::ZERO, false);
                let mut h = Harness::open(&dir);
                h.launch_home = Some(dir.join("home"));
                Desk { h, dir, repo, spawned, server, _temp: temp }
            }

            /// As the operator starts one in Live
            fn live(&self, profile: &str) -> String {
                let id = self.h.control(&json!({"op":"create","profile":profile,"cwd":self.repo,"cols":120,"rows":32})).unwrap()["id"].as_str().unwrap().to_owned();
                self.h.update(|s| s.sessions.get_mut(&id).unwrap().name = "Backlog lead".into());
                id
            }

            fn tool(&self, who: &str, args: Value) -> Result<Value, String> {
                self.h.agent_tool(who, "unit_draft", &args)
            }

            fn prepared(&self, who: &str, args: Value) -> String {
                self.tool(who, args).unwrap()["draft"]["id"].as_str().unwrap().to_owned()
            }

            fn waiting(&self) -> Value {
                self.h.control(&json!({"op":"cockpit"})).unwrap()["drafts"].clone()
            }

            fn form(&self, id: &str) -> Result<Value, String> {
                self.h.control(&json!({"op":"unit_draft","draft":id}))
            }

            /// What the form sends once the operator filled in the rest
            fn request(&self, id: &str) -> Value {
                let form = self.form(id).unwrap();
                let mut request = json!({"action":"status","repository":self.repo,"base":"main","localBuild":"local","ciEnvironment":"test","revision":"shipped"});
                checked(&self.unit(&request).unwrap(), &mut request);
                request["source"] = form["source"].clone();
                request["plan"] = json!({"scopeIn":form["scopeIn"],"scopeOut":form["scopeOut"],"criteria":form["criteria"]});
                request["draft"] = json!(id);
                request
            }

            fn unit(&self, request: &Value) -> Result<Value, String> {
                self.h.control(&json!({"op":"unit_runtime","request":request}))
            }

            fn end(self) {
                stop_test_runner(&self.dir, self.server);
            }
        }

        #[test]
        fn the_service_takes_the_caller_from_its_record_and_not_from_the_call() {
            let desk = Desk::new("mcr822c");
            let own = desk.live("claude");
            let choices = json!({"engineer":{"model":"sonnet","effort":"medium"}});
            let draft = desk.prepared(&own, with(json!({"choices":choices})));
            assert_eq!(desk.form(&draft).unwrap()["choices"], choices);
            for bad in [json!({"model":"--flag"}), json!({"effort":"unknown"}), json!({"role":"lead"})] {
                assert!(desk.tool(&own, with(json!({"choices":{"engineer":bad}}))).is_err());
            }
            let worker = desk.h.agent_tool(&own, "executor_create", &json!({"profile":"claude"})).unwrap()["id"].as_str().unwrap().to_owned();
            let started = desk.h.tool("session_create", &json!({"profile":"claude","cwd":desk.repo})).unwrap()["id"].as_str().unwrap().to_owned();
            let engineer = desk.live("implementer@claude-opus");
            for who in [&worker, &started, &engineer, &"nobody".to_owned()] {
                for args in [call(), json!({"action":"status"}), json!({"action":"withdraw","draft":draft})] {
                    assert!(desk.tool(who, args).unwrap_err().ends_with(WHO));
                }
            }
            // The Supervisor is who the runner says it is
            desk.h.runner(json!({"op":"test-set","id":started,"set":{"meta":{"profile":"claude","role":"supervisor"}}})).unwrap();
            desk.prepared(&started, call());
            // A call that names another session is refused, and another's draft is not there for it
            for name in ["session", "me", "from", "by"] {
                assert!(desk.tool(&started, with(json!({name: own}))).unwrap_err().contains("always this session's own"), "{name}");
            }
            assert!(desk.tool(&started, json!({"action":"withdraw","draft":draft})).unwrap_err().contains("no such draft"));
            assert_eq!(desk.tool(&started, json!({"action":"status"})).unwrap()["drafts"].as_array().unwrap().len(), 1);
            assert_eq!(desk.tool(&own, json!({"action":"status"})).unwrap()["drafts"][0]["id"], json!(draft));
            assert_eq!(desk.waiting().as_array().unwrap().len(), 2);
            desk.end();
        }

        #[test]
        fn a_draft_outlives_the_service_and_the_session_and_a_bad_one_costs_itself() {
            let desk = Desk::new("mcr822r");
            let own = desk.live("claude");
            let id = desk.prepared(&own, with(json!({"checkout":"/not/granted","base":"main","check_command":"make  test"})));
            assert_eq!(desk.form(&id).unwrap()["checkCommand"], "make  test");
            // Nothing started, and the folder it names was not looked at
            assert_eq!(lock(&desk.spawned).len(), 1);
            let new = desk.h.tool("session_restart", &json!({"session":own,"force":true})).unwrap()["id"].as_str().unwrap().to_owned();
            assert_eq!(desk.tool(&new, json!({"action":"status"})).unwrap()["drafts"][0]["id"], json!(id));
            assert_eq!(desk.waiting()[0]["session"], json!(new));

            let file = desk.dir.join(crate::harness::STATE_FILE);
            let mut state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            assert_eq!(state["sessions"][&new]["byOperator"], true, "a restart keeps who started it");
            let (store, lost) = crate::harness::read_store(state.to_string().as_bytes()).unwrap();
            assert_eq!((store.draft(&id, now_ms()).unwrap().shown(&id), lost), (desk.form(&id).unwrap(), Vec::<String>::new()));
            state["drafts"]["bad"] = json!({"session":own,"by":7});
            let (store, lost) = crate::harness::read_store(state.to_string().as_bytes()).unwrap();
            assert!(store.draft(&id, now_ms()).is_some());
            assert_eq!(lost, ["drafts: bad"]);

            // Withdrawn, it is nowhere
            let gone = desk.tool(&new, json!({"action":"withdraw","draft":id})).unwrap();
            assert_eq!((&gone["withdrawn"], &gone["drafts"]), (&json!(id), &json!([])));
            assert!(desk.form(&id).is_err() && desk.waiting() == json!([]));
            desk.end();
        }

        /// From a Jira key, with memory off all the way (MCR-797)
        #[test]
        fn a_start_from_a_draft_gives_the_lead_its_criteria_and_ends_the_draft() {
            let desk = Desk::new("mcr822s");
            let own = desk.live("claude");
            let id = desk.prepared(&own, call());
            let mut request = desk.request(&id);
            // The operator changed a line: theirs is what counts
            request["plan"]["criteria"][1] = json!("The old word is nowhere");
            let check = desk.unit(&request).unwrap();
            assert_eq!(check["manifest"]["approved"]["preparedBy"], "Backlog lead");
            assert_eq!(check["manifest"]["approved"]["plan"]["criteria"], request["plan"]["criteria"]);
            request["action"] = json!("start");
            let mut request = confirmed(&desk.h, &request);
            let unnamed = |request: &Value| {
                let mut other = request.clone();
                other.as_object_mut().unwrap().remove("draft");
                other
            };
            // The approval is of this preparer's manifest: the same values without the draft are another one
            assert!(desk.unit(&unnamed(&request)).is_err());
            let before = lock(&desk.spawned).len();
            let started = desk.unit(&request).unwrap()["started"].clone();
            let (run, lead) = (started["runId"].as_str().unwrap(), started["session"].as_str().unwrap());
            assert_eq!(lock(&desk.spawned).len(), before + 1);
            // No text of the draft is in the lead's launch: it reads it with its tool
            assert!(!lock(&desk.spawned)[before]["argv"].to_string().contains("old word"));
            let read = desk.h.agent_tool(lead, "unit", &json!({"action":"manifest"})).unwrap();
            assert!(read.to_string().contains("The old word is nowhere"), "{read}");
            // Version 1 is there: the first engineer starts with nothing recorded before it
            desk.h.agent_tool(lead, "unit", &json!({"action":"engineer"})).unwrap();

            assert!(desk.form(&id).is_err() && desk.waiting() == json!([]));
            let inbox = desk.h.agent_tool(&own, "read_inbox", &json!({})).unwrap()["messages"].clone();
            assert_eq!(inbox.as_array().unwrap().len(), 1, "{inbox}");
            assert_eq!(inbox[0]["text"], format!("The operator started a unit for jira:MCR-1 from the work manifest you prepared: run {run}. This gives you no access to the run."));
            // And it has none
            assert!(desk.h.agent_tool(&own, "unit", &json!({"action":"manifest","run":run})).is_err());
            // The draft is used up
            request["draft"] = json!(id);
            assert_eq!(desk.unit(&request).unwrap_err(), GONE);
            desk.end();
        }

        /// The operator can open it again: only a start that was confirmed uses it up
        #[test]
        fn a_draft_stays_after_a_start_that_was_refused_or_not_confirmed() {
            let desk = Desk::new("mcr822k");
            let own = desk.live("claude");
            let id = desk.prepared(&own, call());
            let form = desk.form(&id).unwrap();
            let mut request = desk.request(&id);
            request["action"] = json!("start");
            let request = confirmed(&desk.h, &request);
            let stays = |way: &str| {
                assert_eq!(desk.form(&id).unwrap(), form, "{way}");
                assert_eq!(desk.waiting()[0]["id"], json!(id), "{way}");
                assert_eq!(desk.h.agent_tool(&own, "read_inbox", &json!({})).unwrap()["messages"], json!([]), "{way}");
            };
            let before = lock(&desk.spawned).len();
            let mut other = request.clone();
            other["digest"] = json!("0".repeat(64));
            assert!(desk.unit(&other).is_err());
            assert_eq!(lock(&desk.spawned).len(), before);
            stays("refused");
            desk.h.runner(json!({"op":"test-lose-spawn","hide":true})).unwrap();
            assert!(desk.unit(&request).unwrap_err().contains("Unit launch unconfirmed"));
            assert_eq!(lock(&desk.spawned).len(), before + 1);
            stays("not confirmed");
            desk.end();
        }

        #[test]
        fn a_draft_changed_after_the_check_starts_nothing() {
            let desk = Desk::new("mcr822g");
            let own = desk.live("claude");
            let mut id = desk.prepared(&own, call());
            for way in ["replaced", "withdrawn", "over"] {
                let mut request = desk.request(&id);
                request["action"] = json!("start");
                let request = confirmed(&desk.h, &request);
                let before = lock(&desk.spawned).len();
                match way {
                    "replaced" => assert_eq!(desk.tool(&own, call()).unwrap()["replaced"], true),
                    "withdrawn" => drop(desk.tool(&own, json!({"action":"withdraw","draft":id})).unwrap()),
                    _ => desk.h.update(|s| s.drafts.get_mut(&id).unwrap().at -= LIFE),
                }
                assert_eq!(desk.unit(&request).unwrap_err(), GONE, "{way}");
                assert_eq!(lock(&desk.spawned).len(), before, "{way}");
                // The check says it as well, before the operator is asked
                let mut check = request.clone();
                check["action"] = json!("status");
                for part in ["baseCommit", "manifest", "standing"] {
                    check.as_object_mut().unwrap().remove(part);
                }
                assert!(desk.unit(&check).unwrap().to_string().contains("The draft this form was filled from"), "{way}");
                id = desk.prepared(&own, call());
            }
            desk.end();
        }

        #[test]
        fn a_draft_of_a_work_item_needs_the_memory_it_is_of() {
            let mut desk = Desk::new("mcr822m");
            let own = desk.live("claude");
            let item = || with(json!({"jira_key":null,"work_item":"sample/w-3"}));
            assert!(desk.tool(&own, item()).unwrap_err().starts_with("Memory is not connected"));
            let rig = crate::memory::tests::Rig::signed_in();
            desk.h.memory = rig.memory.clone();
            let id = desk.prepared(&own, item());
            assert_eq!(desk.form(&id).unwrap()["signIn"], json!(desk.h.sign_in()));
            assert_eq!(rig.sent("work_show"), 0, "a draft asks memory nothing");
            // Under another sign-in the same name can be another item
            desk.h.memory.disconnect();
            assert_eq!(desk.form(&id).unwrap()["signIn"], Value::Null);
            // A Jira key has no sign-in to name
            let id = desk.prepared(&own, call());
            assert_eq!((desk.form(&id).unwrap()["source"].clone(), desk.form(&id).unwrap().get("signIn").cloned()), (jira("MCR-1"), None));
            desk.end();
        }

        #[test]
        fn nothing_is_prepared_or_shown_while_units_are_off() {
            let desk = Desk::new("mcr822o");
            let own = desk.live("claude");
            let id = desk.prepared(&own, call());
            std::fs::write(desk.dir.join("features.json"), r#"{"preset":"stable"}"#).unwrap();
            assert!(desk.tool(&own, call()).is_err() && desk.form(&id).is_err());
            assert_eq!(desk.waiting(), json!([]));
            desk.end();
        }
    }
}
