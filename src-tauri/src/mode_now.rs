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
/// `sandbox_policy.type` and `approval_policy` in Codex's `turn_context`
const SANDBOXES: &[&str] = &["read-only", "workspace-write", "danger-full-access", "external-sandbox"];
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

    /// Of a Codex `turn_context`; `None` when it names neither policy.
    pub fn of_turn_context(p: &Value) -> Option<Self> {
        let (sandbox, approvals) = (&p["sandbox_policy"], &p["approval_policy"]);
        if sandbox.is_null() && approvals.is_null() {
            return None;
        }
        // The granular policy is an object with its settings under its name
        let approvals = approvals.as_str().or_else(|| approvals.get("granular").map(|_| "granular"));
        Some(Self::Policy { sandbox: known(SANDBOXES, sandbox["type"].as_str().unwrap_or("")), approvals: known(APPROVALS, approvals.unwrap_or("")) })
    }

    /// The agent says nothing holds it back: Claude Code asks for nothing, or
    /// Codex has no sandbox. Approvals `never` in a sandbox is not that: the
    /// sandbox still refuses.
    pub fn unrestricted(self) -> bool {
        match self {
            Self::Permission(mode) => mode == "bypassPermissions",
            Self::Policy { sandbox, .. } => sandbox == "danger-full-access",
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
    /// unrestricted; empty otherwise. The harness's own words and a fixed
    /// name, so it goes before the agent's text. The result still counts.
    pub fn unrestricted_note(&self) -> String {
        if !self.mode.unrestricted() {
            return String::new();
        }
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
            assert_eq!((mode.text().as_str(), mode.unrestricted()), ("unknown", false), "{odd}");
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
        let free: Vec<&str> = PERMISSION_MODES.iter().copied().filter(|m| Mode::Permission(m).unrestricted()).collect();
        assert_eq!(free, ["bypassPermissions"]);
        for sandbox in SANDBOXES {
            for approvals in APPROVALS {
                let mode = codex(json!({"type": sandbox}), json!(approvals)).unwrap();
                assert_eq!(mode.unrestricted(), *sandbox == "danger-full-access", "{}", mode.text());
            }
        }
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
        assert_eq!(seen, json!({"mode": "unknown sandbox, approvals unknown", "unrestricted": false, "reportedBy": "agent", "reportedAt": 0, "stale": true}));
        for odd in [json!(null), json!(7), json!([]), json!({}), json!({"mode": {}})] {
            let kept: Kept = serde_json::from_value(json!({"now": odd, "seen": odd})).unwrap();
            assert!(kept.now.is_none() && kept.seen.is_none(), "{odd}");
        }
    }
}
