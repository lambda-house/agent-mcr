//! Settings → Auto mode (MCR-703 part 2): the list of auto-mode roots, and
//! the only code that writes `auto-mode.json`. It runs in the app, on the
//! person's click in the main window. No service op, MCP tool or CLI flag
//! leads here, and a test holds that: a root lets every session below it work
//! without asking, so no agent may add one or get another to.

use crate::auto_mode::{self, RootState, CONFIG, SHARING_PATIENCE, SHARING_STEP};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

// Built for the tests of the other Unix too: CI has no Mac. Nothing there
// opens the dialog, so its words have no user
#[cfg(any(target_os = "macos", all(test, unix)))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod add;
#[cfg(any(target_os = "macos", test))]
pub mod gate;

/// Whether this system gets the add button. Shown to hold on macOS only: that
/// Enter and Escape both cancel the dialog, and who owns and can write the
/// folder, and what volume it is on. Elsewhere the list and the removal
/// (docs/PERMISSION_PROMPTS_DESIGN.md, part 2)
pub const CAN_ADD: bool = cfg!(target_os = "macos");

/// Only the main window may list, add or remove: a memory window can call the
/// app's commands too
pub fn main_window(label: &str) -> Result<(), String> {
    if label == "main" { Ok(()) } else { Err("Auto-mode roots are set in the main window only".into()) }
}

const LOCK_FILE: &str = "auto-mode.lock";
const LOCK_WAIT: Duration = Duration::from_secs(5);
const CHANGED: &str = "auto-mode.json changed meanwhile, so nothing was written. Look at the list again.";

/// The right to write the file, until it is dropped: one writer in this
/// process and any other, as `ui_plugins::lock_approvals`
struct Lock(#[allow(dead_code)] std::fs::File);

fn lock(config_dir: &Path) -> Result<Lock, String> {
    let refuse = |e: String| format!("Cannot lock {CONFIG}: {e}");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(config_dir.join(LOCK_FILE))
        .map_err(|e| refuse(e.to_string()))?;
    let until = Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Lock(file)),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            Err(std::fs::TryLockError::WouldBlock) => return Err(refuse("another process holds it".into())),
            Err(std::fs::TryLockError::Error(e)) => return Err(refuse(e.to_string())),
        }
    }
}

/// The file as it was read: its bytes, for the comparison before a write, and
/// what a launch makes of them
struct Held {
    bytes: Option<Vec<u8>>,
    settings: auto_mode::Settings,
}

/// Refuses what a launch refuses, and mends nothing: no valid JSON, a field it
/// does not know, a wrong type, a bad server name, a relative root, a link or
/// another thing that is not a regular file, a file that cannot be read
fn read(config_dir: &Path, home: &Path) -> Result<Held, String> {
    let bytes = auto_mode::read_config(&config_dir.join(CONFIG)).map_err(|e| auto_mode::told(auto_mode::CANNOT_READ, &e))?;
    let settings = settings_of(bytes.as_deref(), home)?;
    Ok(Held { bytes, settings })
}

fn settings_of(bytes: Option<&[u8]>, home: &Path) -> Result<auto_mode::Settings, String> {
    let settings = bytes.map(auto_mode::parse).transpose()?.unwrap_or_default();
    for root in &settings.roots {
        auto_mode::expand(home, root)?;
    }
    Ok(settings)
}

/// The new file: the old one with other roots, everything else kept
fn with_roots(before: Option<&[u8]>, roots: &[String]) -> Result<Vec<u8>, String> {
    let mut all: Map<String, Value> = serde_json::from_slice(before.unwrap_or(b"{}")).map_err(|e| auto_mode::told(auto_mode::INVALID, &e))?;
    all.insert("roots".into(), json!(roots));
    let mut bytes = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Replaces the file, if it still is the one that was read (as
/// `auto_mode::update_trust`): a temporary file beside it, 0600 and synced,
/// read by the launch's own parser first
fn replace(config_dir: &Path, home: &Path, held: &Held, roots: &[String], _lock: &Lock) -> Result<(), String> {
    let refuse = |e: std::io::Error| format!("Cannot write {CONFIG}: {e}");
    let path = config_dir.join(CONFIG);
    let bytes = with_roots(held.bytes.as_deref(), roots)?;
    let mut tmp = tempfile::Builder::new().prefix(".auto-mode-").tempfile_in(config_dir).map_err(refuse)?;
    tmp.write_all(&bytes).map_err(refuse)?;
    tmp.as_file().sync_all().map_err(refuse)?;
    let after = settings_of(Some(&std::fs::read(tmp.path()).map_err(refuse)?), home)?;
    if after.roots != roots || after.allowed_servers != held.settings.allowed_servers || after.codex_domains != held.settings.codex_domains {
        return Err(format!("Cannot write {CONFIG}: a launch would not read back what was asked"));
    }
    let deadline = Instant::now() + SHARING_PATIENCE;
    loop {
        // Before each try: the handle that refused us may be another's write
        if auto_mode::read_config(&path).map_err(refuse)? != held.bytes {
            return Err(CHANGED.into());
        }
        let kept = if held.bytes.is_some() { tmp.persist(&path) } else { tmp.persist_noclobber(&path) };
        match kept {
            Ok(_) => return Ok(()),
            Err(e) if auto_mode::transient(&e.error) && Instant::now() < deadline => {
                tmp = e.file;
                std::thread::sleep(SHARING_STEP);
            }
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => return Err(CHANGED.into()),
            Err(e) => return Err(refuse(e.error)),
        }
    }
}

/// Takes out every entry spelled exactly as `entry`, as the list shows it.
/// Nothing is asked: it only takes a grant away
pub fn remove(config_dir: &Path, home: &Path, entry: &str) -> Result<(), String> {
    let lock = lock(config_dir)?;
    let held = read(config_dir, home)?;
    let roots: Vec<String> = held.settings.roots.iter().filter(|r| *r != entry).cloned().collect();
    if roots.len() == held.settings.roots.len() {
        return Err("That folder is not in auto-mode.json any more. Look at the list again.".into());
    }
    replace(config_dir, home, &held, &roots, &lock)
}

/// A character that can be seen and stays where it stands. An allow-list, as
/// the cockpit's for text a click may place
fn plain(c: char) -> bool {
    crate::cockpit::seen(c) && !right_to_left(c)
}

/// Letters written right to left: they draw the parts of a path in another order
fn right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

/// An entry for the page, with what cannot be seen written out
fn shown(entry: &str) -> String {
    entry.chars().map(|c| if plain(c) { c.to_string() } else { format!("\\u{{{:x}}}", c as u32) }).collect()
}

/// Every root the file holds, also those a launch does not use, with why. A
/// file that a launch refuses is told as `error`, and holds nothing to remove
pub fn list(config_dir: &Path, home: &Path) -> Value {
    let base = json!({"canAdd": CAN_ADD, "file": config_dir.join(CONFIG).display().to_string(), "roots": [], "allowedMcpServers": [], "codexAllowedDomains": []});
    let with = |more: Value| {
        let mut all = base.clone();
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        all
    };
    let resolved = || -> Result<_, String> {
        let resolve = |p: &Path| dunce::canonicalize(p).map_err(|e| format!("Cannot resolve {}: {e}", p.display()));
        Ok((read(config_dir, home)?.settings, resolve(home)?, resolve(config_dir)?))
    };
    let (settings, canonical_home, canonical_config) = match resolved() {
        Ok(all) => all,
        Err(error) => return with(json!({"error": error})),
    };
    let roots: Vec<Value> = settings
        .roots
        .iter()
        .map(|root| {
            let (state, why) = match auto_mode::root_state(home, &canonical_home, &canonical_config, root) {
                Ok(RootState::Used(_)) => ("used", None),
                Ok(RootState::Missing) => ("missing", None),
                Ok(RootState::NotAFolder) => ("notAFolder", None),
                Ok(RootState::Ignored(why)) => ("ignored", Some(why)),
                Err(_) => ("unresolved", None),
            };
            json!({"entry": root, "shown": shown(root), "state": state, "why": why})
        })
        .collect();
    with(json!({"roots": roots, "allowedMcpServers": settings.allowed_servers, "codexAllowedDomains": settings.codex_domains}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    pub fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(dir.path()).unwrap().join("home");
        let config = home.join("state/agent-mcr");
        fs::create_dir_all(&config).unwrap();
        fs::create_dir(home.join("work")).unwrap();
        (dir, home, config)
    }

    #[test]
    fn only_the_main_window_reaches_the_roots() {
        assert_eq!(main_window("main"), Ok(()));
        for label in ["memory-1", "memory-main", "Main", "main ", "", "document"] {
            assert!(main_window(label).is_err(), "{label}");
        }
    }

    /// Each is refused as it stands: the file keeps its bytes
    #[test]
    fn a_file_a_launch_would_refuse_is_never_mended() {
        let (_dir, home, config) = fixture();
        let file = config.join(CONFIG);
        for (bad, why) in [
            (&b"{\"roots\":["[..], auto_mode::INVALID),
            (b"[]", auto_mode::INVALID),
            (br#"[["~/work"],[]]"#, auto_mode::INVALID),
            (b"", auto_mode::INVALID),
            (b"\xff\xfe", auto_mode::INVALID),
            (br#"{"roots":["~/work"],"more":1}"#, auto_mode::INVALID),
            (br#"{"roots":["~/work"],"roots":[]}"#, auto_mode::INVALID),
            (br#"{"roots":"~/work"}"#, auto_mode::INVALID),
            (br#"{"roots":["~/work",1]}"#, auto_mode::INVALID),
            (br#"{"roots":["~/work"],"allowedMcpServers":["supervisor"]}"#, auto_mode::INVALID_SERVER),
            (br#"{"roots":["~/work","work"]}"#, auto_mode::RELATIVE_ROOT),
        ] {
            fs::write(&file, bad).unwrap();
            assert_eq!(remove(&config, &home, "~/work").unwrap_err(), why);
            assert_eq!(fs::read(&file).unwrap(), bad);
            let listed = list(&config, &home);
            assert_eq!((&listed["error"], &listed["roots"]), (&json!(why), &json!([])));
        }
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert_eq!(remove(&config, &home, "~/work").unwrap_err(), auto_mode::CANNOT_READ);
        fs::remove_dir(&file).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let real = home.join("real.json");
            fs::write(&real, br#"{"roots":["~/work"]}"#).unwrap();
            std::os::unix::fs::symlink(&real, &file).unwrap();
            assert_eq!(remove(&config, &home, "~/work").unwrap_err(), auto_mode::CANNOT_READ);
            assert!(fs::symlink_metadata(&file).unwrap().is_symlink());
            fs::remove_file(&file).unwrap();
            fs::rename(&real, &file).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
            assert_eq!(remove(&config, &home, "~/work").unwrap_err(), auto_mode::CANNOT_READ);
        }
    }

    #[test]
    fn a_removal_takes_the_exact_entry_and_keeps_the_rest() {
        let (_dir, home, config) = fixture();
        let file = config.join(CONFIG);
        let work = home.join("work").display().to_string();
        fs::write(&file, json!({"roots": ["~/work", work, "~/gone", "~/work"], "allowedMcpServers": ["atlassian"], "codexAllowedDomains": ["GitHub.com"]}).to_string()).unwrap();
        assert!(remove(&config, &home, "~/work/").is_err());
        remove(&config, &home, "~/work").unwrap();
        let now: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(now, json!({"roots": [work, "~/gone"], "allowedMcpServers": ["atlassian"], "codexAllowedDomains": ["GitHub.com"]}));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(remove(&config, &home, "~/work").unwrap_err().contains("not in auto-mode.json"));
        remove(&config, &home, "~/gone").unwrap();
        remove(&config, &home, &work).unwrap();
        assert_eq!(list(&config, &home)["roots"], json!([]));
        let left: Vec<_> = fs::read_dir(&config).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.starts_with(".auto-mode-")).collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn a_file_that_changed_after_it_was_read_is_not_written() {
        let (_dir, home, config) = fixture();
        let file = config.join(CONFIG);
        let roots = ["~/a".to_string()];
        // There was none, and one came
        let held = read(&config, &home).unwrap();
        let held_lock = lock(&config).unwrap();
        fs::write(&file, b"{}").unwrap();
        assert_eq!(replace(&config, &home, &held, &roots, &held_lock).unwrap_err(), CHANGED);
        // One byte that means nothing is a change too
        let held = read(&config, &home).unwrap();
        fs::write(&file, b"{} ").unwrap();
        assert_eq!(replace(&config, &home, &held, &roots, &held_lock).unwrap_err(), CHANGED);
        assert_eq!(fs::read(&file).unwrap(), b"{} ");
        // There was one, and it went
        let held = read(&config, &home).unwrap();
        fs::remove_file(&file).unwrap();
        assert_eq!(replace(&config, &home, &held, &roots, &held_lock).unwrap_err(), CHANGED);
        assert!(!file.exists());
    }

    #[test]
    fn a_second_writer_waits_for_the_lock() {
        let (_dir, home, config) = fixture();
        fs::write(config.join(CONFIG), br#"{"roots":["~/work"]}"#).unwrap();
        let first = lock(&config).unwrap();
        let (c, h) = (config.clone(), home.clone());
        let second = std::thread::spawn(move || remove(&c, &h, "~/work"));
        std::thread::sleep(Duration::from_millis(60));
        assert!(!second.is_finished());
        assert_eq!(list(&config, &home)["roots"][0]["entry"], "~/work");
        drop(first);
        second.join().unwrap().unwrap();
        assert_eq!(list(&config, &home)["roots"], json!([]));
    }

    #[test]
    fn the_list_holds_every_root_and_says_what_a_launch_makes_of_it() {
        let (_dir, home, config) = fixture();
        fs::write(home.join("a-file"), b"").unwrap();
        fs::create_dir(config.join("units")).unwrap();
        fs::write(config.join(CONFIG), json!({"roots": ["~/work", "~/gone", "~/a-file", "~", "~/state", "~/state/agent-mcr/units", "~/x\u{202e}y"], "allowedMcpServers": ["atlassian"]}).to_string()).unwrap();
        let listed = list(&config, &home);
        let states: Vec<_> = listed["roots"].as_array().unwrap().iter().map(|r| r["state"].as_str().unwrap()).collect();
        assert_eq!(states, ["used", "missing", "notAFolder", "ignored", "ignored", "ignored", "missing"]);
        assert_eq!(listed["roots"][6]["shown"], "~/x\\u{202e}y");
        assert_eq!(listed["allowedMcpServers"], json!(["atlassian"]));
        assert_eq!(listed["canAdd"], cfg!(target_os = "macos"));
    }

    /// No service op, MCP tool or CLI flag leads to the write: only
    /// `harness_commands`, the app's own commands, names this module. Each of
    /// its three commands asks for the window first, and the one that adds is
    /// given nothing but the app and the window
    #[test]
    fn only_the_apps_commands_reach_the_write() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut folders = vec![src.clone()];
        let mut named = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
                let name = entry.strip_prefix(&src).unwrap().display().to_string().replace('\\', "/");
                if entry.is_dir() {
                    folders.push(entry);
                } else if name.ends_with(".rs") && !name.starts_with("auto_roots") && fs::read_to_string(&entry).unwrap().lines().any(|l| l.contains("auto_roots") && !l.trim_start().starts_with("//")) {
                    named.push(name);
                }
            }
        }
        named.sort();
        assert_eq!(named, ["harness_commands.rs", "main.rs"]);
        let main = include_str!("main.rs");
        let in_main: Vec<_> = main.lines().filter(|l| l.contains("auto_roots")).map(str::trim).collect();
        assert_eq!(in_main, ["mod auto_roots;", "harness_commands::auto_roots_list,", "harness_commands::auto_roots_add,", "harness_commands::auto_roots_remove,"]);
        let commands = include_str!("harness_commands.rs").replace("\r\n", "\n");
        for (command, takes) in [("auto_roots_list", "window: tauri::WebviewWindow"), ("auto_roots_add", "app: tauri::AppHandle, window: tauri::WebviewWindow"), ("auto_roots_remove", "window: tauri::WebviewWindow, entry: String")] {
            let at = commands.find(&format!("pub async fn {command}({takes})")).unwrap_or_else(|| panic!("{command} takes something else"));
            let body = commands[at..].split_once("{\n").unwrap().1;
            assert!(body.trim_start().starts_with("auto_roots::main_window(window.label())?;"), "{command}");
        }
        assert_eq!(commands.matches("auto_roots::remove(").count(), 1);
        assert_eq!(commands.matches("auto_roots::add::add(").count(), 1);
    }
}
