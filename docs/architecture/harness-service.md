# Harness service

## What it does

The service (`harness.rs`, `--harness`) owns launches, sessions, task queues, `harness-state.json` and both [tool surfaces](tools.md). Terminal bytes go straight to the [runner](runner.md).

Related [typing holds](typing-holds.md), [sequence numbers](sequence-numbers.md), [agent contract](agent-contract.md).

## Experimental Feature Delivery

Native dialogs confirm opt-in, charter and launches. Reconnect or restart expires consent. The vault authenticates project history across sign-ins. Each save invalidates approval. Replacing an ended lead or same-head validator keeps the run and its limits. Each review attempt costs a round. Uncertain starts block the run and charter until the runner and harness agree or the operator confirms closure of a missing launch. Closing a missing validator still costs a round. Only active engineers count toward the cap. A replacement lead takes over its run’s engineers. Roles and skills stay pinned. No delivery grants, PR head verification or automatic verdicts. Resume stays barred by conversation hashes after expiry.

## Hooks and state

**Rules**
- Claude's `mcr` server is allowed on the command line too (`Claude::harness_rules`), because the rules in the settings file are not enough (see the facts below). Never name the Supervisor's server there: `terminal_write` must ask at each call (MCR-76).
- Codex's turn end counts only for the session's own thread. `hook` asks `top_level_thread` which thread is the person's: a subagent's or the title writer's turn end taken for the session's left it `working` for good, and no notice was ever typed.
- A hook with an `agent_id` (a subagent's) never moves the conversation, clears a mark or changes the state; a request for approval is kept from any thread, because the terminal waits whichever asks.
- A session that asks a question before its first hook (`stalled`, Claude's questions at start) gets a mark. A Codex that has ended no turn gets a task only when `Adapter::at_prompt` sees the input box: typed text would answer whatever is on the screen.
- What a session wants to run stays in memory (owner, 18 Nov 2026): a mark whose text may hold a command line has `Attention.unsaved`, `saved` writes `UNSAVED_PROMPT` in its place, and `waiting_notice` points to `session_status` instead of quoting. Set it on every new mark of that kind.
- `tell_waiting` tells the operator and the session's supervisor that it waits, also when no input box was seen for a task or notice. That mark (`Attention::own`) keeps D6 but asks nothing: a key there starts a line ([typing-holds.md](typing-holds.md)).

**Reading the terminal (`look`, MCR-71)**
- `look` is for what no hook reports: Codex's `notify` says nothing of an approval request, and nothing at all before the first turn ends.
- A mark is taken back only when that mark made the session wait, and the session returns to `Attention.was`, never blindly to `working`: an idle session would never get its queued tasks.
- What Codex announced itself is taken back by the title only when it asked at the look before, under that mark (`titled`). A title that never asks, or asked only before the mark, proves nothing, and D6 must keep holding.
- Rejected: making Codex announce always (`tui.notification_condition`). It then announces every turn end too.

**Codex's own hooks (MCR-74)**
- Off by default. `harness_codex_hooks` turns them on after a native dialog (owner, 18 Nov 2026); no MCP tool may set it.
- No `Stop` hook: `notify` reports the turn end and needs no trust, and a turn end reported twice would clear a report as if the operator had answered it.
- `SessionStart` gives the conversation id and nothing else: it doesn't make the session idle, so no task is typed on it.
- With `Tracked.own_hooks` a report can be lost; the title also asks for questions that block nothing: `look` marks if it asks twice and the screen has a known prompt. The mark goes with the title (a refusal has no hook) or if none shows after `PostToolUse`. While such a question may be open, a key is a line and no answer (`ahead`, [typing-holds.md](typing-holds.md)). `codex_auto_review` drops `PermissionRequest`; the title alone marks (MCR-518, [auto-mode.md](auto-mode.md)).

## A session's conversation (MCR-179)

Codex's folder question offers "Back to Agent Command Center", a list of every Codex task on the machine. On 26 Nov a validator opened another session's task there, and its hook bound that thread to the wrong session.

**Rules**
- `takes_conversation` alone decides whether a session takes a conversation: the one it was launched with (`Tracked.launch_conversation`), or one proved to have begun after `Tracked.launched`. Never one another session holds, one this session rejected, or a start called `resume` (except for a fork that has no conversation yet).
- A Codex thread id dates itself (UUIDv7, `uuid7_ms`), compared with no slack, and its rollout must name the session's folder. Without a rollout only a `startup` start binds a thread, never a turn end.
- Anything else is `Tracked.foreign`: its prompts, tools and turn ends change no state and end no task, but a request for approval is still marked (D6). `FOREIGN_MARK` comes back whenever no other mark stands, so an Enter doesn't take it away.
- Before a Codex session named its conversation, and later for an idle one without hooks of its own (`conversation_unwatched`), text is typed only on proof (`own_conversation_shown`): a fresh screen in its own folder, or its own rollout open in its process and no other but its subagents'. The proof is read again under the writer lock just before the text.
- The harness doesn't trust folders for Codex (MCR-181, the owner's decision).

**Known limits**: the 250 ms between text and Enter aren't proved again, because the pasted text changes the box. `open_files` works on macOS and Linux only.

## The state file and session ends

**Rules**
- The state file is never written over what was not read (MCR-99): `read_store` reads each part on its own, so add every new part there. A file nothing can be taken from is moved aside, one with bad parts or another layout is copied aside first (`keep_aside`). One that can't be opened may be whole: it is never moved, and `frozen` stops every write of that run.
- An update whose image equals `Store.written`, state numbers left out, writes no file (MCR-335). Only a write that was renamed into place sets `written`, so a failed one is tried again at the next update even if nothing changed. `Perf::saved` is no baseline: a failed write moves it too.
- `version += 1` and `wake_waiters` run on every update, written or not: `await_reply`, `listen`, `task_wait` and `attention_wait` wait on them. `update` stays synchronous, with no writer thread and no delay.
- `Store::end` is the one way a session ends in the store (MCR-75); `set_state`, `apply_hook` and `apply_look` leave an ended one alone. A report's mark outlives the exit, and the results and messages of an ended executor stay in the recipient's inbox.
- A record is forgotten only if the store held it before the runner was asked (`runner_sessions`, `keep_listed_of`, MCR-322). A launch writes its record after the runner's answer, so an older list took the record of a running session and nothing brings one back. A `list` reply without a `sessions` array is no list (MCR-476).

**Known limits**
- A state file changed or deleted from outside is not noticed until the store changes.
- Not built: adopting or ending a session that runs without a record (MCR-322); a cheaper `saved` while an unsaved mark exists (after MCR-335).

## What others may read

- Titles and roles of earlier conversations (`transcript_summary`) go to the app and the hosted Supervisor while the Sessions workspace grant is on (owner, 18 Nov 2026). An outside agent gets ids, folders and times; `summaries_for` alone decides it. The role is a guess, and the page says so.
- The counters (MCR-330, `harness_perf.rs`) are read with `printf '{"op":"stats"}\n' | nc -U harness.sock`, answered before the caller is identified. So they hold numbers and source lines only, never a title, path or command line, and are never stored, logged or sent. `stats` is never a supervisor or MCP tool.
- A new counter goes into `Perf`, not into a field of `Harness`: its mutexes are leaves, and `update` wakes the waiters before it counts, because a reader may hold the table a while. Updates less writes is not the number of skipped writes: failed and frozen ones count too.

## Facts about the agents

- Claude Code 2.1.341, in `auto` under a root, asked before every `mcr` tool although the settings file and the project's `settings.local.json` allowed it (10 Dec 2026, MCR-414).
- Codex runs a hook only after the person trusted it in Codex. It keeps the trust in the person's `config.toml` as a hash that covers the command, so another program path asks again; trust for hooks passed with `-c` holds for later launches. A hook that prints nothing leaves the approval to the person (0.170).
- Codex runs hooks for its subagents under the session's own `session_id`, with `agent_id` added (0.170).
- Codex redraws its box within milliseconds of a key. What its box looks like (0.172 to 0.174) stands at `codex_box_text`.
- Claude Code, Codex and Qwen Code read LF as a line break (Qwen Code 0.29.4 names Ctrl+Enter on Windows, where LF is not verified).
