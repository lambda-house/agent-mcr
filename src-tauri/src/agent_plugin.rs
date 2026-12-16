//! The Agent MCR plugin for Antigravity (MCR-319, the owner's decision of
//! 6 Dec 2026). `agy` takes hooks and MCP servers only from its own config
//! folders, never per launch, so what Claude Code and Qwen Code get in files
//! named on their command line reaches Antigravity through a plugin the
//! operator installs. This is the one signed exception to "Nothing is
//! written into the user's own agent config files", and it keeps that rule's
//! other half: Agent MCR itself writes nothing below `~/.gemini`. It stages
//! the plugin's three files in its own config folder, and `agy plugin
//! install <that folder>` puts them in place, run on the operator's click in
//! a terminal they watch, as an agent's install is (`agent_install`).
//!
//! The plugin is global: every `agy` on the machine loads it, hosted here or
//! not. Its hooks say nothing outside a hosted session (`harness::hook_bridge`
//! returns without `AGENT_MCR_SESSION`), and its MCP server is started with
//! the `plugin` argument, which serves no tools to an `agy` this harness
//! does not host.
//!
//! No `PreToolUse` hook: Antigravity requires a `decision` on its stdout,
//! and `--harness-hook` prints nothing and never decides a request (D6). No
//! memory server: a file installed once cannot follow the memory switch
//! (MCR-246). No rules file: it would tell every unhosted `agy` that Agent
//! MCR hosts it.
//!
//! Sources, read on 6 Dec 2026 (antigravity.google/docs: hooks, mcp,
//! plugins, build-plugins) and verified against `agy` 1.5.25 / 1.5.32.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The plugin's name: its folder below Antigravity's plugins, and the first
/// part of its MCP tools' names (`agent-mcr_mcr`)
pub const NAME: &str = "agent-mcr";
const DISPLAY_NAME: &str = "Agent MCR";
/// The version of the plugin's content, not the app's: an app update that
/// changes nothing of these files leaves an installed plugin current
pub const VERSION: &str = "1.0.0";
/// The event name every Antigravity hook reports under; the payload names
/// the event itself (`hookEventName`)
pub const HOOK: &str = "agy-hook";
/// The events asked for: the start (binds the conversation), each model
/// call (a turn began, or goes on), a tool that ran, and the turn's end
pub const EVENTS: [&str; 4] = ["SessionStart", "PreInvocation", "PostToolUse", "Stop"];
/// The events whose handlers stand under a tool matcher
const TOOL_EVENTS: [&str; 1] = ["PostToolUse"];
/// What follows `--harness-mcp` in the plugin's server line
pub const MCP_ARG: &str = "plugin";
/// The fixed install id used by `create` / `install_request` to stage and run
/// `agy plugin install <staged>` in a plain terminal.
pub const INSTALL_ID: &str = "antigravity-plugin";
/// The staged tree's folder in the config folder
const STAGED: &str = "antigravity-plugin";
/// Antigravity's global plugins, below the home folder
const INSTALLED: &str = ".gemini/config/plugins";
/// The most that is read of an installed file
const MAX_FILE: u64 = 64 * 1024;

/// The plugin's files for the program at `exe`, on this system
pub fn tree(exe: &str) -> Vec<(&'static str, String)> {
    tree_on(exe, cfg!(windows))
}

/// `tree`, the system given: the hook command is quoted for its shell
pub fn tree_on(exe: &str, windows: bool) -> Vec<(&'static str, String)> {
    let pretty = |v: Value| serde_json::to_string_pretty(&v).unwrap_or_default();
    vec![("plugin.json", pretty(manifest())), ("hooks.json", pretty(hooks(exe, windows))), ("mcp_config.json", pretty(servers(exe)))]
}

fn manifest() -> Value {
    json!({
        "name": NAME,
        "displayName": DISPLAY_NAME,
        "version": VERSION,
        "description": "Reports a session's state to Agent MCR and gives it the mcr tools while Agent MCR hosts the session. Does nothing in any other session.",
    })
}

/// One group named after the plugin. A tool event's handlers stand under a
/// matcher for every tool; the others' directly
fn hooks(exe: &str, windows: bool) -> Value {
    let handler = json!({ "type": "command", "command": crate::harness::claude_hook_command(exe, HOOK, windows), "timeout": 5 });
    let mut group = serde_json::Map::new();
    group.insert("enabled".into(), json!(true));
    for event in EVENTS {
        let handlers = if TOOL_EVENTS.contains(&event) { json!([{ "matcher": "*", "hooks": [handler] }]) } else { json!([handler]) };
        group.insert(event.into(), handlers);
    }
    json!({ NAME: group })
}

/// The `mcr` server alone, started with `plugin`
fn servers(exe: &str) -> Value {
    json!({ "mcpServers": { crate::harness::AGENT_SERVER: { "command": exe, "args": ["--harness-mcp", MCP_ARG] } } })
}

/// Where the tree is staged below the config folder
pub fn staged(config_dir: &Path) -> PathBuf {
    config_dir.join(STAGED).join(NAME)
}

/// Writes the tree for `exe` below the config folder and gives its folder,
/// which then holds the three files and nothing else.
///
/// Everything is looked at before anything is written (review of the split
/// slices 2-4, r1, 1): the folders on the way are made where missing and
/// refused where one is not a folder (a staging folder linked to
/// Antigravity's plugins would otherwise be a write below `~/.gemini`), and
/// the staged folder may hold only the plugin's files, each a regular file.
/// Anything else there would go to the installer with them, so it is
/// refused by name and left as it is: nothing is ever removed here but this
/// call's own temporary file. A file whose bytes differ is written to a
/// temporary file of this call, made new in the folder above (never one
/// somebody left), and renamed over it.
///
/// The folders and files are checked by name at that moment: that keeps
/// this program from following a link somebody left, and is no wall against
/// another program of the same user that swaps one while this one writes;
/// such a program can write below `~/.gemini` itself
pub fn stage(config_dir: &Path, exe: &str) -> Result<PathBuf, String> {
    let tree = tree(exe);
    let outer = config_dir.join(STAGED);
    let root = staged(config_dir);
    for dir in [config_dir, outer.as_path(), root.as_path()] {
        real_dir(dir)?;
    }
    let ours = |name: &std::ffi::OsStr| tree.iter().any(|(file, _)| name.to_str() == Some(file));
    for entry in std::fs::read_dir(&root).map_err(|e| format!("{}: {e}", root.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let regular = std::fs::symlink_metadata(entry.path()).is_ok_and(|m| m.is_file());
        if !ours(&entry.file_name()) || !regular {
            return Err(format!("{} is not one of the plugin's files: remove it and try again", entry.path().display()));
        }
    }
    for (name, text) in &tree {
        let path = root.join(name);
        if std::fs::read(&path).ok().as_deref() == Some(text.as_bytes()) {
            continue;
        }
        let tmp = own_temp(&outer, name, text.as_bytes())?;
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{}: {e}", path.display()));
        }
    }
    Ok(root)
}

/// A folder that is there, made where it is missing; a link or a file is refused, never followed
fn real_dir(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(format!("{} is not a folder (a link is never followed)", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(path).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// `bytes` in a new file of this call in `dir`, readable by its owner
/// alone: its name is made new for the call and the file is created only
/// where nothing has that name, so no file somebody left is written or
/// removed. If the writing fails, the file is removed again
fn own_temp(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write;
    let tmp = dir.join(format!(".{name}.{}.{}.tmp", std::process::id(), crate::runner::random_id()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", tmp.display()));
    }
    Ok(tmp)
}

/// What Antigravity's plugins folder holds under the plugin's name
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Nothing of that name
    Absent,
    /// This build's plugin for this program
    Current,
    /// Ours, for another program path or of another content version
    Stale,
    /// Something of that name that is not ours, or that cannot be read
    Foreign,
}

/// Where Antigravity keeps the installed plugin, below `home`
pub fn installed(home: &Path) -> PathBuf {
    home.join(INSTALLED).join(NAME)
}

/// The state of the installed plugin for the program at `exe`. It reads the
/// file system: never call it with the store locked.
///
/// The installed folder must hold the plugin's three files and nothing else,
/// each a regular file whose JSON it can read; anything more, a link, a
/// folder or a file it cannot read is `Foreign`, and so is a manifest of
/// another name (review of the split slices 2-4, r1, 2). The hooks and the
/// servers are compared as JSON values, not bytes, the manifest by its name
/// and version: `agy plugin install` may write the files in a layout of its
/// own, which only the probe shows. If it adds files of its own, the probe
/// names them here; until then such a copy reads `Foreign`, the side on which
/// Agent MCR offers nothing over it.
///
/// The plugin's folder and its files are not read through a link that is
/// there when they are looked at (no wall against a program of the same
/// user that swaps one meanwhile: all this gives away is one of four words).
/// The folders above it are followed as `agy` follows them: the question is
/// what `agy` loads from that path, and a home folder whose `.gemini` is a
/// link into a dotfiles checkout is common
pub fn state(home: &Path, exe: &str) -> State {
    let root = installed(home);
    match std::fs::symlink_metadata(&root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return State::Absent,
        Ok(m) if m.is_dir() => {}
        _ => return State::Foreign,
    }
    let names: [&str; 3] = ["plugin.json", "hooks.json", "mcp_config.json"];
    let Ok(entries) = std::fs::read_dir(&root) else { return State::Foreign };
    for entry in entries {
        let Ok(entry) = entry else { return State::Foreign };
        if !entry.file_name().to_str().is_some_and(|name| names.contains(&name)) {
            return State::Foreign;
        }
    }
    let [Some(manifest), Some(hooks_now), Some(servers_now)] = names.map(|name| read_json(&root.join(name))) else { return State::Foreign };
    if manifest["name"] != NAME || manifest["displayName"] != DISPLAY_NAME {
        return State::Foreign;
    }
    if manifest["version"] == VERSION && hooks_now == hooks(exe, cfg!(windows)) && servers_now == servers(exe) {
        State::Current
    } else {
        State::Stale
    }
}

/// A regular file's JSON, bounded; a link, a folder or a longer file is
/// none. The file is looked at without following a link, opened, and what
/// was opened is checked again (`open_regular`). On Unix the opening itself
/// refuses a link; on Windows it does not, so a file replaced by a link
/// between the look and the opening is followed there (review r3, 9)
fn read_json(path: &Path) -> Option<Value> {
    use std::io::Read;
    let file = crate::transcript_stats::open_regular(path).ok()?;
    if file.metadata().ok()?.len() > MAX_FILE {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_FILE + 1).read_to_string(&mut text).ok()?;
    if text.len() as u64 > MAX_FILE {
        return None;
    }
    serde_json::from_str(&text).ok()
}

/// The line that installs or updates the plugin from its staged folder, as
/// shown before it runs and as a person may copy it: quoted for the shell
/// of this system, the login shell on Unix and `cmd.exe` on Windows
pub fn install_line(staged: &Path) -> Result<String, String> {
    #[cfg(windows)]
    return windows_line(staged);
    #[cfg(not(windows))]
    Ok(unix_line(staged))
}

#[cfg(any(unix, test))]
fn unix_line(staged: &Path) -> String {
    format!("agy plugin install {}", crate::agents::sh(&staged.display().to_string()))
}

/// The command that removes the plugin from Antigravity's global plugins.
pub fn uninstall_line() -> &'static str {
    "agy plugin uninstall agent-mcr"
}

/// The line as `cmd.exe` reads it; a folder it could read as more than one word is refused
#[cfg(any(windows, test))]
fn windows_line(staged: &Path) -> Result<String, String> {
    crate::agents::cmd_line(&["agy", "plugin", "install"].map(str::to_owned).into_iter().chain([staged.display().to_string()]).collect::<Vec<_>>())
}

/// What the runner starts for the install: on Unix the line in the login
/// shell, as a session's line runs; on Windows its argv through `cmd.exe`,
/// as an agent's launch is (`agent_install::launch`)
pub fn launch(staged: &Path) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    launch_of(staged)
}

#[cfg(unix)]
fn launch_of(staged: &Path) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    Ok((crate::harness::login_argv(unix_line(staged)), Default::default()))
}

#[cfg(not(unix))]
fn launch_of(staged: &Path) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    windows_launch(staged)
}

/// `cmd.exe /d /v:off /c %AMCR_LAUNCH%` with `agy plugin install <folder>` in `AMCR_LAUNCH`
#[cfg(any(windows, test))]
pub fn windows_launch(staged: &Path) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    let mut env = std::collections::BTreeMap::new();
    env.insert("AMCR_LAUNCH".to_owned(), windows_line(staged)?);
    Ok((["cmd.exe", "/d", "/v:off", "/c", "%AMCR_LAUNCH%"].map(str::to_owned).to_vec(), env))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/Applications/Agent MCR.app/Contents/MacOS/agent-mcr";

    fn file(tree: &[(&'static str, String)], name: &str) -> Value {
        serde_json::from_str(&tree.iter().find(|(n, _)| *n == name).unwrap().1).unwrap()
    }

    #[test]
    fn the_tree_is_three_files_and_nothing_else() {
        let tree = tree_on(EXE, false);
        assert_eq!(tree.iter().map(|(n, _)| *n).collect::<Vec<_>>(), ["plugin.json", "hooks.json", "mcp_config.json"]);
        // The manifest holds documented fields only: its schema refuses others
        let manifest = file(&tree, "plugin.json");
        let mut keys: Vec<&str> = manifest.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["description", "displayName", "name", "version"]);
        assert_eq!((manifest["name"].as_str(), manifest["version"].as_str()), (Some("agent-mcr"), Some(VERSION)));
        // Antigravity's name pattern: lowercase kebab-case
        assert!(NAME.split('-').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())));
    }

    /// D6: `--harness-hook` prints nothing and never decides a request, and
    /// Antigravity's `PreToolUse` must print a decision, so it is never asked for
    #[test]
    fn the_hooks_report_four_events_and_never_decide() {
        let hooks = file(&tree_on(EXE, false), "hooks.json");
        let groups = hooks.as_object().unwrap();
        assert_eq!(groups.keys().collect::<Vec<_>>(), ["agent-mcr"]);
        let group = groups["agent-mcr"].as_object().unwrap();
        let mut keys: Vec<&str> = group.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["PostToolUse", "PreInvocation", "SessionStart", "Stop", "enabled"]);
        assert!(!group.contains_key("PreToolUse") && !EVENTS.contains(&"PreToolUse"));
        assert_eq!(group["enabled"], true);
        let command = "'/Applications/Agent MCR.app/Contents/MacOS/agent-mcr' --harness-hook agy-hook";
        let handler = json!({ "type": "command", "command": command, "timeout": 5 });
        // A tool event's handlers stand under a matcher; the others' directly
        assert_eq!(group["PostToolUse"], json!([{ "matcher": "*", "hooks": [handler] }]));
        for event in ["SessionStart", "PreInvocation", "Stop"] {
            assert_eq!(group[event], json!([handler]), "{event}");
        }
        // The program's path is one word for the shell, whatever it holds
        let odd = file(&tree_on("/Users/Ann O'Neil/agent-mcr", false), "hooks.json");
        assert_eq!(odd["agent-mcr"]["Stop"][0]["command"], "'/Users/Ann O'\\''Neil/agent-mcr' --harness-hook agy-hook");
        let windows = file(&tree_on("C:\\Program Files\\Agent MCR\\agent-mcr.exe", true), "hooks.json");
        assert_eq!(windows["agent-mcr"]["Stop"][0]["command"], "\"C:/Program Files/Agent MCR/agent-mcr.exe\" --harness-hook agy-hook");
    }

    #[test]
    fn the_only_server_is_mcr_started_with_plugin() {
        let servers = file(&tree_on(EXE, false), "mcp_config.json");
        assert_eq!(servers, json!({ "mcpServers": { "mcr": { "command": EXE, "args": ["--harness-mcp", "plugin"] } } }));
        // No memory server under any name: it cannot follow the memory switch
        let text = tree_on(EXE, false).iter().map(|(_, t)| t.clone()).collect::<String>();
        assert!(!text.contains("memory") && !text.contains("--supervise"), "{text}");
    }

    #[test]
    fn the_staged_tree_is_what_the_state_calls_current() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&config).unwrap();
        assert_eq!(state(&home, EXE), State::Absent);
        let root = stage(&config, EXE).unwrap();
        assert_eq!(root, config.join("antigravity-plugin").join("agent-mcr"));
        for (name, text) in tree(EXE) {
            assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), text);
        }
        // Nothing was written below the home folder
        assert!(!home.exists());
        // Installed as staged: current for this program, stale for another
        let installed = installed(&home);
        assert_eq!(installed, home.join(".gemini/config/plugins/agent-mcr"));
        std::fs::create_dir_all(&installed).unwrap();
        assert_eq!(state(&home, EXE), State::Foreign, "a folder without our manifest is not ours");
        for (name, text) in tree(EXE) {
            std::fs::write(installed.join(name), text).unwrap();
        }
        assert_eq!(state(&home, EXE), State::Current);
        assert_eq!(state(&home, "/elsewhere/agent-mcr"), State::Stale);
        // A copy in another layout, with a field the installer added, is still current
        let compact = |name: &str| serde_json::to_string(&file(&tree(EXE), name)).unwrap();
        std::fs::write(installed.join("hooks.json"), compact("hooks.json")).unwrap();
        let mut manifest = file(&tree(EXE), "plugin.json");
        manifest["installedAt"] = json!("2026-12-06");
        std::fs::write(installed.join("plugin.json"), manifest.to_string()).unwrap();
        assert_eq!(state(&home, EXE), State::Current);
        // Another content version or a changed hook: stale
        manifest["version"] = json!("0.9.0");
        std::fs::write(installed.join("plugin.json"), manifest.to_string()).unwrap();
        assert_eq!(state(&home, EXE), State::Stale);
        manifest["version"] = json!(VERSION);
        std::fs::write(installed.join("plugin.json"), manifest.to_string()).unwrap();
        assert_eq!(state(&home, EXE), State::Current);
        let mut hooks = file(&tree(EXE), "hooks.json");
        hooks["agent-mcr"]["PreToolUse"] = json!([]);
        std::fs::write(installed.join("hooks.json"), hooks.to_string()).unwrap();
        assert_eq!(state(&home, EXE), State::Stale);
        // A missing file, one more, or a folder beside the files: not what
        // Agent MCR installs, so nothing it offers over it (review of the
        // split slices 2-4, r1, 2)
        std::fs::write(installed.join("hooks.json"), compact("hooks.json")).unwrap();
        assert_eq!(state(&home, EXE), State::Current);
        std::fs::remove_file(installed.join("hooks.json")).unwrap();
        assert_eq!(state(&home, EXE), State::Foreign);
        std::fs::write(installed.join("hooks.json"), compact("hooks.json")).unwrap();
        std::fs::write(installed.join("GEMINI.md"), "rules").unwrap();
        assert_eq!(state(&home, EXE), State::Foreign);
        std::fs::remove_file(installed.join("GEMINI.md")).unwrap();
        std::fs::create_dir_all(installed.join("rules")).unwrap();
        assert_eq!(state(&home, EXE), State::Foreign);
        std::fs::remove_dir(installed.join("rules")).unwrap();
        assert_eq!(state(&home, EXE), State::Current);
        // Somebody else's plugin of that name, or a manifest that is no JSON: not ours
        std::fs::write(installed.join("plugin.json"), json!({"name": "agent-mcr", "displayName": "Other"}).to_string()).unwrap();
        assert_eq!(state(&home, EXE), State::Foreign);
        std::fs::write(installed.join("plugin.json"), "not json").unwrap();
        assert_eq!(state(&home, EXE), State::Foreign);
        std::fs::write(installed.join("plugin.json"), "x".repeat(MAX_FILE as usize + 1)).unwrap();
        assert_eq!(state(&home, EXE), State::Foreign);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_followed() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&config).unwrap();
        let real = stage(&config, EXE).unwrap();
        // The installed folder as a link to a current tree: not ours
        let plugins = home.join(".gemini/config/plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        std::os::unix::fs::symlink(&real, plugins.join("agent-mcr")).unwrap();
        assert_eq!(state(&home, EXE), State::Foreign);
        // A linked file in a real folder is not read
        std::fs::remove_file(plugins.join("agent-mcr")).unwrap();
        std::fs::create_dir(plugins.join("agent-mcr")).unwrap();
        for (name, text) in tree(EXE) {
            std::fs::write(plugins.join("agent-mcr").join(name), text).unwrap();
        }
        assert_eq!(state(&home, EXE), State::Current);
        std::fs::remove_file(plugins.join("agent-mcr/hooks.json")).unwrap();
        std::os::unix::fs::symlink(real.join("hooks.json"), plugins.join("agent-mcr/hooks.json")).unwrap();
        assert_eq!(state(&home, EXE), State::Foreign, "a linked file is not read, and not ours");
        // A link put in a file's place is not read through, whatever it points at
        std::fs::remove_file(plugins.join("agent-mcr/plugin.json")).unwrap();
        std::os::unix::fs::symlink(real.join("plugin.json"), plugins.join("agent-mcr/plugin.json")).unwrap();
        assert_eq!(state(&home, EXE), State::Foreign);
        // The folders above the plugin's are followed as `agy` follows them:
        // a `.gemini` kept in a dotfiles checkout holds what `agy` loads
        let linked_home = dir.path().join("linked-home");
        std::fs::create_dir_all(&linked_home).unwrap();
        let dotfiles = dir.path().join("dotfiles/gemini");
        std::fs::create_dir_all(dotfiles.join("config/plugins/agent-mcr")).unwrap();
        for (name, text) in tree(EXE) {
            std::fs::write(dotfiles.join("config/plugins/agent-mcr").join(name), text).unwrap();
        }
        std::os::unix::fs::symlink(&dotfiles, linked_home.join(".gemini")).unwrap();
        assert_eq!(state(&linked_home, EXE), State::Current);
    }

    /// Review of slices 2-4, 1: staging writes nothing through a link,
    /// whichever folder on the way is one, so never below `~/.gemini`
    #[cfg(unix)]
    #[test]
    fn staging_never_writes_through_a_linked_folder() {
        let dir = tempfile::tempdir().unwrap();
        let empty = |p: &Path| std::fs::read_dir(p).unwrap().next().is_none();
        // The plugin's own staging folder is a link
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let config = dir.path().join("config-a");
        std::fs::create_dir_all(config.join("antigravity-plugin")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, config.join("antigravity-plugin/agent-mcr")).unwrap();
        assert!(stage(&config, EXE).is_err());
        assert!(empty(&elsewhere));
        // The folder above it is a link to Antigravity's plugins, where a real
        // `agent-mcr` folder waits: the case the first version wrote into
        let plugins = dir.path().join("home/.gemini/config/plugins");
        std::fs::create_dir_all(plugins.join("agent-mcr")).unwrap();
        let config = dir.path().join("config-b");
        std::fs::create_dir_all(&config).unwrap();
        std::os::unix::fs::symlink(&plugins, config.join("antigravity-plugin")).unwrap();
        assert!(stage(&config, EXE).is_err());
        assert!(empty(&plugins.join("agent-mcr")));
        assert_eq!(state(&dir.path().join("home"), EXE), State::Foreign, "nothing of ours was put there");
    }

    /// Review of slices 2-4, 8: the staged folder is what the installer
    /// takes, so it holds the three files and nothing left from before
    #[test]
    fn the_staged_folder_holds_the_three_files_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let root = stage(dir.path(), EXE).unwrap();
        let names = |root: &Path| {
            let mut names: Vec<String> = std::fs::read_dir(root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        // A changed file of ours is put right
        std::fs::write(root.join("hooks.json"), "{}").unwrap();
        assert_eq!(stage(dir.path(), EXE).unwrap(), root);
        assert_eq!(names(&root), ["hooks.json", "mcp_config.json", "plugin.json"]);
        for (name, text) in tree(EXE) {
            assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), text);
        }
        // A rules file left there, or a folder: refused by name, and left as it is
        std::fs::write(root.join("GEMINI.md"), "You are hosted by Agent MCR").unwrap();
        let refused = stage(dir.path(), EXE).unwrap_err();
        assert!(refused.contains("GEMINI.md"), "{refused}");
        assert_eq!(std::fs::read_to_string(root.join("GEMINI.md")).unwrap(), "You are hosted by Agent MCR");
        std::fs::remove_file(root.join("GEMINI.md")).unwrap();
        assert!(stage(dir.path(), EXE).is_ok());
        std::fs::create_dir(root.join("rules")).unwrap();
        std::fs::write(root.join("rules/keep.md"), "x").unwrap();
        let refused = stage(dir.path(), EXE).unwrap_err();
        assert!(refused.contains("rules"), "{refused}");
        assert!(root.join("rules/keep.md").exists());
    }

    /// Review of the split slices 2-4, r1, 1: everything is looked at before
    /// anything is written. A temporary file an interrupted staging left, or
    /// a link in a file's place, is refused and left as it is, and no file of
    /// ours is written meanwhile; a staging that goes through leaves no
    /// temporary file of its own anywhere
    #[test]
    fn staging_looks_before_it_writes_and_removes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = stage(dir.path(), EXE).unwrap();
        let outer = dir.path().join("antigravity-plugin");
        let listed = |p: &Path| {
            let mut names: Vec<String> = std::fs::read_dir(p).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        assert_eq!(listed(&outer), ["agent-mcr"], "no temporary file is left");
        std::fs::write(root.join("hooks.json"), "{}").unwrap();
        std::fs::write(root.join("hooks.json.tmp"), "left").unwrap();
        let refused = stage(dir.path(), EXE).unwrap_err();
        assert!(refused.contains("hooks.json.tmp"), "{refused}");
        assert_eq!(std::fs::read_to_string(root.join("hooks.json.tmp")).unwrap(), "left");
        assert_eq!(std::fs::read_to_string(root.join("hooks.json")).unwrap(), "{}", "nothing written before the look was done");
        std::fs::remove_file(root.join("hooks.json.tmp")).unwrap();
        // A temporary file somebody left in the folder above is no file of
        // this call: it is neither written nor removed
        std::fs::write(outer.join(".hooks.json.tmp"), "theirs").unwrap();
        assert!(stage(dir.path(), EXE).is_ok());
        assert_eq!(std::fs::read_to_string(outer.join(".hooks.json.tmp")).unwrap(), "theirs");
        assert_eq!(listed(&outer), [".hooks.json.tmp", "agent-mcr"]);
        for (name, text) in tree(EXE) {
            assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), text);
        }
        #[cfg(unix)]
        {
            let target = dir.path().join("target.json");
            std::fs::write(&target, "untouched").unwrap();
            std::fs::remove_file(root.join("hooks.json")).unwrap();
            std::os::unix::fs::symlink(&target, root.join("hooks.json")).unwrap();
            let refused = stage(dir.path(), EXE).unwrap_err();
            assert!(refused.contains("hooks.json"), "{refused}");
            assert!(std::fs::symlink_metadata(root.join("hooks.json")).unwrap().file_type().is_symlink(), "the link is left as it is");
            assert_eq!(std::fs::read_to_string(&target).unwrap(), "untouched");
        }
    }

    #[test]
    fn the_install_is_one_fixed_line_with_the_folder_as_one_word() {
        let dir = Path::new("/Users/Ann O'Neil/Library/Application Support/agent-mcr/antigravity-plugin/agent-mcr");
        assert_eq!(unix_line(dir), "agy plugin install '/Users/Ann O'\\''Neil/Library/Application Support/agent-mcr/antigravity-plugin/agent-mcr'");
        #[cfg(unix)]
        {
            let (argv, env) = launch(dir).unwrap();
            assert!(env.is_empty());
            assert_eq!(argv[1..4], ["-l", "-i", "-c"]);
            // What is shown is what runs
            assert_eq!(argv[4], install_line(dir).unwrap());
            assert_eq!(argv.len(), 5);
        }
        let folder = Path::new("C:\\Users\\Ann Lee\\AppData\\Roaming\\agent-mcr\\antigravity-plugin\\agent-mcr");
        let (argv, env) = windows_launch(folder).unwrap();
        assert_eq!(argv, ["cmd.exe", "/d", "/v:off", "/c", "%AMCR_LAUNCH%"]);
        assert_eq!(env["AMCR_LAUNCH"], "\"agy\" \"plugin\" \"install\" \"C:\\Users\\Ann Lee\\AppData\\Roaming\\agent-mcr\\antigravity-plugin\\agent-mcr\"");
        // Review of slices 2-4, 10: the line shown on Windows is quoted for
        // `cmd.exe`, so a folder with a space copies as one word
        assert_eq!(windows_line(folder).unwrap(), env["AMCR_LAUNCH"]);
        assert!(windows_line(Path::new("C:\\Users\\100%\\agent-mcr")).is_err());
        // A folder cmd.exe could read as more than a word is refused
        assert!(windows_launch(Path::new("C:\\Users\\100%\\agent-mcr")).is_err());
    }
}
