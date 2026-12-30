# Qwen Code

## What it does

Qwen Code (MCR-285) reports from launch through Claude Code's hook names. Sources include 0.29.2's bundle, screens and transcripts and 0.29.4's deny rules. A full live run is still due (MCR-286).

See [agent-contract.md](agent-contract.md), [harness-service.md](harness-service.md), [typing-holds.md](typing-holds.md) and [tools.md](tools.md).

## The launch

**Rules**
- Qwen has no settings file flag. `QWEN_CODE_SYSTEM_DEFAULTS_PATH` selects `qwen-hooks.json` (hooks only). With [shared memory](memory-guide.md), `qwen-hooks-memory.json` also defaults `enableManagedAutoMemory` and `enableManagedAutoDream` to false. The person's settings win.
- Set both variables after Unix shell startup so the person's exports cannot replace them. On Windows set them at spawn (`Adapter::env`).
- Use one word (`--prompt-interactive=…`). A positional task would run and exit or, with a leading `-`, become an option.
- Bare launches use `auto-edit` (owner, 3 Dec 2026). Edits pass and shell commands ask. Never launch in `yolo` or classifier-approved `auto` (D18a).
- No Supervisor seat, no auto-mode root, no effort, no only list, and no inference endpoint until Qwen Code can skip the person's home and the upward `.env` and settings files (MCR-428).

**Known limits**
- Settings that a machine keeps in its own `system-defaults.json` (`/etc/qwen-code/`, or the variable set by the person) are lost in hosted sessions.
- A person whose settings say `disableAllHooks` gets a session that never reports.

## A nested `qwen`

A nested `qwen` inherits the hooks file and could rebind the conversation or end the task. Qwen sets `QWEN_CODE=1` for shell tools only. `nested_hook` suppresses hooks with that marker. Clear it at launch so an inherited value cannot mute the session.

## Late memory hooks (MCR-680)

Qwen 0.30.6 can extract memories after Stop if shared memory was off at launch or the person's settings enable extraction. The extractor's `PostToolUse` has no `agent_id` and may inherit the parent's `prompt_id`. After a turn ends, idle or waiting sessions ignore such hooks with `permission_mode: "yolo"`, even at the next permission prompt. A manual switch to `yolo` can look identical. In untrusted folders extraction can use `default` and escape the guard.

Check live that these hooks reach the bridge, Idle and prompts survive, and Qwen calls `report` with `needs_human` before stopping for a decision. Neither final text nor `set_status` creates a report.

## Subagents' hooks

A subagent runs inside the agent's process and reports under the session's id, with `agent_id`. A background one outlives its turn. `apply_hook` reads `agent_id` before anything else, for every adapter but Codex, whose hooks have their own branch.

**Rules**
- A subagent's hook changes nothing of the foreground: not the conversation, the foreign mark, the prompt's mark, the draft or the turn. Before that rule, a background read that ended took away the mark of a dialog still open, and D6 no longer saw it.
- Its own permission dialog is the operator's to answer, so it sets a prompt's mark (`Attention.child`) and the session is `waiting`: D6 holds and no task or notice is typed. Leaving the state alone was tried: an idle session then got its task typed while the dialog was open.
- The mark stands while any subagent asks (`child_asks`). `keep_child_marks` raises it again at every write of the store, whatever took it away, and foreground hooks meanwhile change only the state to return to (`child_was`).
- It ends with a later hook of that subagent (a tool, a failed tool, its end), never another's, or with a `SessionStart` of a new process (`source: startup`).
- Whether the session's own next turn ends it too is the adapter's (`child_dialogs_outlive_turn`; owner, 5 Dec 2026: per agent, fail closed). Qwen Code says yes, it outlives the turn: the approval waits in the subagent's own view while the operator submits in the main one. Every other agent says no.
- All three fields are in the state file, because a restart of the service ends neither the agent nor its dialog. An earlier build would drop them (`STORE_SCHEMA` 2). Accepted by the owner (5 Dec 2026): v0.2.3 keeps the file aside once and then writes it without these fields and MCR-292's stall marks; sessions and history stay.
- The dialog isn't in the foreground's box: a key typed while only a subagent's mark stands starts a line, and the subagent going on doesn't take that line for its answer.
- A refused dialog sends no hook. So `QWEN_HOOKS` also asks for `PostToolUseFailure` and `SubagentStop` (`CHILD_HOOKS`, MCR-310), which carry the same `agent_id`. The foreground's own change nothing: one under the old id after a foreign `/resume` would take the session back. Claude Code isn't asked for them.

**Known limits**
- 0.29.2 sends no `SubagentStop` for a subagent that was aborted. One cancelled after its refused dialog keeps the mark and the hold until a new process (MCR-312).
- In Claude Code a subagent that ends after a refused dialog with no further hook keeps the mark until the session's next turn starts; and a turn the operator starts while a subagent's dialog is open ends its mark.
- No live run has shown that the two events arrive (MCR-310).

## The input box

`qwen_box_text` proves the box from the screen's text (MCR-288); every rule fails closed.

**Rules**
- Empty is the prompt alone, or with exactly one of the two placeholders of the bundle. A follow-up suggestion drawn there can't be told from typed text, so it counts as typed.
- While the session survey is up, the next key goes to it. So a screen with its option keys on one line above the box is no input box, in any wording, as the labels are translated. The same keys in the agent's own output refuse too: the safe direction.
- `shows_empty_input_box` stays false. With true, `answered` would leave the hold of a digit that answered a prompt to `check_drafts`, whose proof the survey or a suggestion defeats for hours, and every task would wait behind it.
- `sees_prompt` stays false: the hooks report from the start, so no screen is read for a task or a notice.
- Ctrl+C stops a running turn and Escape an idle one: Escape stops nothing while the box holds text, and Ctrl+C at an idle prompt would empty the person's line.

**Known limits**
- While the survey line or a suggestion is on screen, a cockpit click places no line.
- Qwen Code runs `SessionStart` before it reads keys. A task or notice typed then can be lost; it gets the stall mark (MCR-292, MCR-301). A screen gate before typing was built and withdrawn (owner, 5 Dec 2026): each review found new races in it. It is to be redone on the [sequence numbers](sequence-numbers.md) (MCR-303).

## Transcripts and figures

Chats are `~/.qwen/projects/<folder>/chats/<uuid>.jsonl`, with Gemini-style records. The service (`transcript_stats`) and the app's index (`sessions.rs`) each have a `qwen_row`; a rule changed in one belongs in the other.

**Rules**
- Only that exact shape is a conversation (`qwen_chat_id`, `qwen_chat_file`). The walks are recursive and had taken a chat below `memory/archive`.
- Only a `user` record with no `provenance`, or `real_user`, is the person's: the writer records notifications as `user` too (`qwen_person`).
- `promptTokenCount` already holds the cached part and `candidatesTokenCount` the thoughts: never add a part again. A response counts once by its `uuid`.
- A subagent's responses stand only in telemetry (`qwen-code.api_response` with `subagent_id`). The index adds them to the totals, never to the context, turns, events or status. One with neither `response_id` nor `execution_id` can't be told from a replay and isn't counted.
- A compaction is the `system` record `chat_compression`, in the same file. The telemetry event of the same name is never counted, or one would count twice.

**Known limits**
- The compaction's shape comes from the writer's code: no real chat held one (4 Dec 2026).
- No cache lifetime is recorded, so an hour is assumed, as for Codex. No `inputEquivalent`: nobody has studied the list prices of its models.
- The shared journal package types `provider` as `codex | claude`: its provider filter, assumed-cache display and resume command leave Qwen Code out. Change `mdviewer-mj` first.

## Subagents in the lists

`session_status`, `overview` and `whoami` list them from the tail of the session's own chat (`Qwen::subagents`).

**Rules**
- A run is its `subagent_id`: two runs can share a name. Nothing in the chat proves an end, so a run is never shown as finished on a guess: it is active for 90 s after its last line (`subagentActive`), then quiet, then leaves the list.
- An end record counts only with the run's own id, which 0.29.2 doesn't write.
- Only the session's known conversation is read, under the real `~/.qwen/projects`. Results, summaries and reasons never leave the reader.

**Known limit:** the lookup reads the last 1 MiB (`QWEN_SUBAGENT_TAIL`). A subagent whose lines all lie before it isn't listed, and `started` is the first line seen.

## Documents

**Rules**
- The allowlist (`Tool::Qwen` in `agent.rs`) names only the places the bundle reads, Markdown only: settings, sign-in, history, chats and any other Markdown under `.qwen` are refused.
- `QWEN.local.md` is read at `<project root>/.qwen/QWEN.local.md` alone, and it is a file, never a folder of documents.
- A memory belongs to one project. The folder's name can't be decoded (every non-alphanumeric is `-`, and Windows lowercases it first), so the project comes from the `cwd` in its chats, else from a guarded walk. A memory whose project can't be told is shown nowhere.

**Not built**
- The user-wide `~/.qwen/memories`: it is about no project, and the tab shows a memory only in its project's session, so showing it is an owner decision. Team memory and extensions: their layout wasn't looked into.

## Consent

Session access and the session analysis MCP's grant, given when the dialog named only Claude Code and Codex, now cover Qwen Code too, with no new question. The dialog names it for new grants, and the CHANGELOG told existing readers. Whether to ask again is the owner's to decide (MCR-287, open).
