# Unplanned runner loss · MCR-231

[Scope and operator decisions](https://teob.atlassian.net/browse/MCR-231) · Slice 0, macOS. This is a measurement guide. The recovery card and automatic preservation of interrupted rows are still pending.

## Repeat the isolated measurement

From `src-tauri`, run `cargo test --locked --bin agent-mcr runner_loss_baseline -- --nocapture`. The test uses a disposable state folder and an IPC fixture. It does not launch agents, manage launchd or contact the installed runner.

Six records represent a root, a pinned lead, Claude and Codex executors, a terminal and a deliberately ended session. The fixture writes a queued task, a working task and an open wait. It reopens the store, verifies the pin and tree, then reconciles against the empty list a fresh runner would return. It reads back the persisted result before background timers run. Three orders exercise a missing runner with no exit, the state transition used for a listed exit, and an exit event delivered to the service.

### Observed on 97445172 with this fixture

Each order removed all six tracked rows on the first empty list. All six ended entries kept their folder. The five agent entries kept conversation IDs and work records, but no session retained the lead’s pin or the three parent links. The profile text can still exist in the pin directory. Pin and link counts cover tracked rows only. Ended records have no pin or parent link. They can retain ancestor review keys in `Ended.review_via`, which this fixture leaves unset. Include those keys in the independent review of persisted authority. Extend these counters when recovery storage is added. No spawn or signal occurred. The wait cleared and no inbox message was present immediately after reconciliation.

| Worker exit before reconciliation | Queued | Working | Failed |
| --- | ---: | ---: | ---: |
| No exit | 1 | 1 | 0 |
| Listed exit state | 1 | 1 | 0 |
| Service received the exit event | 1 | 0 | 1 |

A lost runner and an agent exit can leave identical ended records but different task states. The recovery decision needs evidence from before reconciliation. These results do not establish which ordering macOS produces.

## Remaining operator measurements

Use a disposable Mac or test VM with no production sessions or unsaved work. Use an external terminal and a local account with disposable agent configuration. End deliberately and stop the run if the account, process identity or isolation is uncertain. A reboot or logout affects the entire machine. The operator initiates each disruption. Do not restart the runner from a hosted terminal.

1. Record the build and macOS version. Set up a Supervisor, lead, Claude and Codex executors, a terminal, and a sixth session deliberately ended in Live. Use a disposable repository. Record the parent links, modes, pins and conversation aliases before disruption. Place harmless test tasks in queued and working states and create a wait. Use a distinct test alias per session. Keep raw state, transcripts and credentials off Jira.
2. Before each disruption, copy the disposable account’s harness-state.json to a private folder outside the state directory and record its timestamp. Keep that copy local and remove it when finished. The service can overwrite the original within seconds. Repeat the setup separately for logout, reboot and a forced runner exit with the app open. For the last case, verify the exact test runner executable, account and PID first. Force quit only that process. Record whether the service survived and which agent exits it saw before losing the runner. A normal window close and reopen with the runner alive is the control.
3. For logout and reboot, disable reopening windows on login. Immediately after login, before opening MCR, save a second timestamped copy of the test account’s `~/Library/Application Support/agent-mcr/harness-state.json` in the same private folder. Compare both copies locally and remove both after review. Record whether the service already reconciled. A launch at login can erase the pre-reconciliation evidence. With the window open, observe file changes from outside the app before the forced exit. Never replace or edit the state file.
4. After the first Live refresh, compare the same observations for each alias. Record the old and new runner identities, live or ended state, retained conversation, folder, parent and pin, queued and running task outcomes, cleared waits, notices, and any unsolicited agent input. Record unavailable evidence as unknown. Do not infer agent intent from a missing row.
5. On a separate setup use Stop everything. Confirm the background setting remains stopped on reopening and no session starts. Remove disposable data only after reviewing the evidence.

## Constraints for the next slices

Preserve interruption evidence before `keep_listed_of` consumes it. A runner generation should identify an instance independently of a reused PID. A stale list, a malformed reply, a service restart with the same runner, or a deliberate stop must not create recovery offers. Record the root designation at launch from trusted runner metadata. The user-editable role label cannot establish authority.

On opening Live, ask once with Reopen all, Choose and Leave ended. No login launch. Revalidate each original pin, permission ceiling, folder identity and conversation ownership before resuming. Exclude terminals, ended sessions, already-open conversations and Unit members that require the Units path. Explain refusals and preserve Earlier access where permitted. Commit progress per row so another interruption cannot duplicate a launch.

Reopen idle. Fail interrupted tasks exactly once and tell assigners. Suppress typed tasks and inbox nudges until the operator's first input. Restore parent before child where possible and show a missing parent explicitly without widening permissions. Require an independent security review of persisted authority for slice 1 and a separate independent security review of launch for slice 2 before either respective merge. Keep the offer disabled until the no-input guarantee holds.
