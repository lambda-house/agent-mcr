use super::super::envelope::{
    Conversation, Envelope, Guard, History, Install, Intake, Kind, Mcp, Note, Prompt, Rung, Screen, Signals, State, Store, Surface, Tools, UnderRoot,
};
use super::super::{
    asked, is_uuid, modified_ms, transcript_summary, Adapter, Expresses, Interrupt, Launch, Records, Resumable, Subagent,
};
#[cfg(any(unix, test))]
use super::super::{guarded_dir, sh};
#[cfg(any(unix, test))]
use super::cli_prompt;
use crate::features::Channel;
use serde_json::json;
use std::path::Path;

pub struct Antigravity;

/// Settings file written under Agent MCR's config directory (used by Windows
/// directly on `--settings`, and whose parent gives Unix the config folder).
pub const SETTINGS_FILE: &str = "antigravity-settings.json";

/// Characters Antigravity's `write_file(...)` glob syntax could read as more
/// than a directory path.
#[cfg(any(unix, test))]
pub const AGY_RULE_REFUSED: &[char] = &['"', '\'', '\\', '*', '?', '[', ']', '{', '}', '(', ')'];

/// Antigravity (`agy`, MCR-319): hooks from first prompt via the `agent-mcr`
/// plugin (`State::HooksFromStart`), prompts read from the screen, MCP server
/// via the plugin and pre-approved through `--settings`, deny rules and config
/// guard via `--settings`, `--model` and `--effort` from profiles, and
/// JSONL transcripts under `~/.gemini/antigravity-cli/brain`.
pub static ENVELOPE: Envelope = Envelope {
    inventory: false,
    id: "antigravity",
    label: "Antigravity",
    command: "agy --mode accept-edits",
    kind: Kind::Agent,
    screen: Screen::Own,
    install: Install { docs: Some(crate::agent_install::AGY_DOCS), version: true },
    channel: Channel::Beta,
    signals: Signals {
        state: State::HooksFromStart,
        prompt: Prompt::Screen,
        conversation: Conversation::Reported,
        empty_box: false,
        faint_placeholder: false,
        child_dialogs_outlive_turn: false,
        nested: Some("ANTIGRAVITY_AGENT"),
        title_prefix: None,
    },
    intake: Intake { mcp: Mcp::Plugin, note: Note::Prompt },
    surface: Surface {
        expresses: Expresses {
            model: true,
            fallback_model: false,
            efforts: &["low", "medium", "high", "xhigh", "max"],
            plan_first: false,
        },
        rungs: &[("plan", Rung::ReadOnly), ("accept-edits", Rung::Edit), ("auto", Rung::Auto)],
        bare: Some(Rung::Edit),
        tools: Tools { deny: true, only: false },
        mcp_preapprove: true,
        guard: Guard::DenyRules,
        sandbox: false,
        private_tmp: false,
        // A role from before MCR-407 has no mode: it runs on accept-edits
        mode_optional: true,
        promotes_under_root: &[],
        under_root: UnderRoot::Nothing,
        supervision: false,
    },
    inference: &[],
    history: History {
        store: Store::Jsonl { root: ".gemini/antigravity-cli/brain", depth: 3, records: Records::Antigravity },
        resume: true,
        fork: false,
    },
    stop: Envelope::stop_with(Interrupt::Key("\x1b")),
};

impl Adapter for Antigravity {
    fn envelope(&self) -> &'static Envelope {
        &ENVELOPE
    }

    fn files(&self, _exe: &str, _supervisor: bool, _memory: bool) -> Vec<(String, String)> {
        let settings = json!({
            "permissions": {
                "allow": ["mcp(agent-mcr_mcr/*)"]
            }
        });
        vec![(SETTINGS_FILE.into(), serde_json::to_string_pretty(&settings).unwrap_or_default())]
    }

    fn file_names(&self, _supervisor: bool, _memory: bool) -> (&'static str, &'static str) {
        (SETTINGS_FILE, "")
    }

    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &Launch, _task: Option<&str>) -> Result<Vec<String>, String> {
        let mode = mode(l)?;
        let profile = l.line_profile();
        if let Some(p) = profile.as_ref() {
            if !p.tools.deny.is_empty() {
                for r in &p.tools.deny {
                    let _ = translate_deny_rule(r)?;
                }
                return Err("Antigravity per-profile deny rules are not supported on Windows".into());
            }
        }
        let mut args = vec!["agy".into(), "--mode".into(), mode.into()];
        args.extend(model_and_effort_flags(l));
        if !l.settings.is_empty() {
            args.extend(["--settings".into(), l.settings.to_owned()]);
        }
        if let Some(id) = l.resume {
            args.extend(["--conversation".into(), id.to_owned()]);
        }
        Ok(args)
    }

    #[cfg(any(unix, test))]
    fn command_line(&self, base: &str, l: &Launch) -> Result<String, String> {
        let mode = mode(l)?;
        let mut cmd = format!("exec {} --mode {mode}", base.split(' ').next().unwrap_or(base));
        for w in model_and_effort_flags(l) {
            cmd += &format!(" {w}");
        }
        let mut deny = Vec::new();
        if let Some(dir) = guard_dir(l)? {
            deny.push(format!("write_file({dir}/**)"));
        }
        if let Some(p) = l.line_profile() {
            for r in &p.tools.deny {
                let translated = translate_deny_rule(r)?;
                if !deny.contains(&translated) {
                    deny.push(translated);
                }
            }
        }
        let settings = if deny.is_empty() {
            json!({ "permissions": { "allow": ["mcp(agent-mcr_mcr/*)"] } })
        } else {
            json!({ "permissions": { "allow": ["mcp(agent-mcr_mcr/*)"], "deny": deny } })
        };
        cmd += &format!(" --settings {}", sh(&settings.to_string()));
        if let Some(id) = l.resume {
            cmd += &format!(" --conversation {id}");
        }
        if let Some(t) = cli_prompt(l) {
            cmd += &format!(" --prompt-interactive {}", sh(&t));
        }
        Ok(cmd)
    }

    fn deny_rule_fault(&self, rule: &str) -> Option<String> {
        translate_deny_rule(rule).err()
    }

    /// `--mode`, `--model`, `--effort`, and validated `tools.deny` rules.
    /// Antigravity has no fallback model and no `--tools` only-list.
    fn profile_words(&self, p: &crate::profiles::AgentProfile) -> Result<Vec<String>, String> {
        let i = &p.inference;
        if i.fallback_model.is_some() || p.tools.only.is_some() {
            return Err("antigravity takes no fallback model or only list from a profile".into());
        }
        let surface = ENVELOPE.surface;
        let word = surface
            .rung_of_mode(p.permissions.mode.as_deref())
            .filter(|r| *r < Rung::Auto)
            .and_then(|r| surface.word(r))
            .ok_or("antigravity takes plan or accept-edits")?;
        let mut words = vec!["--mode".into(), word.into()];
        if i.endpoint.is_none() {
            if let Some(m) = &i.model {
                words.extend(["--model".into(), m.clone()]);
            }
        }
        if let Some(e) = &i.effort {
            words.extend(["--effort".into(), e.clone()]);
        }
        for r in &p.tools.deny {
            let _ = translate_deny_rule(r)?;
        }
        Ok(words)
    }

    /// Its status line says "? for shortcuts" only at the input box, or an
    /// Esc/rejected interruption screen that ends a turn with no Stop hook.
    fn at_prompt(&self, screen: &str) -> bool {
        !has_busy_or_dialog(screen)
            && (screen.contains("? for shortcuts")
                || (screen.contains("Interrupted") && screen.contains("What should Antigravity CLI do instead?")))
    }

    fn input_box(&self, screen: &str) -> bool {
        self.at_prompt(screen) && box_line_text(screen).is_some()
    }

    fn input_box_with_text(&self, screen: &str) -> bool {
        !has_busy_or_dialog(screen) && box_line_text(screen).is_some_and(|t| !is_placeholder_or_empty(t))
    }

    fn fresh_conversation(&self, screen: &str, folder: &str) -> bool {
        if !self.at_prompt(screen) || !screen.contains("Antigravity CLI") {
            return false;
        }
        let has_folder = screen.lines().any(|l| l.trim_end().ends_with(folder));
        let prompt_lines = screen.lines().filter(|l| l.trim_start().starts_with('>')).count();
        has_folder && prompt_lines == 1
    }

    fn question(&self, screen: &str) -> Option<String> {
        asked(screen, |l| {
            l.starts_with("Requesting permission for:")
                || l == "Run this command?"
                || l.starts_with("Do you trust the contents of this project?")
        })
        .or_else(|| {
            (screen.contains("Do you trust the contents of this project?") && screen.contains("Yes, I trust this folder"))
                .then(|| "Do you trust the contents of this project?".to_string())
        })
    }

    fn resumable(&self, path: &Path) -> Option<Resumable> {
        if !crate::transcripts::antigravity_transcript_file(path) {
            return None;
        }
        // Path is <home>/.gemini/antigravity-cli/brain/<uuid>/.system_generated/logs/transcript_full.jsonl
        let logs = path.parent()?;
        let gen_dir = logs.parent()?;
        let conv_dir = gen_dir.parent()?;
        let id = conv_dir.file_name()?.to_str()?.to_string();
        if !is_uuid(&id) {
            return None;
        }
        let home = conv_dir.parent()?.parent()?.parent()?.parent()?;
        let summary = crate::sessions::antigravity::lookup_summary(home, &id);
        if summary.as_ref().is_some_and(|s| !s.parent_id.is_empty()) {
            return None;
        }
        let cwd = summary.as_ref().map(|s| s.cwd.clone()).filter(|c| !c.is_empty())?;
        let ts = transcript_summary(path, Records::Antigravity);
        let title = summary
            .as_ref()
            .map(|s| s.title.clone())
            .filter(|t| !t.is_empty())
            .or(ts.title);
        Some(Resumable {
            agent: self.id(),
            id,
            cwd,
            modified: modified_ms(path),
            title,
            role: ts.role,
            tags: ts.tags,
        })
    }

    fn subagents(&self, home: &Path, _transcript: Option<&str>, conversation: Option<&str>, since: u64) -> Vec<Subagent> {
        let Some(conversation) = conversation.filter(|id| is_uuid(id)) else {
            return Vec::new();
        };
        let clean = |s: &str| s.chars().filter(|c| !c.is_control()).take(120).collect::<String>();
        crate::sessions::antigravity::list_subagent_summaries(home, conversation, since)
            .into_iter()
            .map(|s| Subagent {
                id: clean(&s.id),
                description: clean(&s.title),
                agent_type: "subagent".into(),
                model: String::new(),
                started: s.updated_ms,
                last_activity: s.updated_ms,
                finished: s.finished(),
            })
            .collect()
    }
}

fn has_busy_or_dialog(screen: &str) -> bool {
    screen.contains("esc to cancel")
        || screen.contains("enter Confirm")
        || screen.contains("Requesting permission for:")
        || screen.contains("Do you trust the contents of this project?")
}

fn model_and_effort_flags(l: &Launch) -> Vec<String> {
    let mut flags = Vec::new();
    if let Some(p) = l.line_profile() {
        if l.inference.is_none() {
            if let Some(m) = p.inference.model.as_deref() {
                flags.extend(["--model".into(), m.into()]);
            }
        }
        if let Some(e) = p.inference.effort.as_deref() {
            flags.extend(["--effort".into(), e.into()]);
        }
    }
    flags
}

fn box_line_text(screen: &str) -> Option<&str> {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let rule = |l: &str| l.chars().count() >= 20 && l.chars().all(|c| c == '\u{2500}');
    let low = lines.iter().rposition(|l| rule(l))?;
    if lines.len() - (low + 1) > 2 {
        return None;
    }
    let at = lines[..low].iter().rposition(|l| l.starts_with('>'))?;
    if at == 0 || !rule(lines[at - 1]) || low - at > 8 {
        return None;
    }
    Some(lines[at][1..].trim())
}

fn is_placeholder_or_empty(text: &str) -> bool {
    text.is_empty()
        || text.ends_with("(shift+tab to cycle)")
        || text.starts_with("Type your message")
}

#[cfg(any(unix, test))]
fn guard_dir(l: &Launch) -> Result<Option<String>, String> {
    if l.settings.is_empty() {
        return Ok(None);
    }
    let dir = Path::new(l.settings)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("An Antigravity launch names its settings in Agent MCR's config folder")?;
    guarded_dir(dir, AGY_RULE_REFUSED, "Antigravity", false)
}

/// Translates a shared profile deny rule (`Bash(...)`, `Edit(...)`, `Write(...)`,
/// `Read(...)`) or a native Antigravity permission rule (`command(...)`,
/// `write_file(...)`, `read_file(...)`, `mcp(...)`) into Antigravity syntax.
pub fn translate_deny_rule(rule: &str) -> Result<String, String> {
    let rule = rule.trim();
    if rule.is_empty() || rule.starts_with('-') || rule.chars().any(char::is_control) {
        return Err(format!("Invalid deny rule for Antigravity: {rule:?}"));
    }
    if let Some(inner) = rule.strip_prefix("Bash(").and_then(|s| s.strip_suffix(')')) {
        let cmd = inner
            .strip_suffix(":*")
            .or_else(|| inner.strip_suffix(" *"))
            .unwrap_or(inner)
            .trim();
        if cmd.is_empty() {
            return Err(format!("Empty Bash deny rule for Antigravity: {rule:?}"));
        }
        return Ok(format!("command({cmd})"));
    }
    for (src, dst) in [("Edit(", "write_file"), ("Write(", "write_file"), ("Read(", "read_file")] {
        if let Some(inner) = rule.strip_prefix(src).and_then(|s| s.strip_suffix(')')) {
            let path = inner.strip_prefix("//").map(|r| format!("/{r}")).unwrap_or_else(|| inner.to_string());
            if path.trim().is_empty() {
                return Err(format!("Empty file deny rule for Antigravity: {rule:?}"));
            }
            return Ok(format!("{dst}({path})"));
        }
    }
    if ["command(", "write_file(", "read_file(", "mcp(", "read_url(", "execute_url(", "download_url(", "unsandboxed("]
        .iter()
        .any(|prefix| rule.starts_with(prefix))
        && rule.ends_with(')')
    {
        let open = rule.find('(').unwrap_or(0);
        let inner = &rule[open + 1..rule.len() - 1];
        if inner.trim().is_empty() {
            return Err(format!("Empty Antigravity deny rule: {rule:?}"));
        }
        return Ok(rule.to_string());
    }
    Err(format!("Antigravity does not support deny rule {rule:?}"))
}

/// The `--mode` word of the launch: its profile's, or the bare profile's
/// (MCR-407), as the envelope's own word. Only from its rungs, never text
/// of the profile's; the Auto rung never reaches a line (`profiles::check`)
fn mode(l: &Launch) -> Result<&'static str, String> {
    l.rung_word()
        .filter(|w| ENVELOPE.surface.rung(w).is_some_and(|r| r < Rung::Auto))
        .ok_or_else(|| "Antigravity starts in plan or accept-edits".to_string())
}
