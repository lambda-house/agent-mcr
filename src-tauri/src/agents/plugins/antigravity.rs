#[cfg(any(unix, test))]
use super::cli_prompt;
#[cfg(any(unix, test))]
use super::super::sh;
#[cfg(any(unix, test))]
use super::super::Launch;
use super::super::{Adapter, Interrupt};
use super::super::envelope::{Conversation, Envelope, History, Install, Intake, Kind, Screen, Mcp, Note, Prompt, Signals, State, Store, Surface, UnderRoot};
use super::super::Expresses;
use crate::features::Channel;

pub struct Antigravity;

/// Antigravity (`agy`, MCR-319): its prompt read from the screen; hooks and
/// MCP wait for the plugin the operator installs. Its bare line starts at the
/// edit rung, `accept-edits`, never `auto` (owner, 10 Dec 2026, MCR-406)
pub static ENVELOPE: Envelope = Envelope {
    id: "antigravity",
    label: "Antigravity",
    command: "agy --mode accept-edits",
    kind: Kind::Agent,
    screen: Screen::Own,
    install: Install { docs: Some(crate::agent_install::AGY_DOCS), version: false },
    channel: Channel::Alpha,
    signals: Signals { state: State::None, prompt: Prompt::Screen, conversation: Conversation::None, empty_box: false, faint_placeholder: false, child_dialogs_outlive_turn: false, nested: None, title_prefix: None },
    intake: Intake { mcp: Mcp::None, note: Note::Prompt },
    surface: Surface { expresses: Expresses::NONE, bare_mode: Some("accept-edits"), under_root: UnderRoot::Nothing, private_tmp: false, supervision: false },
    inference: &[],
    history: History { store: Store::None, resume: true },
    stop: Envelope::stop_with(Interrupt::Key("\x1b")),
};

impl Adapter for Antigravity {
    fn envelope(&self) -> &'static Envelope {
        &ENVELOPE
    }
    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &super::super::Launch, _task: Option<&str>) -> Result<Vec<String>, String> {
        let mut args: Vec<String> = ["agy", "--mode", "accept-edits"].into_iter().map(str::to_owned).collect();
        if let Some(id) = l.resume {
            args.extend(["--conversation".into(), id.to_owned()]);
        }
        Ok(args)
    }
    // shortcut: task tracking stays off until this adapter reports turn-end hooks.
    #[cfg(any(unix, test))]
    fn command_line(&self, base: &str, l: &Launch) -> Result<String, String> {
        let mut cmd = format!("exec {base}");
        if let Some(id) = l.resume {
            cmd += &format!(" --conversation {id}");
        }
        if let Some(t) = cli_prompt(l) {
            cmd += &format!(" --prompt-interactive {}", sh(&t));
        }
        Ok(cmd)
    }
    /// Its status line says "? for shortcuts" only at the input box: a turn
    /// shows "esc to cancel", and menus (folder trust, permissions) "enter Confirm"
    fn at_prompt(&self, screen: &str) -> bool {
        screen.contains("? for shortcuts") && !screen.contains("esc to cancel") && !screen.contains("enter Confirm")
    }
}

