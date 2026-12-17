# Cockpit and tasks

## What it does

- Hosted sessions publish tracks, items and actions for the operator (`cockpit_publish`), or ask a question with `report` (a need). `cockpit.rs` checks and stores it and joins it, at every read, with what the harness knows (epic MCR-94).
- The panel over the Supervisor's terminal shows all tracks. What needs the operator is in the list behind "N need you" above the sessions (owner, 17 Dec 2026, MCR-568). Every other agent's pane has a board: what that session and the sessions below it published.
- A click puts a line in an input box, unsent, copies a command, or opens a link after a question.
- Copy as task and Ask in a sub-session start from a passage selected in a terminal (MCR-125).

Related: [typing-holds.md](typing-holds.md) (unsent lines), [supervisors.md](supervisors.md) (who works for whom), [tools.md](tools.md).

## The document (`cockpit.rs`, MCR-95, MCR-103, MCR-118)

**Rules**
- Two layers never mix. Published text is checked, stored and shown. What the harness knows (`Facts`, from the store alone) is joined at every read and never stored. Neither rewrites the other: a fact can't go stale, and no agent can misstate one.
- Who wrote an entry is the part it lies in, keyed by session id, never a field an agent sets. The root Supervisor's part has the key `ROOT`: it belongs to the role, so a new Supervisor continues it.
- Any hosted session may publish, only its own part and only in this structure (owner, 19 Nov 2026: "any session can publish but it must be structured"). A lead or a target is the caller or a session below it. Only the Supervisor orders tracks, adds actions on other parts' tracks, and removes another part's entries; it never edits them.
- A caller that is no hosted session reads everything and publishes nothing.
- `cockpit::load` gives an empty cockpit for a document it can't read or one of a later schema, never an error. An error there would fail the whole store's load, and the service would start without relations or messages. The strict checks stand on what a session sends (`known`).
- A lead is checked when it is given or changed (`check_track`); an action's target also at every publish while it runs (`check_action`). A session that ended stays named: otherwise one ended executor would block every later write of the part.
- A published action replaces a derived row only when its publisher stands for that session: the session itself, one above it, or the Supervisor (`stands`). Otherwise any session could hide another tree's prompt.
- The service builds `answer_prompt`, `report`, `held_line` and `human_wait` itself; no agent publishes them. They exist because the owner once missed a session at a question: "Needs you" depended on someone publishing it.
- `Cockpit::outdated` is the one place that says an entry is behind: the operator typed in its session since, or that session is gone. The harness marks the entry and tells its publisher once; it never changes the text.
- "The operator typed" comes from the app's witness of a key (`Tracked.operator_sent`), not from a hook: a prompt the harness typed isn't the owner's.
- Cockpit text goes to disk. Credential shapes are refused (`secret_shape::looks_secret`, the one detector), and a refusal never repeats the match.

## The panel and the boards (MCR-96, MCR-105, MCR-127, MCR-131, MCR-219)

**Rules**
- Published text is plain text with who said it and when; what the harness knows is a chip (`ck-live`). Nothing may look like a button while it is none.
- The harness's own rows come first and never fold. A publisher's urgency never ranks above the harness's (`harnessUrgency`), and one session can't fill the view (`ROWS_PER_PUBLISHER`).
- "Nothing needs you" is a claim of two reads, cockpit and sessions. One that hangs or fails is an error on the button, the list and the panel, never the last good one shown as now. After one, no terminal text is a need link and no list row carries a board mark.
- There is one whole read of the cockpit (`useCockpit`): the button, its list, the panel, the need links. Add no second poller, no read per row. One `needsList` gives number and rows: no second count.
- A need link in a terminal (`need:<part>/<id>`) opens the list at its card. It answers and places nothing. No terminal takes the keyboard while it is open.
- Rows move under the pointer: a mouse click around a move of the layout is dropped (`useSettleGuard`).
- A refused text gets no button (`unclickable`), and neither does a session at a prompt (`clickable`).
- A hint at an unsent line never says Ctrl+C: in a working agent it stops the turn (MCR-122).

**Decisions**
- A session's row (`SessionRow.tsx`, owner's choice of five layouts, 6 Dec 2026) has its words on the left and its meters in one fixed column on the right. Working and done differ without colour. An ended turn reads "Stopped 5m ago", not "Done", because the task may go on.
- Nothing in a track's row is cut. Old age is said once, dimmed, with the reason in the tooltip.

**Known limits**
- The count on a row (`boardCounts`) follows the service's rule for a board but isn't the service's read. The two can differ for a moment, or in a case the rule doesn't cover.

**A separate run** (`scripts/cockpit-demo`)
- launchd labels belong to the user, not to a home folder: a copy that registers a LaunchAgent takes the live app's label while the live runner is down. So its `Library/LaunchAgents` is a regular file and `background.state` says `stopped`. It starts in a clean environment, because `AGENT_MCR_HARNESS` would point its tools at the live service.

## Clicks (MCR-97)

Text an agent wrote reaches a click target here. Every rule below has a test, and none may be loosened without a security review.

**Rules**
- A click sends ids only: part, entry, the `updated` stamp on screen and an option's place in the list. No text, session, link or command comes from the page. No MCP tool can click.
- `Cockpit::act` works from the stored entry and checks again what the publish checked: the stamp, the kind, who may reach the target now, the text.
- A click never sends. `Harness::place` writes one bracketed paste without an Enter, and none may be added: the operator presses it.
- Text to place or copy passes an allow-list, not a list of known bad characters (`visible_line`, `placeable`, `copyable`): one line, only characters a person can see, no two spaces in a row, no `\` at the end (before Enter it makes a new line in Claude Code), and for a placed line no leading `!`, `#` or `/`. At most 120 characters placed and 200 copied, because the operator's eyes are the check.
- `place` sets `Tracked.draft` before it writes, so the line counts as the operator's and nothing is typed into it (MCR-85). One writer per session (`Harness::writer`): `submit` holds it from the text to its Enter and asks for the draft again under it; `place` only tries it.
- `place` refuses a session that isn't idle by its own word, asks something, has a task or a notice waiting, or was typed into by the harness in the last `PLACE_QUIET_MS`. The agent's input box must be on screen, with and without the history (`screen_now`, MCR-309): a menu takes letters and digits as keys.
- A refusal says what stands in the way and what to do there. The owner took a bare "input box not found" for "clicks don't work" (MCR-154). It never quotes the screen, the placed line or an id an agent wrote (`Placed`). `input_box_with_text` is for that wording, never to allow a write.
- A decision's line is built by the service and names the decision (`decision_line`, `need_line`), so that a bare "Yes" isn't taken for an answer to whatever the session asked last. "Ask more" places a fixed sentence.
- Links: `web_link` takes `https` and a public-looking host only, without port, user or fragment. A click on a local address would act with the browser's own sessions. The question shows the parser's parts, never the stored string, with Cancel as the default. It is in the page, because on Windows Escape would press a native dialog's second button.
- `PLAIN_HOSTS` and `GUARDED_PATHS` are the owner's lists. The setting for references (`reference_link`, MCR-457) never makes a host known: any same-user program can write it.
- A command is copied by Rust from the stored text and never run.
- A declared risk only adds caution: `reversible` isn't shown, and no option is drawn as the default.

**A stale hold** (`stale_hold`, MCR-354; owner, 6 Dec 2026)
- A lead's box stood empty while every click was refused, because an Enter never reached the service. So a click may end a hold that only the key count keeps, and place its line.
- All of it must hold: the agent's screen can prove an empty box (`shows_empty_input_box`: Claude Code, Codex; Qwen Code can't) and does; nothing else refuses; neither the hold nor a word from the app is newer than `DRAFT_QUIET_MS`; and both are unchanged under the lock that places. If the write fails, the hold comes back.

## Needs (MCR-124, slice S1)

A need is a session's question to the operator; the answer goes back to that session or to the `actor` it names.

**Rules**
- It is asked with `report` kind `needs_human` and a `need` object. The need is checked first (`Cockpit::declare`) and the report recorded only after that. The same id again is a new declaration with a new stamp.
- A guarded need (`Need::guarded`: an owner word, a secret step, or a choice that isn't reversible) is never placed by a click. The operator types it in the acting session. A go passed on by a peer or the Supervisor isn't the owner's word.
- `cockpit_publish` keeps the part's needs; only `report` (`closed`, or `done` with `need`) ends one. Ids belong to their publisher, so built lines name the part.
- `exact` places a label alone, only for a reversible go without an owner word.
- `read` also gives each need as an action, for a panel that knows only actions (`compat_action`). Nothing of that form is trusted at the click.
- A report made at a permission prompt stays open in `Tracked.pending_report`. `raise_pending`, at every store write, marks it once the prompt is gone, so no place that clears a prompt can forget it.

**Decisions** (owner; Jira MCR-124 comments 16581, 16587, 16603, 16604)
- There is no `need` tool: asking the operator stays one tool, `report`.

**Not built**
- Placing a guarded need by a click (S2). It needs a rule that takes no second answer after an Enter until the publisher asks again.

## Copy as task (MCR-125)

**Rules**
- It starts, sends and stores nothing: the operator's instruction and the passage become one text on the clipboard. No MCP or supervisor path reaches it.
- What a terminal shows is data. The instruction comes first and is required; the passage follows as quoted screen text, in a fence it can't close (`task_copy::task_text`). Only the session id names the source, never a name an agent chose.
- Rust builds and checks the text and writes the clipboard, never the webview.
- On Windows and Linux Ctrl+Shift+C is the terminal's copy and never reaches the agent, which would take it for Ctrl+C and stop its turn. Copy as task has a key on macOS only.

**Known limits**
- A token that an agent's own layout broke over two lines isn't recognised as a credential: xterm joins only the lines it wrapped itself.

## Ask in a sub-session (MCR-125 S1)

The same dialog can start a session that answers: a fork of the conversation, or a new session with only the quoted lines. Beta flag `ask-in-session`; the flag hides the offer in the page, and the service's rules hold either way.

**Rules**
- Only the operator starts a fork or a quiet executor (`Origin`); no MCP tool has either.
- The conversation to copy comes from the source's own record, never from the page. The source must be a running session of the same agent, and the agent's envelope must support `history.fork`.
- A fork's conversation is a new one; its parent's record stays as it was. Codex names no id up front, so a forked session without a conversation may take one its agent calls `resume`, with the same proof of date and folder (`takes_conversation`).
- A quiet executor (`Tracked.quiet`) is listed under its supervisor, which is told nothing of it (`listener`): its reports and late waits go to the operator alone. Not to the root Supervisor either, which may be its parent.
- The operator's own bind or detach clears `quiet`: a fork bound by hand is an ordinary executor from then on.
- What is typed into a fork passes `plain_prompt`, like any other task.

**Decisions** (operator, 11 Dec 2026)
- Fork by default, in a new pane, with a quiet parent. "Plan first" is on, because a fork works in its parent's folder.

**Not verified live**
- The conversation of a Codex fork ([MCR-417](https://teob.atlassian.net/browse/MCR-417)).
