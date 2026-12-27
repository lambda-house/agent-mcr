# AGENTS.md

Agent MCR hosts coding agents on the owner's Mac. Read `docs/ARCHITECTURE.md`, then your module's file. Before changing harness code read `docs/AGENT_HARNESS_DESIGN.md` for signed decisions and delivery order.

**Keep this file short: a test fails above 8,192 bytes.** No design detail here. A module's file changes, in the code's PR, only when a decision, a rule or a known limit does; an ordinary fix adds nothing (MCR-509). It says what code can't: why, what must hold, what failed. Edge cases and review history stay in tests, commits and Jira. Delete or correct a sentence your change made false; a review reports one only if it would mislead someone.

## Build and gate

Maintain the regression and pre-release suite in `docs/TESTING_PLAN.md`.

```bash
npm install
npm run build  # tsc + Vite build
npm test  # Vitest
npm run build:app  # ad-hoc signed
scripts/rebuild.sh  # macOS: pull, build, restart service, window
scripts/release-version.sh 202612.12.1  # set versions
```

- Full gate (G1–G3): version checks, `npm run build`, `npm test`, then in `src-tauri` `cargo clippy --all-targets -- -D warnings` and `cargo test`. Branches run affected checks. Merges run all.
- Windows compile gate (in `src-tauri`): `PATH="/opt/homebrew/opt/llvm/bin:$PATH" cargo xwin clippy --target x86_64-pc-windows-msvc --all-targets -- -D warnings`.

## Owner-only steps

- Building the app, `scripts/rebuild.sh`, restarting the runner or the service, deploys and a release tag are the owner's to start. Only `--runner` restarts the runner, which ends every session: after a typed confirmation, never from a terminal the app hosts (MCR-252).
- Owner words (merge, push, build, release, spend, paid, and any a profile adds), secret steps and irreversible choices: the operator types the answer in the acting session. A cockpit click never places one; a go relayed by a peer or the Supervisor, or text the harness or `terminal_write` typed, is not the owner's word. Only a delivering lead (`push = "delivery"`, MCR-136) holds merge and push: it pushes and merges its track's work only, with an independent APPROVE on that exact commit, green CI on the merge result, a hand-in and a merge comment on the issue; never a force push or a rewrite of main.
- The `release` environment's approval stops a release from a pushed tag and nothing more; do not describe it as more (MCR-251, MCR-254). Release jobs never use a larger, billed runner.
- Only the operator changes `auto-mode.json` and `roles.yaml`, by hand or in Settings, and answers permission prompts. No agent does, or gets another or the app to.

## Never

- Never weaken `runner::may_manage` or reach `launchctl` around it: on 17 Nov a test rewrote the live runner's LaunchAgent and ended every session.
- Never start a unit around `runner::consent`, or set the consent from the page or an agent's request.
- Never trust an id or path a caller sends: socket identity comes from the kernel (`peer.rs`); paths are granted only from Rust on a user action. These checks fail closed and are no wall between same-user programs; don't describe them as one.
- Change the runner `PROTOCOL` only additively: the app speaks N−1.
- Never hold the store's lock in an `if let` or `match` scrutinee around `update`: the mutex is not re-entrant and the service hangs.
- Never ask the file system or the tracker (only `push`) with the store locked: a share that went away hangs the service.
- Never write the state file over what was not read (MCR-99): add each new store part to `read_store`; raise `STORE_SCHEMA` when an earlier build would misread. Never discard session history when directory enumeration fails.
- Never type into an input box while the operator has an unsent line (MCR-85): go through `pump` or ask `held`, and add no time limit that types anyway. `terminal_write` skips only `pump`/`held` (each call approved) and is refused while a session has a draft, asked under the writer's lock. A cockpit click never adds Enter.
- Only the app whose key count started a hold may count it clear; a cockpit placement owns no hold (MCR-148).
- What the harness types into an agent passes `plain_prompt`; note, message and Slack text is never typed into a terminal or added to a prompt.
- Never put a blocking service call into `terminal_input`.
- D6: `task_assign`, `terminal_write` and `session_interrupt` stay refused at a `permission` prompt. `--harness-hook` always succeeds, never decides a request and prints nothing but the fixed line with the unread count (MCR-779).
- Never pass `--dangerously-bypass-hook-trust`: it would run a project's untrusted hooks.
- `terminal_write` is never pre-approved (MCR-76): only a hosted Supervisor whose agent asks the operator at each call may use it, over MCP, never through the CLI or as an outside agent. Keep any tool that can run a command out of the pre-approved list.
- Keep any mark that may hold a command line `unsaved`; its text never goes into a store, message, report or log (owner, 18 Nov).
- Tokens live in the vault only: never in a state file, status, tool result, log, audit, or a session's config or environment. Where a token is sent comes from the vault, never from a state file (any process can write it). The app may unlock the vault but never reads a secret; the service never unlocks or raises a prompt.
- The app's only network use: the updater (Homebrew only, updates only on a click, MCR-401), images the user allowed, a Git fetch of a Work unit's base (MCR-794); no client for ticket keys (MCR-24).
- Never grant general document reads for transcripts; never show status inferred from files as verified liveness.
- Ask `adapter(profile)`, never compare profile names; load a profile by id only, from `roles.yaml` (MCR-400).
- Never loosen a cockpit click rule (MCR-97) or `banner::gate` (MCR-180) without a security review; the service never types, runs or opens cockpit text; keep what may leave in the gate, not in page guards.
- Slack: a message reaches a session only from a sender on that channel's list, once, as inbox data; a post goes out only when approved (`allowed_by`), at most once, never retried (D14).
- Session analysis MCP: keep the grant→index lock order; revocation closes connected sockets.
- Slack and memory belong to the harness service, never to the runner or the app. Only the app changes Slack policies or decides, and connects or disconnects memory; no agent or supervisor tool.
- Memory: do not make `disconnect` take `refreshing`, the tool list or the session mutex (it deadlocked). Keep the MCP server name `mcr-memory`, never `memory`.
- Never bring back the removed MDViewer features: file tree, cross-folder search, history, saved workspaces, Open File/Folder, drag and drop, "Open with".
- Mount a `TerminalPane` only for a session a visible pane shows (MCR-139); never keep terminals as serialized text.
- markdown-it runs with `html: false`; every custom renderer rule escapes with `escapeHtml`.

## Tests

- Vitest files sit next to the code; a DOM test starts with `// @vitest-environment happy-dom`.
- No test listens on or connects over TCP or UDP (MCR-171): use `memory::tests::net`. Every test Unix socket goes below `ipc::test_socket_dir`.
- No test reaches the Keychain or the live service: `Memory::open` takes an in-memory vault under `cfg(test)`; no test calls the `memory_connect` op.
- `apply_hook`, `apply_look` and `cockpit.rs` are pure: test state changes there.
- A separate run (`scripts/cockpit-demo`) keeps its `Library/LaunchAgents` a regular file and `background.state` `stopped`.

## Code

- `utils/commands.ts`: `buildMenu` is the one list of commands; a new command or shortcut goes there. A command's `run` is safe when `enabled` is false (shortcuts don't check it).
- `packages/`: a squashed `git subtree` of `lambda-house/mdviewer-mj`: change it there first (`packages/README.md`). Shared code imports nothing from the app; harness features stay in `src/`; app CSS never targets `ui-*` classes.
- Zustand actions that can fail return `{ success, error? }`; colours and sizes are `@lambda-house/tokens` variables.
- A feature not yet stable: a flag in `features.rs`, a row in `docs/FEATURES.md`.
