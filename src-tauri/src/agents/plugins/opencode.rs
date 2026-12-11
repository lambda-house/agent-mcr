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
#[cfg(test)]
use crate::agents::Facts;
use serde_json::{json, Value};
use std::path::Path;

pub struct OpenCode;

/// OpenCode: the `mcr` server and its conversation through its own plugin
/// (`OPENCODE_HOOK`), its config in the environment. OpenCode sets
/// `OPENCODE_SESSION_ID` for the commands its shell tool runs: an `opencode`
/// such a command starts inherits the config, plugin and all, and its
/// conversation is not the session's. Its rungs are words of ours, as
/// OpenCode has no modes: each is a `permission` block in its config
/// (`permission`, MCR-407); `--auto` is never one
pub static ENVELOPE: Envelope = Envelope {
    id: "opencode",
    label: "OpenCode",
    command: "opencode",
    kind: Kind::Agent,
    screen: Screen::Own,
    install: Install { docs: Some("https://opencode.ai/docs/"), version: true },
    channel: Channel::Beta,
    signals: Signals { state: State::None, prompt: Prompt::None, conversation: Conversation::Hook(crate::agents::OPENCODE_HOOK), empty_box: false, faint_placeholder: false, child_dialogs_outlive_turn: false, nested: Some(NESTED), title_prefix: None },
    intake: Intake { mcp: Mcp::Env, note: Note::Prompt },
    surface: Surface {
        expresses: Expresses::NONE,
        rungs: &[("read-only", Rung::ReadOnly), ("ask", Rung::Ask), ("edit", Rung::Edit)],
        bare: Some(Rung::Edit),
        // A profile's own lists are not passed: its permission keys and
        // patterns are not Claude Code's rules
        tools: Tools::NONE,
        // Not by name: OpenCode asks for no MCP tool, and the block sets none
        mcp_preapprove: false,
        // Best-effort, not guaranteed: a project's agent rules can widen it
        // and an in-folder write is not reliably denied (MCR-442)
        guard: Guard::PermissionBestEffort,
        sandbox: false,
        private_tmp: false,
        // A role from before MCR-407 has no mode: it runs on edit
        mode_optional: true,
        promotes_under_root: &[],
        under_root: UnderRoot::Nothing,
        supervision: false,
    },
    inference: &[crate::inference::Api::OpenaiChat],
    // Its CLI resumes by `--session ses_…`, but the harness takes only UUID
    // ids at the launch builders and in the service's lookup, so a resume
    // never reaches it: a gap until MCR-410 (MCR-418)
    history: History { store: Store::Database, resume: false },
    stop: Envelope::stop_with(Interrupt::Signal("INT")),
};

/// The configuration OpenCode reads from the environment, merged over the
/// person's own global and project files, which stay as they are. Only a
/// private server (`--standalone`) reads it: the shared background service
/// does not (OpenCode 2.4.5)
pub const CONFIG_VAR: &str = "OPENCODE_CONFIG_CONTENT";

/// Our provider's id: a name of our own, so none of the person's is
/// replaced. One name for every launch, so OpenCode's favourites and recent
/// models keep it: OpenCode merges this config into the person's, so a
/// provider of that name there lends it what it sets, and is theirs to keep
/// apart (a known limit, owner 10 Dec 2026)
pub const PROVIDER: &str = "mcr-local";

/// What OpenCode reads in each folder from the session's up to `/` that
/// can carry a header, a provider or an agent (`OpenCode::endpoint_refusal`),
/// asked as OpenCode opens them, case as written.
/// It reads `.agents` too, for skills only (no agent in `.agents/agent(s)`
/// loaded, `opencode debug agents`, 10 Dec 2026), and `.claude`, which
/// `OPENCODE_DISABLE_CLAUDE_CODE` turns off
const READ_ABOVE: [&str; 3] = [".opencode", "opencode.json", "opencode.jsonc"];

impl Adapter for OpenCode {
    fn envelope(&self) -> &'static Envelope {
        &ENVELOPE
    }
    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &super::super::Launch, _task: Option<&str>) -> Result<Vec<String>, String> {
        checked(l)?;
        guard_dir(l)?;
        let mut args: Vec<String> = ["opencode", "--standalone"].into_iter().map(str::to_owned).collect();
        if let Some(id) = l.resume {
            args.extend(["--session".into(), id.to_owned()]);
        }
        Ok(args)
    }
    // shortcut: task tracking stays off until this adapter reports turn-end hooks.
    // at_prompt keeps the default (false): its menus are not known yet, so no inbox notice is typed.
    #[cfg(any(unix, test))]
    fn command_line(&self, base: &str, l: &Launch) -> Result<String, String> {
        // A private server keeps CLI-tool process ancestry inside this hosted
        // session, and is the only one that reads `CONFIG_VAR`
        if l.inference.is_some() {
            l.endpoint_home()?;
        }
        checked(l)?;
        // A config folder its patterns cannot name refuses the launch (MCR-407 P1-3)
        guard_dir(l)?;
        // OpenCode opens a session in the folder it stored, wherever it was
        // moved since (its UI reconnects to `location.directory`), whose
        // config was never checked: no session is continued on an endpoint
        // (review of 603d5fd). Agent MCR resumes no OpenCode session yet
        if l.inference.is_some() && l.resume.is_some() {
            return Err("OpenCode continues a session in the folder it stored, which was not checked for this endpoint. Start a new session instead".into());
        }
        // The config is given to OpenCode by an absolute `env`, after the
        // login shell's startup files: an assignment no variable of the
        // shell's can block (a startup file may export its own and make it
        // readonly, and a failed `export` would still run OpenCode with
        // theirs), so a config the person's startup sets never stands in
        // for the launch's (MCR-407 P1-2, review round 2). It holds no
        // secret: the servers' commands, the plugin, the permission block,
        // and an endpoint's address with the fixed key word. An endpoint
        // launch passes it to `env -i` (`exec_words`)
        let exec = match l.inference {
            Some(_) => super::super::exec_words(l, &self.env(l))?,
            None => format!("exec /usr/bin/env {CONFIG_VAR}={} ", sh(&config(l).to_string())),
        };
        let mut cmd = format!("{exec}{base} --standalone");
        if let Some(id) = l.resume { cmd += &format!(" --session {}", sh(id)); }
        if let Some(t) = cli_prompt(l) { cmd += &format!(" --prompt {}", sh(&t)); }
        Ok(cmd)
    }
    /// Through the environment on every system. Against an endpoint, its own
    /// home (owner, 10 Dec 2026): the XDG folders hold its config, logins
    /// and state; `OPENCODE_TEST_HOME` moves what it reads of the home
    /// (`~/.opencode`) without changing `HOME` for the commands it runs (a
    /// variable OpenCode does not document, checked live in MCR-417); and
    /// Claude Code's files are not read. The cache stays shared: it holds
    /// downloaded packages, no config. In the Unix line these go to
    /// `env -i` (`exec_words`), so the JSON stands in that line then
    fn env(&self, l: &super::super::Launch) -> Vec<(&'static str, String)> {
        let mut env = vec![(CONFIG_VAR, config(l).to_string())];
        if let (Some(_), Ok(home)) = (l.inference, l.endpoint_home()) {
            env.extend([
                ("XDG_CONFIG_HOME", format!("{home}/.config")),
                ("XDG_DATA_HOME", format!("{home}/.local/share")),
                ("XDG_STATE_HOME", format!("{home}/.local/state")),
                ("OPENCODE_TEST_HOME", home.to_owned()),
                ("OPENCODE_DISABLE_CLAUDE_CODE", "1".to_owned()),
            ]);
        }
        env
    }
    /// OpenCode 2.4.5 walks from the session's folder up to `/` and reads
    /// every `.opencode`, `.agents`, `opencode.json` and `opencode.jsonc` it
    /// finds (`ConfigDiscovery.discover`, `FileSystem.up` with no stop, read
    /// from its bundle and shown with `opencode debug config`, 10 Dec 2026).
    /// `OPENCODE_TEST_HOME` moves only its global ones. Refused, by name, is
    /// what can carry a request header, a provider or an agent in any folder
    /// above the session's, up to `/`: a `.opencode`, an `opencode.json`, an
    /// `opencode.jsonc` (owner, 10 Dec 2026; reviews of af7820e and
    /// c0909b4). No project root is looked for, so one at the root of the
    /// session's repository refuses too. A `.agents` holds skills only and
    /// is left: a documented limit
    fn endpoint_refusal(&self, cwd: &Path, own: &Path) -> Result<(), String> {
        super::super::held_above(cwd, &READ_ABOVE, own, None).map_err(|at| at.refusal("OpenCode", "its config, agents and plugins"))
    }
    /// Its folders in an endpoint home, made and checked before it starts
    /// (`harness::endpoint_home`): none of them, nor anything directly in
    /// them, may be a link to the person's own settings or logins (review
    /// of 0800a02)
    fn home_dirs(&self) -> &'static [&'static str] {
        &[".config/opencode", ".local/share/opencode", ".local/state/opencode", ".opencode"]
    }
    /// The plugin that tells the harness which conversation the session
    /// started (`PLUGIN`), written before every launch like Claude's hooks
    fn files(&self, exe: &str, _supervisor: bool, _memory: bool) -> Vec<(String, String)> {
        vec![
            (PLUGIN.into(), plugin(exe)),
            (format!("{PLUGIN_DIR}/package.json"), PACKAGE.into()),
        ]
    }
    /// The plugin's file, as `Launch::settings`: `config` names its folder
    fn file_names(&self, _supervisor: bool, _memory: bool) -> (&'static str, &'static str) {
        (PLUGIN, "")
    }
    /// Its rung goes into its config (`permission`), nothing onto the line:
    /// a profile sets its rung and, with an endpoint, the endpoint's model;
    /// nothing else
    fn profile_words(&self, p: &crate::profiles::AgentProfile) -> Result<Vec<String>, String> {
        let i = &p.inference;
        // Of deny rules only the harness's push and merge denies, which
        // `permission` writes as shell patterns (MCR-407 P2-9)
        let own_denies = p.tools.deny.iter().any(|r| shell_pattern(r).is_none());
        if (i.model.is_some() && i.endpoint.is_none()) || i.fallback_model.is_some() || i.effort.is_some() || own_denies || p.tools.only.is_some() {
            return Err("opencode takes no model of its own, effort or tool list from a profile".into());
        }
        match ENVELOPE.surface.rung_of_mode(p.permissions.mode.as_deref()) {
            Some(r) if r < Rung::Auto => Ok(Vec::new()),
            _ => Err("opencode takes read-only, ask or edit".into()),
        }
    }
}

/// What OpenCode (2.4.5) sets for the commands its shell tool runs
const NESTED: &str = "OPENCODE_SESSION_ID";

/// The plugin's folder under the config dir: OpenCode loads a local plugin
/// from a folder, never from a single file
const PLUGIN_DIR: &str = "opencode-plugin";
const PLUGIN: &str = "opencode-plugin/index.js";
const PACKAGE: &str = "{ \"name\": \"agent-mcr\", \"private\": true, \"type\": \"module\", \"main\": \"index.js\" }\n";

/// A server plugin of OpenCode's (2.4.5, checked live on 7 Dec 2026): when
/// the session's private server creates a conversation that is not another
/// one's child (a subagent's), it runs `--harness-hook opencode-session`
/// with that conversation's id. The server answers requests before its
/// plugins are active, so a conversation made at once (a launch with
/// `--prompt`) can come before the subscription: once subscribed, the plugin
/// also reports the newest one this server process made before. Never an
/// older one: the service would mark it as not the session's. The service
/// believes the hook for which session it is by its process alone, takes the
/// id only when it dates itself after the launch (MCR-179), and nothing else
/// changes. A failure of the hook never reaches OpenCode
fn plugin(exe: &str) -> String {
    let exe = serde_json::to_string(exe).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"// Written by Agent MCR before each launch of an OpenCode session; changes are replaced.
import {{ spawn }} from "node:child_process";
const EXE = {exe};
const HOOK = {hook};
export default {{
  id: "agent-mcr",
  async setup(ctx) {{
    if (!process.env.AGENT_MCR_SESSION) return;
    const told = new Set();
    const tell = (id) => {{
      if (typeof id !== "string" || told.has(id)) return;
      told.add(id);
      try {{
        spawn(EXE, ["--harness-hook", HOOK, JSON.stringify({{ session_id: id }})], {{ stdio: "ignore", windowsHide: true }}).on("error", () => {{}});
      }} catch {{}}
    }};
    const stop = new AbortController();
    const events = ctx.event.subscribe({{ types: ["session.created"], signal: stop.signal }});
    (async () => {{
      for await (const event of events) {{
        const data = event && event.data;
        if (data && !data.parentID) tell(data.sessionID);
      }}
    }})().catch(() => {{}});
    (async () => {{
      const listed = await ctx.session.list({{}});
      const since = performance.timeOrigin;
      const ours = ((listed && listed.data) || []).filter((s) => s && !s.parentID && s.time && s.time.created >= since);
      ours.sort((a, b) => b.time.created - a.time.created);
      if (ours.length) tell(ours[0].id);
    }})().catch(() => {{}});
    return () => stop.abort();
  }},
}};
"#,
        hook = serde_json::to_string(crate::agents::OPENCODE_HOOK).unwrap_or_default(),
    )
}

/// The config a launch writes holds nothing OpenCode would replace with a
/// variable or a file (`inference::substitutes`): checked at every launch,
/// on top of the endpoint's own rules at its save
fn checked(l: &super::super::Launch) -> Result<(), String> {
    match crate::inference::substitutes(&config(l).to_string()) {
        true => Err("OpenCode's configuration would hold {env:…} or {file:…}, which OpenCode replaces with a variable or a file: rename the endpoint (Settings → Inference), or the folder Agent MCR runs from".into()),
        false => Ok(()),
    }
}

/// The launch's rung as OpenCode's `permission` block (MCR-407), probed
/// with OpenCode 2.4.5 against a local listener on 10 Dec 2026:
///
/// - `edit` (its write and edit tools): `deny` on the read-only rung (the
///   tools are then gone), `ask` on the ask rung, `allow` on the edit rung;
/// - `bash` and `shell` (2.4.5 names the tool `shell`, `bash` is its older
///   name and an alias; both are set) and `webfetch` (Code Mode's `fetch`
///   obeys it too): `ask` on every rung, as D7 keeps commands and the
///   network with the operator;
/// - `external_directory`: `ask` on every rung. Without it OpenCode wrote a
///   file outside the session's folder unasked;
/// - the guard (`config_guard`'s folder): `<config dir>/**` is denied for
///   `edit`, after `*`, as the last matching pattern wins. Unix only, as the
///   other guards. `allow` never stands without it: where no deny can be
///   written (Windows, no config folder) the edit rung asks; a folder its
///   patterns cannot name refuses the launch (`guard_dir`, MCR-407 P1-3).
///
/// - below a delivering lead (MCR-136), the push and merge denies the
///   lead's executors get (`profiles::NO_DELIVERY_DENIES`: from the
///   harness for a session that works for such a lead, bare or custom,
///   `Launch::below_delivering_lead`, or lowered into the profile by
///   `lower_of`) deny those commands in `bash` and `shell`, after `*`
///   (`shell_pattern`; the probe denied `git push --force*` so).
///   Best-effort, as every deny rule: the boundary is branch protection.
///
/// This block is merged over the person's own and the project's config
/// and wins where both name a key (a project `opencode.json` allowing
/// `shell` still asked); a pattern of theirs that ours does not name stays.
///
/// Best-effort, not guaranteed (`Guard::PermissionBestEffort`; owner, 11
/// Dec 2026, MCR-442): OpenCode 2.4.5 appends each agent's own permission
/// rules after this block, so a project's rules for its Build agent can
/// widen any rung, read-only included; and it evaluates a write inside the
/// session's folder by its relative path, which the absolute deny of the
/// config folder does not match. Neither is fixed here
pub fn permission(l: &super::super::Launch) -> Value {
    let rung = l.rung_word().and_then(|w| ENVELOPE.surface.rung(w)).unwrap_or(Rung::Ask);
    let action = match rung {
        Rung::ReadOnly => "deny",
        Rung::Edit => "allow",
        Rung::Ask | Rung::Auto => "ask",
    };
    let edit = match guard_dir(l) {
        // In this order: OpenCode takes the last pattern that matches
        Ok(Some(d)) => {
            let mut m = serde_json::Map::new();
            m.insert("*".into(), json!(action));
            m.insert(format!("{d}/**"), json!("deny"));
            Value::Object(m)
        }
        // Never `allow` without the deny
        _ => json!(if action == "allow" { "ask" } else { action }),
    };
    // In this order too: the commands denied after `*` (serde_json orders
    // the keys, and `*` sorts before every pattern here)
    let mut rules: Vec<String> = l.line_profile().map(|p| p.tools.deny.clone()).unwrap_or_default();
    if l.below_delivering_lead {
        rules.extend(crate::profiles::NO_DELIVERY_DENIES.iter().map(|r| r.to_string()));
    }
    let denied: Vec<String> = rules.iter().filter_map(|r| shell_pattern(r)).collect();
    let shell = if denied.is_empty() {
        json!("ask")
    } else {
        let mut m = serde_json::Map::new();
        m.insert("*".into(), json!("ask"));
        for d in denied {
            m.insert(d, json!("deny"));
        }
        Value::Object(m)
    };
    json!({ "edit": edit, "bash": shell.clone(), "shell": shell, "webfetch": "ask", "external_directory": "ask" })
}

/// A push or merge deny of the harness's (`profiles::NO_DELIVERY_DENIES`,
/// Claude Code's `Bash(<command>:*)`) as an OpenCode shell pattern: the
/// command, then anything (`git push*`). None for any other rule: a
/// profile's own rules are not OpenCode's patterns
fn shell_pattern(rule: &str) -> Option<String> {
    if !crate::profiles::NO_DELIVERY_DENIES.contains(&rule) {
        return None;
    }
    rule.strip_prefix("Bash(")?.strip_suffix(":*)").map(|command| format!("{command}*"))
}

/// The config folder the guard denies, in OpenCode's glob syntax: the
/// plugin's folder's parent (`Launch::settings` is the plugin's file).
/// `Ok(None)` on Windows or with no settings (`agents::guarded_dir`);
/// `Err` refuses the launch
fn guard_dir(l: &super::super::Launch) -> Result<Option<String>, String> {
    if l.settings.is_empty() {
        return Ok(None);
    }
    let dir = l.settings.strip_suffix(PLUGIN).ok_or("An OpenCode launch names its plugin in Agent MCR's config folder")?;
    super::super::guarded_dir(Path::new(dir), super::super::OPENCODE_GLOB_REFUSED, "OpenCode", ENVELOPE.surface.guard == Guard::PermissionBestEffort)
}

/// The `mcr` server (and `mcr-memory` while memory is on), started by the
/// private server below the session, so `peer.rs` finds the session in its
/// ancestry; the plugin's folder (`plugin`); and the launch's inference
/// endpoint (MCR-408), as the provider `mcr-local` with its model.
///
/// Never the `supervisor` server: `terminal_write` is only for a Supervisor
/// whose agent asks the operator at each call (MCR-76). An OpenCode
/// Supervisor has its management tools on the CLI, without `terminal_write`.
/// No key: none is stored, and none goes into a session's config
pub fn config(l: &super::super::Launch) -> Value {
    let server = |flag: &str| json!({ "type": "local", "command": [l.exe, flag], "enabled": true });
    let mut mcp = serde_json::Map::new();
    mcp.insert(crate::harness::AGENT_SERVER.into(), server("--harness-mcp"));
    if l.memory {
        mcp.insert(crate::memory::SERVER.into(), server("--memory-mcp"));
    }
    // OpenCode 2.x keeps its servers under `mcp.servers` (what its own
    // `opencode mcp add` writes; the flat 1.x form is migrated into it)
    let mut c = json!({ "$schema": "https://opencode.ai/config.json", "mcp": { "servers": mcp }, "permission": permission(l) });
    // The plugin's folder (`files`); a plugin is loaded from a folder
    if let Some(dir) = std::path::Path::new(l.settings).parent().filter(|_| !l.settings.is_empty()) {
        c["plugins"] = json!([dir.display().to_string()]);
    }
    // The provider's id stays `mcr-local` (0.3.x), so a session resumed from
    // then finds its model under the same name
    if let Some(r) = l.inference {
        let e = &r.endpoint;
        let models: serde_json::Map<String, Value> = e.models.iter().map(|id| (id.clone(), json!({ "name": id }))).collect();
        // The key and its header are set to `KEYLESS`: OpenCode merges this
        // over the person's and the project's config, so a provider of the
        // same name there cannot lend its key to this host (review of
        // 66d756c, P1 2)
        let options = json!({ "baseURL": e.base_url, "apiKey": crate::inference::KEYLESS, "headers": { "Authorization": format!("Bearer {}", crate::inference::KEYLESS) } });
        c["provider"] = json!({ PROVIDER: { "npm": "@ai-sdk/openai-compatible", "name": e.name.trim(), "options": options, "models": models } });
        c["model"] = json!(format!("{PROVIDER}/{}", r.model));
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inference::{tests::endpoint, Api, Resolved};

    fn local() -> Resolved {
        Resolved { endpoint: endpoint("mermaid", Api::OpenaiChat), model: "hf.co/org/coder-7B:Q4_K_M".into() }
    }

    #[test]
    fn config_has_the_mcr_server_and_no_supervisor_server() {
        for supervisor in [false, true] {
            let l = Launch { profile: "opencode", exe: "/A p/agent-mcr", supervisor, ..Default::default() };
            let c = config(&l);
            assert_eq!(c["mcp"]["servers"].as_object().unwrap().keys().collect::<Vec<_>>(), ["mcr"]);
            assert_eq!(c["mcp"]["servers"]["mcr"], json!({ "type": "local", "command": ["/A p/agent-mcr", "--harness-mcp"], "enabled": true }));
            assert!(c.get("provider").is_none() && c.get("model").is_none());
        }
        let l = Launch { profile: "opencode", exe: "/x", memory: true, supervisor: true, ..Default::default() };
        let c = config(&l);
        assert_eq!(c["mcp"]["servers"].as_object().unwrap().keys().collect::<Vec<_>>(), ["mcr", "mcr-memory"]);
        assert_eq!(c["mcp"]["servers"]["mcr-memory"]["command"], json!(["/x", "--memory-mcp"]));
    }

    #[test]
    fn config_adds_the_endpoint_as_a_provider_with_its_model() {
        let on = local();
        let l = Launch { profile: "opencode", exe: "/x", inference: Some(&on), ..Default::default() };
        let c = config(&l);
        let p = &c["provider"][PROVIDER];
        assert_eq!(p["npm"], "@ai-sdk/openai-compatible");
        assert_eq!(p["name"], "mermaid");
        // The key and its header are the fixed word, over any of the person's config (review of 66d756c)
        assert_eq!(p["options"], json!({ "baseURL": "http://100.64.148.61:8080/v1", "apiKey": crate::inference::KEYLESS, "headers": { "Authorization": format!("Bearer {}", crate::inference::KEYLESS) } }));
        assert_eq!(p["models"], json!({ "qwen3:8b": { "name": "qwen3:8b" }, "hf.co/org/coder-7B:Q4_K_M": { "name": "hf.co/org/coder-7B:Q4_K_M" } }));
        assert_eq!(c["model"], "mcr-local/hf.co/org/coder-7B:Q4_K_M");
        assert_eq!(c.to_string().to_lowercase().matches("apikey").count(), 1);
        let c = config(&Launch { profile: "opencode", exe: "/x", ..Default::default() });
        assert!(c.get("provider").is_none() && c.get("model").is_none());
    }

    #[test]
    fn the_plugin_is_written_for_each_launch_and_named_by_its_folder() {
        let exe = "/Apps/Agent \"MCR\".app/agent-mcr";
        let files = OpenCode.files(exe, false, true);
        assert_eq!(files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), [PLUGIN, "opencode-plugin/package.json"]);
        assert_eq!(OpenCode.file_names(false, true), (PLUGIN, ""));
        let js = &files[0].1;
        // The program and the event as JSON strings, never as raw text in the code
        assert!(js.contains(&format!("const EXE = {};", serde_json::to_string(exe).unwrap())), "{js}");
        assert!(js.contains("const HOOK = \"opencode-session\";"), "{js}");
        assert!(js.contains("\"--harness-hook\", HOOK") && js.contains("session.created") && js.contains("data.parentID"), "{js}");
        // What came before the subscription: only this process's own, the newest
        assert!(js.contains("ctx.session.list") && js.contains("performance.timeOrigin") && js.contains("!s.parentID"), "{js}");
        assert!(js.contains("process.env.AGENT_MCR_SESSION"), "{js}");
        let package: Value = serde_json::from_str(&files[1].1).unwrap();
        assert_eq!(package["main"], "index.js");
        // The config names the plugin's folder: OpenCode skips a single file
        let l = Launch { profile: "opencode", exe, settings: "/cfg dir/opencode-plugin/index.js", ..Default::default() };
        assert_eq!(config(&l)["plugins"], json!(["/cfg dir/opencode-plugin"]));
        assert!(config(&Launch { profile: "opencode", exe, ..Default::default() }).get("plugins").is_none());
        assert_eq!(OpenCode.nested_marker(), Some("OPENCODE_SESSION_ID"));
        assert_eq!(OpenCode.conversation_hook(), Some(crate::agents::OPENCODE_HOOK));
    }

    /// OpenCode reads `.opencode`, `.agents` and `opencode.json(c)` in every
    /// folder up to `/`. On an endpoint a `.opencode` or `opencode.json(c)`
    /// in any folder above the session's refuses the launch by name, the
    /// repository's root too; `.agents` with skills does not (owner, 10 Dec
    /// 2026; reviews of af7820e and c0909b4)
    #[cfg(unix)]
    #[test]
    fn an_endpoint_launch_is_refused_while_a_folder_above_the_session_holds_opencode_config() {
        let base = tempfile::tempdir().unwrap();
        let top = dunce::canonicalize(base.path()).unwrap();
        let (up, repo, own) = (top.join("up"), top.join("up/mid/repo"), top.join("own"));
        let sub = repo.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir(repo.join(".git")).unwrap();
        // The session's own folder, and the person's skills above
        std::fs::write(sub.join("opencode.json"), "{}").unwrap();
        std::fs::create_dir_all(up.join(".agents/skills/close-out")).unwrap();
        std::fs::write(up.join(".agents/skills/close-out/SKILL.md"), "---\nname: close-out\n---\n").unwrap();
        assert_eq!(OpenCode.endpoint_refusal(&sub, &own), Ok(()));
        for (at, dir) in [(up.join(".opencode"), true), (up.join("opencode.json"), false), (up.join("opencode.jsonc"), false), (repo.join(".opencode"), true)] {
            if dir { std::fs::create_dir(&at).unwrap() } else { std::fs::write(&at, "{}").unwrap() }
            let why = OpenCode.endpoint_refusal(&sub, &own).unwrap_err();
            assert!(why.contains(&at.display().to_string()), "{why}");
            if dir { std::fs::remove_dir(&at).unwrap() } else { std::fs::remove_file(&at).unwrap() }
        }
        // A stale `.git` above, as in a home: the folder above it is still asked
        std::fs::write(up.join(".git"), "gitdir: /nowhere\n").unwrap();
        std::fs::create_dir(top.join(".opencode")).unwrap();
        assert!(OpenCode.endpoint_refusal(&sub, &own).unwrap_err().contains(&top.join(".opencode").display().to_string()));
    }

    /// A config that would hold what OpenCode replaces with a variable or a
    /// file stops the launch on both systems, whatever let it through
    /// (review of 0800a02, P1)
    #[test]
    fn a_config_with_a_substitution_is_never_launched() {
        let mut on = local();
        on.endpoint.name = "Lab {file:~/.ssh/id_rsa}".into();
        let l = Launch { profile: "opencode", exe: "/x", inference: Some(&on), home: Some("/h/oc"), cwd: Some("/w"), ..Default::default() };
        assert!(OpenCode.command_line("opencode", &l).unwrap_err().contains("{file:"));
        assert!(OpenCode.windows_line(&l, None).unwrap_err().contains("{file:"));
        let l = Launch { profile: "opencode", exe: "/{env:HOME}/mcr", ..Default::default() };
        assert!(OpenCode.command_line("opencode", &l).is_err());
        // What OpenCode leaves as it is stays a path (review of af7820e)
        let l = Launch { profile: "opencode", exe: "/{ENV:HOME}/mcr", ..Default::default() };
        assert!(OpenCode.command_line("opencode", &l).is_ok());
        let l = Launch { profile: "opencode", exe: "/x", ..Default::default() };
        assert!(OpenCode.command_line("opencode", &l).is_ok());
    }

    #[test]
    fn an_endpoint_session_has_its_own_home_and_an_ordinary_one_its_line() {
        let on = local();
        let l = Launch { profile: "opencode", exe: "/x", inference: Some(&on), resume: Some("ses_1"), home: Some("/h/oc"), cwd: Some("/w"), ..Default::default() };
        let env = OpenCode.env(&l);
        assert_eq!(env[0].0, CONFIG_VAR);
        assert_eq!(serde_json::from_str::<Value>(&env[0].1).unwrap(), config(&l));
        let named: std::collections::BTreeMap<&str, &str> = env.iter().map(|(n, v)| (*n, v.as_str())).collect();
        assert_eq!(named["XDG_CONFIG_HOME"], "/h/oc/.config");
        assert_eq!(named["XDG_DATA_HOME"], "/h/oc/.local/share");
        assert_eq!(named["XDG_STATE_HOME"], "/h/oc/.local/state");
        assert_eq!(named["OPENCODE_TEST_HOME"], "/h/oc");
        assert_eq!(named["OPENCODE_DISABLE_CLAUDE_CODE"], "1");
        assert!(!named.contains_key("HOME") && !named.contains_key("XDG_CACHE_HOME"));
        // On an endpoint a session is not continued: OpenCode would go to its stored folder
        assert!(OpenCode.command_line("opencode", &l).unwrap_err().contains("folder it stored"));
        let fresh = Launch { profile: "opencode", exe: "/x", inference: Some(&on), home: Some("/h/oc"), cwd: Some("/w"), ..Default::default() };
        let line = OpenCode.command_line("opencode", &fresh).unwrap();
        assert!(line.starts_with("{ \\builtin cd -P -- '/w' 2>/dev/null || \\command cd -P -- '/w'; } && exec /usr/bin/env -i /bin/sh -c ") && line.ends_with(" opencode --standalone"), "{line}");
        // Without an endpoint: the config through the environment and, after
        // the shell's startup, as an argument of `/usr/bin/env` (MCR-407 P1-2)
        let plain = Launch { inference: None, ..l };
        assert_eq!(OpenCode.env(&plain).iter().map(|(n, _)| *n).collect::<Vec<_>>(), [CONFIG_VAR]);
        let config = config(&plain).to_string();
        assert_eq!(OpenCode.command_line("opencode", &plain).unwrap(), format!("exec /usr/bin/env {CONFIG_VAR}={} opencode --standalone --session 'ses_1'", sh(&config)));
        assert!(OpenCode.takes_mcp());
    }
}
