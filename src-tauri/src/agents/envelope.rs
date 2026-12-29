//! The agent contract (MCR-404, slice E1 MCR-405): what the harness may rely
//! on from an agent program, declared once per adapter as data. The behaviour
//! an adapter needs code for (its command line, reading its screen, its
//! transcripts) stays in `Adapter`; every fact the harness decides by is here,
//! and `Facts` derives the answers the harness asks from it, so no adapter can
//! answer one of them differently from what its envelope says.
//!
//! `conform` lists where an agent falls short of the contract. The test holds
//! the list of today's gaps exactly: a slice that closes one, or an adapter
//! that opens one, changes that list in the same PR.

use super::{Adapter, Expresses, Interrupt, Profile, Records};
use serde::Serialize;

/// What a session of the program is to the harness. A terminal takes no
/// tasks, roles or supervisor seat, and owes the contract nothing (MCR-406).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// An agent: a program with an input box that takes prompts
    Agent,
    /// A terminal: a shell, or a program the harness only hosts (Pi)
    Terminal,
}

/// Whose screen the session shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Screen {
    /// A shell line: the program that reads its input is whatever the person
    /// runs in it, so a program's status query may be answered (MCR-115)
    Shell,
    /// The program's own screen and input box: nothing is typed into it as
    /// an answer to what it drew (MCR-85)
    Own,
}

/// How the program is found, installed and asked for its version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Install {
    /// Its maker's install guide, linked in Settings → Agents while it is
    /// not installed; opened only on the person's click
    pub docs: Option<&'static str>,
    /// The install check runs its `--version` (`agent_check`). Not for a
    /// program whose `--version` is not known to answer at once
    pub version: bool,
}

/// How the harness learns that a turn runs and ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// Hooks from its first moment: the state is exact, its terminal
    /// notifications only repeat the hooks, and one that went quiet without
    /// a single hook is asking a start-up question
    HooksFromStart,
    /// A process it starts at each turn's end (Codex's `notify`): nothing
    /// until the first turn ends, and only the screen tells before that
    AfterFirstTurn,
    /// Nothing: the harness cannot tell a turn from an idle prompt
    None,
}

/// How the harness knows that the input box is on screen and waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Prompt {
    /// From its hooks; the screen is not read for tasks or notices
    Hooks,
    /// `at_prompt` reads it from the screen, failing closed
    Screen,
    /// Not at all
    None,
}

/// How the session's conversation is bound to it (MCR-179).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Conversation {
    /// The harness chooses the id at launch, so the transcript link is exact
    AtLaunch,
    /// The agent names it in its hooks or notifications
    Reported,
    /// The one hook event by which an agent without turn hooks tells which
    /// conversation it started (OpenCode's plugin): it binds the session's
    /// conversation and changes nothing else
    Hook(&'static str),
    /// Not bound
    None,
}

/// What the harness can read from its screen and its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Signals {
    pub state: State,
    pub prompt: Prompt,
    pub conversation: Conversation,
    /// Draft clearing may rely on the screen: an unsent line the operator
    /// left (MCR-85) ends once `empty_input_box` proves the box empty. Where
    /// false, it ends at Enter or Ctrl+C only, and `answered` clears a draft a
    /// key made answering a prompt. Qwen's box can be proved empty, but that
    /// proof is often defeated (its survey line, a suggestion in the box), so
    /// it says false (MCR-288 review)
    pub empty_box: bool,
    /// Its input box draws a placeholder or a suggestion faint (SGR 2) and
    /// the operator's text never faint: `empty_input_box` is asked of the
    /// screen with faint cells marked (`screen_text_marked`, MCR-355)
    pub faint_placeholder: bool,
    /// A subagent's permission dialog can stay open while the session's own
    /// next turn runs (MCR-285 review 18040)
    pub child_dialogs_outlive_turn: bool,
    /// What its hook prints after a tool call reaches the agent as context,
    /// and the harness uses that for the line on unread messages (D6, MCR-779)
    pub hook_adds_context: bool,
    /// A variable the agent sets for the commands it runs itself, when its
    /// hooks reach it through the environment: `--harness-hook` says nothing
    /// while it is set (MCR-285)
    pub nested: Option<&'static str>,
    /// What it puts before the folder's name in a terminal title that names
    /// nothing else (`Qwen - folder`)
    pub title_prefix: Option<&'static str>,
}

/// How the harness's MCP servers reach a launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mcp {
    /// A config file the launch names
    File,
    /// Config words on its command line
    Flags,
    /// Its configuration in an environment variable
    Env,
    /// Configured through an installed agent plugin (Antigravity)
    Plugin,
    /// None: it reaches the harness tools through the command form
    /// (`--harness-tool`) only
    None,
}

/// How the peers note reaches the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Note {
    /// Appended to its system prompt by a flag
    SystemPrompt,
    /// Its one developer-instructions value, unless the operator set their own
    Developer,
    /// Before the first prompt, with the task
    Prompt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Intake {
    pub mcp: Mcp,
    pub note: Note,
}

/// What an auto-mode root (auto-mode.json) does to the sandbox of a session
/// of the program. What it does to the mode is `Surface::promotes_under_root`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UnderRoot {
    /// Nothing
    Nothing,
    /// Codex checks for automatic approval review under a root. On macOS
    /// its sandbox also gets Unix sockets and the build caches (MCR-162, MCR-205).
    Sockets,
}

/// One permission ladder for every agent (MCR-407, D7): what a session may
/// do without the operator's answer, lowest first. Each agent names its
/// rungs in its own words (`Surface::rungs`); shared code compares rungs,
/// never words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Rung {
    /// Reads and plans; it changes no file without the operator (Claude's
    /// plan, Codex's read-only sandbox)
    ReadOnly,
    /// Asks before every edit and every command
    Ask,
    /// Edits pass; a command and the network ask. Where a bare line starts
    Edit,
    /// The agent's own approver decides: refused in every profile until a
    /// decision of its own and a security review (D18a). An auto-mode root
    /// may still promote a session to it (`promotes_under_root`)
    Auto,
}

/// The service's `hello` and `settings` answers name it (`ladder`, MCR-407
/// P1-1): it starts every launch through a profile with the ladder's
/// guards. No client of this build (the app, an agent's or the
/// Supervisor's bridge, the tool client) sends a service that does not name
/// it any request that can start or restart a session, whatever its agent
/// (`launch_gate`, the owner's decision on review round 4). Additive; a
/// later change of what a launch carries raises it
pub const LADDER: u32 = 1;

/// Words that skip the operator's prompts altogether or approve whatever
/// is not denied, in the agents' own spelling. None of them is ever a rung,
/// and `profiles::check` refuses each by name
pub const NEVER: &[&str] = &[
    "bypassPermissions",
    "--dangerously-skip-permissions",
    "dangerously-skip-permissions",
    "danger-full-access",
    "--dangerously-bypass-approvals-and-sandbox",
    "never",
    "yolo",
    "--yolo",
    "-y",
    "--auto",
];

/// Which tool lists a profile may give it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tools {
    /// Deny rules (`tools.deny`), best-effort (M2)
    pub deny: bool,
    /// A list of the only tools it has (`tools.only`)
    pub only: bool,
}

impl Tools {
    pub const NONE: Tools = Tools { deny: false, only: false };
}

/// How the guard of the app's config folder (`config_guard`, MCR-400)
/// reaches a launch of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Guard {
    /// Deny rules for its file tools on its command line (Claude Code's
    /// `--disallowedTools`, Qwen Code's `--exclude-tools`); Unix only
    DenyRules,
    /// Its permission config (OpenCode's `permission`), best-effort and not
    /// guaranteed: the block asks before writes outside the session's
    /// folder and denies its edits under the config folder's absolute path,
    /// but OpenCode 2.4.5 evaluates an in-folder write by its relative path,
    /// which that deny does not match, and appends a project's own agent
    /// rules after the block, which can widen any rung, read-only included.
    /// A documented limit until MCR-442 (owner, 11 Dec 2026), like
    /// Antigravity's missing guard
    PermissionBestEffort,
    /// Its sandbox writes the session's folder and temporary folders only
    /// (Codex's workspace-write); nothing is passed
    Sandbox,
    /// Nothing the harness can pass (Antigravity): a documented limit
    None,
}

/// Only an agent that prompts on every call may write to another terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Supervision {
    None,
    WithoutTerminalWrite,
    AskBeforeTerminalWrite,
}

/// What the harness can set of what the agent may do.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Surface {
    /// What an agent profile may set for it besides its rung and tool lists
    /// (MCR-126)
    #[serde(skip)]
    pub expresses: Expresses,
    /// The rungs a profile may name, in the agent's own words, lowest
    /// first. Never a word of `NEVER`
    pub rungs: &'static [(&'static str, Rung)],
    /// The rung its bare line starts on (`profiles::bare`)
    pub bare: Option<Rung>,
    pub tools: Tools,
    /// Its launch allows the harness's own servers by name: `mcr`, and
    /// `mcr-memory` while memory is on. Never `supervisor`, whose
    /// `terminal_write` asks at each call (MCR-76)
    pub mcp_preapprove: bool,
    pub guard: Guard,
    /// Its rungs are an OS sandbox the agent runs its commands in (Codex)
    pub sandbox: bool,
    /// A temporary folder of its own as `TMPDIR` on macOS (MCR-243): its OS
    /// sandbox may write its `TMPDIR`
    pub private_tmp: bool,
    /// A profile may leave out its mode, and then runs on the bare rung with
    /// the bare launch's guards: the agents whose profile could not set a
    /// mode before MCR-407 (OpenCode, Antigravity), so a roles.yaml written
    /// for them still loads (MCR-407 B)
    pub mode_optional: bool,
    /// The rungs an auto-mode root promotes to its Auto rung (MCR-152,
    /// MCR-160): only where the operator configured a root
    pub promotes_under_root: &'static [Rung],
    pub under_root: UnderRoot,
    pub supervision: Supervision,
}

impl Surface {
    /// The harness reads the operator's auto-mode roots for this adapter.
    pub fn uses_auto_root(&self) -> bool {
        self.under_root != UnderRoot::Nothing || !self.promotes_under_root.is_empty()
    }
    /// The rung of one of its words
    pub fn rung(&self, word: &str) -> Option<Rung> {
        self.rungs.iter().find(|(w, _)| *w == word).map(|(_, r)| *r)
    }
    /// Its word for a rung
    pub fn word(&self, rung: Rung) -> Option<&'static str> {
        self.rungs.iter().find(|(_, r)| *r == rung).map(|(w, _)| *w)
    }
    /// Its words, lowest rung first
    pub fn words(&self) -> Vec<&'static str> {
        self.rungs.iter().map(|(w, _)| *w).collect()
    }
    /// The word its bare line starts in, as `effectiveMode` names it
    pub fn bare_word(&self) -> Option<&'static str> {
        self.bare.and_then(|r| self.word(r))
    }
    /// The rung a profile's mode runs on: its word's, or without one the
    /// bare rung where the mode may be left out (`mode_optional`); never Auto
    /// by default
    pub fn rung_of_mode(&self, mode: Option<&str>) -> Option<Rung> {
        match mode {
            Some(m) => self.rung(m),
            None if self.mode_optional => self.bare.filter(|r| *r < Rung::Auto),
            None => None,
        }
    }
    /// Whether the push and merge denies the harness owns
    /// (`profiles::NO_DELIVERY_DENIES`, below a delivering lead, MCR-136)
    /// reach it: as deny rules where it takes them (Claude Code, Qwen Code),
    /// and in OpenCode's `permission` block as shell patterns
    /// (`opencode::permission`, MCR-407 P2-9), although a profile's own
    /// lists do not. `Launch::line_profile` adds them to every such line
    /// below a delivering lead (review round 4, P2-5)
    pub fn takes_delivery_denies(&self) -> bool {
        self.tools.deny || self.guard == Guard::PermissionBestEffort
    }
}

/// The surface of a program the harness sets nothing of (a terminal)
pub const NO_SURFACE: Surface = Surface {
    expresses: Expresses::NONE,
    rungs: &[],
    bare: None,
    tools: Tools::NONE,
    mcp_preapprove: false,
    guard: Guard::None,
    sandbox: false,
    private_tmp: false,
    mode_optional: false,
    promotes_under_root: &[],
    under_root: UnderRoot::Nothing,
    supervision: Supervision::None,
};

/// Where its conversations are kept, for History, Usage and resume.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Store {
    /// JSONL transcripts under the home folder, this deep, in this format
    Jsonl { root: &'static str, depth: usize, #[serde(skip)] records: Records },
    /// Its own database (OpenCode, `sessions/opencode.rs`)
    Database,
    /// None the harness reads
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub store: Store,
    /// Its command line takes a conversation to continue
    pub resume: bool,
    /// Its command line continues a copy of a conversation, which leaves the
    /// conversation itself as it was (MCR-125 S1: asking about a selection)
    pub fork: bool,
}

/// How its current turn is stopped: at an idle prompt and while a turn runs.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stop {
    #[serde(skip)]
    pub idle: Interrupt,
    #[serde(skip)]
    pub working: Interrupt,
}

/// The contract one adapter declares.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    /// Can narrow startup discovery independently of permission rules.
    pub inventory: bool,
    pub id: &'static str,
    pub label: &'static str,
    /// The bare line run in the login shell (D7); its first word is the program
    pub command: &'static str,
    pub kind: Kind,
    pub screen: Screen,
    pub install: Install,
    /// Its maturity, for its badge only: every installed agent is offered
    pub channel: crate::features::Channel,
    pub signals: Signals,
    pub intake: Intake,
    pub surface: Surface,
    /// The wire APIs of the inference endpoints it can be pointed at
    /// (`inference.rs`, MCR-408); none: only its own provider
    pub inference: &'static [crate::inference::Api],
    pub history: History,
    pub stop: Stop,
}

impl Envelope {
    pub const fn stop_with(idle: Interrupt) -> Stop {
        Stop { idle, working: idle }
    }
}

/// The answers the harness asks of an adapter, derived from its envelope
/// alone. A blanket impl: no adapter can answer one differently.
pub trait Facts {
    fn profile(&self) -> Profile;
    /// Takes prompts and ends turns (a shell does neither)
    fn is_agent(&self) -> bool;
    fn is_plain_terminal(&self) -> bool;
    /// The login shell itself: a terminal with no program of its own
    fn is_shell(&self) -> bool;
    /// May run the Supervisor role. Terminal input has its own check.
    fn can_supervise(&self) -> bool;
    fn names_conversation(&self) -> bool;
    fn reports_from_start(&self) -> bool;
    fn silent_until_first_turn(&self) -> bool;
    /// `at_prompt` reliably detects the input box (queued first-task delivery)
    fn detects_prompt(&self) -> bool;
    /// `at_prompt` knows this program's input box at all
    fn sees_prompt(&self) -> bool;
    fn shows_empty_input_box(&self) -> bool;
    fn faint_placeholder(&self) -> bool;
    fn child_dialogs_outlive_turn(&self) -> bool;
    fn hook_adds_context(&self) -> bool;
    fn asks_before_terminal_write(&self) -> bool;
    fn takes_mcp(&self) -> bool;
    /// A launch with `Launch::memory` really gets the `mcr-memory` server
    fn takes_memory(&self) -> bool;
    fn private_tmpdir(&self) -> bool;
    fn nested_marker(&self) -> Option<&'static str>;
    fn conversation_hook(&self) -> Option<&'static str>;
    fn title_prefix(&self) -> Option<&'static str>;
    fn records(&self) -> Option<Records>;
    fn transcripts(&self) -> Option<(&'static str, usize)>;
    fn expresses(&self) -> Expresses;
    fn interrupt_in(&self, state: &str) -> Interrupt;
}

impl<T: Adapter + ?Sized> Facts for T {
    fn profile(&self) -> Profile {
        let e = self.envelope();
        Profile {
            id: e.id,
            label: e.label,
            command: e.command,
            can_supervise: self.can_supervise(),
            task_tracking: self.is_agent(),
            plan_first: e.surface.expresses.plan_first,
        }
    }
    fn is_agent(&self) -> bool {
        let e = self.envelope();
        e.kind == Kind::Agent && e.signals.state != State::None
    }
    fn is_plain_terminal(&self) -> bool {
        let e = self.envelope();
        e.kind == Kind::Terminal && e.screen == Screen::Shell
    }
    fn is_shell(&self) -> bool {
        let e = self.envelope();
        e.kind == Kind::Terminal && e.command.is_empty()
    }
    fn can_supervise(&self) -> bool {
        self.is_agent() && self.takes_mcp() && self.envelope().surface.supervision != Supervision::None
    }
    fn names_conversation(&self) -> bool {
        self.envelope().signals.conversation == Conversation::AtLaunch
    }
    fn reports_from_start(&self) -> bool {
        self.envelope().signals.state == State::HooksFromStart
    }
    fn silent_until_first_turn(&self) -> bool {
        self.envelope().signals.state == State::AfterFirstTurn
    }
    fn detects_prompt(&self) -> bool {
        self.envelope().signals.prompt == Prompt::Screen
    }
    fn sees_prompt(&self) -> bool {
        self.envelope().signals.prompt == Prompt::Screen
    }
    fn shows_empty_input_box(&self) -> bool {
        self.envelope().signals.empty_box
    }
    fn faint_placeholder(&self) -> bool {
        self.envelope().signals.faint_placeholder
    }
    fn child_dialogs_outlive_turn(&self) -> bool {
        self.envelope().signals.child_dialogs_outlive_turn
    }
    fn hook_adds_context(&self) -> bool {
        self.envelope().signals.hook_adds_context
    }
    fn asks_before_terminal_write(&self) -> bool {
        self.envelope().surface.supervision == Supervision::AskBeforeTerminalWrite
    }
    fn takes_mcp(&self) -> bool {
        self.envelope().intake.mcp != Mcp::None
    }
    // Not through an installed plugin: a file installed once cannot follow
    // the memory switch (MCR-246)
    fn takes_memory(&self) -> bool {
        !matches!(self.envelope().intake.mcp, Mcp::Plugin | Mcp::None)
    }
    fn private_tmpdir(&self) -> bool {
        self.envelope().surface.private_tmp
    }
    fn nested_marker(&self) -> Option<&'static str> {
        self.envelope().signals.nested
    }
    fn conversation_hook(&self) -> Option<&'static str> {
        match self.envelope().signals.conversation {
            Conversation::Hook(event) => Some(event),
            _ => None,
        }
    }
    fn title_prefix(&self) -> Option<&'static str> {
        self.envelope().signals.title_prefix
    }
    fn records(&self) -> Option<Records> {
        match self.envelope().history.store {
            Store::Jsonl { records, .. } => Some(records),
            _ => None,
        }
    }
    fn transcripts(&self) -> Option<(&'static str, usize)> {
        match self.envelope().history.store {
            Store::Jsonl { root, depth, .. } => Some((root, depth)),
            _ => None,
        }
    }
    fn expresses(&self) -> Expresses {
        self.envelope().surface.expresses
    }
    fn interrupt_in(&self, state: &str) -> Interrupt {
        let stop = self.envelope().stop;
        if state == "working" { stop.working } else { stop.idle }
    }
}

/// Where an agent falls short of the contract: what it lacks. Served to the
/// page with each agent (Settings → Agents)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Gap {
    /// The harness cannot tell a turn from an idle prompt: no tasks
    Turns,
    /// Its prompts are seen neither in hooks nor on screen: D6 rests on the
    /// operator's eyes alone
    Prompt,
    /// Its conversation is not bound to the session (MCR-179)
    Conversation,
    /// It gets no `mcr` MCP server
    Mcp,
    /// The harness sets nothing of what it may do: no rung a profile can
    /// name, or none its bare line starts on (MCR-407)
    Permissions,
    /// Its conversations are read neither for History nor for Usage
    History,
    /// Its command line takes no conversation to continue
    Resume,
}

/// The gaps of one envelope. A plain terminal owes the contract nothing: it
/// takes no tasks, roles or supervisor seat.
pub fn conform(e: &Envelope) -> Vec<Gap> {
    if e.kind == Kind::Terminal {
        return Vec::new();
    }
    let mut gaps = Vec::new();
    if e.signals.state == State::None {
        gaps.push(Gap::Turns);
    }
    if e.signals.prompt == Prompt::None && e.signals.state != State::HooksFromStart {
        gaps.push(Gap::Prompt);
    }
    if e.signals.conversation == Conversation::None {
        gaps.push(Gap::Conversation);
    }
    if e.intake.mcp == Mcp::None {
        gaps.push(Gap::Mcp);
    }
    if e.surface.rungs.is_empty() || e.surface.bare_word().is_none() {
        gaps.push(Gap::Permissions);
    }
    if e.history.store == Store::None {
        gaps.push(Gap::History);
    }
    if !e.history.resume {
        gaps.push(Gap::Resume);
    }
    gaps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::adapters;

    /// Today's gaps, agent by agent. Closing one (MCR-410 OpenCode, MCR-319
    /// Antigravity) or adding an agent changes this list in the same PR; an
    /// agent that opens a gap fails here. No agent has the permission gap
    /// since MCR-407
    const KNOWN: &[(&str, &[Gap])] = &[
        ("claude", &[]),
        ("codex", &[]),
        ("qwen", &[]),
        ("shell", &[]),
        ("antigravity", &[]),
        ("pi", &[]),
        ("opencode", &[Gap::Turns, Gap::Prompt, Gap::Resume]),
    ];

    /// The ladder (MCR-407): every agent names its rungs, lowest first, one
    /// word to a rung, and starts its bare line on Edit; no word skips the
    /// operator's prompts; a terminal names none
    #[test]
    fn every_agent_has_the_ladder_and_no_bypass_word() {
        for a in adapters() {
            let s = a.envelope().surface;
            if a.envelope().kind == Kind::Terminal {
                assert!(s.rungs.is_empty() && s.bare.is_none() && s.guard == Guard::None, "{}", a.id());
                continue;
            }
            assert_eq!(s.bare, Some(Rung::Edit), "{}", a.id());
            assert!(s.rungs.windows(2).all(|w| w[0].1 < w[1].1), "{}: rungs in order, one word each", a.id());
            for (word, _) in s.rungs {
                assert!(!NEVER.contains(word) && !word.starts_with('-') && !word.to_lowercase().contains("danger") && !word.to_lowercase().contains("bypass"), "{}: {word}", a.id());
            }
            assert!(s.promotes_under_root.is_empty() || s.word(Rung::Auto).is_some(), "{}", a.id());
        }
        assert!(!conform(crate::agents::adapter("opencode").envelope()).contains(&Gap::Permissions));
    }

    /// How the config folder's guard reaches each agent; Antigravity's
    /// missing one and OpenCode's best-effort block are documented limits
    /// (D7). OpenCode's stays declared best-effort until MCR-442 makes its
    /// block hold against a project's agent rules and in-folder writes:
    /// whoever closes it changes this on purpose
    #[test]
    fn each_agent_declares_how_its_guard_is_passed() {
        let guards: Vec<_> = adapters().map(|a| (a.id(), a.envelope().surface.guard)).collect();
        assert_eq!(
            guards,
            [
                ("claude", Guard::DenyRules),
                ("codex", Guard::Sandbox),
                ("qwen", Guard::DenyRules),
                ("shell", Guard::None),
                ("antigravity", Guard::DenyRules),
                ("pi", Guard::None),
                ("opencode", Guard::PermissionBestEffort),
            ]
        );
        // Only these hold: best-effort (OpenCode, MCR-442) is a limit
        // the page and the summaries state, never a promise
        let holds: Vec<_> = adapters().filter(|a| matches!(a.envelope().surface.guard, Guard::DenyRules | Guard::Sandbox)).map(|a| a.id()).collect();
        assert_eq!(holds, ["claude", "codex", "qwen", "antigravity"]);
    }

    /// MCR-418: what the harness asked by name it now asks the envelope or
    /// the adapter. Only the login shell is the shell; only Claude adds a
    /// variable when supervised; only Codex's root merely widens a sandbox
    #[test]
    fn what_was_asked_by_name_is_a_fact_of_the_envelope() {
        let shells: Vec<_> = adapters().filter(|a| a.is_shell()).map(|a| a.id()).collect();
        assert_eq!(shells, ["shell"]);
        assert!(crate::agents::known_adapter("no-such-agent").is_none() && crate::agents::adapter("no-such-agent").is_shell());
        let supervised: Vec<_> = adapters().filter(|a| !a.supervised_env().is_empty()).map(|a| a.id()).collect();
        assert_eq!(supervised, ["claude"]);
        assert_eq!(crate::agents::adapter("claude").supervised_env(), [("CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION", "false".to_string())]);
        let sockets: Vec<_> = adapters().filter(|a| a.envelope().surface.under_root == UnderRoot::Sockets).map(|a| a.id()).collect();
        assert_eq!(sockets, ["codex"]);
    }

    #[test]
    fn every_adapter_meets_the_contract_but_for_its_known_gaps() {
        let ids: Vec<_> = adapters().map(|a| a.id()).collect();
        assert_eq!(ids.len(), KNOWN.len(), "every adapter has its line in KNOWN: {ids:?}");
        for a in adapters() {
            let known = KNOWN.iter().find(|(id, _)| *id == a.id()).map(|(_, g)| *g).unwrap_or_else(|| panic!("{} is not in KNOWN", a.id()));
            assert_eq!(conform(a.envelope()), known, "{}", a.id());
        }
    }

    #[test]
    fn an_envelope_names_its_own_adapter_and_ids_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for a in adapters() {
            assert!(seen.insert(a.envelope().id), "{} twice", a.envelope().id);
            assert_eq!(a.id(), a.envelope().id);
        }
    }

    #[test]
    fn a_terminal_takes_no_tasks_mcp_or_seat() {
        for a in adapters().filter(|a| a.envelope().kind == Kind::Terminal) {
            assert!(!a.is_agent() && !a.takes_mcp() && !a.can_supervise(), "{}", a.id());
        }
    }

    /// Only a shell line answers a program's status query: Pi is a terminal
    /// with its own input box, where an answer would be sent with the
    /// operator's next Enter (MCR-85, MCR-406)
    #[test]
    fn only_a_shell_line_is_a_plain_terminal() {
        let plain: Vec<_> = adapters().filter(|a| a.is_plain_terminal()).map(|a| a.id()).collect();
        assert_eq!(plain, ["shell"]);
        assert_eq!(crate::agents::adapter("pi").envelope().kind, Kind::Terminal);
    }

    /// Both agents launch the Supervisor MCP server
    #[test]
    fn agents_that_can_run_the_supervisor() {
        let seats: Vec<_> = adapters().filter(|a| a.can_supervise()).map(|a| a.id()).collect();
        assert_eq!(seats, ["claude", "codex"]);
    }

    /// A program the person installs has an install guide; the shell has none
    #[test]
    fn every_program_links_its_install_guide() {
        for a in adapters() {
            let e = a.envelope();
            assert_eq!(e.install.docs.is_some(), !e.command.is_empty(), "{}", e.id);
            assert!(e.install.docs.is_none_or(|d| d.starts_with("https://")), "{}", e.id);
        }
    }
}
