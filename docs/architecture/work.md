# Work

## What it does

- The Work pane in Live shows one work-graph project of teob memory, read only (MCR-426; owner, 10 Dec 2026: "Work pane in Live").
- A session's row and the pane's rows say which work items a hosted session was given or linked itself (refs) and which work calls it made (MCR-427).
- `work.rs` reads memory for the pane, `refs.rs` holds the grammar of a ref, `observed.rs` keeps the calls, `WorkPane.tsx` and `utils/work.ts` show them.

Related: [memory.md](memory.md) (the Memory server: sign-ins, deadlines, locks), [tools.md](tools.md) (who may assign work).

## The Work pane (`work.rs`, MCR-426)

**What it may do**
- It never writes to memory: no work tool that writes is called from here.
- The service asks with its own sign-in, never through an agent's bridge. The memory is the service's choice, `DEFAULT_MEMORY`: the page names only a project, so it can't point the service's grant at another memory.
- What memory returns is data: plain text, never a command or a click. Bodies and close reasons never reach the app with the list, only the fields of `ROW`.
- The one link is a row's Jira issue (owner, 10 Dec 2026: "keep both"). `jiraUrl` takes only a key that matches `JIRA_KEY` from a label, and the site from Settings → Links ([reference-links.md](reference-links.md)). Without a site for its project the key is text: the app knows no site of its own (MCR-25). A click follows the Board's rule.

**An answer is whole or refused**
- An answer without the work graph's shape is refused, never shown in part. That includes a gate of an unknown kind, which is never relabelled, and a list that is `null`.
- `work_blocked` is never cut. Every open item it doesn't name counts as ready, so a reason left out would show its row as ready. An entry for an item that isn't open is refused too: it could lend its claim to an open row.
- Rows may be cut, and the pane then says how many are missing (`omitted`, `closedEarlier`, `commentsEarlier`).

**Time**
- The whole read fits in the control client's 10 s: no request starts after `WAIT` (5 s), and one that started outlasts it by a connection's time (4 s) at most.
- The app's reads ask memory one at a time (`Cache::one_read`). Answers are kept 30 s and failures 10 s, so a polling pane doesn't ask a slow service again at once.
- Memory is never asked while it is off or not connected, nor while macOS asks for the Keychain. A kept answer isn't given either while it is off or not connected.
- Known limit: the 10 s hold only while the name lookup, the TLS handshake and this read's own write of memory's state file don't stall ([MCR-434](https://teob.atlassian.net/browse/MCR-434)).

**One sign-in for the whole pane**
- A project is chosen under one sign-in, `identity`: this run of the service and memory's sign-in number. The number alone starts again with the service, so two accounts on two runs could match.
- Every read names that sign-in. Under another one, or none, the answer is `changed` and memory is asked nothing. A read that names none is never taken as a fresh choice.
- A read during which the sign-in changed is `changed` too, whatever memory answered: not shown, not kept.
- A typed name is bound to the sign-in the pane held at the submit, never to one looked up after it. Show is off until the pane holds one.
- On `changed` the pane drops the project, its rows and the opened row, and reads nothing until the person chooses again. It also drops its rows when a read fails.
- Accepted: after any reconnect, even of the same account, and after a restart of the service the project must be chosen again. The pane can't tell one account from another across those, so it fails closed.

**Not built:** a list of projects to choose from. Memory has none (MEM-756), so the person types the name. Memory's list answers carry every item's body (MEM-753); we drop them after the fact.

## Assigned and self-linked work (MCR-427, MCR-444)

- `executor_create`, `task_assign` and the operator's `create` supply assignment refs. A nonempty assignment replaces only these refs, in the same store update that checks authority and queues the task. An omitted or empty list keeps them.
- The hosted agent's `link_work` and `unlink_work` take a nonempty `refs` list. Only the authenticated session can edit its self-links. `list_work` and both edits return `assigned` and `linked` separately. The same key can belong to both. Neither party's edit changes the other's links. Reports, waits, cockpit text, transcripts and memory calls never declare work.
- Both sources use `refs.rs`. Each holds up to eight distinct keys. Each request accepts at most eight entries before deduplication. A bad entry, a credential shape or overflow refuses the whole edit without echoing input. Untrusted stored refs are checked on load too.
- Keys are `<project>/w-N` in `mcr-agents`, `jira:MCR-609`, `github:lambda-house/agent-mcr#169` or `gitlab:group/project!42`. Qualified changes use the terminal's project and number rules and at most 256 bytes. Browser targets require matching Settings → Links rules for the session folder.
- An unregistered, ended or restarting session cannot edit links. Registration copies self-links before the replacement can edit them. Handover never replays them. A resume from Past takes the latest ended launch of that agent and conversation, including an empty set after unlinking. Forgotten rows have the same limits as former ids (500 records, 30 days). A fork starts independently.
- `Harness::enter` stamps each request before lookup or spawn. Each self-link keeps its own sign-in. Relinking explicitly refreshes that key alone. A restart of the service leaves old keys as text for memory purposes.
- Resolution uses only the chosen project's existing Work response, under the same sign-in. An exact item id, external `source` or `jira:KEY` label matches. A session appears once per matching row with assignment taking precedence. Rows outside the returned list cannot match. This adds no memory calls, imports or claims. Only memory says who holds an item.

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
- Recording never changes, delays or fails the agent's call. It runs after the reply was written to the agent, and a record that can't be made is dropped and counted, never waited for.
- Kept: session, item, verb, time and order, never arguments or text. In memory only, for at most `MAX_ITEMS` items.
- The latest call is the one sent last by the service's own counter (`next_seq`), never by the clock or by the order of the replies.
- The sign-in number is read under the store's lock, both to record and to read. A number read before the lock could clear another sign-in's records.
- Records leave the service only with the Work read (`Harness::bound`), never with the session list, which the CLI, Slack and many views read. If the answer's sign-in isn't the one the records are of, or is no longer the current one, the answer is `changed` without any row.
- They are shown as text only: a row is a button and holds no other link.

**Known limits:** the session's row shows no last call. A call that a later one on the same item replaced, or one on a project not open in the pane, is shown nowhere.

## The agents' guide

`PEER_GUIDE` (`harness.rs`, "Work items in memory") tells agents how to claim, comment and close, and `ROLE_COMMON` (`profiles.rs`) points to it. `PEER_GUIDE` says to leave out `command_id` and `corrects` unless the item is controller-managed: memory sends a comment with either down a path that needs a principal Agent MCR's grant doesn't have, and refuses it (MCR-211). The fix is memory's (MEM-777); the sentence goes when that is done.
