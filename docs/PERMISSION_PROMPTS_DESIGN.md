# Fewer permission prompts, same guarantees

**Status:** proposal, 23 Dec 2026. Nothing here is built. Three points need the owner's decision ([Decisions](#decisions-for-the-owner)); two of them amend signed ones.

**In short:** most prompts in a supervised round come from how sessions are launched, not from risky work. People answer them by removing the sandbox, so the prompts end up lowering safety. Launch sessions so that routine work doesn't ask, show the mode a session is really in, and send the operator only what is theirs to decide. The same round also showed executors left open after their work, and leads that were blocked without anyone being told; both are covered here.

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
2. **A Codex executor below a delivering lead never gets automatic review**, even under a root. The reason given is that Codex can't enforce the delivery denies. Validators of a delivering lead are the usual case, so the main user of Codex is excluded. The operator then chose full access, which enforces nothing at all.
3. **The harness shows the launch, not the present.** `effectiveMode` describes the launch. A validator with full access looks sandboxed, to its lead and in the record of its verdict.
4. **Folder trust is asked in the terminal, after the start.** A task can't be delivered meanwhile. After the dialog, the input box can stay held.
5. **Leads hand over paths instead of content.** The approved plan is in Claude's own folder, outside every executor's folder.
6. **A prompt is announced twice.** The harness marks the session as waiting, and the lead also reports it.
7. **Nothing says when to end an executor.** The lead guide has one line, "End idle executors with `executor_end`". It names no moment, the Supervisor guide has no rule, and nothing reminds either of them.
8. **An open question hides a blocked input box.** `raise_own_mark` and `overdue_holds` mark a session only when it has no other mark (`mark_free`). `tell_behind_done` covers a session with an open `done` report, not one with an open `needs_human`. Both blocked leads had one.

## What must hold

- D6 stands: the harness, a Supervisor and a peer answer no prompt.
- No profile gets the Auto rung, `never` or `danger-full-access`. Only a root promotes.
- Only the operator edits `auto-mode.json`.
- Implementers on Codex keep asking the operator.
- No command text, path or plan goes into a store, report or log.

## Design

### 1. Preflight: one question before the round

`session_create`, `executor_create` and the start menu answer with `willAsk`, a list of fixed codes, before anything is typed:

| Code | Meaning |
|---|---|
| `no_root` | The folder is below no auto-mode root |
| `trust` | The agent will ask to trust this folder |
| `operator_reviews` | Codex approvals go to the operator, with the reason |
| `sandbox_plain` | The socket and cache profile was refused, with its fixed message |
| `mcp_auth` | A server in the profile's `mcp` list is not signed in, where the agent can say so |

The first `no_root` launch of a Supervisor raises one attention item: "Sessions in this folder will ask for each command. Add it as a root?" Its button opens the setting. The operator confirms in the app, which writes the file. No agent tool can.

### 2. Show the mode a session is in now

- Add `modeNow` beside `effectiveMode`, from the agent's own report: `permission_mode` in Claude Code's hooks (already read for plan mode) and the approval and sandbox policy in Codex's turn context. Label it as reported by the agent, never as verified.
- A session in a mode of `envelope::NEVER` gets an **Unrestricted** badge. Its lead and the Supervisor see it in `overview`.
- A `done` with a verdict records `modeNow`. A verdict from an unrestricted validator still counts, but says so.

### 3. Let validators below a delivering lead use automatic review

Under a root, a Codex **validator** becomes eligible for `auto_review` below a delivering lead too. Implementers and everything below them stay excluded.

The original objection no longer fully holds. Checked with codex-cli 0.177.4 (`codex execpolicy check`): when one rule file says `forbidden` and another says `allow` for `git push`, the result is `forbidden`. So the harness can give Codex the delivery denies as rules, and they win over an allow the person saved earlier.

- Rules: `git push`, `gh pr merge` and the version tag forms, all `forbidden`.
- They are best-effort, like Claude Code's: `git -C <dir> push` isn't matched (checked). Branch protection stays the boundary.
- If the rules can't be loaded for a session, it isn't eligible and `willAsk` says `operator_reviews`.

Of the 22 requests above, the caches of a root should remove the 11 for sbt. Review would take 10 more. The sign-in stays the operator's.

### 4. Settle folder trust before the start

- **Claude Code:** built. A root writes the trust record.
- **Codex:** under a root, a worktree that the harness made from a repository Codex already trusts starts trusted, by a setting on the command line for that launch only.
- **A repository Codex doesn't trust yet:** the app asks once per repository, before the launch, and names what trust loads (the project's config, hooks and rules). Rejected: writing Codex's config file, which is the person's.

### 5. Give executors what they need inside their folder

- Lead guide: put the plan's relevant part in the task. Never send an executor to a path outside its folder.
- `task_assign` and `executor_create` return a warning when the text names an absolute path outside the target's folder and temporary folders. A warning, not a refusal: the path may be context.
- An executor that works in several worktrees starts in the folder that holds them, or is split.

### 6. One need, one item

- Guides for leads and the Supervisor: never report another session's permission prompt. The harness already shows it.
- `report` with `needs_human` takes `replaces: <report id>`. The item keeps its place and first time, and counts its repeats. A second open need with the same refs and no `replaces` is accepted with a hint.
- Attention groups items by what the operator does: **answer a prompt**, **decide**, **get someone's approval**.

### 7. A prompt ledger

Record each prompt when its mark ends: session, agent, profile, kind (`trust`, `plan`, `tool`, `sandbox`, `held`), tool name without arguments, start, end. No command, path or justification.

Show prompts and minutes waited per session in Profile, and per round in All session stats. Without this, the next review again needs transcripts, and nobody can tell whether a change helped.

### 8. Supervisor guide: before starting a round

1. Read `willAsk` for each profile and folder you plan to use.
2. Put every operator step (root, sign-ins, trust) in **one** need, and wait for it.
3. Start one lead and one validator. Start the rest when both have finished a turn without a prompt.
4. During the round, relay decisions only. Give each with its recommendation and what happens without an answer.
5. After each round, compare open executors with open work, and ask each lead to end the ones it no longer needs.

### 9. End an executor when its result is accepted

**Lead guide**, in place of the one line:

- End an executor as soon as you have accepted its result: a validator after its verdict is recorded, an implementer after its commit is pushed or otherwise kept. A later round gets a fresh executor.
- Before that, read its last report and check that no work exists only in its folder: no uncommitted change, and each local commit on a named branch.
- Keep one open only for a round that starts now.
- Before your own `done`, end all of them, or name each one you keep and why.

**Harness:**

- An executor that is idle, has no open task, and whose last task or `done` report its lead has read for 30 minutes gets the mark **Can be ended** in `overview` and on its card. Its lead gets one inbox notice.
- `report` with `done` from a lead returns its open executors as a hint. It isn't refused.
- Nothing is ended automatically. Rejected: a time limit that ends sessions. An idle executor may hold the only copy of its work, or wait for a build.

### 10. A blocked input box is always told

- When a message or task waits for a session whose input box isn't free, tell the operator once, also behind an open `needs_human` report. Extend `tell_behind_done` to every report; the report stays the mark.
- Show it on the card and in Attention as a second line: "Messages wait: text stands in its input box", with the number and age of the messages.
- Tell the session's supervisor too, and return it from `ask`, `send_message` and `task_assign` as `blocked: input_box`. Today they answer that the peer is told when it is idle.
- Nothing is typed over the text (MCR-85). A suggestion the agent drew itself is already known by its faint drawing and blocks nothing (MCR-539); any other text does, whoever typed it.

## What still asks

Owner words, sign-ins, plan approval, a new repository's trust, anything the reviewer or classifier refuses, and every Codex implementer's escalation.

## Decisions for the owner

| # | Question | Recommendation |
|---|---|---|
| 1 | May a Codex validator below a delivering lead use automatic review? Amends D6's exception (MCR-518) | Yes, with the `forbidden` rules loaded. The alternative in practice was full access |
| 2 | May a launch under a root mark a harness-made worktree as trusted for Codex, if its repository already is? | Yes, for that launch only |
| 3 | May the app write `auto-mode.json` on the operator's click? Today only the operator edits it | Yes, with a native dialog. No agent tool |

## Order and acceptance

| Step | Contents | Needs a decision |
|---|---|---|
| A | Guides (5, 6, 8, 9) and the blocked input box (10) | No |
| B | Prompt ledger, `modeNow` and **Can be ended** (7, 2, 9) | No |
| C | `willAsk` and the root question (1) | 3 |
| D | Codex trust (4) | 2 |
| E | Validator review (3), after a security review | 1 |

A comparable round under a root passes when:

- no session waits at a trust dialog for a harness-made worktree of a trusted repository;
- no `needs_human` report asks the operator to answer another session's prompt;
- no session runs unrestricted without the badge;
- no validator had to be switched to full access to finish;
- no executor is open an hour after its lead read its result, unless the lead named a reason;
- no session has a message waiting behind its input box without the operator having been told;
- every prompt left is in the list under [What still asks](#what-still-asks).

## Not verified

- That a root's cache profile clears the sbt lock on the machine measured. It is the documented purpose (MCR-205), and the round ran without a root.
- How to load `forbidden` rules for one Codex session without touching the person's config folder. Step E depends on it.
- That Codex accepts project trust from the command line, and that its automatic reviewer respects a `forbidden` rule in a live session.
- Whether each agent can report a missing MCP sign-in without starting a turn.
- That the open `needs_human` report is what kept the two leads silent. The code reads that way, and no test reproduces it yet.
- Who switched the 18 sessions. Transcripts show the change of mode, not the hand; the operator at the terminal is assumed.
