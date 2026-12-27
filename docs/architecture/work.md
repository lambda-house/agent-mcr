# Work

## What it does

- The Work pane in Live shows a read-only board for one work-graph project and four delivery views across connected memory (MCR-426; owner, 10 Dec 2026: "Work pane in Live").
- A session's row and the pane's rows say which work items a hosted session was given or linked itself (refs) and which work calls it made (MCR-427).
- `work.rs` reads memory for the pane, `refs.rs` holds the grammar of a ref, `observed.rs` keeps the calls, `WorkPane.tsx` and `utils/work.ts` show them.

Related: [memory.md](memory.md) (the Memory server: sign-ins, deadlines, locks), [tools.md](tools.md) (who may assign work).

## The Work pane (`work.rs`, MCR-426)

**What it may do**
- It never writes to memory: no work tool that writes is called from here. An opened item can start a unit ([units.md](units.md)).
- The service asks with its own sign-in, never through an agent's bridge. The memory is the service's choice, `DEFAULT_MEMORY`: the page can select a project and a delivery record within that memory.
- What memory returns is data: plain text, never a command or a click. Bodies and close reasons never reach the app with the list, only the fields of `ROW`.
- The one external link is a row's Jira issue (owner, 10 Dec 2026: "keep both"). `jiraUrl` takes only a key that matches `JIRA_KEY` from a label, and the site from Settings → Links ([reference-links.md](reference-links.md)). Without a site for its project the key is text: the app knows no site of its own (MCR-25). A click follows the Board's rule.

**Five views (MCR-798)**
- Board uses the existing groups as columns. Claims determine In work. The separate Jira label may be stale.
- Changes lists pull requests and commits. Environments, Pipelines and Releases each list one class. Some records have no project tag, so these views explicitly span the connected memory. The page can now name a delivery class or ID as well as a board project. The service fixes the memory and allows only the five delivery classes. A board item can ask for its related records by its exact project and ID.
- On selection, `memory_entities` returns up to 500 IDs. `WorkDelivery.tsx` requests up to eight records per page in sequence through `memory_entity`. The app filters that page locally. Switching away stops further requests. Each request uses the same deadline and sign-in checks as opening an item.
- Only typed attributes supply state. The date shown is the latest returned entry naming the record. A release or pull request can name a run even when there are no pipeline entities. The pane never queries CI or deployment services.
- Internal links follow typed references and records mentioned in the same fact. Board links select the exact item within the chosen project. Evidence, URLs and arbitrary fact text stay in memory.

**An answer is whole or refused**
- An answer without the work graph's shape is refused, never shown in part. That includes a gate of an unknown kind, which is never relabelled, and a list that is `null`.
- `work_blocked` is never cut. Every open item it doesn't name counts as ready, so a reason left out would show its row as ready. An entry for an item that isn't open is refused too: it could lend its claim to an open row.
- Rows may be cut, and the pane then says how many are missing (`omitted`, `closedEarlier`, `commentsEarlier`).

**Time**
- The whole read fits in the control client's 10 s: no request starts after `WAIT` (5 s), and none is waited for after it.
- The app's reads ask memory one at a time (`Cache::one_read`). Board answers are kept 30 s and failures 10 s, so a polling pane doesn't ask a slow service again at once.
- Memory is never asked while it is off or not connected, nor while macOS asks for the Keychain. A kept answer isn't given either while it is off or not connected.
- Known limit: the 10 s hold only while this read's own write of memory's state file doesn't stall ([MCR-434](https://teob.atlassian.net/browse/MCR-434)).

**One sign-in for the whole pane**
- A project is chosen under one sign-in, `identity`: this run of the service and memory's sign-in number. The number alone starts again with the service, so two accounts on two runs could match.
- Every read names that sign-in. Under another one, or none, the answer is `changed` and memory is asked nothing. A read that names none is never taken as a fresh choice.
- A read during which the sign-in changed is `changed` too, whatever memory answered: not shown, not kept.
- A typed name is bound to the sign-in the pane held at the submit, never to one looked up after it. Show is off until the pane holds one.
- On `changed` the pane drops the project, its rows and the opened row, and reads nothing until the person chooses again. It also drops its rows when a read fails.
- Accepted: after any reconnect, even of the same account, and after a restart of the service the project must be chosen again. The pane can't tell one account from another across those, so it fails closed.
- After a restart of the service only, the box offers the dropped project's name (MCR-777). It is text, kept apart from the choice: nothing reads it before Show. After a reconnect on the same run it is forgotten.

**Not built:** a list of projects to choose from. Memory has none (MEM-756), so the person types the name. Memory's list answers carry every item's body (MEM-753); we drop them after the fact.

## Assigned and self-linked work (MCR-427, MCR-444)

- `executor_create`, `task_assign` and operator `create` set assignment refs. Only nonempty refs replace them, atomically with authority checks and queueing.
- `link_work` and `unlink_work` edit only the caller's self-links. Both and `list_work` separate `assigned` and `linked`. Neither source edits the other. Mentions and memory calls declare nothing.
- `refs.rs` accepts `project/w-N` in `mcr-agents`, `jira:MCR-609`, `github:owner/repo#169`, `gitlab:group/project!42`. Changes follow terminal rules within 256 bytes. Eight per source and per request before deduplication. Reject invalid or credential-shaped input atomically without echo. Recheck on load.
- Only registered active sessions can edit. Restart freezes the old session's links and copies them at registration so handover cannot undo edits. Past takes the newest ended launch by agent and conversation, even if empty. Forgotten rows last up to 30 days or 500 records. Forks inherit nothing.
- `Harness::enter` stamps requests before lookup. Relinking refreshes only that key's sign-in. Work joins exact ids, external `source` and Jira labels within returned project rows under that sign-in only. Assignment takes precedence per session and row. No extra reads, imports or claims.

### A task for a session without a record (MCR-465)

The runner hosts some sessions the service never registered, because the spawn's reply was lost. Nothing proves that such a session is ready or which conversation it holds, so typing a task there is a guess.

**Rules**
- `assign` queues only for a registered session (`registered`: its row has a profile), and makes no row for another. Only a launch's registration writes a profile.
- A launch holds `worktree_lifecycle` from before its spawn until its record is written. `recorded` relies on it: a free lock and no record means that none comes.
- Hooks that arrive before the record are kept and applied in their order once it is there, before any task is claimed. A lost start would leave a task queued for ever, and one applied late would clear a newer permission prompt (D6).

**Known limits**
- A task that an earlier build queued on a row without a profile stays queued and is never typed, and nobody is told.
- A session without a record can't be adopted ([MCR-477](https://teob.atlassian.net/browse/MCR-477)).

## Recorded work calls (`observed.rs`, MCR-427)

**Dated events, never state.** Other installs write to memory too, replies come late and the pane's rows are up to 30 s old. So the harness never says who holds an item; memory's own row says that. It keeps what can't go stale: "session X called claim on demo/w-5 at T".

**Rules**
- Recording never changes, delays or fails the agent's call. It runs after the reply went to the agent, and a record that can't be made is dropped and counted, never waited for.
- Kept: session, item, verb, time and order, never arguments or text; at most `MAX_ITEMS` items, in memory only. A write that succeeded on the default memory is also in the session's [track](tracker.md).
- The latest call is the one sent last by the service's own counter (`next_seq`), never by the clock or the order of the replies.
- The sign-in number is read under the store's lock, both to record and to read. One read earlier could clear another sign-in's records.
- Records leave the service with the Work read (`Harness::bound`), a track's events with the Timeline and `track_read`; not with the session list, which the CLI, Slack and many views read. If the answer's sign-in isn't the records' own, or no longer the current one, the answer is `changed` without any row.
- They are shown as text only: a row is a button and holds no other link.

**Known limits:** the session's row shows no last call. The Work pane shows no call that a later one on the same item replaced, and none on a project not open in it.

## The agents' guide

`PEER_GUIDE` (`harness.rs`, "Work items in memory") tells agents how to claim, comment and close, and `ROLE_COMMON` (`profiles.rs`) points to it. `PEER_GUIDE` says to leave out `command_id` and `corrects` unless the item is controller-managed: memory sends a comment with either down a path that needs a principal Agent MCR's grant doesn't have, and refuses it (MCR-211). The fix is memory's (MEM-777); the sentence goes when that is done.
