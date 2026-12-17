#[cfg(any(unix, test))]
use super::cli_prompt;
#[cfg(any(unix, test))]
use super::super::sh;
#[cfg(any(unix, test))]
use super::super::Launch;
use super::super::{Adapter, Interrupt};
use super::super::envelope::{Conversation, Envelope, Guard, History, Install, Intake, Kind, Screen, Mcp, Note, Prompt, Rung, Signals, State, Store, Surface, Tools, UnderRoot};
use super::super::Expresses;
use crate::features::Channel;

pub struct Antigravity;

/// Antigravity (`agy`, MCR-319): its prompt read from the screen; hooks and
/// MCP wait for the plugin the operator installs. Its `--mode` comes from
/// the profile (MCR-407): `plan`, `accept-edits`, and `auto`, its Auto rung,
/// refused until D18a; its bare line starts at the edit rung, `accept-edits`
/// (owner, 10 Dec 2026). `--dangerously-skip-permissions` is never a rung.
/// It takes no deny rules, so the config folder's guard does not reach it:
/// a documented limit (D7)
pub static ENVELOPE: Envelope = Envelope {
    inventory: false,
    id: "antigravity",
    label: "Antigravity",
    command: "agy --mode accept-edits",
    kind: Kind::Agent,
    screen: Screen::Own,
    install: Install { docs: Some(crate::agent_install::AGY_DOCS), version: false },
    channel: Channel::Alpha,
    signals: Signals { state: State::None, prompt: Prompt::Screen, conversation: Conversation::None, empty_box: false, faint_placeholder: false, child_dialogs_outlive_turn: false, nested: None, title_prefix: None },
    intake: Intake { mcp: Mcp::None, note: Note::Prompt },
    surface: Surface {
        expresses: Expresses::NONE,
        rungs: &[("plan", Rung::ReadOnly), ("accept-edits", Rung::Edit), ("auto", Rung::Auto)],
        bare: Some(Rung::Edit),
        tools: Tools::NONE,
        mcp_preapprove: false,
        guard: Guard::None,
        sandbox: false,
        private_tmp: false,
        // A role from before MCR-407 has no mode: it runs on accept-edits
        mode_optional: true,
        promotes_under_root: &[],
        under_root: UnderRoot::Nothing,
        supervision: false,
    },
    inference: &[],
    history: History { store: Store::None, resume: true, fork: false },
    stop: Envelope::stop_with(Interrupt::Key("\x1b")),
};

impl Adapter for Antigravity {
    fn envelope(&self) -> &'static Envelope {
        &ENVELOPE
    }
    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &super::super::Launch, _task: Option<&str>) -> Result<Vec<String>, String> {
        let mut args: Vec<String> = ["agy", "--mode", mode(l)?].into_iter().map(str::to_owned).collect();
        if let Some(id) = l.resume {
            args.extend(["--conversation".into(), id.to_owned()]);
        }
        Ok(args)
    }
    // shortcut: task tracking stays off until this adapter reports turn-end hooks.
    #[cfg(any(unix, test))]
    fn command_line(&self, base: &str, l: &Launch) -> Result<String, String> {
        let mut cmd = format!("exec {} --mode {}", base.split(' ').next().unwrap_or(base), mode(l)?);
        if let Some(id) = l.resume {
            cmd += &format!(" --conversation {id}");
        }
        if let Some(t) = cli_prompt(l) {
            cmd += &format!(" --prompt-interactive {}", sh(&t));
        }
        Ok(cmd)
    }
    /// Its mode only: no model, effort or tool list (`Expresses::NONE`)
    fn profile_words(&self, p: &crate::profiles::AgentProfile) -> Result<Vec<String>, String> {
        let i = &p.inference;
        if (i.model.is_some() && i.endpoint.is_none()) || i.fallback_model.is_some() || i.effort.is_some() || !p.tools.deny.is_empty() || p.tools.only.is_some() {
            return Err("antigravity takes no model, effort or tool list from a profile".into());
        }
        let surface = ENVELOPE.surface;
        let word = surface.rung_of_mode(p.permissions.mode.as_deref()).filter(|r| *r < Rung::Auto).and_then(|r| surface.word(r));
        Ok(vec!["--mode".into(), word.ok_or("antigravity takes plan or accept-edits")?.into()])
    }
    /// Its status line says "? for shortcuts" only at the input box: a turn
    /// shows "esc to cancel", and menus (folder trust, permissions) "enter Confirm"
    fn at_prompt(&self, screen: &str) -> bool {
        screen.contains("? for shortcuts") && !screen.contains("esc to cancel") && !screen.contains("enter Confirm")
    }
}


/// The `--mode` word of the launch: its profile's, or the bare profile's
/// (MCR-407), as the envelope's own word. Only from its rungs, never text
/// of the profile's; the Auto rung never reaches a line (`profiles::check`)
fn mode(l: &super::super::Launch) -> Result<&'static str, String> {
    l.rung_word().filter(|w| ENVELOPE.surface.rung(w).is_some_and(|r| r < Rung::Auto)).ok_or_else(|| "Antigravity starts in plan or accept-edits".to_string())
}
