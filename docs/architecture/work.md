# Work

## What it does

- The Work pane in Live shows a read-only board of one work-graph project and four delivery views of the connected memory (MCR-426, MCR-798).
- Session rows and the pane's rows say which items a session was given or linked (refs) and which work calls it made (MCR-427).
- `work.rs` reads memory for the pane, `refs.rs` holds the grammar of a ref, `observed.rs` keeps the calls, `WorkPane.tsx` and `utils/work.ts` show them.

Related: [memory.md](memory.md) (the Memory server: sign-ins, deadlines, locks), [tools.md](tools.md) (who may assign work).

## The Work pane (`work.rs`, MCR-426)

**What it may do**
- It never writes to memory. An item or Jira key can start a unit ([units.md](units.md)).
- The service asks with its own sign-in, never through an agent's bridge. The memory is the service's choice, `DEFAULT_MEMORY`.
- What memory returns is data: plain text, never a command or a click. Bodies and close reasons never reach the app with the list, only the fields of `ROW`.
- The one external link is a row's Jira issue (owner, 10 Dec 2026: "keep both"). `jiraUrl` takes only a key that matches `JIRA_KEY` from a label, and the site from Settings → Links ([reference-links.md](reference-links.md)). Without a site the key is text (MCR-25).

**Five views (MCR-798)**
- Board's columns are the existing groups. Claims alone decide In work; the Jira label may be stale.
- The other four span the connected memory (some records name no project). The service refuses any name but a delivery class, a record of one, or a board item of the project.
- `memory_entities` gives up to 500 IDs, once per view and on Refresh. `WorkDelivery.tsx` then reads eight records a page in turn, and stops when the person leaves.
- Only typed attributes give a state, never text or a run ID. CI and deployments are never asked.
- Memory keeps an attribute after its entry ended, and doesn't say which entry states it. So the end is shown beside the state, never instead of it, and as "one entry ended" when another may still hold.
- Evidence, URLs, entry text and other classes stay in memory. Links are typed references and records named in the same entry; a cut list says so (`more`).
- Only memory's exact "no entity" answer for that ID means that nothing is recorded (`no_entity`); any other refusal is an error. One failed record leaves the others.

**An answer is whole or refused**
- An answer without the work graph's shape is refused, never shown in part. So is a gate of an unknown kind or a list that is `null`.
- `work_blocked` is never cut. An open item it doesn't name counts as ready. An entry for an item that isn't open is refused: its claim could reach an open row.
- Rows may be cut, and the pane then says how many are missing (`omitted`, `closedEarlier`, `commentsEarlier`).

**Time**
- A read fits in the control client's 10 s: no request starts, or is waited for, after `WAIT` (5 s).
- The app's reads ask memory one at a time (`Cache::one_read`). Board answers are kept 30 s and failures 10 s, to spare a slow service.
- Memory isn't asked while macOS asks for the Keychain, nor while it is off or not connected; then no kept answer is given either.
- Known limit: the 10 s hold only while this read's own write of memory's state file doesn't stall ([MCR-434](https://teob.atlassian.net/browse/MCR-434)).

**One sign-in for the whole pane**
- A project is chosen under one sign-in, `identity`: this run of the service and memory's sign-in number. The number alone starts again with the service.
- Every read, a view's too, names that sign-in. Under another or none the answer is `changed` and memory isn't asked. So is a read during which the sign-in changed, whatever memory answered.
- A typed name is bound to the sign-in the pane held at the submit, never to one looked up after it. Show is off until the pane holds one.
- On `changed` the pane drops the project, its rows and the opened row, and reads nothing until the person chooses again. A failed board read drops the rows too.
- Accepted: after any reconnect or restart of the service the project must be chosen again, as the account may be another.
- After a restart of the service only, the box offers the dropped project's name (MCR-777). Nothing reads it before Show. A reconnect on the same run forgets it.

**Not built:** a list of projects to choose from. Memory has none (MEM-756).

## Assigned and self-linked work (MCR-427, MCR-444)

- `executor_create`, `task_assign` and operator `create` set assignment refs. Only nonempty refs replace them, atomically with authority checks and queueing.
- `link_work` and `unlink_work` edit only the caller's self-links. Both and `list_work` separate `assigned` and `linked`. Neither source edits the other. Mentions and memory calls declare nothing.
- `refs.rs` accepts `project/w-N` in `mcr-agents`, `jira:MCR-609`, `github:owner/repo#169`, `gitlab:group/project!42`. Changes follow terminal rules within 256 bytes. Eight per source and per request before deduplication. Invalid or credential-shaped input is refused whole, without echo, also on load.
- Only registered active sessions can edit. Restart freezes the old session's links and copies them at registration so handover cannot undo edits. Past takes the newest ended launch by agent and conversation, even if empty. Forgotten rows last up to 30 days or 500 records. Forks inherit nothing.
- `Harness::enter` stamps requests before lookup. Relinking refreshes only that key's sign-in. Work joins exact ids, external `source` and Jira labels within returned project rows under that sign-in only. Assignment takes precedence per session and row. No extra reads, imports or claims.

### A task for a session without a record (MCR-465)

The runner hosts some sessions the service never registered, as the spawn's reply was lost. None is known to be ready.

**Rules**
- `assign` queues only for a registered session (`registered`: its row has a profile), and makes no row for another. Only a launch's registration writes a profile.
- A launch holds `worktree_lifecycle` from before its spawn until its record is written. `recorded` relies on it: a free lock and no record means that none comes.
- Hooks that arrive before the record are kept and applied in order once it is there, before any task is claimed: a lost start would leave a task queued for ever, a late one would clear a newer permission prompt (D6).

**Known limits**
- A task an earlier build queued on a row without a profile is never typed, and nobody is told.
- A session without a record can't be adopted ([MCR-477](https://teob.atlassian.net/browse/MCR-477)).

## Recorded work calls (`observed.rs`, MCR-427)

**Dated events, never state.** Other installs write to memory too, replies come late and rows are up to 30 s old. So the harness never says who holds an item (memory's row does), only what can't go stale: "session X called claim on demo/w-5 at T".

**Rules**
- Recording never changes, delays or fails the agent's call. It runs after the reply went to the agent; a record that can't be made is dropped and counted.
- Kept: session, item, verb, time and order, never arguments or text; at most `MAX_ITEMS` items, in memory only. A write that succeeded on the default memory is also in the session's [track](tracker.md).
- The latest call is the one sent last by the service's own counter (`next_seq`), never by the clock or the order of the replies.
- The sign-in number is read under the store's lock, both to record and to read. One read earlier could clear another sign-in's records.
- Records are text and leave with the Work read (`Harness::bound`), a track's events with the Timeline and `track_read`; not with the session list, which the CLI, Slack and many views read. If the answer's sign-in isn't the records' own, or no longer the current one, the answer is `changed` without any row.

**Known limits:** the session's row shows no last call. The Work pane shows no call that a later one on the same item replaced, and none on a project not open in it.

## The agents' guide

`PEER_GUIDE` (`harness.rs`, "Work items in memory") tells agents how to claim, comment and close, and `ROLE_COMMON` (`profiles.rs`) points to it. It says to leave out `command_id` and `corrects` unless the item is controller-managed: memory refuses a comment with either, as Agent MCR's grant lacks the principal (MCR-211). That sentence goes once memory fixes it (MEM-777).
