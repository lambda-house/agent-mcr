//! Trusted, bundled harness plugins. Register optional adapters here; never load code from project UI plugins.

mod antigravity;
mod pi;
mod opencode;

#[cfg(any(unix, test))]
use crate::agents::Facts;
use super::Adapter;
#[cfg(any(unix, test))]
use super::Launch;
#[cfg(any(unix, test))]
use super::{sh, PEER_NOTE};

/// OpenCode's permission block of a launch (MCR-407)
#[cfg(test)]
pub use opencode::permission as opencode_permission;

pub const PLUGINS: &[&dyn Adapter] = &[&antigravity::Antigravity, &pi::Pi, &opencode::OpenCode];

/// CLI access preserves the service's process-ancestry authorization, without changing user MCP config.
#[cfg(any(unix, test))]
fn cli_note(l: &Launch) -> String {
    let exe = sh(l.exe);
    // An adapter started with the `mcr` server has the tools over MCP; the
    // shell form stays its fallback
    let how = if super::adapter(l.profile).takes_mcp() { "If the mcr MCP tools are not loaded, use the shell to call them" } else { "Use the shell to call Agent MCR tools" };
    let mut note = format!("{PEER_NOTE}\n{how}: {exe} --harness-tool <name> '<JSON object>'. Read {exe} --harness-tool guide and {exe} --harness-tool tools_list for instructions and schemas.");
    if l.supervisor {
        note += &format!("\nYou are the Supervisor. Read {exe} --supervisor-tool tools_list for your management tools. Call them with {exe} --supervisor-tool <name> '<JSON object>'. Raw terminal_write is unavailable through this CLI: ask the operator to use the terminal. Never answer another session's permission prompts; only the operator may do that.");
    }
    note
}

#[cfg(any(unix, test))]
fn cli_prompt(l: &Launch) -> Option<String> {
    match (l.note, l.task) {
        (true, task) => Some(format!("{}\n{}", cli_note(l), task.unwrap_or("Read the harness guide, then wait for the operator's task."))),
        (false, task) => task.map(str::to_string),
    }
}

