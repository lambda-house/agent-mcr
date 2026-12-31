# Local agent harness: architecture

**Status:** design, revision 5 (2026-11-13); built so far: see "What is built" below. Decisions D1–D15 (D13 replaces D4) and D20 are signed (below). Home: `lambda-house/agent-mcr` (Agent Mission Control Room), a private repository carrying mdviewer-mj's history; viewer fixes merge from `upstream` (`lambda-house/mdviewer-mj`). Derived with the Outside-In method: every mechanism cites the requirement it serves (traceability map at the end).

**Goal.** MDViewer becomes the local harness for a group of coding agents. It runs their terminals and connects them to each other, to infrastructure tools (Atlassian now, TEOB memory later) and to two kinds of supervisor: the human operator in the app, and an external agent that creates sessions and assigns them tasks. It must not depend on any one agent.

## Decisions

| | Decision | Signed |
|---|---|---|
| D1 | Agents survive quitting or updating the app. The part that runs agents is separate from the view and controls | 2026-11-13 |
| D2 | Asynchronous work between agents and supervisors uses MCP's async mechanism: the Tasks extension of revision 2026-07-28 | 2026-11-13 |
| D3 | Atlassian, TEOB memory and other infrastructure tools are MCP servers behind a local gateway (agentgateway). Every hosted agent gets all of them | 2026-11-13 |
| D4 | macOS only for now. Superseded by D13 | 2026-11-13 |
| D5 | A local supervisor gets root access: every internal of the harness, with no separate grant or limits. It's all local | 2026-11-13 |
| D5a | Amends D5 after the security review of 2026-11-15. Root stays, with three limits: an outside agent has the supervisor tools only while the operator's "outside agents" setting is on (default off, native confirmation); `terminal_write` is not pre-approved for the hosted Supervisor, so the operator is asked each time; tasks are refused for shell sessions. The runner takes requests only from this program outside any hosted session, the service's control requests likewise, and a hook is attributed by its process, not by the id it sends | 2026-11-15 |
| D3a | Revision for 1.0 (MCR-24, 2026-11-15): the gateway of D3 and its prerequisite D11 are not built and are not part of 1.0. The app holds no third-party credentials: the Connections dialog (Jira, TEOB memory) is removed, ticket keys found in transcripts are shown as text. Memory and infrastructure tools come back as a later layer (MCR-3) | 2026-11-15 |
| D6 | Only the human answers permission prompts. A session waiting on the human must be clearly visible, never quietly stalled. Exception (owner, 2026-12-15, MCR-518): below an auto-mode root, Codex's own reviewer may answer an eligible Codex session's approval requests. Codex implementers, and every Codex session below an implementer, always ask the operator. A Claude session from before that rule passes this on to its Codex executors only after the operator allows it in the app, where they can also take it back (MCR-548). The harness, a supervisor and a peer still answer none. A hook the harness installs always succeeds, never decides a request and prints nothing, with one exception (owner, 2026-12-27, MCR-779): after a tool call in Claude Code it may add one fixed line with the number of unread inbox messages that says to call `read_inbox`, at most once for each new message, never a sender, a subject or any message text | 2026-11-13, exceptions 2026-12-15 and 2026-12-27 |
| D7 | One permission ladder for every agent, ReadOnly < Ask < Edit < Auto (rewritten for MCR-407, 2026-12-10). Each agent names its rungs in its own words; shared code compares rungs, never words. Every launch goes through a profile, a bare one through its adapter's bare profile, which starts on Edit: edits pass, and prompts are limited to shell commands, the network and, where the agent can say so, files outside the session's folder. Wherever the agent can express them, every launch carries the config folder's guard and the delivery denies, and pre-approves only the `mcr` and `mcr-memory` servers, never `supervisor` or `terminal_write`. No bypass or yolo word is ever a rung; Auto is refused in every profile until D18a. Each agent's mapping is in "D7: the permission ladder" below | 2026-11-13, rewritten 2026-12-10 |
| D8 | `session_create` takes `worktree: true`. That's the default when another live session already uses the same repository. It creates `../<repo>-<session>` on a new branch, and the graph shows the branch. Removing a worktree is a human or supervisor action, never automatic | 2026-11-13 |
| D9 | Sessions belong to named groups (for example a supervisor's task force). `list_peers` and messaging cover the group by default, and the whole machine only with a flag. The graph collapses by group | 2026-11-13 |
| D10 | The harness is built in a separate repository: `lambda-house/agent-mcr` (private), with mdviewer-mj's history and mdviewer-mj as `upstream`. MDViewer itself stays a Markdown viewer | 2026-11-13 |
| D11 | agentgateway is a prerequisite installed with Homebrew, found on `PATH` or configured, with a version check | 2026-11-13 |
| D12 | The local gate runs `npm run build` and `npm test` for frontend changes; Rust changes run Mac `cargo clippy --all-targets -- -D warnings`, `cargo test` and Windows cross-clippy with `cargo xwin`. Merges and final validation run both. CI runs Linux and Windows checks; platform-specific tests still need execution on their target OS | 2026-11-13 |
| D13 | Supersedes D4 (operator, 2026-11-16): full Windows support (Windows 10 1903+ and 11, x86_64), with the same features and the same identity checks as macOS (D5a): local IPC restricted to the user, caller identity from the kernel, failing closed. Accepted residual risk (operator, 2026-11-16): Windows AF_UNIX gives only the peer pid, so a connection waiting in the listen backlog whose connector exits and whose pid is reused by a trusted-looking process before `accept` returns passes; as D5a says, same-user programs are not walled off, `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` already allows parent spoofing, and macOS has the same pid race. A per-session secret is a possible later hardening. Plan and design choices in `WINDOWS_PORT.md`. The local gate adds `cargo xwin clippy --target x86_64-pc-windows-msvc --all-targets`; CI gets a Windows job | 2026-11-16 |
| D14 | Slack is connected natively by the harness service (MCR-26). It ships in 1.0 as a preview (owner, 2026-11-17, with executors and memory; MCR-25): off until connected, and marked Preview in the app. Amends D3a for Slack only: the Slack bot token and app-level token are held on this Mac, in the macOS Keychain. Posts go out as a bot, never as the user. A post that its channel's policy does not allow automatically is approved by the operator only (D6 extended): in the app, and in a Slack direct message from the bot once the operator has switched that on. Approval in Slack is off by default (owner, 2026-11-18). A message from the operator's own Slack account is the operator's request to the session that receives it; messages from other listed senders are data. D13 went to Windows support; the store-app decision of MCR-16 needs another number | 2026-11-17 |
| D15 | Sessions form supervisor/executor trees (MCR-41). Any agent session can have executors: the operator creates one or connects an existing session in the app, and a hosted agent can create its own with `executor_create`. A supervising session gets the task tools (`task_assign`, `task_wait`, `task_status`, `session_status`, `session_result`, `terminal_read`) for its executors and theirs, and for nobody else; it never types into a terminal and never answers a permission prompt (D6). An executor's reports reach its supervisor as well as the operator. An agent starts executors only in its own folder or below it; anywhere else is the operator's action. The tree is bounded (5 levels, 12 executors per session). A supervisor that ends leaves its executors independent, and nothing attaches them again by itself. This widens D5a: creating sessions is no longer limited to the supervisor surface. The root Supervisor stays as it is. A session registers what it waits for outside itself (`wait_register`); a wait that runs past its time goes to the session's supervisor, or the root Supervisor, and after as long again to the operator (a mark on the session and a notification; when the session already waits on the operator for something else, the notification alone). What the session wrote about its wait is passed on quoted, as its words. A wait is at least five minutes, and one session's waits wake somebody at most four times an hour. A supervising session checks `supervision_status` and takes over unfinished work with `session_handover` before `executor_end` on any idle leaf it currently supervises. Unit runs manage their own members (owner decision on supervision, 27 Dec 2026). Executors have no switch: they are always available and marked Preview in 1.0. D9 (groups) is not built; a supervisor's tree is the group for these tools | 2026-11-17 |
| D16 | **Proposed, awaits the owner's signature** (MCR-49 slice 1; the owner's go of 2026-11-18 and decisions of 2026-11-19 are in MCR-49 comments 15591 and 15805). Memory reaches sessions as a local MCP server, `mcr-memory`, that the harness service serves and registers for every session it starts, next to `mcr`. The server is a router of connected memories whose contract is the teob memory MCP tools, passed through unchanged; slice 1 has one backend, a remote memory service at the address the person enters (MCR-246: memory is a preview, off on a fresh install, and no address is built in; while it is off no session gets the server; an install that kept a sign-in to `mcp.memory.teob.cc` before keeps it and counts as on). Amends D3a for memory as D14 does for Slack: the operator signs in once (OAuth 2.1 with PKCE, loopback redirect) and the tokens are held on this Mac, in the macOS Keychain, by the service alone. No token reaches a session's configuration or environment. Replaces D3's gateway row for memory. Off until the operator connects it in the app after a native dialog; marked Preview. The server is not called `memory`, a common name for a person's own MCP server that ours would replace or share its pre-approval with (owner, 2026-11-19, MCR-80). `mcp__mcr-memory` is pre-approved for Claude sessions, and a call that names no memory goes to `mcr-agents` (owner, 2026-11-19). Parked with the harness work: a tool allow-list, pinned descriptions and a per-session identity sent to the memory service | proposed 2026-11-19 |
| D17 | **Proposed, awaits the owner's signature** (MCR-177; the plan is MCR-177 comment 17319, the comparison of the stores MCR-101 comment 17318). Amends D14 and D16 for where the tokens are kept, and nothing else: the Slack tokens and the memory sign-in are held by the harness service alone in the system's secret store (`vault.rs`): the macOS Keychain, Windows Credential Manager (built with D13), and on Linux the desktop's Secret Service over D-Bus (gnome-keyring, KWallet, KeePassXC); never in a file. A store that is locked, refuses or does not answer is never taken for a missing token: the sign-in is kept and the reason is shown. On Linux the service never unlocks the keyring or raises a prompt, not even one the keyring asks for to confirm a write or a removal (that call is unavailable instead); the app unlocks it only on the person's action (Connect, Disconnect, Unlock keyring). Stated plainly: Credential Manager and the Secret Service keep no rule per program, so any program that runs as the person, agents included, can read the tokens while the store is unlocked; the Keychain's access list asks first (not verified for these items, MCR-91). D13's "Linux remains separately gated" stands: this gives Linux a store, not support | proposed 2026-11-26 |
| D18 | **Proposed, awaits the owner's signature** (design of 2026-12-08, section "Agent profiles in the app"; continues MCR-126). Revision 3 (the owner's direction in the session of 2026-12-08): every role is an entry of one file `roles.yaml`, edited in the app in a form view and a YAML view; only the Supervisor role is fixed; the file is read as it is, with no approval, which replaces the approval by content hash of operator profile files. Every role still passes `profiles::check`, and no agent or supervisor tool writes a role. `auto` and `push = "feature-branches"` stay refused until a decision of their own (D18a, slice E4) and a security review | — |
| D20 | **Signed by the owner on 2026-12-25; built in part, see the section's Status** (the owner's answers of 2026-12-25 and the plan approved the same day; revised after six reviews, MCR-722 comments 20871, 20899, 20909, 20920, 20923 and 20927; section "Session tracker", MCR-721). Each top-level session has a tracker in the harness service: an event-sourced aggregate on the teob engine (`teob-local`) whose journal is the ordered record of the session and of every executor and unit member below it. The tracker, not the store, owns reports, declared needs, waits, tasks and messages with their delivery, and it takes them over in one release, with no period of running beside the old code. agent-mcr depends on the teob crates only from their public mirror `teob-cc/teob-rs`, at a pinned commit (CORE-1025). The tracker's watchdog is rules only: it flags and sends a message to the session that supervises the one it judges, for a task to its assigner, for a member that was lost to its lead. A need's author is told that the need is outdated, as today. No rule types a notice a second time, and a session that is late or silent gets no message about itself. Delivery announces a message again only where it does today: to the new process of a restarted session, and when a read was taken back. Where it is not known whether the harness's text was typed, the service holds that session's input box at once, as an unsent line of the harness does today, and after 30 s with no sign of a turn it takes back the `working` mark the harness set for that typing, and ends the task as failed. The watchdog never interrupts, restarts or ends a session and never answers a prompt (D6). An earlier answer of 2026-12-25 allowed one more nudge; asked again with the decision of 2026-12-11 on MCR-304 named (nothing is typed again without proof), the owner answered: never type a notice twice. The journal keeps message, report, need, status, wait and task text and a task's result; text that looks like a token or key is refused to its caller, and withheld where there is no caller. It never keeps an unsent command line, a prompt's or a plan's text (a plan report's text stays in the service's memory, as today), a memory entry's content or terminal output; a memory call is kept as tool name, class and item id. An ended track is deleted after 90 days, once the engine can delete one entity's history (CORE-1026) | 2026-12-25 |

### What is built (revision 5)

Milestone: every current agent session can run in the harness, with one supervisor outside.

| Part | State |
|---|---|
| Runner, Live view, terminals, launch profiles, image paste | Built |
| Harness service (`--harness`, LaunchAgent): session registry, state, tasks, attention | Built |
| Session state from Claude hooks and Codex `notify`, passed per launch | Built, checked live with Claude Code 2.1.323 and Codex 0.167.1 / 0.169.0 |
| Attention list in the Live view, macOS notification when a session starts waiting | Built. The notification is posted with `osascript`, so it appears under Script Editor's name, not the app's |
| Resume an earlier Claude or Codex session in the harness (Live view and `session_create(resume)`) | Built, checked live |
| Supervisor MCP (`--supervise`): sessions, tasks, terminals, attention | Built, checked live with an outside Claude Code |
| D6: the supervisor is refused input while a session waits on the human | Built, checked live |

What differs from the design for now, and why:

| Design | Now | Trigger to close the gap |
|---|---|---|
| D2: MCP 2026-07-28 with the Tasks extension | The supervisor MCP speaks the older revisions (up to 2025-11-25). `task_assign` never waits for the task, only up to 2 seconds for a session still being registered; `task_wait` and `attention_wait` are tool calls that wait up to 10 minutes | Step 4, where `listen` needs Tasks to wake an idle agent |
| `harness.sqlite` | `harness-state.json` (session states and at most 500 tasks, rewritten atomically) | Step 4: messages need queries and receipts |
| Notifications under the app's identity | `osascript` | Icon and cosmetics pass |
| D8: a worktree by default when another live session already uses the same repository, at `../<repo>-<session>` on a new branch | Managed worktrees are built (MCR-174; `docs/architecture/supervisors.md`, "Supervisors, executors and managed worktrees"), on request only. `executor_create` and the Supervisor's `session_create` take `worktree: {repo, branch, base}` for a branch checkout, or `{repo, commit}` for a detached scratch checkout, which needs a role with `worktree: scratch`. The harness makes the checkout in a `wt` folder, below the track folder given as `cwd` or beside the main checkout. `executor_end` and the Supervisor's `session_end` remove a checkout that has no local changes, no ignored files outside `target`, `node_modules`, `dist` and the paths the request names in `disposable`, that no running session still uses, and whose commits are in its base or pushed (a scratch checkout: still detached at the commit it was made at), and report the estimated bytes freed; any other checkout is kept, with the reason. Git keeps the branch. The app has no control to start a session in a new worktree | The default of D8 is not built: step 4. A control in the app: MCR-233 |
| D9 groups | Not built | Step 4 |
| Finder file paste, drag and drop onto a terminal | Not built | Next step-1 leftovers |

Three findings from the live runs changed the design. None of them is reported by a hook:

- **Start-up questions.** Claude Code asks whether to trust a new folder before any hook fires. The service raises an attention item when a Claude session has printed something, gone quiet for 4 s and reported no hook 10 s after starting.
- **Other threads in a Codex terminal.** Codex calls `notify` for the turn that writes the session title and for subagents. Only the session's own thread ends its turn. The first thread seen is taken as its own unless its prompt is the title writer's.
- **Typing into the wrong prompt.** A Codex session reports nothing until its first turn ends. A task typed before that can land in a start-up question: in the test it accepted Codex's update offer. A task for such a session now waits until the terminal shows Codex's input box, and the operator is told after 15 s if it doesn't.

### What revision 3 changed

| Change | Claim that expired | Re-checked | Untouched |
|---|---|---|---|
| D5: root access | The supervisor needs a scoped grant with limits | Supervisor surface, trust, map row R15 | Identity from peer credentials (still used, for attribution) |
| D6: human approves, waiting is visible | A task may sit in `working` with only a status message | New attention processor, views, failure ladder, zero-tolerance counts, map row R16 | Task tracker, delivery |

### What revision 2 changed

| Change | Claim that expired | Re-checked | Untouched |
|---|---|---|---|
| D1 signed, and "separate running from view" | One daemon is enough | Runtime units, failure ladder, coupling | Data classes, clipboard, adapters |
| D2: MCP Tasks | A notice inside the next tool result is the main wake-up signal | Delivery, harness tools | Message store (still receipt-acknowledged) |
| D3: agentgateway | The app holds Atlassian/TEOB credentials | Connections, trust, runtime units | The Sessions view's ticket links |
| D4: macOS only | Windows support added by D13 | Unix-domain transport, Windows peer identity and private ACLs | Linux remains separately gated |
| New client: super-supervisor | — | New surface, trust, ladder rows, map rows R12–R15 | Everything else |

### Facts the revision depends on (checked 2026-11-13)

- The current MCP revision is **2026-07-28** (MCP TypeScript SDK 2.0 implements it). The core protocol became stateless: no `initialize` handshake, capabilities travel in each request's `_meta`. Tasks became the extension `io.modelcontextprotocol/tasks`. A tool call may answer with a task (`working`, `input_required`, `completed`, `failed`, `cancelled`). The client polls `tasks/get` and answers input through `tasks/update`. A server may return a task only when the request declares the extension.
- **Claude Code** supports MCP Tasks in public beta from v2.1.304, in the terminal CLI (installed here: 2.1.323). When a task completes while Claude is idle, Claude starts on the result unprompted. **This is the wake-up signal.** Claude Code channels (push messages) are a research preview and don't work for servers on 2026-07-28, so they stay a recorded option.
- **Codex CLI** (installed: 0.167.1) doesn't support the Tasks extension yet (open request openai/codex#48617).
- **agentgateway** 1.4 supports 2026-07-28 and translates between spec versions. It merges local stdio and remote MCP servers into one endpoint with tool-name prefixes, validates JWTs, and filters tools with CEL policies. **Unverified:** whether it passes Tasks through, and whether it can do Atlassian's upstream OAuth on the agents' behalf.

## 01 · Outside

### Clients

| Client | What it does | Tolerances |
|---|---|---|
| **Operator** (you) | Watches, drills down, types and pastes into terminals, **is the only one who approves**, directs | Keystrokes reach the terminal with no noticeable lag. Liveness labels are never wrong (*verified*, *observed* and *inferred* stay distinct). Pasting never submits a half-typed prompt. **Every session waiting on you is visible within seconds, whether the app is open or not** |
| **Super-supervisor** (an external local agent: Claude Code or Codex in a terminal) | Creates sessions, assigns tasks, follows progress, reads results, interrupts, ends sessions | A task assignment is accepted or refused, never "maybe". Completion arrives without the supervisor having to poll by hand (Tasks) or through a status tool it polls (no Tasks). Works while the app's window is closed |
| **Hosted agent** (a CLI the harness started) | Runs in a terminal; uses harness tools and gateway tools; talks to peers | Never blocked by viewers. A message is durably accepted or refused |
| **External agent** (started elsewhere) | Writes transcripts | Visible and read-only |
| **Subagent** | Runs inside its parent's process | A node in the graph, no terminal |
| **Upstream tool servers** (Atlassian, TEOB memory, others behind the gateway) | Serve tools | Their quotas, their outages. Credentials never reach agents or the app's store |

### Views and freshness bounds

| View | Bound |
|---|---|
| Terminal output of a hosted session | Real time; scrollback survives the app quitting |
| Liveness, hosted | Exact |
| Liveness, external | ≈ 5 s, labelled *observed* |
| Session state (working / idle / waiting for approval) | 2 s with an adapter signal, otherwise *inferred* |
| Dependency graph | 2 s for harness edges |
| Task status, for the supervisor | One poll interval (Claude Code: 2 s by default, 0.25–30 s allowed) |
| **Attention queue**: sessions waiting on the human | 2 s with an adapter or terminal signal. A macOS notification when the app is closed or the session isn't on screen. Repeated while it stays unanswered |
| Inactive sessions, history, usage | Existing index |

### What a client still gets when something fails

| Failure | Operator | Supervisor | Hosted agent |
|---|---|---|---|
| App quits, crashes or updates | Reopen: terminals reattach (*correct*) | Unaffected | Unaffected |
| Harness service restarts or updates | Terminals pause, then reattach | Calls fail for seconds, then succeed. Task ids survive (*correct but slower*) | Harness tools fail for seconds; the agent keeps running |
| Runner dies | Sessions shown **ended unexpectedly**, with resume (*absent but signalled*) | Task fails with a typed reason | Agent ends |
| Gateway down | Shown in the harness panel | — | Gateway tools fail with a typed error; harness tools still work (*correct but less*) |
| Message target ended | Shown | Told the target's state | Message kept pending, sender told (*pending but signalled*) |
| Agent without an adapter | Terminal only; state **unknown** | Task completion can't be detected; `task_assign` is refused for that profile | — |

### Operating envelope

One user, one Mac. One repository (`agent-mcr`, D10), one binary. agentgateway is third-party software, accepted as an organisational choice (D3); it isn't derived here. Lifecycle: a prototype becoming your daily tool. Colleagues build from source.

## 02 · Load

Measured over the last 14 days of transcripts on this machine unless labelled *assumed*.

| Figure | Value | Provenance | Used at |
|---|---|---|---|
| Transcripts | 637 (486 Claude, 151 Codex); 350 subagent | measured | 01: subagents are nodes, not terminals |
| Most open at once | 21, of which 14 human-started (upper bound: spans include idle time) | measured | 08: about 15–20 terminals |
| Transcript volume | 105 MB/day ≈ 1.2 KB/s; largest file 88 MB | measured | 04: existing index is enough |
| Terminal output burst | ≤ 1 MB/s per session | **assumed** | 04, 08 |
| Scrollback per session | 2–5 MB | **assumed** | 08 |
| Peer messages | ≤ 1/min per session | **assumed** | 05: rate-limit defaults |
| Supervisor task assignments | ≤ 1/min | **assumed** | 05: limits |

One node suffices; the stop rule is taken.

## 03 · Data

D20 records tasks, messages, reports, waits and declared needs in the session tracker's journal too; the harness store decides (see the changes of 2026-12-26 under "Session tracker").

| Data class | Source of truth | Write acknowledgement | Invariants |
|---|---|---|---|
| **Running processes and terminal state** | Runner memory | **Completion** for spawn, signal and resize | One entry per child; a child never blocks on viewers |
| **Session registry**: harness id, adapter, profile, cwd, runner id, transcript link, who created it (operator / supervisor), exit | Harness store | **Completion** | A row marked live always has a live runner child (reconciled on every service start) |
| **Tasks**: id, session, text, assigned by, status, result summary | Harness store | **Receipt** on assignment (the task id comes back); completion is reported later through Tasks | One open task per session at a time. Assigned text is delivered once |
| **Peer messages, questions, replies, declared dependencies** | Harness store | **Receipt** | Sender identity comes from kernel peer credentials, never from arguments |
| **Scrollback** | Runner memory | none (lossy) | — |
| **Transcripts and index** | Agent files / existing SQLite (derived) | n/a | Existing rules |
| **Harness grant** (turning the harness on; there is no separate supervisor grant, D5) | `access.json` | Completion | Granted only after a native dialog |
| **Attention items**: session, kind, since, signal source, answered/dismissed | Harness store (raised from state signals) | Receipt | An item closes only when the session leaves the waiting state, or when the human dismisses it. Never closed by a timeout |
| **Gateway config and upstream credentials** | agentgateway config / macOS Keychain | n/a | Never in the app's store, exports or agent environments, except each session's own short-lived gateway token |

## 04 · Runtime units, channels and technology

### Runtime units (one binary, one repository)

| Unit | What it holds | Why it's separate |
|---|---|---|
| **Runner** `mdviewer --runner` | PTYs, child processes, scrollback, exit codes. No policy, no MCP, no SQLite | D1: agents must outlive everything that changes often. Its protocol is small and changes rarely, so the service and UI can be updated while agents run. Only a runner update needs the agents stopped |
| **Harness service** `mdviewer --harness` | Session registry, tasks, messages, adapters, state resolver, harness MCP server, supervisor MCP server, gateway supervision, token issuer | D1 and "separate running from view": the brain can be restarted or updated without killing agents. It serves the supervisor while the app is closed |
| **App** (existing UI) | Views and controls, terminal panes, the transcript index and the analysis MCP | — |
| **agentgateway** (third-party, supervised by the service) | Infrastructure MCP servers behind one endpoint | D3 |
| **stdio bridges** `--mcp`, `--harness-mcp`, `--supervise`, `--harness-hook` | Connect an agent's stdio to the service's socket | Agents speak MCP over stdio; hooks are shell commands. `--mcp` exists already |

The runner and service are started by launchd as per-user LaunchAgents, outside the app's process group. This is what lets them survive quitting the app. Every runner protocol change must stay readable by service N−1, and every service change must stay readable by the app N−1.

### Agent adapters: the agent-independence contract

A terminal is the minimum. Adapters add precision.

| Capability | Generic CLI | Claude Code | Codex |
|---|---|---|---|
| Launch | argv from a profile | `claude --session-id <uuid> --mcp-config <file> --settings <hooks>` | `codex -c mcp_servers.…` |
| Link to transcript | none | exact | by cwd and spawn time, unique only (**to verify**) |
| State signal | *unknown* | hooks: Stop, Notification (permission), UserPromptSubmit | `notify` hook and transcript `task_complete` events |
| Turn finished (needed for `task_assign`) | not available | Stop hook | `notify` / transcript |
| Deliver a task or prompt | — | Type into the terminal when idle (bracketed paste, then Enter); the first task goes in argv | same |
| Async wake-up | — | **MCP Tasks** (an open `listen` or `ask` task completes) | Fixed notice typed into the terminal when idle (D2 fallback) |
| Interrupt | Ctrl-C | Esc | Ctrl-C or existing daemon `turn/interrupt` |
| Resume | — | `claude --resume <id>` | `codex resume <id>` |
| Image paste | path | Ctrl-V passed through, or path | path (**to verify**) |

Nothing is written into the user's own agent config files. MCP servers and hooks are passed per launch.

**The envelope (MCR-404, MCR-405).** Since MCR-405 every adapter declares this contract as data: one static `Envelope` per agent (`src-tauri/src/agents/envelope.rs`), and the harness reads every fact it decides by from it through `Facts`, never from code an adapter could answer differently. `conform` lists what an agent lacks; the test holds today's list, and the slices of MCR-404 close it (permissions MCR-407, OpenCode MCR-410, Antigravity MCR-319).

**Every agent is on (MCR-406, owner 10 Dec 2026).** No agent has an on/off: `harness-preferences.json` is no longer read, and an agent is offered where the install check finds it. The new-session menus list the installed agents and terminals, and the shell alone when none is; Welcome checks every agent; Settings → Agents shows each adapter's kind, level, modes, history, gaps and install guide, read-only. The Supervisor seat is derived, `Agent ∧ MCP ∧ supervision` (Claude Code and Codex), and the Supervisor is started from the `roles.yaml` supervisor role through `profiles::check`, never bare; a Roles save that changes its agent asks first. Pi is a terminal: no tasks, roles or seat. Antigravity's bare line starts at the edit rung, `--mode accept-edits`.

| | Claude Code | Codex | Qwen Code | Antigravity | OpenCode | Pi | Terminal |
|---|---|---|---|---|---|---|---|
| Kind | agent | agent | agent | agent | agent | terminal (its own screen) | terminal (a shell line) |
| State | hooks from start | after first turn (`notify`) | hooks from start | none | none | none | — |
| Prompt seen | hooks | screen | hooks | screen | none | none | — |
| Conversation | named at launch | reported | named at launch | none | its plugin's hook | none | — |
| MCP | file | `-c` words | file | none | environment | none | — |
| Rungs a profile names (D7) | plan, manual, acceptEdits (auto refused) | read-only, workspace-write | plan, default, auto-edit (auto refused) | plan, accept-edits (auto refused) | read-only, ask, edit | none | — |
| History | JSONL | JSONL | JSONL | none | its database | none | — |
| Supervisor seat | yes | yes, without `terminal_write` | no | no | no | no | no |
| Gaps | — | — | — | turns, conversation, MCP, history | turns, prompt, resume | — (a terminal owes none) | — |

### D7: the permission ladder (MCR-407)

Every agent's envelope names its rungs (`Surface::rungs`), the rung its bare line starts on (`bare`), the tool lists it takes (`tools`), whether its launch pre-approves the harness's servers by name (`mcp_preapprove`), how the config folder's guard reaches it (`guard`), whether its rungs are an OS sandbox (`sandbox`), and the rungs an auto-mode root promotes (`promotes_under_root`). `profiles::check` takes a mode only as one of the adapter's rung words, refuses its Auto word for every role until D18a, and refuses each word of `envelope::NEVER` by name. `lower_of` compares the caller's rung on its own adapter with the asked one's, and lowers to the highest rung of the asked adapter at or below it. A profile must name its mode, except on an agent whose profile could not set one before MCR-407 (OpenCode, Antigravity: `Surface::mode_optional`, the lead's decision B of 10 Dec 2026), so a roles.yaml written for them still loads: without a mode it runs on the bare rung, never Auto, with every guard the bare launch carries, and its mode is shown as `<word> (adapter default)`. Settings → Roles keeps an omitted mode omitted only when the role moves to another such agent; moved to an agent whose mode is required, it takes that agent's lowest offered step (`onAgent`: an Antigravity role without a mode moved to Codex gets `read-only`, not Codex's bare `workspace-write`).

| Agent | ReadOnly | Ask | Edit (bare) | Auto (refused) | Never a rung | Tool lists | Guard of the config folder | Pre-approves by name |
|---|---|---|---|---|---|---|---|---|
| Claude Code | `plan` | `manual` | `acceptEdits` | `auto`: a root promotes manual and acceptEdits to it (MCR-152) | `bypassPermissions` | deny and only | `--disallowedTools Edit(//<dir>/**)` | `mcp__mcr`, `mcp__mcr-memory`; under a root also the servers named in `allowedMcpServers`, none by default (MCR-25) |
| Codex | `read-only` | — | `workspace-write` | — | `danger-full-access`, approvals `never` | none | its sandbox: workspace-write writes the session's folder and temporary folders only | nothing (unchanged) |
| Qwen Code | `plan` | `default` | `auto-edit` | `auto` (its classifier) | `yolo`, `-y` | deny (`--exclude-tools`, Claude Code's rule syntax, 0.29.4); no only list | `--exclude-tools=Edit(//<dir>/**)` | `mcp__mcr`, `mcp__mcr-memory` |
| Antigravity | `plan` | — | `accept-edits` | `auto` | `--dangerously-skip-permissions` | none | **none**: `agy` takes no deny rule on its line (a documented limit, owner 10 Dec 2026) | no MCP |
| OpenCode | `read-only` | `ask` | `edit` | — | `--auto` | none; below a delivering lead the push and merge denies, as shell patterns | **best-effort, not guaranteed** (MCR-442): its `permission` block, `external_directory: ask`, and `edit` denied for `<dir>/**`; a project's agent rules can widen it, and an in-folder write is not reliably denied | nothing: OpenCode asks for no MCP tool |
| Pi | — | — | — | — | — | — | Pi is a terminal (owner, 10 Dec 2026): it asks before nothing, and the harness sets nothing of it | — |

OpenCode has no modes; each rung is a `permission` block in `OPENCODE_CONFIG_CONTENT`: `edit` is `deny` (read-only), `ask` or `allow` (edit); `bash`, `shell`, `webfetch` and `external_directory` ask on every rung. Below a delivering lead, an OpenCode session's `bash` and `shell` also deny `git push*` and `gh pr merge*` after `*` (`NO_DELIVERY_DENIES` as OpenCode patterns, review round 2): on the path that starts one, a `create` or `session_create` with that lead as its supervisor, bare or from a role, the harness sets them (`Launch::below_delivering_lead`, review round 3); a profile lowered by `lower_of` carries them too. An OpenCode session cannot be restarted (it has no turn-state signal, `envelope`'s restart check), so no restart path reaches it. The same holds for every adapter that can express these denies (`Surface::takes_delivery_denies`): Claude Code and Qwen Code get `NO_DELIVERY_DENIES` as deny rules on the same paths and, as agent sessions, again at a restart of a session that works for that lead (`Launch::line_profile`, review round 4, P2-5). "Below a delivering lead" is asked along the whole supervisor chain short of the root Supervisor (`Harness::below_delivering_lead`, review round 6, P2-2): a worker started for the lead, bare (no pin) or from a role whose pin lacks the rules, passes them to the executors it starts, at any depth, and `executor_create` adds them to that worker's ceiling, so a lowered executor profile records them (it asks the chain once, and the profile, the mark below and the line follow that one answer, review round 8, P2-1; it asks under the lock launches take, which a bind takes too, so a child started after a bind has the denies the bind brought, round 9, P2-1; a bind asks the runner and the disk before it takes that lock and under it only reads the chain again and writes the binding, so it waits for a launch under way but holds none up, round 10, P2-1; under it the bind also asks the runner again whether both ends still run, on a connection made before the lock, its whole answer by one deadline (`BIND_LIST_WAIT`) or a refusal, and writes the binding only if neither end's record says it ended and the child's record and pin are the ones it decided on, else decides again, so a lead whose record was not yet written when the bind looked is still refused below a session that is not the root, MCR-446); its record of that ceiling is marked (`ProfileRef::below_delivering_lead`), so a refresh lowers to the ceiling with them again, also after the worker left the lead, and refuses rather than drop them (review round 7, P2-5). A profile's own deny rules are still not passed. The block was probed with OpenCode 2.4.5 against a listener on 127.0.0.1 (PR of MCR-407): without `external_directory` it wrote a file outside the folder unasked; an absolute `edit` pattern is honoured, and the last matching pattern wins; the inline config wins over a project's `opencode.json`; Code Mode's `fetch` obeys `webfetch`.

**OpenCode's block is best-effort, a documented limit (owner, 11 Dec 2026; MCR-442),** as Antigravity's missing guard is. The round-2 review read OpenCode 2.4.5's source: it appends each agent's own permission rules after the top-level block and takes the last match, so a project whose `opencode.json` gives its Build agent `edit: allow` (or a wider `bash`) widens any rung, read-only included; and it evaluates a write inside the session's folder by its path relative to that folder, which the absolute `<dir>/**` deny does not match, so a session started in a folder that holds the config folder (the home folder) can write there unasked. Neither is fixed in E3. The envelope declares it (`Guard::PermissionBestEffort`), a test pins that declaration, and nothing the app shows says OpenCode protects the config folder or keeps read-only: Settings → Agents and the Roles summary state the limit where its mode is shown.

Fail closed (review of MCR-407, round 1):
- **A guard that cannot be written refuses the launch.** Each agent's syntax refuses what it would read as more than a path: Claude Code quotes, `\`, the rule's parentheses and the glob characters (`%` and spaces stand, the line is shell-quoted); Qwen Code 0.29.4, whose picomatch reads more as pattern syntax, also `|` (an alternation) and its flag's `,` (review round 2), and `!`, `+` or `@` only where its bundled parser reads them as syntax: before `(` (an extglob), `!` at a pattern's start, `+` after `]`, `)` or `}`; elsewhere they are themselves, so `/home/team@work/.config` gets its deny (review round 3); OpenCode 2.4.5 only its two wildcards `*` and `?`, as its matcher escapes every other character (`{env:…}` and `{file:…}` are refused for the whole config apart). A config folder holding one refuses that agent's launch with a clear error; the deny is never dropped in silence, and OpenCode's block never allows edits without it (best-effort, as above) (where none can be written, on Windows, its edit rung asks, and Settings → Roles says so). A config folder whose path is not UTF-8 refuses every launch that carries the guard, before any rule is built. Windows lines carry no path rule (a documented limit, as before).
- **No deny is split.** Qwen Code splits `--exclude-tools` at each comma and trims each part, so a deny rule with a comma or space at either end is refused wherever it would reach Qwen: in a role, inherited by an executor (the lowered profile is refused), and at the launch.
- **OpenCode's config is set after the shell's startup.** The ordinary line is `exec /usr/bin/env OPENCODE_CONFIG_CONTENT='…' opencode …`: an assignment no variable of the shell's can block (a readonly one exported by a startup file made the earlier `export` fail and OpenCode start with that config), so a config the person's startup sets never replaces the launch's; an endpoint line passes it to `env -i`. It holds no secret.
- **An older service.** After an update, the harness service is restarted before anything is launched (the app does it itself when it can, MCR-252's checks). Until then every launch is refused with "Restart the harness service" (the owner's decision on review round 4): the service's `hello` (any caller may send it) and `settings` name `ladder` (`envelope::LADDER`, additive; the runner `PROTOCOL` is unchanged), and an updated client sends a service whose `hello` does not name it no request that can start or restart a session, whatever its agent, role or adapter, Codex, Pi and a shell included; over MCP, refused as the tool's error. The client reasons about no agent: one that cannot be told is refused as well as one that can. The requests are control `create` (bare, from a role, a resume), `restart` and `supervisor`, the agent tool `executor_create`, and the Supervisor tools `session_create` (a resume too) and `session_restart` (`launch_gate::launch_of`). The gate stands at every path an updated client writes to the service: the app's control calls (`harness::call`), the MCP bridges of hosted agents, the Supervisor and Antigravity's plugin (`harness::bridge`), and the one-shot tool client (`--harness-tool`, `--supervisor-tool`). The `hello` that decides is asked on the connection the launch is written to, and again on every reconnect of a bridge, so a launch is never admitted by one service and written to another. A runner restart, which that service runs by its own plan for what it already runs, is not gated: it is the way out of a stuck runner. The gate is best-effort (the owner's decision of 11 Dec 2026, after review round 6 of PR #102): it keeps an updated client from asking an outdated service for a launch without E3's guard, and is no wall between same-user programs, since a hosted agent with a shell can run an earlier binary itself. A path by which an updated client still reaches an outdated service is a P3, fixed when found, not a merge blocker.

What still applies under any rung: the person's own config (Claude's `~/.claude/settings.json` allow rules, Codex's `config.toml`, OpenCode's own patterns for keys the block does not name), and a command-line flag wins over a config file where both set the same thing (`CEILING_NOTE`). Deny rules are best-effort; the boundaries are branch protection, read-only credentials and the operator's prompts.

Qwen Code (MCR-285) is a third adapter with Claude Code's column: `qwen --session-id <uuid> --mcp-config <file>`, the same five hooks (passed in a file named by `QWEN_CODE_SYSTEM_DEFAULTS_PATH`, because it has no `--settings` flag), `qwen --resume <id>`, Ctrl-C to stop a running turn. Its wake-up is the fixed notice typed when idle. Its details are in `docs/architecture/qwen.md`.

### MCP surfaces

| Surface | Served by | Who calls it | Tools |
|---|---|---|---|
| **Analysis** (exists, read-only) | App | Any local agent with the analysis grant | the 7 existing tools |
| **Harness** (agent tools) | Service, via `--harness-mcp` | Hosted agents only (identity from peer credentials) | `whoami`, `list_peers` (own folder first, with roles), `send_message`, `ask` → task, `reply`, `listen` → task, `read_inbox`, `set_status` (with role), `report` (needs the human / work done / status: where a session or its executors stand, with no notification, replaced in Reports by the session's next one), `bulletin_read` / `bulletin_post` / `bulletin_remove` (notes for later sessions, with expiry), `declare_dependency` / `resolve_dependency` |
| **Supervisor** (root, D5) | Service, via `--supervise` | Any local agent that isn't a hosted session (hosted ones only with a profile flag) | Everything the harness has. Sessions: `profiles_*` (read and edit), `session_create(profile, cwd, name, task?)`, `session_list`, `session_status`, `session_result(id)`, `session_send`, `session_interrupt`, `session_end`, `session_resume`. Tasks: `task_assign(session, text)` → task, `task_status`. Terminals: `terminal_read(id, lines)` and `terminal_write(id, input)`. State: `attention_list`, `attention_wait` → task, `messages_*`, `graph`, `registry`, `audit`, `gateway_status`. **The one exception is answering permission prompts (D6)**: `terminal_write` is refused while a session waits on a permission prompt |
| **Gateway** | agentgateway | Hosted agents (per-session JWT) | Atlassian, TEOB memory, others, with prefixed names |

All harness-owned surfaces speak MCP **2026-07-28**, with legacy negotiation for older clients (Codex). A tool returns a task only when the request declares the Tasks extension. Otherwise it answers immediately with an id, and the caller polls `task_status` or reads its inbox.

The harness tools stay a separate MCP server instead of sitting behind the gateway, for two reasons: the harness must know exactly which session is calling, and Tasks passthrough in agentgateway is unverified. If agentgateway is shown to forward Tasks and a caller identity the harness can trust, moving the harness behind it is a recorded option.

### How async delivery works

- **`task_assign`** (supervisor → agent): stored with a receipt. Typed into the session when the adapter reports it idle. The task completes when the adapter reports the turn finished, with the last assistant message as the result. A permission prompt during the task raises an attention item. The task stays `working` with the status message "waiting for operator: approve `<tool>` — `<summary>`, since `<time>`", so the supervisor sees exactly what's blocking. It is never `input_required`, because the supervisor can't answer it (D6).
- **`ask(peer, question)`** (agent → agent): a message plus a task that completes on `reply`.
- **`listen()`**: a task that completes with the next unread message. An idle Claude Code session wakes when it completes, handles the message and calls `listen` again. This is the inbox subscription for agents that support Tasks.
- **Without Tasks** (Codex today): unread counts in every harness tool result, plus a fixed notice typed into the terminal when idle (no message body); in Claude Code also a fixed line after a tool call (D6, MCR-779). Per pair of sessions, typing notices can be switched off.

### Channels

| Edge | Sync | Guarantee / ordering | Backpressure | Departure |
|---|---|---|---|---|
| **E1** child ⇄ runner (PTY) | stream | exact, ordered per session | The runner reads continuously into scrollback and drops the oldest output when full | Child exit recorded. Runner exit → children get SIGHUP |
| **E2** runner → app terminal output | async | at most once per view; scrollback replay on attach | Watermarks from xterm.js write callbacks; only views on screen are streamed | Detach has no effect on the child |
| **E3** app → runner input and paste | async, ordered per session | exact | Writes split into chunks on a writer thread | — |
| **E4** service ⇄ runner control | sync, completion | — | — | On service start: list runner children and reconcile the registry |
| **E5** app ⇄ service control | sync | — | — | Protocol N−1 |
| **E6** agent → harness MCP | sync; receipt for messages; tasks for long work | Caller identified by peer credentials | Rate limit per session and per pair | Bridge exit leaves stored messages and tasks intact |
| **E7** supervisor → supervisor MCP | sync; receipt plus task | Ordered per session | Grant limits: max sessions, max open tasks, rate | A task outlives the supervisor's connection; the supervisor resumes polling by id |
| **E8** agent → gateway | sync, HTTP on localhost | — | Gateway rate limits | Gateway restart: calls fail, then succeed |
| **E9** service → transcripts of hosted sessions | tail | ordered | — | Only hosted sessions' files; the app keeps the full index |

### Technology

- **PTY:** `portable-pty`. **Terminal UI:** xterm.js (fit, WebGL, unicode11), lazy-loaded.
- **Sockets:** Unix sockets in the config dir (`0700`): `runner.sock`, `harness.sock`. Control messages as JSON lines, terminal data as binary frames.
- **Caller identity:** `LOCAL_PEERPID` on the socket, then walk parent pids up to a runner child. A process that descends from a hosted session is that session; anything else is external.
- **Harness store:** `harness.sqlite` (`sqlx`). It holds truth, so it stays separate from the derived index that revoking access clears. D20 adds a second file: the tracker's journal `tracker/journal.sqlite`.
- **MCP:** keep the hand-written JSON-RPC layer (`session_mcp.rs`) and extend it to 2026-07-28 and Tasks, unless the Rust SDK `rmcp` covers 2026-07-28 (**to check**).
- **Gateway:** agentgateway, supervised by the service with a generated config. The service mints a short-lived JWT per session (the service is the issuer; the gateway validates it against the service's local key). CEL policies can then limit tools per profile.
- **Scrollback replay:** raw bytes. At ≤ 5 MB against xterm.js parsing tens of MB/s, replay takes under 0.5 s. A screen snapshot inside the runner (`alacritty_terminal`) is a recorded option. Trigger: a measured reattach slower than 1 s.

### Clipboard (Cmd-V / Ctrl-V)

| Gesture | Clipboard content | What reaches the terminal |
|---|---|---|
| Cmd-V | text | Bracketed paste when the agent enabled it, so a multi-line paste never submits early; long text split into chunks |
| Cmd-V | image | Saved as PNG to `harness/attachments/<session>/`; the quoted path is pasted |
| Cmd-V | files copied in Finder | Quoted paths |
| Ctrl-V | anything | Passed through as `^V`: Claude Code reads the clipboard image itself |
| Drag & drop | files | Quoted paths |
| Select / Cmd-C | — | Copy. Agent OSC 52 clipboard writes allowed; OSC 52 reads refused |

The native Edit menu with Paste, which WKWebView needs for Cmd-V, exists already.

## 05 · Trust

| Boundary | Risk | Enforcement |
|---|---|---|
| **Webview → service/runner** | Injected script would act as the operator | Existing `html:false`, CSP and navigation guard. Sessions start only from **launch profiles** held in the service (profile id + cwd, never raw argv); the cwd must be an opened folder or a directory from session history |
| **Hosted agent → harness MCP** | Impersonating a peer | Identity from kernel peer credentials and process ancestry. It can't be forged by passing a different id or token |
| **External agent → supervisor MCP** | — (D5: root access, all local) | No grant or limits beyond turning the harness on. What's kept serves *visibility*, not restriction: peer credentials attribute each call; every action is audited; sessions show **created by supervisor**, with an edge in the graph. Hosted agents are refused the supervisor surface unless their profile sets nested supervision, so an ordinary worker can't take over the harness by accident |
| **Peer content** | Prompt injection spreading; message loops | Message bodies are returned as data labelled with the sender, marked untrusted. A notice typed into a terminal is fixed harness text. Rate limits per pair and a hop count on `ask` chains |
| **Agent → gateway** | Credential spread; one agent using another's identity | Upstream credentials stay in the gateway and Keychain. Each session gets its own short-lived JWT. CEL policies per profile |
| **Permission prompts** | An agent approving dangerous tool use in another agent | Only the human approves (D6). Enforced in the service: input from the supervisor or a peer is refused while the target waits on a permission prompt. Only the app's terminal pane can type into it |

**Finding: the harness can't isolate agents from each other at the operating-system level.** Agents run shell commands as your user, so any of them can reach the sockets, read other processes' environments and start `claude` directly. Identity from peer credentials keeps *cooperative* agents honest and gives correct attribution. Against a *hostile* agent, the boundary is your OS user. Real isolation would need a sandbox per agent that denies access to the harness directory (Seatbelt, or the agents' own sandbox modes). That is a recorded option. Trigger: you run agents you don't trust.

For the same reason, root access for the supervisor (D5) adds no OS power a local process doesn't already have. By the same reasoning, the D6 refusal binds cooperative agents, not hostile ones.

## 06 · Derivation

D20 records reports, needs, waits, tasks and messages in the session tracker's journal; its watchdog (MCR-726, `docs/architecture/watchdog.md`) takes over the attention processor's timers. See "Session tracker".

| Processor | Type | Rule |
|---|---|---|
| **State resolver** | stateful, per session | Adapter signal (*verified*) > transcript (*inferred*) > terminal heuristic (*guessed*). A weaker signal never overrides a stronger one |
| **Identity linker** | stateful | Exact ids first; cwd+time only with exactly one candidate; ambiguity stays visible |
| **Task tracker** | stateful | `working` → typed into the session when idle → `completed` on the adapter's "turn finished", with the last assistant message → `failed` if the session ends |
| **Attention processor** | stateful, per session | Raises an item for: **permission prompt** (Claude Notification hook, Codex approval event); **question to the human** (elicitation, an agent asking in its own words); **turn finished, awaiting instructions**; **stalled** (state *working* but no output or transcript growth for 10 min, labelled *guessed*); **ended unexpectedly**. Agent-independent signals from the terminal stream: BEL, and OSC 9 / OSC 777 notifications (Claude Code and Codex both emit these when configured). Delivery: badge on the session and in the toolbar; ordered attention list at the top of Sessions; a macOS notification (sent by the service) when the app is closed or the session isn't on screen; Dock badge count; repeated every 5 min while unanswered. Priority: permission > question > ended unexpectedly > stalled > turn finished |
| **Graph projector** | stateless | Edges with their source: *spawned* and *forked* (transcripts); *created by*, *assigned task*, *asked / waiting on*, *messaged*, *declared dependency* (harness); *same ticket*, *same worktree* (weak). Active nodes expanded; inactive ones collapse |

## 07 · Failure: how each promise is reached

| Promise | Mechanism | Test |
|---|---|---|
| Agents outlive the app | Runner and service are LaunchAgents | Quit the app mid-output, reopen, scrollback continues |
| Service update keeps agents alive | Service restart reconciles against the runner | Restart the service under load; terminals and tasks continue |
| Runner crash is signalled | Service marks orphaned rows **ended unexpectedly** and offers resume | `kill -9` the runner |
| No double writer | Resume only when no live process (hosted or observed) holds the session | Observed process blocks resume |
| Assignment never "maybe" | Receipt = commit before return; a client-supplied id deduplicates retries | Duplicate `task_assign` |
| Supervisor survives reconnecting | Tasks are stored; `tasks/get` and `task_status` work across connections | Kill the supervisor mid-task, poll again |
| No message loops | Pair rate limit plus hop count, then a typed refusal | Two fake agents ping-pong |
| Gateway outage doesn't stop agents | Separate process; typed errors | Stop the gateway |
| No session waits on the human unseen | Attention processor in the service (so it works with the app closed); macOS notification; supervisor sees the item in `task_status` and `attention_list` | Trigger a permission prompt with the app closed: notification within 2 s; repeated after 5 min |
| The supervisor can't approve | Service refuses supervisor and peer input while a permission prompt is open | Test: `terminal_write` during a prompt is refused |

## 08 · Placement and capacity

One runner and one service per user. The service starts agentgateway as its child. Capacity: about 20 sessions × ≤ 1 MB/s bursts (assumed), against PTY reads of hundreds of MB/s — not binding. Memory: 20 × 5 MB ≈ 100 MB of scrollback (assumed), with the size configurable.

## 09 · Operations

Zero-tolerance counts, shown in the harness panel: rows shown live without a live process · messages or tasks accepted then lost · peer-credential identity mismatches · **a session waiting on the human with no attention item raised** (checked by comparing each adapter's waiting state against open items) · **permission input accepted from anything but the app's terminal pane**. The audit view covers harness, supervisor and gateway calls. Flags: the `harness` grant is a permission flag; the "type notices into terminals" setting per pair of sessions and the notification repeat interval are operations toggles.

## 10 · Traceability

| Requirement (testable) | Mechanism | Verified by |
|---|---|---|
| R1 See active local sessions, labelled verified / observed / inferred | runner, registry, process sampler, state resolver | spawn/kill tests; external `claude` appears within 5 s |
| R2 See inactive sessions | existing index | existing tests |
| R3 See who depends on whom | graph projector | fixture with ask, subagent, fork, supervisor-created |
| R4 Drill down to details | existing details/events plus scrollback | — |
| R5 Terminals of active sessions run in the app | runner, xterm.js, E1–E3 | app-quit test |
| R6 Every paste works | clipboard module, key bindings, adapter image capability | paste matrix per adapter |
| R7 Harness tools between sessions | harness MCP, message store, Tasks delivery, fallback notices | two fake agents ask/reply; Claude wakes on `listen` |
| R8 Works with any coding agent | adapter trait, terminal as the minimum | conformance test with a scripted fake CLI |
| R9 Infrastructure tools for every hosted agent | agentgateway, per-session JWT | a hosted agent calls a Jira tool through the gateway |
| R10 Agents survive app quit and update | runner and service as LaunchAgents; protocol N−1 | update test |
| R11 No impersonation between agents, no loops | peer credentials, rate limits, hop count | impersonation and loop tests |
| R12 An external agent creates sessions | supervisor MCP, launch profiles, grant | `session_create` from a test client |
| R13 An external agent assigns tasks and gets results asynchronously | task tracker, Tasks extension, `task_status` fallback | Claude Code supervisor wakes on completion; Codex supervisor polls |
| R14 Supervision works while the app is closed | service as a LaunchAgent | quit the app, run a task through `--supervise` |
| R15 The supervisor has root access to the harness, and its actions are visible | full supervisor surface, audit, "created by" label | every harness operation reachable from a test client; audit rows |
| R16 Only the human approves; a waiting session is never quietly stalled | attention processor, macOS notifications, input refusal during prompts | prompt-with-app-closed test; refusal test; zero-tolerance count stays 0 |

**Coupling findings.**
- The **harness service** is named by R1, R3, R7, R9, R11, R12, R13, R14, R15 and R16: ten requirements. Its restart is designed to be harmless (agents live in the runner). Its *correctness* is the largest blast radius here, so it gets the most tests.
- The **runner** is named by R1, R5 and R10. A runner crash ends agents, so the runner stays small and rarely changes.
- The **task tracker** is named by R13 and by R7 through `ask`/`listen`. Whether a turn has finished comes from the adapter's signal, so a missed Stop hook stalls both kinds of task.
- The **adapter state signal** is named by R1, R7, R13 and R16. One missed hook makes a session look busy, stalls its tasks and hides it from the attention queue all at once. That's why the attention processor also reads BEL/OSC 9 from the terminal stream and raises a *guessed* "stalled" item after 10 minutes: a second, independent path for the promise you care most about.

## Slack connector (D14, MCR-26)

**Status:** first version built on 2026-11-17. On 2026-11-18 these passed live on the owner's workspace: connect, the Socket Mode connection and its reconnect, listening on mentions, delivery to a Claude session, a reply approved in the app, a reply approved in Slack, and a denial in the app with a reason. Not yet run live: the app closed, sleep and wake with catch-up, disconnect, a Codex session as receiver, an automatic post to a second channel, Deny with the Slack button, edit before approval (see "What is built"). Ships in 1.0 as a preview. Tasks: MCR-27 to MCR-40.

### What is built

| Part | State |
|---|---|
| Connect flow: tokens checked with Slack, native confirmation, tokens in the secret store (the Keychain; on Linux the Secret Service, D17 proposed), disconnect | Built. Connect passed live on 2026-11-18; disconnect is not yet run live. On Linux not yet run in the app (MCR-177) |
| Socket Mode connection in the harness service: store, acknowledge, deliver; reconnect; off switch | Built; the Web API side is tested against a fake. The connection, its reconnect and the delivery of a mention passed live on 2026-11-18. Not yet run live: the app closed |
| Channel policies in the app (Slack tab): listen, senders, route, posting, who may post | Built |
| Routing to a session or the Supervisor as inbox data; threads stay with their session | Built, tested. Listening on mentions and delivery to a Claude session passed live on 2026-11-18; a Codex session as receiver is not yet run live |
| Catch-up of channels after a reconnect | Built, tested; not yet run live (sleep and wake) |
| Harness tools `slack_channels`, `slack_reply`, `slack_post`, `slack_post_status`, `slack_thread`; supervisor tool `slack_status` | Built, tested |
| Approval in the app (approve, edit then approve, deny with a reason) and in Slack (Approve, Deny) | Built, tested. Passed live on 2026-11-18: approve in the app, Approve in Slack, deny in the app with a reason. Not yet run live: edit before approval, Deny with the Slack button |
| Sending as the bot, at most once, with the outcome told to the session | Built, tested. Replies approved in the app and in Slack were sent live on 2026-11-18; an automatic post to a second channel is not yet run live |

What differs from this design for now, and why:

| Design | Now | Closes with |
|---|---|---|
| Slack classes in `harness.sqlite`; 30 days of messages | `slack-state.json`, rewritten atomically before any change is acted on; the last 2,000 messages and 500 posts | MCR-30 |
| A pending post is an attention item in the attention list, repeated while unanswered | A badge on the Slack tab, the card in the Slack view and one macOS notification | MCR-35 |
| Route to a new session from a launch profile | Not built: a session or the Supervisor | MCR-32 |
| Catch-up of followed threads; a count of skipped messages | Channels only; "older messages were skipped" without a number | MCR-33 |
| A list of sessions or profiles that may post | The routed session and replies in its threads, or every session (the service takes a list; the app offers these two) | MCR-31 |
| User mentions for channel members by policy | Agent text mentions nobody | MCR-37 |
| Deny with a reason in Slack | Deny without a reason; reasons are given in the app | MCR-36 |
| A fake Socket Mode server in the tests | The connection loop is checked in the live run only | MCR-29 |
| A post tool may return a task (Tasks extension) | It returns an id; the outcome arrives in the inbox | D2 gap, as for the other tools |
| The connector works while the app is closed | True while a session runs. The harness service exits ten minutes after the last session ends, and with it the connection; what arrived meanwhile is caught up at the next start, within the catch-up bound | Owner decision if listening without sessions is wanted |

**Goal.** Hosted sessions receive messages from chosen Slack channels and post replies or new messages to chosen channels. The operator sets, per channel, what is listened to, whose messages reach a session, and what may be posted. A post that policy does not allow automatically waits for the operator.

### Facts the design depends on

Checked against Slack's documentation (docs.slack.dev, slack.com/terms-of-service/api) on 2026-11-17.

| Fact | Consequence here |
|---|---|
| **Socket Mode**: an app-level token (`xapp-`, scope `connections:write`) calls `apps.connections.open` and gets a temporary `wss://` URL. No public endpoint. Up to 10 connections. Slack ends connections itself: `warning` about 10 s ahead, `refresh_requested` every few hours without warning, `link_disabled` when Socket Mode is switched off | One connection. Reconnecting is routine, not an error. `link_disabled` is shown as *refused* |
| Every envelope must be acknowledged by its `envelope_id`. The Socket Mode guide gives no deadline; the 3 s figure comes from the Events API page and Slack's SDK guides. Slack retries unacknowledged events (about at once, after 1 min, after 5 min); `retry_attempt` may be missing | Store, then acknowledge, well inside 3 s. Deduplicate by event id, never by the retry fields |
| Events sent while no connection is open are not documented as replayed; the Events API is "best-effort" and drops events more than 2 hours late | Catch-up from history after every reconnect is required, not optional |
| Interactivity (button presses, modals) arrives over the same connection. `views.open` works; its `trigger_id` expires in 3 s and is single-use | Approval in Slack needs no public URL. A "deny with reason" modal must be opened right after the acknowledgement |
| Bot events cover only channels the bot is a member of: `message.channels` (`channels:history`), `message.groups` (`groups:history`), `app_mention` (`app_mentions:read`), `member_joined_channel` for membership | The operator invites the bot to each channel; the Slack panel lists exactly those |
| `chat.postMessage` needs `chat:write`; the bot must be a member (we don't ask for `chat:write.public`). `thread_ts` replies in a thread. A per-message name or icon needs `chat:write.customize`. No idempotency key exists. About 1 message/s per channel, several hundred per minute per workspace | The session's name goes into the message text, not a custom username. Duplicate protection is ours (pending-post states, history lookup) |
| A direct message to a user: the method reference and the sending guide disagree on posting to a `U…` id. The documented path is `conversations.open` (`im:write`), then post to the `D…` id | Approval messages use `conversations.open` |
| Mentions are `<!here>`, `<!channel>`, `<!everyone>`, `<@U…>`, `<!subteam^…>`. Escaping `&`, `<`, `>` neutralises them in `text`. Plain `@here` in top-level `text` is parsed only with `link_names=1`. **In Block Kit mrkdwn objects auto-parsing is on by default** (`verbatim: false`) | Agent text is escaped, sent without `link_names`, and every block that carries agent text sets `verbatim: true`. That includes the approval message |
| `conversations.history` and `conversations.replies` are Tier 3 (50+/min) for internal customer-built apps. Since 2025-05-29 (existing installs: 2026-03-03) commercially distributed apps outside the Marketplace get Tier 1: 1 request/min and at most 15 messages per call | See "Distribution status" below: catch-up is sized for Tier 1 |
| Socket Mode apps are not allowed in the Slack Marketplace | No way from here to a listed app without a hosted relay |
| Bot tokens don't expire unless token rotation is on, and rotation can't be switched off again. The manifest can set Socket Mode, interactivity, bot events and scopes; the app-level token is created by hand in the app's settings | The manifest leaves rotation off. Connecting takes two pasted tokens |
| From 2027-02-17 Slack answers 403 to a GET or HEAD request that has a body | The HTTP client sends arguments in the query string or uses POST |
| Slack's API terms (2025-10-10) forbid training an LLM on API data and bulk export, for applications offered outside one's own organisation. Nothing found against passing channel messages to a model at inference time in an internal app | Stated in the setup guide (MCR-39); see "Distribution status" |

**Distribution status (open, MCR-40).** The owner's own workspace with an app he created is an internal customer-built app: Tier 3 limits, internal terms. When TEOB HQ ships the manifest as a template to other people, Slack's terms name "a custom Application or Application template" connected to a commercial product, which may put every user's app under the commercial-distribution rules: Tier 1 history limits and the outside-organisation data terms. This reading is ours, not Slack's. Until it is settled, the design must work at Tier 1, and no setup guide for other users is published.

### Outside

| Client | What it does | Tolerances |
|---|---|---|
| **Operator in the app** | Connects Slack, sets channel policies, approves, edits or denies posts, switches the connector off | A post waiting for approval is as visible as a permission prompt. The off switch works at once. No post leaves without the approval its policy requires |
| **Operator in Slack** (phone or desktop, app closed) | Writes to listened channels; approves or denies a post from the bot's direct message | Approving in Slack does exactly what approving in the app does, for the exact text shown |
| **Other people in a listened channel** | Write messages | Their messages reach a session only when the operator put them on the channel's sender list |
| **Hosted agent** | Receives routed messages in its inbox; asks to reply or post | A post request is accepted with an id or refused with a typed reason, never "maybe". It is told the outcome |
| **Supervisor** | Reads Slack state, pending posts and the audit | Cannot approve, cannot change policies (D6 extended) |
| **Slack** | Delivers events over Socket Mode, accepts posts | Its limits and outages. A missed acknowledgement is retried by Slack; events sent while disconnected are not replayed |

What a client still gets when something fails:

| Failure | Operator | Hosted agent |
|---|---|---|
| Slack unreachable, or the Mac asleep | Connector shown *reconnecting*, with the time of the last event | Post requests are still accepted and wait (*pending but signalled*); nothing is delivered |
| Reconnect after a gap | Missed messages are caught up from channel history, marked with their original time; beyond the bound, a count of skipped messages per channel (*correct but late*, then *absent but signalled*) | Same |
| Token revoked or the app removed | Connector shown *refused*, attention item | Posts fail with a typed reason |
| Routed session ended | Message kept, shown as undelivered | — |
| Post outcome unknown (timeout after sending) | Shown as *outcome unknown* until the channel's history settles it | Told "outcome unknown", then the settled result |
| Harness service restart | Pending posts and policies survive | Tools fail for seconds |

### Load

All figures **assumed**; one workspace, one operator.

| Figure | Value | Used at |
|---|---|---|
| Listened channels | ≤ 20 | catch-up cost after a reconnect |
| Followed threads at a time | ≤ 20 | catch-up cost |
| Incoming messages | ≤ 2,000/day, bursts ≤ 5/s | store size, routing rate limits |
| Posts by agents | ≤ 200/day, ≤ 1/min per session | approval load on the operator, Slack's posting limit |
| Stored message bodies | 30 days or 50,000 messages, whichever is less | retention |

Slack's posting limit is about one message per second per channel, three orders of magnitude above this load. Catch-up is where Slack binds. At Tier 1, one history call per minute returns at most 15 messages: 20 channels and 20 threads take 40 minutes for one page each, and a channel that got 150 messages during a night takes 10 calls. So catch-up reads the newest page of each channel first, round-robin, and stops at a bound per channel (default 45 messages or 12 hours); the rest is counted as skipped. At Tier 3 the same catch-up takes seconds. The other binding limit is the operator's attention: at more than a few approvals per hour a channel should move to an automatic policy or stop being a target. One node suffices.

### Data

| Data class | Source of truth | Write acknowledgement | Invariants |
|---|---|---|---|
| **Slack tokens** (bot, app-level) | The system's secret store (`vault.rs`): the macOS Keychain, Windows Credential Manager, on Linux the Secret Service (D17, proposed) | Completion | Never in the harness store, the app's store, exports, logs, the audit, tool results or an agent's environment. A store that cannot be read stops sending and listening and loses nothing |
| **Connection record**: workspace, bot user, operator's Slack user, Slack approval on/off | Harness store | Completion | The operator's Slack user is set only in the app, after a native confirmation |
| **Channel policies** | Harness store | Completion | Changed only from the app. Defaults: listen off, senders = the operator, posting never |
| **Received events** | Harness store | **Receipt**, before the envelope is acknowledged to Slack | One row per Slack event id. Bounded retention |
| **Channel cursors**: last seen timestamp per channel and per followed thread | Harness store | Completion | Only moves forward |
| **Pending posts**: session, channel, thread, exact text, text hash, state, who decided, where | Harness store | **Receipt** on request; every state change is stored before it is acted on | States: waiting → approved → sent, or denied, cancelled, failed, outcome unknown. A post is sent at most once. An approval is valid only for the stored hash |
| **Audit**: routed message, approval, denial, post, refused approval | Harness store | Receipt | Text is referenced by hash; no tokens |

The harness store is still `harness-state.json`, rewritten whole. Slack events and pending posts need receipts, queries and bounded retention, which is the trigger this document already names for `harness.sqlite`. The Slack classes are the first tables of `harness.sqlite`; the existing JSON classes move under their own task.

### Runtime and channels

The connector is a module of the **harness service**. It is never part of the runner (the runner holds no policy and no network) and never part of the app (it must work with the app closed). It holds one Socket Mode WebSocket and calls Slack's Web API over HTTPS. The service's sockets and threads are blocking, so the connector uses blocking clients on its own threads: `tungstenite` for the WebSocket and `ureq` for HTTPS, both on `rustls`; `security-framework` for the Keychain, `windows-sys` for Credential Manager, and on Linux a small Secret Service client of the service's own over `zbus::blocking` (zbus 5), whose one thread per vault answers every call within five seconds and starts no D-Bus call after that, and which dismisses any prompt a reply asks for instead of showing it; the `secret-service` crate is used only for the app's Unlock keyring, the one place a prompt is wanted (D17, proposed). None of them enters the runner's code path. Versions are pinned when MCR-29 adds them.

| Edge | Sync | Guarantee / ordering | Backpressure | Departure |
|---|---|---|---|---|
| **S1** Slack → service (Socket Mode events and button presses) | async | At least once from Slack; exactly once into the store by event id; ordered per channel by Slack timestamp | Events are stored first and routed after; routing is rate-limited per channel and per session, with a visible "held back" count | Reconnect with backoff; catch-up from history (S3) |
| **S2** service → Slack (posts, approval messages, message updates) | sync, HTTPS | At most once per pending post | One queue per channel, about one post per second | Timeout → *outcome unknown* → settled from history, never a blind retry |
| **S3** service → Slack (history for catch-up and thread reads) | sync, HTTPS | Ordered per channel | One call per minute when the app is on Tier 1, otherwise Tier 3; a single queue for all history calls, newest page of each channel first; bounded depth | A 429 answer is obeyed by its `Retry-After` |
| **S4** service → session inbox | existing message path (E6) | Receipt | Existing limits | Session ended: message stays undelivered and visible |
| **S5** agent → harness MCP (`slack_*` tools) | sync, receipt | Caller from peer credentials | Rate limit per session | A pending post outlives the agent's connection |
| **S6** app → service (policies, approve / edit / deny, off switch) | sync | — | — | — |

**Harness tools** (hosted sessions): `slack_channels` (where this session may post, and under which policy), `slack_reply(message, text)`, `slack_post(channel, text)`, `slack_post_status(id)`, `slack_thread(message)` (more of a thread the session was addressed in, bounded, untrusted). A post tool stores a pending post and returns its id at once; it never blocks on the operator. With the Tasks extension it may return a task that completes on the decision. The outcome reaches the session through its inbox. **Supervisor tools:** `slack_status`, pending posts, audit: read only.

**Incoming message.** Stored event → channel policy (listen mode, sender list) → route → inbox message carrying channel, sender name, thread, permalink, original time and text, labelled *untrusted data from Slack* → the existing wake-up (`listen` task, or the fixed notice for agents without Tasks; the notice never contains Slack text). A thread stays with the session that got its first message. Routes in the first version: one session, the Supervisor, a new session from a launch profile (the message is its first inbox item, never argv). Routing to a group waits for D9.

**Outgoing post.** Request → typed refusal or pending post → policy: *never* (refused), *approve each*, *automatic for replies in a thread where an allowed sender addressed this session*, *automatic* → sent as the bot with the session's name, link previews off → outcome to the session and the audit. Text only. Agent text is escaped, sent without `link_names` and with `verbatim: true` in every block, so it cannot mention anyone. A channel's policy can allow user mentions for members of that channel; broadcast mentions stay off in the first version.

**Approval.** Two paths, same effect, first decision wins:

- **App:** a card with session, channel, thread and the exact text. Approve, edit then approve, or deny with a reason.
- **Slack:** the bot opens its direct message with the operator (`conversations.open`) and posts the same content and two buttons there. The press comes back over the same WebSocket. The service accepts it only when Slack names the recorded operator as the acting user, the pending post is still waiting, and the hash carried by the button equals the stored one. After a decision the direct message is rewritten without buttons. Editing stays in the app in the first version.

A pending post is an attention item of its own kind. Today a session carries at most one attention item; posts need a list beside it, shown in the same attention view. Priority: permission > question > ended unexpectedly > **post approval** > stalled > turn finished: a waiting post blocks nobody's process, since the tool has already returned.

### Trust

| Boundary | Risk | Enforcement |
|---|---|---|
| **Slack channel → agent** | Prompt injection: anyone who can write in a listened channel instructs an agent that has a shell as the user | Per-channel sender list, default the operator only; other messages are stored and shown, never delivered. Bot messages are never routed. Delivered text is data labelled untrusted. The session's own permission mode still gates what it does |
| **Agent → Slack channel** | Exfiltration of anything the agent has read; spam; impersonation | Default posting *never*. Per-channel list of sessions that may post. Approval shows the exact text. Automatic policies are a confirmed choice per channel. Posts carry the session's name. Rate limit per session |
| **Approval** | Something other than the operator approves | Only two paths are accepted: the app's control connection, and a Slack button press by the recorded operator for the stored hash. The Supervisor, peers and hosted sessions are refused. Policies and the operator's Slack user change only in the app. What the control connection is worth against a program of the same user is in the next two rows |
| **The app's control connection → service** | A hosted agent that sets out to attack as the same OS user approves a post with any text, or sets a channel to post without approval, and no dialog is shown | **Not enforced; a limit of this design** (security review, MCR-38, finding 1). The native dialogs are raised by the app, not by the service. The service takes the control operations (`slack_decide`, `slack_policy`, `slack_approval`, `slack_connect`, `slack_disconnect`) from any connection whose caller passes its check of the calling program, and a program of the same user can, with effort, hand it a connection that passes. The check fails closed and gives correct attribution for cooperative callers; it does not separate programs of the same user. Closing this needs a secret per launch held by the app, or dialogs raised by the service. Neither is built; the owner decides |
| **`slack-state.json` → service** | A process of the same user rewrites the file (a channel's policy, the operator's Slack user, a sender list, a post as `approved`) and makes the service restart; the service then acts on what it finds | **Not enforced; a limit of this design** (MCR-38, finding 2). The file is loaded without any check; its mode 0600 keeps other users out, not the user's own programs. A post found `approved` is sent as long as its channel's posting is not `never`, which the same edit can set. Proposed and not built: at load, turn every `approved` post back to `waiting` |
| **Slack account as an instruction path** | The operator's Slack account can ask a session to do things, and that session can run commands | Decided with D14: a message from the recorded operator is marked `fromOperator` and read as the operator's request, inside what the session is allowed to do. Messages of other listed senders are data. Taking the operator off a channel's sender list, or the off switch, closes it |
| **Slack account as an approval path** | Whoever controls the operator's Slack account approves posts | It can approve or deny posts and nothing else: no permission prompts, no terminal input, no policy changes. It can be switched off in the app |
| **Approval message** | The text of a post leaves the Mac before it is approved | Off by default (owner, 2026-11-18; MCR-38, finding 4): a new connection has approval in Slack off, posts are approved in the app and no text leaves the Mac before a decision. Only when the operator switches it on, which the app asks about in a native dialog, does the operator's direct message with the bot hold the text of every post that waits, denied ones included. Switching it off stops new messages; what was already sent to that direct message stays in Slack. A connection made before this default keeps its stored setting |
| **Tokens** | An agent posts or reads directly with the bot token | The secret store only; never returned by any tool or written to a log. On Windows and Linux the store itself does not stop an agent that looks: any program of the user reads it while it is unlocked (D17, proposed) |
| **Loops** | Two bots answering each other; an agent answering itself | Bot messages and the bot's own posts are never routed; rate limits per channel and session |

The finding of section 05 holds here too. A **hostile** hosted agent runs as the same OS user: it can reach the service's socket, and with the user's login Keychain unlocked it may be able to read the tokens the service stored. On Windows and Linux it can: Credential Manager and the Secret Service keep no rule per program (D17, proposed). The enforcement above binds cooperative agents and gives correct attribution. Stated plainly, as the security review of 2026-11-18 found it (MCR-38): against a message from Slack, and against a hosted agent that uses its tools, the table holds; against a hosted agent that sets out to attack as the same OS user it does not. Such an agent cannot approve, change a policy or reach a token through any harness or Supervisor tool. It can read `slack-state.json` and `harness-state.json` (message bodies, policies, the audit), rewrite `slack-state.json`, and pass the socket's caller check with effort: the two rows marked "not enforced". MCR-38 states what a Keychain access control list on the items does and does not add.

### Failure: how each promise is reached

| Promise | Mechanism | Test |
|---|---|---|
| No post without the approval its policy requires | The sender takes only pending posts in state *approved* or allowed by policy; the approval paths are the only writers of *approved* | Approval from the Supervisor surface refused; zero-tolerance count |
| An approval covers the exact text | Hash stored with the pending post, carried by the Slack button, compared on every decision | Edit after approval voids it; replayed button payload refused |
| A post is sent at most once | State stored before sending; on a timeout the post becomes *outcome unknown* and is looked up in history before anything else | Fake server accepts, then drops the connection: one message |
| An event reaches a session once | Event id is the store's key; the envelope is acknowledged after the write | Duplicate and retried envelopes |
| Messages sent while disconnected arrive | Catch-up from the channel cursors after every reconnect and service start, bounded; skipped counts shown | Sleep and wake with the fake server |
| A stranger's message reaches no session | Sender list checked in the service before routing | Message from a user outside the list |
| The connector can't hurt sessions | Own threads, own store tables; every call to it from the session path is non-blocking | Connector panics and hangs under test; sessions and tasks continue |
| Off means off | The switch stops the WebSocket, cancels waiting posts with a typed reason and empties the send queues before it returns | Post approved, switch turned off before sending: not sent |

### Operations

Zero-tolerance counts added to the harness panel: **posts sent without the approval their policy required** · **approvals accepted from anything but the app or the recorded operator in Slack** · **Slack events acknowledged but not stored** · **messages delivered to a session from a sender outside the channel's list**. The Slack panel shows the connector's state, the last event's time, held-back and skipped counts, pending posts and the audit. Flags: connecting Slack is a permission flag (native confirmation, like the harness grant); the off switch and "approval in Slack" are operations toggles.

### Traceability

| Requirement (testable) | Mechanism | Verified by |
|---|---|---|
| S-R1 Messages from chosen channels and senders reach the routed session, with the app closed | connector in the service, policies, routing, existing wake-up | live: the operator's message wakes a Claude Code and a Codex session |
| S-R2 Nothing from other channels or senders reaches a session | policy check before routing | sender and channel tests |
| S-R3 Agents reply in threads and post to chosen channels as a bot | `slack_reply`, `slack_post`, sender | live post with the session's name |
| S-R4 The operator controls listening and posting per channel, and can stop everything at once | policies, off switch | policy tests; off-switch test |
| S-R5 Only the operator approves, in the app or in Slack, and only the exact text | two approval paths, hash, refusals | refusal tests; zero-tolerance counts stay 0 |
| S-R6 Credentials stay on this computer, and no harness output carries them | the secret store, no token in any output | search of the config dir, logs and tool results |
| S-R7 No message is lost or duplicated without a signal | receipt before ack, event id, catch-up, skipped counts | fake-server tests |
| S-R8 A post is never sent twice | pending-post states, history lookup | timeout test |

**Coupling.** The pending-post state machine is named by S-R3, S-R5 and S-R8: it gets the most tests, including a service stop between every pair of steps. The policy check is named by S-R1, S-R2 and S-R4. The connector adds one requirement to the harness service (network access and a secret) and none to the runner.

### Delivery order

MCR-27 design → MCR-28 connect and Keychain → MCR-29 connector → MCR-30 store → MCR-31 policies UI → MCR-32 routing → MCR-33 catch-up → MCR-34 tools → MCR-35 approval in the app → MCR-36 approval in Slack → MCR-37 sending → MCR-38 security review and live run → MCR-39 release fit. MCR-40 (distribution status under Slack's terms) gates MCR-39's setup guide, not the owner's own use. Listening is usable after MCR-33, before any post can be sent.

### Risk register (Slack)

| Assumption | Decision it supports | How to settle it |
|---|---|---|
| The harness service can use the Keychain and the network as a LaunchAgent, and as the helper outside the store (MCR-16, MCR-19) | D14 | Spike in MCR-28 |
| A Keychain access control list keeps other processes of the same user from reading the tokens without a prompt | Token row of the trust table | MCR-38 |
| On Linux a desktop keyring runs and is unlocked whenever the service needs the tokens | D17 | Live check of MCR-177. Headless, over SSH and after logout it is not: out of scope |
| The load figures | Retention, approval load | Measure after a month of use |
| Apps created from our manifest count as internal customer-built apps | Tier 3 history limits; the terms that apply to users' data | MCR-40: read the terms with the owner, ask Slack if unclear. The design holds at Tier 1 either way |
| The acknowledgement deadline in Socket Mode is 3 s | Store before acknowledging | Measure store latency in MCR-29; it is a local write |
| The operator answers approvals within minutes | "approve each" as a usable policy | Watch the age of pending posts; otherwise prefer the thread-reply policy |

## Memory server (D16, MCR-49)

Slice 1: one remote memory, the same for every session.

| Part | State |
|---|---|
| `memory.rs` in the harness service: sign-in, token holder, MCP client over streamable HTTP, router | Built, tested against a fake authorization and MCP server on loopback |
| `agent-mcr --memory-mcp`: a session's stdio to the service (`{"op":"memory"}`), through the same bridge as `mcr` | Built |
| Registration as `mcr-memory` for Claude (`claude-mcp.json`, `mcp__mcr-memory` allowed) and Codex (`-c mcp_servers.mcr-memory.*`, on Windows too) | Built. Codex 0.170 lists a server passed with the hyphenated key (`codex mcp list`), checked 2026-11-19 |
| Connect and Disconnect in Settings → Memories, after a native dialog | Built |
| The sign-in in the Linux desktop's Secret Service, and Unlock keyring in the app (D17, proposed; MCR-177) | Built, tested with an in-memory vault and a fake keyring. Live on 2026-11-26: the vault's code, run by hand from the tests, reached gnome-keyring and was told "locked". On 2026-11-27 the service's own client (review c17406) passed `live_keyring` against an unlocked gnome-keyring: keep, read, replace and remove, no prompt. The unlock waits for the owner at the desktop (`live_unlock`, by hand) |
| Onboarding (MCR-196): a client name per person, the organisation and the person of the sign-in, the missing default memory, the connect card in the Live list | Built, tested against the fake memory service and in Vitest. Not run against the memory service of MEM-735 (not deployed: MEM-740) |
| A live run with the operator's sign-in | Not done: it needs a build that runs as the service |
| A preview (MCR-246): off on a fresh install, "Use memory" in Settings, the address entered by the person, no `mcr-memory` server while off, an earlier sign-in kept as on at its address | Built, tested against the fake memory service and in Vitest. The owner's install's migration is not run live |
| The working rules for agents in the server's instructions and the launch note, and the agents' own notes off while memory is on (MCR-783, `docs/architecture/memory-guide.md`) | Built. Not run live: `docs/TESTING_PLAN.md` F20 |
| Several memories, the local backend, allow-list and pins, per-session identity, the command form for sessions without MCP | Not built |

How it holds together:

- **One holder of the sign-in.** The refresh token is spent by its use, and the memory service revokes the whole grant when a spent one comes back. So only the service refreshes, under one mutex, and the rotated token is written to the secret store before the new access token is used. A renewal is never given less time to fit a call: when a call has little time, the renewal runs on beside it and is kept. A refresh that the authorization server refuses with `invalid_grant` ends in the state `signed_out`; it is not tried again, and only the operator signs in again. Any other refusal keeps the sign-in.
- **Where a token goes is kept with the token.** The authorization server's addresses, and the memory service's own (`resource`, MCR-246), are in the secret store next to the client id, not in `memory-state.json`, which any process of the person can write. That file keeps the address the person entered, for the field and the next Connect only. A sign-in of this build is kept under names an earlier build does not read (`<account>.2`): an earlier build sends any token it finds to the address it had built in. What is read back is held to the rule of the sign-in again before a token leaves.
- **A store that cannot be read is not a missing sign-in** (MCR-177). Only the store's own "not found" counts as missing, and only that signs out. A locked keyring, a refused prompt, a store that does not answer or holds a value that is not text keeps the sign-in and shows the reason as the connection's problem. A disconnect revokes only what it could read, and says what stayed behind.
- **A failed write keeps the sign-in** (review c17406 of MCR-177). An access token the store did not keep goes to the call from the server's answer, and the next call renews. A rotated refresh token the store did not keep is held in memory, renews next in place of the spent one, is written again at the next call, and is the one a disconnect revokes; after a restart in between, the spent one in the store is refused with `invalid_grant` and signs out as usual. A kept description that cannot be read, or that would send a token elsewhere, keeps the sign-in, sends no token, and asks the operator to connect again; a disconnect then says that it could not revoke the grant. Nothing is removed in any of these, and the problem stays shown until a write succeeds: as its own kind, saying that memory works and calls go through (and, while a rotated token is held in memory only, that a restart of the service would need a new Connect), not as a store that cannot be read, which offers the unlock.
- **A disconnect fits in the app's ten seconds.** The nine seconds count from the request, a wait behind a renewal or a sign-out that holds the store included. The store is read and emptied in one step that gets three seconds of its own, however little of the nine is left (and three more, to delete only, if it used them up), and the revocation after it gets what is left of the nine, or seven seconds of its own when that is under two; the disconnect answers within its nine seconds while both go on by themselves (MCR-439). What did not happen in time is said as before.
- **Errors are logged in this program's words.** Of the keyring's own answer the log keeps the D-Bus error name, never the message, which the keyring writes and which may hold the credential it was given.
- **Nothing waits for a call that is under way.** A disconnect, a sign-out and a new sign-in each move a counter. A renewal, a code exchange, the tool list and the MCP session carry the number they started under; what comes back under an old number is not kept, and a refresh token that arrives so is revoked. Keeping and removing tokens look at the number in one step, under a mutex that is never held across the network.
- **The sign-in.** Discovery follows RFC 9728 and RFC 8414. The token, registration and revocation addresses must be the issuer's own, every address is https, and redirects are not followed, so a token is never sent anywhere else. The answer comes to `127.0.0.1` on a port that listens for that one sign-in, at most five minutes. It must carry the `state` that was sent and the issuer's `iss` (RFC 9207): without `iss`, or with another, the sign-in ends and nothing is kept.
- **Who may call.** As for `mcr`, the caller is the hosted session its process descends from, by the kernel's word. Anybody else gets a server that lists nothing and says why. The session's id is written to the service's log with the tool's name, and is not sent to the memory service.
- **Not connected is said, not hidden.** The server always answers `initialize`. Its instructions say that memory is not connected and that the operator connects it in Agent MCR; `tools/list` is empty and a call is a tool error with the same words. `listChanged` stays false, so a running session gets the tools at its next restart.
- **A session's start is not held up.** `initialize` waits four seconds for the memory service's own instructions, and a service that could not be reached is not asked again by the next sessions for twenty seconds. Sessions that start together, as after a service restart, share that one wait.
- **The default memory does not fail open.** Whether a tool takes `memory` is read from its schema. A call whose tool list cannot be had is refused, because the memory service would otherwise pick a memory of the operator's account itself. `null` counts as no memory given.
- **What memory returns is data.** The server's instructions say so in front of the memory service's own, which are passed on under "From the memory service".
- **No model key.** The teob memory reports it as a failed tool result, not as an HTTP status. The result goes to the agent as it is, and the fact is kept as the connection's last problem for the operator.
- **A name per person** (MCR-196, owner's decision of 2026-11-28). The memory service records the registered client's name as the author of entries and the holder of work claims, so every install registering as "Agent MCR" was one author. A new connection registers as "Agent MCR (<name>)": the name is pre-filled from the computer's account name (`account_name`: the account database, `USER`, `LOGNAME`, on Windows `USERNAME`, then the home folder's last part), shown and editable before sign-in, and cleaned in `name_part` (letters and digits, single spaces, `.`, `-`, `_`, at most 40 characters; spaces become `-` around ` of ` and ` for `; "client" alone is no name), so `@`, `:` and parentheses never reach the service's readers of rendered authors. An empty name registers plain "Agent MCR". The native dialog names the exact name and says it is a label the person chose, not a proof of who they are. A live connection is never registered again: it keeps its name until the person disconnects and connects again, and a connection made before shows plain "Agent MCR" with how to get a name. A service of an earlier build sends no `suggestedName` and takes no name: the app then shows no field and the dialog claims no name. Claims an install held under the old name are not renewable under the new one and run out by their lease; each person's agent is a separate source for promotion.
- **Who and where are shown, never followed.** The token answers of the memory service of MEM-735 carry `organisation` and `person`; every answer (exchange and renewal) sets them in `memory-state.json`, cleaned (`shown`: whitespace collapsed, control and direction-format characters dropped, at most 120 characters), and an answer without them (`null`, absent, or not a string) clears them. They go at sign-out, disconnect and a sign-in's start or failure; the chosen name stays. The file is cleaned again when it is read, and nothing in it decides where a token goes: that is still the description in the secret store and the endpoint. Settings says "Connected to <organisation> as <person> at <endpoint>".
- **A missing default memory is said, never guessed.** The app asks (`memory_status` with `check`) only while Settings is open: when it opens, at the first read that shows a connection, and at the window's focus while connected. The service then calls the memory service's `memory_classes` through its own MCP session, within six seconds, at most once a minute per sign-in (a failed ask counts), with no lock held across the network, and keeps the answer for the sign-in that asked only. `reaches` reads `structuredContent.classes[].class` and nothing else: an error, another shape, a row without a class or a page with more after it says nothing. Only a well-formed list without `mcr-agents` sets `defaultMemoryMissing`, a status member rather than a `problem` (that is one slot, and an organisation can lack a model key as well), and Settings then shows what it means and that an owner creates the class in the memory console. The sign-in itself never asks.
- **One status for the window.** `src/memoryConnection.ts` holds the status for Settings and the Live list's connect card: one poll while a sign-in is under way, a read when either is shown and on focus. The card ("Connect team memory", after the background gate, while memory is not connected) has the name field, "Sign in with GitHub…" and "Not now"; "Not now" is the Live list's `memoryCardDismissed`, reset by a read that shows memory connected, so the card returns after a sign-out.

Facts the design depends on, as the memory side gave them on 2026-11-19 (teob-ai `703c5d8b`): registration is stateless and accepts a loopback redirect with any port; the access token lives one hour; every refresh rotates the refresh token; the server keeps no MCP session and answers in JSON.

## Agent profiles in the app: approval and editor (D18 proposed, MCR-126)

**Status:** design of 2026-12-08, revised twice the same day ("Revision 3", which comes first and replaces parts of what follows). Nothing of it is built. It continues MCR-126, whose service slices (P1 facts, P2 launch by profile) are built and described in `docs/architecture/profiles.md`, "Agent profiles". It has no issue of its own yet. Three points wait for the owner; they are listed under "Open for the owner".

**Goal.** The operator makes, changes and approves agent profiles in the app: role, agent, model, effort, permission mode, tool rules, contract and limits, without writing TOML by hand. A profile file that anything else wrote or changed is used only after the operator has seen what it sets and approved that exact text.

### Revision 3 (owner, 2026-12-08): one roles file, two views, no approval

The owner read the first design and its second revision the same day and made it simpler each time. What holds now, in the owner's words: a lineup of roles like Supervisor, Lead and Validator, which the person customises. Only the Supervisor is built in, and because there is always a Supervisor it cannot be deleted. All roles are one YAML file. The screen switches back and forth between a form view and a YAML view of that file. A role is edited in a modal dialog: choose one of the provided agents, then the initial model and effort, then the permissions, and save. A role holds its definition and the skills that are forced for it. Permissions are a part of their own, with the choices of the chosen agent type. Nothing is reviewed or approved. No role is marked as built in or as the person's own.

This revision comes first and replaces the design below wherever the two differ; "What revision 3 replaces" lists where. The sections below stay as the record of the first design, until the owner signs and the section is rewritten as one.

#### The roles file

One file, `<config dir>/roles.yaml`, holds every role.

```yaml
roles:
  supervisor:               # always there; cannot be removed
    label: Supervisor
    agent: claude
    model: opus
    effort: high
    skills: [main-line, discovered-work, close-out]
    permissions:
      mode: acceptEdits
  lead:
    label: Lead
    rules: lead             # the harness's own rules for a lead; leave out for none
    definition: |           # the role in your words; it comes after the harness's rules, which win
      Lead one track. Give each task to an implementer and have a
      validator check the commit before you merge.
    skills: [main-line, discovered-work, close-out]
    agent: claude           # one agent per role; every agent is on (MCR-406)
    model: opus             # what the session starts with
    effort: high
    permissions:            # the choices are the chosen agent's own
      mode: acceptEdits
      plan_first: true
      push: delivery
      deny_sets: [force-push]   # sets of rules the harness holds
  validator:
    label: Validator
    rules: validator
    skills: [review-commit]   # written below
    agent: codex
    effort: high
    permissions:
      mode: workspace-write
      worktree: scratch
skills:                     # skills written in the role dialog; a role names those it loads
  review-commit:
    description: How to review one commit against its issue
    text: |
      Read the issue first, then the diff. Run the tests that changed.
      Say APPROVE or REQUEST CHANGES, naming the lines you checked.
```

| Part | Holds | Rule |
|---|---|---|
| the key (`lead`) | The role's name: lower-case letters, digits and `-` | Unique in the file. `supervisor` is always there |
| `label` | What menus show | One line |
| `rules` | `lead`, `validator`, `implementer`, `sre`, `backlog`, or left out | The harness's own rules, contract and tools for that kind, as `Role` gives them today. A new role has none (`custom`). The Supervisor's are fixed and not written |
| `definition` | The role in the person's words, at most 16 KB | After `ROLE_COMMON` and the rules' part, which win. Read through `guide` and, in Claude Code, the skill `agent-mcr:role`; never typed into a terminal |
| `skills` | Names, at most 16 | Each one written in this file (the top-level `skills:`) or installed for the agent by its own means. See "Skills" |
| top-level `skills:` | Per skill: `description` (one line: when to load it), `text` (Markdown, at most 64 KB) | Shared: a skill named by two roles is one entry |
| `agent` | One agent | Any agent (MCR-406: none is turned off). The Supervisor's is one that can supervise (`can_supervise`: agent with MCP and supervision); a save that changes it asks first |
| `model`, `effort` | What the session starts with | Only what the agent takes; see "Models and efforts from the agents" |
| `permissions` | `mode`, `plan_first`, `push`, `deny_sets`, `deny`, `only`, `worktree` | `deny_sets` names sets of rules the harness holds (`push-and-merge` is `NO_DELIVERY_DENIES`, with more spellings added at launch, MCR-799; `force-push` is the fourteen `FORCE_PUSH_DENIES`), so a fix to a set reaches every role; `deny` is the role's own rules. The chosen agent's own modes. No bypass mode, no `auto`, no allow list, no extra arguments: `profiles::check` decides, as today |

A role runs on one agent. The same job on two agents is two roles (`validator` on Codex, `validator-claude` on Claude Code), which is what today's nine profiles are.

**Seeded, not built in.** When there is no `roles.yaml`, the app offers the roles compiled in: `supervisor`, `lead`, `lead-codex`, `validator`, `validator-claude`, `implementer`, `implementer-codex`, `backlog`. Until MCR-25 there was an `sre` too, and some roles named skills, servers and reservations of ours; a file saved then keeps them. Once saved, they are ordinary entries: edited, renamed, deleted. Only `supervisor` cannot be removed, and its rules cannot be changed. A file without it, or a file that cannot be read, leaves the compiled Supervisor in use and the screen says what is wrong, with the line.

**From a role to a session.** `roles::expand` gives one `AgentProfile` per role, with the id `<rules>@<name>` (`validator@validator-claude`, `custom@notes`), and each passes `profiles::check`. A role that fails is not offered and is listed with its fault; the others are not touched. The launch path, `lower_of`, `below` and the pins work on what they work on today. The ids of today's profiles (`lead@claude-opus`) keep working through a fixed table of old id → seeded role, for as long as that role is in the file.

**YAML is a new format here.** Neither the Rust nor the JavaScript side has a YAML library today. The first slice adds one to the Rust side, chosen then with a check of its maintenance and its dependencies, and used strictly: unknown keys refused, no anchors, aliases, tags, merge keys or second document. The page does not parse YAML: on a switch of view Rust turns text into fields or fields into text.

#### The screen

Settings → **Roles**, with two views of the same draft and one Save.

```
Roles                                   [ Form | YAML ]      [Add a role…]   [Save]

  Supervisor                       │  Lead
  Claude Code · opus · high        │  Role ............ name, label, harness rules
▶ Lead                             │  Definition ...... text
  Claude Code · opus · high ·      │  Skills .......... list, add, editor
  pushes and merges                │  Agent ........... one of the provided agents
  Lead Codex                       │  Model and effort
  Codex · high · pushes and merges │  Permissions
  Validator                        │  In short
  Codex · high                     │                                [Delete role]
  …                                │
```

- **Form view** is master and detail: the lineup on the left, the selected role's form on the right. A row is selected by a click or the arrow keys; rows carry no buttons. "Add a role…" adds a role to the lineup and selects it.
- **YAML view** is the whole file as text, editable. A switch back to the form goes through Rust: text that does not parse, or a role that fails the check, keeps the person in the YAML view with the fault and its line.
- **Save** writes the file whole (temporary file, then rename). There is no dialog and no approval. A session that runs keeps the text it was started with (its pin) until it is restarted with `refresh_profile`.
- Comments typed in the YAML view are kept as long as the file is saved from there. A save after a change in the form writes the file anew, without them, and says so first.
- No row is marked as built in or as the person's own. Delete is part of the form ("Delete role" at its foot); the Supervisor's form has none, and says why.

#### The role form

The detail of the form view, the same for a new role and an existing one, read from top to bottom:

1. **Name and label.** For the Supervisor the name is fixed.
2. **Harness rules:** none, or one of the kinds. Fixed for the Supervisor.
3. **Definition**, a text box.
4. **Skills:** the skills the role loads, each marked as written in the file, installed for the chosen agent, or missing. "Add a skill" picks one of the file's, one installed for the agent, or a new one; a written skill opens in an editor of its name, description and text, which says which other roles use it.
5. **Agent:** one of the provided agents; every agent is on (MCR-406), and Settings → Agents says which are installed. A role is offered in a start menu while its agent is installed. There is no way to add an agent of one's own here.
6. **Model and effort** for that agent: a picker where the agent lists its models, free text always.
7. **Permissions** for that agent: its own modes, "Show me its plan first" where it can, push for a role with a lead's rules, the deny presets and "More rules" where it takes tool rules. A change of agent clears what the new agent cannot take and says which.
8. A short **"In short"** block says in fixed sentences what the role may do (the sentences of "The approval dialog" below, now shown in the form instead of a dialog).
9. **Delete role**, at the foot, takes the role out of the draft and selects the next one. Not for the Supervisor.

A change in the form goes into the draft at once; nothing is on disk before Save.

#### No approval: what that changes

The first design, and the service today, use an operator's file only when its content hash was approved after a native dialog (`profile-approvals.json`, `profiles::approve`, the `not_approved` list). The owner's decision of 2026-12-08 takes that away for roles: `roles.yaml` is read as it is.

What follows from it, stated plainly:

- Every agent runs as the owner's user and can write `roles.yaml`. An agent that was asked to, was mistaken, or follows injected text can change any role, and the next session started under that role runs with the change. Nobody is asked.
- What still bounds a role is `profiles::check`: no bypass or danger mode, no `auto`, no extra arguments, no allow list, a delivering role only with a lead's rules and the force-push denies. And `lower_of`: an executor is never wider than the session that creates it. Inside those bounds a file edit can turn `manual` into `acceptEdits`, drop deny rules, add `push: delivery` to a role with a lead's rules (on Claude Code that pushes and merges without asking), or rewrite a definition.
- The rules that say otherwise must change with the code: in `CLAUDE.md` (its text is now in `AGENTS.md`), "load a profile by id only, an operator file only when approved" and "only the operator … approves operator profile files"; in `docs/architecture/profiles.md`, the approval paragraph of "Agent profiles". Operator files in `profiles/*.toml` and `profile-approvals.json`, for which no build ever had an approval screen, are retired.

#### Keeping agents out of `roles.yaml`

On one user account every program the owner runs can write what the owner can, agents included: the check bounds what a role may hold, not who writes the file. With skills written into it (see "Skills"), an edited skill is instructions to every session of that role, so the file matters more than a profile did. Three layers, cheapest first.

1. **The agents' own guards** (R1). An agent that asks before writing outside its folder stops itself:
   - Codex: its `workspace-write` sandbox lets Codex and the commands it runs write only inside the session's folder and its writable roots; a write to the config folder waits for the operator at its prompt. It is an OS sandbox, so it holds for any command Codex runs. `read-only` writes nowhere.
   - Claude Code: every launch on Unix gets a deny rule for the config folder (`Edit` of it, by absolute path, which covers every file tool that writes). A shell command that writes there is not caught by a rule, but asks the operator as every command does in the modes `check` allows; the pre-approved delivery commands write nothing there. Whether Claude Code's own command sandbox can confine writes to the folder, which would close the shell path too, is checked in R1 against its version.
   - Qwen Code: whether `auto-edit` asks before an edit outside the folder is checked in R1.
   - OpenCode, Pi, Antigravity: the harness sets none of their permissions, so nothing here keeps them out.
   - `session_create` refuses a session folder that is the config folder or contains it. *Not built in R1:* "contains it" would refuse every session in the home folder, and the launch tests use the config folder as their session folder; open point 2 below.
2. **A notice for a change made outside the screen** (owner: yes; R1). *As built:* after Save the app asks the service (`roles_saved`), and the service reads the file itself and keeps its digest in the secret store (`cc.lambdahouse.agent-mcr.roles`), so the store is reached by one process only and the app sends no digest. The Roles screen asks `roles_changed` when it opens and says "roles.yaml changed outside this screen", with "I read it; it is mine" (`roles_accept`); a store that does not answer is said as not known, never as unchanged. The mark on a session's row is not built yet. The design as first written: On Save the app stores the digest of the bytes it wrote in the secret store, as an item of its own (the app writes, the service reads, as for Slack tokens; on macOS another program cannot change that item without a Keychain prompt). Before every launch under a role the service compares the file with it. A difference blocks nothing: the Roles screen says "Changed outside this screen on …" with what changed, a session started under the changed file carries the mark "role file changed outside the app" in its row, and Save or "Keep as it is" stores the new digest. A locked Keychain is said as "cannot compare". On Windows and Linux the store keeps no rule per program (D17), so a program that sets out to can update the digest as well: there the notice catches mistakes, not intent.
3. **A wall, if wanted later: the file owned by the administrator.** `roles.yaml` lives in a folder only an administrator can write (`/Library/Application Support/Agent MCR/`; `%ProgramData%` on Windows), and the app saves it through the system's administrator prompt (password or Touch ID; UAC). No program running as the owner changes it without that prompt. The cost is a prompt at every Save and a privileged step in the app; and a hostile program can draw a fake prompt to fish for the password, so one is answered only right after pressing Save. Not in R1 to R3: the open point below.

Not chosen: signing the file with a key in the secret store. The app would have to read a secret, which the rules forbid, and on Windows and Linux any program of the user reads the key.

#### Models and efforts from the agents

Measured on the owner's Mac on 2026-12-08:

| Agent (version) | Its own list of models | Efforts | What the adapter passes today |
|---|---|---|---|
| Codex (codex-cli 0.174.0) | `codex debug models`: JSON, one entry per model with `visibility` and the efforts that model supports | Per model, in the same JSON (`low` to `max`, some also `ultra`) | Model, and `low` to `xhigh` |
| OpenCode (2.4.5) | `opencode models`: one `provider/model` per line (13 here) | Not listed | Nothing: its start takes no model flag |
| Antigravity (`agy` 1.5.25) | `agy models`: id and name per line (4 here, the effort is part of the id). It prints "Fetching available models…" | `--effort low` to `max` in its help | Nothing. Its help has `--model`, `--effort` and `--mode accept-edits\|auto\|plan` |
| Claude Code (2.1.339) | No list command. Its help names aliases (`fable`, `opus`, `sonnet`) and takes a full name | In its help: `low` to `max` | Model, fallback, `low` to `max` |
| Qwen Code (0.29.4) | No list command; `-m` takes a name | None found | Model, fallback |

So: yes for three of five. `Adapter::catalog()` runs the agent's own list command where it has one and reads its output; the others keep the adapter's fixed list and free text.

- It runs only on the person's action (opening a model picker, or **Refresh**), in the app, with the agent's command as the launch profile names it, for at most ten seconds. The result is kept in the app's memory with its time and the agent's version, and in no file.
- Its output is data from another program: at most 200 models, each id through `model_id`, each name through `shown`. Nothing of it reaches a command line except a model id the person chose, which `check` validates like typed text.
- A list command asks the agent's vendor over the network. That is the agent's request, as in any session, not the app's (MCR-24).
- The catalog narrows what the picker shows. It does not widen what the harness passes: an effort the adapter does not pass (`max` and `ultra` for Codex today) is shown as "not passed by Agent MCR yet". Passing it is a change to the adapter, with its own check of that agent's version.
- `codex debug models` is a debugging command and may change. A list that cannot be read leaves the fixed list and free text, and says so.
- For OpenCode and Antigravity a list alone sets nothing. R2 proposes that the Antigravity adapter passes `--model` and `--mode` (never `auto`); OpenCode stays as it is until its start takes a model.

#### Skills

**Today.** Nothing is typed or pasted into a session for its role. At each launch the harness writes a plugin folder per role into the config folder (`claude-plugin-<role>`: the skills `agent-mcr:peers`, `agent-mcr:reporting` and `agent-mcr:role`, whose text is `role_guide`; `role_plugin` and `write_tree`) and passes it to Claude Code with `--plugin-dir`. Codex gets one fixed paragraph as `developer_instructions` (`PEER_NOTE`) and reads its role guide through the `guide` tool of the `mcr` server. An agent loads a skill when its description says to; nothing checks that it did. A profile's `context.skills` are names shown in `whoami` and nothing else.

**Now (owner, 2026-12-08): skills are written in the role dialog and reach a session the same way.**

- The file holds skills under a top-level `skills:` map: a name, a one-line `description` (when to load it) and the `text` in Markdown, at most 64 KB each. A role names the skills it loads. A skill named by two roles is one entry, and its editor says which roles a change reaches.
- A role may also name a skill installed for its agent by the agent's own means (today's `main-line`, `discovered-work`, `close-out`). Those are names only. Before a launch the service looks for them where that agent keeps skills (the places `agent.rs` already knows: `~/.claude/skills` and plugins, `~/.codex/skills`, `~/.qwen/skills`); a missing one refuses the launch with its name and the place.
- **Claude Code:** each written skill of the role goes into the role's plugin folder as `skills/<name>/SKILL.md`, written from the file at each launch beside `agent-mcr:role` and passed with `--plugin-dir` as today. It is loaded as `agent-mcr:<name>`. A copy changed in that folder is written again at the next launch.
- **Codex and Qwen Code:** the `guide` tool gives the role's written skills after its role guide, and a new tool `skill(name)` gives one. Codex's fixed paragraph gains one fixed sentence that names them (names only, through the name check).
- **OpenCode, Pi, Antigravity:** they get neither the plugin nor the `mcr` server from a launch, so a role with written skills on them is refused with that reason.
- **"Forced"** works as the role guide does today: `agent-mcr:role` begins "Load these skills before anything else: …", and Codex's sentence says the same. Skill text is never typed into a terminal and never put on a command line. A mark for a skill that was not loaded by the end of the first turn needs Claude Code's hooks and comes later.

#### What revision 3 replaces

| Below | Now |
|---|---|
| An operator's unit is a profile file, approved by content hash after a native dialog | One file `roles.yaml` for every role, read as it is. No approval, no review, no waiting state |
| Nine built-in profiles that are never edited | Only the Supervisor is fixed. The other eight are seeded into the file once and are ordinary roles from then on |
| Tab "Agent profiles", an editor form per profile, `agent_profile_*` commands | Tab "Roles" with a form view and a YAML view of one draft, and a role dialog. Commands: `roles` (read), `roles_check` (draft or text in; fields, text and faults out), `roles_save` |
| The native approval dialog and its lines | The same fixed sentences, as the "In short" block of the role dialog |
| `approve` with a digest, "Keep the approved version", the waiting count | Gone with the approval |
| The trust table's rows on approval | "No approval: what that changes" above. The rows on the page's commands, the model field and links still hold |
| Model as free text only | A picker from `Adapter::catalog()` where the agent has a list |
| `context.skills` as names | Skills written in the role dialog and shipped like the role guide, or installed skills checked by name |
| Slices E1 to E4 | R1 to R3 below. `[menu]` with its offers, flows, `auto` and `feature-branches` are parked |

#### Delivery order (revision 3)

| Slice | What | Owed after the owner's build |
|---|---|---|
| **R1** Roles | `roles.rs`: the file, the seed, `expand`, the old-id table; the YAML library; `load` reads roles; the tab with both views, the role dialog, Save; the approval code and its rules retired; the agents' guards for the config folder and the change notice. **After R1 the person edits roles** | Change the Lead's effort and start a lead; add a role on Codex and start it; break the YAML and see the line; delete a role |
| **R2** Ask the agent | `Adapter::catalog()` for Codex, OpenCode and Antigravity; Refresh; efforts per model; the Antigravity adapter passes `--model` and `--mode` | The pickers show each agent's own list; a list that fails leaves free text |
| **R3** Skills | The top-level `skills:` map; the Skills part of the role dialog with its editor; written skills into Claude Code's plugin folder and through `guide` and `skill`; the presence check of installed skills; the first sentence of the role skill | A role with a written skill starts on Claude Code and on Codex, and each session can quote it; a missing installed skill refuses the start with its name |

#### Decided (owner, 2026-12-08, on revision 3)

1. "Harness rules" stays a field of a role.
2. A notice when the file changed outside the screen: yes. See "Keeping agents out of `roles.yaml`".
3. The app asks the agents for their lists of models and efforts, on a click.
4. Skills are written in the role dialog and reach a session the way the role guide does today. See "Skills".
5. No compatibility with an older build: an earlier build restarts a session of a role without its role.

#### Open for the owner (revision 3)

2. **A session in the home folder or above the config folder** (R1 open). Codex's `workspace-write` there may write `roles.yaml`. Refuse such folders for role sessions, refuse them for all, or leave them with the notice?
1. **A wall for `roles.yaml`.** Layers 1 and 2 of "Keeping agents out of `roles.yaml`" go into R1. Should the file later be owned by the administrator, with a password or Touch ID prompt at every Save?

### What is there today

| Part | State |
|---|---|
| `AgentProfile`, the allow-list `check`, nine built-ins, `load` with its `invalid` and `not_approved` lists | Built |
| Approval by content hash (`profile-approvals.json`, `profiles::approve`) | Built and tested, but nothing in the app calls `approve`. So no operator file can be used today |
| Pins of launched versions (`.versions/<id>/<digest>.toml`), `refresh_profile` | Built |
| Start menus list the usable profiles (`picker` in `harness_status`, while the supervision preview is on) | Built |
| Supervisor tool `profiles_list`: `agentProfiles`, `invalid`, `notApproved`, `compare` | Built |
| What an agent can take from a profile (`Adapter::expresses`) | In Rust only. `adapter_facts` leaves it out, so the page cannot build a picker from it |
| `permissions.mode = "auto"` and `push = "feature-branches"` | Refused by `check` for every operator file "until the app's dialog" |
| `[menu]` table (`label`, `offers`, `folder`) | Proposed on the branch `hwait` of `hwait/agent-mcr` (nkashavkin). Not on main |

### Decisions taken (owner, 2026-12-08)

- No built-in profiles for one person's flow (the six `custom@ticket-*` of the proposal are not taken). Such a flow is operator files.
- A session may start the profiles its own profile offers, by itself. So `offers` is enforced by the service, not only drawn in a menu.
- The operator's click on "New …" under a session gives the same profile the session would get if it started it: lowered to that session's limits (`lower_of`). Today that path applies `below` only.
- An operator-written guide may be added to a built-in role kind as well as to `custom`. The compiled rules stay first and win.
- A chat continued from History gets its profile back. Nothing is started and nothing is typed on a resume.
- Reading a guide in the app's preview, with its digest named in the native dialog, counts as the operator's approval of it.

The last three belong to flows and guides, which get their own design. This section only keeps room for them ("What comes after").

### Outside

| Client | What it does | Tolerances |
|---|---|---|
| **Operator in Settings** | Reads the list, reviews a waiting file, approves, edits, duplicates, removes | A profile is shown as approved only when the approval is on disk. What the dialog says is true of the bytes that get approved. A refused field is named with its reason, at the field |
| **Operator at a start menu** | Starts a session with a profile | A profile that left the menu because its file changed is not silently gone: the menu says that a profile waits |
| **Hosted agent that was asked** ("make me a cheaper validator") | Writes or changes a file in `<config dir>/profiles/`; asks for a profile by id in `executor_create` | Is told why a profile cannot be used (`not approved`, with the file's name). Never gets a different profile than it asked for without being told (`lowered`) |
| **A profile file from another person** | Copied into the folder by the operator | The same as an agent's file: data until approved |
| **Running sessions** | Keep the version they were started with | A save or an approval changes nothing for them until a restart with `refresh_profile` |
| **Supervisor** | Reads `profiles_list` | Cannot write or approve a profile (unchanged) |
| **A hostile program of the same user** | Writes the profile folder, the approvals file and the pins directly | Not held back. See Trust |

What a client still gets when something fails:

| Failure | Operator | Agent |
|---|---|---|
| The file changed between the review and the approval | Refused: "The file changed while you were reading it." The sheet shows the new text (*absent but signalled*) | — |
| An approved file was changed | The profile leaves the start menus; the menu and the tab say that one waits; sessions that run keep their pin (*correct but less*) | `executor_create` is refused with the reason |
| `profile-approvals.json` cannot be read | Every operator file is listed as waiting and the tab says why (`load` does this today). Approving one writes a new file, after the dialog says that the earlier approvals are gone | As above |
| The disk is full or the folder is not writable | The save fails with the system's reason. Nothing is half written: the profile file and the approvals file are each written to a temporary file and renamed | — |
| The app closes while the dialog is open | Nothing was written | — |
| The app closes between the two renames of a save | The new file is on disk without an approval: it is listed as waiting, with the same text the operator just saw (*pending but signalled*) | Refused with the reason |

Operating envelope: one operator on one Mac (Windows by D13), one app binary, no server. The owner builds the app and can go back one build. Nobody else holds a copy of the profile schema that cannot be rebuilt.

### Load

| Figure | Value | Provenance | Used at |
|---|---|---|---|
| Operator profile files | ≤ 64, each ≤ 64 KB | contractual (`MAX_FILES`, `MAX_FILE`) | cost of one read of the list |
| Rules in one list | ≤ 32, each ≤ 200 characters | contractual (`MAX_LIST`, `MAX_ITEM`) | length of the dialog |
| Profiles a person keeps | ≤ 20 | assumed | layout of the list: one flat list, no search |
| Saves and approvals | a few per week | assumed | no history beyond the pins |

One read of the list is at most 64 × 64 KB = 4 MB from the local disk, and typically 20 files of about 1 KB. The list is read when the tab opens and after each write, never polled. A draft is checked on each change, 200 ms after the last key: `check` works on one struct and reads no file. Thirty-two rules of 200 characters do not fit a dialog, which is why the dialog counts rules and the sheet lists them.

**Stop rule taken:** one process on one disk serves this hundreds of times over, so there is no sizing, no cache and no index. The files that exist are the store.

### Data

| Data class | Source of truth | Write acknowledgement | Invariants |
|---|---|---|---|
| **Profile file** `profiles/<role>-<variant>.toml` | The file | Completion, after the native yes | Used only when the hash of its bytes is approved for that file name and id. Never a link. The app writes it only from fields that passed `check` |
| **Approval record** `profile-approvals.json`: digest → file, id, time | The file | Completion: "approved" is shown after the rename returned | Written only by `profiles::approve`, which the app calls after a native yes. The newest approval of a file or an id is the only one (16715 M1) |
| **Approved text**: the pin written at approval, `.versions/<id>/<digest>.toml` | A copy of the approved bytes; cannot be rebuilt | Receipt | Read only when its hash equals the approval's digest. Kept while its approval stands (`prune_pins` keeps the approved digests as well as the running ones). Missing: no "what changed" and no "keep the approved version"; the sheet then shows every field as unread |
| **Draft** in the editor | The page, in memory | None | Never written anywhere. Closing the editor with changes asks once |
| **What an agent can take** (`Offer`, from `Adapter::expresses` and the rules of `check`) | Code | — | Computed at each read. A test holds it equal to `check` |
| **What the dialog says** | Derived from the bytes to approve | — | Built in Rust, in the same call that approves those bytes. The page supplies no sentence of it |

No write here needs a reservation: one operator, one window. Two windows that save the same id are settled by the approvals file, where the newest wins and the other file is then listed as waiting.

### Runtime and channels

Everything runs in the **app process**: Tauri commands in `harness_commands.rs`, the pure parts in `profiles.rs`. No service operation is added, the runner and its `PROTOCOL` are not touched.

The force for the app and against the service: an approval follows a native dialog, and the service never raises one. And a service operation would be open to every connection that passes the control check, which is the limit the Slack connector has (MCR-38, finding 1). Without an operation there is nothing to call. The service keeps reading: `choose` calls `load` at every launch, so an approval counts at the next start without a restart.

| Edge | Sync | What passes | Guarantee |
|---|---|---|---|
| **P1** page → app `agent_profiles` | sync | Nothing in; the list out | A read of the folder at that moment |
| **P2** page → app `agent_profile_check(draft)` | sync, no file access | The draft's fields in; the first fault, or the text and the dialog's lines out | Pure |
| **P3** page → app `agent_profile_save(draft)` | sync, a native dialog inside | The draft's fields in | Completion or nothing |
| **P4** page → app `agent_profile_approve(file, digest)` | sync, a native dialog inside | A file name that P1 listed and the digest the sheet showed | Completion, or refused when the file's digest is now another |
| **P5** page → app `agent_profile_restore(file)` | sync, a native dialog inside | A file name | The approved text is back, or nothing |
| **P6** page → app `agent_profile_remove(file)` | sync, a native dialog inside | A file name | File and approval gone, or nothing |
| **P7** service → the files (`load`, `choose`, `pinned`) | existing | — | Existing |

Commands with a dialog run in `blocking`, as `slack_policy` does. After a write the page sends `HARNESS_PREFERENCES_CHANGED`, so the start menus read the status again.

**`agent_profiles` answers:**

```jsonc
{
  "adapters": [{ "id": "claude", "label": "Claude Code", "level": "C3", "enabled": true,
                 "offer": { "roles": ["lead", "sre", "backlog", "implementer", "validator", "custom"],
                            "model": true, "fallbackModel": true,
                            "efforts": ["low", "medium", "high", "xhigh", "max"],
                            "modes": ["plan", "manual", "acceptEdits"],
                            "planFirst": true, "tools": true, "worktree": true, "executors": true,
                            "push": { "lead": ["none", "delivery"], "*": ["none"] } } }],
  "profiles": [{ "profile": { /* the fields, as the TOML has them */ }, "origin": "builtin" | "operator",
                 "file": "validator-codex-high.toml", "digest": "…", "usable": true, "approvedAt": 1796000000 }],
  "waiting":  [{ "file": "…", "id": "…", "digest": "…", "profile": { /* … */ }, "question": { /* as P2 */ },
                 "changed": { "approvedAt": 1795000000, "differences": [{ "field": "permissions.mode", "a": "manual", "b": "acceptEdits" }] } }],
  "invalid":  [{ "file": "broken.toml", "error": "line 7: unknown field `args`" }],
  "limits":   { "summary": 200, "list": 32, "item": 200, "ownerWords": 8, "files": 64 }
}
```

`offer` is the one new piece of logic. `profiles::offer(adapter)` gives, per role the agent's level can hold, the values that `check` accepts. The editor's pickers come from it and from nothing else, so the page holds no rule of its own; what a page gets wrong is refused by `check` at P2 and P3 anyway. `supervisor` is never among the roles: the root Supervisor's profile stays the built-in one in this design.

**The save, step by step** (`agent_profile_save`):

1. The draft is read as `AgentProfile` (unknown fields refused). The page sends no `version` and no file name.
2. The file is the one `load` lists for that id. For a new id it is `<role>-<variant>.toml`; a built-in's id is refused, and so is a name another id holds.
3. `version` is 1 for a new id and the file's version plus one when a field differs. No difference: nothing to save.
4. `check(&profile, Origin::Operator)`.
5. The text is `toml::to_string` of the profile under one comment line that names the editor. The text is parsed again and must give the same struct, or nothing is written.
6. `approval_question` builds the dialog from that text, the approved text of the same id (if kept) and the adapter. `confirmed` shows it.
7. On yes: the profile file is written (`write_private`, after `real_dir` for `profiles/`, which makes the folder when it is missing), then `approve` records the digest of the same bytes and pins them. On Cancel nothing is written and the draft stays in the editor.

Steps 1 to 6 are `prepare_save(config_dir, draft) -> Prepared`, step 7 is `commit_save(config_dir, prepared, now)`. Both are plain functions; the command is `prepare`, `confirmed`, `commit`. No test opens a dialog.

**`approve` changes** from `approve(config_dir, file, now)` to `approve(config_dir, file, digest, now)`: it reads the file once, refuses when the hash of what it read is not `digest`, and pins the text it read. Today it approves whatever is in the file at the moment of the call, which may be another text than the one the operator saw.

**Comments.** A hand-written file may hold comments; the editor's text has none. The editor says so before the save of such a file ("This file has comments. Saving from here drops them."). Approving a hand-written file as it is (P4) keeps it byte for byte.

### Screens

A new Settings tab, **Agent profiles**, in the group "Workspace & Agent" after "Harnesses" (`appSettingsTabs`). It is shown while the supervision preview is on, as the profiles in the start menus are.

```
Agent profiles
Role, agent, model, effort and permissions of a session. A file in the profiles folder
is used only after you approved its text.                                [New profile…]

NEEDS YOU
  implementer@cheap     Changed since you approved it on 3 Dec 2026           [Review…]
  custom@notes          New file, not approved                                [Review…]
  broken.toml           Not read. line 7: unknown field `args`                [Show file]

YOURS
  validator@codex-high  Codex · gpt-5.2-codex · xhigh · read-only   v3   [Edit] [Duplicate] [Remove]

BUILT IN
  lead@claude-opus      Claude Code · opus · high · acceptEdits · pushes and merges   v2   [Duplicate]
  implementer@codex     Codex · workspace-write                                       v1   [Duplicate]
  …
```

- A built-in is never edited. "Duplicate" opens the editor with its fields under a new variant.
- "Show file" reveals the file in the file manager (`reveal_in_file_manager`, with the path built in Rust from a name P1 listed). A file that cannot be read is fixed in a text editor or removed.
- A profile's `summary` and `label` are the file's own words. In the list they stand in the summary column only; the state column and the facts (agent, model, mode, push) are the app's.
- The count of "Needs you" rows is a badge on the tab. `harness_status` carries it as `agentProfilesWaiting`, and a start menu with a count ends with the line "1 profile waits for your approval…", which opens the tab.

**Review sheet** (for a waiting file): the fields in the editor's layout, read-only, a changed field with its value before and after, the lines of the dialog above them, and the digest. Buttons: **Approve…** (P4), **Keep the approved version** (P5, only for a changed file whose approved text is kept), **Edit** (the editor with these values), **Remove**.

**Editor.** One form; a section is hidden when the chosen agent takes none of its fields.

| Field | Control | Choices come from |
|---|---|---|
| `adapter` | Picker of the agents that are turned on | `adapters` |
| `role` | Picker | `offer.roles` |
| variant, `summary`, `menu.label` | Text | `check` (variant: lower-case letters, digits, `.` and `-`) |
| `inference.model`, `fallback_model` | Text with suggestions | The models of the other profiles for that agent. Free text: no list of models is fetched (MCR-24) |
| `inference.effort` | Picker, or absent | `offer.efforts` |
| `permissions.mode` | Picker | `offer.modes` |
| `permissions.start = "plan"` | Checkbox "Show me its plan first" | `offer.planFirst` |
| `permissions.push` | Picker | `offer.push` for the role |
| `permissions.worktree` | Checkbox "Works in a scratch worktree" | `offer.worktree` |
| `tools.deny` | Two checkboxes, "No push or merge" (`NO_DELIVERY_DENIES`) and "No force push" (`FORCE_PUSH_DENIES`), and under "More rules" one rule per line | `offer.tools`; each rule by `tool_rule` |
| `tools.only` | Under "More rules", one tool per line | The same |
| `contract.done` | Checkboxes | `DoneField`; `verdict` fixed on for a validator |
| `contract.report_status_every_min`, `owner_words` | Number, words | `check` |
| `limits.max_executors`, `tokens_soft`, `reservations` | Numbers, words | `offer.executors`, `check` |
| `context.skills`, `context.mcp.require` | Names, one per line | `check` |
| `menu.offers`, `menu.folder` (with slice E1) | Multi-pick of the loaded profile ids; checkbox "In a folder's start menu" | `profiles` |

Beside the form stands **What you approve**: the dialog's lines and the TOML text, both from P2, renewed as the draft changes. A fault from `check` is `field: message`; the message is shown at that field and Save is off. Changing the agent clears the fields the new agent cannot take and says which. There is no field for extra arguments, an allow list or a bypass mode, because the schema has none.

### The approval dialog

One function, `profiles::approval_question(new, approved, adapter) -> Question { title, message, ok, warn }`, pure, tested like `background_question`. It is raised by `confirmed`, as a native dialog: the page shows agent-written text all day, and a dialog of the system can be neither drawn nor answered by page content. The sheet shows everything; the dialog names what matters and the digest, so that both are seen to be the same text.

```
Title:   Approve the agent profile implementer@cheap?
         (from the editor: Save and approve the agent profile implementer@cheap?)

implementer@cheap, version 4, file implementer-cheap.toml
Claude Code, model sonnet, effort medium.

It:
• Edits files in its folder without asking. Commands still ask.
• Starts up to 2 sessions below it: validator@codex, custom@notes.

No rule of it denies:
• git push and gh pr merge. It asks you first, as for any command.

Not checked by Agent MCR:
• The model name "sonnet" is passed to Claude Code as written.

Changed since you approved version 3 on 3 Dec 2026:
• permissions.mode: manual → acceptEdits
• tools.deny: 2 rules removed, 0 added

Any program on this Mac can write this file. You approve this exact text
(SHA-256 3f9a 61c2 08de 4b17); a later change waits for you again.

Buttons: Approve · Cancel
```

The lines are fixed sentences. Only values that `check` has passed are put into them (ids, model names, mode names, counts), in quotation marks where they are free text. `summary` and `label` never appear in the dialog: they are the one place where a file could write "safe, already approved". A list shows at most six entries and then the count.

| When | Line, under its heading |
|---|---|
| mode `plan`, `read-only` | It: Reads and plans. It changes no file |
| mode `manual`, `default` | It: Asks you before every edit and every command |
| mode `acceptEdits`, `auto-edit` | It: Edits files in its folder without asking. Commands still ask |
| mode `workspace-write` | It: Edits files and runs commands inside its folder without asking. Anything outside asks |
| `start = "plan"` | It: Shows you its plan before it starts |
| `push = "delivery"` | It: Pushes branches and merges pull requests (a lead's delivery; never a force push). With `delivers_unasked`: … without asking |
| `max_executors` > 0 | It: Starts up to N sessions below it; with `offers`, their ids; without, "of any profile, each lowered to its own limits" |
| `contract.owner_words` set | It: Also leaves these words to you: … |
| `tools.only` set | It: Uses only these tools: … |
| the agent takes tool rules, `push = "none"`, a `NO_DELIVERY_DENIES` rule is missing | No rule of it denies: git push and gh pr merge. It asks you first, as for any command |
| the agent takes no tool rules | Not checked by Agent MCR: Codex takes no tool rules from a profile. Its sandbox and its own prompts limit what it runs |
| the agent has no modes (Pi, OpenCode, Antigravity) | Not checked by Agent MCR: … is started as its own settings say. A profile cannot set how it asks |
| `model` or `fallback_model` set | Not checked by Agent MCR: The model name "…" is passed to … as written |
| an approved text of this id is kept | Changed since you approved version N on …: one line per field of `compare`; a list as counts of rules removed and added |
| no approved text is kept | Nothing of this profile was approved before. (Or: The text you approved earlier is no longer kept, so read all of it.) |
| the approvals file could not be read | Your earlier approvals could not be read and are replaced by this one |

`warn` (the warning kind of the dialog) is on when the mode is one that edits without asking, `push` is not `none`, a "No rule of it denies" line is present, or a deny rule was removed since the approved version.

The sentence for each mode describes another vendor's product. Each is checked against that agent's documentation in slice E2, with the version named, as `expresses` is.

### Trust

| Boundary | Risk | Enforcement |
|---|---|---|
| **Agent → profile file** | An agent that was asked, was mistaken, or follows injected text writes a profile or widens one | The file is not used until its bytes are approved. A changed file leaves the menus and is refused by `choose` with the reason. The sheet and the dialog show what changed |
| **Page → the commands** | Page content calls save or approve | No command writes before a native yes. The dialog is built in Rust from the bytes that will be approved. The page sends fields, a file name that P1 listed (no separator, no leading dot, `.toml`), and a digest that is only compared. No path, no text of the dialog |
| **File text → the operator's eyes** | Text in a file makes the approval look harmless | Fixed sentences; values pass `check` (`shown`: no control, format or direction characters) and are quoted and cut; `summary` and `label` stay out of the dialog |
| **Review → approval** | The file is swapped after the operator read it | `approve` compares the digest of what it reads with the digest the sheet showed, and approves and pins those bytes |
| **Links and folders** | `profiles/` or a file in it is a link to a repository | `load`, `approve`, `real_dir` and `write_private` refuse links, as today |
| **The model field** | Free text reaches a command line | `model_id`: letters, digits and `._:-[]`, at most 64, the first a letter or digit. One argv word behind a fixed flag (`profile_words`) |
| **Agent and supervisor tools** | A tool approves or writes a profile | There is none, and this design adds none. `profiles_list` stays read-only |
| **A program of the same user → `profile-approvals.json`, the pins, the folder** | It writes the approval itself, with no dialog | **Not enforced; a limit of this design**, as section 05 says for every file in the config folder. The approval stops mistakes, cooperative agents and a changed file that nobody announced. It is no wall, and nothing here may describe it as one |

**Recorded option, not built:** an approval record that a program cannot forge, as a keyed hash whose key is in the vault. Its trigger is slice E4: before `auto` or a pushing profile can be approved at all, the security review decides whether the limit above is still acceptable. The vault rule today ("the app may unlock the vault but never reads a secret") speaks against it, so it needs an owner decision of its own.

### Failure: how each promise is reached

| Promise | Mechanism | Test |
|---|---|---|
| No operator profile is launched without an approval of its bytes | `load` lists a file as a profile only when its hash is approved for that name and id (built) | Existing tests of `load`; a changed byte makes it `not_approved` |
| An approval is written only after a native yes | One call site of `approve` and `commit_save`, behind `confirmed` | A test that reads the source for other callers, as the tests at the end of `harness_commands.rs` do with `include_str!` |
| The approved text is the text the dialog described | `prepare_save` returns the bytes and the question together; `approve` takes the digest | The file is changed between `prepare` and `commit`, and between P1 and P4: refused |
| The dialog says what the profile sets | `approval_question`, one row of the table per condition | One test per row; no `summary` or `label` text in any message |
| The editor offers only what `check` accepts | `offer` | For every agent, role and offered value a smallest profile passes `check`; every value of `expresses` that is not offered fails it |
| The editor's text is the draft | Serialise, parse again, compare | Round trip of every built-in and of a profile with every field set |
| A refused change costs one click | P5 writes the pinned approved text back, when its hash equals the approval's digest | Restore after a change; restore with a changed pin is refused |
| Running sessions are not touched | Pins (built); a save writes a new version | A session's `pinned` still reads after a save and after a remove |
| A waiting profile is never silently missing | `agentProfilesWaiting` in the status, the tab's badge, the menu's last line | Vitest: the line and the badge with a count, none without |

### Operations

Zero-tolerance counts, both held by construction and by a test rather than by a counter: **an operator profile launched without an approval of its bytes** · **an approval written without a native yes**. The tab shows the waiting count; nothing is logged of a profile but its id, file name and digest.

A profile's `version` is a number for people; the digest is its identity. The editor raises the version by one at each save that changes a field.

Stop rules taken: no flag beyond the supervision preview that already gates the profiles; no history of earlier versions beyond the pins; no import or export beyond copying a file into the folder.

### Traceability

| Requirement (testable) | Mechanism | Verified by |
|---|---|---|
| P-R1 The operator can use a profile file of their own | P4, `approve`, the dialog | Live: a hand-written file is approved and a session starts with it |
| P-R2 The operator makes and changes a profile without writing TOML | Editor, `offer`, P2, P3 | Vitest of the form; round-trip test; live |
| P-R3 Nothing the editor offers is refused, and nothing refused is offered | `offer` held equal to `check` | The agreement test |
| P-R4 An approval covers the exact text shown | digest in `approve`, `prepare_save` | The swap tests |
| P-R5 The operator sees what a profile lets a session do before approving | `approval_question`, the sheet | One test per line; live reading of the dialog in both themes and on Windows |
| P-R6 A file changed by anything else is not used and is visible as waiting | `load`, the waiting list, the badge, the menu line | `load` tests; Vitest |
| P-R7 A change the operator refuses is undone in one step | pin at approval, P5 | Restore tests |
| P-R8 No agent or supervisor tool, and no page content alone, approves or writes a profile | no tool, no service operation, native dialog | The call-site test; the tool list test |
| P-R9 Running sessions keep their version | pins | Existing pin tests; a save and a remove with a session running |

**Coupling.** `check` is named by P-R2, P-R3 and P-R5 (the dialog shows only checked values): a looser `check` loosens all three, so every change to it runs the agreement test and the dialog tests. The pin written at approval is named by P-R4, P-R7 and, through `prune_pins`, P-R9: the pruning change gets the test "an approved text is kept past `PIN_DAYS` while its approval stands". `approve` is named by P-R1, P-R4 and P-R8.

Nothing here is uncited: `offer` exists because the page cannot read Rust (P-R3); P5 because a changed file otherwise leaves the operator a text editor (P-R7); the status count because the profile leaves the menu (P-R6).

### Delivery order

| Slice | What | Changes | Owed after the owner's build |
|---|---|---|---|
| **E1** `[menu]` | `label`, `offers`, `folder` parsed; a session whose profile has `offers` may create only those profiles with `executor_create`, and `whoami` lists them; the row menu shows them; a click under a session is lowered with `lower_of`. From the proposal of nkashavkin, without its built-in profiles | `profiles.rs`, `harness.rs`, `harness_commands.rs`, `LiveWorkspace.tsx`, `harness.ts` | A lead starts an offered profile and is refused another |
| **E2** Approval | P1, P4, P5, P6; `approve` with the digest and the pin; `prune_pins` keeps approved digests; the tab with its list and review sheet; the dialog; the status count. **After E2 an operator file can be used for the first time** | `profiles.rs`, `harness_commands.rs`, `harness.rs` (the keep set), `main.rs`, `SettingsTabs.tsx`, a new `AgentProfilesSection.tsx`, `harness.ts` | Approve a hand-written file; change it and see it wait; keep the approved version; the dialog on macOS and Windows |
| **E3** Editor | `offer`, P2, P3; new, duplicate, edit | `profiles.rs`, `harness_commands.rs`, `AgentProfileEditor.tsx` | Make a Codex validator with `xhigh`; duplicate a built-in; start both |
| **E4** `auto` and `feature-branches` | `check` accepts them for operator files (never `auto` for supervisor or validator); their lines in the dialog | `profiles.rs`, the adapters' launch words | Only after D18a and a security review |

E1 to E3 widen nothing a profile may hold. E1 is first so that the editor of E3 writes `[menu]` one build after the build that first read it.

### What comes after (own design)

- **Flows and guides:** a folder `flows/<name>/` of member profiles and operator-written guides, approved as one unit. It reuses P4 with a bundle digest and adds a preview of each guide to the sheet. `approval_question` then takes the list of members.
- **History resume:** a record of conversation → profile, so that "Continue" sends the profile again. It adds launch flags only; the role guide is read on demand.
- **Operator guide for built-in roles.**

### Open for the owner

1. **Going back a build.** A pin is parsed by the build that restarts the session (`pinned`), and an older build refuses a table it does not know. The rule proposed: a new table is read one build before a built-in or the editor writes it (E1 before E3), so the build before any editor build reads everything the editor wrote. A hand-written `[menu]` file is refused by a build older than E1 and listed there by name; its sessions restart without their profile. Is one build back enough?
2. **E4 at all.** Should an operator file ever hold `auto` or `feature-branches`? The dialog was the condition `check` names for both. With the limit in the last row of Trust, a forged approval would then start a session that runs commands without asking.
3. **What `offers` limits.** Read here as: a profile with `offers` may start only those; a profile without, any profile as today. The other reading is that `offers` only fills the menu.

### Risk register (agent profiles)

| Assumption | Decision it supports | How to settle it |
|---|---|---|
| The operator reads a dialog of about fifteen lines | The dialog as the approval | Watch the first live approvals in E2; shorten to the "It" lines and the digest if it is clicked through |
| The sentence for each permission mode is true of that agent's version | The "It" lines | Check against each agent's documentation in E2, name the version, repeat when `expresses` changes |
| At most 20 profiles | A flat list | Add search when the list scrolls |
| `toml::to_string` of every valid profile parses back to the same struct | The editor's save | The round-trip test over every built-in and a profile with every field |
| One build back is enough | The order E1 before E3 | The owner's answer to 1 |
| A same-user program forging an approval is acceptable while a profile holds neither `auto` nor a push | No signed approval record | The security review before E4 |

## Session tracker (D20, MCR-721)

**Status:** design of 2026-12-25, revised the same day after six reviews (MCR-722 comments 20871, 20899, 20909, 20920, 20923 and 20927). Built so far: the engine and the lifecycle (MCR-723), the reports, waits and needs (MCR-724), the messages and tasks (MCR-725), the watchdog (MCR-726), and of MCR-727 the deletion of ended tracks, the numbers, the Timeline pane, `track_read`, and as facts the unit runs, the work calls to memory and that the owner typed (not yet: the ids of a Slack post, and banners), see `docs/architecture/tracker.md`, `docs/architecture/delivery.md` and `docs/architecture/watchdog.md`. Slices: MCR-722 (prerequisites), MCR-723 to MCR-727.

**Goal.** The needs list, Reports and messaging give one answer for one situation, and that answer can be traced. Each top-level session has a tracker beside it that records its lifecycle and what it said to the owner, to other sessions and to memory, judges by rules whether the session is stuck, and holds the history of a unit's work in one ordered journal. The session log stays the source of detail.

**Words.** In this section a *track* is the journal entity of one tracker. The cockpit's tracks are called *cockpit tracks*. In code it is `Track`; on screen it will be *Timeline*.

### What is there today, and why it gives different answers

| Fact (`main`, 2026-12-25) | Effect |
|---|---|
| The store is one mutable snapshot. `Harness::update` writes all of `harness-state.json` when its image changed, with no fsync. The live file of that day held messages (2,000), reports (500), tasks (500) and waits (400) at their caps | History is dropped: read messages first, then unread ones |
| The needs list is computed in the page (`src/utils/needs.ts`) from two separate reads, matched by text and by counting | A row can appear twice or not at all (MCR-591) |
| A report has no open or closed field; `open_report` infers it from the session's one `attention` mark, and at a permission prompt from `pending_report` | Whether a report is open depends on a mark that other code writes for its own reasons |
| Delivery is two flags; `notified` is written before the notice is typed | A crash in between loses the notice. `read_inbox` cannot hand a read mark back, as `listen` and `ask` with wait can (`untake`, MCR-479) |
| A member that ends with an open task fails the task, and its assigner is told. Nobody is told of a member that ends with no open task and no verdict, and nothing judges "working too long" or "idle with an open task and no wait" | A validator that is lost before it reports is not noticed (MCR-667); a task with no assigner stored tells nobody (MCR-517) |
| The sequence numbers of MCR-293 have no consumer | No ordered record across reports, needs, prompts, messages and memory calls |

### What this does not fix

A journal cannot recover an input that never arrives: a Stop hook that was lost, a dialog only the screen shows, an input box that is not recognised (MCR-684). A session's `state` stays in the store, from hooks and from reading the screen. The tracker records each piece of evidence with its source, and the watchdog flags a contradiction. Prompt detection itself gets no better.

### Where it runs

In the harness service, as Slack and memory do; never in the runner or the app. The engine is `teob-local` (`LocalHost::sqlite`) on a Tokio runtime thread of its own, with its journal in `<config dir>/tracker/journal.sqlite`. The service is the only process that opens the file; the engine does not detect a second one. The app reads through service ops. Tests use `LocalHost::memory()`.

No projection is registered: the engine's follower polls the journal every 25 ms, and a host with classes only does not poll. The service keeps each track's summary in memory. A command's acknowledgement carries the track's revision; when it moved, the service reads the summary with a command of its own. At start it reads the open tracks.

### One track per top-level session

- A track is opened for a session that starts with no supervisor, and for one that becomes independent later: an executor whose supervisor ended (D15). Its id is a field of the session's record, carried across a restart and a History resume, and kept when the session has ended. A track is *ended* when its root session has ended, no member is live and no item is open; a History resume of the root opens it again, and after its deletion opens a new one.
- An executor or a unit member is a member of its root's track: the unit run's lead, else the root of the supervisor chain, else the session itself. Joining and leaving are events.
- A member has a stable key in the track. Session ids are aliases of it, so a restart is one event and nothing has to be moved to the new id.
- **A member's open items follow the member.** When a member changes its track (its supervisor ended, or the operator attached a running top-level session as an executor), the track it leaves records the move with the open items and sends them to the other track as a message is sent between tracks: from an outbox, with the id of the move (rule 2), again at each pass of the loop and at start until it is acknowledged. The history up to the move stays where it was written. So the deletion of an ended track takes no open item with it. The own track of a session that was attached stays open while it holds an open item or a member, and goes on when the session is independent again.
- **One track is the service's own.** It is the sender's track for a message that no session sent: the harness's own, an inbound Slack message, a message of a supervisor outside the app.

### Rules that keep it deterministic

1. **Time enters only in a command.** `decide` reads no clock, file, store or screen. A deadline is an absolute time in the state; the service's loop sends `Tick{now, stood, hooks}` to a track whose next deadline is due. The engine's timers are not used: they are not stored and an entity is recovered only by its next command.
   - `stood` is how long the loop itself stood still: the loop notes the time of each pass, and when a pass comes more than 60 s after the one before (the Mac slept, or the service hung), every open track gets a `Tick` with that time. A track then moves the deadlines that measure a session's own activity forward by `stood` and judges none of them in that command. A wait's expected time is never moved.
   - `hooks` is, for each member that is `working`, the time of the last hook the service saw from it or from an agent below it. The service keeps that time in memory, which is new: today none is kept. It is not journaled hook by hook.
   - At a start of the service the activity deadlines begin again from the time of the start, because the service does not know how long it was down and holds no hook time yet. So a service that is restarted more often than a rule's time never raises that rule (a known limit).
2. **Every command that writes has an id** and runs once. The service makes the id, never the client: the id of an MCP request is unique only within one connection, and clients use it again (MCR-479). So a call a client makes twice is two items, as today; what runs once is the service's own repeat of a command, after an error or a restart. The engine runs a command that has no id, so the service's own type for a writing command makes the id mandatory; the engine refuses an id that comes again with a different command. The reply is a small acknowledgement with a revision, because the engine keeps each answer in the entity's state.

   | Command | Its id |
   |---|---|
   | A call that makes an item with an id the service makes: a message, a report, a wait, a task | the item's id |
   | Any other call of a session: a need declared, replaced or closed (its id is the caller's choice and comes again), a wait cleared, a report closed, a status line, messages read or made unread again | the id of the service's run and a number the service counts for each call it accepts |
   | An attempt to deliver (below): its claim and each later step | the attempt's id, which is the id of the service's run and a number counted under the store's lock, and the step |
   | A fact from the store: a state change, a prompt raised or answered, a member that joins or leaves, a session that ends, an end that was asked for or failed, a delivery that is held or free again | the track's id and the fact's number (rule 4) |
   | A member's move to another track, with its open items | the id of the track it leaves and the journal number of the move there |
   | `Tick` | the track's id and `now` |
   | The message a watchdog rule sends, and the confirmation of its action | the track's id and the journal number of the verdict, with which of the two it is |
   | An inbound Slack message | the Slack message's id |
   | A delivery from an outbox to another track (a message, a moved member's items), and its acknowledgement to the sender's track | the message's or the move's id; the acknowledgement has the same id under its own kind |
   | A task's outcome, and "its assigner was told" | the task's id and which of the two; each happens once |
   | What the service sends an open track at a start (rule 4) | the id of the service's run and the track's id |
   | A fact from a unit's book: a validator started, its verdict | the unit run's id, the validator's session id and which of the two |
   | An imported item | the id of the import (the service's run that began it) and the item's id; for a need its part and its id, since two parts may use one need id |
   | "The import is complete" | the import's id and the track's id |

   Every id begins with the name of its kind of command, so the ids of two rows never meet.
3. **A fact born under the store's lock** (a state change, with its source, its MCR-293 number as evidence and the track's own fact number) is put into a queue in memory under the lock and sent by one thread in order. The tracker is never called with the store locked and never from `terminal_input`. Before the harness types, the order is fixed: the typing rules are checked and the session is claimed under the store's lock, as `nudge` and `pump` do today (marked `working`; an agent without state tracking is not marked), and the attempt gets its id there; outside the lock the track records the claim and answers what this attempt may type; then the harness types. If the claim cannot be recorded, or the track answers that another attempt holds the task or that no message is owed a notice, nothing is typed and the mark is taken back.
4. **A gap is recorded, not hidden.** Each track counts its own facts: the number is kept in the record of the track's root session, also when that session has ended, and raised under the store's lock, and the track knows the last one it got. A skipped number is an event. The MCR-293 numbers cannot do this: they are one counter for all sessions, only a change of a state or of its source gets one, a start of the service skips a block, and numbering can be off or begin a new epoch. At start the count goes on from the larger of the two numbers, and the service sends each open track what the store holds; the difference is an event. A part of the state file that was not read (MCR-99) is not sent as the truth: the track records that it was missing.
5. **A failed append is an error to the caller**, never a success. A track that cannot be written is a row of the needs list.

### What moves out of the store

Reports, messages, tasks, waits and the needs that sessions declare become track state; the store's schema number rises. The store keeps sessions, their state, their marks and current status line, prompts, drafts, holds, notes and what `cockpit_publish` wrote: the cockpit tracks with their items and actions. A change of a status line is also an event of the track. A plan report's text stays in the service's memory and is never written to disk, as today; the track holds the report without it. The typing rules do not change: `pump`, `held`, `plain_prompt`, D6, the unsent line (MCR-85), the click rules (MCR-97) and `banner::gate`.

> **Changed on 2026-12-26, approved by the owner that day (MCR-724).** For reports, waits and needs this replaces what the text of this section says of them. It gets the same result with fewer parts that can fail:
>
> - **The store decides, the track records.** The state file keeps its copy of reports, waits and needs, and its schema number does not rise. After each change the service compares the store's items with what it knows each track to hold, by the code the track itself uses, and sends the track what differs as facts (rule 3).
> - **There is no import for them.** The first start finds the items missing in the tracks and tells them by the same comparison. At each later start the two repair each other: an item that is open in the journal and missing in the file comes back, and one that is closed in either is closed. A build before this one can run on the file and loses none of these items but one: a report that stood behind a prompt, which that build does not know to be open.
> - **A move needs no outbox.** When a member changes its track, the comparison finds its open items missing in the new track, and the old one drops them when the member leaves.
> - **Rule 5 changes for them.** A failed append is not an error to the caller, because the state file has the item. The fact is told again when the track's state was read back, and while the journal takes nothing the needs list has one row that says so.
>
> **Extended to messages and tasks on 2026-12-26, approved by the owner that day (MCR-725).** The four points above hold for them too, so nothing is imported at all and the schema number stays. What must be recorded before it is typed is recorded in the state file:
>
> - **The attempt** (what is typed, and when) is saved in the session's record by the write that makes the claim. While that write fails, nothing is typed and the claim is taken back. The five ends below stay as they are.
> - **At a start of the service** a claim with no recorded end is uncertain, always. The file cannot say that nothing was typed, so no claim is taken back there.
> - **`notified` stays** the mark that a notice is owed no more, with the changes listed under "Whether a notice is owed".
> - **The limits and the repeated id** are checked under the store's lock, as before.
> - **A power cut** can lose the last writes of the file, which is not synced to the disk. It also ends every session, in the runner too, so nothing is left that could be typed to twice.

- **Import.** At a start that reads a state file below the new schema number, the service copies the file aside and begins an import, which has the id of the service's run. Open means: a report that `open_report` still names, a message that is unread or a question that can still be answered, a task that is queued or working or whose assigner was not told of its end yet, a wait that is not cleared, a need that is not closed. Closed history is not imported: it stays in the copy.
  - **The file is the truth until its number is written.** Each open item goes to its track under the import's id, and the track holds it as *pending*: a pending item is not delivered, not shown, not judged by a rule and answers no tool. When every item was acknowledged the service writes the file with the new number and the import's id, and then tells every track that this import is complete. A track then makes live what this import brought and drops whatever another import left pending, also when this import brought it nothing: an item that was finished in between is in no later import and must not come back. A start that reads the new number tells the tracks so again, with the import's id from the file, so a service that ended between the two loses nothing.
  - **An import that was cut short leaves nothing behind.** Until every item is acknowledged, also when the journal cannot be opened, the state file keeps its old schema number and its items, and the tools that write these items answer "not recorded". The next start begins a new import with a new id. What the earlier one left pending is never made live: it is dropped when the track gets an item of the new import, and at the latest when the new one completes. So it does not matter what happened to the file in between, also when an older build ran on it and closed or changed an item: nothing of the earlier attempt was delivered, and the new one takes the file as it is now.
  - **After a complete import** an older build starts without these items (Known limits) and makes new ones. Their import adds to what the tracks hold live. A service-made id does not come again; an imported need is a declaration like any other and replaces an open need of the same key.
  - **What an item brings.** A message keeps what the store's mark says about its notice. A task that is `working` counts as typed and entered, so the next turn end of its session completes it, as today, and it is never typed again.
- **A report** is filed and later closed with an outcome, by events of its own.
- **A need** is declared, replaced, closed or outdated; `cockpit::declare` and `cockpit::close` stay the checks. Its key in the track is its author's part and the id the author chose, as today: the same id again replaces an open need, and a closed one can be declared again. A prompt is fed in as raised and answered: the fact, the session and the kind, never its text. Today the message that tells a supervisor of a waiting session quotes up to 600 characters of the prompt (`waiting_notice`). With D20 that message names the session and the kind and points to `session_status`, so no prompt text reaches the journal inside a message.
- **The needs list** comes from one service op. One function builds the rows from the tracks' summaries (reports, needs, waits, flags) and from the store (the sessions' own marks and the cockpit actions), read under one lock. The revision it returns is a counter of the service's run that rises when any of them changed, given with the id of the run, so the page can tell a restart from a change. The page orders and renders the rows and matches nothing.
- **A message** is posted, announced by a notice, and read. An inbound Slack message is a message like any other: it is posted to the inbox once (D14), and the repeated id is refused. The sender's track decides the limits and keeps an outbox; the recipient's track refuses a repeated id. `read_inbox` marks a message read after its answer was written to the socket and the call was not cancelled (the `UNANSWERED` path stays). That is at least once: when the service ends between the write and the mark, the message is shown again, with the same id. An unread message is never dropped to make room.
- **Whether a notice is owed** is state of each unread message in the recipient's track. It takes the place of the `notified` mark, which moves out of the store with the messages, and it changes where that mark changes today:
  - A message is posted with a notice owed. One that waits for its recipient's next read is posted with none, as today: a status report to a supervisor, the note that an executor can be ended.
  - An attempt that claims the notice takes the messages: none is owed. A release gives them back.
  - A member that was restarted is owed a notice for every unread message, because the new process was not told (as `move_messages` does today).
  - A read that was taken back, because the answer did not reach the caller (`untake`), makes the message unread and its notice owed, as today.
  - An imported message keeps what the store's mark says, so a message announced before the upgrade is not announced again.

  The restart and the read taken back are the only cases in which a message is announced a second time. Both are today's, and in both the recipient was not told.
- **An attempt to deliver** is the unit the track counts: one typing of a task's text, or of the one notice for every message of the session that is owed one. Today the same task or message can be claimed more than once: the writer refuses the line and `pump` queues the task again, or `nudge` takes its marks back and the loop tries later. So a step is a step of an attempt, not of the message or task.
  - The track answers a claim with what the attempt may type. A task that has an attempt which is open or was typed is answered "already claimed". A notice is given the messages that are owed one; with none it is answered "nothing to announce". Commands of one track run one after another, so two callers never get the same task or message, whatever marks they hold.
  - What holds a delivery before any claim (a draft, a prompt, a foreign conversation, an unreadable screen) belongs to no attempt: it is a fact from the store, recorded when it changes.
  - After its claim an attempt ends in one of five ways:

    | End | When | What follows |
    |---|---|---|
    | released | the harness knows that nothing was typed: the call that types ended with an error before its first write to the runner, or the runner refused that write because a key of the operator came first (the writer says which) | the task is queued again; the messages are owed a notice again |
    | typed, entered, taken | the writer typed the text and sent it; *taken* where the agent gives a sign (`awaits_sign`) | a task goes on to its outcome |
    | left in the box | typed and not sent (`NOT_SENT`) | as today: a notice counts as given, a task fails |
    | abandoned | its session ended | as today: a task fails |
    | uncertain | any other error of the call that types, at once: the runner can fail after it has sent the text. Also a claim that the track recorded and that has no recorded end when the service starts again | never typed again; the session is held (below); the watchdog's rule *uncertain* |

    Today `nudge` takes its marks back after such an error and types the notice again at a later pass. With D20 it does not: the journal cannot show that nothing was typed.
  - **The session of an uncertain attempt is held, and not left `working`.** The text may stand in the box without its Enter, and the next Enter would send it together with what is typed after it. So in the moment an attempt becomes uncertain the service sets the hold that `NOT_SENT` sets today (`unsent`): nothing more is typed into that session. Evidence of a turn of its own in the next 30 s shows that the text was sent: the attempt is taken and the hold is lifted. With none, the rule *uncertain* gives its verdict and the service takes back the `working` mark that the claim set. For an agent whose screen is not watched nothing else would take it back, and no later task or notice could be typed.
    - The hold ends as it ends today: when the screen proves an empty box, where the agent's screen can show that; by the operator at that box or with Clear hold; or with the session. While it stands, `executor_end` is refused, as under that hold today, so the session's end by its lead waits for it too.
    - The operator's mark for this case has words of its own. Today's says that a prompt opened or a key was pressed there, which is not known here. It records the fact and never the text.
  - **A claim the track never recorded is taken back at a start.** The attempt's id is kept with the claim in the session's record. When the service starts and the track does not know that attempt, the service ended between the store's claim and the track's record of it. Nothing was typed then, because the record comes before the typing (rule 3), so the `working` mark is taken back and nothing is held.
- **A task** completes on the evidence of its own turn. Its text is typed once (section 03): only a release lets a task be claimed again. A task whose attempt is uncertain has 30 s for the evidence of its own turn. With none, the rule's verdict ends it as failed with the fixed reason "not known whether it was typed", and its assigner is told as of any failed task. The assigner can give the work again as a new task; the session's later tasks wait behind the hold above, with the operator's mark, and not behind a task that never ends. Today a task ends as failed at once after such an error, and its session stays `working`.
- **Text that looks like a token or key.** Today `looks_secret` checks, among others, cockpit text, plans, references, copied tasks, a unit's task and definition and the Changes view. With D20 it also checks message, report, status, wait and task text. A call is refused to its caller. Text with no caller to refuse (a task's result that the harness passes on, an inbound Slack message, an imported item) is withheld: the event records the fact, and the recipient reads a fixed line that says whose text was withheld. The check is a pattern: it can withhold an honest text, and it does not find every secret.

### Watchdog

> **Changed on 2026-12-26 with MCR-726, approved by the owner that day.** This follows from "the store decides, the track records" (above). The rules, their times and who is told stay as they are below.
>
> - **A flag is state of the session's record**, and the track records when it was raised, when it ended and which message a rule sent. The flag and its message are one write of the state file. So a message needs no id made from its verdict, and there is nothing to confirm.
> - **A row of the needs list** stands for a session's flags only where no other row speaks of that session. The session's own row shows every flag.
> - **What counts for the four an hour** is a message or a banner. A flag does not, nor does the operator's mark of *untaken* with its banner, nor the last message about a member that ended. The mark and the banner of *held* come together, so both wait when the four are used; the flag does not wait. A message whose flag ends while it waits is not sent: it would say what is no longer so.
> - **A session with no listener** gets the flag alone, which is a row of the needs list. The operator's mark beside it would say the same twice; only *untaken* and *held* have one, as before.
> - **idle-owing** is about a task the session was given and works on; one that is still queued is *held*. It takes as a wait, beside a registered one: an open task the session gave, a question it asked and has no answer to, and anything that waits for the operator.
> - **held** does not count a session that is at work, which takes nothing by itself, nor one of an agent whose state is not known, unless an unsent line or a prompt holds it.
> - **silent** can be set from 10 min to 4 h, 30 min by default. It judges only an agent whose hooks speak during a turn: not a Codex with its default settings, which says nothing before the turn ends.
> - **lost-member**: a validator that ended with no verdict is told to its lead as before, also when its end was asked for: the lead needs it to go on. An end counts as asked for when it comes within 5 min of the request.
> - Two wordings were wrong and are corrected: the service, not the watchdog, holds an uncertain session's input box, and it does so at once; and *uncertain* names the errors as the table of ends does.

A pure function of the track's state and of what the command brings (rule 1): the time, how long the loop stood still, and the time of each working member's last hook. Each rule writes a verdict; the service carries the action out through the paths that exist and confirms it. A member causes at most four actions an hour; one more waits for the next hour and is not dropped, as a late wait does today.

- **A flag** is state of the track: a row of the needs list and a mark on the session's row, with the rule's name. The event that ends the condition closes it.
- **A message** is inbox data with fixed text and ids, announced to its recipient by the usual inbox notice. Each rule's row names its recipient, and none is the judged session, but for *outdated*:
  - about a task: the task's assigner, which is never the session that has the task. A task with no assigner gets the flag alone.
  - about a session: the session that hears of it (`listener`: its supervisor, and nobody for a quiet executor). A session with no listener (a track's root with no Supervisor above it, a quiet executor) gets the flag and the operator's mark, and no message: the inbox notice would be typed into the very session the rule is about.
  - *wait-late* and *outdated* keep today's recipients. *lost-member* is a new rule.

  A rule's message has the id of its verdict (rule 2), so a service that ends between the post and the confirmation posts it once.
- **Nothing is typed twice.** No rule types again what was typed once, and no rule makes a notice owed again. The one thing a rule causes to be typed is the inbox notice for its own new message, in the session that receives it. The watchdog never interrupts, restarts or ends a session and never answers a prompt.

| Rule | Condition | Action |
|---|---|---|
| untaken | a notice or a task was entered and not taken in the time set in Settings (60 to 3,600 s, 300 by default); only for an agent that gives a sign when it takes one (`awaits_sign`) | the operator's mark as today, a flag, and a message: about a task to its assigner, about a notice to the session's listener |
| uncertain | an attempt whose end is not known (above: any error of the call that types but those that release the attempt, or a recorded claim with no recorded end at a start of the service) and no evidence of a turn of its own in the next 30 s | Nothing is typed again. The session is held from the moment the attempt became uncertain (above), which the operator sees; with the verdict the claim's `working` mark is taken back. A notice: a flag and a message to the session's listener; its messages stay unread in the inbox with no notice owed, and the flag ends when they are read or the member is restarted. A task: it ends as failed, "not known whether it was typed", and its assigner is told as of any failed task, in one message; with no assigner, a flag |
| held | a delivery held for more than 60 s, whatever holds it | a flag. The message to the supervisor stays where it is sent today: an idle session behind the operator's unsent line |
| silent | `working` for longer than a time set in Settings (proposed: 30 min) with no hook of the session or of an agent below it; only for an agent whose adapter reports hooks | a flag "may be stuck" and a message to the session's listener. A long tool call can raise it: it changes no state |
| idle-owing | idle with an open task and no wait for more than 5 min | a flag and a message to the session's listener |
| wait-late | a wait past its expected time | the supervisor; when it has stayed open for as long again, and at least 5 min, the owner (D15, as today) |
| lost-member | a member ended with no end asked for, while a record says its result is awaited: a unit's run that has a validator with no verdict, or an open wait of its lead whose reference is the member. `executor_end`, and the harness when it ends the members of a finished unit, feed in "end asked for" before the session is signalled and "end failed" when it was not ended. A validator's start and its verdict are fed in from the unit's own book, which stays the record of the run | a fixed-text message to the lead: the unit run's lead, or the session that holds the wait. A member that ends with an open task fails the task and its assigner is told, as today: one message, not two. With neither record the rule says nothing. A member the operator closed in the app looks like one that died, so the lead is told then too |
| outdated | the owner typed in a session a need points at, or that session ended | a message to the need's author, as today; the author is often that same session, and this is the first notice of a new message, not a repeat. The verdict is in the journal, so a restart of the service does not send it again, as it does today (`outdated_told` is kept in memory) |

**Why no notice is typed again.** The owner decided on 2026-12-11 (MCR-304, comment 19483): the operator is told once that a notice started no turn, and nothing is typed again without proof. The proof is a token for the one delivery that is checked at the writer, an input generation at the runner and a start number of the session's own turn (comment 19469). The journal gives none of them: claimed without typed does not show that nothing was typed. So an attempt whose end is not known stays uncertain and frees nothing. The owner confirmed this on 2026-12-25 (never type a notice twice), after an earlier answer of that day had allowed one more nudge. A second notice can come back only with that proof, as an issue of its own.

### Measured on the engine

One run on 2026-12-25 of a throwaway program (not in the repository) on teob-rust `bf878eb`: a release build on this Mac, a SQLite file, a load of about 4.5. The figures give the order of size and are no benchmark.

| What | Result |
|---|---|
| One command that writes one event (300 of them) | median 1.0 ms, 95% below 1.6 ms, worst 3.6 ms |
| The same with a command id | median 1.1 ms, 95% below 1.6 ms, worst 6.9 ms |
| A read of a resident track | median 0.03 ms |
| 10,000 events in 100 commands | 0.30 to 0.34 s |
| Recovery of a track of 10,000 events | 46 ms from the start of its journal, 6 ms with a snapshot every 1,000 events |
| A page of 200 events of the journal | 5 ms |
| The first command to each of 50 new tracks | 157 ms in all |
| The process with 51 resident tracks | 13 MB at its peak |
| A host with classes only, idle for 30 s | about 10 ms of CPU |
| The file | 25.6 MB for 30,650 events of about 190 bytes each: about 0.8 KiB an event |

What follows from it:

- A command can be awaited by the caller of a tool; the feeder needs no batching.
- A track takes a snapshot every 1,000 events. Statistics are read from the resident state, not folded from the journal.
- The spike's events were small. Real ones carry text: a message up to 20,000 characters, a task and its result up to 200,000 each. These limits exist and stay. The live state file of 2026-12-25 holds only what the caps kept, and in it a day has about 49 messages (0.8 KB on average, 95% below 3 KB), 73 reports (0.6 KB), 16 tasks (1.8 KB, with a result of 2.1 KB) and 11 waits. That is about 150 KB of text a day for all sessions together. With some six events a message and the state changes it is in the order of 1,000 events and 1 MB a day, or 90 MB in 90 days. This is an estimate from one file, not a measurement. The journal therefore holds top-level facts, not every hook, and the deletion of ended tracks (CORE-1026) is needed, not optional.
- The engine sets SQLite's `synchronous=FULL` and not `fullfsync`, so on macOS an append survives the end of the service but not certainly a power cut. The state file is written with no fsync, so what it promises today is less.
- The six crates an application depends on build on Rust 1.97.1; no toolchain change is needed on this Mac.

Left open by the spike and checked by the first slice (MCR-723), in its tests and in CI:

- a journal file past the engine's SQL schema baseline;
- the crates under the Windows compile gate and on Linux;
- a journal path with a space in it, which the config directory has on macOS, and a Windows path (CORE-1038);
- how many answers the engine keeps for command ids: they are part of the state and of each snapshot.

### Trust

- The journal is a file of the person's account, like the state file: any program that runs as the person can read or change it. It is no audit against such a program, and is not described as one.
- What the journal never holds is in D20. A Slack post that goes out is kept as its ids and its approval; an inbound Slack message is a message. "The owner typed" and a prompt are kept as facts, never their text.
- A tool that reads a track answers its root session and the Supervisor above it, and returns stored text as data.

### Known limits

- No downgrade. A build before the new schema number does not refuse the newer state file: it keeps a copy aside, uses what it knows and writes on (`read_store`). It runs without the open messages, reports, tasks, waits and needs, which stay in the journal. It also drops the track id from each session's record, so a newer build finds a session's track again by the session ids the track holds. What the older build makes in that time is imported at the next start of a newer build (Import, above).
- Pending items of a complete import can be lost in one case: the service ends after it wrote the state file's new number and before every track was told, and an older build runs next. That build writes the file without the import's id, so the next import drops those pending items, and the file no longer holds them. The copy the import kept aside does, and is the way back.
- A journal file the engine refuses (its SQL schema baseline) or cannot open is not replaced by the service. Tools that write answer "not recorded", the needs list shows one row of the service's own, and the owner chooses in the app: a build that reads the file, or to move it aside and start an empty one. That choice loses the unread messages and the open tasks, needs, reports and waits, and the dialog says so. A file that cannot be moved aside leaves the service in the first state.
- An ended track is deleted 90 days after the last thing recorded in it (CORE-1026, MCR-727). The service's own track is not, nor is one that nothing in the state file names any more, since the engine cannot list its tracks. The file does not shrink: SQLite uses the freed pages again, and until then the old bytes stay in them.
- The app still polls. The revision removes the flicker, not the delay.

## Engineering defaults

Why the D7–D9 defaults: with up to 20 agents and only the human approving (D6), prompting for every edit would flood the attention queue, so a bare launch starts on the Edit rung (D7). Parallel agents in one repository overwrite each other's files (D8).

Also decided: terminal scrollback isn't kept on disk after a session ends; the harness UI extends the Sessions workspace instead of adding a third workspace; the MCP layer stays hand-written unless `rmcp` covers 2026-07-28.

## Delivery sequence

1. **Run and view:** runner, service skeleton, LaunchAgents, terminal pane, launch profiles (generic, Claude, Codex), paste matrix, verified liveness, **attention queue with macOS notifications**. Permission prompts appear in the very first terminals, so being able to see them can't wait.
2. **One list:** transcript linking, external process sampling, active and inactive together, resume.
3. **Supervision:** supervisor MCP (2026-07-28, Tasks plus fallback), task tracker, grant and limits.
4. **Coordination:** harness MCP for agents, message store, `ask` / `listen`, dependency graph.
5. **Infrastructure:** agentgateway supervision, per-session JWTs, Atlassian then TEOB memory.

Supervision comes before agent-to-agent coordination because it reuses the same task tracker and is the simpler path: one caller, one target.

### Risk register

| Assumption | Decision it supports | How to settle it |
|---|---|---|
| agentgateway passes the Tasks extension through | Moving harness tools behind the gateway (recorded option only) | Test against 1.4.x |
| agentgateway can handle Atlassian's upstream OAuth for local agents | R9 for Atlassian | Test; otherwise keep Atlassian as a direct MCP server in each launch profile |
| Claude Code's Stop hook fires reliably at the end of every turn | R13, R7 | Fixture over 100 turns |
| Codex rollout can be linked by cwd and spawn time | R1 for Codex | Spawn 5 Codex sessions in one directory |
| Codex accepts an image by pasted path | R6 for Codex | Manual check |
| `rmcp` supports 2026-07-28 and Tasks | MCP implementation choice | Check the crate |
| Bursts ≤ 1 MB/s; scrollback ≤ 5 MB | Raw replay without an emulator in the runner | Measure in phase 1 |
| The service, run by launchd from inside `MDViewer.app`, can post macOS notifications under the app's identity | R16 with the app closed | Phase 1 spike; otherwise the service opens a minimal notifier from the bundle |
| Claude Code's Notification hook fires for every permission prompt; Codex emits an approval event or OSC 9 | R16 | Claude: seen live for a Bash approval. Codex: an OSC 9 text containing "approv" raises the item; **not yet seen live** |
| Codex's title writer is recognised by its prompt ("Generate a concise, single-line task title") | Codex turn ends, task results | Re-check on every Codex update; a wrong guess shows as a task completing with a `{"title": …}` result |
| Codex's input box is recognised on screen by "›" and "for shortcuts" | Typing tasks into a Codex session before its first turn end | Re-check on every Codex update; when the marker is missing the task stays queued and the operator is told |
| A Claude session that is quiet with no hook 10 s after start is asking a start-up question | R16 for trust and login questions | A slow start raises a false item that clears at the first hook |
