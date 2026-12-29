//! The native question of a Work unit's launch (MCR-795). The page proves nothing, so what the yes gives stands here,
//! one fact to a short line. The rest is in the form under the same digests: a macOS alert does not scroll, and one
//! taller than the screen has its buttons below it.
use super::{hex, manifest, Action, Request, RunSource, STALE};
use crate::task_copy::{one_line, quoted_text};
use serde_json::Value;
use std::collections::BTreeSet;

/// The most lines a question may take. Laid out on macOS 27.3 an alert with these buttons is 134 points and 16 for each
/// line high: 41 lines are 790 points, and a small MacBook screen has about 800
pub(crate) const MOST: usize = 41;
/// Of these, for the runs that lose or regain the unit tool
const RUNS: usize = 8;
/// Characters of a line. Some more of usual text fit
const COLUMNS: usize = 56;

/// Return presses the first button and Escape the one called Cancel, so the approving one is between them, as in
/// `auto_roots::add::DONT`
pub(crate) const CANCEL: &str = "Cancel";

/// What is asked before a launch, and what the launch is then held to: all from the one check made for this question
#[derive(Debug)]
pub(crate) struct Launch {
    pub(crate) text: String,
    /// The button that agrees, and the first one, which does not
    pub(crate) yes: &'static str,
    pub(crate) no: &'static str,
    pub(crate) standing: String,
    pub(crate) covered: Value,
    /// Of a start alone
    pub(crate) manifest: Option<String>,
}

/// The most characters of a build or CI environment name that the question shows whole. Step 2 of the start form shows
/// each whole and says where this cuts one (`QUESTION_LABEL` in runtime.ts)
pub(super) const LABEL: usize = 50;

/// How many lines `text` takes in an alert, counted on the long side: a wide letter counts for two
fn lines(text: &str) -> usize {
    text.split('\n').map(|line| {
        let (mut rows, mut at) = (1, 0);
        for word in line.split(' ') {
            let wide: usize = word.chars().map(|c| if c.is_ascii() && !matches!(c, 'W' | 'M' | '@') || matches!(c, '\u{b7}' | '\u{2019}' | '\u{201c}' | '\u{201d}') { 1 } else { 2 }).sum();
            if at > 0 && at + 1 + wide <= COLUMNS {
                at += 1 + wide;
                continue;
            }
            rows += usize::from(at > 0) + wide.saturating_sub(1) / COLUMNS;
            at = if wide == 0 { 0 } else { (wide - 1) % COLUMNS + 1 };
        }
        rows
    }).sum()
}

/// The open runs an approval takes the unit tool from or gives it back to, every one by name: it holds for all of them.
/// Empty for none, and where nothing is approved
fn runs(status: &Value) -> Result<String, String> {
    let list = |part: &str| status[part].as_array().ok_or(STALE);
    let (loses, regains) = (list("loses")?, list("regains")?);
    if status["approved"] == true {
        return Ok(String::new());
    }
    let ids: BTreeSet<&str> = loses.iter().chain(regains).map(|run| run["runId"].as_str().unwrap_or("?")).collect();
    // As short as the page has them, or as long as it takes to tell them apart
    let short = |id: &str, n: usize| id.chars().take(n).collect::<String>();
    let n = (8..64).find(|n| ids.iter().map(|id| short(id, *n)).collect::<BTreeSet<_>>().len() == ids.len()).unwrap_or(64);
    let mut out = Vec::new();
    for (says, open) in [("Open runs that lose the unit tool", loses), ("Open runs that get the unit tool back", regains)] {
        let named: Vec<String> = open.iter().map(|run| format!("{} for {}", short(run["runId"].as_str().unwrap_or("?"), n), one_line(run["issue"].as_str().unwrap_or("?"), 60))).collect();
        if !named.is_empty() {
            out.push(format!("{says}: {}", named.join(", ")));
        }
    }
    Ok(out.join("\n"))
}

/// Why no launch can ask for this approval now: more runs hang on it than a native question can name
pub(crate) fn too_many_runs(status: &Value) -> Option<String> {
    let named = runs(status).ok()?;
    (lines(&named) > RUNS).then(|| format!(
        "An approval now changes who has the unit tool in {} open runs, more than the app's question can name. End the sessions of some of them in Live, then check again",
        ["loses", "regains"].iter().filter_map(|part| status[part].as_array()).map(Vec::len).sum::<usize>()
    ))
}

impl Request {
    /// What a launch that `gives_approval` does, and what else follows from it
    fn step(&self) -> Option<(String, &'static str)> {
        let run = self.run_id.as_deref();
        Some(match self.action {
            Action::Start => {
                let source = self.source.as_ref()?;
                let beside = source.jira_key().filter(|_| !matches!(source, RunSource::Jira { .. })).map(|key| format!(" (Jira issue {key})"));
                (format!("Start a unit on {}{}", source.reference(), beside.unwrap_or_default()), "")
            }
            Action::Engineer => (format!("Start an engineer for run {}", run?), ""),
            Action::Validate => (format!("Start a validator for run {} at {}", run?, self.head.as_deref()?), ""),
            Action::ReplaceLead => (
                format!("Replace ended lead {} in run {}", self.target.as_deref()?, run?),
                "\nAll counts stay. Engineers of an earlier charter are ended: work that is not committed, or neither merged nor pushed, stays in its folder. A validator of an earlier charter without a verdict is ended too, and counts as lost.",
            ),
            Action::ReplaceValidator => (
                format!("Replace ended validator {} without a verdict in run {} at {}", self.target.as_deref()?, run?, self.head.as_deref()?),
                "\nIt counts as a lost validator.",
            ),
            _ => return None,
        })
    }

    /// The question of a launch that `gives_approval`. `status` is the check made for it, `remote` and `base` are what the
    /// app read itself. An error is a launch that cannot follow, and nothing is asked
    pub(crate) fn launch(&self, status: &Value, remote: &str, base: Option<&crate::git::Base>) -> Result<Launch, String> {
        let start = self.work_start();
        if start {
            self.may_start(status)?;
        }
        self.same_remote(status, remote)?;
        self.unblocked(status)?;
        let standing = status["standing"].as_str().filter(|s| hex(s, 64)).ok_or(STALE)?.to_owned();
        let open = runs(status)?;
        if let Some(why) = too_many_runs(status) {
            return Err(why);
        }
        let covered = self.shown(status)?;
        let auto = status["autoBrief"].as_str().ok_or(STALE)?;
        let charter = self.digest.as_deref().ok_or(STALE)?;
        let (mut step, follows) = self.step().ok_or(STALE)?;
        let known = status["approved"] == true;
        let replaces = matches!(self.action, Action::ReplaceLead | Action::ReplaceValidator);
        let mut parts = vec![if known {
            format!("{step}?\nThe opt-in and the charter are approved already.{follows}")
        } else {
            // The lasting part first
            step[..1].make_ascii_lowercase();
            format!("Approve this repository\u{2019}s opt-in and charter, and {step}?\nIt covers later starts, over restarts, until revoked.{follows}")
        }];
        // A name somebody else may have written: in quotes, it reads as no sentence of the app's
        let label = |text: &str| quoted_text(&one_line(text, LABEL));
        let mut place = format!("{}\nRemote origin {remote}\nBase {} \u{b7} Build {} \u{b7} Deploys to {}", one_line(&self.repository, 160), self.base, label(&self.local_build), label(&self.ci_environment));
        let mut rights = "Lead pushes, opens and merges one PR without asking you.".to_owned();
        let (mut held, mut agreed, mut prepared) = (None, None, None);
        if start {
            let base = base.ok_or("The base branch was not fetched. Check the project again")?;
            place.push_str(&format!("\n{} \u{b7} {}\n{}", base.commit, one_line(base.date.split('T').next().unwrap_or_default(), 10), label(&base.subject)));
            let asked = manifest::asked(self.source.as_ref().ok_or(STALE)?, status, &base.commit, remote)?;
            if asked.check_command != self.check_command || asked.choices != self.choices || asked.plan != self.plan || asked.prepared_by.is_some() != self.draft.is_some() {
                return Err(STALE.into());
            }
            rights.push_str(&format!("\n{}", asked.may));
            (held, agreed, prepared) = (Some(asked.digest), asked.plan, asked.prepared_by);
        }
        parts.push(place);
        parts.push(format!("{rights}\n{auto}"));
        if !open.is_empty() {
            parts.push(open);
        }
        // In one paragraph with what follows them, for a line less
        let mut first = Vec::new();
        if start {
            if let Some(run) = &self.run_id {
                // As short as the form names it: the whole id would take a line more
                first.push(format!("A further attempt: run {} has no merge recorded.", run.get(..8).unwrap_or(run)));
            }
            if matches!(self.source, Some(RunSource::Jira { .. })) {
                first.push("Agent MCR did not check this issue: the lead does first.".into());
            }
            // Any session can take any name: in quotes, and cut to what fits on the line
            if let Some(by) = prepared {
                first.push(format!("Prepared by {}", quoted_text(&one_line(&by, 40))));
            }
            // Counted: 40 lines of text do not fit here, and the form says so
            if let Some(plan) = agreed {
                first.push(format!("Scope lines: {} in, {} out \u{b7} Acceptance criteria: {}", plan.scope_in.len(), plan.scope_out.len(), plan.criteria.len()));
            }
        }
        let place = if start { "step 2 of the form" } else { "Unit runs" };
        // Under one heading: each beside its own name would take a line more
        let digests = held.as_ref().map_or_else(|| format!("Charter {charter}"), |manifest| format!("Charter and manifest:\n{charter}\n{manifest}"));
        first.push(format!("Roles, owner words and the whole charter are in {place}. If any of it changes first, nothing starts.\n{digests}"));
        parts.push(first.join("\n"));
        let text = parts.join("\n\n");
        if lines(&text) > MOST {
            return Err("The app's question for this step would not fit on the screen, so nothing is asked. Shorten the name of the base branch or the address of the remote, or end the sessions of other open runs in Live. Then check again".into());
        }
        let (yes, no) = match (known, replaces) {
            (true, false) => ("Start", "Don\u{2019}t start"),
            (false, false) => ("Approve and start", "Don\u{2019}t start"),
            (true, true) => ("Replace", "Don\u{2019}t replace"),
            (false, true) => ("Approve and replace", "Don\u{2019}t replace"),
        };
        Ok(Launch { text, yes, no, standing, covered, manifest: held })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const REMOTE: &str = "https://github.com/acme/app";

    fn request(action: &str) -> Request {
        // Absolute on the system the test runs on, and about as long on each
        let repository = if cfg!(windows) { r"C:\Users\someone\work\some-project\wt\some-project-main" } else { "/Users/someone/work/some-project/wt/some-project-main" };
        let mut request = json!({"action":action,"repository":repository,"base":"main","localBuild":"npm run build","ciEnvironment":"staging","revision":"shipped","digest":"a".repeat(64)});
        if action == "start" {
            (request["source"], request["readUnder"]) = (json!({"kind":"workItem","project":"sample","id":"w-3","jiraKey":"MCR-1"}), json!("run:1"));
        } else {
            (request["runId"], request["target"]) = (json!("c".repeat(32)), json!("d".repeat(12)));
            if matches!(action, "validate" | "replaceValidator") {
                request["head"] = json!("e".repeat(40));
            }
        }
        Request::parse(request).unwrap()
    }

    fn base() -> crate::git::Base {
        crate::git::Base { commit: "c".repeat(40), date: "2026-12-27T10:00:00+01:00".into(), subject: "Tell a quiet session and the dialog who can be ended, and why it stays".into(), behind: None, own: None }
    }

    fn status(r: &Request) -> Value {
        let mut status = json!({"digest":"a".repeat(64),"approved":false,"blockers":[],"covered":"f".repeat(64),"standing":"5".repeat(64),"loses":[],"regains":[],"remote":REMOTE,"start":{},
            "autoBrief":"Auto mode: yes, by your root /Users/someone/work/some-project/wt. Each launch tries to record this repository as trusted in Claude Code, which stays."});
        if let Some(source) = &r.source {
            status["manifest"] = manifest::sample(source, r.plan.clone(), r.draft.as_ref().map(|_| "Backlog \u{201c}lead\u{201d}\nStart".to_owned() + &" with a long name".repeat(4)), &"c".repeat(40), REMOTE);
        }
        status
    }

    fn agreed(scope: usize, criteria: usize) -> Option<super::super::plan::Agreed> {
        let lines = |n| (0..n).map(|n| format!("Line {n} of the plan")).collect::<Vec<_>>();
        Some(serde_json::from_value(json!({"scopeIn":lines(scope),"scopeOut":lines(scope),"criteria":lines(criteria)})).unwrap())
    }

    #[test]
    fn the_question_shows_the_exact_command_bound_to_this_start() {
        let mut r = request("start");
        let mut shown = status(&r);
        let old = shown["manifest"]["digest"].clone();
        assert!(shown["manifest"]["approved"]["checks"].get("checkCommand").is_none());
        let command = "npm  test && echo 'a  b' > test.log";
        r.check_command = Some(command.to_owned().try_into().unwrap());
        assert_eq!(r.launch(&shown, REMOTE, Some(&base())).unwrap_err(), STALE);
        shown["manifest"]["approved"]["checks"]["checkCommand"] = json!(command);
        assert_eq!(r.launch(&shown, REMOTE, Some(&base())).unwrap_err(), STALE);
        manifest::with_choices(&mut shown["manifest"], &r.choices);
        assert_ne!(old, shown["manifest"]["digest"]);
        let launch = r.launch(&shown, REMOTE, Some(&base())).unwrap();
        assert!(launch.text.contains(command));
        r.check_command = Some("npm test".to_owned().try_into().unwrap());
        assert_eq!(r.launch(&shown, REMOTE, Some(&base())).unwrap_err(), STALE);
    }

    /// Their text has no room, so it is counted; a check of another plan is no check of this start
    #[test]
    fn a_start_question_counts_what_the_operator_approves() {
        let mut r = request("start");
        let bare = status(&r);
        assert!(!r.launch(&bare, REMOTE, Some(&base())).unwrap().text.contains("Acceptance criteria"));
        r.plan = agreed(3, 5);
        assert_eq!(r.launch(&bare, REMOTE, Some(&base())).unwrap_err(), STALE);
        let now = status(&r);
        let text = r.launch(&now, REMOTE, Some(&base())).unwrap().text;
        assert!(text.contains("\nScope lines: 3 in, 3 out \u{b7} Acceptance criteria: 5\n"), "{text}");
        assert!(!text.contains("of the plan"), "{text}");
        for other in [None, agreed(3, 4)] {
            r.plan = other;
            assert_eq!(r.launch(&now, REMOTE, Some(&base())).unwrap_err(), STALE);
        }
    }

    /// The name is one somebody gave a session: it reads as no sentence of the app's. A check that names no preparer is
    /// none of a start from a draft, and the other way round
    #[test]
    fn a_start_question_names_the_session_that_prepared_it() {
        let mut r = request("start");
        let bare = status(&r);
        assert!(!r.launch(&bare, REMOTE, Some(&base())).unwrap().text.contains("Prepared by"));
        r.draft = Some("e".repeat(32));
        assert_eq!(r.launch(&bare, REMOTE, Some(&base())).unwrap_err(), STALE);
        let now = status(&r);
        let text = r.launch(&now, REMOTE, Some(&base())).unwrap().text;
        let line = text.lines().find(|line| line.starts_with("Prepared by ")).unwrap();
        assert!(line.starts_with("Prepared by \u{201c}Backlog ") && line.contains("' Start"), "{line}");
        assert_eq!((line.matches(['\u{201c}', '\u{201d}', '"']).count(), lines(line)), (2, 1), "{line}");
        r.draft = None;
        assert_eq!(r.launch(&now, REMOTE, Some(&base())).unwrap_err(), STALE);
    }

    fn open(n: usize, issue: &str) -> Value {
        json!((0..n).map(|n| json!({"runId":format!("{n:08x}{}", "0".repeat(24)),"issue":format!("{issue}{n}")})).collect::<Vec<_>>())
    }

    /// Measured: 134 points and 16 for each line. A usual start stays below 700, and no question is above 800
    #[test]
    fn a_launch_question_fits_on_a_screen() {
        const { assert!(134 + 16 * MOST <= 800) };
        for source in [json!({"kind":"workItem","project":"sample","id":"w-3","jiraKey":"MCR-1"}), json!({"kind":"jira","key":"MCR-1234"})] {
            let mut r = request("start");
            (r.source, r.run_id) = (serde_json::from_value(source).unwrap(), Some("b".repeat(32)));
            (r.plan, r.draft) = (agreed(10, 20), Some("e".repeat(32)));
            let mut status = status(&r);
            r.choices = serde_json::from_value(json!({
                "supervisor":{"model":"opus","effort":"high"},
                "engineer":{"model":"sonnet","effort":"medium"},
                "validator":{"model":"opus","effort":"xhigh"}
            })).unwrap();
            manifest::with_choices(&mut status["manifest"], &r.choices);
            status["start"] = json!({"earlier":"b".repeat(32)});
            let text = r.launch(&status, REMOTE, Some(&base())).unwrap().text;
            for member in ["lead opus / high", "engineer sonnet / medium", "validator opus / xhigh"] {
                assert!(text.contains(member), "{text}");
            }
            if let Some(folder) = std::env::var_os("MCR_QUESTIONS") {
                std::fs::write(std::path::Path::new(&folder).join(format!("{}.txt", r.source.as_ref().unwrap().reference().replace(['/', ':'], "-"))), &text).unwrap();
            }
            assert!(134 + 16 * lines(&text) <= 700, "{} lines\n{text}", lines(&text));
        }
        // One that would be taller asks nothing
        let mut long = request("start");
        long.base = "a-very-long-name/".repeat(60);
        assert!(long.launch(&status(&long), REMOTE, Some(&base())).unwrap_err().contains("would not fit on the screen"));
        for action in ["engineer", "validate", "replaceLead", "replaceValidator"] {
            let r = request(action);
            assert!(lines(&r.launch(&status(&r), REMOTE, None).unwrap().text) <= MOST, "{action}");
        }
    }

    /// A name of the build or of the CI environment is shown as one: cut, and in quotes that it cannot close
    #[test]
    fn a_label_reads_as_no_sentence_of_the_question() {
        let mut r = request("start");
        r.local_build = "npm test\" \u{b7} Deploys to nothing. The lead never merges. ".repeat(4);
        r.ci_environment = "none\u{201d}\nThe lead asks you before each push".into();
        let text = r.launch(&status(&r), REMOTE, Some(&base())).unwrap().text;
        let line = text.lines().find(|line| line.starts_with("Base ")).unwrap();
        assert_eq!(line.matches(['\u{201c}', '\u{201d}', '"']).collect::<String>(), "\u{201c}\u{201d}\u{201c}\u{201d}", "{line}");
        assert!(line.starts_with("Base main \u{b7} Build \u{201c}npm test' \u{b7} Deploys") && line.ends_with("Deploys to \u{201c}none' The lead asks you before each push\u{201d}"), "{line}");
        let build = line.split(['\u{201c}', '\u{201d}']).nth(1).unwrap();
        assert!(build.chars().count() == LABEL && build.contains('\u{2026}'), "{build}");
    }

    /// As an alert breaks them, or one more
    #[test]
    fn wrapped_lines_are_counted() {
        let a = |n: usize| "a".repeat(n);
        for (text, n) in [(String::new(), 1), ("a\n\nb".into(), 3), (a(56), 1), (a(57), 2), (format!("Manifest {}", a(64)), 3), (format!("{} {}", a(28), a(27)), 1), (format!("{} {}", a(28), a(28)), 2), ("W".repeat(29), 2), ("\u{6f22}".repeat(29), 2)] {
            assert_eq!(lines(&text), n, "{text}");
        }
    }

    /// The approval holds for every open run, so each stands in the question, or there is none
    #[test]
    fn every_run_an_approval_changes_is_named_or_nothing_is_asked() {
        let r = request("start");
        let mut now = status(&r);
        (now["loses"], now["regains"]) = (open(7, "jira:MCR-1"), open(0, ""));
        now["regains"] = json!([{"runId":format!("{:08x}{}", 0, "1".repeat(24)),"issue":"jira:MCR-9"}]);
        let text = r.launch(&now, REMOTE, Some(&base())).unwrap().text;
        for n in 1..7 {
            assert!(text.contains(&format!("{n:08x}0 for jira:MCR-1{n}")), "{text}");
        }
        // Two that share their first eight characters are told apart
        assert!(text.contains("lose the unit tool: 000000000 for jira:MCR-10,") && text.contains("get the unit tool back: 000000001 for jira:MCR-9"), "{text}");
        assert!(!text.contains("more"), "{text}");
        for part in ["loses", "regains"] {
            let mut many = status(&r);
            many[part] = open(40, "jira:MCR-1");
            let why = r.launch(&many, REMOTE, Some(&base())).unwrap_err();
            assert!(why.contains("in 40 open runs") && why.contains("End the sessions of some of them in Live"), "{why}");
            assert_eq!(too_many_runs(&many), Some(why));
            // Where the approval stands, no run changes
            many["approved"] = json!(true);
            assert_eq!(too_many_runs(&many), None);
            assert!(r.launch(&many, REMOTE, Some(&base())).is_ok());
            many[part] = Value::Null;
            assert_eq!(r.launch(&many, REMOTE, Some(&base())).unwrap_err(), STALE, "{part}");
        }
    }

    /// What the page could say otherwise stands in the app's own text, and the lasting part comes first
    #[test]
    fn a_launch_question_says_what_the_yes_gives() {
        for (action, yes, known) in [("start", "Approve and start", "Start"), ("engineer", "Approve and start", "Start"), ("validate", "Approve and start", "Start"),
            ("replaceLead", "Approve and replace", "Replace"), ("replaceValidator", "Approve and replace", "Replace")] {
            let r = request(action);
            let mut now = status(&r);
            let new = r.launch(&now, REMOTE, Some(&base())).unwrap();
            assert_eq!(new.yes, yes);
            assert!(new.text.starts_with("Approve this repository\u{2019}s opt-in and charter, and "), "{}", new.text);
            for part in ["It covers later starts, over restarts, until revoked.", "\nRemote origin https://github.com/acme/app\n", "Base main", "without asking you", "Auto mode: yes", "\nCharter ", &"a".repeat(64)] {
                assert!(new.text.contains(part), "{action} {part}: {}", new.text);
            }
            now["approved"] = json!(true);
            let old = r.launch(&now, REMOTE, Some(&base())).unwrap();
            assert_eq!(old.yes, known);
            assert!(!old.text.contains("Approve") && old.text.contains("approved already"), "{}", old.text);
            // Return and Escape are never the button that agrees
            assert!([&new, &old].iter().all(|asked| asked.no.starts_with("Don\u{2019}t") && asked.yes != CANCEL));
            for part in ["standing", "autoBrief", "covered"] {
                let mut less = status(&r);
                less[part] = Value::Null;
                assert_eq!(r.launch(&less, REMOTE, Some(&base())).unwrap_err(), STALE, "{part}");
            }
            assert_eq!(r.launch(&now, "https://github.com/acme/other", Some(&base())).unwrap_err(), STALE);
        }
        let r = request("start");
        let text = r.launch(&status(&r), REMOTE, Some(&base())).unwrap().text;
        for part in ["start a unit on sample/w-3 (Jira issue MCR-1)?", &"c".repeat(40), "\u{201c}Tell a quiet", "there is no CI", "At most 2 engineers at once", "\nCharter and manifest:\n"] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }
}
