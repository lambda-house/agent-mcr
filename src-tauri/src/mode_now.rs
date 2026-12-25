//! The mode a session is in now, as its agent reports it (MCR-702, section 2
//! of `docs/PERMISSION_PROMPTS_DESIGN.md`).
//!
//! A report is the agent's word and not a check: another program of the same
//! user can send the same hook or write the same row. So nothing is decided
//! by it, every answer says `reportedBy: "agent"` and when, and no text of
//! the agent goes further than this file: a value is one of the fixed names
//! below or `unknown`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Value};

const UNKNOWN: &str = "unknown";

/// `permission_mode` in Claude Code's hooks. `manual` is a later name of `default`
const PERMISSION_MODES: &[&str] = &["default", "manual", "acceptEdits", "plan", "auto", "dontAsk", "bypassPermissions"];
/// What a Codex `turn_context` says of the sandbox, the least restricted last:
/// the names of `sandbox_policy.type`, and `MANAGED` for a `permission_profile`
/// that limits writes with no such name beside it
const SANDBOXES: &[&str] = &["read-only", "workspace-write", MANAGED, EXTERNAL, NO_SANDBOX];
const MANAGED: &str = "managed sandbox";
const EXTERNAL: &str = "external-sandbox";
const NO_SANDBOX: &str = "danger-full-access";
/// `approval_policy` in the same row
const APPROVALS: &[&str] = &["untrusted", "on-failure", "on-request", "granular", "never"];

const APPROVALS_WORD: &str = ", approvals ";
const UNKNOWN_SANDBOX: &str = "unknown sandbox";

fn known(names: &[&'static str], said: &str) -> &'static str {
    names.iter().find(|n| **n == said).copied().unwrap_or(UNKNOWN)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Claude Code: its permission mode
    Permission(&'static str),
    /// Codex: what its commands may reach, and when it asks
    Policy { sandbox: &'static str, approvals: &'static str },
}

impl Mode {
    /// Of a hook's `permission_mode`; `None` when the hook has none, which says nothing.
    pub fn of_hook(said: &Value) -> Option<Self> {
        (!said.is_null()).then(|| Self::Permission(known(PERMISSION_MODES, said.as_str().unwrap_or(""))))
    }

    /// Of a Codex `turn_context`; `None` when it names no policy. Codex 0.174
    /// to 0.179 write the sandbox twice, 0.180 only as `permission_profile`.
    pub fn of_turn_context(p: &Value) -> Option<Self> {
        let (profile, sandbox, approvals) = (&p["permission_profile"], &p["sandbox_policy"], &p["approval_policy"]);
        if profile.is_null() && sandbox.is_null() && approvals.is_null() {
            return None;
        }
        // The granular policy is an object with its settings under its name
        let approvals = approvals.as_str().or_else(|| approvals.get("granular").map(|_| "granular"));
        Some(Self::Policy { sandbox: sandbox_of(profile, sandbox), approvals: known(APPROVALS, approvals.unwrap_or("")) })
    }

    /// The agent says nothing holds it back: Claude Code asks for nothing, or
    /// Codex has no sandbox. Approvals `never` in a sandbox is not that: the
    /// sandbox still refuses. `None` when it said something this build doesn't
    /// know: that is no `false`.
    pub fn unrestricted(self) -> Option<bool> {
        match self {
            Self::Permission(mode) => (mode != UNKNOWN).then_some(mode == "bypassPermissions"),
            Self::Policy { sandbox, .. } => (sandbox != UNKNOWN).then_some(sandbox == NO_SANDBOX),
        }
    }

    /// How it reads in an answer, on the page and in the state file.
    pub fn text(self) -> String {
        match self {
            Self::Permission(mode) => mode.into(),
            Self::Policy { sandbox, approvals } => format!("{}{APPROVALS_WORD}{approvals}", if sandbox == UNKNOWN { UNKNOWN_SANDBOX } else { sandbox }),
        }
    }

    /// Back from `text`: a name this build does not know is `unknown` too.
    fn of_text(text: &str) -> Self {
        match text.split_once(APPROVALS_WORD) {
            Some((sandbox, approvals)) => Self::Policy { sandbox: known(SANDBOXES, sandbox), approvals: known(APPROVALS, approvals) },
            None => Self::Permission(known(PERMISSION_MODES, text)),
        }
    }
}

/// The sandbox a Codex row names. Of two names that differ the less
/// restricted counts, and a profile this build can't read is unknown, unless
/// the other name says that there is no sandbox.
fn sandbox_of(profile: &Value, policy: &Value) -> &'static str {
    let policy = known(&["read-only", "workspace-write", EXTERNAL, NO_SANDBOX], policy["type"].as_str().unwrap_or(""));
    let named = match profile["type"].as_str() {
        // No profile, or one of a form from before it had a type
        None => return policy,
        Some("disabled") => NO_SANDBOX,
        Some("external") => EXTERNAL,
        Some("managed") => match (writes_everywhere(&profile["file_system"]), profile["network"].as_str()) {
            (Some(false), _) if policy == UNKNOWN => MANAGED,
            (Some(false), _) => return policy,
            // As Codex names it: the network is the only thing its sandbox still holds back
            (Some(true), Some("enabled")) => NO_SANDBOX,
            (Some(true), Some("restricted")) => EXTERNAL,
            _ => UNKNOWN,
        },
        Some(_) => UNKNOWN,
    };
    let rank = |name: &str| SANDBOXES.iter().position(|n| *n == name);
    match rank(named) {
        None if policy != NO_SANDBOX => UNKNOWN,
        at if rank(policy) > at => policy,
        _ => named,
    }
}

/// Whether a managed profile's `file_system` lets commands write the whole
/// disk, by the rule of Codex itself (`has_full_disk_write_access`, read in its
/// source at 0.180.0): it is unrestricted, or the root is writable and no other
/// entry takes a part of it back. `None` when it has a form this build doesn't know.
fn writes_everywhere(files: &Value) -> Option<bool> {
    match files["type"].as_str()? {
        "unrestricted" => return Some(true),
        "restricted" => {}
        _ => return None,
    }
    let entries = files["entries"].as_array()?;
    if entries.iter().any(|e| !matches!(e["access"].as_str(), Some("read" | "write" | "deny" | "none"))) {
        return None;
    }
    // Codex resolves both before it compares: a path that names a special place is that place
    let place = |e: &Value| match (e["path"]["type"].as_str(), e["path"]["path"].as_str()) {
        (Some("path"), Some("/")) => json!({"type": "special", "value": {"kind": "root"}}),
        (Some("path"), Some("/tmp")) => json!({"type": "special", "value": {"kind": "slash_tmp"}}),
        _ => e["path"].clone(),
    };
    let entries: Vec<Value> = entries.iter().map(|e| json!({"access": e["access"], "path": place(e)})).collect();
    fn kind(e: &Value) -> &str {
        e["path"]["value"]["kind"].as_str().unwrap_or("")
    }
    let writable = |e: &&Value| e["access"] == "write";
    if !entries.iter().filter(writable).any(|e| kind(e) == "root") {
        return Some(false);
    }
    let mut narrowed = false;
    for e in entries.iter().filter(|e| !writable(e)) {
        narrowed |= match (e["path"]["type"].as_str()?, kind(e)) {
            ("special", "root") => e["access"] != "read",
            ("special", "minimal" | "unknown") => false,
            ("special", "inherited_metadata") | ("glob_pattern", _) => true,
            // Unless another entry lets the same place be written: that one goes before `read`, never before a denial
            ("special", "project_roots" | "current_working_directory" | "tmpdir" | "slash_tmp") | ("path", _) => e["access"] != "read" || !entries.iter().filter(writable).any(|w| w["path"] == e["path"]),
            _ => return None,
        };
    }
    Some(!narrowed)
}

impl Serialize for Mode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.text())
    }
}

/// The latest mode a session's agent reported (`Tracked::mode_now`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModeNow {
    pub mode: Mode,
    /// When the agent first reported it with no other mode since (ms)
    pub since: u64,
    /// When the agent last reported it (ms). In memory only: a turn that
    /// repeats the mode writes no state file. 0 after a restart of the service
    #[serde(skip)]
    pub heard: u64,
}

impl ModeNow {
    /// The agent reported `mode` at `at`.
    pub fn hear(now: &mut Option<Self>, mode: Mode, at: u64) {
        match now {
            Some(m) if m.mode == mode => m.heard = m.heard.max(at),
            _ => *now = Some(Self { mode, since: at, heard: at }),
        }
    }

    /// As answers show it. `old`: something says that the agent may be in
    /// another mode by now. Nothing heard since the service started is old
    /// too, and then its time is `since`, the only one that was kept.
    pub fn seen(&self, old: bool) -> ModeSeen {
        ModeSeen { mode: self.mode, at: if self.heard > 0 { self.heard } else { self.since }, stale: old || self.heard == 0 }
    }
}

/// A reported mode as an answer or a `done` report shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModeSeen {
    pub mode: Mode,
    pub at: u64,
    pub stale: bool,
}

impl ModeSeen {
    /// What a lead is told with a result when the agent said it was
    /// unrestricted, and when the mode it worked in isn't known: a stale one
    /// is only its last report, and with none at all `named` says that the
    /// harness reads this agent's mode and so misses it. Empty otherwise. The
    /// harness's own words and a fixed name, so it goes before the agent's
    /// text. The result still counts.
    pub fn note(seen: Option<&Self>, named: bool) -> String {
        let not_known = ". The mode it worked in is not known, so it may have been unrestricted";
        match seen.map(|s| (s, s.mode.unrestricted())) {
            Some((s, Some(true))) => s.unrestricted_note(),
            Some((s, Some(false))) if s.stale => format!("{not_known} (it last reported {})", s.mode.text()),
            Some((_, Some(false))) => String::new(),
            None if !named => String::new(),
            _ => not_known.into(),
        }
    }

    fn unrestricted_note(&self) -> String {
        let when = if self.stale { "when it last reported its mode" } else { "at that moment" };
        format!(". By its own report it was unrestricted {when} ({}): reported by the agent, not verified. The result counts as any other", self.mode.text())
    }
}

impl Serialize for ModeSeen {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        json!({"mode": self.mode, "unrestricted": self.mode.unrestricted(), "reportedBy": "agent", "reportedAt": self.at, "stale": self.stale}).serialize(s)
    }
}

/// From the state file. What this build can't read is no mode, never a lost session.
pub fn lenient_now<'de, D: Deserializer<'de>>(d: D) -> Result<Option<ModeNow>, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(v["mode"].as_str().map(|m| ModeNow { mode: Mode::of_text(m), since: v["since"].as_u64().unwrap_or(0), heard: 0 }))
}

/// The same for a report: `unrestricted` follows from the mode, never from the file.
pub fn lenient_seen<'de, D: Deserializer<'de>>(d: D) -> Result<Option<ModeSeen>, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(v["mode"].as_str().map(|m| ModeSeen { mode: Mode::of_text(m), at: v["reportedAt"].as_u64().unwrap_or(0), stale: v["stale"] != false }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codex(sandbox: Value, approvals: Value) -> Option<Mode> {
        Mode::of_turn_context(&json!({"model": "gpt-5", "sandbox_policy": sandbox, "approval_policy": approvals}))
    }

    #[test]
    fn a_mode_is_a_fixed_name_or_unknown() {
        for name in PERMISSION_MODES {
            assert_eq!(Mode::of_hook(&json!(name)).unwrap().text(), *name);
        }
        for odd in [json!("bypassPermissions; rm -rf ~"), json!("BYPASSPERMISSIONS"), json!(""), json!(7), json!({"mode": "plan"})] {
            let mode = Mode::of_hook(&odd).unwrap();
            assert_eq!((mode.text().as_str(), mode.unrestricted()), ("unknown", None), "{odd}");
        }
        assert_eq!(Mode::of_hook(&Value::Null), None, "a hook without the field says nothing");
        assert_eq!(codex(json!({"type": "workspace-write", "writable_roots": ["/secret"]}), json!("on-request")).unwrap().text(), "workspace-write, approvals on-request");
        assert_eq!(codex(json!({"type": "read-only"}), json!({"granular": {"rules": true}})).unwrap().text(), "read-only, approvals granular");
        assert_eq!(codex(json!({"type": "my own words"}), json!("others")).unwrap().text(), "unknown sandbox, approvals unknown");
        assert_eq!(codex(json!("danger-full-access"), Value::Null).unwrap().text(), "unknown sandbox, approvals unknown");
        assert_eq!(codex(Value::Null, Value::Null), None);
    }

    #[test]
    fn only_no_sandbox_or_no_questions_at_all_is_unrestricted() {
        let free: Vec<&str> = PERMISSION_MODES.iter().copied().filter(|m| Mode::Permission(m).unrestricted() == Some(true)).collect();
        assert_eq!(free, ["bypassPermissions"]);
        for sandbox in ["read-only", "workspace-write", "external-sandbox", "danger-full-access"] {
            for approvals in APPROVALS {
                let mode = codex(json!({"type": sandbox}), json!(approvals)).unwrap();
                assert_eq!(mode.unrestricted(), Some(sandbox == "danger-full-access"), "{}", mode.text());
            }
        }
        assert_eq!(codex(json!({"type": "a later name"}), json!("never")).unwrap().unrestricted(), None, "unknown is no false");
    }

    fn entry(access: &str, path: Value) -> Value {
        json!({"access": access, "path": path})
    }
    fn at(path: &str) -> Value {
        json!({"type": "path", "path": path})
    }
    fn special(kind: &str) -> Value {
        json!({"type": "special", "value": {"kind": kind}})
    }
    fn managed(entries: &[Value], network: &str) -> Value {
        json!({"type": "managed", "file_system": {"type": "restricted", "entries": entries}, "network": network})
    }
    /// The sandbox of a row with both fields, or with the new one alone (`Null`)
    fn sandbox(profile: &Value, policy: Value) -> (String, Option<bool>) {
        let mut row = json!({"model": "gpt-5", "approval_policy": "never", "permission_profile": profile});
        if !policy.is_null() {
            row["sandbox_policy"] = json!({"type": policy});
        }
        let mode = Mode::of_turn_context(&row).unwrap();
        (mode.text().strip_suffix(", approvals never").unwrap().to_owned(), mode.unrestricted())
    }

    /// Codex 0.174 to 0.179 write both fields, 0.180 the new one alone
    #[test]
    fn a_codex_sandbox_is_read_from_the_permission_profile() {
        let disabled = json!({"type": "disabled"});
        let external = json!({"type": "external", "network": "restricted"});
        let workspace = managed(&[entry("read", special("root")), entry("write", at("/secret"))], "restricted");
        for (profile, policy, want, limited) in [
            (&disabled, json!("danger-full-access"), "danger-full-access", false),
            (&disabled, Value::Null, "danger-full-access", false),
            (&external, json!("external-sandbox"), "external-sandbox", true),
            (&external, Value::Null, "external-sandbox", true),
            (&workspace, json!("workspace-write"), "workspace-write", true),
            (&workspace, json!("read-only"), "read-only", true),
            (&workspace, Value::Null, "managed sandbox", true),
            (&workspace, json!("a later /secret name"), "managed sandbox", true),
            // They disagree: the less restricted one counts
            (&disabled, json!("read-only"), "danger-full-access", false),
            (&workspace, json!("danger-full-access"), "danger-full-access", false),
            (&external, json!("workspace-write"), "external-sandbox", true),
            (&external, json!("danger-full-access"), "danger-full-access", false),
        ] {
            assert_eq!(sandbox(profile, policy.clone()), (want.to_owned(), Some(!limited)), "{profile} {policy}");
        }
        // The profile alone, without approvals, is a policy too
        assert_eq!(Mode::of_turn_context(&json!({"permission_profile": disabled})).unwrap().text(), "danger-full-access, approvals unknown");
    }

    #[test]
    fn a_managed_sandbox_that_writes_the_whole_disk_is_named_as_codex_names_it() {
        let root = || entry("write", special("root"));
        let open = |more: &[Value], network: &str| sandbox(&managed(&[&[root()][..], more].concat(), network), Value::Null).0;
        assert_eq!(sandbox(&json!({"type": "managed", "file_system": {"type": "unrestricted"}, "network": "enabled"}), Value::Null), ("danger-full-access".into(), Some(true)));
        assert_eq!(sandbox(&json!({"type": "managed", "file_system": {"type": "unrestricted"}, "network": "restricted"}), Value::Null), ("external-sandbox".into(), Some(false)));
        assert_eq!(open(&[], "enabled"), "danger-full-access");
        assert_eq!(open(&[], "restricted"), "external-sandbox");
        assert_eq!(sandbox(&managed(&[root()], "enabled"), json!("workspace-write")).0, "danger-full-access");
        // Entries that take nothing back
        for more in [vec![entry("read", special("minimal"))], vec![entry("read", special("root"))], vec![entry("read", at("/w")), entry("write", at("/w"))]] {
            assert_eq!(open(&more, "enabled"), "danger-full-access", "{more:?}");
        }
        // Entries that do
        for more in [entry("read", at("/w/.git")), entry("deny", at("/secret")), entry("none", special("root")), entry("read", special("tmpdir")), entry("deny", json!({"type": "glob_pattern", "pattern": "**/.env"})), entry("read", special("inherited_metadata"))] {
            assert_eq!(open(std::slice::from_ref(&more), "enabled"), "managed sandbox", "{more}");
        }
        // The path `/` and the root are one place, and so are `/tmp` and `:slash_tmp`: either names it, in either entry
        let whole = |entries: &[Value]| sandbox(&managed(entries, "enabled"), Value::Null).0;
        for root in [special("root"), at("/")] {
            assert_eq!(whole(&[entry("write", root.clone())]), "danger-full-access");
            for other in [special("root"), at("/")] {
                assert_eq!(whole(&[entry("write", root.clone()), entry("read", other.clone())]), "danger-full-access");
                assert_eq!(whole(&[entry("write", root.clone()), entry("deny", other)]), "managed sandbox");
            }
            for (tmp, same) in [(at("/tmp"), special("slash_tmp")), (special("slash_tmp"), at("/tmp"))] {
                assert_eq!(whole(&[entry("write", root.clone()), entry("write", tmp.clone()), entry("read", same.clone())]), "danger-full-access");
                assert_eq!(whole(&[entry("write", root.clone()), entry("write", tmp), entry("deny", same)]), "managed sandbox");
            }
        }
        assert_eq!(whole(&[entry("write", special("root")), entry("write", at("/tmp")), entry("read", special("tmpdir"))]), "managed sandbox", "another place");
        // A denial stands beside a `write` for the same place, in either order
        for access in ["deny", "none"] {
            for place in [at("/w"), special("tmpdir")] {
                let (no, yes) = (entry(access, place.clone()), entry("write", place));
                for more in [[no.clone(), yes.clone()], [yes, no]] {
                    assert_eq!(open(&more, "enabled"), "managed sandbox", "{more:?}");
                }
            }
        }
    }

    #[test]
    fn a_permission_profile_this_build_does_not_know_is_unknown() {
        let odd = [
            json!({"type": "/secret"}),
            json!({"type": "managed"}),
            json!({"type": "managed", "file_system": {"type": "later"}, "network": "enabled"}),
            json!({"type": "managed", "file_system": {"type": "restricted", "entries": "x"}, "network": "enabled"}),
            json!({"type": "managed", "file_system": {"type": "unrestricted"}, "network": "/secret"}),
            managed(&[entry("own", special("root"))], "enabled"),
            managed(&[entry("write", special("root")), entry("read", special("a later kind"))], "enabled"),
        ];
        for profile in &odd {
            assert_eq!(sandbox(profile, Value::Null), ("unknown sandbox".into(), None), "{profile}");
            assert_eq!(sandbox(profile, json!("workspace-write")), ("unknown sandbox".into(), None), "{profile}");
            assert_eq!(sandbox(profile, json!("danger-full-access")).1, Some(true), "{profile}");
        }
        // One without a type says nothing: the older field does
        for profile in [Value::Null, json!("disabled"), json!({"network": {"enabled": true}})] {
            assert_eq!(sandbox(&profile, json!("workspace-write")).0, "workspace-write", "{profile}");
            assert_eq!(sandbox(&profile, Value::Null), ("unknown sandbox".into(), None), "{profile}");
        }
    }

    #[test]
    fn a_lead_is_told_of_a_mode_that_is_unrestricted_or_not_known() {
        let seen = |mode| ModeSeen { mode, at: 5, stale: false };
        let lost = Mode::Policy { sandbox: UNKNOWN, approvals: "never" };
        assert!(ModeSeen::note(Some(&seen(Mode::Permission("bypassPermissions"))), true).contains("unrestricted at that moment (bypassPermissions)"));
        for note in [ModeSeen::note(None, true), ModeSeen::note(Some(&seen(lost)), true), ModeSeen::note(Some(&seen(Mode::Permission(UNKNOWN))), false)] {
            assert_eq!(note, ". The mode it worked in is not known, so it may have been unrestricted");
        }
        for note in [ModeSeen::note(None, false), ModeSeen::note(Some(&seen(Mode::Permission("plan"))), true)] {
            assert_eq!(note, "");
        }
        // An old report says nothing of the mode the result was made in
        let old = |mode| ModeSeen::note(Some(&ModeSeen { stale: true, ..seen(mode) }), true);
        assert_eq!(old(Mode::Permission("auto")), ". The mode it worked in is not known, so it may have been unrestricted (it last reported auto)");
        assert_eq!(old(lost), ". The mode it worked in is not known, so it may have been unrestricted");
        assert!(old(Mode::Permission("bypassPermissions")).contains("unrestricted when it last reported its mode (bypassPermissions)"));
    }

    #[test]
    fn a_repeated_mode_keeps_its_first_time_and_a_change_starts_again() {
        let mut now = None;
        ModeNow::hear(&mut now, Mode::Permission("auto"), 10);
        ModeNow::hear(&mut now, Mode::Permission("auto"), 20);
        let m = now.clone().unwrap();
        assert_eq!((m.since, m.heard), (10, 20));
        assert_eq!(m.seen(false), ModeSeen { mode: m.mode, at: 20, stale: false });
        assert!(m.seen(true).stale);
        ModeNow::hear(&mut now, Mode::Permission("plan"), 30);
        assert_eq!(now.unwrap(), ModeNow { mode: Mode::Permission("plan"), since: 30, heard: 30 });
    }

    #[derive(Deserialize)]
    struct Kept {
        #[serde(default, deserialize_with = "lenient_now")]
        now: Option<ModeNow>,
        #[serde(default, deserialize_with = "lenient_seen")]
        seen: Option<ModeSeen>,
    }

    #[test]
    fn what_was_stored_comes_back_old_and_odd_values_lose_nothing_else() {
        let all = PERMISSION_MODES.iter().map(|m| Mode::Permission(m)).chain(SANDBOXES.iter().chain(&[UNKNOWN]).flat_map(|s| APPROVALS.iter().map(move |a| Mode::Policy { sandbox: s, approvals: a })));
        for mode in all {
            let now = ModeNow { mode, since: 5, heard: 9 };
            let seen = now.seen(false);
            let kept: Kept = serde_json::from_value(json!({"now": now, "seen": seen})).unwrap();
            assert_eq!(kept.now, Some(ModeNow { heard: 0, ..now.clone() }), "the last time heard is not stored");
            assert_eq!(kept.now.unwrap().seen(false), ModeSeen { mode, at: 5, stale: true }, "after a restart: the first time, and stale");
            assert_eq!(kept.seen, Some(seen));
        }
        let odd: Kept = serde_json::from_value(json!({"now": {"mode": "free text", "since": "x"}, "seen": {"mode": "x, approvals y", "unrestricted": true}})).unwrap();
        assert_eq!(odd.now.unwrap().mode.text(), "unknown");
        let seen = json!(odd.seen.unwrap());
        assert_eq!(seen, json!({"mode": "unknown sandbox, approvals unknown", "unrestricted": null, "reportedBy": "agent", "reportedAt": 0, "stale": true}));
        for odd in [json!(null), json!(7), json!([]), json!({}), json!({"mode": {}})] {
            let kept: Kept = serde_json::from_value(json!({"now": odd, "seen": odd})).unwrap();
            assert!(kept.now.is_none() && kept.seen.is_none(), "{odd}");
        }
    }
}
