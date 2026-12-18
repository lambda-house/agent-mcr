# Agent adapters

## What it does

Every agent program the harness hosts is one adapter (`agents.rs`, `agents/plugins/`) that declares its contract as data, one static `Envelope` (`agents/envelope.rs`). Shared code asks the envelope and never an agent's name. This file holds what all agents share: the envelope, the permission ladder, the launch gate, the install check and the Supervisor's seat.

Related: [qwen.md](qwen.md), [antigravity.md](antigravity.md) and [opencode.md](opencode.md) (one agent each), [inference.md](inference.md) (endpoints), [supervisors.md](supervisors.md) (who works for whom), and "D7: the permission ladder" in [AGENT_HARNESS_DESIGN.md](../AGENT_HARNESS_DESIGN.md) (each agent's modes, as a table).

## The envelope (MCR-404, MCR-405)

**Rules**
- A fact the harness decides by goes into the envelope and is answered by `Facts`, a blanket impl, so no adapter can answer other than it declares. Never an override, never a name compare. `Adapter` keeps only what needs code: lines, files, screen readers, lookups.
- A new agent kind comes in only through its envelope and the `conform` test, which holds each agent's list of gaps exactly (`KNOWN`). A change that closes or opens a gap changes that list in the same PR.
- `adapter` falls back to the shell for an id it doesn't know. Where an unknown id must not pass as the shell, ask `known_adapter` or `plain_terminal`.
- No task goes to a session whose agent gives no turn-end signal (`is_agent` is false: shell, Pi, OpenCode, Antigravity), on any launch path. `launch_as` refuses it before it asks the runner.

**Known gaps and leftovers**
- Without a prompt signal (OpenCode) D6 rests on the operator's eyes. OpenCode's resume waits for MCR-410: its ids are `ses_…`, and the line builders and the lookup take only UUIDs.
- The hook event names of Codex, OpenCode and Antigravity are still compared by id in `harness.rs`.
- `profiles_list` still sends `adapters[].enabled`, always true, kept for one release after MCR-406.

## The permission ladder (MCR-407, D7)

**Rules**
- Shared code compares rungs (ReadOnly < Ask < Edit < Auto), never an agent's words. A word of `envelope::NEVER`, which skips the operator's prompts, is never a rung, and `profiles::check` refuses it by name.
- Auto is refused for every role until D18a. Only an auto-mode root promotes a session to it (`promotes_under_root`). Settings → Roles never offers it.
- Every launch is rendered from a profile, a bare one from its adapter's bare profile (`Launch::line_profile`), so no line goes out without the guard its agent can take. It's still recorded and shown as bare. The mode on a line is the adapter's own static word (`rung_word`), never the profile's text.
- When a role moves to another agent, the form keeps its step or shows the old word as refused until the operator chooses (`onAgent`). Never a wider default.
- An agent whose root only widens its sandbox (`UnderRoot::Sockets`, Codex) keeps its plain line when `auto-mode.json` can't be read. For every other agent that refuses the start.

**Decisions**
- A profile must name its mode, except on OpenCode and Antigravity (`mode_optional`): their profiles couldn't set one before, and a `roles.yaml` from then must still load.
- A Qwen lead that delivers still asks before a push or a merge: `delivers_unasked` is Claude Code's alone.

## The config folder's guard

**Rules**
- A guard that can't be written refuses the launch; it's never left out in silence (`guarded_dir`, `launch_path`). Each agent has its own set of characters that its syntax would read as more than a path.
- OpenCode never allows edits without the deny: where none can be written (Windows), its `edit` rung asks.
- Nothing the app shows may say that OpenCode protects the config folder or keeps to read-only (`BEST_EFFORT_GUARD`).

**Known limits**
- OpenCode's block is best-effort (owner, 11 Dec 2026; MCR-442). It appends a project's own agent rules after the block and takes the last match, so a project can widen any rung, read-only included. It also checks a write inside the session's folder by its relative path, which the absolute deny misses.
- Antigravity's guard is a deny rule in its documented form, not yet seen to hold in a live run, and it has none on Windows ([antigravity.md](antigravity.md), "Deny rules").
- `config_guard` is Unix only. It doesn't catch a shell command that writes to the folder; the command asks.

**Facts (OpenCode 2.4.5, Qwen Code 0.29.4, probed)**
- Without `external_directory` OpenCode wrote outside the folder unasked. The inline config wins over a project's `opencode.json`. Code Mode's `fetch` obeys `webfetch`; we set nothing for its `automation`, `browser` and `generate_*` namespaces.
- Qwen Code adds `--exclude-tools` to its denies and reads them in Claude Code's syntax. An `Edit` rule with a path covers its `write_file` and `notebook_edit` too (MCR-494). It splits the flag at commas, so a rule with a comma is refused (`qwen_rule_fault`).

## Delivery denies below a lead (MCR-136)

**Rules**
- A session below a lead that delivers gets the push and merge denies on every path that starts it, if its agent can take them (`takes_delivery_denies`). The whole chain up to the root counts, so a worker's executors get them too, and a pin that can't be read counts as delivering (`below_delivering_lead`).
- `executor_create` asks the chain once, and that answer serves the ceiling, its mark and the launch. It asks and launches under `worktree_lifecycle`, which `bind` takes too, so no bind comes between the answer and the launch.
- `bind` does what can be slow before it takes that lock: the sessions with their folders, the pinned profile, and the connect to the runner. Under the lock it makes one exchange with the runner, which ends by `BIND_LIST_WAIT` or refuses the bind. Otherwise a share that went away, or a stuck runner, would hold every launch.
- `bind` writes only if the child's record and pin are still the ones it decided on, as the runner lists a session before its record is written. It decides again at most `BIND_TRIES` times, then refuses (MCR-446).
- The executor's record marks its ceiling (`ProfileRef::below_delivering_lead`), and `refreshed` adds the denies whenever the mark is set. It refuses a refresh that would lose them.

**Accepted limits**
- A bind waits for a launch under way: at most Git's worktree budget and the runner's spawn.
- The mark is an optional field and `STORE_SCHEMA` wasn't raised for it, so a downgraded build can drop it. A downgrade is the operator's own step.

## The launch gate (`launch_gate.rs`)

An older harness service can outlive an update of the app. It would start sessions without the ladder's rules, so every updated client asks first.

**Rules**
- A service whose `hello` doesn't name `ladder` gets no request that starts or restarts a session, whatever the agent, Pi and a shell included: "Restart the harness service" (owner, MCR-407). The client works out no role or adapter for it. A new request that can start a session goes into `launch_of`.
- The `hello` is asked on the connection the launch is written to, and again on each reconnect: the service can be replaced between two connections.
- `runner_restart` isn't gated: that would take away the way out of a stuck runner. The sessions it resumes follow that service's own plan.
- On an MCP connection, `negotiate` also sends a `ping` of its own before anything of the agent's. A service that declined the channel stays connected and would read the agent's frames as control requests. For the same reason a bridge sends only frames that `mcp_frame` passes.
- One deadline (`HELLO_WAIT`) covers the connect and every read and write up to the answer. The writes don't block, because a blocking write's time limit starts again whenever the other end takes a few bytes. The connectors start no thread and keep nothing between tries.
- A bridge takes no connection made after its retry's deadline or after the agent's input ended. It asks `closed` again under the lock where it would publish the connection.
- A bridge's replay reads an `initialize` answer of at most `MOST_INITIALIZE`, the longest the memory server may write. Change both sides together; `MOST_ID` limits the client's id for the same reason.

**Accepted limits**
- The gate is best-effort and no wall between same-user programs (owner, 11 Dec 2026). A path left from an updated client to an outdated service is a P3.
- On Windows the connect has no deadline (`ipc::connect_by`): an AF_UNIX listener that never accepts can hold a bridge's connect, and with it that bridge's retries.
- `launchctl` has no deadline of its own (`ensure_unit_by`, MCR-448).

**What the page offers under an older service**
- Only the agents that service lists and whose line is this build's, no role, and no new Supervisor (`launch_choices`): it would read a role from its own files and start a Supervisor bare. Each start is checked again when it's sent (`offeredNow`). The gate refuses these launches anyway.
- No button restarts the service alone, and the runner's restart would end sessions, so `LEGACY_SERVICE_HINT` says what to do instead.

## Every agent is on (MCR-406)

**Decision** (owner, 10 Dec 2026): no agent has a switch; an installed one is offered. An old `harness-preferences.json` stays on disk, unread.

**Rules**
- `agents::for_page` is the one list the page reads. Never add a list of agent names to the page. It never waits for a shell: `installed` is null until the check has answered.
- Until then the menus offer the shell and "Looking for agents…". When the check couldn't tell, they offer every agent, and the start's own check decides (`offered`).
- The page's lists are only a first filter. A role's start or retry sends the agent it was checked for, and `launch_as` refuses when the role now names another: `roles.yaml` may have changed since.

## The install check (`agent_check.rs`)

**Rules**
- A miss proves nothing when PATH has an entry read from the working folder (`by_folder`) or is longer than the search reads (`cut`): a project's `node_modules/.bin` is found only in its folder.
- A step that stops a running Supervisor to change its agent needs fresh proof (`found_now`): a check in its folder, whose shell ended by itself and found the agent. Not a kept answer, and not a shell that timed out after printing its PATH.
- Answers are ordered by when they were asked (`ASKED`, `replaces`, `laterAnswer`), never by when they arrive, so a stalled check can't put an older list back.
- A program counts as found only where this account may run it (`executable`), not for any execute bit.

**Known limits: an agent that is missed and left out of the menus**
- A login profile that writes `$PWD/node_modules/.bin` into PATH: the check runs in `/`, so it prints an absolute path.
- On Windows, a program in the launch folder itself, where `cmd.exe` looks too. Taking every Windows answer as bound to a folder would offer every agent there.
- A PATH that a profile sets only inside a terminal (`[[ -t 0 ]]`): the check's login shell has none. Settings → Agents names the file to set it in.

Continue on an Earlier row still starts the first two, through the folder's own check.

## The Supervisor's seat

**Rules**
- The seat is derived (`can_supervise`: turn signals, reports from its start, and `surface.supervision`), never a list. Today only Claude Code has it.
- No Supervisor starts bare. It launches from the supervisor role, or from the built-in one when the file has no usable role. One that an earlier build started bare restarts as the role.
- Only such a bare root starts a new conversation when its agent changes (`keeps_conversation`). For a role moved to another agent the launch refuses the change before the old process stops.
- A save that changes which agent the next Supervisor starts on is confirmed in a native dialog (`seat_change`), not in the page. A repair that leaves it the same asks nothing.
- It never starts with a plan (MCR-318), and plan and auto are refused as its mode (MCR-126). `plan_first` in the file is dropped before the role is checked, so it can't swap in the built-in Supervisor.
- Its pin limits how many executors it starts, not what they are: `executor_create` takes `below` for the root and `lower_of` for everyone else. A lead that the root starts must still deliver (MCR-136).
- A role's executor limit counts however the session was started, and `lower_of` hands it only to an agent that takes tasks.

## Pi and other terminals

- Pi is a terminal (owner, 10 Dec 2026): it asks before nothing, and the harness can't make it. So it has no tasks, roles or seat.
- Its screen is its own (`Screen::Own`), so it isn't a plain terminal: a program-status answer typed there would land in its input box (MCR-85).

## The golden record (`agents/golden.rs`)

- `golden.txt` holds every adapter's facts, lines, environment and files for each kind of launch. Regenerate it (`AGENT_GOLDEN=update cargo test golden`) only for a change that means to change a launch, and read its diff.
- It must come out the same on every system (MCR-418): where a launch differs by system, rendering code asks `agents::host_os()`, never `cfg!`.
- `src/utils/agents.fixture.json`, which the page's tests use, is held equal to `for_page`.
