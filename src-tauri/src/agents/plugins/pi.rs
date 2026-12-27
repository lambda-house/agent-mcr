#[cfg(any(unix, test))]
use super::cli_note;
#[cfg(any(unix, test))]
use super::super::sh;
#[cfg(any(unix, test))]
use super::super::Launch;
use super::super::{Adapter, Interrupt};
use super::super::envelope::{Conversation, Envelope, History, Install, Intake, Kind, Screen, Mcp, Note, Prompt, Signals, State, Store, NO_SURFACE};
use crate::features::Channel;

pub struct Pi;

/// Pi: a bare launch; the harness reads and sets nothing of it. A terminal,
/// so no rungs (MCR-407): Pi asks before nothing it does, and the harness
/// cannot make it (D7)
pub static ENVELOPE: Envelope = Envelope {
    inventory: false,
    id: "pi",
    label: "Pi",
    command: "pi",
    kind: Kind::Terminal,
    screen: Screen::Own,
    install: Install { docs: Some("https://github.com/earendil-works/pi/tree/main/packages/coding-agent"), version: true },
    channel: Channel::Alpha,
    signals: Signals { state: State::None, prompt: Prompt::None, conversation: Conversation::None, empty_box: false, faint_placeholder: false, child_dialogs_outlive_turn: false, hook_adds_context: false, nested: None, title_prefix: None },
    intake: Intake { mcp: Mcp::None, note: Note::SystemPrompt },
    surface: NO_SURFACE,
    inference: &[],
    history: History { store: Store::None, resume: true, fork: false },
    stop: Envelope::stop_with(Interrupt::Key("\x1b")),
};

impl Adapter for Pi {
    fn envelope(&self) -> &'static Envelope {
        &ENVELOPE
    }
    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &super::super::Launch, _task: Option<&str>) -> Result<Vec<String>, String> {
        let mut args: Vec<String> = ["pi"].into_iter().map(str::to_owned).collect();
        if let Some(id) = l.resume {
            args.extend(["--session".into(), id.to_owned()]);
        }
        Ok(args)
    }
    // shortcut: task tracking stays off until this adapter reports turn-end hooks.
    // at_prompt keeps the default (false): its menus are not known yet, so no inbox notice is typed.
    #[cfg(any(unix, test))]
    fn command_line(&self, base: &str, l: &Launch) -> Result<String, String> {
        let mut cmd = format!("exec {base}");
        if l.note { cmd += &format!(" --append-system-prompt {}", sh(&cli_note(l))); }
        if let Some(id) = l.resume { cmd += &format!(" --session {}", sh(id)); }
        if let Some(t) = l.task { cmd += &format!(" {}", sh(&format!("Task:\n{t}"))); }
        Ok(cmd)
    }
}

