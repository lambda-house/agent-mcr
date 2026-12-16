//! The agents' install commands (MCR-281): one fixed table, the only
//! source of a command the install pane runs. The page and the service name
//! an entry by its id; the program and its arguments come from here, never
//! from text a page, a plugin, a profile, a folder name or a message sent.
//! Nothing is run without the person's click on Install for me, the line
//! is shown in full before it runs, and it runs in a terminal pane they
//! watch and can stop. No entry uses sudo, and no entry that runs edits a
//! shell profile or PATH: an installer that does is offered to copy only.
//!
//! Sources, read on 1 Dec 2026:
//! - Claude Code: <https://code.claude.com/docs/en/setup> (native installer
//!   for macOS/Linux and Windows PowerShell, Homebrew cask `claude-code`; the
//!   installer puts `claude` in `~/.local/bin`, or `%USERPROFILE%\.local\bin`
//!   on Windows, and does not change PATH:
//!   <https://code.claude.com/docs/en/troubleshoot-install>)
//! - Codex: <https://github.com/openai/codex> README (Homebrew cask `codex`,
//!   npm `@openai/codex`, and standalone installers). The standalone
//!   installers add a PATH line to the shell profile (install.sh, a marked
//!   block in `~/.zprofile` and the like) or to the user PATH (install.ps1),
//!   so they are copy-only here.
//! - Qwen Code (MCR-285, read on 3 Dec 2026): <https://github.com/QwenLM/qwen-code>
//!   README, "Installation" (Homebrew formula `qwen-code`, npm
//!   `@qwen-code/qwen-code`, which needs Node.js 22 or newer, and standalone
//!   installers). The README says to restart the terminal after a standalone
//!   installer "to ensure environment variables take effect": it changes
//!   the shell's environment, so those are copy-only here too.
//! - Antigravity (MCR-320, read on 6 Dec 2026):
//!   <https://antigravity.google/docs/getting-started/> gives the standalone
//!   installers `install.sh`, `install.ps1` and `install.cmd`. Each one copies
//!   `agy` (to `~/.local/bin`, or `%LOCALAPPDATA%\agy\bin`) and ends in
//!   `agy install`, which appends to the shell profile's PATH and purges old
//!   aliases (<https://antigravity.google/docs/install/>: its `--skip-path`
//!   and `--skip-aliases` flags; `install.sh` refuses any flag but `--dir`),
//!   so they are copy-only here. Homebrew has the cask `antigravity-cli`
//!   (`brew info --cask antigravity-cli`: 1.5.25), which edits nothing of the
//!   shell. No Windows entry runs: what `--skip-path` leaves undone there has
//!   not been tried on a Windows machine (MCR-321).

use serde::Serialize;

/// What an entry needs on the login shell's PATH before it can run
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Needs {
    Brew,
    Npm,
    Curl,
}

impl Needs {
    /// The program looked up on PATH
    pub fn program(self) -> &'static str {
        match self {
            Needs::Brew => "brew",
            Needs::Npm => "npm",
            Needs::Curl => "curl",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Unix,
    Windows,
}

impl System {
    pub const fn here() -> System {
        if cfg!(windows) { System::Windows } else { System::Unix }
    }
}

/// One way to install an agent
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Install {
    pub id: &'static str,
    /// The agent it installs (`agent_check::AGENTS`)
    pub agent: &'static str,
    #[serde(skip)]
    pub system: System,
    /// The line shown, and copied; on Unix also the line the login shell runs
    pub line: &'static str,
    /// On Windows, the program and arguments run (through `cmd.exe`, as an agent's launch is)
    #[serde(skip)]
    pub windows: &'static [&'static str],
    pub needs: Option<Needs>,
    /// Install for me may run it; otherwise it is offered to copy only
    pub runs: bool,
    /// Said beside it, if anything
    pub note: &'static str,
    /// The vendor's install page
    pub docs: &'static str,
}

pub const CLAUDE_DOCS: &str = "https://code.claude.com/docs/en/setup";
pub const CODEX_DOCS: &str = "https://github.com/openai/codex#quickstart";
pub const QWEN_DOCS: &str = "https://github.com/QwenLM/qwen-code#installation";
const QWEN_NODE: &str = "It needs Node.js 22 or newer.";
pub const AGY_DOCS: &str = "https://antigravity.google/docs/getting-started/";
const AGY_SIGN_IN: &str = "Its first start asks you to sign in with your Google account in the browser.";

/// The table. For each agent and system the first entry that runs and
/// whose needs are met is the one Install for me offers.
pub const TABLE: &[Install] = &[
    Install { id: "claude-native", agent: "claude", system: System::Unix, line: "curl -fsSL https://claude.ai/install.sh | bash", windows: &[], needs: Some(Needs::Curl), runs: true, note: "", docs: CLAUDE_DOCS },
    Install { id: "claude-brew", agent: "claude", system: System::Unix, line: "brew install --cask claude-code", windows: &[], needs: Some(Needs::Brew), runs: true, note: "", docs: CLAUDE_DOCS },
    Install { id: "codex-brew", agent: "codex", system: System::Unix, line: "brew install --cask codex", windows: &[], needs: Some(Needs::Brew), runs: true, note: "", docs: CODEX_DOCS },
    Install { id: "codex-npm", agent: "codex", system: System::Unix, line: "npm install -g @openai/codex", windows: &[], needs: Some(Needs::Npm), runs: true, note: "", docs: CODEX_DOCS },
    Install { id: "codex-script", agent: "codex", system: System::Unix, line: "curl -fsSL https://chatgpt.com/codex/install.sh | sh", windows: &[], needs: Some(Needs::Curl), runs: false, note: "It adds a PATH line to your shell profile.", docs: CODEX_DOCS },
    Install { id: "qwen-brew", agent: "qwen", system: System::Unix, line: "brew install qwen-code", windows: &[], needs: Some(Needs::Brew), runs: true, note: "", docs: QWEN_DOCS },
    Install { id: "qwen-npm", agent: "qwen", system: System::Unix, line: "npm install -g @qwen-code/qwen-code@latest", windows: &[], needs: Some(Needs::Npm), runs: true, note: QWEN_NODE, docs: QWEN_DOCS },
    Install {
        id: "qwen-script",
        agent: "qwen",
        system: System::Unix,
        line: "curl -fsSL https://qwen-code-assets.oss-cn-hangzhou.aliyuncs.com/installation/install-qwen-standalone.sh | bash",
        windows: &[],
        needs: Some(Needs::Curl),
        runs: false,
        note: "It changes your shell's environment: restart your terminal after it.",
        docs: QWEN_DOCS,
    },
    Install { id: "antigravity-brew", agent: "antigravity", system: System::Unix, line: "brew install --cask antigravity-cli", windows: &[], needs: Some(Needs::Brew), runs: true, note: AGY_SIGN_IN, docs: AGY_DOCS },
    Install {
        id: "antigravity-script",
        agent: "antigravity",
        system: System::Unix,
        line: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        windows: &[],
        needs: Some(Needs::Curl),
        runs: false,
        note: "It adds a PATH line to your shell profile.",
        docs: AGY_DOCS,
    },
    Install {
        id: "claude-windows",
        agent: "claude",
        system: System::Windows,
        line: "powershell -NoProfile -ExecutionPolicy Bypass -Command \"irm https://claude.ai/install.ps1 | iex\"",
        windows: &["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", "irm https://claude.ai/install.ps1 | iex"],
        needs: None,
        runs: true,
        note: "",
        docs: CLAUDE_DOCS,
    },
    Install { id: "codex-npm-windows", agent: "codex", system: System::Windows, line: "npm install -g @openai/codex", windows: &["npm", "install", "-g", "@openai/codex"], needs: Some(Needs::Npm), runs: true, note: "", docs: CODEX_DOCS },
    Install {
        id: "qwen-npm-windows",
        agent: "qwen",
        system: System::Windows,
        line: "npm install -g @qwen-code/qwen-code@latest",
        windows: &["npm", "install", "-g", "@qwen-code/qwen-code@latest"],
        needs: Some(Needs::Npm),
        runs: true,
        note: QWEN_NODE,
        docs: QWEN_DOCS,
    },
    Install {
        id: "qwen-windows-script",
        agent: "qwen",
        system: System::Windows,
        line: "powershell -Command \"irm https://qwen-code-assets.oss-cn-hangzhou.aliyuncs.com/installation/install-qwen-standalone.ps1 | iex\"",
        windows: &[],
        needs: None,
        runs: false,
        note: "It changes your environment variables: restart your terminal after it.",
        docs: QWEN_DOCS,
    },
    Install {
        id: "codex-windows-script",
        agent: "codex",
        system: System::Windows,
        line: "powershell -ExecutionPolicy ByPass -c \"irm https://chatgpt.com/codex/install.ps1 | iex\"",
        windows: &[],
        needs: None,
        runs: false,
        note: "It adds its folder to your user PATH.",
        docs: CODEX_DOCS,
    },
    Install {
        id: "antigravity-windows-script",
        agent: "antigravity",
        system: System::Windows,
        line: "powershell -Command \"irm https://antigravity.google/cli/install.ps1 | iex\"",
        windows: &[],
        needs: None,
        runs: false,
        note: "It changes your user PATH.",
        docs: AGY_DOCS,
    },
];

/// Agent MCR's own update through Homebrew (MCR-401), offered by the app
/// when `update::check` finds a newer cask, and run like an install: on the
/// person's click, in a terminal they watch. The window stays open and starts
/// again once Homebrew replaced the app (`UpdateRun.tsx`); if the cask quit
/// it, `open` starts the new one. Not an agent, so not in `TABLE`
pub const UPDATE: Install = Install {
    id: "agent-mcr-update",
    agent: "agent-mcr",
    system: System::Unix,
    line: "brew upgrade --cask agent-mcr && open -b cc.lambdahouse.agent-mcr",
    windows: &[],
    needs: Some(Needs::Brew),
    runs: true,
    note: "",
    docs: "https://github.com/lambda-house/agent-mcr/releases",
};

/// The same when Homebrew's record is already the newest but the app is
/// older (it was replaced by hand): `brew upgrade` would do nothing
pub const REINSTALL: Install = Install { id: "agent-mcr-reinstall", line: "brew reinstall --cask agent-mcr && open -b cc.lambdahouse.agent-mcr", ..UPDATE };

/// The entries for a system, in the table's order
pub fn for_system(system: System) -> impl Iterator<Item = &'static Install> {
    TABLE.iter().filter(move |i| i.system == system)
}

/// An entry that Install for me may run on this system, by id
pub fn runnable(id: &str, system: System) -> Result<&'static Install, String> {
    for_system(system).chain([&UPDATE, &REINSTALL].into_iter().filter(move |u| u.system == system)).find(|i| i.id == id && i.runs).ok_or_else(|| "No such install command".to_string())
}

/// What the runner starts for an install: on Unix the entry's line in the
/// login shell, as a session's line runs (`harness::login_argv`), so it sees
/// the PATH an agent will; on Windows its fixed argv through `cmd.exe`, as
/// an agent's launch is (`harness::windows_launch_for`)
pub fn launch(id: &str) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    let install = runnable(id, System::here())?;
    launch_of(install)
}

#[cfg(unix)]
fn launch_of(install: &Install) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    Ok((crate::harness::login_argv(install.line.to_owned()), Default::default()))
}

#[cfg(not(unix))]
fn launch_of(install: &Install) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    windows_launch(install)
}

/// `cmd.exe /d /v:off /c %AMCR_LAUNCH%` with the entry's argv in `AMCR_LAUNCH`
#[cfg(any(windows, test))]
pub fn windows_launch(install: &Install) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    let args: Vec<String> = install.windows.iter().map(|a| (*a).to_owned()).collect();
    let mut env = std::collections::BTreeMap::new();
    env.insert("AMCR_LAUNCH".to_owned(), crate::agents::cmd_line(&args)?);
    Ok((["cmd.exe", "/d", "/v:off", "/c", "%AMCR_LAUNCH%"].map(str::to_owned).to_vec(), env))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The agents Install for me can run nothing for on a system: Antigravity
    /// on Windows, where both installers change the person's environment and
    /// the flag that would stop that is untried there (MCR-321). The panel
    /// offers the command to copy and the vendor's guide
    const COPY_ONLY: &[(&str, System)] = &[("antigravity", System::Windows)];

    #[test]
    fn the_update_runs_on_unix_only_and_is_the_fixed_line() {
        assert_eq!(runnable("agent-mcr-update", System::Unix).unwrap().line, "brew upgrade --cask agent-mcr && open -b cc.lambdahouse.agent-mcr");
        assert!(runnable("agent-mcr-update", System::Windows).is_err());
        assert_eq!(runnable("agent-mcr-reinstall", System::Unix).unwrap().line, "brew reinstall --cask agent-mcr && open -b cc.lambdahouse.agent-mcr");
        assert!(!UPDATE.line.contains("sudo") && TABLE.iter().all(|i| i.id != UPDATE.id));
        assert!(UPDATE.line.contains(crate::update::CASK));
    }

    #[test]
    fn every_entry_is_fixed_and_never_uses_sudo() {
        let mut ids = std::collections::BTreeSet::new();
        for i in TABLE {
            assert!(ids.insert(i.id), "duplicate {}", i.id);
            assert!(crate::agent_check::AGENTS.contains(&i.agent), "{}", i.id);
            // The page reads the agent from the id's first word (`installAgent`)
            assert!(i.id.starts_with(&format!("{}-", i.agent)), "{}", i.id);
            assert!(!i.line.contains("sudo"), "{}", i.id);
            assert!(i.docs.starts_with("https://"), "{}", i.id);
            // The guide the panel links to for a missing `agy` (MCR-320: the owner's requirement)
            if i.agent == "antigravity" {
                assert_eq!(i.docs, "https://antigravity.google/docs/getting-started/", "{}", i.id);
            }
            // What runs on Windows is the shown line's own words
            if i.system == System::Windows && i.runs {
                assert!(!i.windows.is_empty(), "{}", i.id);
                assert!(i.windows.iter().skip(1).all(|w| i.line.contains(w)), "{}", i.id);
            }
            if i.system == System::Unix {
                assert!(i.windows.is_empty(), "{}", i.id);
            }
            // The standalone installers that edit a profile or PATH are never run
            if i.line.contains("chatgpt.com/codex/install") || i.line.contains("install-qwen-standalone") || i.line.contains("antigravity.google/cli/install") {
                assert!(!i.runs && !i.note.is_empty(), "{}", i.id);
            }
        }
        // Each agent offered here has something that runs on each system, but
        // the ones named as copy-only there, which still have a line to copy.
        // The others the check finds have no one-click line: the welcome card
        // and Settings → Agents link their maker's guide (MCR-406)
        let offered = ["claude", "codex", "qwen", "antigravity"];
        for agent in crate::agent_check::AGENTS.iter().copied().filter(|a| !offered.contains(a)) {
            assert!(TABLE.iter().all(|i| i.agent != agent), "{agent}");
            assert!(crate::agents::adapter(agent).envelope().install.docs.is_some_and(|d| d.starts_with("https://")), "{agent}");
        }
        for system in [System::Unix, System::Windows] {
            for agent in offered {
                assert!(crate::agent_check::AGENTS.contains(&agent), "{agent}");
                let runs = for_system(system).any(|i| i.agent == agent && i.runs);
                assert_eq!(runs, !COPY_ONLY.contains(&(agent, system)), "{agent} {system:?}");
                assert!(for_system(system).any(|i| i.agent == agent), "{agent} {system:?}");
            }
        }
        assert_eq!(COPY_ONLY, [("antigravity", System::Windows)]);
    }

    #[test]
    fn the_table_holds_the_vendors_commands() {
        let line = |id: &str| TABLE.iter().find(|i| i.id == id).unwrap().line;
        assert_eq!(line("claude-native"), "curl -fsSL https://claude.ai/install.sh | bash");
        assert_eq!(line("claude-brew"), "brew install --cask claude-code");
        assert_eq!(line("codex-brew"), "brew install --cask codex");
        assert_eq!(line("codex-npm"), "npm install -g @openai/codex");
        assert_eq!(line("codex-npm-windows"), "npm install -g @openai/codex");
        assert_eq!(line("qwen-brew"), "brew install qwen-code");
        assert_eq!(line("qwen-npm"), "npm install -g @qwen-code/qwen-code@latest");
        assert_eq!(line("qwen-npm-windows"), "npm install -g @qwen-code/qwen-code@latest");
        assert_eq!(line("antigravity-brew"), "brew install --cask antigravity-cli");
        assert_eq!(line("antigravity-script"), "curl -fsSL https://antigravity.google/cli/install.sh | bash");
        assert!(line("antigravity-windows-script").contains("irm https://antigravity.google/cli/install.ps1 | iex"));
        assert_eq!(TABLE.iter().find(|i| i.id == "claude-windows").unwrap().windows.last(), Some(&"irm https://claude.ai/install.ps1 | iex"));
    }

    #[test]
    fn only_a_known_id_that_runs_on_this_system_resolves() {
        assert_eq!(runnable("claude-native", System::Unix).unwrap().line, "curl -fsSL https://claude.ai/install.sh | bash");
        for id in ["", "claude", "codex-script", "qwen-script", "antigravity-script", "antigravity", "claude-native; rm -rf ~", "curl -fsSL https://claude.ai/install.sh | bash", "CLAUDE-NATIVE"] {
            assert!(runnable(id, System::Unix).is_err(), "{id:?}");
        }
        // A Windows entry is not run on Unix, nor the other way round
        assert!(runnable("claude-windows", System::Unix).is_err());
        assert!(runnable("claude-native", System::Windows).is_err());
        assert!(runnable("codex-windows-script", System::Windows).is_err());
        assert!(runnable("qwen-windows-script", System::Windows).is_err());
        assert!(runnable("antigravity-windows-script", System::Windows).is_err());
        assert!(runnable("antigravity-brew", System::Windows).is_err());
        assert_eq!(runnable("antigravity-brew", System::Unix).unwrap().line, "brew install --cask antigravity-cli");
        assert_eq!(runnable("qwen-brew", System::Unix).unwrap().line, "brew install qwen-code");
        assert!(launch("no-such-install").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_unix_launch_is_the_fixed_line_in_the_login_shell() {
        let (argv, env) = launch("codex-npm").unwrap();
        assert!(env.is_empty());
        assert_eq!(argv[1..4], ["-l", "-i", "-c"]);
        assert_eq!(argv[4], "npm install -g @openai/codex");
        assert_eq!(argv.len(), 5);
    }

    #[test]
    fn the_windows_launch_goes_through_cmd_with_the_fixed_argv() {
        let install = runnable("claude-windows", System::Windows).unwrap();
        let (argv, env) = windows_launch(install).unwrap();
        assert_eq!(argv, ["cmd.exe", "/d", "/v:off", "/c", "%AMCR_LAUNCH%"]);
        assert_eq!(env["AMCR_LAUNCH"], "\"powershell.exe\" \"-NoProfile\" \"-ExecutionPolicy\" \"Bypass\" \"-Command\" \"irm https://claude.ai/install.ps1 | iex\"");
        let (_, env) = windows_launch(runnable("codex-npm-windows", System::Windows).unwrap()).unwrap();
        assert_eq!(env["AMCR_LAUNCH"], "\"npm\" \"install\" \"-g\" \"@openai/codex\"");
    }
}
