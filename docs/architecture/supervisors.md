# Supervision

## What it does

- A session can work for another: `Tracked.supervisor` names that supervisor, which gives tasks, waits for results and starts executors.
- An executor, or a session the operator starts, can get its own Git worktree, which the harness makes and removes (`worktrees.rs`).
- The harness and the Changes pane run Git only through `git.rs`.

Related: [tools.md](tools.md) (callers, messages), [profiles.md](profiles.md) (what a role may start), [agent-contract.md](agent-contract.md) (delivery denies, `bind` and the launches' lock), [auto-mode.md](auto-mode.md).

## Supervisors, executors and managed worktrees (D15, MCR-41, MCR-174)

### Who works for whom

**Rules**
- `Store::bind` sets the relation of a session that exists: no self, no circle, at most `MAX_DEPTH` levels and `MAX_EXECUTORS` each. A launch sets it in the new record and repeats the depth and width checks, and a restart carries it to the new id: change the checks in both places.
- Only three can ask for one: the operator (`harness_spawn`, or `harness_bind` after a native dialog, because it gives one session tools over another), the root Supervisor for a session it creates, and a hosted agent for an executor it starts in its own folder or below (`executor_folder`).
- `Store::drop_dangling`, at every update, makes executors independent when their supervisor is gone. Nothing restores a relation by itself.
- The task tools ask `Harness::mine` / `Store::under` first: a session reaches its executors and theirs, nobody else. It has no `terminal_write`; D6 holds.
- `Task.by` comes from the caller's process, never from a tool argument: it decides whose inbox gets the outcome.
- `executor_end` reaches executors and theirs, children first, and tells the direct supervisor, except of a quiet one. A worker whose supervisor has ended is independent: neither it nor one above may review, hand over or end it (`Store::supervises`).
- It takes a `supervision_status` review, at most 5 minutes old, checked again under the writer lock; a changed task, result or wait needs a new one, a draft while it stands. A key in the last 3 s refuses the end, later only a known draft.
- `session_handover` moves unfinished work to the supervisor. An agent's end then keeps the checkout until a later task completes with nothing open; `session_end` and Close session don't.
- A unit lead may ask to end a reviewed engineer; unit cleanup decides. After a charter change the harness saves a member's open work to the new lead's inbox before the hangup; a failed save keeps it running.
- `canBeEnded` is a hint (MCR-702): no need, and it ends nothing.
- A wait past its time goes to the supervisor, or to the root Supervisor, and after as long again to the operator (`escalate_waits`). `wait_resolve` is for a supervisor above the waiting session; the root Supervisor may end any.

**To know**
- An interrupted turn can leave a task open, and `may_end` refuses. A finished turn closes the task; the operator's close in Live fails it.
- An ended executor's `done` report stays, its mark goes.

### Making a worktree

**Rules**
- `worktrees::create` is the one way to make one, for agents and for the operator. A scratch profile takes `{repo, commit}` and starts detached; any other takes `{repo, branch, base}`. An executor's paths stay within its creator's folder.
- Every step that writes a ref or the index runs a Git that can start no other program (`runs_alone`). So the branch comes from `update-ref` and the files from `read-tree` and `checkout-index`: `worktree add` starts child processes.
- A branch name that is a symbolic ref is refused, because the checkout would follow it. A new branch needs Git 2.52: an older one replaces a dangling symbolic ref (`REFUSES_DANGLING`). An unreadable version fails closed. An existing branch works on any version.
- The harness never deletes a branch it made: another checkout can take it at any moment, and Git has no safe conditional delete. So a refused or failed start can leave a branch, and says so (`kept_branch_note`, `Pending::created_branch`).
- A note gives a command only as a template; the branch name and paths stand in its text.
- A note suggests a forced removal only for a verified checkout of the harness with an empty folder and index (`Kept::Empty`). Elsewhere it could delete another checkout or staged work.

### Removing a worktree

**Rules**
- The session's record and Git's own metadata (`OWNER_FILE`) are all that say a checkout is the harness's. Never drop the record of a checkout that wasn't checked.
- Cleanup comes after the runner accepted the hangup and shows the exit. Git removes the checkout, never by force, and only when it is clean, its HEAD is in its base or in the local `refs/remotes/origin/<branch>`, and no running session uses the folder. A scratch checkout must still be detached at its first commit.
- Ignored files often are local configuration. Only `target`, `node_modules`, `dist` and the request's `disposable` paths may go with the checkout.
- `Fault::unread` (unreadable, or out of time) is no finding about the content. A finding lets a close go on; an unread checkout keeps its record, and the refused close can be asked again.
- A missing folder Git still lists may be on an absent volume. `executor_end` and `session_end` then keep the record (`Managed::unregistered`).

### A session on a branch from New agent (MCR-233)

**Rules**
- The page sends only the branch and the base, as text. The repository is the folder `harness_spawn` checked, never a path the page names (`on_branch`, `operator_request`).
- Only Live's Close session sends `close` with the forget. Every other forget (Settings, an exit typed in the terminal) removes nothing, drops no record and answers `checkout`.
- `close_worktree` asks `may_forget` first, so a refused forget checks nothing. It connects to the runner before it takes the launches' lock.
- An ended session that holds a checkout stays in the Live list (`showHostedRow`), its folder too (`folderVisibility`): its Close session is the only way to close it. An agent's executor that ended without a failure or an open report (`endedExecutor`, MCR-600) is under Ended executors instead and keeps no folder listed. Never leave one out of both.
- A hangup that failed is no close: a later exit of that session removes nothing (`closedHere`). Plugins hear `session:closed` only after the forget went through.

**Decisions** (owner, 11 Dec 2026)
- D8 ("a human or supervisor action, never automatic") is read narrowly: the removal follows the person's click on Close session, without a second question. It covers sessions an agent started, because their creator can't end them once they are forgotten.
- After a close that kept a checkout for its content, the record is forgotten.
- A branch that exists is checked out as it is, whatever the base says. Without a base, a new one starts at what the folder has checked out.

### The launches' lock (`worktree_lifecycle`, MCR-447)

It serializes launches, restarts, binds and cleanup, so a checkout stays put.

**Rules**
- Probe folders before locking so a missing share blocks one launch. Under lock, recheck rights from one runner list or refuse if unavailable.
- `folder_of` avoids `sessions`, `session` and `runner_sessions`, which can start a runner during restart.
- `executor_create` passes the original path so `launch_with` can reject a changed destination.
- Without `cwd`, an executor must start in its caller’s recorded folder (`own_folder`, MCR-508).
- If any session due to resume has a missing or redirected folder, the entire runner restart is cancelled before any stop. The same check applies to individual restarts. History requires a canonical transcript path unless a launch record confirms the alias.
- Restart and resume recheck at handoff. A link inserted before the runner enters the folder can still be followed.
- `session_rows(false)` skips probing ended sessions’ folders.

**Accepted limits**
- Rights follow paths. Replacing a directory at the same path passes.
- These still ask the disk under the lock: the second look at the folder, `worktrees::create` (Git gets 8 s in all), every root of `auto-mode.json`, the folder of a resumed or restarted conversation, and a cleanup.
- `finish_worktree` connects to the runner under the lock. One end can take about 12 s: 1 s for the list, 5 s for the exit (`EXIT_WAIT`, MCR-525), 6 s for the cleanup. An app call behind it waits 120 s (`LAUNCH_WAIT`); a later one the service still completes (MCR-191).

### Limits and what is not built

- After a close that kept a checkout, the person removes it with `git worktree remove`. Until then a start on that branch is refused ("Worktree path already exists").
- `wt/<branch>` doesn't name the repository. Two repositories beside each other share one `wt`, so with one branch name in both the second start is refused.
- `keep_listed_of` drops the record of a session the runner no longer lists, and its checkout stays on disk unmanaged. The Supervisor's `session_forget` does the same: it asks the runner directly, without `may_forget` or a worktree check.
- A close refused because the runner doesn't list the session keeps its record only until the next read of that list.
- Not built: a close in Settings → Harnesses ([MCR-484](https://teob.atlassian.net/browse/MCR-484)); a setting for where worktrees go and their names ([MCR-485](https://teob.atlassian.net/browse/MCR-485)).

## The Git runner (`git.rs`, MCR-194, MCR-204, MCR-243)

A repository's configuration can name programs: filters, textconv, hooks, aliases, gpg. A session can write that configuration, so Git must never start such a program as the operator, outside any sandbox.

**Rules**
- On Unix every Git but two starts no other program: `RLIMIT_NPROC` is 0 (`confine`), and credentials the limit doesn't bind are refused (`may_run_alone`). A call that needs a child process fails; find other plumbing. The module docs list the subcommands that are guarded.
- The two are `worktree remove`, which runs `git status` for its own check, and `worktree add` on a Git before 2.44. They have the second guard alone: filters and hooks the configuration names are disabled by name before the call.
- `core.hooksPath` is not enough: Git 2.54 also runs hooks registered in configuration (`hook.<name>.*`), at ref updates and index writes.
- Every Git starts through `capture_git`, which refuses one without `GIT_OPTIONAL_LOCKS=0`. Otherwise the `git status` of a remove writes the index and fires `post-index-change`.
- One deadline per call, taken once and passed on as an instant, never as a duration: a call held up between two steps must not get a second budget.
- Never hold the store's lock across a call.

**Which Git, on macOS**
- The runner starts `usr/bin/git` of the folder `xcode-select -p` prints, after `trusted_git` has found that only root can change it (or an admin, in `/Applications`). Everything else refuses the call, and no other Git is tried: one on PATH is the user's to replace.
- Never `/usr/bin/git` or `xcrun`: both take a per-user cache at face value, which a sandboxed Codex session could write. `xcrun --no-cache` was rejected: 3.5 to 4.9 s a call with Xcode selected.
- The check reads a volume that can stall, so it has a thread of its own, at most 8 at once (`CHECKS`). A stalled one keeps its place; with all taken a call fails.

**Accepted limits**
- A filter or hook configured between the guard's read and Git's own can still run in the two unconfined calls, and in every call on Windows, where nothing is confined (MCR-191).
- The system configuration is read in full, because Git for Windows keeps `core.autocrlf=true` there. Whoever can write it can replace Git itself.
- `trusted_git` says who could change the file when it looked; nothing pins it until exec. Root and an unsandboxed admin are trusted.
- Everything but this runner still trusts xcrun's cache, the operator's Terminal and every session's `git` and `clang` included. How a Codex session is kept from writing it: "A Codex session's own `TMPDIR`" in [auto-mode.md](auto-mode.md).
- A Mac without developer tools has no Git here (`xcode-select --install`), nor has one whose Xcode the user unpacked and owns.
- On Linux with `core.ignorecase=true` and 4,000 index entries or more, a confined `status` fails and the worktree is kept (MCR-191). Whether `checkout-index` fails there too was not measured.
- The deadline bounds the waits, not the start of a process: a slow exec can run past it.
