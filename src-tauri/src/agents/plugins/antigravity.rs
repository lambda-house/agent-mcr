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

/// What a file target may not hold: the rule's own parentheses and quotes,
/// and glob characters. `agy` documents a target as a path with everything
/// below it and no glob form, so a glob there may deny nothing.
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
        hook_adds_context: false,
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
        supervision: super::super::envelope::Supervision::None,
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
            deny.push(format!("write_file({dir})"));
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
    match guarded_dir(dir, AGY_RULE_REFUSED, "Antigravity", false)? {
        Some(d) if d.is_empty() => Err("Agent MCR's config folder cannot be the root folder: no deny rule for Antigravity can name it".into()),
        d => Ok(d),
    }
}

/// A profile's deny rule as Antigravity takes it, or why it is refused
/// (MCR-460). A rule in Claude Code's syntax passes only where `agy`'s
/// documented matching denies the same thing; one in `agy`'s own syntax only
/// in a documented form. Everything else is refused, as a rule that can never
/// match would look like a guard (docs/architecture/antigravity.md, "Deny
/// rules").
pub fn translate_deny_rule(rule: &str) -> Result<String, String> {
    let refuse = |why: &str| Err(format!("tools.deny: Antigravity cannot take {rule:?}: {why}"));
    if rule.trim() != rule || rule.chars().any(char::is_control) {
        return refuse("it has space around it or a control character");
    }
    let Some((action, target)) = rule.strip_suffix(')').and_then(|r| r.split_once('(')) else {
        return refuse("a rule is written as action(target)");
    };
    // One of agy's own rules: the whole namespace, or a target without a fault
    let own = |fault: fn(&str) -> Option<&'static str>| match fault(target).filter(|_| target != "*") {
        Some(why) => refuse(why),
        None => Ok(rule.to_string()),
    };
    match action {
        "Bash" if target == "*" => Ok("command(*)".into()),
        "Bash" => match target.strip_suffix(":*").or_else(|| target.strip_suffix(" *")) {
            None => refuse("it denies one exact command, and agy's rule would deny every command that starts with it; end it with \":*\" for that"),
            Some(words) => match command_fault(words) {
                Some(why) => refuse(why),
                None => Ok(format!("command({words})")),
            },
        },
        "Edit" => {
            let Some(path) = target.strip_prefix('/').filter(|p| p.starts_with('/')) else {
                return refuse("only an absolute path (\"//folder/**\") means the same there; a path relative to the project or the home does not");
            };
            let path = path.strip_suffix("/**").unwrap_or(path);
            match path_fault(path) {
                Some(why) => refuse(why),
                None => Ok(format!("write_file({path})")),
            }
        }
        "Write" => refuse("Claude Code never matches a Write rule with a path; write it as Edit(//folder/**)"),
        "Read" => refuse("agy's read_file rule denies writes too; write read_file(/folder) if you want both"),
        "command" => own(command_fault),
        "write_file" | "read_file" => own(path_fault),
        "mcp" => own(mcp_fault),
        "read_url" | "execute_url" => own(host_fault),
        "unsandboxed" => refuse("agy ignores unsandboxed rules outside business accounts; use command(...)"),
        _ => refuse("no Antigravity rule is known to deny the same"),
    }
}

/// First words that `agy` or the shell looks through or reads as syntax, so a
/// rule that starts with one may never match
const NOT_A_COMMAND: &[&str] = &[
    "time", "timeout", "nohup", "nice", "env", "stdbuf", "xargs", "command", "builtin", "exec", "if", "then", "else", "elif", "fi", "for", "while",
    "until", "do", "done", "case", "esac", "in", "select", "function", "coproc",
];

/// Why `words` is not a literal word prefix for `command(...)`: `agy` matches
/// word by word and knows no wildcard inside a target
fn command_fault(words: &str) -> Option<&'static str> {
    if words.contains('*') {
        return Some("agy matches a command's words literally, so a \"*\" among them would deny nothing");
    }
    if words.starts_with("regex:") {
        return Some("what its regex: rules match is not verified");
    }
    let plain = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@+,=".contains(c));
    if !words.split(' ').all(plain) {
        return Some("a command is plain words with one space between them, without shell syntax");
    }
    let first = words.split(' ').next().unwrap_or_default();
    if first.contains(['=', ':']) || NOT_A_COMMAND.contains(&first) {
        return Some("its first word is not a command agy matches by name");
    }
    None
}

/// Why `path` is not one absolute path, which `agy` matches with everything
/// below it
fn path_fault(path: &str) -> Option<&'static str> {
    let Some(rest) = path.strip_prefix('/') else {
        return Some("only an absolute path is sure to name the same files");
    };
    if path.contains(AGY_RULE_REFUSED) {
        return Some("agy documents no wildcard, quote or bracket in a path, so the rule may deny nothing");
    }
    if path.trim() != path || rest.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Some("the path has to be written out, with no empty, \".\" or \"..\" part");
    }
    None
}

/// Why `target` is not `server/tool` or `server/*`
fn mcp_fault(target: &str) -> Option<&'static str> {
    let name = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let ok = target.split_once('/').is_some_and(|(server, tool)| name(server) && (tool == "*" || name(tool)));
    (!ok).then_some("an MCP rule is server/tool or server/*")
}

/// Why `target` is not a plain host name
fn host_fault(target: &str) -> Option<&'static str> {
    let ok = target.split('.').all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    (!ok).then_some("a URL rule names a host only, such as example.com")
}

/// The `--mode` word of the launch: its profile's, or the bare profile's
/// (MCR-407), as the envelope's own word. Only from its rungs, never text
/// of the profile's; the Auto rung never reaches a line (`profiles::check`)
fn mode(l: &Launch) -> Result<&'static str, String> {
    l.rung_word()
        .filter(|w| ENVELOPE.surface.rung(w).is_some_and(|r| r < Rung::Auto))
        .ok_or_else(|| "Antigravity starts in plan or accept-edits".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{command_line, with_host_os};
    use crate::profiles::{bare, check, lower_of, Origin, FORCE_PUSH_DENIES, NO_DELIVERY_DENIES};

    fn line_of(l: &Launch) -> Result<String, String> {
        with_host_os("macos", || command_line(l))
    }

    fn denied(l: &Launch) -> serde_json::Value {
        let line = line_of(l).unwrap();
        let json = line.split_once(" --settings '").unwrap().1.split_once('\'').unwrap().0;
        serde_json::from_str::<serde_json::Value>(json).unwrap()["permissions"]["deny"].take()
    }

    #[test]
    fn a_deny_rule_passes_only_where_agy_denies_the_same() {
        for (rule, agy) in [
            ("Bash(git push:*)", "command(git push)"),
            ("Bash(git push *)", "command(git push)"),
            ("Bash(gh pr merge:*)", "command(gh pr merge)"),
            ("Bash(npm run build --out=x:*)", "command(npm run build --out=x)"),
            ("Bash(*)", "command(*)"),
            // agy's path rule covers everything below it and knows no `**`
            ("Edit(//work/data/**)", "write_file(/work/data)"),
            ("Edit(//work/my notes.md)", "write_file(/work/my notes.md)"),
        ] {
            assert_eq!(translate_deny_rule(rule).as_deref(), Ok(agy), "{rule}");
        }
        for own in [
            "command(rm -rf)", "command(*)", "write_file(/a/b)", "write_file(*)", "read_file(/a/b)", "mcp(linter/*)", "mcp(sql/run)", "mcp(*)",
            "read_url(example.com)", "execute_url(*)",
        ] {
            assert_eq!(translate_deny_rule(own).as_deref(), Ok(own));
        }
    }

    #[test]
    fn a_command_wildcard_is_refused_never_passed_as_a_literal_star() {
        for rule in FORCE_PUSH_DENIES {
            assert!(translate_deny_rule(rule).is_err(), "{rule}");
        }
        for rule in [
            "Bash(git push*)", "Bash(git * main:*)", "Bash(* --force)", "Bash(git push **)", "command(git push *)", "command(git push:*)", "command(git*)",
        ] {
            assert!(translate_deny_rule(rule).is_err(), "{rule}");
        }
    }

    #[test]
    fn a_path_that_is_not_one_absolute_path_is_refused() {
        for path in [
            "src/**", "/src/**", "./src", "../x", "~/.ssh/**", "*", "**", "**/.env", ".env", "", "//", "//**", "///a", "//a/../b", "//a/./b", "//a//b",
            "//a/", "//a/*", "//a/**/b", "//a/*.rs", "//a/[b]", "//a/{b,c}", "//a/**/**", "//a ",
        ] {
            assert!(translate_deny_rule(&format!("Edit({path})")).is_err(), "Edit({path})");
        }
        for path in ["src", "./src", "~/.ssh", "/", "/a/**", "/a/*", "/a/../b", "/a/", "C:\\x", ""] {
            for action in ["write_file", "read_file"] {
                assert!(translate_deny_rule(&format!("{action}({path})")).is_err(), "{action}({path})");
            }
        }
    }

    #[test]
    fn any_other_rule_is_refused() {
        for rule in [
            // One exact command: agy would deny every command that starts so
            "Bash(git push)",
            "Bash(:*)", "Bash( *)", "Bash()", "Bash(git  push:*)", "Bash(git push :*)", "Bash(a; b:*)", "Bash($(x):*)", "Bash(git push # x:*)",
            "Bash(FOO=1 git:*)", "Bash(time:*)", "Bash(env git push:*)", "Bash(regex:git:*)", "command(regex:git .+)", "command()", "command(time)",
            "Write(//a/**)", "Read(//a/**)", "Edit", "Write", "Read", "Bash", "WebFetch(domain:example.com)", "mcp__mcr__report",
            "unsandboxed(git)", "download_url(example.com)", "mcp(server)", "mcp(*/x)", "mcp(a/b/c)", "read_url(https://example.com/x)", "read_url()",
            "", " ", "--yes", " Bash(rm:*)", "Bash(rm:*) ", "Bash(rm\n:*)", "Bash(rm:*", "command(rm) command(x)",
        ] {
            let refused = translate_deny_rule(rule).unwrap_err();
            assert!(refused.starts_with("tools.deny: Antigravity cannot take"), "{rule}: {refused}");
        }
    }

    /// A refused rule stops a role, an executor that inherits it and the
    /// launch of an older pin; it is never dropped
    #[test]
    fn a_refused_rule_refuses_the_role_the_executor_and_the_launch() {
        for rule in ["Bash(git push * --force*)", "Edit(src/**)"] {
            let mut p = bare("antigravity").unwrap().profile;
            p.tools.deny = vec![rule.into()];
            assert!(check(&p, Origin::Operator).unwrap_err().contains("Antigravity cannot take"), "{rule}");
            assert!(Antigravity.profile_words(&p).is_err(), "{rule}");
            let l = Launch { profile: "antigravity", exe: "/x/mcr", settings: "/cfg/antigravity-settings.json", agent: Some(&p), ..Default::default() };
            assert!(line_of(&l).unwrap_err().contains("Antigravity cannot take"), "{rule}");
            let mut creator = bare("claude").unwrap().profile;
            creator.tools.deny = vec![rule.into()];
            let refused = lower_of(&bare("antigravity").unwrap(), &creator).unwrap_err();
            assert!(refused.contains("lowered profile is refused") && refused.contains("Antigravity cannot take"), "{refused}");
        }
    }

    #[test]
    fn the_guard_names_the_config_folder_as_agy_matches_it() {
        let mut p = bare("antigravity").unwrap().profile;
        p.tools.deny = NO_DELIVERY_DENIES.iter().map(|r| r.to_string()).chain(["Edit(//cfg/**)".to_string()]).collect();
        let at = |settings| Launch { profile: "antigravity", exe: "/x/mcr", settings, ..Default::default() };
        let settings = "/cfg/antigravity-settings.json";
        assert_eq!(denied(&at(settings)), json!(["write_file(/cfg)"]));
        let with_profile = Launch { agent: Some(&p), ..at(settings) };
        assert_eq!(denied(&with_profile), json!(["write_file(/cfg)", "command(git push)", "command(gh pr merge)"]));
        // No rule can name the folder: no launch without its guard
        for settings in ["/antigravity-settings.json", "/c*g/antigravity-settings.json", "/c(g/antigravity-settings.json", "cfg/antigravity-settings.json"] {
            assert!(line_of(&at(settings)).is_err(), "{settings}");
        }
    }
}
