//! Operator-driven Feature Delivery. Unit approval covers the constrained
//! launches below only. No delivery operation, verdict or evidence writer.
use super::{agent_found, Facts, Harness, Origin};
mod cleanup;
use crate::profiles::{self, digest, Launchable};
use crate::units::{self, charter, definition::Definition, resolve, skills::Snapshot};
use crate::{features, refs, runner, vault::Vault};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, sync::Mutex};

const LIMIT: &str = "Local sessions only. No delegated operations, push, PR, merge, deployment, external writes or issue closure. Owner words and permission prompts still apply. The operator starts each member and supplies the review head. No automatic evidence collection or evaluation. Use status for progress. Report done only at your final handoff when you are no longer needed. Units automatically ends your idle session after that turn. The lead reports done last, after processing all member handoffs. Report done again after any follow-up.";
const STALE: &str = "The project, preset, sign-in or roles changed. Review the current charter again.";
const MAX_BYTES: u64 = 8 * 1024 * 1024;
static SERIAL: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Action {
    Status,
    OptIn,
    Approve,
    Revoke,
    Recover,
    Start,
    Engineer,
    Validate,
    ReplaceLead,
    ReplaceValidator,
    Reconcile,
    CloseMissing,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    action: Action,
    revision: String,
    project: String,
    pub(crate) repository: String,
    base: String,
    local_build: String,
    ci_environment: String,
    digest: Option<String>,
    issue: Option<String>,
    run_id: Option<String>,
    target: Option<String>,
    head: Option<String>,
}

impl Request {
    pub(crate) fn parse(value: Value) -> Result<Self, String> {
        if !value.is_object() {
            return Err("Expected a Units request".into());
        }
        let r: Self = serde_json::from_value(value).map_err(|_| "Invalid Units request")?;
        let label = |s: &str| {
            !s.is_empty()
                && s.trim() == s
                && s.len() <= 256
                && s.bytes().all(|b| (32..127).contains(&b))
                && !crate::secret_shape::looks_secret(s)
        };
        if !crate::work::project_ok(&r.project)
            || !refs::ok(&format!("{}/w-1", r.project))
            || ![&r.base, &r.local_build, &r.ci_environment, &r.repository]
                .iter()
                .all(|s| label(s))
            || !Path::new(&r.repository).is_absolute()
            || !r
                .base
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
        {
            return Err(
                "Use a Work project, absolute repository folder, Git base and plain build and environment names".into(),
            );
        }
        crate::worktrees::operator_request(Path::new(&r.repository), "unit-check", Some(&r.base))?;
        if !matches!(r.action, Action::Status | Action::Revoke) && !r.digest.as_deref().is_some_and(|s| hex(s, 64)) {
            return Err(STALE.into());
        }
        if r.action == Action::Start {
            r.reference(r.issue.as_deref().unwrap_or_default())?;
        }
        if matches!(
            r.action,
            Action::ReplaceLead | Action::ReplaceValidator | Action::Reconcile | Action::CloseMissing
        ) && !r.target.as_deref().is_some_and(|s| hex(s, 12))
        {
            return Err("Choose a session".into());
        }
        if matches!(
            r.action,
            Action::Engineer
                | Action::Validate
                | Action::ReplaceLead
                | Action::ReplaceValidator
                | Action::Reconcile
                | Action::CloseMissing
        ) && !r.run_id.as_deref().is_some_and(|s| hex(s, 32))
        {
            return Err("Choose a run".into());
        }
        if matches!(r.action, Action::Validate | Action::ReplaceValidator)
            && !r.head.as_deref().is_some_and(|s| hex(s, 40) || hex(s, 64))
        {
            return Err("Supply a full lowercase Git commit id".into());
        }
        Ok(r)
    }

    fn reference(&self, issue: &str) -> Result<String, String> {
        let reference = if refs::jira_key_ok(issue) {
            format!("jira:{issue}")
        } else if refs::item_ok(issue) {
            format!("{}/{issue}", self.project)
        } else {
            return Err("Use a Jira issue key or a Work item like w-12".into());
        };
        if !refs::ok(&reference) {
            return Err("Invalid issue reference".into());
        }
        Ok(reference)
    }

    pub(crate) fn approval_details(&self, status: &Value) -> Result<String, String> {
        if status["digest"] != json!(self.digest) || status["optedIn"] != true {
            return Err(STALE.into());
        }
        status["roles"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or(STALE.into())
    }

    pub(crate) fn approving(&self) -> bool {
        self.action == Action::Approve
    }

    pub(crate) fn question(&self) -> Option<String> {
        let action = match self.action {
            Action::Status => return None,
            Action::OptIn => "Opt this project into Feature Delivery".to_string(),
            Action::Revoke => "Revoke approval for future launches and opt out. If history cannot be read, block this entire Work project until verified recovery".into(),
            Action::Recover => "Restore the exact saved history for this Work project from its local backup, keeping all runs and limits. Leave the project opted out and require new approval".into(),
            Action::Approve => "Approve the saved charter for local Claude launches".into(),
            Action::Start => format!("Start the Claude lead for {}", self.issue.as_deref()?),
            Action::Engineer => format!("Start a Claude engineer for run {}", self.run_id.as_deref()?),
            Action::ReplaceLead => format!(
                "Replace ended lead {} in run {} under the current charter, keeping all counts",
                self.target.as_deref()?,
                self.run_id.as_deref()?
            ),
            Action::ReplaceValidator => format!(
                "Replace ended validator {} without a verdict in run {} at {} and spend another review round",
                self.target.as_deref()?,
                self.run_id.as_deref()?,
                self.head.as_deref()?
            ),
            Action::CloseMissing => format!(
                "Close missing launch {} in run {} only if the runner has no such session. Any validator round remains spent. Check the checkout before retrying",
                self.target.as_deref()?, self.run_id.as_deref()?
            ),
            Action::Reconcile => format!(
                "Confirm the recorded launch of {} in run {} only if the runner matches it",
                self.target.as_deref()?,
                self.run_id.as_deref()?
            ),
            Action::Validate => format!(
                "Start an independent Claude validator for run {} at {}",
                self.run_id.as_deref()?,
                self.head.as_deref()?
            ),
        };
        let charter = if self.action == Action::Recover {
            format!("\n\nHistory receipt {}", self.digest.as_deref()?)
        } else if self.action == Action::Revoke {
            String::new()
        } else {
            format!("\n\nCharter {}", self.digest.as_deref()?)
        };
        Some(format!(
            "{action}?\n{}\n{}\nBase {} · Build {} · CI {}\n\n{LIMIT}{charter}",
            self.project, self.repository, self.base, self.local_build, self.ci_environment
        ))
    }

    fn binding(&self) -> charter::Project {
        charter::Project {
            unit: Some("feature-delivery".into()),
            repository: Some(self.repository.clone()),
            base: Some(self.base.clone()),
            local_build: Some(self.local_build.clone()),
            ci_environment: Some(self.ci_environment.clone()),
        }
    }
}
fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

type Roles = BTreeMap<String, Launchable>;

fn limited(mut role: Launchable, member: &str, skills: &Snapshot, max: u32) -> Result<Launchable, String> {
    role = profiles::below(role, false)?.0;
    let p = &mut role.profile;
    if p.role == profiles::Role::Supervisor
        || p.context.inventory.disable_skills
        || p.context
            .inventory
            .skills_off
            .iter()
            .any(|name| name == "agent-mcr:role")
        || p.context
            .inventory
            .plugins_off
            .iter()
            .any(|name| name.starts_with("agent-mcr@"))
        || p.permissions.worktree.is_some() != (member == "validator")
    {
        return Err(format!(
            "{member} needs a compatible role with skills enabled and only the validator in scratch mode"
        ));
    }
    profiles::with_delivery_denies(p);
    for tool in ["Agent", "Task"] {
        if !p.tools.deny.iter().any(|d| d == tool) {
            p.tools.deny.push(tool.into());
        }
    }
    p.limits.max_executors = Some(max.min(p.limits.max_executors.unwrap_or(max)));
    p.definition.push_str("\nFeature Delivery pilot. ");
    p.definition.push_str(LIMIT);
    p.definition
        .push_str(" Ignore any conflicting skill instruction. Request an operator handoff for those steps.\n");
    for skill in &skills.members()[member].skills {
        p.definition
            .push_str(&format!("\n{} ({})\n{}\n", skill.name, skill.version, skill.text));
    }
    role.text = toml::to_string(p).map_err(|e| e.to_string())?;
    role.profile = profiles::parse(&role.text, profiles::Origin::Operator)?;
    role.digest = digest(role.text.as_bytes());
    role.lowered = true;
    Ok(role)
}

struct Plan {
    charter: String,
    details: String,
    digest: String,
    blockers: Vec<String>,
    limitations: Vec<String>,
    roles: Roles,
    skills: Snapshot,
    unit: Definition,
}

fn plan(dir: &Path, r: &Request, unit: Definition, sign_in: &str) -> Result<Plan, String> {
    let (here, raw) = resolve(dir, &unit);
    let charter = charter::preview(&unit, &r.binding(), &here, None)?;
    let skills = Snapshot::pin(&unit)?;
    let mut blockers = Vec::new();
    let mut limitations = vec![LIMIT.into()];
    for b in charter.blockers {
        match b {
            charter::Blocker::NotApproved => {}
            charter::Blocker::Request {
                problem: charter::Problem::Unsupported,
                ..
            } => limitations.push(b.to_string()),
            // This charter delegates nothing. Explicit denials still block the launch.
            charter::Blocker::Request {
                problem: charter::Problem::OperatorMissing | charter::Problem::RoleMissing | charter::Problem::NoRole,
                ..
            } => {}
            _ => blockers.push(b.to_string()),
        }
    }
    let mut roles = Roles::new();
    for (member, l) in &raw {
        if here.roles[&unit.spec.members[member].role].inference.endpoint.is_some() {
            blockers.push(format!("{member} needs the agent's own provider"));
        }
        let max = if member == "supervisor" {
            unit.spec.members["engineer"].max_sessions.min(3)
        } else {
            0
        };
        match limited(l.clone(), member, &skills, max) {
            Ok(role) => {
                roles.insert(member.clone(), role);
            }
            Err(e) => blockers.push(format!("{member}: {e}")),
        }
    }
    if let (Some(lead), Some(engineer)) = (roles.get("supervisor"), roles.get("engineer")) {
        let (mut lower, _) = profiles::lower_of(engineer, &lead.profile)?;
        lower.ceiling = Some(lead.reference());
        roles.insert("engineer".into(), lower);
    }
    let first_role = limitations.len();
    for (member, l) in &roles {
        let p = &l.profile;
        limitations.push(format!(
            "{member} · {} · {} · {} · up to {} executors · owner words {}",
            p.id,
            here.roles[&unit.spec.members[member].role].inference,
            p.permissions.mode.as_deref().unwrap_or("default mode"),
            p.limits.max_executors.unwrap_or(0),
            p.owner_words().join(", ")
        ));
    }
    let hashes = |roles: &Roles| {
        roles
            .iter()
            .map(|(m, l)| (m.clone(), l.digest.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    let charter = digest(
        &serde_json::to_vec(&(
            "local-only-v1",
            &r.project,
            &r.revision,
            &charter.digest,
            skills.digest(),
            hashes(&raw),
            hashes(&roles),
        ))
        .map_err(|e| e.to_string())?,
    );
    // Only the consent challenge expires with this service and Work connection.
    let digest = digest(&serde_json::to_vec(&(&charter, sign_in)).map_err(|e| e.to_string())?);
    Ok(Plan {
        charter,
        details: limitations[first_role..].join("\n"),
        digest,
        blockers,
        limitations,
        roles,
        skills,
        unit,
    })
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    // Separate recovered images from the damaged original, even if a later
    // opt-in and approval reproduce the original permissions exactly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recovered_from: Option<String>,
    binding: Option<String>,
    approved: Option<String>,
    records: Vec<Record>,
    pins: BTreeMap<String, Value>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record {
    run_id: String,
    digest: String,
    issue: String,
    member: String,
    session: String,
    head: Option<String>,
    at: u64,
    confirmed: bool,
    #[serde(default)]
    closed: bool,
    replaces: Option<String>,
}

// A vault entry names the committed image. Replacing, deleting or rolling
// back a data file cannot create approval or remove a counted round.
struct Journal<'a> {
    dir: &'a Path,
    vault: &'a dyn Vault,
    account: String,
}
enum Opened {
    Ready(Book),
    Recovery(Value),
}

impl Journal<'_> {
    fn read_image(&self, hash: &str, suffix: &str) -> Result<Book, String> {
        let bytes = features::read_capped(&self.dir.join(format!("{}-{hash}.{suffix}", self.account)), MAX_BYTES)?
            .filter(|b| digest(b) == hash)
            .ok_or("Missing or altered Units history")?;
        serde_json::from_slice(&bytes).map_err(|_| "Unreadable Units history".into())
    }

    // Revocation must survive a restart and even the original file reappearing.
    // The vault keeps the exact receipt. A missing image is never an empty run.
    fn open(&self, r: &Request) -> Result<Opened, String> {
        let receipt = self.vault.get(&self.account).map_err(|e| e.0)?;
        let Some(receipt) = receipt else {
            if r.action == Action::Recover {
                return Err(STALE.into());
            }
            return Ok(Opened::Ready(Book::default()));
        };
        let blocked = receipt.strip_prefix("revoked:");
        let hash = blocked.unwrap_or(&receipt);
        if !hex(hash, 64) {
            return Err("Invalid Units receipt".into());
        }
        if blocked.is_none() {
            if r.action == Action::Recover {
                return Err(STALE.into());
            }
            if let Ok(book) = self.read_image(hash, "json") {
                return Ok(Opened::Ready(book));
            }
            if r.action != Action::Revoke {
                return Err("Units history is missing or damaged. Revoke opt-in to block the project and recover from a verified backup.".into());
            }
            self.vault
                .set(&self.account, &format!("revoked:{hash}"))
                .map_err(|e| e.0)?;
        }
        let backup = format!("{}-{hash}.backup", self.account);
        if r.action == Action::Recover {
            if r.digest.as_deref() != Some(hash) {
                return Err(STALE.into());
            }
            let mut book = self.read_image(hash, "backup").map_err(|_| format!(
                "No matching backup. Keep the damaged original. Restore an exact copy as {backup} in the Agent MCR config folder and check the project again."
            ))?;
            book.binding = None;
            book.approved = None;
            book.recovered_from = Some(hash.into());
            self.save(&book)?;
            return Ok(Opened::Recovery(
                json!({"revision":r.revision,"restored":true,"optedIn":false,"approved":false,"runs":[]}),
            ));
        }
        if !matches!(r.action, Action::Status | Action::Revoke) {
            return Err("Project revoked. Restore verified Units history first.".into());
        }
        Ok(Opened::Recovery(
            json!({"revision":r.revision,"recovery":{"digest":hash,"backup":backup},"optedIn":false,"approved":false,"runs":[]}),
        ))
    }
    fn save(&self, book: &Book) -> Result<(), String> {
        let bytes = serde_json::to_vec(book).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("Units history full".into());
        }
        let hash = digest(&bytes);
        let old = self.vault.get(&self.account).map_err(|e| e.0)?;
        profiles::write_private(self.dir, &format!("{}-{hash}.backup", self.account), &bytes)?;
        profiles::write_private(self.dir, &format!("{}-{hash}.json", self.account), &bytes)?;
        self.vault.set(&self.account, &hash).map_err(|e| e.0)?;
        if let Some(old) = old.filter(|s| s != &hash && hex(s, 64)) {
            let _ = std::fs::remove_file(self.dir.join(format!("{}-{old}.json", self.account)));
            let _ = std::fs::remove_file(self.dir.join(format!("{}-{old}.backup", self.account)));
        }
        Ok(())
    }
}

impl Book {
    fn approved(&self, p: &Plan) -> bool {
        self.binding.is_some() && self.approved.as_ref() == Some(&p.digest) && p.blockers.is_empty()
    }

    fn in_scope(&self, e: &Record, r: &Request) -> bool {
        self.pins
            .get(&e.digest)
            .is_some_and(|pin| pin["binding"] == json!(r.binding()) && pin["project"] == r.project)
    }

    fn reconcile(&mut self, r: &Request, live: &[Value]) -> Result<(), String> {
        let i = self
            .records
            .iter()
            .position(|e| {
                !e.confirmed
                    && !e.closed
                    && self.in_scope(e, r)
                    && Some(&e.run_id) == r.run_id.as_ref()
                    && Some(&e.session) == r.target.as_ref()
            })
            .ok_or(STALE)?;
        let e = &mut self.records[i];
        if r.action == Action::CloseMissing {
            if live
                .iter()
                .any(|row| row["id"].as_str().is_none_or(|id| id.is_empty() || id == e.session))
            {
                return Err("Cannot close a listed session or rely on an incomplete runner list".into());
            }
            e.closed = true;
            return Ok(());
        }
        if !live.iter().any(|row| {
            row["id"] == e.session && row["meta"]["unitRun"] == e.run_id && row["meta"]["unitMember"] == e.member
        }) {
            return Err("Runner has no matching session. The reservation stays blocked.".into());
        }
        e.confirmed = true;
        Ok(())
    }

    fn uncertain(&self, p: &Plan) -> bool {
        self.records
            .iter()
            .any(|e| !e.confirmed && !e.closed && e.digest == p.charter)
    }

    fn reserve(&mut self, r: &Request, p: &Plan, live: &[Value]) -> Result<Value, String> {
        if !self.approved(p) || r.digest.as_ref() != Some(&p.digest) {
            return Err(STALE.into());
        }
        if self.uncertain(p) {
            return Err("Check the unconfirmed launch before starting another session".into());
        }
        if live.iter().any(|row| row["id"].as_str().is_none_or(str::is_empty)) {
            return Err("Incomplete runner list".into());
        }
        let session = runner::random_id()[..12].to_string();
        let mut up = None;
        let mut previous = Vec::new();
        let (run_id, issue, member) = match r.action {
            Action::Start => {
                let issue = r.issue.clone().ok_or("Missing issue")?;
                if self.records.iter().any(|e| e.issue == issue) {
                    return Err("There is already a run for this issue in this project".into());
                }
                (runner::random_id(), issue, "supervisor")
            }
            Action::Engineer | Action::Validate | Action::ReplaceLead | Action::ReplaceValidator => {
                let id = r.run_id.as_ref().ok_or("Missing run")?;
                let records = || self.records.iter().filter(|e| &e.run_id == id);
                if records().any(|e| !e.confirmed && !e.closed) {
                    return Err("Resolve the uncertain launch in this run first".into());
                }
                let lead = records()
                    .rfind(|e| e.member == "supervisor")
                    .filter(|e| self.in_scope(e, r))
                    .ok_or("No lead for this project and run")?;
                let active = |e: &Record| {
                    live.iter()
                        .any(|s| s["id"] == e.session && runner::Exit::deserialize(&s["exit"]).is_err())
                };
                let member = if r.action == Action::ReplaceLead {
                    if r.target.as_ref() != Some(&lead.session)
                        || records().any(|e| e.member == "supervisor" && active(e))
                    {
                        return Err("Only the latest ended lead can be replaced".into());
                    }
                    "supervisor"
                } else {
                    if lead.digest != p.charter
                        || !live
                            .iter()
                            .any(|s| s["id"] == lead.session && s["exit"].is_null() && s["meta"]["unitRun"] == *id)
                    {
                        return Err("This run needs a live lead under the current charter".into());
                    }
                    if r.action == Action::Engineer {
                        let mut max = p.roles["supervisor"].profile.limits.max_executors.unwrap_or(0) as u64;
                        for e in records().filter(|e| e.member == "supervisor") {
                            max = max.min(self.pins[&e.digest]["engineers"].as_u64().ok_or(STALE)?);
                        }
                        if records().filter(|e| e.member == "engineer" && active(e)).count() >= max as usize {
                            return Err("Engineer limit reached".into());
                        }
                        up = Some(&lead.session);
                        "engineer"
                    } else {
                        let mut latest = None;
                        for v in records().filter(|e| e.member == "validator") {
                            if active(v) {
                                return Err("Finish the previous validator first".into());
                            }
                            if v.head == r.head && r.action == Action::Validate {
                                return Err("That head already has a validator".into());
                            }
                            latest = Some(v);
                            previous.push(format!("{} at {}", v.session, v.head.as_deref().ok_or("Missing head")?));
                        }
                        if r.action == Action::ReplaceValidator
                            && !latest.is_some_and(|v| Some(&v.session) == r.target.as_ref() && v.head == r.head)
                        {
                            return Err("Only the latest ended validator on the same head can be replaced".into());
                        }
                        if previous.len() >= p.unit.spec.delivery.max_rounds.min(4) as usize {
                            return Err(
                                "Four review rounds reached. Escalate to the operator before any further review."
                                    .into(),
                            );
                        }
                        "validator"
                    }
                };
                (id.clone(), lead.issue.clone(), member)
            }
            _ => return Err("Not a launch".into()),
        };
        let reference = r.reference(&issue)?;
        let head = if member == "validator" { r.head.clone() } else { None };
        let mut task = format!(
            "Feature Delivery run {run_id}, {member}, only {reference}. Read the pinned role guide and skills. {LIMIT}"
        );
        if r.action == Action::ReplaceLead {
            task.push_str(&format!(" Replacing lead {}. Review the earlier handoff and inspect existing engineer checkouts before assigning work.", r.target.as_deref().ok_or(STALE)?));
            for e in self.records.iter().filter(|e| {
                e.run_id == run_id
                    && e.member == "engineer"
                    && live.iter().any(|s| s["id"] == e.session && s["exit"].is_null())
            }) {
                task.push_str(&format!(" Engineer {} on unit-{}.", e.session, e.session));
            }
        }
        let tree = if let Some(commit) = &head {
            task.push_str(&format!(
                " Review the whole head {commit} independently. Report findings with this run and SHA."
            ));
            if !previous.is_empty() {
                task.push_str(&format!(" Obtain earlier findings and fixing commits from the operator before review. Prior validators: {}.",previous.join(", ")))
            }
            json!({"repo":r.repository,"commit":commit})
        } else {
            crate::worktrees::operator_request(Path::new(&r.repository), &format!("unit-{session}"), Some(&r.base))?
        };
        super::plain_prompt(&task)?;
        let request = json!({"profile":p.roles[member].profile.id,"agent":"claude","role":member,
            "name":format!("{issue} · {member} · {}",&run_id[..8]),"task":task,"refs":[reference],
            "supervisor":up,"worktree":tree,"unitRun":run_id,"unitSession":session});
        self.pins.entry(p.charter.clone()).or_insert_with(|| {
            json!({
                "engineers":p.roles["supervisor"].profile.limits.max_executors, "definition":p.unit,"skills":p.skills.text(),"skillDigest":p.skills.digest(),
                "roles":p.roles.iter().map(|(name,l)|(name,&l.text)).collect::<BTreeMap<_,_>>(),
                "project":r.project,"binding":r.binding(),"revision":r.revision
            })
        });
        self.records.push(Record {
            run_id,
            digest: p.charter.clone(),
            replaces: r
                .target
                .clone()
                .filter(|_| matches!(r.action, Action::ReplaceLead | Action::ReplaceValidator)),
            issue,
            member: member.into(),
            session,
            head,
            at: runner::now_ms(),
            confirmed: false,
            closed: false,
        });
        Ok(request)
    }
}

impl Harness {
    fn attach_unit_lead(&self, lead: &Record, book: &Book) {
        if lead.member != "supervisor" || lead.replaces.is_none() {
            return;
        }
        self.update(|store| {
            // Closing the old lead in Live can already have detached the engineers.
            for engineer in book
                .records
                .iter()
                .filter(|e| e.run_id == lead.run_id && e.member == "engineer" && e.confirmed)
            {
                if let Some(member) = store
                    .sessions
                    .get_mut(&engineer.session)
                    .filter(|t| t.unit_run.as_ref() == Some(&lead.run_id))
                {
                    member.supervisor = Some(lead.session.clone());
                }
            }
        });
    }

    fn check_unit_identity(&self, sign_in: &str) -> Result<(), String> {
        if self.memory.app_connected().is_err() || self.sign_in() != sign_in {
            return Err("Connect Work memory and refresh Units under the current sign-in".into());
        }
        if runner::consent(&self.dir) != Some(true) || !features::on(&self.dir, None, features::WORK_UNITS) {
            return Err("Enable background processes and the Agent Units experiment".into());
        }
        Ok(())
    }

    // The runner may accept the spawn and lose both its reply and the
    // following list. Keep the exclusion even if no Tracked row ever exists.
    pub(super) fn reserve_unit_conversation(&self, conversation: Option<&str>) -> Result<(), String> {
        let id = conversation.filter(|id| !id.is_empty()).ok_or("Missing Unit conversation")?;
        self.update(|store| store.unit_conversations.insert(digest(id.as_bytes())));
        if !super::lock(&self.store).on_disk {
            return Err("Cannot save the Unit conversation before launch".into());
        }
        Ok(())
    }

    pub(super) fn check_unit_resume(&self, conversation: &str, listed: Option<(&[Value], &str)>) -> Result<(), String> {
        let store = super::lock(&self.store);
        if store.unit_conversations.contains(&digest(conversation.as_bytes()))
            || store.sessions.values().any(|t| t.unit_run.is_some() && t.conversations().iter().any(|c| c == conversation))
            || store.ended.values().any(|e| e.unit_run.is_some() && e.conversations.iter().any(|c| c == conversation))
        {
            return Err("A Unit conversation cannot resume outside its run".into());
        }
        let Some((rows, profile)) = listed else { return Ok(()) };
        // Older spawns lack a durable reservation. Even an exited member
        // can have changed conversation with /clear before it was tracked.
        for row in rows {
            let meta = &row["meta"];
            if meta.get("unitRun").is_none() && meta.get("unitMember").is_none() {
                continue;
            }
            let agent = meta["profile"].as_str().and_then(super::known_adapter);
            if agent.is_some_and(|a| a.is_agent() && a.id() != super::adapter(profile).id()) {
                continue;
            }
            let tracked = row["id"].as_str().and_then(|id| store.sessions.get(id));
            if !tracked.is_some_and(|t| {
                t.unit_run.as_deref().is_some_and(|run| !run.is_empty() && meta["unitRun"] == run)
                    && t.unit_member.as_deref().is_some_and(|member| !member.is_empty() && meta["unitMember"] == member)
                    && meta["profile"] == t.profile
                    && t.agent_session.as_deref().is_some_and(|id| !id.is_empty())
                    && t.launch_conversation.as_deref().is_some_and(|id| !id.is_empty())
            }) {
                return Err("Cannot verify a Unit member's conversations. Check its launch in Units before resuming.".into());
            }
        }
        Ok(())
    }

    pub(super) fn check_unit_spawn(&self, req: &Value, sign_in: &str) -> Result<(), String> {
        let r = Request::parse(req["unitRequest"].clone())?;
        let (yaml, revision) = units::load_revision(&self.dir)?;
        let current = plan(&self.dir, &r, units::parse_pilot(&yaml)?, sign_in)?;
        if revision != r.revision || !current.blockers.is_empty() || r.digest.as_ref() != Some(&current.digest) {
            return Err(STALE.into());
        }
        self.check_unit_identity(sign_in)
    }

    pub(super) fn unit_runtime(&self, value: Value, under: &refs::Entered) -> Result<Value, String> {
        let r = Request::parse(value.clone())?;
        let sign_in = refs::Declared::of(&json!({}), under)?.under;
        self.check_unit_identity(&sign_in)?;
        let _guard = SERIAL.lock().map_err(|_| "Units state unavailable")?;
        let account = format!(
            "unit-{}",
            digest(&serde_json::to_vec(&(&self.dir, &r.project)).map_err(|e| e.to_string())?)
        );
        let journal = Journal {
            dir: &self.dir,
            vault: self.roles_known.as_ref(),
            account,
        };
        self.check_unit_identity(&sign_in)?;
        let mut book = match journal.open(&r)? {
            Opened::Ready(book) => book,
            Opened::Recovery(response) => return Ok(response),
        };
        let binding = digest(&serde_json::to_vec(&(&sign_in, r.binding())).map_err(|e| e.to_string())?);
        let opted = book.binding.as_ref() == Some(&binding);
        self.check_unit_identity(&sign_in)?;
        // Withdrawal needs no valid preset, roles, approval or fresh preview.
        if r.action == Action::Revoke {
            if !opted {
                return Err("No matching opt-in under this sign-in".into());
            }
            book.binding = None;
            book.approved = None;
            journal.save(&book)?;
            return Ok(json!({"revision":r.revision,"optedIn":false,"approved":false,"runs":[]}));
        }
        let (yaml, revision) = units::load_revision(&self.dir)?;
        if r.revision != revision {
            return Err(STALE.into());
        }
        let p = plan(&self.dir, &r, units::parse_pilot(&yaml)?, &sign_in)?;
        if r.action != Action::Status && r.digest.as_ref() != Some(&p.digest) {
            return Err(STALE.into());
        }
        self.check_unit_identity(&sign_in)?;
        match r.action {
            Action::Status => {}
            Action::OptIn => {
                book.binding = Some(binding.clone());
                book.approved = None;
                journal.save(&book)?;
            }
            Action::Approve => {
                if !opted || !p.blockers.is_empty() {
                    return Err("Opt in and clear all launch blockers before approval".into());
                }
                book.approved = Some(p.digest.clone());
                journal.save(&book)?;
            }
            Action::Reconcile | Action::CloseMissing => {
                if !opted {
                    return Err(STALE.into());
                }
                book.reconcile(&r, &self.runner_sessions()?)?;
                let record = book
                    .records
                    .iter()
                    .find(|e| Some(&e.session) == r.target.as_ref())
                    .ok_or(STALE)?;
                if record.confirmed {
                    if !super::lock(&self.store)
                        .sessions
                        .get(&record.session)
                        .is_some_and(|t| t.unit_run.as_ref() == Some(&record.run_id))
                    {
                        return Err(
                            "No matching harness record. End the session before closing the missing launch.".into(),
                        );
                    }
                    self.attach_unit_lead(record, &book);
                }
                self.check_unit_identity(&sign_in)?;
                journal.save(&book)?;
            }
            _ => {
                if !opted || !book.approved(&p) {
                    return Err("Approve this project and charter first".into());
                }
                let repo = Path::new(&r.repository);
                if self.resolve(repo).as_deref().ok() != Some(repo) || !agent_found("claude", repo) {
                    return Err("Check the repository folder and Claude installation".into());
                }
                let mut req = book.reserve(&r, &p, &self.runner_sessions()?)?;
                req["unitRequest"] = value;
                let declared = refs::Declared::of(&req, under)?;
                if let Some((project, id)) = refs::work_item(&declared.refs[0]) {
                    let item = crate::work::item(&self.memory, &json!({"project":project,"id":id,"signIn":sign_in}))?;
                    if item["state"] != "ok" || item["signIn"] != sign_in || item["item"]["id"] != id {
                        return Err("Work could not verify this item".into());
                    }
                }
                self.check_unit_identity(&sign_in)?;
                // Commit the attempt first. A lost spawn reply never frees a
                // slot, manufactures a successful start or permits a retry.
                journal.save(&book)?;
                let record = book.records.last_mut().ok_or("Missing reservation")?;
                let sent = std::cell::Cell::new(false);
                let result = match self.create_as(
                    &req,
                    false,
                    Some(p.roles[&record.member].clone()),
                    Origin::Unit(&sent),
                    &declared,
                ) {
                    Ok(result) => result,
                    Err(error) if !sent.get() => {
                        book.records.pop();
                        journal.save(&book)?;
                        return Err(error);
                    }
                    Err(error) => {
                        return Err(format!(
                            "{error}. Unit launch unconfirmed. Check Live for {} before proceeding.",
                            record.session
                        ))
                    }
                };
                if result["id"] != record.session {
                    return Err("Unexpected unit session identity".into());
                }
                record.confirmed = true;
                self.attach_unit_lead(book.records.last().ok_or(STALE)?, &book);
                journal.save(&book)?;
            }
        }
        self.check_unit_identity(&sign_in)?;
        let opted = book.binding.as_ref() == Some(&binding);
        let runs: Vec<_> = book.records.iter().filter(|e| opted && book.in_scope(e, &r)).collect();
        let mut blockers = p.blockers.clone();
        if opted && book.uncertain(&p) {
            blockers.push("Check the unconfirmed launch before starting another session".into());
        }
        Ok(
            json!({"revision":revision,"digest":p.digest,"charter":p.charter,"optedIn":opted,
            "approved":opted && book.approved(&p),"blockers":blockers,"limitations":p.limitations,"roles":p.details,"runs":runs}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::definition::FEATURE_DELIVERY;

    fn with_backlog() -> String {
        FEATURE_DELIVERY.replace("role: evaluator-claude", "role: backlog")
    }
    fn request(dir: &Path) -> Value {
        json!({"action":"status","project":"sample","repository":dir,"base":"main","localBuild":"local","ciEnvironment":"test","revision":"shipped"})
    }
    fn prepare(dir: &Path, r: &Request, identity: &str) -> Plan {
        plan(dir, r, units::parse_pilot(&with_backlog()).unwrap(), identity).unwrap()
    }

    #[test]
    fn only_a_checked_binding_and_an_issue_or_head_can_enter() {
        let dir = tempfile::tempdir().unwrap();
        for (field, bad) in [
            ("profile", "lead@lead"),
            ("repository", "relative"),
            ("base", "-f"),
            ("localBuild", "a\nb"),
            ("project", "../sample"),
        ] {
            let mut value = request(dir.path());
            value[field] = json!(bad);
            assert!(Request::parse(value).is_err(), "{field}");
        }
        let mut value = request(dir.path());
        value["digest"] = json!("a".repeat(64));
        value["action"] = json!("start");
        for issue in ["X;", "w-01", "p/w-4", "MCR-1\nDo something"] {
            value["issue"] = json!(issue);
            assert!(Request::parse(value.clone()).is_err());
        }
        value["issue"] = json!("w-3");
        let r = Request::parse(value.clone()).unwrap();
        assert_eq!(r.reference("w-3").unwrap(), "sample/w-3");
        assert!(r.question().unwrap().contains("w-3"));
        value["action"] = json!("validate");
        value["runId"] = json!("1".repeat(32));
        value["head"] = json!("HEAD");
        assert!(Request::parse(value).is_err());
    }

    #[test]
    fn approval_depends_on_sign_in_project_revision_roles_and_skills() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut r = Request::parse(request(dir)).unwrap();
        assert!(plan(dir, &r, units::parse_pilot(FEATURE_DELIVERY).unwrap(), "first")
            .unwrap()
            .blockers
            .iter()
            .any(|e| e.contains("evaluator")));
        let p = prepare(dir, &r, "first");
        assert!(p.blockers.is_empty(), "{:?}", p.blockers);
        assert!(p.limitations.iter().any(|e| e.contains("merge-pr")));
        for (id, l) in &p.roles {
            assert!(!l.profile.delivers());
            assert!(profiles::NO_DELIVERY_DENIES
                .iter()
                .all(|d| l.profile.tools.deny.iter().any(|x| x == d)));
            assert_eq!(
                l.profile.limits.max_executors,
                Some(if id == "supervisor" { 3 } else { 0 })
            );
            assert_eq!(digest(l.text.as_bytes()), l.digest);
            assert!(l.profile.definition.contains(&p.skills.members()[id].skills[0].text));
        }
        assert_eq!(
            p.roles["engineer"].ceiling.as_ref().unwrap().digest,
            p.roles["supervisor"].digest
        );
        assert_ne!(p.digest, prepare(dir, &r, "second").digest);
        let edited = units::parse_pilot(&with_backlog().replace("Clarify scope", "Clarify new scope")).unwrap();
        assert_ne!(p.digest, plan(dir, &r, edited, "first").unwrap().digest);
        r.project = "other".into();
        assert_ne!(p.digest, prepare(dir, &r, "first").digest);
        r.project = "sample".into();
        r.revision = runner::random_id();
        assert_ne!(p.digest, prepare(dir, &r, "first").digest);
        r.revision = "shipped".into();
        let mut file = crate::roles::read(dir).roles.unwrap();
        file.roles["lead"].permissions.deny.push("WebFetch".into());
        std::fs::write(dir.join("roles.yaml"), crate::roles::render(&file).unwrap()).unwrap();
        let changed = prepare(dir, &r, "first");
        assert_ne!(p.digest, changed.digest);
        assert!(changed.roles["engineer"]
            .profile
            .tools
            .deny
            .contains(&"WebFetch".into()));
    }

    #[test]
    fn each_run_has_its_own_ceiling_and_fresh_validator_per_head() {
        let temp = tempfile::tempdir().unwrap();
        let mut r = Request::parse(request(temp.path())).unwrap();
        let p = prepare(temp.path(), &r, "first");
        let mut book = Book::default();
        r.digest = Some(p.digest.clone());
        r.issue = Some("MCR-482".into());
        r.action = Action::Start;
        assert!(book.reserve(&r, &p, &[]).is_err());
        book.binding = Some("bound".into());
        book.approved = r.digest.clone();
        let first = book.reserve(&r, &p, &[]).unwrap();
        assert!(book.reserve(&r, &p, &[]).is_err());
        let lead = json!({"id":first["unitSession"],"meta":{"unitRun":first["unitRun"]}});
        let mut live = vec![lead.clone()];
        r.run_id = Some(book.records[0].run_id.clone());
        r.action = Action::Engineer;
        assert!(book.reserve(&r, &p, &live).is_err());
        book.records[0].confirmed = true;
        for _ in 0..3 {
            let e = book.reserve(&r, &p, &live).unwrap();
            live.push(json!({"id":e["unitSession"]}));
            assert_eq!(e["supervisor"], lead["id"]);
            assert_eq!(e["refs"], json!(["jira:MCR-482"]));
            book.records.last_mut().unwrap().confirmed = true;
        }
        assert!(book.reserve(&r, &p, &live).is_err());
        live.pop();
        book.reserve(&r, &p, &live).unwrap();
        book.records.last_mut().unwrap().confirmed = true;
        r.action = Action::Validate;
        for n in 1..=4 {
            r.head = Some(n.to_string().repeat(40));
            let v = book.reserve(&r, &p, &live).unwrap();
            assert!(v["supervisor"].is_null());
            assert_eq!(v["worktree"]["commit"], json!(r.head));
            book.records.last_mut().unwrap().confirmed = true;
            assert!(book.reserve(&r, &p, &live).is_err());
            r.head = Some("a".repeat(40));
            assert!(book
                .reserve(&r, &p, &[lead.clone(), json!({"id":v["unitSession"]})])
                .is_err());
        }
        assert!(book.reserve(&r, &p, &live).unwrap_err().contains("Four"));
        r.action = Action::Start;
        r.issue = Some("MCR-501".into());
        let second = book.reserve(&r, &p, &live).unwrap();
        assert_ne!(first["unitRun"], second["unitRun"]);
        assert_eq!(second["refs"], json!(["jira:MCR-501"]));
    }

    #[test]
    fn recovery_needs_exact_runner_identity_and_preserves_rounds() {
        let temp = tempfile::tempdir().unwrap();
        let mut r = Request::parse(request(temp.path())).unwrap();
        let p = prepare(temp.path(), &r, "first");
        let mut book = Book {
            binding: Some("bound".into()),
            approved: Some(p.digest.clone()),
            ..Book::default()
        };
        r.digest = book.approved.clone();
        r.action = Action::Start;
        r.issue = Some("MCR-482".into());
        let start = book.reserve(&r, &p, &[]).unwrap();
        r.run_id = Some(book.records[0].run_id.clone());
        r.target = Some(book.records[0].session.clone());
        let row = json!({"id":start["unitSession"],"meta":{"unitRun":start["unitRun"],"unitMember":"supervisor"}});
        r.issue = Some("MCR-501".into());
        assert!(book.reserve(&r, &p, &[]).unwrap_err().contains("unconfirmed"));
        r.action = Action::Reconcile;
        assert!(book.reconcile(&r, &[]).is_err());
        let mut wrong = row.clone();
        wrong["meta"]["unitRun"] = json!("other");
        assert!(book.reconcile(&r, &[wrong]).is_err());
        r.action = Action::CloseMissing;
        assert!(book.reconcile(&r, std::slice::from_ref(&row)).is_err());
        assert!(book.reconcile(&r, &[json!({})]).is_err());
        r.action = Action::Reconcile;
        book.reconcile(&r, std::slice::from_ref(&row)).unwrap();
        assert!(book.reconcile(&r, std::slice::from_ref(&row)).is_err());
        r.action = Action::ReplaceLead;
        let mut bad = row.clone();
        bad["exit"] = json!({});
        assert!(book.reserve(&r, &p, &[bad]).is_err());
        let replaced = book.reserve(&r, &p, &[]).unwrap();
        book.records.last_mut().unwrap().confirmed = true;
        assert!(book.reserve(&r, &p, &[]).is_err());
        let live = [json!({"id":replaced["unitSession"],"meta":{"unitRun":start["unitRun"]}})];
        r.action = Action::Validate;
        r.head = Some("b".repeat(40));
        for _ in 0..4 {
            book.reserve(&r, &p, &live).unwrap();
            let last = book.records.last_mut().unwrap();
            r.target = Some(last.session.clone());
            r.action = Action::CloseMissing;
            book.reconcile(&r, &live).unwrap();
            assert!(book.reconcile(&r, &live).is_err());
            r.action = Action::ReplaceValidator;
        }
        assert!(book.reserve(&r, &p, &live).unwrap_err().contains("Four"));
    }

    #[test]
    fn unit_launch_requires_a_saved_exclusion() {
        let temp = tempfile::tempdir().unwrap();
        let h = Harness::open(temp.path());
        assert!(h.reserve_unit_conversation(None).is_err());
        std::fs::create_dir(temp.path().join("harness-state.json.tmp")).unwrap();
        assert!(h.reserve_unit_conversation(Some("first")).is_err());
    }

    #[test]
    fn past_requires_a_matching_member_only_for_the_same_agent() {
        let temp = tempfile::tempdir().unwrap();
        let h = Harness::open(temp.path());
        let mut rows = [json!({"id":"lead","meta":{"profile":"claude","unitRun":"run","unitMember":"supervisor"}})];
        assert!(h.check_unit_resume("other", Some((&rows, "codex"))).is_ok());
        assert!(h.check_unit_resume("other", Some((&rows, "claude"))).is_err());
        h.update(|store| {
            store.sessions.insert("lead".into(), super::super::Tracked {
                profile: "claude".into(),
                unit_run: Some("run".into()),
                unit_member: Some("supervisor".into()),
                launch_conversation: Some("first".into()),
                agent_session: Some("last".into()),
                ..Default::default()
            });
        });
        assert!(h.check_unit_resume("other", Some((&rows, "claude"))).is_ok());
        for id in ["first", "last"] {
            assert!(h.check_unit_resume(id, Some((&rows, "claude"))).is_err());
        }
        rows[0]["meta"]["unitMember"] = json!("engineer");
        assert!(h.check_unit_resume("other", Some((&rows, "claude"))).is_err());
    }

    #[test]
    fn cleared_and_expired_unit_conversations_stay_blocked() {
        use super::super::{apply_hook, read_store, Store, Tracked};
        let mut store = Store::default();
        store.sessions.insert(
            "lead".into(),
            Tracked {
                profile: "claude".into(),
                unit_run: Some("run".into()),
                launch_conversation: Some("first".into()),
                agent_session: Some("first".into()),
                ..Tracked::default()
            },
        );
        for id in ["middle", "last"] {
            apply_hook(
                &mut store,
                "lead",
                "SessionStart",
                &json!({"session_id":id,"source":"clear"}),
            );
        }
        assert_eq!(store.sessions["lead"].agent_session.as_deref(), Some("last"));
        store.remember_ended("lead", runner::now_ms());
        store.sessions.remove("lead");
        store.drop_ended("lead");
        let (stored, lost) = read_store(&serde_json::to_vec(&store).unwrap()).unwrap();
        assert!(lost.is_empty());
        let mut damaged = serde_json::to_value(&store).unwrap();
        damaged["unit_conversations"].as_array_mut().unwrap().push(json!(false));
        let (recovered, notice) = read_store(&serde_json::to_vec(&damaged).unwrap()).unwrap();
        assert_eq!(recovered.unit_conversations, stored.unit_conversations);
        assert!(notice.iter().any(|entry| entry.contains("unit_conversations")));
        for id in ["first", "middle", "last"] {
            assert!(stored.unit_conversations.contains(&digest(id.as_bytes())));
        }
    }

    #[test]
    fn the_vault_receipt_rejects_an_edited_or_missing_record() {
        let temp = tempfile::tempdir().unwrap();
        let vault = crate::vault::Held::default();
        let journal = Journal {
            dir: temp.path(),
            vault: &vault,
            account: "test".into(),
        };
        let mut req = request(temp.path());
        req["action"] = json!("status");
        let mut r = Request::parse(req).unwrap();
        let Opened::Ready(mut book) = journal.open(&r).unwrap() else {
            panic!()
        };
        book.approved = Some("first".into());
        book.binding = Some("bound".into());
        book.records.push(Record {
            run_id: "r".into(),
            digest: "d".into(),
            issue: "i".into(),
            member: "validator".into(),
            session: "v".into(),
            head: Some("a".repeat(40)),
            at: 1,
            confirmed: false,
            closed: true,
            replaces: None,
        });
        journal.save(&book).unwrap();
        let hash = vault.get("test").unwrap().unwrap();
        let path = temp.path().join(format!("test-{hash}.json"));
        let backup = temp.path().join(format!("test-{hash}.backup"));
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), bytes);
        std::fs::remove_file(&path).unwrap();
        assert!(journal.open(&r).is_err());
        std::fs::write(&path, "{}").unwrap();
        assert!(journal.open(&r).is_err());
        r.action = Action::Revoke;
        let Opened::Recovery(response) = journal.open(&r).unwrap() else {
            panic!()
        };
        assert_eq!(response["recovery"]["digest"], hash);
        std::fs::write(&path, &bytes).unwrap();
        r.action = Action::Approve;
        assert!(journal.open(&r).is_err());
        std::fs::write(&path, "{}").unwrap();
        r.action = Action::Recover;
        r.digest = Some("b".repeat(64));
        assert!(journal.open(&r).is_err());
        r.digest = Some(hash.clone());
        assert!(r.question().unwrap().contains("opted out"));
        std::fs::write(&backup, "{}").unwrap();
        assert!(journal.open(&r).is_err());
        std::fs::remove_file(&backup).unwrap();
        assert!(journal.open(&r).is_err());
        assert_eq!(vault.get("test").unwrap().unwrap(), format!("revoked:{hash}"));
        std::fs::write(&backup, &bytes).unwrap();
        let Opened::Recovery(response) = journal.open(&r).unwrap() else {
            panic!()
        };
        assert_eq!(response["restored"], true);
        assert!(journal.open(&r).is_err());
        r.action = Action::Status;
        let Opened::Ready(restored) = journal.open(&r).unwrap() else {
            panic!()
        };
        assert!(restored.binding.is_none() && restored.approved.is_none());
        assert!(restored.records[0].closed);
        assert_eq!(restored.records[0].session, "v");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "{}");
        assert_eq!(std::fs::read(backup).unwrap(), bytes);
    }
    #[test]
    fn recovery_restores_history_but_requires_new_opt_in_and_charter_approval() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        runner::set_consent(dir, true).unwrap();
        std::fs::write(dir.join("features.json"), r#"{"preset":"alpha"}"#).unwrap();
        let rig = crate::memory::tests::Rig::signed_in();
        let mut h = Harness::open(dir);
        h.memory = rig.memory.clone();
        let mut req = request(dir);
        req["revision"] = json!(units::save(dir, with_backlog(), "shipped").unwrap());
        let call = |r: &Value| h.control(&json!({"op":"unit_runtime","request":r}));
        let charter = call(&req).unwrap()["digest"].clone();
        req["digest"] = charter.clone();
        req["action"] = json!("optIn");
        call(&req).unwrap();
        req["action"] = json!("approve");
        assert_eq!(call(&req).unwrap()["approved"], true);
        let path = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name().unwrap().to_string_lossy().starts_with("unit-")
                    && p.extension().is_some_and(|e| e == "json")
            })
            .unwrap();
        std::fs::write(&path, "damaged").unwrap();
        req["action"] = json!("status");
        assert!(call(&req).is_err());
        req["action"] = json!("revoke");
        let revoked = call(&req).unwrap();
        req["action"] = json!("status");
        assert_eq!(call(&req).unwrap(), revoked);
        req["action"] = json!("optIn");
        assert!(call(&req).is_err());
        req["action"] = json!("recover");
        req["digest"] = revoked["recovery"]["digest"].clone();
        assert_eq!(call(&req).unwrap()["restored"], true);
        req["action"] = json!("status");
        let restored = call(&req).unwrap();
        assert_eq!(restored["optedIn"], false);
        assert_eq!(restored["approved"], false);
        req["digest"] = charter;
        req["action"] = json!("approve");
        assert!(call(&req).is_err());
        req["action"] = json!("optIn");
        assert_eq!(call(&req).unwrap()["approved"], false);
        req["action"] = json!("approve");
        assert_eq!(call(&req).unwrap()["approved"], true);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "damaged");
    }

    #[test]
    fn identical_import_and_changed_sign_in_never_reuse_approval() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        runner::set_consent(dir, true).unwrap();
        std::fs::write(dir.join("features.json"), r#"{"preset":"alpha"}"#).unwrap();
        let rig = crate::memory::tests::Rig::signed_in();
        let mut h = Harness::open(dir);
        h.memory = rig.memory.clone();
        let mut req = request(dir);
        let revision = units::save(dir, with_backlog(), "shipped").unwrap();
        req["revision"] = json!(revision);
        let call = |r: &Value| h.control(&json!({"op":"unit_runtime","request":r}));
        req["digest"] = call(&req).unwrap()["digest"].clone();
        req["action"] = json!("optIn");
        call(&req).unwrap();
        req["action"] = json!("approve");
        assert_eq!(call(&req).unwrap()["approved"], true);
        let imported = units::save(dir, with_backlog(), &revision).unwrap();
        assert!(call(&req).is_err());
        req["revision"] = json!(imported);
        assert!(call(&req).is_err());
        req["action"] = json!("status");
        let next = call(&req).unwrap();
        assert_eq!(next["approved"], false);
        assert_eq!(next["optedIn"], true);
        let under = h.enter();
        h.memory.disconnect();
        rig.sign_in();
        assert!(h
            .control_at(&json!({"op":"unit_runtime","request":req}), &under)
            .is_err());
        let signed = call(&req).unwrap();
        assert_eq!(signed["optedIn"], false);
        assert_ne!(next["digest"], signed["digest"]);
    }

    #[cfg(unix)]
    #[test]
    fn operator_control_uses_real_worktrees_and_a_recording_runner() {
        exercise_unit_runner(false);
    }

    #[cfg(unix)]
    #[test]
    fn lost_spawn_and_list_do_not_let_past_resume_a_unit() {
        exercise_unit_runner(true);
    }

    #[cfg(unix)]
    fn exercise_unit_runner(lose_spawn: bool) {
        use crate::runner::lock;
        use std::sync::Arc;
        let base = crate::ipc::test_socket_dir("mcr482");
        std::fs::create_dir_all(&base).unwrap();
        let temp = tempfile::tempdir_in(base).unwrap();
        let dir = dunce::canonicalize(temp.path()).unwrap();
        let repo = dir.join("track/repo");
        let commit = crate::worktrees::tests::init(&repo);
        runner::set_consent(&dir, true).unwrap();
        let (spawned, server) = super::super::tests::recording_runner(&dir, Arc::new(Mutex::new(Vec::new())), std::time::Duration::ZERO, lose_spawn);
        let mut h = Harness::open(&dir);
        h.launch_home = Some(dir.join("home"));
        let mut req = request(&repo);
        let call = |h: &Harness, req: &Value| h.control(&json!({"op":"unit_runtime","request":req}));
        assert!(call(&h, &req).is_err());
        let rig = crate::memory::tests::Rig::signed_in();
        h.memory = rig.memory.clone();
        assert!(call(&h, &req).is_err());
        std::fs::write(dir.join("features.json"), r#"{"preset":"alpha"}"#).unwrap();
        let shipped = call(&h, &req).unwrap();
        assert!(shipped["blockers"].to_string().contains("evaluator-claude"));
        let rev = units::save(&dir, with_backlog(), "shipped").unwrap();
        req["revision"] = json!(rev);
        let status = call(&h, &req).unwrap();
        assert_eq!(status["blockers"], json!([]));
        req["digest"] = status["digest"].clone();
        req["action"] = json!("approve");
        assert!(call(&h, &req).is_err());
        req["action"] = json!("optIn");
        assert_eq!(call(&h, &req).unwrap()["approved"], false);
        req["issue"] = json!("MCR-482");
        req["action"] = json!("start");
        assert!(call(&h, &req).is_err());
        req["action"] = json!("approve");
        assert_eq!(call(&h, &req).unwrap()["approved"], true);
        assert!(lock(&spawned).is_empty());
        req["action"] = json!("start");
        if lose_spawn {
            let error = call(&h, &req).unwrap_err();
            assert!(error.contains("launch could not be confirmed"), "{error}");
            let row = lock(&spawned)[0].clone();
            let id = row["id"].as_str().unwrap();
            assert!(!lock(&h.store).sessions.contains_key(id));
            let command = row["argv"].as_array().unwrap().last().unwrap().as_str().unwrap();
            let conversation = command.split_once("--session-id").unwrap().1.split_whitespace().next().unwrap().trim_matches('\'');
            assert!(crate::agents::is_uuid(conversation));
            let mut reopened = Harness::open(&dir);
            reopened.launch_home = h.launch_home.clone();
            let resume = |id: &str| reopened.control(&json!({"op":"create", "resume":id})).unwrap_err();
            assert!(resume(conversation).contains("outside its run"));
            // Simulate an older launch with no exclusion. A real transcript
            // gets through discovery, but the runner still knows the member.
            let unknown = super::super::new_uuid();
            let projects = reopened.launch_home.as_ref().unwrap().join(".claude/projects/-example");
            std::fs::create_dir_all(&projects).unwrap();
            let line = json!({"type":"user","cwd":row["cwd"]});
            std::fs::write(projects.join(format!("{unknown}.jsonl")), format!("{line}\n")).unwrap();
            let refusal = resume(&unknown);
            assert!(refusal.contains("Cannot verify a Unit"), "{refusal}");
            reopened.runner(json!({"op":"signal","id":id})).unwrap();
            assert!(resume(&unknown).contains("Cannot verify a Unit"));
            reopened.runner(json!({"op":"forget","id":id})).unwrap();
            assert!(resume(conversation).contains("outside its run"));
            assert_eq!(lock(&spawned).len(), 1);
            super::super::tests::stop_test_runner(&dir, server);
            return;
        }
        let started = call(&h, &req).unwrap();
        let lead = &started["runs"][0];
        let id = lead["session"].as_str().unwrap();
        assert_eq!(lead["member"], "supervisor");
        req["runId"] = lead["runId"].clone();
        req["action"] = json!("engineer");
        let engineer = call(&h, &req).unwrap();
        let worker = engineer["runs"][1]["session"].as_str().unwrap();
        assert_eq!(lock(&h.store).sessions[worker].supervisor.as_deref(), Some(id));
        assert!(h
            .agent_tool(id, "executor_create", &json!({"profile":"claude","task":"other"}))
            .is_err());
        req["action"] = json!("validate");
        req["head"] = json!("0".repeat(40));
        assert!(call(&h, &req).is_err());
        req["head"] = json!(commit);
        let reviewed = call(&h, &req).unwrap();
        let validator = reviewed["runs"][2]["session"].as_str().unwrap();
        assert!(lock(&h.store).sessions[validator].supervisor.is_none());
        assert!(h.bind(validator, Some(id)).is_err());
        assert!(h.restart_plan(validator, true, true).is_err());
        assert!(call(&h, &req).is_err());
        for row in lock(&spawned).iter() {
            assert_eq!(row["meta"]["unitRun"], lead["runId"]);
            assert_eq!(row["meta"]["profile"], "claude");
            assert!(row["argv"].to_string().contains("unit-plugin-"));
            let tracked = lock(&h.store).sessions[row["id"].as_str().unwrap()].clone();
            assert_eq!(tracked.refs, ["jira:MCR-482"]);
            assert_eq!(json!(tracked.unit_run), lead["runId"]);
            let resume = json!({"op":"create","resume":tracked.launch_conversation});
            assert!(h.control(&resume).unwrap_err().contains("outside its run"));
            let pin = profiles::pinned(&dir, &tracked.agent_profile.unwrap()).unwrap();
            assert!(!pin.profile.delivers());
            assert!(pin.profile.definition.contains(LIMIT));
        }
        assert_eq!(lock(&spawned).len(), 3);
        // The runner stays up while Work changes identity.
        h.memory.disconnect();
        rig.sign_in();
        req["action"] = json!("status");
        let renewed = call(&h, &req).unwrap();
        assert_eq!(renewed["optedIn"], false);
        assert_eq!(renewed["approved"], false);
        assert_eq!(renewed["runs"], json!([]));
        assert_eq!(renewed["charter"], started["charter"]);
        req["action"] = json!("optIn");
        assert!(call(&h, &req).is_err());
        req["digest"] = renewed["digest"].clone();
        assert_eq!(call(&h, &req).unwrap()["runs"], reviewed["runs"]);
        req["action"] = json!("start");
        assert!(call(&h, &req).is_err());
        req["action"] = json!("approve");
        let r = Request::parse(req.clone()).unwrap();
        let details = r.approval_details(&call(&h, &req).unwrap()).unwrap();
        for member in ["supervisor", "engineer", "validator"] {
            assert!(details.contains(member));
        }
        assert!(r.approval_details(&started).is_err());
        req["action"] = json!("start");
        assert!(call(&h, &req).unwrap_err().contains("already"));
        req["action"] = json!("replaceValidator");
        req["target"] = json!(validator);
        assert!(call(&h, &req).is_err());
        // The independent validator closes on its final handoff, even without a supervisor.
        h.agent_tool(validator, "set_status", &json!({"role":"independent reviewer"}))
            .unwrap();
        let finish = || {
            h.agent_tool(
                validator,
                "report",
                &json!({"kind":"done","text":"Final validation handoff"}),
            )
            .unwrap();
            h.hook(validator, "Stop", &json!({"last_assistant_message":"handoff"}));
        };
        finish();
        let still_live = || {
            h.runner_sessions()
                .unwrap()
                .iter()
                .any(|row| row["id"] == validator && row["exit"].is_null())
        };
        let quiet = || vec![super::super::Process { pid: 123456789, command: "claude".into(), ..Default::default() }];
        h.close_units_with(runner::now_ms() + 6000, quiet);
        assert!(still_live()); // runner has not supplied a PID
        h.runner(json!({"op":"test-pid","id":validator,"pid":123456789})).unwrap();
        h.close_finished_units();
        assert!(still_live());
        h.control(&json!({"op":"operator_input","id":validator,"draft":false}))
            .unwrap();
        assert!(lock(&h.store).sessions[validator].unit_handoff.is_none());
        h.close_units_with(runner::now_ms() + 6000, quiet);
        assert!(still_live());
        h.hook(validator, "UserPromptSubmit", &json!({}));
        finish();
        h.update(|s| s.sessions.get_mut(validator).unwrap().draft = true);
        h.close_units_with(runner::now_ms() + 6000, quiet);
        assert!(still_live());
        h.update(|s| s.sessions.get_mut(validator).unwrap().draft = false);
        h.close_units_with(runner::now_ms() + 6000, Vec::new);
        assert!(still_live()); // unavailable process table
        h.close_units_with(runner::now_ms() + 6000, quiet);
        let rows = h.runner_sessions().unwrap();
        assert!(rows.iter().any(|row| row["id"] == validator && !row["exit"].is_null()));
        assert!(rows.iter().any(|row| row["id"] == worker && row["exit"].is_null()));
        assert!(lock(&h.store)
            .reports
            .iter()
            .any(|r| r.session == validator && r.text == "Final validation handoff"));
        req["head"] = json!("a".repeat(40));
        assert!(call(&h, &req).unwrap_err().contains("same head"));
        req["head"] = json!(commit);
        let retry = call(&h, &req).unwrap();
        assert_eq!(retry["runs"][3]["replaces"], validator);
        assert_eq!(retry["runs"][3]["runId"], lead["runId"]);
        assert_ne!(retry["runs"][3]["session"], validator);
        assert_eq!(retry["runs"][3]["head"], commit);
        assert!(call(&h, &req).is_err());
        let imported = units::save(&dir, with_backlog(), &rev).unwrap();
        req["revision"] = json!(imported);
        req["action"] = json!("status");
        let edited = call(&h, &req).unwrap();
        assert_eq!(edited["approved"], false);
        assert_eq!(edited["runs"], retry["runs"]);
        req["digest"] = edited["digest"].clone();
        req["action"] = json!("approve");
        call(&h, &req).unwrap();
        req["action"] = json!("engineer");
        assert!(call(&h, &req).is_err());
        assert_eq!(lock(&spawned).len(), 4);
        req["action"] = json!("replaceLead");
        req["target"] = json!(id);
        assert!(call(&h, &req).is_err());
        h.runner(json!({"op":"signal","id":id,"signal":"HUP"})).unwrap();
        h.update(|s| s.sessions.get_mut(worker).unwrap().supervisor = None);
        let replaced = call(&h, &req).unwrap();
        let new_lead = &replaced["runs"][4];
        assert_eq!(new_lead["replaces"], id);
        assert_eq!(new_lead["runId"], lead["runId"]);
        assert_ne!(new_lead["session"], id);
        assert_eq!(json!(lock(&h.store).sessions[worker].supervisor), new_lead["session"]);
        assert!(call(&h, &req).is_err());
        req["action"] = json!("engineer");
        for _ in 0..2 {
            let workers = call(&h, &req).unwrap();
            let latest = workers["runs"].as_array().unwrap().last().unwrap()["session"]
                .as_str()
                .unwrap();
            assert_eq!(json!(lock(&h.store).sessions[latest].supervisor), new_lead["session"]);
        }
        assert!(call(&h, &req).unwrap_err().contains("limit"));
        assert_eq!(lock(&spawned).len(), 7);
        h.runner(json!({"op":"signal","id":worker,"signal":"HUP"})).unwrap();
        call(&h, &req).unwrap();
        assert_eq!(lock(&spawned).len(), 8);
        req["action"] = json!("revoke");
        req["revision"] = json!("obsolete");
        req["digest"] = Value::Null;
        assert_eq!(call(&h, &req).unwrap()["optedIn"], false);
        req["revision"] = edited["revision"].clone();
        req["digest"] = edited["digest"].clone();
        req["action"] = json!("status");
        let revoked = call(&h, &req).unwrap();
        assert_eq!(revoked["optedIn"], false);
        assert_eq!(revoked["approved"], false);
        req["action"] = json!("engineer");
        assert!(call(&h, &req).is_err());
        assert!(!dir.join("roles.yaml").exists());
        super::super::tests::stop_test_runner(&dir, server);
    }
}
