//! The agent contract's golden record (MCR-405): everything the harness asks
//! of each adapter today — its facts, its launch lines on both systems, its
//! environment and its files — for a fixed set of launches. A refactor of the
//! contract must leave this record unchanged; a change that means to change a
//! launch regenerates it (`AGENT_GOLDEN=update cargo test golden`) and the
//! diff shows exactly what changed, in the same PR.
//!
//! The record is the same on every system the tests run on (MCR-418),
//! through `with_host_os`, so CI's Linux and Windows jobs check it too. A
//! Unix line is rendered as on macOS (Codex's socket profile is passed there
//! only, MCR-162), and as on Linux where that differs; the Windows lines
//! (`windows_args`) and the `cmd.exe` launch they become
//! (`windows_launch_for`) as on Windows; the files as on both macOS and
//! Windows (the hook commands' quoting). Line ends are compared without
//! `\r`, as a Windows checkout may add them.

use super::*;
use std::fmt::Write as _;

const GOLDEN: &str = include_str!("golden.txt");
const ID: &str = "11111111-2222-3333-4444-555555555555";
/// The new conversation of a fork
const FORK_ID: &str = "66666666-7777-4888-9999-aaaaaaaaaaaa";

/// FNV-1a: a stable digest of a file the launch writes, so the record stays
/// small and still shows which file changed
fn digest(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{} bytes, fnv {h:016x}", text.len())
}

/// The long fixed texts every launch carries, by name
fn short(text: String) -> String {
    text.replace(PEER_NOTE, "<PEER_NOTE>")
        .replace(&PEER_NOTE.replace('\'', "'\\''"), "<PEER_NOTE>")
        .replace(crate::memory::LAUNCH_NOTE, "<MEMORY_NOTE>")
        .replace(QWEN_REPORTING, "<QWEN_REPORTING>")
        .replace(&crate::memory::GUIDE.replace('\n', " "), "<MEMORY_GUIDE>")
}

fn interrupt(i: Interrupt) -> String {
    match i {
        Interrupt::Key(k) => format!("key {k:?}"),
        Interrupt::Signal(s) => format!("signal {s}"),
    }
}

fn facts(out: &mut String, a: &dyn Adapter) {
    let p = a.profile();
    let e = a.expresses();
    let _ = writeln!(out, "profile: id={} label={:?} command={:?} can_supervise={} task_tracking={} plan_first={}", p.id, p.label, p.command, p.can_supervise, p.task_tracking, p.plan_first);
    let _ = writeln!(
        out,
        "signals: is_agent={} plain_terminal={} names_conversation={} reports_from_start={} silent_until_first_turn={} detects_prompt={} sees_prompt={} shows_empty_input_box={} faint_placeholder={} child_dialogs_outlive_turn={} hook_adds_context={}",
        a.is_agent(),
        a.is_plain_terminal(),
        a.names_conversation(),
        a.reports_from_start(),
        a.silent_until_first_turn(),
        a.detects_prompt(),
        a.sees_prompt(),
        a.shows_empty_input_box(),
        a.faint_placeholder(),
        a.child_dialogs_outlive_turn(),
        a.hook_adds_context()
    );
    let _ = writeln!(
        out,
        "intake: takes_mcp={} takes_note={} nested_marker={:?} conversation_hook={:?} title_prefix={:?} file_names={:?}/{:?}",
        a.takes_mcp(),
        a.takes_note(Path::new("/nonexistent-home")),
        a.nested_marker(),
        a.conversation_hook(),
        a.title_prefix(),
        a.file_names(false, true),
        a.file_names(true, false)
    );
    let s = a.envelope().surface;
    let _ = writeln!(
        out,
        "permissions: asks_before_terminal_write={} private_tmpdir={} expresses: model={} fallback={} efforts={:?} plan_first={}",
        a.asks_before_terminal_write(),
        a.private_tmpdir(),
        e.model,
        e.fallback_model,
        e.efforts,
        e.plan_first
    );
    let _ = writeln!(
        out,
        "ladder: rungs={:?} bare={:?} mode_optional={} tools={:?} mcp_preapprove={} guard={:?} sandbox={} promotes_under_root={:?} under_root={:?}",
        s.rungs, s.bare, s.mode_optional, s.tools, s.mcp_preapprove, s.guard, s.sandbox, s.promotes_under_root, s.under_root
    );
    let _ = writeln!(
        out,
        "history: records={:?} transcripts={:?} interrupt={} working={} idle={} level={:?}",
        a.records(),
        a.transcripts(),
        interrupt(a.envelope().stop.idle),
        interrupt(a.interrupt_in("working")),
        interrupt(a.interrupt_in("idle")),
        crate::profiles::level(a)
    );
}

/// The config directory the record's files are in, absolute as the service's
/// is: a guard drawn from it (`config_guard`) shows in the record
const CONFIG_DIR: &str = "/cfg";

/// One launch. Its files are those its own switches select, joined to the
/// config directory, as the harness selects them (review of caf187c, P2 1;
/// review of bb7a398, P2 1). The Unix line is rendered as on macOS, and as on
/// Linux where that differs; the Windows lines as on Windows
fn launch(out: &mut String, name: &str, l: &Launch) {
    let (settings, mcp) = adapter(l.profile).file_names(l.supervisor, l.memory);
    let (settings, mcp) = (format!("{CONFIG_DIR}/{settings}"), format!("{CONFIG_DIR}/{mcp}"));
    let l = &Launch { settings: &settings, mcp: &mcp, ..*l };
    let _ = writeln!(out, "  [{name}]");
    let unix = launch_line(l).map(|line| short(line.text()));
    let _ = writeln!(out, "    unix: {unix:?}");
    let linux = with_host_os("linux", || launch_line(l).map(|line| short(line.text())));
    if linux != unix {
        let _ = writeln!(out, "    linux: {linux:?}");
    }
    with_host_os("windows", || {
        let _ = writeln!(out, "    windows: {:?}", windows_args(l).map(|w| w.into_iter().map(short).collect::<Vec<_>>()));
        let _ = writeln!(out, "    cmd: {:?}", crate::harness::windows_launch_for(l).map(|(argv, env)| (argv, env.into_iter().map(|(k, v)| short(format!("{k}={v}"))).collect::<Vec<_>>())));
    });
    let env: Vec<_> = adapter(l.profile).env(l).into_iter().map(|(k, v)| short(format!("{k}={v}"))).collect();
    let _ = writeln!(out, "    env: {env:?}");
    let _ = writeln!(out, "    mode: macos={:?} linux={:?}", l.effective_mode_on(&[], "macos"), l.effective_mode_on(&[], "linux"));
}

fn record() -> String {
    let roles = crate::roles::parse(crate::roles::SEED).expect("seed roles");
    let (seed, faults) = crate::roles::expand_all(&roles);
    assert!(faults.is_empty(), "{faults:?}");
    // An endpoint of each API an adapter speaks (MCR-408)
    // The endpoint's own home (`harness::endpoint_home`)
    const HOME: &str = "/cfg/endpoint-homes/agent-local";
    /// An endpoint session's checked folder, entered before `env -i`
    const CWD: &str = "/work/my repo";
    let endpoint = |api: crate::inference::Api| crate::inference::Resolved {
        endpoint: crate::inference::Endpoint { id: "local".into(), name: "Local".into(), base_url: if api == crate::inference::Api::AnthropicMessages { "http://127.0.0.1:11434" } else { "http://127.0.0.1:11434/v1" }.into(), api, models: vec!["qwen3:8b".into(), "org/coder@q4".into()], default_model: Some("qwen3:8b".into()), keyed: false },
        model: "qwen3:8b".into(),
    };
    let mut out = String::new();
    for a in adapters() {
        let id = a.id();
        let _ = writeln!(out, "== {id}");
        facts(&mut out, a);
        for os in ["macos", "windows"] {
            for (sup, mem) in [(false, false), (false, true), (true, false), (true, true)] {
                for (path, text) in with_host_os(os, || a.files("/x/mcr", sup, mem)) {
                    let _ = writeln!(out, "  file {os} sup={sup} mem={mem} {path}: {}", digest(&text));
                }
            }
        }
        let (settings, mcp) = a.file_names(false, true);
        let base = Launch {
            profile: id,
            exe: "/x/mcr",
            settings,
            mcp,
            plugin: "/cfg/claude-plugin",
            note: true,
            memory: true,
            agent_session: Some(ID),
            task: Some("fix 'quoted' input"),
            ..Default::default()
        };
        launch(&mut out, "bare", &base);
        launch(&mut out, "no task, no note, memory off", &Launch { task: None, note: false, memory: false, ..base });
        launch(&mut out, "resume", &Launch { resume: Some(ID), agent_session: None, ..base });
        // A copy of the conversation under the harness's new id (MCR-125 S1): refused where the envelope has no fork
        launch(&mut out, "fork", &Launch { resume: Some(ID), fork: true, agent_session: Some(FORK_ID), ..base });
        launch(&mut out, "supervisor", &Launch { supervisor: true, ..base });
        launch(&mut out, "own hooks", &Launch { own_hooks: true, ..base });
        launch(&mut out, "plan first", &Launch { plan_first: true, ..base });
        let codex_review = base.codex_could_auto_review().then_some(Ok(()));
        launch(&mut out, "root", &Launch { auto_root: Some("~/work"), codex_socket_granted: true, codex_review, cwd: Some(CWD), ..base });
        if !a.envelope().surface.promotes_under_root.is_empty() {
            launch(&mut out, "root, allowed server", &Launch { auto_root: Some("~/work"), allowed_servers: &["atlassian".into()], ..base });
        }
        launch(&mut out, "root, ports", &Launch { auto_root: Some("~/work"), codex_socket_granted: true, codex_ports: true, ..base });
        launch(&mut out, "root, sockets refused", &Launch { auto_root: Some("~/work"), sockets_refused: Some("refused"), network_off_checked: true, ..base });
        launch(&mut out, "tmpdir", &Launch { tmpdir: Some("/tmp/mcr-s"), ..base });
        for api in a.envelope().inference {
            let r = endpoint(*api);
            launch(&mut out, &format!("endpoint {}", api.as_str()), &Launch { inference: Some(&r), home: Some(HOME), cwd: Some(CWD), ..base });
            // A role that names the endpoint and one of its models
            // The bare profile where the seed has no role for the agent (Qwen Code,
            // OpenCode, MCR-407); for an agent with no bare profile either, Claude's
            // given to it: only its endpoint and model differ in such a launch
            let role = seed.iter().find(|p| p.adapter == id && p.role != crate::profiles::Role::Supervisor).cloned()
                .or_else(|| crate::profiles::bare(id).map(|b| b.profile))
                .or_else(|| crate::profiles::bare("claude").map(|b| crate::profiles::AgentProfile { id: format!("custom@{id}"), adapter: id.into(), permissions: crate::profiles::Permissions { mode: None, ..b.profile.permissions.clone() }, ..b.profile }));
            if let Some(mut p) = role {
                p.inference = crate::profiles::Inference { endpoint: Some("local".into()), model: Some("org/coder@q4".into()), ..Default::default() };
                let r = crate::inference::Resolved { model: "org/coder@q4".into(), ..endpoint(*api) };
                launch(&mut out, &format!("endpoint {} in {}", api.as_str(), p.id), &Launch { agent: Some(&p), inference: Some(&r), home: Some(HOME), cwd: Some(CWD), ..base });
            }
        }
        if let Some(b) = crate::profiles::bare(id) {
            launch(&mut out, &b.profile.id, &Launch { agent: Some(&b.profile), ..base });
        }
        for p in seed.iter().filter(|p| p.adapter == id) {
            let supervisor = p.role == crate::profiles::Role::Supervisor;
            launch(&mut out, &p.id, &Launch { agent: Some(p), supervisor, ..base });
            launch(&mut out, &format!("{} under root", p.id), &Launch { agent: Some(p), supervisor, auto_root: Some("~/work"), codex_socket_granted: true, ..base });
        }
    }
    out
}

#[test]
fn golden_record_of_every_adapter_is_unchanged() {
    let now = with_host_os("macos", record);
    let golden = GOLDEN.replace("\r\n", "\n");
    let golden = golden.as_str();
    if std::env::var("AGENT_GOLDEN").as_deref() == Ok("update") {
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/agents/golden.txt"), &now).unwrap();
        return;
    }
    if now != golden {
        let first = now.lines().zip(golden.lines()).position(|(a, b)| a != b).unwrap_or_else(|| now.lines().count().min(golden.lines().count()));
        panic!(
            "the agent contract's golden record changed at line {}:\n  now:    {:?}\n  golden: {:?}\nIf the change is meant, run AGENT_GOLDEN=update cargo test golden and commit the diff",
            first + 1,
            now.lines().nth(first),
            golden.lines().nth(first)
        );
    }
}

/// The page's list of agents (`for_page`) as the frontend tests take it,
/// `src/utils/agents.fixture.json`: the tests of the start menus, Welcome and
/// Settings → Agents read the backend's own list, never one of their own
/// (MCR-406). Install state is left out: it is the person's Mac's
#[test]
fn the_frontends_agent_fixture_is_the_page_list() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/utils/agents.fixture.json");
    let mut list = serde_json::Value::Array(for_page());
    for a in list.as_array_mut().unwrap() {
        a["installed"] = serde_json::Value::Null;
        a["version"] = serde_json::Value::Null;
    }
    let now = serde_json::to_string_pretty(&list).unwrap() + "\n";
    if std::env::var("AGENT_GOLDEN").as_deref() == Ok("update") {
        std::fs::write(path, &now).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
    assert!(kept == now, "src/utils/agents.fixture.json is not the page's list: run AGENT_GOLDEN=update cargo test golden and commit the diff");
}
