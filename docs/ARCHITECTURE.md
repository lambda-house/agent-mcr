# Agent MCR: architecture by module

This index and the files in `docs/architecture/` are for what the code cannot say about a module: its decisions and their reasons, the rules that must hold, what was tried and failed, facts about other programs, and known limits ([MCR-509](https://teob.atlassian.net/browse/MCR-509)). The last commit with the whole text in one file is `7b300b9` (`git show 7b300b9:docs/ARCHITECTURE.md`).

How to use it: read the index, then only the file for the code you touch. A change updates that file, in the same pull request, only when it changes a decision, a rule or a known limit; an ordinary fix adds nothing. Where a change makes a sentence false, delete the sentence, or correct it if it states a rule. A test holds each file to a size limit. Edge cases belong in tests, and history in commits and Jira. The overview for newcomers is `ARCHITECTURE.md` at the root; the harness design and its signed decisions are `docs/AGENT_HARNESS_DESIGN.md`.

## Architecture

- [rules.md](architecture/rules.md): The rules that cross modules, each with its source, the code that enforces it and its tests (MCR-861)
- [build.md](architecture/build.md): The commands; the signed, notarized and release builds; the profiling build
- [frontend.md](architecture/frontend.md): Frontend (`src/`): stores, components, commands, Markdown processing; Shared packages (`packages/`)
- [runtime-plugins.md](architecture/runtime-plugins.md): Runtime UI plugins & hot reload (`MCR-596`): consent and approval per plugin, import map shims, `@agent-mcr/host` v0, loader, watcher, dev workflow
- [shipped-plugins.md](architecture/shipped-plugins.md): Plugins that come with the app (`MCR-686`): why no approval, how the person's copy replaces one, the former id `rex-mode`
- [terminal-font.md](architecture/terminal-font.md): Terminal font and size (`terminalFont.ts`, `fonts.rs`): the list, how a font is measured, known limits
- [backend.md](architecture/backend.md): Backend (`src-tauri/`): the Tauri commands, the allowlist of paths
- [sessions-workspace.md](architecture/sessions-workspace.md): Sessions workspace: the main window's views, the Journal (Past), panes
- [session-analysis.md](architecture/session-analysis.md): Session analysis MCP: index scans, transcript identity, the query layer, the grant and the bridge

### Agent harness (docs/AGENT_HARNESS_DESIGN.md)

- [Runner loss measurement](MCR-231-runner-loss.md) covers the isolated baseline and the macOS checklist.
- [runner.md](architecture/runner.md): Background units, the runner and its protocol; Socket callers (`peer.rs`); Program status (`program.rs`, OSC 7501)
- [consent.md](architecture/consent.md): Background consent and upgrades; The welcome card; the agent check and install panel (`agent_check.rs`, `agent_install.rs`, MCR-281); the in-app update (`update.rs`, MCR-401)
- [features.md](architecture/features.md): Feature channels (`features.rs`); Update history
- [harness-service.md](architecture/harness-service.md): The harness service (`harness.rs`): hooks and reading the terminal; a session's conversation (MCR-179); the state file and session ends (MCR-99, MCR-75); facts about the agents
- [units.md](architecture/units.md): Feature Delivery runs (`harness/unit_runtime.rs`): consent and history, the `unit` tool, delivery by the lead, recorded verdicts (MCR-666)
- [watchdog.md](architecture/watchdog.md): Watchdog (D20, `tracker/watchdog.rs`, `harness_watch.rs`): the flags on a session that looks stuck, who is told, what it never does
- [delivery.md](architecture/delivery.md): How a notice or a task's text is typed once: the attempt in the state file, ends that are not known, unread messages
- [typing-holds.md](architecture/typing-holds.md): When nothing is typed into a session: the operator's unsent line (`held`, drafts); which key answers a question (MCR-375); the proof of Codex's empty box (MCR-355)
- [auto-mode.md](architecture/auto-mode.md): Auto-mode roots (MCR-152, MCR-162): `auto-mode.json`, Codex approval review under a root; Codex sockets (`codex_sockets.rs`)
- [auto-roots.md](architecture/auto-roots.md): Settings → Auto mode (`auto_roots.rs`, MCR-703): the list, the native question and the one write of `auto-mode.json`
- [plan-first.md](architecture/plan-first.md): Plan first (MCR-318): who starts in plan mode, the plan in Reports
- [agent-contract.md](architecture/agent-contract.md): The agent contract (`envelope.rs`, MCR-404): what each agent declares, the permission ladder, what a launch checks, deadlines of connects
- [inference.md](architecture/inference.md): Inference endpoints (`inference.rs`, MCR-408): `inference.json`, isolated launches, the config home
- [qwen.md](architecture/qwen.md): Qwen Code (MCR-285): the third agent adapter
- [antigravity.md](architecture/antigravity.md): Antigravity (MCR-319): `agy`, its hooks and its screens
- [opencode.md](architecture/opencode.md): OpenCode's conversation and usage: its plugin, what its hook carries, where the figures come from
- [tools.md](architecture/tools.md): Tools between sessions (`mcr`): callers, reports and notes, `ask` and `listen`, agent adapters and typing; the Live list and terminals; the Profile and Changes panes; Supervision overview (MCR-72); Message loops: pair limit and hop count (MCR-296)
- [sequence-numbers.md](architecture/sequence-numbers.md): State sequence numbers (MCR-293, `harness_seq.rs`): entries and sources, durability, the consumer's rules, invariants, what is not covered (N1 to N21)
- [tracker.md](architecture/tracker.md): Session tracker (D20, `tracker/`, `harness_tracks.rs`): one journal per top-level session, facts and their numbers, the start, the engine
- [context.md](architecture/context.md): Context figures (MCR-149, `transcript_stats.rs`)
- [profiles.md](architecture/profiles.md): Agent profiles (MCR-126): roles in `roles.yaml` (MCR-400), launch by profile
- [cockpit.md](architecture/cockpit.md): Cockpit (`cockpit.rs`, MCR-94 to MCR-97, MCR-103, MCR-124); Copy as task (MCR-125)
- [reference-links.md](architecture/reference-links.md): Reference links (`reference_links.rs`, MCR-455)
- [supervisors.md](architecture/supervisors.md): Supervisors, executors and managed worktrees (D15, MCR-41, MCR-174)
- [slack.md](architecture/slack.md): Slack connector (`slack.rs`, D14)
- [memory.md](architecture/memory.md): Memory server (`memory.rs`, D16)
- [memory-guide.md](architecture/memory-guide.md): What agents are told about shared memory, and their own notes off (MCR-783)
- [work.md](architecture/work.md): Work pane (`work.rs`, MCR-426); Refs and recorded work calls (`refs.rs`, `observed.rs`, MCR-427)
- [banner-hold.md](architecture/banner-hold.md): Banner hold (MCR-180): what ends the hold after a click on a macOS banner

## Module map

Moved from `CLAUDE.md` (MCR-268, round 5). The stack and `upstream` are in Project Overview.

- `src-tauri/src/`: `main.rs` (commands, access), `runner.rs` (PTYs), `harness.rs` (service), `agents.rs` (adapters), `profiles.rs`, `cockpit.rs`, `memory.rs`, `work.rs` (the Work pane's reads), `fonts.rs` (the installed monospaced fonts), `refs.rs` (the ref grammar), `observed.rs` (the passthrough's record of work calls), `slack.rs`, `banner.rs`.
- `src/`: `components/` (`LiveWorkspace`, `TerminalPane`), `utils/harness.ts` (IPC), `utils/commands.ts` (every command and shortcut; `run` safe when `enabled` is false).

## Project Overview

Agent MCR (Agent Mission Control Room) is a local harness for coding-agent sessions, built on MDViewer. The harness architecture, its signed decisions and the delivery sequence are in `docs/AGENT_HARNESS_DESIGN.md`. Read it before changing harness code. `upstream` is `lambda-house/mdviewer-mj`; viewer fixes are merged from there, and the shared frontend packages in `packages/` come from there by `git subtree` (see [Shared packages](architecture/frontend.md#shared-packages-packages)).

The main window (Tauri 2.0, React 19, TypeScript) is one surface, Sessions, with these built-in views in the top bar: Live (hosted terminals), Past (the Journal: search in the index of past sessions; view id `history`) Units (Experimental, Claude Feature Delivery) and Integrations (Slack's panels for now, Preview; view id `slack`). There is no Documents/Sessions switch and no Board view (Reports, Bulletin board and Work open in Live's panes). The agents' Markdown (instructions, rules, memory, plans, skills, agents and commands) is shown per session: the Memory pane beside a session's terminal (its own button, next to Changes) has the documents of that session's folder and the folders below it, then the agents' own (under `~/.claude`, `~/.codex`, `~/.gemini`), rendered by the reader (Shiki, Mermaid, "changed since you read it"), read only. Reading them is a grant turned on there or in Settings → Session access, and turned off in Settings → Session access. The main window opens no document: the document commands do nothing there, and the reader's saved tabs stay saved, unopened. A memory reader window is still the Documents surface with its one document. The general file tree, text search across folders, history, saved workspaces, Open File/Folder, drag and drop and "Open with" are removed: do not bring them back.

## Configuration

UI settings, folders, tabs and workspaces live in localStorage (Zustand persist). The harness's own files (`roles.yaml`, `auto-mode.json`, `inference.json` and others) are described with their modules. The backend's config dir (`config_dir_from` in `main.rs`) also holds `access.json`, `history/history.md`, `read-state/` (agent workspace), and `sessions/index.sqlite` with its SQLite sidecars. Revoking session access clears the SQLite index and disables memory access.

Units stores the checked Claude Feature Delivery YAML and a fresh revision together in `feature-delivery.json`. Only absence selects the shipped preset. Each atomic save changes the revision, even for an identical import. The revision detects ordinary edits but cannot authenticate local files. Native import and export add no file grant. The draft charter has no project or approval and its digest cannot authorize a launch.

## Key Patterns

- React functional components with hooks (no class components except ErrorBoundary)
- CSS custom properties for theming: dark by default, light overrides under `:root[data-theme='light']`; Shiki emits both themes as `--shiki-dark` / `--shiki-light` variables
- Zustand actions return `{ success: boolean; error?: string }` for operations that can fail
- Scroll handlers debounced at 50ms
- Mermaid renders lazily with strict security level
