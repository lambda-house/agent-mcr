# Fewer permission prompts, same guarantees

**Status:** accepted; the operator decided its three points on 24 Dec 2026 ([Decisions](#decisions-for-the-owner)). Built so far: the operator is told of a blocked input box behind an open report ([#209](https://github.com/lambda-house/agent-mcr/pull/209), [section 10](#10-a-blocked-input-box-is-always-told)), step A ([MCR-700](https://teob.atlassian.net/browse/MCR-700): the guides and the sender's answer for a blocked input box), step B ([MCR-702](https://teob.atlassian.net/browse/MCR-702): **Can be ended**, the `done` hint, the path warning, the [prompt ledger](#7-a-prompt-ledger), the [mode a session is in now](#2-show-the-mode-a-session-is-in-now) and [one need, one item](#6-one-need-one-item)), step C ([MCR-703](https://teob.atlassian.net/browse/MCR-703): [`willAsk`](#1-preflight-what-a-launch-will-ask), the first item of the [Supervisor guide](#8-supervisor-guide-before-starting-a-round), and adding a root in the app, on macOS), and Claude Code's folder trust under a root. Step E is stopped ([section 3](#3-validators-below-a-delivering-lead-keep-asking)). The rest is in [the steps](#order-and-acceptance).

**In short:** most prompts in a supervised round come from how sessions are launched, not from risky work. In the round measured, most Codex validators ended up without a sandbox, so the prompts did not make it safer. Launch sessions so that routine work doesn't ask, show the mode a session is really in, and send the operator only what is theirs to decide. The same round also showed executors left open after their work, and leads that were blocked without anyone being told; both are covered here.

## What one round showed

One working day, one Supervisor, 8 leads and their 20 executors (12 Codex, 8 Claude Code). No `auto-mode.json` existed. The figures were rebuilt from transcripts and the state file, because the harness keeps no history of prompts.

| Observation | Count |
|---|---|
| Executors that ended up in another mode than they were launched in | 18 of 20 |
| Codex validators switched to `danger-full-access` with approvals `never` | 11 of 12 |
| Of those 11, shown by the harness as `workspace-write (profile)` | 11 |
| Claude Code executors switched from `acceptEdits` to `auto` | 7 of 8 |
| Time the eighth had stood at one prompt when this was measured: may it read the approved plan? | over 2.5 h |
| Start delay of three Claude Code executors in new worktrees, at the folder trust dialog | 18 min each |

The leads and executors sent 32 `needs_human` reports:

| What the report asked | Reports | Should it reach the operator? |
|---|---|---|
| Answer a prompt in another session's terminal | 12 | No |
| The same question again | 5 | No |
| Sign in to an MCP server | 2 | Yes, once, before the round |
| A decision, an owner word or a colleague's approval | 13 | Yes |

The 12 were folder trust (5), reading the plan or writing in a second worktree (4), a read-only `ps` (2) and a held input box (1).

While they were still sandboxed, the Codex validators asked to leave it 22 times:

| Cause | Requests |
|---|---|
| sbt's boot lock in the shared cache | 11 |
| Downloads: a chart, a schema, a checksum | 5 |
| PostgreSQL's shared memory and socket | 3 |
| MCP sign-in | 1 |
| Git's index lock, which a worktree keeps in the main repository | 1 |
| `ps` | 1 |

At the end of the day, 17 of the 20 executors were still open. Fifteen of them had handed in their work and had been idle for 1.7 to 8.5 hours. Two leads had missed 9 messages, some for almost three hours: text stood in their input box, so the harness typed no notice.

## Why it happened

1. **Nobody was told that no root was set.** [Auto mode](architecture/auto-mode.md) already covers Claude Code's mode and folder trust, and the build caches for Codex. Without the file, each launch falls back silently and the operator pays per session.
2. **A Codex executor below a delivering lead never gets automatic review**, even under a root. The reason given is that Codex can't enforce the delivery denies. Validators of a delivering lead are the usual case, so the main user of Codex is excluded. The sessions then ended up in full access, which enforces nothing at all.
3. **The harness shows the launch, not the present.** `effectiveMode` describes the launch. A validator with full access looks sandboxed, to its lead and in the record of its verdict.
4. **Folder trust is asked in the terminal, after the start.** A task can't be delivered meanwhile. After the dialog, the input box can stay held.
5. **Leads hand over paths instead of content.** The approved plan is in Claude's own folder, outside every executor's folder.
6. **A prompt is announced twice.** The harness marks the session as waiting, and the lead also reports it.
7. **The guides hardly said when to end an executor.** Until step A, the peers guide said "once it is idle and you no longer need it", the lead guide only "End idle executors with `executor_end`". Neither tied it to a result, and the Supervisor guide had no rule. Still nothing reminds either of them.
8. **An open report hid a blocked input box.** Until #209, `raise_own_mark` and `overdue_holds` marked a session only when it had no other mark (`mark_free`). `tell_behind_done` covered only an open `done` report, and only where Claude Code's input box wasn't seen, not a held line in it. Both blocked leads had an open `needs_human` report.

## What must hold

- D6 stands: the harness, a Supervisor and a peer answer no prompt.
- No profile gets the Auto rung, `never` or `danger-full-access`. Only a root promotes.
- No agent changes `auto-mode.json`, or gets another agent or the app to. The operator edits it, or the app writes it on their click ([decision 3](#decisions-for-the-owner)).
- Implementers on Codex keep asking the operator.
- Nothing here puts new command text, paths or plans into a store, report or log.
- `modeNow` and its badge speak only of the session's own conversation. An unrestricted mode in another one opened in its terminal gets no badge.

## Design

### 1. Preflight: what a launch will ask

**Part 1, built.** `session_create`, `executor_create` and `session_restart` answer with `willAsk`, a list of fixed codes:

| Code | Meaning |
|---|---|
| `no_root` | The launch had no auto-mode root, and one would have changed it |
| `trust` | The folder's trust could not be recorded for Claude Code, so it may ask |
| `operator_reviews` | Codex's approvals go to the operator, and a root for this folder alone doesn't change that |
| `sandbox_plain` | The check refused the socket and cache profile, so Codex has its plain sandbox. Never given on Linux and Windows, where it always has that |

- **It comes with the launch, not before it.** The codes are what the launch decided or read; nothing more is run or asked for them. Outside Windows, a task given with the launch is on the command line by then. So a round starts its sessions without a task first ([section 8](#8-supervisor-guide-before-starting-a-round)). No tool answers for a folder without a launch: an agent could use one to look for a folder that asks less.
- **Codes only.** The reason, a path or the root is never in the list. `effectiveMode` keeps its fixed words.
- **An empty list means that nothing known will ask, except when `effectiveMode` says that the auto-mode roots were not used.** Codex's approvals then go to the operator all the same. It isn't a promise. No list, as from an older service, means unknown.
- `no_root` is left out where a root changes nothing: the root Supervisor, plan and read-only profiles, and agents without root support. If only the root is missing for Codex's own review, the list has `no_root` and not `operator_reviews`.
- `no_root` is also left out for Codex when `auto-mode.json` can't be used: the file needs a repair, not another root. `effectiveMode` gives the reason. (Claude Code isn't started then.)
- **`operator_reviews` below a session without a root.** A Codex executor may have automatic review only if the session above it can pass it on, and one without a root can't. There a root for the upper session can help: it is added, that session is started again, and it starts a new executor. It doesn't help an implementer or a read-only Codex profile: they always ask the operator, whatever root there is.
- `trust` is known in one case: the harness tried to record it under a root and failed. It is left out, though the agent may ask, for Claude Code without a root or on an inference endpoint, for Codex (it decides itself whether it trusts a folder) and for every other agent.
- **`mcp_auth` is left out.** No code knows whether an MCP server is signed in, and finding out would start servers or use the network.

**The start menu** says the same in plain words, before the start. The app reads the operator's own files for it (`start_asks.rs`): it starts no process, writes nothing and doesn't ask the service, so no agent can reach it. It shows `no_root` as known. `operator_reviews` and `sandbox_plain` need Codex's check at a launch, so they are shown as "may", and `trust` not at all. A folder that doesn't answer in 2 seconds, an unreadable file and a start on a new branch show nothing.

**Part 2, built: add the root on the operator's click.** The first `no_root` launch the Supervisor makes raises one item in "N need you": "Your Supervisor started a session in a folder that no auto-mode root covers, so sessions there ask you for each command", with what a root gives. It names no path, links the session, and comes once per installation. Its button opens **Settings → Auto mode**. There the operator chooses a folder in the native picker and confirms it in a native dialog, and the app writes the file (decision 3). No agent tool can.

The security review of 25 Dec 2026 passed it with conditions: 4 to 20 of [comment 20876](https://teob.atlassian.net/browse/MCR-703?focusedCommentId=20876). [auto-roots.md](architecture/auto-roots.md) has the rules that must hold. In short:

- Only the app's main window can write, with no service op, MCP tool or CLI flag for it, and one dialog at a time. Enter typed ahead and Escape cancel.
- The picker starts in the home folder with nothing filled in. The dialog shows the whole resolved path and every grant, and the folder is checked again after the click.
- Folders that would cover too much or that others can write are refused. A file that can't be read is refused, never repaired.
- The setting lists every root, also those a launch doesn't use, and removes them. It is there with the feature off too.
- **Only macOS has the add button** (and so the offer). Measured there: Return presses **Don't Add**, Escape **Cancel**. On Linux the dialog library sets no default button, so what Enter does isn't shown. On Windows the owner, the rights, the volume and the identity of a folder aren't checked. Both have the list and the removal.

### 2. Show the mode a session is in now

Built in MCR-702.

- `modeNow` stands beside `effectiveMode`, which still describes the launch. It is the agent's own report, labelled as such and never as verified: `mode`, `unrestricted`, `reportedBy: "agent"`, `reportedAt` and `stale`.
- Claude Code: `permission_mode` in the hooks of the session's own conversation, never a subagent's. A switch shows at its next hook.
- Codex: the approval and sandbox policy in the latest `turn_context` row since the launch, read by the worker that reads the [context figures](architecture/context.md). Codex 0.180 names the sandbox only as a `permission_profile`, earlier versions also as `sandbox_policy`; where the two differ, the less restricted counts. The transcript is read after each hook and every 15 seconds while a turn may run, so a switch shows within about 20 seconds of the start of the next turn, not when it is made. The `permission_mode` in Codex's hooks isn't used: it doesn't name the sandbox. A fork can copy its parent's rows with new times, so it may show the parent's policy until its own first turn is read. Without Codex's own hooks, nothing tells the harness of a `/new` or `/resume` before the new conversation's first turn ends: until then the old conversation's mode is shown as current, and a report made in that turn records it.
- Both come from fixed lists. Any other value is shown as `unknown`, and its text is kept nowhere. `unrestricted` is then null, not false, and the row and card say **Mode unknown**.
- It is null before the first report, for other agents and for an ended session; a restarted session starts without one. It is `stale` while nothing was heard since the service started, while another conversation is known to be in the terminal, when a Codex transcript that was due couldn't be read for 30 seconds, at a `done` report also when it wasn't read to its end within 1.5 seconds, and while the clock is set back to before a Codex session's launch. A stale value always has its time.
- The state file is written when the mode changes, not when it is repeated. After a restart of the service, `reportedAt` is therefore when that mode began.
- A Codex session without a sandbox (`danger-full-access`) or a Claude Code session that skips its prompts (`bypassPermissions`) gets an **Unrestricted** badge on its row and card, and `unrestricted: true` in `overview`. Approvals `never` inside a sandbox don't count. It is a badge only: nobody is notified, and nothing is refused or ended. An unrestricted mode in another conversation opened in the terminal gets no badge: its hooks aren't the session's own, so the last mode of the session's own conversation stays, as stale.
- Each `done` report records `modeNow`, because the harness can't tell which one holds a verdict. When it was unrestricted, the message that brings the report to the lead says so before the agent's text, and so does the message about a validator's verdict in a unit. The verdict still counts. Without Codex's own hooks, a Codex session's transcript is known only from its first notify, at the end of its first turn, so a report in that turn has no mode. The messages then say that the mode is not known, and also when the mode is stale, with the last one reported. A result read with `task_status` or `task_wait` doesn't say it.

### 3. Validators below a delivering lead keep asking

Stopped. The plan was to let a Codex validator below a delivering lead use automatic review, with the delivery denies loaded as `forbidden` rules (decision 1). Its security review failed, and the operator stopped the step on 24 Dec 2026 ([MCR-704](https://teob.atlassian.net/browse/MCR-704)). These validators keep asking the operator, as today. Why:

- Codex 0.180.0 can't load rules for one session. Only a Codex home that the harness owns could hold them.
- The rules match the start of a command. They miss `gh api`, `git -C <dir> push`, `env`, scripts and output redirects.
- A rules file or an `AGENTS.md` in the commit under review can interfere.
- Where a saved `allow` rule of the person matches such a form, nobody decides. A rule for `gh`, for example, matches every `gh api` call, and Codex then runs it outside the sandbox without asking the operator or its reviewer ([MCR-707](https://teob.atlassian.net/browse/MCR-707)). An earlier version of this section said the reviewer decides then. That was wrong.

Since MCR-707 the socket profile (macOS, under a root) denies one read, and Codex then keeps such a command in the sandbox. With automatic review, an escalation that a rule matches goes to the reviewer. With the operator as reviewer Codex still asks nobody, and the command fails if it needs more than the sandbox gives. Removing the rule and starting the session again brings the question back. "Don't ask again" at a prompt saves such a rule. Every other Codex session (outside a root, read-only, on Linux or Windows, or after a refused launch check) works as described above, and its `effectiveMode` says so.

The denied read has a second effect, whoever reviews and with or without a saved rule: Codex runs an approved escalation in a wider sandbox, not without one (read in the source of 0.180.0). Results with `codex sandbox`, not in a live session:

- `git commit` worked. In a live 0.180.0 session, approval alone left GitHub blocked. The operator can [allow exact hosts](#codex-network-access) for HTTPS Git and `gh` in the socket profile.
- Fails even when approved: `ps`, plain `ssh`, a nested `sandbox-exec`, another program's Unix socket such as ssh-agent's (Docker's by the same rule, not tried), a server on the local network, and listening on TCP unless the session has `+ ports`.

The owner accepted this loss on 28 Dec 2026. A switch to Full Access in the running session kept the proxy in the live test.

Automatic review for these validators comes back only if the [ledger](#7-a-prompt-ledger) shows that too many prompts are left. It is then a redesign with its own Codex home and its own security review.

Of the 22 requests above, the caches of a root should remove the 11 for sbt. The others stay the operator's.

### 4. Settle folder trust before the start

- **Claude Code:** built. A root writes the trust record.
- **Codex, a worktree of a repository it already trusts:** nothing to build. Codex takes the trust of the main repository (read in its source, 0.177.4). So the config and rules of the commit in that worktree load too, also in a validator's checkout of an unreviewed commit. Hooks come from the main checkout.
- **A repository Codex doesn't trust yet (decision 2: not yet):** the app would ask once per repository, before the launch, name what trust loads (the project's config, hooks and rules), and pass the trust on each launch's command line. Open: where the answer is kept, since any process of the user can write a state file. Rejected: writing Codex's config file, which is the person's.

### 5. Give executors what they need inside their folder

- Built (step A), lead guide: put the plan's relevant part in the task. Never send an executor to a path outside its folder.
- Built (MCR-702): `task_assign` and `executor_create` return a warning when the text names an absolute path outside the target's folder and temporary folders. A warning, not a refusal: the path may be context. It is decided on the text alone and misses a path rather than warn of something else.
- Built (step A), lead guide: an executor works in one worktree, and work in several is split. Not one executor in the folder that holds them, which would make other sessions' checkouts writable to it. An implementer and a validator may still share the one folder of a unit.

### 6. One need, one item

- Built (step A), guides for leads and the Supervisor: never report another session's permission prompt that `overview` shows as its `attention`. The operator sees it on that session's row.

The rest is built with [MCR-702](https://teob.atlassian.net/browse/MCR-702):

- **Asking again.** `report` with `needs_human` takes `replaces: <report id>`, the caller's own open question. A question with a `need` is asked again under its `need.id`, with or without `replaces`. Both count alike: the item keeps its place and first time, and says how often it was asked. A plain report may be replaced by a new need, when choices come later.
- **Refused:** any other id (unknown, answered, closed, of another kind or another session's), in the same words for all, so that a refusal tells nothing of another session. A new item instead would let the caller believe that the two are one. Refused too: a need's report under another `need.id`, and one report for two open questions. Nothing is recorded.
- **Notification.** The same question asked again doesn't notify the operator or wake the lead. A changed one does, and so does a need when the operator has typed since in the terminal of the session that asked, the Supervisor included, or where the answer goes: only the asker knows whether that was the answer. The same means the same text, choices, owner word, actor, place, detail, reason, refs and `answerFrom`. Urgency, `checkBy` and `blocks` don't count.
- **An answer is never carried over.** Each asking has its own stamp, so a click on an earlier one is refused. While a placed answer to a need stands unsent, its question can't change under the same id, also not by closing it first. Limits: the service forgets at its own restart which need a placed line answers. And it can't tell what the operator typed by hand, so an owner word that they typed and haven't sent doesn't stop a guarded question from changing.
- **Hint.** A second open need with the same refs is accepted, and the answer names the first need and its report. The answer also names a plain question that loses its row, because a session has one open question without a need.
- **Groups.** The list behind "N need you" has a heading for what the operator does: **Answer a prompt**, **Decide**, **Get someone's approval**, and **Do it yourself** for secret steps, live checks, links, unsent lines and overdue waits. The group comes from the row's kind and never from an agent's text. Only the asker knows that another person has the answer, so it says so with `answerFrom: someone_else` on the report. Without that word, as in every older report, the question is under **Decide**. The number stays the number of rows.
- An earlier build that writes the state file drops the count, the first time and `answerFrom`, and misreads nothing.

### 7. A prompt ledger

Built ([MCR-702](https://teob.atlassian.net/browse/MCR-702)). The harness records each prompt when its mark ends: session, agent, profile, kind, tool name without arguments, start, end. Nothing of what was asked: no command, path, justification, question or plan. A tool name that isn't 1 to 64 letters, digits, `_`, `-`, `.` or `:` is left out.

**Where it shows.** Profile has the session's own prompts and minutes, by kind. All session stats has the sum over the sessions still listed, then one line per supervisor tree with more than one session. A tree stands for a round, because the harness knows no other grouping of one. A closed session takes its figures out of both views. The minutes are the sum of the sessions' waits, so two that waited at once count twice. A prompt that stands shows as open and isn't in the sums.

**The kind** is recorded only where the harness knows it, else it is `tool`:

| Kind | Claude Code | Codex |
|---|---|---|
| `plan` | The plan tool's hook | Never: its plan question is a plain notification |
| `trust` | Its own trust question, read from the screen while the session starts | The same, also for its question about hooks |
| `held` | An unsent line holds waiting work, once the operator is told | The same |
| `sandbox` | Never | Never yet: the hook, as the harness reads it, doesn't say that a request leaves the sandbox |
| `tool` | Every other prompt, a sign-in or an MCP server's question too. The name comes from its notice | Every other prompt. The name comes from its hook |

**One prompt, one entry.** Several signs can tell of one prompt: the title or screen, a notification, a hook. A new mark is the same prompt when it comes from a sign that hasn't told of it yet and the kinds agree. Otherwise the first prompt ends there. A subagent's prompt counts from its first sign until the subagent goes on.

**Not recorded:** requests Codex's own reviewer decided, reports, plain notifications, the harness's own marks (such as an input box it can't see), and which subagent asked. A prompt the harness never marked isn't there either. A second request behind Codex's first may count as one with it.

**Restarts.** An open prompt is in the state file. After a restart of the service it goes on with its first start while its mark stands. If the mark is gone, it ends then, so the time without a service counts as waited. When a session is restarted, its open prompt ends and its entries move to the new session.

**Bounds.** 100 ended prompts are kept per session and 1,000 in all. The oldest go first, those of closed sessions before the others. A listed session's sums still count what went. An earlier build drops the ledger when it writes the state file, and misreads nothing.

### 8. Supervisor guide: before starting a round

Built: items 2 to 5 in step A, item 1 with `willAsk` in step C.

1. Start one session per profile and folder you plan to use, without a task, and read `willAsk` in each answer. Never choose another folder, profile or agent to avoid prompts.
2. Put every operator step (root, sign-ins, trust) in **one** need, and wait for it. A root counts from a session's next start, so start the `no_root` sessions again after one was added. When `effectiveMode` says that the roots were not used, the step is to repair `auto-mode.json`, also with an empty list.
3. Give work to one lead and one validator first, and to the rest when both have finished a turn without a prompt.
4. During the round, relay decisions only. Give each with its recommendation and what happens without an answer. A blocked input box is reported too when the sender's note says so ([section 10](#10-a-blocked-input-box-is-always-told)).
5. After each round, compare open executors with open work, and ask each lead to end the ones it no longer needs.

### 9. End an executor when its result is accepted

**Lead guide** (built, step A; the peers guide agrees), in place of "End idle executors with `executor_end`". The sentence after it, on reading the worktree result, stays.

- End an executor as soon as you have accepted its result: a validator after its verdict is recorded, an implementer after its commit is pushed or otherwise kept. A later round gets a fresh executor.
- Before that, read its last report and check that no work exists only in its folder: no uncommitted change, and each local commit on a named branch.
- Keep one open only for a round that starts now.
- Before your own `done`, end all of them, or name each one you keep and why.

**Harness** (built, MCR-702):

- An executor that is idle, has no open task, and whose last task or `done` report its lead has read for 30 minutes gets the mark **Can be ended** in `overview` and on its card. One notice per hand-in waits in its lead's inbox for the next read, as a status report does: the lead is not woken for it. A turn since the reading starts the 30 minutes again. "Read" is what the harness knows: the lead got the text from `read_inbox` or `listen`, or, for a task's result, from `task_wait`, `task_status`, `session_status` or `session_result`. On the root Supervisor's channel `task_wait` does not count, because nobody says there that the client gave up on the call. A Unit's sessions get no mark, because the Unit closes them.
- `report` with `done` from a lead returns its open executors as a hint. It isn't refused.
- Nothing is ended automatically. Rejected: a time limit that ends sessions. An idle executor may hold the only copy of its work, or wait for a build.

### 10. A blocked input box is always told

- Built (#209): when a message or task can't be typed into a session, the operator is told, also behind the session's own open report. That is so when an unsent line stands in the input box, or when the harness has read the screen and doesn't see a free input box or that the conversation is the session's own. Two cases are still silent: a screen that can't be read (MCR-376), and a message for a resumed Codex session whose input box isn't seen before its first turn. The report stays the mark while it is open. One stuck wait is told once, whatever becomes of the report: if it outlives the report, its own mark follows without a second notification.
- Built (#209): the session's row says under the report, in fixed words, that work waits. The "N need you" list says it on the session's row, or in a row of its own (MCR-724). Still to build: the same line on the Spatial Grid card, and the number and age of the messages.
- Built (#209): the session's supervisor gets one inbox notice per wait, with the reason.
- Built (MCR-724, for MCR-706): the operator is told behind any other mark too, except a permission prompt, which has to be answered first: a wait that ran past its time, a conversation that is not the session's own, a plain notification of the terminal such as Codex's "Agent turn complete". That mark and its text stay. Counting a plain notification as no mark was tried and rejected: it repeated banners, and it lost text the operator needs, such as Codex's plan prompt.
- The operator isn't told of an unsent line in a session that is still starting, or whose state the harness doesn't know.
- Built (step A): when the box is blocked at the moment of the call, `ask`, `send_message`, `reply` and `task_assign` answer with `blocked: "input_box"`, unless the work was delivered before the answer. The note says that the message or task waits until the harness can type there. Where the harness tells the operator, it says so and that the sender need not report it. In the case of the point above, and at a permission prompt, it promises nothing and lets the sender report it. One judgement decides both what the operator is told and what the note promises. The answer carries nothing from the screen. The two silent cases above get the usual answer.
- Nothing is typed over the text (MCR-85). A suggestion the agent drew itself is already known by its faint drawing and blocks nothing (MCR-539); any other text does, whoever typed it.

## What still asks

Owner words, sign-ins, plan approval, a new repository's trust, anything the reviewer or classifier refuses, each `terminal_write` of the Supervisor, and the escalations of a Codex session that isn't eligible for automatic review, for example an implementer, a session below a delivering lead or one outside a root. The exception is an escalation that a saved Codex `allow` rule of the person matches: there nobody is asked. It runs outside the sandbox, or, in the socket profile, stays inside and may fail ([MCR-707](https://teob.atlassian.net/browse/MCR-707), [section 3](#3-validators-below-a-delivering-lead-keep-asking)).

## Decisions for the owner

Decided by the operator on 24 Dec 2026.

| # | Question | Decision | Recommendation it followed |
|---|---|---|---|
| 1 | May a Codex validator below a delivering lead use automatic review? Amends D6's exception (MCR-518) | **Stopped** the same day: the security review it depended on failed ([section 3](#3-validators-below-a-delivering-lead-keep-asking)). Before that: yes, after a security review and only with the `forbidden` rules loaded | Yes, with the `forbidden` rules loaded. In the round measured, 11 of 12 Codex validators ended up in full access |
| 2 | May the app ask once whether Codex may trust a repository it doesn't know yet, and pass that trust on each launch's command line? | **Not yet** | Not yet. First settle where the answer is kept, since any process of the user can write a state file. Until then Codex asks in the terminal, as today |
| 3 | May the app write `auto-mode.json` on the operator's click? Amends the rule in `AGENTS.md` and [auto-mode.md](architecture/auto-mode.md) that only the operator edits it | **Yes**, with the native dialog. The rule changes with step C | Yes, with a native dialog that names the folder and what a root grants, and says that folder trust stays after the root is removed. No agent tool |

## Order and acceptance

| Step | Contents | Issue | Decision |
|---|---|---|---|
| A, built | Guides (5, 6, 8 without its first item, 9) and `blocked: "input_box"` in the sender's answer (10) | [MCR-700](https://teob.atlassian.net/browse/MCR-700) | None needed |
| B, built | **Can be ended** and the `done` hint (9), the path warning (5), the prompt ledger (7), `modeNow` (2), `replaces` and the grouping (6) | [MCR-702](https://teob.atlassian.net/browse/MCR-702) | None needed |
| C, built | `willAsk` (1), the first item of guide 8, and the root question (1), on macOS | [MCR-703](https://teob.atlassian.net/browse/MCR-703) | 3: yes, with the native dialog |
| D | Codex trust for a new repository (4) | [MCR-692](https://teob.atlassian.net/browse/MCR-692) | 2: not yet |
| E, stopped | Validator review (3) | [MCR-704](https://teob.atlassian.net/browse/MCR-704) | 1: stopped after its security review failed. Back only if the ledger shows too many prompts left |

The other views of a blocked input box (10) are [MCR-693](https://teob.atlassian.net/browse/MCR-693).

A comparable round under a root passes when:

- no session waits at a trust dialog for a harness-made worktree of a trusted repository;
- no `needs_human` report asks the operator to answer another session's prompt;
- no session whose agent reported an unrestricted mode is without the badge, except a Codex session in the first seconds of the turn after a switch, or, without its own hooks, in its first turn or the first turn after `/new` or `/resume`; and any session with another conversation in its terminal;
- no validator had to be switched to full access to finish;
- no executor is open an hour after its lead read its result, unless the lead named a reason;
- no session has a message waiting behind its input box without the operator having been told;
- every prompt left is in the list under [What still asks](#what-still-asks).

## Not verified

- That a root's cache profile clears the sbt lock on the machine measured. It is the documented purpose (MCR-205), and the round ran without a root.
- That Codex accepts project trust from the command line. Step D depends on it.
- That a live Codex session trusts a worktree through its main repository.
- The prompt ledger against live agents: its tests use the hooks, titles and screens as the harness reads them.
- `modeNow` against live agents: its tests use hooks and transcript rows as the harness reads them. No row of Codex 0.180 was seen, nor one that allows writes to the whole disk through a `managed` profile: both forms come from its public source (`rust-v0.180.0`).
- The groups of section 6 in a running app, with a screen reader: tests cover the headings and the lists' names.
- Whether each agent can report a missing MCP sign-in without starting a turn. `willAsk` therefore has no code for it.
- `willAsk` and the start menu's lines against live agents: tests cover them with stand-ins for Claude Code and Codex.
- The native picker and question of Settings → Auto mode in the running app. What the keys press was measured on an alert built the same way, with key events and without showing it.
- That the open `needs_human` report is what kept the two leads silent that day. Tests in #209 cover the case in the code; it was not tried in a running app.
- Who switched the 18 sessions. Transcripts show the change of mode, not the hand; the operator at the terminal is assumed.

## Codex network access

This applies to the [Codex socket profile on macOS](architecture/auto-mode.md).

Only the operator edits `auto-mode.json`. To allow the GitHub API and Git over HTTPS, add `codexAllowedDomains` and keep the existing roots and other settings. For example, a file with one root could read

```json
{
  "roots": ["~/work"],
  "codexAllowedDomains": ["api.github.com", "github.com"]
}
```

Settings → Auto mode shows the list. It applies across **every** root to eligible new and restarted sessions, including executors. Unit approvals do not grant domains. The launched session's `effectiveMode` lists the hosts only when the socket check passes. To revoke access, remove names and restart the affected sessions. Older versions reject the unknown field, so remove it before downgrading.

Use at most 32 exact ASCII DNS names. Case and duplicates are ignored. Wildcards, URLs, ports, IP literals, single labels and the suffixes `.local`, `.localhost` and `.invalid` are refused. One invalid entry rejects the whole settings file under the existing root error rules. An empty list or missing key grants nothing.

Any sandboxed command can send data to a listed host. A domain grant covers all repositories and paths on that host and can allow writes with available credentials. It supplies no credentials and leaves SSH restrictions in place: for an SSH remote, `git -c url."https://github.com/".insteadOf=git@github.com: push` uses HTTPS for that command. Tried with `codex sandbox` and Codex 0.180.0 on 29 Dec 2026: with the two hosts above, `gh`, `git ls-remote` and `git push --dry-run` work with the Keychain's credentials, while other GitHub subdomains (`uploads.`, `codeload.`, `gist.`) and `example.com` stay refused. The check tests denial for an unrelated host and for `github.com` (a random subdomain when the apex is allowed). It never needs a successful external request and cannot establish reachability of allowed hosts.
