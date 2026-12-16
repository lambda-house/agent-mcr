# Harness service

## What it does

`harness.rs` is the service `agent-mcr --harness` on `harness.sock`, started as a `runner::Unit` like the runner. It launches sessions (`create`, `launch_as`), tracks their state, queues and types their tasks, keeps the store (`harness-state.json`) and serves the `mcr` tools ([tools.md](tools.md)) and the Supervisor's tools (`--supervise`). Terminal bytes go from the app straight to the runner, never through the service.

Related: [sequence-numbers.md](sequence-numbers.md) (the order of changes, when a change counts as published), [agent-contract.md](agent-contract.md) (what each agent can report), [runner.md](runner.md).

## Hooks and state

**Rules**
- Claude's `mcr` server is allowed on the command line too (`Claude::harness_rules`), because the rules in the settings file are not enough (see the facts below). Never name the Supervisor's server there: `terminal_write` must ask at each call (MCR-76).
- Codex's turn end counts only for the session's own thread. `hook` asks `top_level_thread` which thread is the person's: a subagent's or the title writer's turn end taken for the session's left it `working` for good, and no notice was ever typed.
- A hook with an `agent_id` (a subagent's) never moves the conversation, clears a mark or changes the state; a request for approval is kept from any thread, because the terminal waits whichever asks.
- A session that asks a question before its first hook (`stalled`, Claude's questions at start) gets a mark. A Codex that has ended no turn gets a task only when `Adapter::at_prompt` sees the input box: typed text would answer whatever is on the screen.
- What a session wants to run stays in memory (owner, 18 Nov 2026): a mark whose text may hold a command line has `Attention.unsaved`, `saved` writes `UNSAVED_PROMPT` in its place, and `waiting_notice` points to `session_status` instead of quoting. Set it on every new mark of that kind.
- `tell_waiting` tells the operator and the session's supervisor that it waits. `pump` and `nudge`, which raise a mark for a task or notice that can't be typed, tell only the operator.

**Reading the terminal (`look`, MCR-71)**
- `look` is for what no hook reports: Codex's `notify` says nothing of an approval request, and nothing before the first turn ends.
- A mark is taken back only when it made the session wait, and the session returns to `Attention.was`, not blindly to `working`: an idle one would never get queued tasks.
- What Codex announced itself is taken back by the title only when it asked at the look before, under that mark (`titled`). Else it proves nothing, and D6 must hold.
- Rejected: `tui.notification_condition` always. It tells turn ends too.

**Codex's own hooks (MCR-74)**
- Off by default. `harness_codex_hooks` turns them on after a native dialog (owner, 18 Nov 2026); no MCP tool may set it.
- No `Stop` hook: `notify` reports the turn end without trust; a second would clear a report as if answered.
- `SessionStart` gives only the conversation id: it makes no session idle; no task is typed on it.
- With `Tracked.own_hooks` a report can be lost; the title also asks for questions that block nothing: `look` marks if it asks twice and the screen has a known prompt. It goes with the title (a refusal has no hook) or if none shows after `PostToolUse`. A key is a line, no answer (`ahead`, MCR-187), under a mark from the title or a notification, one kept over a tool, or a hook's set while the title asked, unmarked or over such a mark. `codex_auto_review` drops `PermissionRequest`; the title alone marks (MCR-518, [auto-mode.md](auto-mode.md)).

## The operator's unsent line: `held` and drafts

**Rules**
- Nothing is typed into a session while the operator has an unsent line there (MCR-85: a notice was typed three times into the Supervisor's half-written prompt and sent with it). Anything new that types into an input box goes through `pump` or asks `held`. `terminal_write` skips both, as the operator approves each call, and is refused at a draft.
- The app's word trails the key, so a write also asks the runner (`keys_so_far`, MCR-170): none goes in within `DRAFT_QUIET_MS` of a key or after a new one (`ifViewInputs`), save `session_interrupt` and `answer_program_query`. A failed read refuses. With an older runner the word decides.
- A hold has no time limit, and none may be added. So it is never silent: `held_info` in the tools, `heldNote` on the row, one word to the operator and the supervisor after `HELD_TELL_MS`.
- The harness's own text can stand unsent too (`Tracked.unsent`, MCR-339: what and when, never the text). It sets `draft` as well, so an earlier build that doesn't know the field holds the session all the same, without a higher `STORE_SCHEMA`. No app owns that hold: no key count ends it, nor `answered`, nor an Enter told while a permission mark stands.
- A hold ends on Enter, when the app counts back to zero, on proof of an empty box (`check_drafts`, or a cockpit click through `stale_hold`, [cockpit.md](cockpit.md)), on Clear hold and with the session. Clear hold writes no byte, and is refused for a hold newer than the one shown.
- Where the screen can't prove it, a permission mark that goes takes a draft begun from `ANSWER_LEAD_MS` before it as the answer (`answered`, MCR-122: a digit in a menu no hook reported held everything until Enter). Not for Claude Code, whose box can be proved: there a line typed ahead of a prompt keeps its hold.

**Across app relaunches (MCR-148)**
- An app process is known by a generation from the host's monotonic clock, and the service rejects words of an older one. The generation stays in memory: the clock holds only within one boot, so saving it would need a boot identity too. After a service restart the operator ends an inherited hold with Enter or Clear hold.

**Keys**
- Shift+Enter in an agent's chat types LF, and none of its events reach xterm. It counts as typing, so the line stays held.
- `TerminalPane` keeps one plain Enter while its view attaches, only if no earlier key was dropped: an Enter after a lost key would send a broken line. It is tried once more after a reattach, then dropped, and the pane says so (MCR-354). Leaving the pane cancels what is still queued.

**Known limits**
- A line whose word never reached the service is safe for `DRAFT_QUIET_MS` after its last key only.
- The operator's own Enter within 250 ms of a task's text sends it: the task reads "failed" but runs, and a hold can stay over the empty box (Claude and Codex lose it by screen, Qwen by Enter or Clear hold). A click's line can land before a key on its way.
- An Enter that answered a dialog, but is told after the mark went, ends an `unsent` hold although the text may still stand there.
- Nothing ends the approval mark of an agent whose turns aren't tracked; text left there ends by Clear hold or with the session.

## Proof of Codex's empty box (MCR-355)

Codex draws a placeholder or a suggestion in its empty box, so on a plain screen it looks like a typed line, and the app miscounts keys Codex takes without leaving one (the wheel on its full screen, Tab to queue, `?` then Escape). Such holds never ended.

**Rules**
- Only a marked screen can prove it (`screen_text_marked`; what counts as an empty box stands at `codex_box_text` and `empty_input_box`), and only when the box was redrawn after the last input (`marked_box_screen`, `redrawn_box`): a stalled Codex still shows the old box.
- The last input is the runner's mark (`inputMark`), counted in output bytes. Rejected: the app's last word about a key. It comes once a second at most; a service restart forgets it.
- A write on the strength of a proof carries its mark (`ifInputMark`), and the runner refuses it (`INPUT_MOVED`) when input came since. Then, and when such a write fails in any other way, the hold comes back, because the line may be in the box. `proof_marks` does this for the next write after `check_drafts` ended a hold.
- Anything missing (a mark, a count, a size, an earlier runner, a mark older than the scrollback) proves nothing, and the hold stays.

**Known limits**
- A key that changes nothing in an empty box (Down, Esc beside an overlay) proves nothing; the hold stays until the next key, Enter or Clear hold.
- `answer_program_query` moves the input mark, so the next write is refused and the hold comes back. Accepted.
- Not seen: an empty box drawn just before a key, followed by a stall before Codex reads it, and a key still in the view's socket while the proof is taken or checked. The stall would have to last `DRAFT_CHECK_MS`, or `DRAFT_QUIET_MS` for a click. A placement never adds Enter; a task from the queue does.
- A service restart forgets `proof_marks` (accepted, MCR-420).
- Claude Code's proof doesn't ask for a redraw yet (MCR-419).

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
