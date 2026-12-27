//! Feature channels: what the app offers of a feature that is not stable yet
//! (owner's decision of 10 Dec 2026; docs/FEATURES.md has every feature's
//! stage and channel). The person picks a preset on the welcome card (Stable,
//! Beta or Experimental) and may switch a feature on or off by itself in
//! Settings → Features. Takes over `previews.json` (MCR-251), whose
//! `{"supervision": false}` still turns supervision off.
//!
//! A flag decides what the app *offers*: menus, tabs, rows and defaults. It
//! never decides what the service *allows*: a profile id the service gets is
//! checked by the service as before, and a feature that changes what the
//! service does (memory, Slack, Codex hooks, program status, outside agents)
//! keeps its own native confirmation. Any program of the person can write
//! `features.json`, agents included; that is fine while it only shapes what
//! the app shows.
//!
//! Agents are never flags (owner's agent-contract decision of 10 Dec 2026:
//! every installed agent is offered). They carry a channel for their badge
//! only: `agent_channel`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// Where the choice is kept, next to the app's other files in the config dir
const FILE: &str = "features.json";
/// The earlier override file (MCR-251): only its `supervision` is read
const PREVIEWS: &str = "previews.json";
/// A larger `features.json` or `previews.json` is not read: no choice the app wrote
const MAX_BYTES: u64 = 64 * 1024;
/// A feature's own state file (Slack keeps its history in it) is read up to this
const STATE_MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    Beta,
    Alpha,
}

impl Channel {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "stable" => Some(Self::Stable),
            "beta" => Some(Self::Beta),
            "alpha" => Some(Self::Alpha),
            _ => None,
        }
    }
}

pub struct Feature {
    pub id: &'static str,
    pub channel: Channel,
    pub label: &'static str,
    pub summary: &'static str,
}

pub const SUPERVISION: &str = "supervision";
pub const PLAN_FIRST: &str = "plan-first";
pub const MEMORY: &str = "memory";
/// The Work pane alone (MCR-431): it also needs `MEMORY`, whose service it reads
pub const WORK: &str = "work";
pub const SLACK: &str = "slack";
pub const LOCAL_MODEL: &str = "local-model";
pub const CODEX_HOOKS: &str = "codex-hooks";
pub const PROGRAM_STATUS: &str = "program-status";
pub const OUTSIDE_AGENTS: &str = "outside-agents";
pub const DELIVERING_LEAD: &str = "delivering-lead";
pub const REFERENCE_LINKS: &str = "reference-links";
pub const ASK_IN_SESSION: &str = "ask-in-session";
pub const WORK_UNITS: &str = "work-units";
pub const CONVERSATION_VIEW: &str = "conversation-view";
pub const AUTO_MODE_ROOTS: &str = "auto-mode-roots";
pub const TRACK: &str = "track";
/// Also checked by `ui_plugins.rs`: off, no plugin's code reaches the page
pub const RUNTIME_PLUGINS: &str = "runtime-plugins";

/// Every feature that is not offered to everyone. A stable feature has no
/// entry: it is always on. Keep docs/FEATURES.md in step.
pub const FEATURES: &[Feature] = &[
    Feature {
        id: SUPERVISION,
        channel: Channel::Beta,
        label: "Roles and supervision",
        summary: "Agent roles in a folder's + menu and Settings → Roles, the Supervisor's Cockpit, executors with their worktrees, and each session's cockpit.",
    },
    Feature {
        id: PLAN_FIRST,
        channel: Channel::Beta,
        label: "Plan first by default",
        summary: "A Claude Code session you start by hand starts in plan mode: it shows you its plan before it changes anything.",
    },
    Feature {
        id: MEMORY,
        channel: Channel::Alpha,
        label: "Memory for agents",
        summary: "Sessions get the mcr-memory tools of a memory service you connect in Settings → Memories.",
    },
    Feature {
        id: WORK,
        channel: Channel::Alpha,
        label: "Work pane",
        summary: "A pane in Live lists the work items of one project in your connected memory: ready, in work, held and closed. It only reads them, and needs Memory for agents.",
    },
    Feature {
        id: SLACK,
        channel: Channel::Alpha,
        label: "Slack",
        summary: "Messages from senders you allow reach a session's inbox; a post goes out only once it is approved.",
    },
    Feature {
        id: LOCAL_MODEL,
        channel: Channel::Alpha,
        label: "Inference endpoints",
        summary: "Model servers of your own (Ollama, LM Studio, llama.cpp, vLLM), shared by the agents that speak their API.",
    },
    Feature {
        id: CODEX_HOOKS,
        channel: Channel::Alpha,
        label: "Codex hooks",
        summary: "Codex sessions report their state through Codex's own hooks.",
    },
    Feature {
        id: PROGRAM_STATUS,
        channel: Channel::Alpha,
        label: "Program status queries",
        summary: "Programs in a terminal may ask Agent MCR for the status of their session.",
    },
    Feature {
        id: OUTSIDE_AGENTS,
        channel: Channel::Alpha,
        label: "Outside supervisors",
        summary: "An agent outside Agent MCR may use the supervisor tools.",
    },
    Feature {
        id: DELIVERING_LEAD,
        channel: Channel::Alpha,
        label: "Delivering leads",
        summary: "Roles that push to origin and merge pull requests without asking you each time.",
    },
    Feature {
        id: REFERENCE_LINKS,
        channel: Channel::Beta,
        label: "Links for tickets and pull requests",
        summary: "A ticket key, a pull or merge request number and a commit hash in a terminal open in your browser, once Settings → Links names your Jira site and each folder's repository.",
    },
    Feature {
        id: ASK_IN_SESSION,
        channel: Channel::Beta,
        label: "Ask about a selection",
        summary: "Select lines in an agent's terminal and ask about them: a copy of its conversation, or a new session, answers in a pane beside it.",
    },
    Feature {
        id: WORK_UNITS,
        channel: Channel::Alpha,
        label: "Agent Units",
        summary: "Edit the Claude Feature Delivery preset in Units and start its lead from a folder's + in Live, where it asks you for the task, or from a work item in the Work pane.",
    },
    Feature {
        id: CONVERSATION_VIEW,
        channel: Channel::Beta,
        label: "Conversation view",
        summary: "A session's pane can show its messages in place of its terminal, with a draft to write beside them.",
    },
    Feature {
        id: RUNTIME_PLUGINS,
        channel: Channel::Alpha,
        label: "Runtime plugins",
        summary: "Plugins from Agent MCR's plugins folder run inside the app with its full access. Each one waits for your approval, and again after every change to it.",
    },
    Feature {
        id: AUTO_MODE_ROOTS,
        channel: Channel::Alpha,
        label: "Adding auto-mode roots",
        summary: "Add a folder in Settings → Auto mode, on macOS, and sessions below it work without asking you about each step. The app offers it once, when a session your Supervisor starts would ask.",
    },
    Feature {
        id: TRACK,
        channel: Channel::Alpha,
        label: "Timeline",
        summary: "A pane beside a session's terminal: what it and the sessions below it did, asked and waited for, in order and in numbers.",
    },
];

/// An agent's maturity, for its badge only: every installed agent is offered.
/// Its envelope says it (MCR-406)
pub fn agent_channel(adapter: &str) -> Channel {
    crate::agents::adapter(adapter).envelope().channel
}

/// What the person chose, as kept in `features.json`. `preset` None: never
/// chosen, an install from before this file. `pending`: a new install whose
/// welcome card has not asked yet; its preset (Stable) holds meanwhile, and
/// holds if the card is left without an answer
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub preset: Option<Channel>,
    pub pending: bool,
    pub on: BTreeMap<String, bool>,
}

/// The preset an install that never chose works with: what every install
/// had before channels existed (owner's decision of 10 Dec 2026: existing
/// installs keep what they have)
const LEGACY: Channel = Channel::Beta;

/// Reads a regular file of at most `max` bytes, never through a link: the
/// path is refused when it is a link, the opened handle is checked again
/// (on Unix opened with `O_NOFOLLOW`, on Windows the reparse point itself),
/// and at most `max + 1` bytes are read from it, so a file that grows or is
/// replaced between the looks is still bounded. `Ok(None)`: no file there
pub(crate) fn read_capped(path: &Path, max: u64) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
        Ok(m) if !m.is_file() => return Err("it is not a regular file".into()),
        Ok(_) => {}
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: a link is opened as itself, and refused below
        opts.custom_flags(0x0020_0000);
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err("it is not a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(format!("it is larger than {max} bytes"));
    }
    Ok(Some(bytes))
}

/// A JSON object file: `Ok(None)` when there is none, an error when there is
/// one this build cannot read as an object
fn read_object(path: &Path, max: u64) -> Result<Option<Value>, String> {
    let Some(bytes) = read_capped(path, max)? else { return Ok(None) };
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| format!("it is not JSON: {e}"))?;
    if v.is_object() { Ok(Some(v)) } else { Err("it is not a JSON object".into()) }
}

/// A file read for one fact only: anything unreadable says nothing
fn read_value(path: &Path, max: u64) -> Option<Value> {
    read_object(path, max).ok().flatten()
}

/// The kept choice. A missing or unreadable file, or one whose parts are not
/// what this build writes, is no choice: only the parts it can read count.
pub fn read(dir: &Path) -> Choice {
    let Some(v) = read_value(&dir.join(FILE), MAX_BYTES) else { return Choice::default() };
    let preset = v["preset"].as_str().and_then(Channel::parse);
    let pending = preset.is_some() && v["pending"].as_bool() == Some(true);
    let on = v["on"]
        .as_object()
        .map(|m| m.iter().filter(|(k, _)| FEATURES.iter().any(|f| f.id == k.as_str())).filter_map(|(k, b)| b.as_bool().map(|b| (k.clone(), b))).collect())
        .unwrap_or_default();
    Choice { preset, pending, on }
}

/// Whether `previews.json` turns supervision off (MCR-251): only a readable `false`
fn previews_supervision_off(dir: &Path) -> bool {
    read_value(&dir.join(PREVIEWS), MAX_BYTES).is_some_and(|v| v["supervision"].as_bool() == Some(false))
}

/// Whether a feature is on, from the choice and what is in use. In order:
/// a feature in use is on, so nothing the person uses disappears; a switch
/// of the person's own wins; else the preset decides. A stable or unknown id
/// is on.
pub fn resolve(choice: &Choice, in_use: &[&str], id: &str) -> bool {
    let Some(feature) = FEATURES.iter().find(|f| f.id == id) else { return true };
    if in_use.contains(&id) {
        return true;
    }
    if let Some(&on) = choice.on.get(id) {
        return on;
    }
    // An install that never chose keeps what it had: the built-in Lead delivered without asking
    if choice.preset.is_none() && id == DELIVERING_LEAD {
        return true;
    }
    feature.channel <= choice.preset.unwrap_or(LEGACY)
}

/// Whether one feature is in use now, from its own state file or the
/// service's settings when they could be asked. Only the features with a
/// switch of their own have one: the others read nothing
fn used(dir: &Path, settings: Option<&Value>, id: &str) -> bool {
    let setting = |key: &str| settings.is_some_and(|s| s[key].as_bool() == Some(true));
    match id {
        // On, or a file of 0.2.0 that has no switch and counts as on
        MEMORY => read_value(&dir.join("memory-state.json"), STATE_MAX_BYTES).is_some_and(|m| m["on"].as_bool().unwrap_or(m.get("on").is_none())),
        SLACK => read_value(&dir.join("slack-state.json"), STATE_MAX_BYTES).is_some_and(|s| s["enabled"].as_bool() == Some(true)),
        LOCAL_MODEL => crate::inference::Settings::present(dir),
        REFERENCE_LINKS => crate::reference_links::Settings::present(dir),
        CODEX_HOOKS => setting("codexHooks"),
        PROGRAM_STATUS => setting("programQuery"),
        OUTSIDE_AGENTS => setting("outsideSupervisors"),
        _ => false,
    }
}

/// Every feature in use now
pub fn in_use(dir: &Path, settings: Option<&Value>) -> Vec<&'static str> {
    FEATURES.iter().map(|f| f.id).filter(|id| used(dir, settings, id)).collect()
}

/// Whether a feature is on for this config dir. Reads only that feature's
/// own state, so supervision and delivering leads never parse Slack's history
pub fn on(dir: &Path, settings: Option<&Value>, id: &str) -> bool {
    if id == SUPERVISION && previews_supervision_off(dir) {
        return false;
    }
    let in_use: &[&str] = if used(dir, settings, id) { &[id] } else { &[] };
    resolve(&read(dir), in_use, id)
}

/// Every feature as the page shows it
pub fn status(dir: &Path, settings: Option<&Value>) -> Value {
    let choice = read(dir);
    let used = in_use(dir, settings);
    let previews_off = previews_supervision_off(dir);
    let features: Vec<Value> = FEATURES
        .iter()
        .map(|f| {
            let on = !(f.id == SUPERVISION && previews_off) && resolve(&choice, &used, f.id);
            json!({ "id": f.id, "channel": f.channel, "label": f.label, "summary": f.summary, "on": on, "inUse": used.contains(&f.id), "own": choice.on.get(f.id) })
        })
        .collect();
    json!({ "preset": choice.preset.unwrap_or(LEGACY), "chosen": choice.preset.is_some() && !choice.pending, "pending": choice.pending, "features": features, "previewsSupervisionOff": previews_off })
}

/// A change the page asks for, written at once: a preset, one feature's
/// switch, or `clear` to drop every switch of the person's own. A preset is
/// the person's answer unless `pending` says it only holds until the
/// welcome card asks
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub preset: Option<Channel>,
    #[serde(default)]
    pub pending: bool,
    /// Applied only while the kept file has no preset at all (an earlier
    /// install written down, a new one held at Stable): checked under the
    /// lock, so a page that read an older status cannot undo a newer choice
    #[serde(default)]
    pub only_if_unset: bool,
    pub id: Option<String>,
    pub on: Option<bool>,
    #[serde(default)]
    pub clear: bool,
}

/// Applies a change to the kept file and answers the status as it then is,
/// read before the next change may start, so answers come in the order of
/// the writes. Parts this build does not know are kept as they were. A
/// feature in use cannot be switched off here: it is turned off in its own
/// settings.
pub fn set(dir: &Path, change: &Change, settings: Option<&Value>) -> Result<Value, String> {
    // One read-modify-write at a time: two changes at once would each start from the same file
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    write(dir, change, settings)?;
    Ok(status(dir, settings))
}

fn write(dir: &Path, change: &Change, settings: Option<&Value>) -> Result<(), String> {
    let path = dir.join(FILE);
    // A file that is there but cannot be read is not written over: its switches and a later build's parts would go
    let mut v = read_object(&path, MAX_BYTES)
        .map_err(|e| format!("{FILE} in Agent MCR's config folder cannot be read ({e}): correct it or remove it, then try again"))?
        .unwrap_or_else(|| json!({}));
    if change.only_if_unset && v["preset"].as_str().and_then(Channel::parse).is_some() {
        return Ok(());
    }
    if let Some(preset) = change.preset {
        v["preset"] = json!(preset);
        v["pending"] = json!(change.pending);
    }
    if change.clear {
        v["on"] = json!({});
    }
    if let Some(id) = &change.id {
        if !FEATURES.iter().any(|f| f.id == id) {
            return Err(format!("There is no feature {id}"));
        }
        let on = change.on.ok_or("Say whether the feature is on")?;
        if !on && in_use(dir, settings).contains(&id.as_str()) {
            return Err("This feature is in use: turn it off in its own settings first".into());
        }
        if !v["on"].is_object() {
            v["on"] = Value::Object(Map::new());
        }
        // The welcome card's writes never undo a switch the person set themselves
        if !(change.only_if_unset && v["on"].get(id).is_some()) {
            v["on"][id] = json!(on);
        }
    }
    let bytes = serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?;
    // Never write what the reader would refuse
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("{FILE} would be larger than {MAX_BYTES} bytes: nothing was changed"));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    crate::atomic_write(&path, &bytes).map_err(|e| format!("Cannot write {FILE}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(preset: Option<Channel>, on: &[(&str, bool)]) -> Choice {
        Choice { preset, pending: false, on: on.iter().map(|(k, b)| (k.to_string(), *b)).collect() }
    }

    #[test]
    fn a_preset_turns_on_its_channel_and_the_ones_below() {
        let stable = choice(Some(Channel::Stable), &[]);
        let beta = choice(Some(Channel::Beta), &[]);
        let alpha = choice(Some(Channel::Alpha), &[]);
        assert!(!resolve(&stable, &[], SUPERVISION));
        assert!(!resolve(&stable, &[], MEMORY));
        assert!(resolve(&beta, &[], SUPERVISION));
        assert!(!resolve(&beta, &[], MEMORY));
        assert!(resolve(&alpha, &[], SUPERVISION));
        assert!(resolve(&alpha, &[], MEMORY));
        assert_eq!([&stable, &beta, &alpha].map(|c| resolve(c, &[], CONVERSATION_VIEW)), [false, true, true]);
        // A plugin's code has full access: only Experimental or a switch of one's own offers it
        assert_eq!([&stable, &beta, &alpha].map(|c| resolve(c, &[], RUNTIME_PLUGINS)), [false, false, true]);
        assert!(!resolve(&Choice::default(), &[], RUNTIME_PLUGINS));
        // Stable and unknown ids are always on
        assert!(resolve(&stable, &[], "live"));
    }

    // MCR-431: Experimental, and memory in use does not bring it along
    #[test]
    fn the_work_pane_is_on_only_with_experimental_or_its_own_switch() {
        let presets = [None, Some(Channel::Stable), Some(Channel::Beta), Some(Channel::Alpha)];
        assert_eq!(presets.map(|p| resolve(&choice(p, &[]), &[MEMORY], WORK)), [false, false, false, true]);
        assert!(resolve(&choice(Some(Channel::Stable), &[(WORK, true)]), &[], WORK));
        assert!(!resolve(&choice(Some(Channel::Alpha), &[(WORK, false)]), &[MEMORY], WORK));
        // Memory in use on disk leaves the pane off and its switch free
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("memory-state.json"), json!({"on": true}).to_string()).unwrap();
        let s = status(dir.path(), None);
        let of = |id: &str| s["features"].as_array().unwrap().iter().find(|f| f["id"] == id).cloned().unwrap();
        assert_eq!((&of(MEMORY)["on"], &of(MEMORY)["inUse"]), (&json!(true), &json!(true)));
        assert_eq!((&of(WORK)["on"], &of(WORK)["inUse"], &of(WORK)["channel"]), (&json!(false), &json!(false), &json!("alpha")));
    }

    #[test]
    fn a_switch_of_ones_own_wins_and_use_wins_over_both() {
        assert!(resolve(&choice(Some(Channel::Stable), &[(MEMORY, true)]), &[], MEMORY));
        assert!(!resolve(&choice(Some(Channel::Alpha), &[(MEMORY, false)]), &[], MEMORY));
        assert!(resolve(&choice(Some(Channel::Stable), &[(MEMORY, false)]), &[MEMORY], MEMORY));
    }

    #[test]
    fn an_install_that_never_chose_keeps_what_it_had() {
        let none = Choice::default();
        assert!(resolve(&none, &[], SUPERVISION));
        assert!(resolve(&none, &[], PLAN_FIRST));
        assert!(resolve(&none, &[], DELIVERING_LEAD), "the built-in Lead delivered before");
        assert!(!resolve(&none, &[], SLACK));
        assert!(!resolve(&choice(Some(Channel::Beta), &[]), &[], DELIVERING_LEAD), "a chosen Beta has it off");
    }

    #[test]
    fn only_if_unset_never_undoes_a_choice() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = Change { preset: Some(Channel::Beta), only_if_unset: true, id: Some(DELIVERING_LEAD.into()), on: Some(true), ..Default::default() };
        set(dir.path(), &Change { preset: Some(Channel::Stable), pending: true, only_if_unset: true, ..Default::default() }, None).unwrap();
        set(dir.path(), &legacy, None).unwrap();
        assert_eq!(read(dir.path()), Choice { preset: Some(Channel::Stable), pending: true, on: BTreeMap::new() });
        let other = tempfile::tempdir().unwrap();
        set(other.path(), &legacy, None).unwrap();
        assert_eq!(read(other.path()).preset, Some(Channel::Beta));
        // A switch the person set before the earlier install was written down stays as they set it
        let switched = tempfile::tempdir().unwrap();
        set(switched.path(), &Change { id: Some(DELIVERING_LEAD.into()), on: Some(false), ..Default::default() }, None).unwrap();
        let answer = set(switched.path(), &legacy, None).unwrap();
        assert_eq!(read(switched.path()), choice(Some(Channel::Beta), &[(DELIVERING_LEAD, false)]));
        assert_eq!(answer["preset"], "beta");
    }

    #[test]
    fn a_write_the_reader_would_refuse_is_not_made() {
        let dir = tempfile::tempdir().unwrap();
        let big = "x".repeat(MAX_BYTES as usize - 20);
        std::fs::write(dir.path().join(FILE), json!({"later": big}).to_string()).unwrap();
        let before = std::fs::read(dir.path().join(FILE)).unwrap();
        assert!(set(dir.path(), &Change { id: Some(SLACK.into()), on: Some(true), ..Default::default() }, None).unwrap_err().contains("larger"));
        assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap(), before);
    }

    #[test]
    fn concurrent_changes_keep_every_switch() {
        let dir = tempfile::tempdir().unwrap();
        let ids = [MEMORY, SLACK, LOCAL_MODEL, CODEX_HOOKS, PROGRAM_STATUS, OUTSIDE_AGENTS];
        std::thread::scope(|s| {
            for id in ids {
                let d = dir.path();
                s.spawn(move || set(d, &Change { id: Some(id.into()), on: Some(true), ..Default::default() }, None).unwrap());
            }
        });
        assert_eq!(read(dir.path()).on.len(), ids.len());
    }

    #[test]
    fn a_fresh_dir_has_no_choice_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), Choice::default());
        assert!(on(dir.path(), None, SUPERVISION));
        let s = status(dir.path(), None);
        assert_eq!((s["chosen"].as_bool(), s["preset"].as_str()), (Some(false), Some("beta")));
        assert!(!dir.path().join(FILE).exists());
    }

    #[test]
    fn previews_json_still_turns_supervision_off() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PREVIEWS), "{\"supervision\": false}\n").unwrap();
        assert!(!on(dir.path(), None, SUPERVISION));
        set(dir.path(), &Change { preset: Some(Channel::Alpha), ..Default::default() }, None).unwrap();
        assert!(!on(dir.path(), None, SUPERVISION));
        assert_eq!(std::fs::read_to_string(dir.path().join(PREVIEWS)).unwrap(), "{\"supervision\": false}\n", "left as it was");
        for text in ["not json", "{}", r#"{"supervision": "no"}"#, r#"{"supervision": true}"#, ""] {
            std::fs::write(dir.path().join(PREVIEWS), text).unwrap();
            assert!(on(dir.path(), None, SUPERVISION), "{text:?}");
        }
    }

    #[test]
    fn a_file_with_parts_it_cannot_read_counts_only_those_it_can() {
        let dir = tempfile::tempdir().unwrap();
        for text in ["not json", "[]", r#"{"preset": "gamma"}"#, r#"{"preset": 3, "on": []}"#] {
            std::fs::write(dir.path().join(FILE), text).unwrap();
            assert_eq!(read(dir.path()), Choice::default(), "{text:?}");
        }
        std::fs::write(dir.path().join(FILE), r#"{"preset": "stable", "on": {"memory": true, "nope": true, "slack": "yes"}}"#).unwrap();
        assert_eq!(read(dir.path()), choice(Some(Channel::Stable), &[(MEMORY, true)]));
    }

    #[test]
    fn set_keeps_what_it_does_not_know() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), r#"{"later": {"x": 1}, "on": {"future-thing": true}}"#).unwrap();
        set(dir.path(), &Change { preset: Some(Channel::Stable), ..Default::default() }, None).unwrap();
        set(dir.path(), &Change { id: Some(SLACK.into()), on: Some(true), ..Default::default() }, None).unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(dir.path().join(FILE)).unwrap()).unwrap();
        assert_eq!(v["later"]["x"], 1);
        assert_eq!(v["on"]["future-thing"], true);
        assert_eq!(v["on"]["slack"], true);
        assert_eq!(v["preset"], "stable");
        assert!(on(dir.path(), None, SLACK));
        assert!(!on(dir.path(), None, SUPERVISION));
        set(dir.path(), &Change { clear: true, ..Default::default() }, None).unwrap();
        assert!(!on(dir.path(), None, SLACK));
    }

    #[test]
    fn set_refuses_an_unknown_feature_and_switching_off_one_in_use() {
        let dir = tempfile::tempdir().unwrap();
        assert!(set(dir.path(), &Change { id: Some("nope".into()), on: Some(true), ..Default::default() }, None).is_err());
        std::fs::write(dir.path().join("slack-state.json"), r#"{"enabled": true}"#).unwrap();
        assert!(set(dir.path(), &Change { id: Some(SLACK.into()), on: Some(false), ..Default::default() }, None).is_err());
        let settings = json!({"codexHooks": true});
        assert!(set(dir.path(), &Change { id: Some(CODEX_HOOKS.into()), on: Some(false), ..Default::default() }, Some(&settings)).is_err());
        assert!(set(dir.path(), &Change { id: Some(CODEX_HOOKS.into()), on: Some(false), ..Default::default() }, None).is_ok());
    }

    #[test]
    fn what_is_in_use_stays_on_under_any_preset() {
        let dir = tempfile::tempdir().unwrap();
        set(dir.path(), &Change { preset: Some(Channel::Stable), ..Default::default() }, None).unwrap();
        std::fs::write(dir.path().join("memory-state.json"), r#"{"on": true}"#).unwrap();
        // An endpoint is set: an empty list would not be in use (MCR-408 review)
        std::fs::write(dir.path().join(crate::inference::FILE), r#"{"endpoints":[{"id":"local","name":"Local","baseUrl":"http://127.0.0.1:11434/v1","api":"openai-chat","models":["m"]}]}"#).unwrap();
        let settings = json!({"programQuery": true, "outsideSupervisors": false});
        assert!(on(dir.path(), Some(&settings), MEMORY));
        assert!(on(dir.path(), Some(&settings), LOCAL_MODEL));
        assert!(on(dir.path(), Some(&settings), PROGRAM_STATUS));
        assert!(!on(dir.path(), Some(&settings), OUTSIDE_AGENTS));
        assert!(!on(dir.path(), Some(&settings), SLACK));
        // A memory file of 0.2.0 has no switch and counts as on; an off one does not
        std::fs::write(dir.path().join("memory-state.json"), r#"{"address": "x"}"#).unwrap();
        assert!(on(dir.path(), None, MEMORY));
        std::fs::write(dir.path().join("memory-state.json"), r#"{"on": false}"#).unwrap();
        assert!(!on(dir.path(), None, MEMORY));
    }

    #[test]
    fn a_pending_preset_holds_but_is_not_chosen_and_an_answer_clears_it() {
        let dir = tempfile::tempdir().unwrap();
        set(dir.path(), &Change { preset: Some(Channel::Stable), pending: true, ..Default::default() }, None).unwrap();
        let s = status(dir.path(), None);
        assert_eq!((s["chosen"].as_bool(), s["pending"].as_bool(), s["preset"].as_str()), (Some(false), Some(true), Some("stable")));
        assert!(!on(dir.path(), None, SUPERVISION), "Stable holds meanwhile, not the legacy Beta");
        // Turning one feature on is no answer to the card
        set(dir.path(), &Change { id: Some(MEMORY.into()), on: Some(true), ..Default::default() }, None).unwrap();
        assert_eq!(status(dir.path(), None)["pending"], true);
        set(dir.path(), &Change { preset: Some(Channel::Beta), ..Default::default() }, None).unwrap();
        let s = status(dir.path(), None);
        assert_eq!((s["chosen"].as_bool(), s["pending"].as_bool()), (Some(true), Some(false)));
        assert!(on(dir.path(), None, SUPERVISION));
    }

    #[test]
    fn a_preset_and_a_switch_are_written_at_once() {
        let dir = tempfile::tempdir().unwrap();
        set(dir.path(), &Change { preset: Some(Channel::Beta), id: Some(DELIVERING_LEAD.into()), on: Some(true), ..Default::default() }, None).unwrap();
        assert_eq!(read(dir.path()), Choice { preset: Some(Channel::Beta), pending: false, on: [(DELIVERING_LEAD.to_string(), true)].into() });
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        for text in ["not json", "[1]"] {
            std::fs::write(dir.path().join(FILE), text).unwrap();
            assert!(set(dir.path(), &Change { preset: Some(Channel::Alpha), ..Default::default() }, None).unwrap_err().contains("cannot be read"));
            assert_eq!(std::fs::read_to_string(dir.path().join(FILE)).unwrap(), text);
        }
        std::fs::write(dir.path().join(FILE), vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert!(set(dir.path(), &Change { preset: Some(Channel::Alpha), ..Default::default() }, None).is_err());
    }

    #[test]
    fn a_large_slack_history_still_counts_as_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let history = "x".repeat(200 * 1024);
        std::fs::write(dir.path().join("slack-state.json"), json!({"enabled": true, "history": history}).to_string()).unwrap();
        assert!(in_use(dir.path(), None).contains(&SLACK));
    }

    #[test]
    fn read_capped_refuses_links_and_what_is_too_large() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.json");
        assert_eq!(read_capped(&file, 10).unwrap(), None);
        std::fs::write(&file, "0123456789").unwrap();
        assert_eq!(read_capped(&file, 10).unwrap().unwrap().len(), 10);
        assert!(read_capped(&file, 9).is_err());
        assert!(read_capped(dir.path(), 10).is_err(), "a folder");
        #[cfg(unix)]
        {
            let link = dir.path().join("link.json");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert!(read_capped(&link, 10).is_err());
        }
    }

    #[test]
    fn every_feature_id_is_listed_once() {
        for (i, f) in FEATURES.iter().enumerate() {
            assert!(FEATURES[..i].iter().all(|g| g.id != f.id), "{}", f.id);
            assert_ne!(f.channel, Channel::Stable, "a stable feature needs no entry: {}", f.id);
        }
        assert_eq!(agent_channel("claude"), Channel::Stable);
        assert_eq!(agent_channel("qwen"), Channel::Beta);
        assert_eq!(agent_channel("antigravity"), Channel::Beta);
    }
}
