# Tools and messages

## What it does

- Every hosted agent that takes MCP gets the `mcr` server (`agent-mcr --harness-mcp`, `agent_tools`/`agent_tool` in `harness.rs`): peers, messages, reports, notes, executors, the cockpit, Slack. The Supervisor also has the `supervisor` server (`supervise`). An agent without MCP uses the same tools as a command, `agent-mcr --harness-tool <name> [json]` (`tool_cli`).
- The app draws the sessions (`LiveWorkspace.tsx`), their terminals (`TerminalPane.tsx`) and one side pane: Changes, Memory or Profile. Memory shows a session's documents; the agent documents pane itself is in [frontend.md](frontend.md#frontend-src).
- Hooks and the store: [harness-service.md](harness-service.md). Holds: [typing-holds.md](typing-holds.md). Executors and waits: [supervisors.md](supervisors.md). Endpoints: [inference.md](inference.md). Qwen Code's tools and subagents: [qwen.md](qwen.md).

## Tools between sessions, the Live list and terminals

### Who calls, and with what

**Rules**
- Nothing a caller says about itself is believed: `caller` takes the socket's peer pid from the kernel and walks up to a runner child (`peer.rs`). Anything else gets tools that refuse.
- The supervisor role can't come from a request: `create` and `session_create` always pass false, because there is one Supervisor, and its role opens the tools of `supervise`. `supervise` refuses every other hosted session, so a worker can't take over the harness. An outside agent gets these tools only when the operator allowed it, and never `terminal_write` through the CLI.
- D6 has no exception for the Supervisor.
- OpenCode's `--standalone` must stay: only its private server reads `OPENCODE_CONFIG_CONTENT` (2.4.5), and it keeps the MCP server below the session, where `peer.rs` finds it. Never give OpenCode the `supervisor` server (MCR-76).
- `bridge` outlives a restart of the service: it reconnects, replays the handshake and fails the calls in flight. Rejected: a plain pipe. With it every running agent dropped the server for good at each restart.

**What agents are told**
- `PEER_NOTE` holds no quotes: it is put into a shell word and into a TOML string.
- A resumed Claude conversation keeps its recorded system prompt. A changed note reaches it only through the MCP instructions and the skills.
- An unnamed session goes by its terminal's title (`title_name`) everywhere, so that the list, `list_peers`, addressing and message senders agree.

### Reports and notes

- Hooks must not clear a report's mark (`drop_prompt` clears prompts only): the `PostToolUse` of the report call itself would take it off at once. It goes when the operator types or presses Enter there, or, for `done`, selects the row.
- A `needs_human` mark doesn't refuse the supervisor's input; only `permission` does.
- Note and message text is never typed into a terminal or added to a prompt: a session reads it with a tool, as data. The notice that `nudge` types is fixed text.

### Notices and tasks nobody took (MCR-292)

`arm` notes a typed notice or task in `Tracked.awaits`; `took` clears it on a sign; past the wait time `untaken` marks the session and tells the operator once. It types nothing and changes no state or task.

**Rules**
- A further notice keeps the first one's time. Otherwise an agent that stands still is never reported while messages keep coming.
- Only what a new turn sends is a sign: the session's own `UserPromptSubmit`, and for a notice also its own inbox read. Nothing an old turn can still send counts (`PostToolUse`, `Stop`, a prompt), nor the `working` the harness sets itself.
- Awaited (`awaits_sign`) is only who gives a sign. A Codex that only notifies says nothing before its turn ends, so a slow one would be marked; a stuck one is the retry's case (MCR-304, not built). A task typed into an agent without turn hooks finishes as delivered. A session that ended isn't awaited.
- The mark yields to every other mark (`mark_free`) and goes only on a sign or on the operator's own Enter, not on a Codex turn the harness didn't start.

**Known limits**
- A turn the operator starts between arming and the harness's Enter counts as the sign.
- The `Stop` of an old turn that arrives after a task was typed still finishes that task.

### Ask, listen and cancelled calls (MCR-291, MCR-300, MCR-302)

**Rules**
- `await_reply` makes its first check and starts its wait under one store lock, so no answer falls between them. Only the asked peer or the harness ends the wait (`Store::reply_to`).
- A returned answer is marked read and notified, so no later notice wakes the asker for it.
- `trim` removes open questions last, but only while there are at most `OPEN_QUESTIONS_KEPT`. Without that bound, sessions that only ask would fill the store (one pair in about 13.9 hours, at `MAX_PAIR`), and then each new message would go in the `trim` of its own update while `send` answered "Stored". Past the bound they go by age, and `reply` to a removed question fails. The store never holds more than `MAX_MESSAGES`.
- An answer the agent never got must not cost it the message: `untake` makes it unread again when it can't be written, or when the bridge sends `UNANSWERED`. The service can't take a client's `notifications/cancelled` at its word: it reads that line only after its answer, and clients also cancel calls that were answered long ago. Only `bridge` sees both directions in order.
- The bridge must send no `UNANSWERED` at the end of its input: a client may close its side and still read the answers.
- `read_inbox` is no wait: what it marks read stays read.

**Known limits**
- A cancellation that reaches the bridge just after the answer left marks nothing. Neither does a client that drops an answer silently, or an agent that closed its input during the wait. A bridge from before MCR-300 sends no `UNANSWERED`. In these cases the message stays read: `listen` with `reply_to`, or `read_inbox` with `all`, shows it again.
- A cancelled wait runs to its own end and holds that connection's later calls until then.
- A message can be shown twice: when a client uses an answer it had cancelled, or when another call showed the message again before `UNANSWERED` came.

**Facts: limits of one tool call (11 Dec 2026)**
- Codex: 60 s (`mcp_servers.<id>.tool_timeout_sec`). So the default wait is 50 s, and the guide tells agents to stay below their client's limit. Its main branch sends a cancellation when it drops a call; not checked for 0.174.0.
- Qwen Code 0.29.4: 600 s, the same as `MAX_WAIT`, so a wait at the cap can lose.
- Claude Code 2.1.345: none below `MAX_WAIT` (`MCP_TOOL_TIMEOUT`). After 2 minutes it moves the call to the background (`CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS`); what the agent then gets was not checked.
- The MCP TypeScript SDK never removes a request's abort listener, so one abort also cancels earlier, answered calls (seen in Qwen Code 0.29.4).

### Smaller answers (MCR-463)

- What a tool answers stays in its caller's context and is read again at every later response, so keep answers short (`short_peer`, `guide`'s `topic`).
- `bulletin_read` shortens notes only when the agent asks (`short`). Rejected: shortening by the harness. It can't see every new conversation (`/resume`, Codex's `/new`), so it gave first lines to a context that never held the note. Not built: shortening by conversation; it needs the conversation id confirmed at each turn.

### Agent adapters and typing

**Rules**
- Ask `adapter(profile)`, never compare names; an unknown profile is a plain shell. Register a new agent in `BUILT_INS` (`agents.rs`) or `PLUGINS` (`agents/plugins/mod.rs`); its facts stand in its `Envelope` ([agent-contract.md](agent-contract.md)).
- `at_prompt` is false when unsure: text typed into a menu answers it. An agent whose box it can find must say so in its envelope (`signals.prompt`), or `nudge` never reads its screen.
- An agent whose turn ends aren't reported takes no task: the harness couldn't tell when it is done.
- A restart gives a session a new id and moves what belongs to it (`restart`); whatever you add to a session by id must move too. It must answer within the control client's 10 s (`stop_for_restart`).

### Subagents and running shells

- Subagents are activity seen in files, never verified liveness; shells come from the process table, so they are verified. Finished subagents aren't shown, and a session with a running shell isn't dimmed, even when idle.
- Only a full build of the list asks for a new lookup of subagents (`Subagents`).
- Processor time and `quietSince` are for display; the service must decide nothing from them. A command that waits on the network, a lock or a sleep looks the same as a stuck one, and the wording must keep saying so.
- Known limits: quiet times start over with the service and advance only while something asks for the list. After a gap a quiet hint can come up to `SHELL_QUIET_MS` late, and the first subagent list is an old one (MCR-333).

### The Live list

**Rules**
- The order never depends on state: a session that waits is marked, never moved, and rows in a folder stay in start order (`directorySections`). A start from a section uses the section's own folder, not an executor's subfolder.
- What the person hides is kept in the app's settings (`LiveListPrefs`), never in the harness store. `folderVisibility` is the one rule for folders.
- Forgetting an ended session (`forget_ended`) keeps its reports in Reports and its notices in the recipients' inboxes.
- A search is the list filtered, with the same rows (`SessionRow.tsx`), never a second layout (MCR-84).
- In a terminal xterm keeps Alt+Left/Right for itself (not checked again), so Back and Forward (`liveHistory.ts`) need another key there: Cmd+[ and Cmd+] on macOS.

### Terminals

**Size and mounting**
- `.hs-terminal` has no padding and `contain: strict`: the fit reads its border-box height, and content that spills out gives the Sessions area a scroll bar, which resizes the terminal again.
- Mount a `TerminalPane` only for a session a visible pane shows (MCR-139, MCR-140): one mounted hidden told the agent 80x24.
- Geometry checks stop while the window is hidden (`useOnScreen`): WebKit in the background can report an empty viewport, and against a runner without `since` the detach would cost the scrollback.

**The keep (`terminalKeep.ts`)**
- It holds the xterm itself. Rejected: serialized text, which lost the parser's state inside an unfinished escape sequence, and `reset()` before a replay, whose first bytes the old parser would eat.
- Late frames of a detached view are dropped. Closing a session drops its kept terminal, even with an open report.
- A replaced terminal takes the keyboard back only if nothing else has it.

**Drawing**
- The DOM renderer is the default, WebGL an opt-in trial build (`VITE_TERMINAL_WEBGL=1`): in the Mac demo it took a median of 619 MB (peak 881) against 180 MB.
- `terminalRenderer.ts` hooks a private function of xterm's scrollbar. It may go with an update, so it is looked for, never assumed.

**Links**
- The text is an agent's. Only Rust opens an address (`open_external`: web and mail), on a left click without a selection, and one that may not go where it looks is asked about first (`webTarget`).
- Set `linkHandler` at every mount: without it xterm asks with `confirm()` and calls `window.open` itself for OSC 8 links.
- Known limit: an address that an agent broke over lines itself isn't joined.

### The Profile pane and the figures

- The pane shows what was pinned at launch (`harness_launch_profile`; the page sends only the session), not `roles.yaml`: an edited role keeps its id and version 1, so a comparison wouldn't see the edit. Where the pin can't be read it says so and shows no model.
- Usage comes from the transcript (`session_stats`, under the Sessions workspace grant), never from what an agent says about itself. Tool output is shown in bytes; don't convert it to tokens, because transcripts record none per tool.
- The top bar's All session stats popover (`AllSessionStats.tsx`) shows the list's prompts and the app's counts. `app_counters` is their one command and never calls the service or takes the index lock. Add to its `parts`, not a second command.
- Attach counts (`attachCount.ts`): a replay that a new terminal takes over is counted once.

### The Changes pane (MCR-176)

**Rules**
- The page names a session, never a path. Its folder hint only selects: `changes::place` takes only a tree git calls registered, of the session's repository or below its folder (any `.git` file can name any common directory).
- Git runs as the operator in a folder an agent can write: only subcommands `git::run` guards, no `%G` (a repository's config can run programs).
- Git only names untracked files; the pane reads them through `open_confined`, as an agent can swap in a link. They come last, with their own limits: a flood never costs tracked ones.

**Known limits** (accepted): submodules are never followed; untracked files ignore `.gitattributes`; on Windows a link swapped in can show another file of the tree; a hint on a lost share holds one app thread, never the service.

### Supervision overview (MCR-72)

- `overview` on `mcr` returns only the caller and its descendants; the Supervisor's returns every tree.
- A status keeps its age across a session's restart (`status_since`); one from an older build has none until it is updated.

### Not built

MCP Tasks for `ask` and `listen`, groups (D9: peers are all sessions), `declare_dependency`, a messages view in the app.

## Message loops: pair limit and hop count (MCR-296)

`Harness::send`, the one path of `send_message`, `ask` and `reply`, checks three limits in this order and stores nothing when one refuses: `MAX_SENT` (40 per session), `MAX_PAIR` (24 between two sessions, both directions together), both per ten minutes, and `MAX_HOPS` (8 replies in a chain).

**Why 24 and 8**
- A ping-pong is refused at the pair's 25th message, with 12 sent by each side, well before `MAX_SENT`. Through `reply` it is refused at the 9th reply.
- A lead with five executors that asks, gets the answer and follows up uses 3 messages per pair per round, so its own `MAX_SENT` binds first.
- A review round is a request, findings, a fix and a verdict: 4 messages, at hops 0 to 3. Six rounds fit into ten minutes; two or three are usual. A status every minute is 10.

**Rules**
- A refusal never says "Stored"; all but `MAX_SENT`'s say nothing was sent.
- Exempt from pair and hops (`Message.hops` is `None`): harness notices, reports, finished tasks, Slack. The outside Supervisor's tools send no message; a hosted Supervisor that uses `send_message` is a peer like any other. `MAX_SENT` counts every message a session sends.
- A session's restart moves its messages, so the pair keeps its count.
- The operator gets a banner (`tell_loop`), and the session no mark: its next tool call would take it away, and it would stand before the `needs_human` report that the refusal asks for. Whether to add one is still the owner's choice.
- `hops` needed no higher `STORE_SCHEMA`: an earlier build only drops it; the pair limit weakens for one window, a reply chain's count restarts for good. No feature flag: no surface changes.

**Known limits**
- A rate limit misses what is slower than its rate: a loop of fresh messages, one every 25 s or slower, is never refused, and a faster one goes on at 24 per window. The hop count doesn't see fresh messages.
- An `ask` that is the pair's 24th message can't be answered within the window: the reply is refused, the question stays open, and the asker isn't told. The same holds when `MAX_SENT` refuses the answer.
- A loop through three sessions is three pairs, so only each pair's limit holds.
- In a store at `MAX_MESSAGES`, `trim` can remove the messages that the limits count, and then none of them trips.
