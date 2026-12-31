# Agent MCR features: stage and channel

Every feature Agent MCR has, how far along it is, and which channel offers it. This is the one place a feature's channel is recorded. `src-tauri/src/features.rs` holds the flags, and the design is in `docs/architecture/features.md` → Feature channels.

Review of 10 Dec 2026, against `main` at 0.3.2. The owner decided the model that day:
- a preset chosen on the welcome card, with a switch per feature in Settings → Features;
- an existing install starts on Beta and keeps what it uses;
- flags only, with no separate beta build.

The channel each feature gets below is proposed, and the owner confirms it in review.

## Channels

| Channel | Who gets it | Meaning |
|---|---|---|
| **Stable** | Everyone. No flag. | Built, released, used daily, with no open live check that would change its behaviour. |
| **Beta** | Presets Beta and Experimental, or switched on alone. | Released and working, but a live check is still owed, the decision it rests on is unsigned, or part of it is not built. |
| **Experimental** (`alpha`) | Preset Experimental, or switched on alone. | Early: marked preview, not run live end to end, off by default, or for experts only. |

A flag decides what the app **offers**: menus, tabs, rows and defaults. It never decides what the service **allows**.

Some features change what the service does: memory, Slack, Codex hooks, program status and outside agents. Each of them keeps its own native confirmation. A feature that is **in use** (its own settings have it on) stays on under any preset, and cannot be switched off from Settings → Features.

**Agents are never flags.** The owner's agent-contract decision of 10 Dec 2026 is that every installed agent is offered. An agent carries a channel for its badge only, which `features::agent_channel` reads from its adapter's envelope.

## Stable: the MVP

| Feature | What it does | Since | Notes |
|---|---|---|---|
| Runner and Live | Terminals in their own process that outlive the window; panes, layouts, Back/Forward, the command panel | 0.1, Live layout 0.2.0 | Runner protocol N−1. |
| Harness service and hook state | Working, idle and waiting from each agent's hooks; tasks; attention | 0.2.0 | Performance work in 0.3.0 (MCR-330/333/335). |
| Claude Code, Codex (notify), Terminal | The built-in agents | 0.1 | |
| Background consent and upgrades | Asks before the two background items; Stop everything; restarts the service after an upgrade; asks about the runner | 0.2.0, 0.2.1 | |
| In-app updater | Asks Homebrew once a day; Update now runs `brew upgrade` in a visible terminal | 0.3.1 | Ungated: every later fix arrives through it. Homebrew installs only. |
| Update history | The changelog in Settings → About; what changed after an update; a newer version's notes before updating | 202612.12.1 | Notes come from the tap's local checkout, with no request of the app's own. |
| Welcome card and install panel | First run: agents found, background question, notifications, features preset, first session | 0.2.1, 0.2.3 | |
| Past (journal) and session access | Find and continue earlier conversations, behind one grant | 0.2.0 | Qwen Code and OpenCode coverage in 0.3.0. |
| Changes, Memory | Read-only Git work tree, and the memory notes and agent documents, beside a session | 0.2.0, 0.2.1 | Work-tree picker in 0.3.0. The Memory pane was "Documents" until MCR-462: memory first, by type, also in a work tree. |
| Usage (Claude Code, Codex) | Cost estimate, models, tools, context | 0.2.0 (MCR-149), 0.3.0 | |
| Notifications, banner hold | macOS banners; a click opens the session and holds input | 0.2.0, 0.2.1 | macOS only. |
| Unsent-line hold, Shift+Enter | Nothing is typed over your unsent line | 0.2.0, 0.3.0 | |
| `mcr:` links, Copy as task, tile colours | | 0.2.0, 0.3.0, 0.3.2 | |
| `mcr` peer tools, Reports, Bulletin | Messages, ask with wait, reports, notes | 0.2.0, 0.2.3 | |
| Spatial Grid Mode | All agents and terminals as cards on one grid, grouped by project, in place of the full window (MCR-683, MCR-686) | 202612.26.1 | Built in, off by default, with no flag: switched on in Settings → Plugins. The person's own approved copy replaces it only while Runtime plugins is on. Its live check in the installed app is owed (MCR-417). |
| Security fixes | Codex private `TMPDIR` (MCR-243), Git config hooks off around worktrees (MCR-204) | 0.3.0 | |

## Agents (badge only)

Every agent is on (MCR-406): an installed one is offered, and Settings → Agents lists them all. The badge comes from each adapter's envelope (`Envelope.channel`).

| Agent | Badge | Why |
|---|---|---|
| Claude Code, Codex, Terminal | none (stable) | |
| Qwen Code | Beta | A live run with the real `qwen` is still owed (MCR-286). Open: MCR-303 and MCR-312. Not a Supervisor. |
| OpenCode | Beta | Usage has no cost or context limit, and there is no restart. |
| Antigravity | Beta | Active `agent-mcr` plugin (`agy-hook`), MCP (`mcp(agent-mcr_mcr/*)`), tasks/supervision, screen prompts, History/Usage indexing, and `--settings` config-folder guard (`MCR-319`, `MCR-460`); live end-to-end plugin run in the app and a live check of the guard pending. |
| Pi | Experimental | A terminal (MCR-406): hosted, with no tasks, roles or supervisor seat. |

## Beta

| Feature (flag) | What it covers | Why beta | Gate points |
|---|---|---|---|
| Roles and supervision (`supervision`) | Roles in a folder's + menu, Settings → Roles, Open supervisor, New executor, Connect to supervisor, and managed worktrees, also a session on a branch from the New agent dialog (MCR-233) | D18 (roles.yaml) is unsigned; R2 and R3 are not built; executors were labelled Preview (D15); the New agent dialog's branch has not been run live, and where worktrees go is not yet a setting (MCR-233) | `harness_status` (agent profiles), `SettingsTabs` (Roles tab), `LiveWorkspace` (Supervisor tile, New executor, Connect to supervisor, the New agent dialog's "Work on a branch"), Settings → Harnesses (Supervisor harness). A running Supervisor keeps its tile and Cockpit, and Detach stays. Close session in Live checks the session's managed worktree whatever the flag says, and no other forget removes one: that is the service's, not an offer. |
| Plan first by default (`plan-first`) | A Claude Code session you start by hand starts in plan mode | Its live checks are owed (`docs/architecture/plan-first.md`) | `LiveWorkspace`: the New agent dialog's default, and the + menu and welcome starts. Leads keep `plan_first` from `roles.yaml`. |
| Links for tickets and pull requests (`reference-links`) | Settings → Links: your Jira sites and each folder's projects. `MCR-417`, `#88`, `!42` and a commit hash in a terminal, in a message of the Conversation view (MCR-506), in a cockpit's refs or on a Live row (MCR-457), and an item's Jira key in the Work pane (MCR-25), then open in the browser; `whoami` tells agents the forms (MCR-455) | New; its live check is owed (MCR-417). The Journal part is not built (MCR-458) | Settings → Links. Kept while something is set there. A terminal, the Conversation view, the cockpit, Live rows and the Work pane link what the setting names, whatever the switch says |
| Ask about a selection (`ask-in-session`) | A terminal selection's Ask in a sub-session: a fork of the agent's conversation, or a new session, answers in a pane beside it, listed under the session and not told to it (MCR-125 S1) | New; its live check is owed (MCR-417), Codex's fork most of all | `LiveWorkspace.askSetup`: off, an agent's terminal offers Copy as task only, as before. The service takes `fork` and `quiet` from the operator either way |
| Conversation view (`conversation-view`) | The Terminal/Conversation switch in a Claude Code or Codex session's title: the session's messages in place of its terminal, with a draft to write beside them (MCR-500) | Owner's decision of 16 Dec 2026. Its live check is owed (MCR-502), and the improvements MCR-558 to MCR-562 are parked | LiveWorkspace / LiveSession (`offered`, `enableConversation`). On Stable, the session switch lets you enable Conversation (Beta) for all sessions. The terminal stays visible until you opt in. Switching Conversation off explicitly hides the switch. A draft written in the view is kept while the window is open, and the session's pane says so. |

## Experimental

| Feature (flag) | Why experimental | Gate points |
|---|---|---|
| Agent Units (`work-units`) | Claude Feature Delivery pilot (MCR-501, MCR-482). Local by default. Start the saved unit's lead with one click from a folder's + or New agent in Live, in any folder a session starts in: it says how the unit works and asks for the task, then the tested work is reviewed without a remote or a memory (MCR-669, MCR-670, MCR-676). Or start it from Live's Work pane, from an open work item or, also without a memory, from a Jira issue: a form in three steps shows what the unit works on, what it may do and what the start covers, and one question of the app then asks for the start, with the repository's opt-in and the charter where they are missing (MCR-677, MCR-795). Those two last until you revoke them; the opt-in holds only while the repository, its remote, base, build and CI setting are as they were, the approval only while the charter is too (MCR-797). The start is held to a manifest of what its form showed. An item's title and body are compared as they are read just before the start; a later change is told to the lead and the operator, and holds the merge check until the lead records that it read the new text. A Jira issue is not checked. The form can also hold the scope and the numbered criteria, and the start then covers them; without them the lead records the criteria before the first engineer. Each verdict answers for every criterion, and Unit runs shows both as the members' own word. The run's members can read the manifest (MCR-796). The Supervisor, a lead below it or a session the operator started can prepare that form as a draft, which waits in Needs you and in the Work pane for 7 days and starts nothing (MCR-822). On a branch at a Git checkout's top folder each member works in a worktree of its own; anywhere else all work in the folder itself, one engineer at a time, with a validator that can only read. Git must be installed and answering for any start. Unit runs… in the same menu holds runs and recovery, and takes back a repository's opt-in for Work. The Units tab only configures the unit. Only Work mode delegates push and merge to the lead (MCR-666). No evaluation or deployment. | Settings → Features, Live's + and New agent, the Work pane, member rows, the Units tab in SessionWorkspace and all preset and runtime commands in Rust. Drafts and imports carry no approval. |
| Runtime plugins (`runtime-plugins`) | Plugins run with the app's full access, and no sandbox limits them (MCR-596); a live check of approving, revoking and trusting a source is owed | Settings → Plugins, and `ui_plugins.rs`, which gives the page no plugin code while it is off. On, each plugin still waits for the person's approval of exactly its files, or is the service's build of a source the person trusts (MCR-685) |
| Adding auto-mode roots (`auto-mode-roots`) | Below a root agents work without asking (MCR-703). The native picker and question have not been run in the app | Settings → Auto mode: the add button, on macOS only; and the offer in "N need you". Off, the list and the removal stay |
| Timeline (`track`) | The session tracker's journal on screen (D20, MCR-727). New; its live check is owed (MCR-417) | `LiveWorkspace`: the Timeline button and its side pane. Off, the tracker records all the same, and agents keep `track_read` |
| Memory for agents (`memory`) | D16 is unsigned; no live sign-in run against the real service; whether each agent follows the memory rules is not run live (F20) | Settings → Memories (`App.tsx`). The Live card shows only while memory is on. Live's Work pane needs this and its own flag, `work`. |
| Work pane (`work`) | Shows one work-graph project of memory as a board by state (MCR-426), and changes, environments, pipelines and releases across the connected memory (MCR-798), all read only. Experimental like the memory it reads (owner, 26 Dec 2026, MCR-431) | `WorkPane`: its body and its reads need this and `memory`. It stays in Live's pane menus, as Slack's panes do, and shows an off note with a switch for each of the two that is off. A flag that goes off does not drop the project chosen; a restart of the service does, whatever the flags say |
| Slack (`slack`) | Many paths have not been run live (HD §Slack); gaps MCR-29 to MCR-37 | The Integrations tab (`SessionWorkspace`) is hidden while Slack is off. On Stable the tab requires an explicit Slack opt-in, even with a connected account. For a connected account, choose Show Integrations tab in Settings → Features. Connected accounts remain accessible in Live. A selected Integrations view returns to Live. Slack panes in Live keep their off notice (`SlackPane`). |
| Inference endpoints (`local-model`) | Shared by every agent that speaks their API since MCR-408 (was the 0.3.0 local model server); keyless; live check owed (MCR-417) | Settings → Inference |
| Codex hooks (`codex-hooks`) | Off by default; no effect on Windows | Settings → Harnesses row, kept while the setting is on |
| Program status queries (`program-status`) | Off by default; MCP hint and OSC 133 not built | Settings → Harnesses row, kept while the setting is on |
| Outside supervisors (`outside-agents`) | Gives an outside agent the supervisor tools | Settings → Harnesses row and the setup command, kept while the setting is on |
| Delivering leads (`delivering-lead`) | Pushes and merges without asking; `push.followTags` not covered; Windows enforcement not verified | `harness_status`: roles with `deliversWithoutAsking` leave the + menu |

## Labels only, not flags

- **Auto-mode roots** (`auto-mode.json`): Experimental. A launch uses the file whatever is chosen here, and Settings → Auto mode always lists the roots and removes them. The flag `auto-mode-roots` gates only adding one.
- **Session analysis for agents** (Settings → Session access → Agent access): Beta, because its docs are out of date. Its switch is in the shared journal package, which is changed upstream first.
- **Windows**: Experimental. Not validated on a real Windows machine; unsigned; no notifications, banner hold, updater or Codex hooks.
- **Intel Macs** (universal build, 0.3.2): Beta.

## Built but dormant, or not built

- herdr communication (epic MCR-290):
  - Built: `ask` with wait (MCR-291) and the not-taken mark (MCR-292).
  - Storage only: MCR-293.
  - Not built: requeue (MCR-304), `peer_wait` (MCR-294), push events (MCR-295), and MCR-296 to MCR-299.
- Session tracker (epic MCR-721): the service records each top-level session's lifecycle (MCR-723), its reports, waits and needs (MCR-724), and its messages and tasks (MCR-725). The record itself has no flag; the Timeline pane that shows it does (`track`, MCR-727).
- Roles R2 (each agent's models) and R3 (skills), and flows: designed, not built.
- Agent contract E1–E9 (envelope, settings, permission ladder, inference endpoints, Hermes, Gemini CLI, Copilot CLI): in progress (MCR-405).

## Adding a feature

A user-facing feature that is not stable gets:
- an id and channel in `features.rs` `FEATURES`;
- the same id in `src/utils/features.ts` `FEATURE`;
- a gate at the places that offer it (`useFeature`, `FeatureGate`, or `features::on` in Rust);
- a row here.

When it becomes stable, its entry leaves `FEATURES`, and its changelog heading loses the channel.
