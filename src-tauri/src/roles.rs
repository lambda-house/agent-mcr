//! Roles (MCR-400; design D18, revision 3, in `docs/AGENT_HARNESS_DESIGN.md`).
//!
//! Every agent role is an entry of one file, `<config dir>/roles.yaml`, which
//! the person edits in Settings → Roles or by hand. Only the Supervisor is
//! fixed: a file without it, or one that cannot be read, leaves the compiled
//! Supervisor in use. The other roles are seeded from `roles-seed.yaml` and
//! are ordinary entries. The seed is for everyone who installs the app: it
//! names no skill, server, reservation or host of ours (MCR-25).
//!
//! A role is expanded into an `AgentProfile` with the id `<rules>@<name>` and
//! goes through `profiles::check` like any profile: the file is read as it
//! is, with no approval (the owner's decision of 2026-12-08), so the check is
//! what bounds it. Any program of the owner's user can write the file; no
//! agent or supervisor tool does.

use crate::agents::Facts;
use crate::profiles::{self, AgentProfile, Context, Contract, DoneField, Inference, Inventory, Limits, Mcp, Permissions, Push, Role, Tools, Worktree};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The roles file, in the config folder
pub const FILE: &str = "roles.yaml";
/// What the file holds when there is none yet
pub const SEED: &str = include_str!("roles-seed.yaml");
/// The seed of the builds before MCR-25, as a person may have saved it: with
/// our skills, servers and reservations and the SRE role. Saved roles are the
/// person's own, so they must go on working as they are
#[cfg(test)]
pub const SAVED_BEFORE: &str = include_str!("roles-saved-before.yaml");
/// The one role every file has
pub const SUPERVISOR: &str = "supervisor";

const MAX_FILE: u64 = 256 * 1024;
const MAX_ROLES: usize = 64;
const MAX_LABEL: usize = 60;
const MAX_DEFINITION: usize = 16 * 1024;
const MAX_SKILLS: usize = 64;
const MAX_SKILL_TEXT: usize = 64 * 1024;

/// The ids of the built-in profiles before roles, and the seeded role each
/// became: a session, a guide or a supervisor that names an old id still
/// finds the role, for as long as the file has a role of that name. The seed
/// has no `sre` since MCR-25; a saved file may
pub const OLD_IDS: [(&str, &str); 9] = [
    ("supervisor@claude-opus", "supervisor"),
    ("lead@claude-opus", "lead"),
    ("lead@codex", "lead-codex"),
    ("validator@codex", "validator"),
    ("validator@claude-opus", "validator-claude"),
    ("implementer@claude-opus", "implementer"),
    ("implementer@codex", "implementer-codex"),
    ("sre@claude-sonnet", "sre"),
    ("backlog@claude-opus", "backlog"),
];

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct RolesFile {
    #[serde(default)]
    pub roles: IndexMap<String, RoleDef>,
    /// Skills written in the app (slice R3); read and checked, not yet shipped
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub skills: IndexMap<String, SkillDef>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct SkillDef {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub text: String,
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum DenySet {
    /// `profiles::FORCE_PUSH_DENIES`
    ForcePush,
    /// `profiles::NO_DELIVERY_DENIES`
    PushAndMerge,
}

impl DenySet {
    pub fn rules(self) -> &'static [&'static str] {
        match self {
            DenySet::ForcePush => &profiles::FORCE_PUSH_DENIES,
            DenySet::PushAndMerge => &profiles::NO_DELIVERY_DENIES,
        }
    }
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct RolePermissions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan_first: bool,
    #[serde(default, skip_serializing_if = "is_no_push")]
    pub push: Push,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deny_sets: Vec<DenySet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deny: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
}

fn is_no_push(p: &Push) -> bool {
    *p == Push::None
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct RoleContract {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<DoneField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_status_every_min: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owner_words: Vec<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct RoleDef {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// The harness's own rules for a kind of role; left out: none
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub definition: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// An endpoint of Settings → Inference by id (MCR-408); `model` is then
    /// one of its models
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub permissions: RolePermissions,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp: Vec<String>,
    #[serde(default, skip_serializing_if = "Inventory::is_empty")]
    pub inventory: Inventory,
    #[serde(default)]
    pub contract: RoleContract,
    #[serde(default)]
    pub limits: Limits,
}

/// The file's text read as roles. The error names the line where there is one
pub fn parse(text: &str) -> Result<RolesFile, String> {
    let file: RolesFile = serde_yaml::from_str(text).map_err(|e| match e.location() {
        Some(at) => format!("line {}: {}", at.line(), strip_location(&e.to_string())),
        None => e.to_string(),
    })?;
    if file.roles.len() > MAX_ROLES {
        return Err(format!("roles: at most {MAX_ROLES}"));
    }
    if !file.roles.contains_key(SUPERVISOR) {
        return Err("roles.supervisor: the Supervisor is always there and cannot be removed".into());
    }
    if file.skills.len() > MAX_SKILLS {
        return Err(format!("skills: at most {MAX_SKILLS}"));
    }
    for (name, skill) in &file.skills {
        check_skill(name, skill).map_err(|e| format!("skills.{name}.{e}"))?;
    }
    Ok(file)
}

/// serde_yaml ends its messages with " at line L column C"; the line is said first instead
fn strip_location(s: &str) -> String {
    match s.rfind(" at line ") {
        Some(i) => s[..i].to_string(),
        None => s.to_string(),
    }
}

fn check_skill(name: &str, s: &SkillDef) -> Result<(), String> {
    if !role_name(name) {
        return Err("name: lower-case letters, digits and '-', at most 40".into());
    }
    if s.description.chars().count() > 200 || s.description.contains(['\n', '\r']) || !profiles::shown(&s.description) {
        return Err("description: one line of at most 200 characters".into());
    }
    if s.text.trim().is_empty() {
        return Err("text: a skill needs its text".into());
    }
    if s.text.len() > MAX_SKILL_TEXT || !multiline(&s.text) {
        return Err(format!("text: at most {} KB of text", MAX_SKILL_TEXT / 1024));
    }
    Ok(())
}

/// A role's or a skill's name: the variant of its profile id
pub fn role_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Text of several lines that is shown as written: no control or direction characters but line ends and tabs
fn multiline(s: &str) -> bool {
    s.lines().all(|l| profiles::shown(&l.replace('\t', " ")))
}

/// The harness kind a role's `rules` names
fn kind(name: &str, rules: Option<&str>) -> Result<Role, String> {
    if name == SUPERVISOR {
        return match rules {
            None | Some("supervisor") => Ok(Role::Supervisor),
            Some(_) => Err("rules: the Supervisor's rules are fixed".into()),
        };
    }
    match rules {
        None | Some("custom") => Ok(Role::Custom),
        Some("lead") => Ok(Role::Lead),
        Some("validator") => Ok(Role::Validator),
        Some("implementer") => Ok(Role::Implementer),
        Some("sre") => Ok(Role::Sre),
        Some("backlog") => Ok(Role::Backlog),
        Some("supervisor") => Err("rules: there is one Supervisor, the role named supervisor".into()),
        Some(_) => Err("rules: lead, validator, implementer, sre or backlog, or leave it out".into()),
    }
}

/// The profile a role is launched as, checked. Its faults are named by the
/// role file's fields, not the profile's
pub fn expand(name: &str, r: &RoleDef) -> Result<AgentProfile, String> {
    if !role_name(name) {
        return Err("name: lower-case letters, digits and '-', at most 40".into());
    }
    let role = kind(name, r.rules.as_deref())?;
    if r.label.chars().count() > MAX_LABEL || r.label.contains(['\n', '\r']) || !profiles::shown(&r.label) {
        return Err(format!("label: one line of at most {MAX_LABEL} characters"));
    }
    if r.definition.len() > MAX_DEFINITION || !multiline(&r.definition) {
        return Err(format!("definition: at most {} KB of text", MAX_DEFINITION / 1024));
    }
    let mut deny: Vec<String> = Vec::new();
    for rule in r.permissions.deny_sets.iter().flat_map(|s| s.rules().iter().map(|r| r.to_string())).chain(r.permissions.deny.iter().cloned()) {
        if !deny.contains(&rule) {
            deny.push(rule);
        }
    }
    let p = AgentProfile {
        id: format!("{}@{name}", role.as_str()),
        version: 1,
        role,
        adapter: r.agent.clone(),
        label: r.label.clone(),
        summary: r.summary.clone(),
        definition: r.definition.trim_end().to_string(),
        inference: Inference { source: Default::default(), model: r.model.clone(), fallback_model: r.fallback_model.clone(), effort: r.effort.clone(), endpoint: r.endpoint.clone() },
        // The Supervisor never starts with a plan (MCR-318): its plan_first is not used, so it
        // cannot make the role fail its check either; the file keeps it, the screen says so (review r12)
        permissions: Permissions { mode: r.permissions.mode.clone(), start: r.permissions.plan_first.then(|| "plan".to_string()).filter(|_| role != Role::Supervisor), push: r.permissions.push, worktree: r.permissions.worktree },
        tools: Tools { deny, only: r.permissions.only.clone() },
        context: Context { skills: r.skills.clone(), mcp: Mcp { require: r.mcp.clone() }, inventory: r.inventory.clone() },
        contract: Contract { done: r.contract.done.clone(), report_status_every_min: r.contract.report_status_every_min, owner_words: r.contract.owner_words.clone(), independent: role == Role::Validator },
        limits: r.limits.clone(),
    };
    profiles::check(&p, profiles::Origin::Operator).map_err(|e| in_file_terms(&e))?;
    Ok(p)
}

/// A fault of `profiles::check` in the role file's words
fn in_file_terms(e: &str) -> String {
    const NAMES: [(&str, &str); 12] = [
        ("inference.endpoint", "endpoint"),
        ("inference.model", "model"),
        ("inference.fallback_model", "fallback_model"),
        ("inference.effort", "effort"),
        ("inference.source", "model"),
        ("permissions.start", "permissions.plan_first"),
        ("tools.deny", "permissions.deny"),
        ("tools.only", "permissions.only"),
        ("tools", "permissions.deny"),
        ("context.skills", "skills"),
        ("context.mcp.require", "mcp"),
        ("adapter", "agent"),
    ];
    for (from, to) in NAMES {
        if let Some(rest) = e.strip_prefix(from).filter(|r| r.starts_with(':')) {
            return format!("{to}{rest}");
        }
    }
    match e.strip_prefix("id:") {
        Some(rest) => format!("name:{rest}"),
        None => e.replace("profile", "role"),
    }
}

/// What the config folder holds: the file's text, or the seed when there is
/// none. Never read through a link. `None` text: no file yet
pub struct Read {
    pub text: Option<String>,
    pub roles: Result<RolesFile, String>,
}

impl Read {
    /// The text the screen shows: the file's, or the seed's
    pub fn shown(&self) -> &str {
        self.text.as_deref().unwrap_or(SEED)
    }
}

pub fn read(config_dir: &Path) -> Read {
    let path = config_dir.join(FILE);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Read { text: None, roles: parse(SEED) },
        Err(e) => return Read { text: None, roles: Err(format!("{FILE}: {e}")) },
    };
    if !meta.is_file() {
        return Read { text: None, roles: Err(format!("{FILE} is not a regular file (a link is never followed)")) };
    }
    if meta.len() > MAX_FILE {
        return Read { text: None, roles: Err(format!("{FILE} is larger than {} KB", MAX_FILE / 1024)) };
    }
    match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| String::from_utf8(b).map_err(|_| "not UTF-8 text".into())) {
        Ok(text) => {
            let roles = parse(&text).map_err(|e| format!("{FILE}, {e}"));
            Read { text: Some(text), roles }
        }
        Err(e) => Read { text: None, roles: Err(format!("{FILE}: {e}")) },
    }
}

/// One role's fault, for the screen and `profiles_list`
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Fault {
    pub role: String,
    pub error: String,
}

/// Every role expanded: the profiles that pass, and a fault for each that does not
pub fn expand_all(file: &RolesFile) -> (Vec<AgentProfile>, Vec<Fault>) {
    let mut ok = Vec::new();
    let mut faults = Vec::new();
    for (name, def) in &file.roles {
        match expand(name, def) {
            Ok(p) => ok.push(p),
            Err(error) => faults.push(Fault { role: name.clone(), error }),
        }
    }
    (ok, faults)
}

/// Where the service keeps the digest of roles.yaml as last saved from
/// Settings → Roles (MCR-400): in the secret store, which an agent cannot
/// write without a prompt, rather than beside the file, which it can. A
/// notice only: a changed file is still read and blocks nothing
#[cfg_attr(test, allow(dead_code))]
pub const KEYCHAIN_SERVICE: &str = "cc.lambdahouse.agent-mcr.roles";
const KNOWN_ACCOUNT: &str = "roles.yaml";

/// The store of that digest; no test reaches the Keychain
pub fn known_vault() -> Box<dyn crate::vault::Vault> {
    #[cfg(test)]
    return Box::new(crate::vault::Held::default());
    #[cfg(not(test))]
    Box::new(crate::vault::Keychain::new(KEYCHAIN_SERVICE, "The digest of roles.yaml"))
}

/// The digest of the file as it is now; none when there is no file (the
/// seed is offered)
fn file_digest(config_dir: &Path) -> Option<String> {
    read(config_dir).text.map(|t| crate::profiles::digest(t.as_bytes()))
}

/// The service, on the app's word after a save: the file as it is now is the
/// operator's. It reads the file itself; the app sends no digest
pub fn mark_known(config_dir: &Path, vault: &dyn crate::vault::Vault) -> Result<(), String> {
    match file_digest(config_dir) {
        Some(d) => vault.set(KNOWN_ACCOUNT, &d),
        None => vault.delete(KNOWN_ACCOUNT),
    }
    .map_err(|why| format!("Not kept: {}", why.0))
}

/// Whether roles.yaml differs from what was last saved from the screen:
/// `{"changed": bool}`, or `{"unknown": why}` when the store did not answer
pub fn changed(config_dir: &Path, vault: &dyn crate::vault::Vault) -> serde_json::Value {
    let now = file_digest(config_dir);
    match vault.get(KNOWN_ACCOUNT) {
        Ok(known) => serde_json::json!({ "changed": known != now }),
        Err(why) => serde_json::json!({ "unknown": why.0 }),
    }
}

/// Writes the file whole, readable by the owner only, after it parsed. Called
/// only by the app on the person's Save
pub fn save(config_dir: &Path, text: &str) -> Result<(), String> {
    if text.len() as u64 > MAX_FILE {
        return Err(format!("{FILE} would be larger than {} KB", MAX_FILE / 1024));
    }
    parse(text)?;
    let path = config_dir.join(FILE);
    if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
        return Err(format!("{FILE} is not a regular file (a link is never followed)"));
    }
    profiles::write_private(config_dir, FILE, text.as_bytes())
}

/// The agent the Supervisor role names in this roles text, and in the file
/// as it is now (the seed's when there is none): Settings → Roles asks before
/// a save gives the Supervisor's tools to another agent (MCR-406). None where
/// the text does not parse
pub fn supervisor_agents(config_dir: &Path, next: &str) -> (Option<String>, Option<String>) {
    let agent = |file: &RolesFile| file.roles.get(SUPERVISOR).map(|r| r.agent.clone());
    let now = read(config_dir).roles.ok().as_ref().and_then(agent);
    (now, parse(next).ok().as_ref().and_then(agent))
}

/// The agent a Supervisor role on `agent` really starts: its own when that
/// agent may hold the seat (`can_supervise`, the rule `profiles::check`
/// applies), else the compiled Claude Supervisor that stands in for a
/// refused role (MCR-406 review r30)
pub fn seat_agent(agent: &str) -> &str {
    use crate::agents::envelope::Facts;
    if crate::agents::adapter(agent).can_supervise() { agent } else { "claude" }
}

/// What a save naming `asked` for the Supervisor does, against the agent the
/// file names `now` (none: the file is missing, unreadable or has no
/// supervisor role, and the compiled Claude Supervisor stands in): the agent
/// the next Supervisor starts, whether `asked` is refused, and whether the
/// agent that starts changes. A repair to the agent that already starts asks
/// nothing (MCR-406 review r30, r32)
pub fn seat_change<'a>(now: Option<&str>, asked: &'a str) -> (&'a str, bool, bool) {
    let next = seat_agent(asked);
    (next, next != asked, seat_agent(now.unwrap_or("claude")) != next)
}

/// The role an old built-in id became, if the file has it
pub fn renamed(old_id: &str) -> Option<&'static str> {
    OLD_IDS.iter().find(|(id, _)| *id == old_id).map(|(_, name)| *name)
}

/// The text of a roles file holding these roles, for the form view: the
/// person's comments are not kept
pub fn render(file: &RolesFile) -> Result<String, String> {
    serde_yaml::to_string(file).map_err(|e| e.to_string())
}

/// The agents a role can run on, as the role form needs them: what each
/// takes, and whether it may be the Supervisor's. Every agent is on
/// (MCR-406): every adapter of the agent kind, also one without a turn
/// signal (OpenCode, Antigravity), which may run a custom role; what a role
/// kind needs of it (`takesTasks`, `supervises`) is checked by role
pub fn agents() -> Vec<serde_json::Value> {
    crate::agents::adapters()
        .filter(|a| a.envelope().kind == crate::agents::envelope::Kind::Agent)
        .map(|a| {
            let can = a.expresses();
            let level = profiles::level(a);
            serde_json::json!({
                "id": a.id(), "label": a.profile().label,
                "supervises": a.can_supervise(), "takesTasks": level >= profiles::Level::C2,
                "model": can.model, "fallbackModel": can.fallback_model, "efforts": can.efforts, "modes": a.envelope().surface.rungs.iter().filter(|(_, r)| *r < crate::agents::envelope::Rung::Auto).map(|(w, _)| *w).collect::<Vec<_>>(), "rungs": a.envelope().surface.rungs.iter().filter(|(_, r)| *r < crate::agents::envelope::Rung::Auto).map(|(w, r)| (w.to_string(), serde_json::json!(r))).collect::<serde_json::Map<_, _>>(), "bareMode": a.envelope().surface.bare_word(), "modeOptional": a.envelope().surface.mode_optional, "editAsks": edit_asks(a), "guard": a.envelope().surface.guard, "tools": a.envelope().surface.tools.deny, "toolsOnly": a.envelope().surface.tools.only, "planFirst": can.plan_first,
                "inference": a.envelope().inference, "inventory": a.envelope().inventory,
            })
        })
        .collect()
}

/// The modes in which the agent still asks before each edit on this
/// system, although the mode's own words say it edits unasked: OpenCode's
/// `edit` on Windows, where the deny that keeps it out of the config folder
/// cannot be written, so its block asks instead (`opencode::permission`;
/// MCR-407 P3-10). Settings → Roles says so
fn edit_asks(a: &dyn crate::agents::Adapter) -> Vec<&'static str> {
    let s = a.envelope().surface;
    if s.guard != crate::agents::envelope::Guard::PermissionBestEffort || crate::agents::host_os() != "windows" {
        return Vec::new();
    }
    s.rungs.iter().filter(|(_, r)| *r == crate::agents::envelope::Rung::Edit).map(|(w, _)| *w).collect()
}

/// What the Roles screen shows of a file: each role with the id it is
/// started as, or its fault; whether its launch pushes and merges unasked.
/// With Settings → Inference read (`endpoints`), a role that names an
/// endpoint is checked against it as its launch will be: one the agent does
/// not speak, or a model it does not serve, is its fault now rather than at
/// the start (review of 66d756c, P2 6)
pub fn view(file: &RolesFile, endpoints: Option<&crate::inference::Settings>) -> serde_json::Value {
    let roles: Vec<serde_json::Value> = file
        .roles
        .iter()
        .map(|(name, def)| match expand(name, def).and_then(|p| match (endpoints, &p.inference.endpoint) {
            (Some(s), Some(_)) => s.resolve(&p.adapter, Some(&p.inference)).map(|_| p),
            _ => Ok(p),
        }) {
            Ok(p) => serde_json::json!({ "name": name, "id": p.id, "deliversWithoutAsking": crate::agents::adapter(&p.adapter).delivers_unasked(&p) }),
            Err(fault) => serde_json::json!({ "name": name, "fault": fault }),
        })
        .collect();
    serde_json::json!({ "roles": roles, "file": file })
}

#[cfg(test)]
mod tests {
    /// MCR-407 P3-10: on Windows, OpenCode's edit asks before each edit
    /// (no deny can be written there), and Settings → Roles is told so
    #[test]
    fn opencode_edit_asks_on_windows_and_the_roles_screen_is_told() {
        let asks = |os: &'static str, id: &str| crate::agents::with_host_os(os, || agents().into_iter().find(|a| a["id"] == id).unwrap()["editAsks"].clone());
        assert_eq!(asks("windows", "opencode"), serde_json::json!(["edit"]));
        assert_eq!(crate::agents::with_host_os("windows", || crate::agents::opencode_permission(&crate::agents::Launch { profile: "opencode", exe: "/x", settings: "C:/cfg/opencode-plugin/index.js", ..Default::default() }))["edit"], "ask");
        for (os, id) in [("macos", "opencode"), ("linux", "opencode"), ("windows", "claude"), ("windows", "antigravity"), ("windows", "qwen")] {
            assert_eq!(asks(os, id), serde_json::json!([]), "{os} {id}");
        }
    }

    /// Review round 3, P2-5: the Roles screen is told each mode's step, so
    /// a role moved to another agent keeps its step; never Auto
    #[test]
    fn the_roles_screen_is_told_the_step_of_each_mode() {
        let rungs = |id: &str| agents().into_iter().find(|a| a["id"] == id).unwrap()["rungs"].clone();
        assert_eq!(rungs("codex"), serde_json::json!({"read-only": "readOnly", "workspace-write": "edit"}));
        assert_eq!(rungs("antigravity"), serde_json::json!({"plan": "readOnly", "accept-edits": "edit"}));
        assert_eq!(rungs("claude"), serde_json::json!({"plan": "readOnly", "manual": "ask", "acceptEdits": "edit"}));
        for a in agents() {
            let words: Vec<&str> = a["rungs"].as_object().unwrap().keys().map(String::as_str).collect();
            let mut modes: Vec<&str> = a["modes"].as_array().unwrap().iter().map(|m| m.as_str().unwrap()).collect();
            modes.sort_unstable();
            assert_eq!(words, modes, "{}", a["id"]);
        }
    }

    /// Review r30: the save asks about the agent that really starts; one that may not hold the seat gives way to Claude
    #[test]
    fn a_supervisor_role_starts_its_agent_only_where_it_may_hold_the_seat() {
        assert_eq!(seat_agent("claude"), "claude");
        assert_eq!(seat_agent("codex"), "codex");
        for refused in ["qwen", "antigravity", "opencode", "pi", "shell", "unknown"] {
            assert_eq!(seat_agent(refused), "claude", "{refused}");
        }
    }

    /// Review r32: a file with no readable supervisor role already starts the compiled Claude one: repairing it
    /// to Claude asks nothing; to a refused agent it is named refused and changes nothing; a real change asks
    #[test]
    fn a_save_asks_only_when_the_agent_that_starts_changes() {
        assert_eq!(seat_change(None, "claude"), ("claude", false, false));
        assert_eq!(seat_change(Some("claude"), "claude"), ("claude", false, false));
        assert_eq!(seat_change(None, "qwen"), ("claude", true, false));
        assert_eq!(seat_change(Some("codex"), "claude"), ("claude", false, true));
        assert_eq!(seat_change(Some("claude"), "codex"), ("codex", false, true));
    }

    use super::*;

    #[test]
    fn the_seed_holds_the_built_ins_but_sre_and_each_passes_the_check() {
        let file = parse(SEED).unwrap();
        let (ok, faults) = expand_all(&file);
        assert!(faults.is_empty(), "{faults:?}");
        assert_eq!(ok.len(), 8);
        for (old, name) in OLD_IDS.into_iter().filter(|(_, name)| *name != "sre") {
            let p = ok.iter().find(|p| p.id.ends_with(&format!("@{name}"))).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(p.role.as_str(), old.split('@').next().unwrap(), "{name}");
        }
    }

    /// MCR-25: who installs the app gets roles that work on any computer. No
    /// shipped default, the compiled Supervisor included, names a skill, a
    /// server, a reservation, a host or a tool of ours
    #[test]
    fn no_shipped_default_names_a_thing_of_ours() {
        let file = parse(SEED).unwrap();
        assert!(file.skills.is_empty(), "the seed writes no skill");
        let (mut shipped, faults) = expand_all(&file);
        assert!(faults.is_empty(), "{faults:?}");
        shipped.push(profiles::parse(profiles::SUPERVISOR_FALLBACK, profiles::Origin::Builtin).unwrap());
        for p in &shipped {
            assert_eq!(p.context, Context::default(), "{}: a skill or server it expects", p.id);
            assert!(p.limits.reservations.is_empty(), "{}: a reservation", p.id);
            assert!(p.contract.owner_words.is_empty(), "{}: owner words of its own", p.id);
            assert_eq!(p.inference.endpoint, None, "{}: an endpoint", p.id);
            assert_eq!(p.definition, "", "{}: a definition", p.id);
            // A rule names the agent's own edit tools or is of a set the harness holds, never a tool of ours
            let held = |r: &str| ["Edit", "Write"].contains(&r) || profiles::FORCE_PUSH_DENIES.contains(&r) || profiles::NO_DELIVERY_DENIES.contains(&r);
            assert!(p.tools.deny.iter().all(|r| held(r)) && p.tools.only.is_none(), "{}: {:?}", p.id, p.tools);
        }
        // Nor in a label, a summary or a comment, which the YAML view shows
        for (file, text) in [("roles-seed.yaml", SEED), ("the compiled Supervisor", profiles::SUPERVISOR_FALLBACK)] {
            let text = text.to_lowercase();
            for ours in ["main-line", "discovered-work", "close-out", "mac-gate", "mermaid", "atlassian", "jira", "kubernetes", "kubectl", "sops", "teob", "lambda", "pragmasoft", "timur", "/users/", "://", ".local", "sre"] {
                assert!(!text.contains(ours), "{file} names {ours:?}");
            }
        }
    }

    /// MCR-25: the seed changed, the saved file did not. Every role in it is
    /// still offered, with what the person kept there, and reading it writes nothing
    #[test]
    fn roles_saved_before_the_seed_changed_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), SAVED_BEFORE).unwrap();
        let loaded = profiles::load(dir.path());
        assert!(loaded.invalid.is_empty(), "{:?}", loaded.invalid);
        assert_eq!(loaded.profiles.len(), OLD_IDS.len());
        for (old, name) in OLD_IDS {
            let p = &loaded.get(old).unwrap_or_else(|| panic!("{old}")).profile;
            assert!(p.id.ends_with(&format!("@{name}")), "{old}: {}", p.id);
        }
        let of = |id: &str| loaded.get(id).unwrap().profile.clone();
        assert_eq!(profiles::supervisor(dir.path()).unwrap().profile, of("supervisor@supervisor"));
        assert_eq!(of("supervisor@supervisor").context, Context { skills: vec!["main-line".into(), "discovered-work".into(), "close-out".into()], mcp: Mcp { require: vec!["atlassian".into()] }, inventory: Inventory::default() });
        assert_eq!(of("implementer@implementer").limits.reservations, ["mac-gate", "mermaid"]);
        for id in ["validator@validator-claude", "backlog@backlog"] {
            assert_eq!(of(id).tools.deny, ["Edit", "Write"]);
        }
        let sre = of("sre@sre");
        assert_eq!((sre.role, sre.context.mcp.require, sre.contract.owner_words), (Role::Sre, vec!["kubernetes".to_string()], vec!["restart".to_string(), "scale".to_string()]));
        assert!(profiles::picker(dir.path()).iter().any(|p| p["id"] == "sre@sre"), "the start menu offers it");
        assert_eq!(std::fs::read_to_string(dir.path().join(FILE)).unwrap(), SAVED_BEFORE);
    }

    /// MCR-25: without a saved file the SRE role is gone, and said to be. A
    /// session started with it before the update restarts from its pin
    #[test]
    fn without_saved_roles_an_sre_session_keeps_its_pinned_profile() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), SAVED_BEFORE).unwrap();
        let sre = profiles::choose(dir.path(), "sre@claude-sonnet").unwrap();
        profiles::pin(dir.path(), &sre).unwrap();
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        for id in ["sre@sre", "sre@claude-sonnet"] {
            let error = profiles::choose(dir.path(), id).unwrap_err();
            assert!(error.contains(id) && error.contains("profiles_list"), "{error}");
        }
        assert_eq!(profiles::pinned(dir.path(), &sre.reference()).unwrap().profile, sre.profile);
    }

    #[test]
    fn a_seeded_role_is_what_its_built_in_profile_is() {
        let file = parse(SEED).unwrap();
        for (old, name) in OLD_IDS.into_iter().filter(|(_, name)| *name != "sre") {
            let file_name = format!("{}.toml", old.replace('@', "-"));
            let built_in = profiles::built_in_text(&file_name).unwrap_or_else(|| panic!("{file_name}"));
            let mut was = profiles::parse(built_in, profiles::Origin::Builtin).unwrap();
            if matches!(name, "validator-claude" | "backlog") {
                was.tools.deny.splice(..0, profiles::NO_DELIVERY_DENIES.map(String::from));
            }
            let now = expand(name, &file.roles[name]).unwrap();
            // Everything but the id, version, label and definition is the same
            let strip = |p: &AgentProfile| AgentProfile { id: String::new(), version: 1, label: String::new(), definition: String::new(), ..p.clone() };
            assert_eq!(strip(&now), strip(&was), "{name}");
        }
    }

    /// Review of 66d756c, P2 6: a role on an endpoint its agent cannot use,
    /// or with a model the endpoint does not serve, shows its fault on the
    /// Roles screen, as its launch would refuse it
    #[test]
    fn a_role_on_an_endpoint_it_cannot_use_shows_its_fault() {
        use crate::inference::{tests::endpoint, Api, Settings};
        let mut file = parse(SEED).unwrap();
        let name = file.roles.iter().find(|(n, r)| r.agent == "claude" && n.as_str() != SUPERVISOR).map(|(n, _)| n.clone()).unwrap();
        let settings = Settings { endpoints: vec![endpoint("chat", Api::OpenaiChat), endpoint("msgs", Api::AnthropicMessages)], ..Default::default() };
        let fault = |file: &RolesFile, s: Option<&Settings>| view(file, s)["roles"].as_array().unwrap().iter().find(|r| r["name"] == name.as_str()).unwrap()["fault"].as_str().map(str::to_owned);
        let role = file.roles.get_mut(&name).unwrap();
        (role.endpoint, role.model, role.fallback_model) = (Some("chat".into()), None, None);
        assert!(fault(&file, Some(&settings)).unwrap().contains("speaks anthropic-messages"));
        // Unread settings: the launch reports it, the screen does not guess
        assert_eq!(fault(&file, None), None);
        file.roles.get_mut(&name).unwrap().endpoint = Some("msgs".into());
        assert_eq!(fault(&file, Some(&settings)), None);
        file.roles.get_mut(&name).unwrap().model = Some("not-served".into());
        assert!(fault(&file, Some(&settings)).unwrap().contains("not one of the models"));
    }

    #[test]
    fn the_supervisor_cannot_be_removed_or_given_other_rules() {
        let file = parse(SEED).unwrap();
        let mut without = file.clone();
        without.roles.shift_remove(SUPERVISOR);
        let text = render(&without).unwrap();
        assert!(parse(&text).unwrap_err().contains("cannot be removed"));
        let mut other = file.roles[SUPERVISOR].clone();
        other.rules = Some("lead".into());
        assert!(expand(SUPERVISOR, &other).unwrap_err().starts_with("rules:"));
        let lead = file.roles["lead"].clone();
        let mut second = lead.clone();
        second.rules = Some("supervisor".into());
        assert!(expand("boss", &second).unwrap_err().contains("one Supervisor"));
    }

    /// Review r12: the Supervisor never starts with a plan (MCR-318). Its plan_first is not
    /// used and fails nothing, so a role that denies the plan tool still stands; plan mode is refused
    #[test]
    fn the_supervisor_ignores_plan_first_and_is_never_in_plan_mode() {
        let file = parse(SEED).unwrap();
        let mut r = file.roles[SUPERVISOR].clone();
        r.permissions.plan_first = true;
        r.permissions.deny.push(crate::harness::PLAN_TOOL.into());
        r.limits = Limits { max_executors: Some(0), ..Default::default() };
        let p = expand(SUPERVISOR, &r).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((p.permissions.start, p.limits.max_executors), (None, Some(0)));
        let mut r = file.roles[SUPERVISOR].clone();
        r.permissions.mode = Some("plan".into());
        assert!(expand(SUPERVISOR, &r).unwrap_err().starts_with("permissions.mode: never plan"));
        // Another role keeps both
        let mut r = file.roles["lead"].clone();
        r.permissions.mode = Some("plan".into());
        r.permissions.plan_first = true;
        assert_eq!(expand("lead", &r).unwrap().permissions.start.as_deref(), Some("plan"));
    }

    #[test]
    fn faults_are_named_by_the_file_fields() {
        let file = parse(SEED).unwrap();
        let mut r = file.roles["implementer"].clone();
        r.effort = Some("ultra".into());
        assert!(expand("implementer", &r).unwrap_err().starts_with("effort:"));
        let mut r = file.roles["lead"].clone();
        r.permissions.deny_sets.clear();
        assert!(expand("lead", &r).unwrap_err().starts_with("permissions.deny:"));
        let mut r = file.roles["validator-claude"].clone();
        r.permissions.mode = Some("bypassPermissions".into());
        assert!(expand("validator-claude", &r).unwrap_err().starts_with("permissions.mode:"));
        let mut r = file.roles["backlog"].clone();
        r.agent = "nope".into();
        assert!(expand("backlog", &r).unwrap_err().starts_with("agent:"));
        assert!(expand("Bad Name", &file.roles["backlog"]).unwrap_err().starts_with("name:"));
        let mut r = file.roles["implementer"].clone();
        r.permissions.push = Push::Delivery;
        assert!(expand("implementer", &r).unwrap_err().contains("lead role only"));
    }

    #[test]
    fn unknown_fields_and_a_broken_file_are_refused_with_their_line() {
        let e = parse("roles:\n  supervisor:\n    agent: claude\n    colour: red\n").unwrap_err();
        assert!(e.starts_with("line 4:") && e.contains("colour"), "{e}");
        let e = parse("roles:\n  supervisor: [\n").unwrap_err();
        assert!(e.starts_with("line "), "{e}");
        assert!(parse("roles: {}\nextra: 1\n").is_err());
        assert!(parse("---\nroles: {}\n---\nroles: {}\n").is_err());
    }

    #[test]
    fn deny_sets_expand_into_the_rules_the_harness_holds() {
        let file = parse(SEED).unwrap();
        let lead = expand("lead", &file.roles["lead"]).unwrap();
        assert_eq!(lead.tools.deny, profiles::FORCE_PUSH_DENIES.map(String::from).to_vec());
        let mut r = file.roles["implementer"].clone();
        r.permissions.deny = vec!["Bash(git push:*)".into(), "Bash(rm:*)".into()];
        let p = expand("implementer", &r).unwrap();
        assert_eq!(p.tools.deny, ["Bash(git push:*)", "Bash(gh pr merge:*)", "Bash(rm:*)"]);
    }

    #[test]
    fn a_role_without_rules_is_custom_and_its_definition_is_kept() {
        let r = RoleDef { agent: "claude".into(), permissions: RolePermissions { mode: Some("manual".into()), ..Default::default() }, definition: "Write release notes.\n\n".into(), ..Default::default() };
        let p = expand("notes", &r).unwrap();
        assert_eq!((p.id.as_str(), p.role, p.definition.as_str()), ("custom@notes", Role::Custom, "Write release notes."));
        // The session reads it after the harness's guide, which wins
        let guide = profiles::guide_for(&p);
        assert!(guide.starts_with(profiles::ROLE_COMMON) && guide.trim_end().ends_with("Write release notes."), "{guide}");
        assert!(guide.contains("the rules above hold"));
        assert_eq!(profiles::guide_for(&expand("notes", &RoleDef { definition: String::new(), ..r.clone() }).unwrap()), profiles::role_guide("custom"));
        let bad = RoleDef { definition: "a\u{202e}b".into(), ..r };
        assert!(expand("notes", &bad).unwrap_err().starts_with("definition:"));
    }

    #[test]
    fn inventory_is_opt_in_and_checked_against_role_requirements() {
        let base = "agent: claude\npermissions: {mode: manual}\n";
        let role = |extra: &str| serde_yaml::from_str::<RoleDef>(&format!("{base}{extra}")).unwrap();
        assert!(!serde_yaml::to_string(&role("")).unwrap().contains("inventory"));
        let mut r = role("inventory: {harness_mcp_only: true, skills_off: [a], plugins_off: [demo@store]}");
        assert_eq!(expand("notes", &r).unwrap().context.inventory, r.inventory);
        r.mcp = vec!["mcr".into(), "mcr-memory".into()];
        assert!(expand("notes", &r).is_ok());
        r.mcp.push("atlassian".into());
        assert!(expand("notes", &r).unwrap_err().contains("harness_mcp_only"));
        for extra in [
            "skills: [a]\ninventory: {disable_skills: true}",
            "skills: [demo:report]\ninventory: {plugins_off: [demo@store]}",
            "inventory: {skills_off: ['../bad']}",
            "inventory: {plugins_off: ['a@b@c']}",
        ] {
            assert!(expand("notes", &role(extra)).unwrap_err().contains("inventory"), "{extra}");
        }
    }

    #[test]
    fn written_skills_are_checked() {
        let base = "roles:\n  supervisor:\n    agent: claude\n    permissions:\n      mode: acceptEdits\n";
        assert!(parse(&format!("{base}skills:\n  review:\n    description: When reviewing\n    text: Read the diff.\n")).is_ok());
        assert!(parse(&format!("{base}skills:\n  review:\n    description: x\n    text: ''\n")).unwrap_err().starts_with("skills.review.text"));
        assert!(parse(&format!("{base}skills:\n  Review:\n    text: x\n")).unwrap_err().starts_with("skills.Review.name"));
    }

    #[test]
    fn the_file_is_read_from_the_config_folder_never_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let r = read(dir.path());
        assert!(r.text.is_none() && r.roles.is_ok());
        save(dir.path(), SEED).unwrap();
        assert_eq!(read(dir.path()).text.as_deref(), Some(SEED));
        assert!(save(dir.path(), "roles: {}\n").is_err(), "a file without the Supervisor is not saved");
        assert_eq!(read(dir.path()).text.as_deref(), Some(SEED));
        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            std::fs::write(other.path().join("x.yaml"), SEED).unwrap();
            std::fs::remove_file(dir.path().join(FILE)).unwrap();
            std::os::unix::fs::symlink(other.path().join("x.yaml"), dir.path().join(FILE)).unwrap();
            assert!(read(dir.path()).roles.unwrap_err().contains("link"));
            assert!(save(dir.path(), SEED).is_err());
        }
    }

    #[test]
    fn a_file_written_outside_the_screen_is_noticed_and_nothing_more() {
        let dir = tempfile::tempdir().unwrap();
        let vault = crate::vault::Held::default();
        // No file and nothing kept: the seed is offered, nothing changed
        assert_eq!(changed(dir.path(), &vault), serde_json::json!({"changed": false}));
        save(dir.path(), SEED).unwrap();
        assert_eq!(changed(dir.path(), &vault), serde_json::json!({"changed": true}), "saved but not yet marked");
        mark_known(dir.path(), &vault).unwrap();
        assert_eq!(changed(dir.path(), &vault), serde_json::json!({"changed": false}));
        // Another program writes the file: noticed, and the file still loads
        std::fs::write(dir.path().join(FILE), format!("{SEED}\n# added\n")).unwrap();
        assert_eq!(changed(dir.path(), &vault), serde_json::json!({"changed": true}));
        assert!(read(dir.path()).roles.is_ok());
        mark_known(dir.path(), &vault).unwrap();
        assert_eq!(changed(dir.path(), &vault), serde_json::json!({"changed": false}));
        // A store that does not answer is said so, never taken for "unchanged"
        vault.refuse(Some(crate::vault::KEYCHAIN_REFUSED));
        assert_eq!(changed(dir.path(), &vault), serde_json::json!({"unknown": crate::vault::KEYCHAIN_REFUSED.0}));
        assert!(mark_known(dir.path(), &vault).is_err());
    }

    #[test]
    fn the_screen_sees_each_role_with_its_id_or_its_fault() {
        let mut file = parse(SEED).unwrap();
        file.roles["backlog"].permissions.mode = Some("auto".into());
        let v = view(&file, None);
        let role = |n: &str| v["roles"].as_array().unwrap().iter().find(|r| r["name"] == n).unwrap().clone();
        assert_eq!((role("lead")["id"].as_str(), role("lead")["deliversWithoutAsking"].as_bool()), (Some("lead@lead"), Some(true)));
        assert_eq!(role("lead-codex")["deliversWithoutAsking"], false);
        assert!(role("backlog")["fault"].as_str().unwrap().starts_with("permissions.mode"));
        assert_eq!(v["file"]["roles"]["lead"]["permissions"]["deny_sets"], serde_json::json!(["force-push"]));
        let all = agents();
        let agent = |id: &str| all.iter().find(|a| a["id"] == id).unwrap().clone();
        assert_eq!(agent("claude")["supervises"].as_bool(), Some(true));
        assert_eq!((agent("codex")["supervises"].as_bool(), agent("codex")["takesTasks"].as_bool()), (Some(true), Some(true)));
        assert!(all.iter().all(|a| a.get("enabled").is_none()), "every agent is on");
        assert!(all.iter().all(|a| a["id"] != "shell" && a["id"] != "pi"), "a terminal runs no role");
        assert_eq!((agent("antigravity")["takesTasks"].as_bool(), agent("antigravity")["supervises"].as_bool()), (Some(true), Some(false)), "antigravity");
        // An agent without a turn signal may run a custom role, so the form offers it (review r3)
        assert_eq!((agent("opencode")["takesTasks"].as_bool(), agent("opencode")["supervises"].as_bool()), (Some(false), Some(false)), "opencode");
    }

    #[test]
    fn render_and_parse_give_back_the_same_roles() {
        let file = parse(SEED).unwrap();
        assert_eq!(parse(&render(&file).unwrap()).unwrap(), file);
    }
}
