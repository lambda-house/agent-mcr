# Consent and first start

## What it does

- Asks the person before the runner and the harness service are installed, stops them again, and restarts them after an update of the app (`runner::ensure_unit`, `runner::consent`, `upgrade.rs`).
- Updates the app through Homebrew (`update.rs`, `UpdateBar.tsx`, `UpdateRun.tsx`).
- Takes a new person to a first session (`Welcome.tsx`), finds the installed agents (`agent_check.rs`) and helps to install a missing one (`agent_install.rs`, `AgentInstall.tsx`).

Related: [runner.md](runner.md) (the units, `may_manage`), [harness-service.md](harness-service.md).

## Background consent and upgrades

### Consent

- A unit starts only while `background.state` in the config folder says `allowed` (`runner::consent`). Never start a unit around this gate.
- The state is written only after a native dialog (`harness_background_allow`) or by the person's own stop (`stop_background`, also `--stop-background [--uninstall]`). Never set it from the page or from an agent's request.
- Units installed before the question existed count as allowed, in the app's own folder only.
- A stop records the decision first, so that nothing starts a unit meanwhile. Then it ends the sessions, the service and the runner, in this order: the service would start the runner again.
- `stop_unit` takes a label from launchd only when launchd runs this very process, or nothing, under it: another build shares the labels and may hold its own sessions. It removes a socket file only if that is still the one it saw before the stop (`socket_identity`).

### Starting a unit

- `may_manage`, the consent and the start run on a thread of their own, in this order, one start per socket at a time (`started_by`, MCR-448). A stalled file system then holds no caller past its deadline. A caller whose `hello` used up its deadline starts nothing. `launchctl` itself has no deadline.
- A connect that ran out of time (`Missed::Busy`) starts nothing for the rest of that ensure: a listener holds the path, and each unit started beside it would hang in its own startup probe (MCR-449).

### Upgrades that keep sessions (MCR-251)

- "Another build" is another version or another program file, downgrades included, because two builds of main carry the same version (`upgrade::differs`).
- The app restarts a service of another build by itself, once per app process and before its first call to it (`upgrade::settle`), and only its own: launchd runs it from the LaunchAgent this app would write (`runner::unit_is_ours`).
- Only the person restarts the runner. In the app that is `harness_runner_restart`, whose native dialog says how many sessions continue and how many end.
- The order of a runner restart is fixed (`upgrade::restart_runner`): record what to resume, end the sessions, stop the runner, start it, resume. Idle sessions without pending attention stay stopped when a complete transcript read shows the recorded or assumed cache lifetime has elapsed. Unknown expiry stays eligible for recovery. Manual resume remains available. A changed plan cancels before any stop. Terminals and failed resumes end (`give_up`).
- No other launch starts meanwhile (`not_while_runner_restarts`): it would start in the dying runner, or start a runner in the middle of the stop. Ask it right before the lifecycle lock and again under it.
- While a session is `restarting`, the store keeps its record although no runner lists it (`keep_listed_of`), and its conversation counts as taken (`taken_conversations`). Otherwise Earlier lists it, and the app keeps that answer (MCR-277).
- Panes, focus and history follow the old and new ids (`SESSIONS_MOVED`, `moveSessions`, MCR-271). Known limit: only in the window whose Settings or update bar started the restart.
- A hook waits up to `HOOK_RETRY` for a service that is being restarted, so that no turn end is lost.

### Updating from within the app (MCR-401)

The owner's decisions of 9 Dec 2026: "detect the new version and ask to update, then run everything as needed via brew", and the runner is asked about at the first open after an update.

- Only the app asks, never the service or the runner, and only Homebrew makes the network request. An install that Homebrew didn't make is never offered an update; Windows has none.
- An update is offered only for a version after the running one, never a downgrade or an unreadable version (`update::newer`). It runs only on the person's click.
- The update is a fixed line of `agent_install.rs` in a terminal the runner hosts: `UPDATE`, or `REINSTALL` when Homebrew's record is already the newest because the app was replaced by hand (`brew upgrade` would do nothing then).
- The window stays open, so that Homebrew's questions are answered in that terminal. Rejected: closing it at once, which left nothing to watch.
- The window starts again only when the terminal ended with 0 and the app's program file was replaced (`update::replaced`, `UpdateRun.tsx`). The cask may quit the app itself; then the line's `open` starts it.
- The runner question comes once per app build (`asksRunner`); Later leaves the line with its button in the bar.
- `brew update` fails as a whole when any tap fails, though it updated the others, so the check goes on with what Homebrew has (`updateFailed`).
- The release notes come from the tap's local checkout, as text that another may have written: a regular file of at most `NOTES_MAX`, read without following a link and rendered without HTML (`read_notes`).

## The welcome card

- `Welcome.tsx` takes the place of the background gate in the Live list until a first session ran (`nextWelcome`). An install that answered the background question before this card existed never sees it. There is no Not now.
- macOS is asked for notifications right after an Allow (`harness_notifications_ask`), not at the service's first banner.
- The Sessions grant stays apart from the background consent (MCR-43). Its offer is one quiet row after the first session (`EarlierOffer`).
- A failed read of the earlier sessions asks the grant itself (`session_access`), never the refusal's wording. When the grant is off the list is emptied, so a revoke hides the titles at once; otherwise the failure is shown, never swallowed.
- An install's terminal (`meta.install`) doesn't count as the first session.

### The agent check (`agent_check.rs`)

- It runs in the app, never in the service or the runner, because it comes before they may run. The welcome card's check reads no project folder: it runs in `/` and skips relative PATH entries.
- The PATH is the one a session sees: the login shell runs once as a session's line does (`harness::login_argv`), because its startup files are where installers add to PATH. On Windows the lookup is cmd.exe's (PATH and PATHEXT), without a shell.
- Only a version number is kept of what `--version` prints, and a program whose envelope doesn't promise a quick answer is found and never run (`versioned`).
- Seen on 30 Nov 2026 (zsh 5.9, bash 3.2, sh): no shell's `exec` runs an alias and only zsh's runs a function, so a function counts as found only in zsh. Only bash's `exec` expands `~` in PATH.

## A missing agent (MCR-281)

**Before a start**
- A new start or a resume from the app, of a program that the check knows, asks `harness_agent_ready` first, in the folder the session is for: a PATH can depend on it (`node_modules/.bin`, a version manager). New executor and the Journal's continue do so too.
- Only a check that finished and found the program nowhere stops a start. One that timed out or couldn't be asked never does, and the panel offers Start anyway, since a PATH set by an interactive prompt hook is invisible to the check.
- A start may rest on a kept answer (`READY_FOR`). The panel's own question never does (`fresh`, `kept_for`): a program that has gone since would be reported as installed, and its install help hidden.
- A plugin's `startSession` gets an `AgentMissing` error, no panel.

**The panel**
- It covers the focused pane, else the first, for every agent. Where no pane shows (all closed or collapsed) nothing is shown (MCR-344, which needs a design decision).
- Rejected: a pane made for the panel (it changed the saved widths and stayed after a reopen); an overlay over the Live layout (it lay under the dividers or over the menu); a modal dialog (a terminal behind it took keys, it opened over other forms, and it lost the answer when Live was left; kept on the local branch `mcr-320-install-dialog`).
- Each stopped start has its own panel (`panelKey`): the next one's answer may differ. What stops an install is said in the panel too, because it may be all the person looks at.

**After a start**
- The service marks a session of such a program `missingAgent` when it ended by itself with 127 or 9009 within `MISSING_WITHIN_MS` (`agent_check::missing_agent`). Its pane shows the panel, and a supervisor gets `missing_text` as the result of the failed task.
- 127 says only that some command was missing, for example `node` of an npm install. When the check does find the agent, the panel says so.
- A Supervisor that ended so is started again through `openSupervisor`, never as a plain session in its folder. Of two requests at once the second takes the first one's Supervisor (`supervisor_listed`). The look under the lifecycle lock asks the runner alone and no folder: a share that went away would stall every other start behind it.

**Installing (`agent_install.rs`)**
- The commands are one fixed table in Rust, with their sources. Nothing from a page, a profile, a plugin or a message becomes a command: the page and the service name an entry by its id.
- An install starts only from the operator's request in the app, as a new plain terminal with nothing else asked of it (`install_request`), on the click on the line shown. Agents, the Supervisor and restarts are refused.
- It runs in the home folder, never a project's, and what it needs (`brew`, `npm`, `curl`) is looked up on absolute PATH entries only: a project could put its own `curl` first.
- No entry uses sudo, and none that runs edits a shell profile or PATH. An installer that does (the standalone ones of Codex, Qwen Code and Antigravity) is copy-only (`runs: false`). The line that puts an agent's known folder on PATH is shown and copied, never written.

**Known limits on Windows**
- A user PATH changed after the app started reaches neither the app nor the runner it starts: the person stops the background processes, quits and opens the app again (MCR-282).
- No `--version` is read. Antigravity has no entry that runs (MCR-321).
