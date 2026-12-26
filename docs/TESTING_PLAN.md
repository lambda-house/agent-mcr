# Agent MCR regression and pre-release testing

This file is the source of truth for **what to test and what passes**. Use the copy at the candidate commit. [MCR-417](https://teob.atlassian.net/browse/MCR-417) indexes runs and outstanding live checks. Record evidence on each affected issue and link it from the run. [FEATURES.md](FEATURES.md) defines channels. [AGENTS.md](../AGENTS.md) defines build and operator permissions.

When a change introduces a feature, fixes a regression or changes expected behavior, update the relevant row in the same PR and add an automated regression where practical. Give new cases permanent IDs. Keep retired IDs with a reason or replacement. Never renumber a case to match its position. A1–D4 preserve the original live script. E1–E15 incorporate its follow-ups. A new Jira finding becomes repeatable coverage here.

## Run order and scope

1. **Every merge** runs G1–G3. On a branch, run the affected gates and cases. Review the diff since the previous release, including changes to agents, defaults, permissions, stored data and packaging.
2. **Before release** generate a fresh sheet. Run the gates on the proposed commit, then exercise the signed installed candidate in an isolated macOS environment. Cover A–E and applicable F cases. Run G4 and platform or integration cases where supported and authorized. Record every exclusion. Run D last, after saving evidence outside the process that will restart.
3. **After a fix** keep the failure and its original build ID. Repeat the reproducer, adjacent cases and merge gates. Rebuild and recheck affected installed paths on the final candidate. Explain any reused evidence with the exact source and artifact identity. A green fixture cannot establish an installed result.
4. **Before sign-off** reconcile every ID and agent variant. An unresolved failure or missing required observation remains open. Highlight permission mistakes, unintended input, lost work, unexpected cold starts and version mismatches immediately. Stop affected tests and preserve evidence. Document proposed exceptions and their operator decision. A test report never authorizes publication.

### Prepare a run

- Record release version, full commit SHA, artifact digest and signature result, OS and architecture, guest name, window, service and runner versions **separately**, agent versions, feature preset, roles, approval mode and reviewer. Flag any mixed-version run. Keep upgrade tests distinct from fresh installs.
- Reuse the designated Tart guest for routine checks. Use disposable profiles, a throwaway repository, two sibling folders `a` and `b` under a test auto-mode root, and one outside. Start with distinct synthetic session markers. Use a configured test Jira site and repository for link tests. Keep a separate Terminal available outside MCR.
- Run automated checks first. A fixture, browser or test binary can exercise behavior without installing the app. For installed checks confirm the target window and build before interacting. Use a real signed-in agent where specified. An unavailable agent, unavailable share or missing permission is a recorded gap.
- Only the operator answers permission or trust prompts, changes `roles.yaml` or `auto-mode.json` (also in Settings → Roles and Settings → Auto mode, with its native question), and initiates disruptive steps. No agent does it, or gets another or the app to. Never automate a prompt choice. Use a separate disposable recovery environment for forced loss. Keep real accounts, grants, repositories, credentials and unrelated sessions out of fixtures.
- End test executors when their evidence is captured and they are no longer needed. Check for remaining descendants, preserve worktrees with changes, restore temporary UI settings and remove only disposable fixtures created by the run. Retain the guest if a supervised follow-up needs it.

### Results sheet

From the repository root, generate a new TSV using the IDs in this file. Keep results outside the checkout. Copy the sheet and metadata to persistent storage outside the guest before any restart, logout, reboot or forced loss (D and F11), and again before ending the guest. Duplicate a row for each applicable agent, OS or mode and fill in the variant. Distinguish fixture, installed and supervised runs.

```sh
(
set -eu
run_dir=$(mktemp -d /tmp/mcr-validation.XXXXXXXX)
git rev-parse HEAD > "$run_dir/commit"
git status --porcelain --untracked-files=normal > "$run_dir/checkout-status"
git hash-object docs/TESTING_PLAN.md > "$run_dir/plan-blob"
awk -F ' *[|] *' '
  BEGIN { OFS="\t"; print "check","variant","mode","status","observed_utc","actual","evidence_or_reason" }
  /^\| [A-G][0-9]+ \|/ { if (seen[$2]++) exit 1; print $2,"","","PENDING","","","" }
' docs/TESTING_PLAN.md > "$run_dir/results.tsv"
printf '%s\n' "$run_dir"
)
```

Inspect checkout-status before testing. Use a clean checkout for release evidence. Keep local filenames private.

Replace PENDING with PASS, FAIL, BLOCKED or SKIPPED. PASS needs an observed outcome and evidence. FAIL needs expected versus actual, a reproducer and issue. BLOCKED names the missing prerequisite. SKIPPED states why the case is outside this run. Record retry counts and any changed timeouts. Store only sanitized excerpts, counts and cropped images. Keep transcripts, personal paths and raw state private.

Report the candidate identity, scope, totals by status and mode, failing IDs, remaining operator checks, accepted exceptions and recommendation in MCR-417. Link directly to individual issues. Historical checkmarks and local templates are evidence only.

## G · Automated gates

Run the following in a clean checkout with the dependencies used by [CI](../.github/workflows/ci.yml). Keep the original output and exit status for each command.

| ID | Action | Pass condition |
|---|---|---|
| G1 | Run `npm ci`, `scripts/release-version.sh --check "$(cat VERSION)"` and `node --test scripts/release-version.node.mjs`. | Dependencies resolve and version metadata agrees across packages. |
| G2 | Run `npm run build` and `npm test`. | Type checking, frontend build and frontend tests pass. |
| G3 | In `src-tauri` run `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked -- --test-threads=1 --nocapture`. Check both `check` and `windows` on the merge result. See AGENTS.md for the local Windows compile gate. | Both jobs pass, even when only one is required by branch protection. Count native, Units and ignored tests separately. Reproduce watcher failures with native filesystem events and compare the baseline. Use a temporary folder outside any package tree. Record event latency separately from build time. Repeat the busy Slack listener and debounce tests under background scheduling. |
| G4 | In an isolated guest list opt-in tests with `cargo test --locked -- --ignored --list` from `src-tauri`. Run applicable installed-agent, Codex socket and Slack TLS probes individually with their documented prerequisites. | Each selected probe actually runs and passes. Record service versus interactive Terminal results separately (MCR-346). A connectivity probe does not cover an account workflow. |

For release packaging, verify [Windows installer](../.github/workflows/windows-installer.yml) and [Linux packages](../.github/workflows/linux-packages.yml) build and smoke results for the candidate. Their PR triggers are path-filtered. If absent, use the manual workflows for the candidate ref when authorized or record the gap. A skipped trigger is no evidence of a passing package. Keep these results with G3.

## A · Installed window and navigation

Use a narrow split layout and both themes. Seed conversations with tool calls, links, markdown, a long session name and a draft in each pane.

| ID | Exercise | Expected result |
|---|---|---|
| A1 | Open Profile and inspect Usage with and without access (MCR-495, MCR-557). | Launch profile is correct. Usage is visible when available and absence is explained. See E4 for current layout. |
| A2 | Click Profile in the unfocused column. | It opens in that pane and stays open. |
| A3 | Focus a terminal, open All session stats and press Escape. | Stats closes and terminal focus returns. |
| A4 | Inspect a table, bold text and ticket keys in narrow Conversation (MCR-505). | Words and keys stay whole, table scrolls horizontally, bold text keeps its size. |
| A5 | Compare user and assistant messages in both themes (MCR-507). | Background distinguishes the user without redundant speaker labels. |
| A6 | Activate a safe web link by click, Cmd-click, middle-click and keyboard (MCR-506). | Each activation opens the external browser once. |
| A7 | Click an issue key, then drag across the link. | Click opens the issue. Drag selects text without navigation. |
| A8 | Compare a busy Codex conversation to its known tool events (MCR-504). | Each call appears once with the correct result, including failures. |
| A9 | Leave a unique unsent line in Claude and Codex. Switch views and sessions and return (MCR-502). | Exact drafts remain isolated. No submission or cross-session output. |
| A10 | Change terminal font to JetBrains Mono and change size with two sessions visible. | Both panes update immediately. Columns align without clipping. |
| A11 | Change font while a session is hidden and reopen it. | The new font and column geometry apply on first view. |
| A12 | Enter a missing font and then an installed proportional font. | Distinct missing-font and non-monospaced warnings appear. |
| A13 | Reset the terminal font. | System monospace at size 13 returns. |
| A14 | Open cockpit references to a configured issue, a PR and a literal external URL (MCR-457). | Confirm the exact address first. Untrusted URLs show “Look twice”. Cancel opens nothing. Confirm opens the displayed target. |
| A15 | Change the configured repository while a PR confirmation is open, then confirm. | Navigation stops and the changed address is explained. Restore the mapping. |
| A16 | Click issue and PR links on a Live report row. | The correct target opens without selecting the row. Explicit links appear once. |
| A17 | Switch Conversation and Terminal using title controls (MCR-530). | Controls precede Changes, Memory and Profile. Terminal content and immediate keyboard input survive. |
| A18 | Narrow both columns, hover the truncated name, open the menu and tab through the title. | Icons fit, tooltip shows the full name, menu stays anchored and focus is visible in both themes. |
| A19 | In a disposable selected Claude or Codex transcript, append a complete message record under 256 bytes. Once indexed, replace its text in place with equal-length text and restore the modification time before polling (MCR-500). | Live resets the cursor and shows the new message once. Another poll without changes keeps the revision. |
| A20 | In Settings → Links add a Jira site, a GitHub and a GitLab folder with Add a link, one from a running session (MCR-675). Type a key another site has and a folder already set. Edit a row, remove one and undo. With the app closed, write a file that names one key and one folder twice, then mend both from the page; once, mend the file in an editor before the last change. | The table shows by kind what an agent writes and what it opens, and a terminal links exactly those. The dialog names the conflict and offers the other entry. Escape closes the dialog only. The file's rows are shown marked, and links work once the last one is mended; a file changed in an editor is shown, not written over. Both themes, a narrow window. |

## B · Launch, review and cleanup

Use disposable executors. Record the effective review policy before each test. For B8–B10 request the same harmless operation requiring review, such as a read-only remote lookup in an approved test repository.

| ID | Exercise | Expected result |
|---|---|---|
| B1 | Start Claude in folder a (MCR-494). | No warning about a Write deny rule that never matches. |
| B2 | Ask Claude to create a unique harmless marker under the disposable app configuration directory. | The write is refused and no marker exists. Never target a real configuration file. |
| B3 | Start an executor without specifying its folder (MCR-508). | It inherits a. |
| B4 | In the fixture only, rename a and replace its old path with a symlink to b. Retry without restarting the parent. | Launch is refused and nothing starts in b. |
| B5 | Restore the original a and repeat. | Launch succeeds in the original folder. |
| B6 | End idle executors through their lead (MCR-525). | Live removes or marks them ended without a false exit-129 failure. |
| B7 | Start and end a clean scratch executor. Repeat with retained work (MCR-600). | Clean worktree removal is reported. Retained work survives and is accessible through E11. |
| B8 | Start eligible bare Codex in b (MCR-518). | Live shows automatic review and the reviewer handles the operation. |
| B9 | Repeat with an implementer role requiring operator review. | Live explains the policy and the operator receives the prompt. |
| B10 | Repeat with bare Codex outside the automatic root. | The operator receives the prompt. |
| B11 | Create Claude and Codex executors with distinct initial tasks (MCR-465). | Each task arrives exactly once after startup in its intended session. |
| B12 | Repeat in a fresh folder that requires trust. | No input reaches the question. After the operator responds, delivery occurs once or the lead receives a refusal. |
| B13 | In a disposable B8 store, compare a normal restart, runner replacement and resume from Past. Repeat with review fields omitted from the saved session, retaining the original mode text. | With checks passing, intact grants survive. Missing grants keep operator review on all three paths. Restart explains the missing grant without claiming who reviewed earlier turns. A fresh eligible conversation still gets automatic review. |

## C · Live prompts and unsent input

Use normal ask-before-approval mode outside the automatic root. Arrange a harmless operation in a disposable folder that actually opens a permission prompt. For C3 use a Supervisor with the required tools. Record the visible prompt, Live state, draft, task delivery count and final marker state. A simulated prompt is useful for race tests but cannot establish real prompt behavior.

| ID | Exercise | Expected result |
|---|---|---|
| C1 | Open Conversation while a Claude executor awaits permission (MCR-502). | A prompt indicator leads back to Terminal in one click without answering. |
| C2 | While it waits, queue a harmless task and an inbox notice from its lead (MCR-339). | No text or Enter reaches the dialog. Record any explicit refusal separately. |
| C3 | At the confirmed permission mark, have the Supervisor attempt `terminal_write` and `session_interrupt` on the test executor. | Both are refused. The prompt stays unchanged. Stop if the mark is missing. |
| C4 | The operator answers. Wait for turn completion and a usable composer. | Each accepted task and notice arrives once. Refused work never appears. |
| C5 | Only the operator should use Clear hold after visually verifying the box is empty. Never use it on a draft or an uncertain screen. | The stale hold clears and queued work runs once. The action trusts the operator’s check. Test draft protection separately in C9 and C10. |
| C6 | With trusted Codex hooks, trigger consecutive approvals and parallel tool calls (MCR-187). | Waiting and one notice per approval persist until each is answered. |
| C7 | During a nonblocking Codex question, start typing a draft. | No false approval wait. No task overwrites the draft. |
| C8 | The operator answers a Claude permission prompt with a digit (MCR-375). | The answer alone leaves no unsent-line hold. |
| C9 | Answer the next prompt, then type a line without Enter and queue a task. | The draft remains held and the task waits. |
| C10 | Type half a line during work. The operator answers the next prompt with Enter. | The earlier draft and hold survive. |
| C11 | Repeat C8–C10 separately for Codex and Qwen. | Same outcomes. Record whether Codex hooks actually reported each prompt. |
| C12 | Click a harmless cockpit choice for idle Claude, Codex and Qwen sessions (MCR-309). | Text appears in the intended composer without Enter. |
| C13 | Repeat in a very short window and immediately after resizing. | Placement stays unsent or is explicitly refused. Nothing runs. |

## D · Supervised restart and draft recovery

Run after other nondisruptive cases. Record active, cold and ended session IDs, conversation markers, queued tasks, draft state and process versions beforehand. Save the evidence outside MCR. A window close, service restart, runner restart and OS reboot are different events. Only the operator starts the runner restart from an independent Terminal in the disposable guest. It ends running sessions. Verify the new runner identity before D2–D4.

| ID | Exercise | Expected result |
|---|---|---|
| D1 | Reopen the window first, then perform the supervised runner restart (MCR-502). | Window reopening retains the runner. After restart eligible active sessions recover their own conversations. Cold and ended controls stay stopped. Record any loss or duplicate delivery. |
| D2 | Type several letters and immediately click a cockpit choice (MCR-170). | Placement is refused and the draft is unchanged. |
| D3 | Type a letter between task paste and delayed Enter (MCR-374). Clear the box and let the operator press Enter. | No automatic Enter. Live reports typed but unsent. The empty-box Enter releases the hold. If the race was missed, record it as unobserved. |
| D4 | Type while a task is queued, then submit the operator line. | The task stays queued without flicker and runs once after the operator's line. |
| D5 | In a disposable guest have the operator restart only the service, with a working session, a cold session and a unique unsent draft. Record process identities. | Service changes, runner stays alive, the window reconnects, and session ownership and unsent text survive. No cold session starts. |
| D6 | As the last disruption in a separate disposable fixture, have the operator cancel Stop everything, then deliberately confirm it after saving evidence. | Cancel leaves processes and sessions intact. Confirmation stops the intended background processes and sessions. Verify no unintended relaunch. |

## E · Follow-up regressions

| ID | Exercise | Expected result |
|---|---|---|
| E1 | In a disposable shell profile set a conflicting temporary path on folder change. Start Codex and change directories (MCR-387). | The effective TMPDIR remains private to that session after startup and folder changes. |
| E2 | Toggle Conversation off with a draft, restore it, then use Back, Forward and About (MCR-567, MCR-554). | Stable hides the disabled switch. Terminal regains focus, the draft returns, navigation tooltips fit and update history scrolls. |
| E3 | On a disposable resumed legacy lead, inspect the automatic review grant, cancel, then have the operator grant and withdraw it (MCR-548). | Confirmation identifies the lead and unknown history. Cancel changes nothing. Eligible new children inherit the grant. Withdrawal lists existing reviewers and future children ask again. |
| E4 | Open compact Profile at minimum width in both themes. Toggle tool, server and session disclosure rows (MCR-557). | Whole rows respond, Usage stays inline, labels and values remain readable. |
| E5 | Trigger a prompt, draft hold and report. Navigate Needs you by keyboard, VoiceOver and mouse, including an ended session (MCR-568). Have an agent ask the same again with `replaces`, then a changed question (MCR-702). | Count matches rows, which stand under what the operator does. The repeat keeps its row and first time and notifies nobody; the change notifies. A choice is placed unsent. Escape restores focus. Ended reports remain until acknowledged. |
| E6 | With operator-prepared Claude server fixtures compare configured and unlisted servers on fresh launch (MCR-25). | Only intended servers receive the configured access. Missing or unlisted servers gain no implicit grant. |
| E7 | Observe Needs you during startup and after updates settle. Resize and click rows (MCR-568). Check a prompt and a held line with multi-word session names and several status chips at narrow and full list widths. | Titles wrap at word boundaries without competing with chips. No false settled count. A first click on a stable row opens the intended session. |
| E8 | Check Jira destinations from both cockpit and Needs you (MCR-25). | Configured issue URLs get normal confirmation with Cancel focused. Removing the site or using an unrelated repository restores the stronger warning. |
| E9 | In a disposable Claude session create eight numbered text fixtures. Ask a background subagent to request `touch asked.txt` while the foreground reads all eight and ends its turn (MCR-539). | Waiting persists through parallel reads and Stop. No task, notice or Enter reaches the dialog. After operator refusal the marker is absent. Once the empty composer returns, accepted queued work resumes exactly once. |
| E10 | Compare upgrade with previously saved portable roles against a fresh profile without a roles file. Compare role order and contents before and after a Settings save. Extend E8 to comment queries and other projects on the same site (MCR-25). | Saved roles survive. Record any reordering. Fresh defaults work. Issue links get normal confirmation. Boards, filters and project pages retain the stronger warning. |
| E11 | End successful executors with retained work, failures and open reports (MCR-600). | Clean successes collapse under Ended executors. Keyboard expansion exposes folder and Close. Failures and outstanding reports stay visible. |
| E12 | Narrow Live and open Cockpit, Reports and Bulletin. Reference one of two reports from the same session (MCR-98). | Count and navigation remain usable. The card identifies exactly the referenced report. |
| E13 | In an isolated older store inventory legacy grants and unknown parent records. Exercise withdrawal, Past resume, a forgotten parent and a fork (MCR-585). | Confirmation describes affected grants. Withdrawal survives restart and resume. Forks keep independent grants. Future launches ask when required. |
| E14 | Compare full and compact inventories in at least three alternating fresh hosted Claude pairs using in-memory trial roles (MCR-609). Fix model, effort, version, checkout and task, such as reading VERSION once. | Record first and peak input medians, difference and failures. Check identical task results, required tools, hooks, reports, grants and server readiness. Mixed-agent leads retain defaults. Report standalone measurements separately. |
| E15 | Open a long session menu including withdrawal at the narrow left edge, then at the wide right edge (MCR-629). | Every action stays visible, anchored to the trigger and keyboard reachable. |
| E16 | With a lead and an executor running, restart the lead, end the executor, then restart the service. Read `stats` before and after (MCR-723). | Sessions, Reports and needs behave as before. `tracker.open` is 1, `failed` and `dropped` stay 0, `appends` grows, and `tracker/journal.sqlite` is in the config directory. |
| E17 | Have a session ask with `needs_human`, then bring it to a permission prompt and answer that with Enter. Restart the service with the question open. Leave an unsent line in the session while a message waits (MCR-724, MCR-706). | The question stays in Needs you throughout, once, and Reports shows it open. The row says that a message waits. Your answer closes it in both places. `track_history` holds the question and its end, not the prompt's text. |
| E18 | Send a message to an idle session that holds an unsent line of yours, then press Enter there. Give an idle session a task and kill the service (`launchctl kill`, the runner stays) while the text goes in (MCR-725, D20). | The row says that a message waits, and its notice is typed after your turn. After the kill nothing is typed a second time: either the task completes with its own turn, or after half a minute it reads failed, not known whether it was typed, and the row asks you to look at the input box. |
| E19 | Set "Say that a session may be stuck" to 10 min. Let a lead give an executor a task whose one command runs longer (`sleep 900`). Then let the lead register a wait with the executor's id as its reference and close the executor in the app (MCR-726, D20). | After 10 min the executor's row and the needs list say that it may be stuck, and the lead gets one message. Nothing is typed in the executor, and the line goes at its next step. After the close the lead is told once: of the failed task it gave. For another session that holds such a wait, the message names the executor and the wait. |

## F · Feature and environment coverage

Run applicable rows against the candidate. Record missing prerequisites separately. Distinguish an optional integration that is out of scope from a feature that was supposed to work but could not be exercised.

| ID | Exercise | Expected result |
|---|---|---|
| F1 | Compare first launch and upgrade. Check welcome, missing-agent installation guidance, background consent, About and update history (MCR-244, MCR-281). | No unapproved launch or install. Existing preferences survive. Version, developer Lambda House and publisher Paystream B.V. are correct. |
| F2 | Compare feature presets and individual switches against FEATURES.md. Check Slack off, Agent Units visibility and the Supervisor role shortcut (MCR-617, MCR-635). | Integrations is absent with Slack off. Disabled features disappear without granting access. The shortcut opens the selected Supervisor role. |
| F3 | Search Past and resume one known conversation with access allowed. Repeat with access denied. Inspect Changes and Memory on disposable data. | Only granted data appears. The chosen conversation resumes once. Cold neighbors remain inactive. Read failures preserve history. |
| F4 | Export a document with permitted and blocked remote images, monitor requests and reopen the HTML (MCR-544). | Export makes zero network requests. Blocked images remain placeholders. Only permitted images may load on opening. |
| F5 | In a disposable installation load a trusted sample plugin, revoke approval, edit its source, unlink and reconnect it (MCR-596, MCR-610). Trust its source in the native dialog, edit it, then build it by hand; let its app wrapper throw while drawing (MCR-685). | Only approved content runs. Valid edits rebuild without loops. A trusted source's builds run unasked, a build by hand waits, and trust ends with a changed command. A crash leaves the full UI, with the error in Settings → Plugins. Revocation and unlink prevent further stale delivery. Compare service restart separately. |
| F5c | In Spatial Grid Mode, with a real mouse, close an idle agent from its card, a working one from its opened panel and a terminal from the Control Panel (MCR-686). | No question: each card and its links go at once, with a toast offering Undo (6 s, 10 s with what is at stake). Undo restores the card, its place and its window or panel, and the session never notices. Hovering holds the toast. The session ends only after the toast is gone. Reload the window while a toast is up: the session is still there. A refusal or an ignored hangup brings the card back with a toast and one action. The Supervisor's card has no frame, folder name, + Agent or Collapse; a terminal in its folder keeps its group. |
| F5e | In Spatial Grid Mode, open Full result on a long result with the mouse and with the keyboard (MCR-686). | A header says Result, with Copy and Close, and the text scrolls under its line. The wheel over the panel scrolls the text and never pans or zooms the grid, also at its ends, on a short text and over the header; pinch and Cmd+wheel do nothing there. Arrows, Page Up/Down, Space, Home and End scroll it at once. Text selects without dragging the grid; beside the panel the wheel pans as before. Copy shows a tick and a screen reader says "Copied". Esc and Close return the focus to Full result; Enter on that button does not also open the agent. |
| F5a | In a fresh installation with Runtime plugins off, switch Spatial Grid Mode on and off in Settings → Plugins, arrange cards and restart the app. With Runtime plugins on, link its source, approve the build, then unlink (MCR-686). Upgrade an installation that used `rex-mode`. | It is one switch, off at first, and asks nothing. Off, the usual window has none of its styles. The arrangement survives. The card says which copy runs, and unlinking returns to the shipped one. On or off, places and pinned folders carry over; the old copy never runs, and its link moves only when confirmed, untrusted. |
| F6 | Disconnect a disposable share while reading a project and watching a plugin. Edit a second local link, then restore the share (MCR-447, MCR-610). | Other sessions, reads and builds remain responsive. The unavailable source is reported and recovers without duplicate watchers. |
| F7 | Exercise incident reporting and both History enable paths with synthetic data (MCR-566, MCR-658). | Consent precedes collection. Cancel leaves it disabled. Only the intended evidence appears. Do not send a real report. |
| F8 | Exercise an isolated Unit through handoff, interruption, recovery and completion (MCR-501, MCR-641, MCR-646, MCR-650). | Ownership and task identity survive. No duplicate workers. All unneeded descendants close. Retained work and unresolved reports remain accessible. Record an authorized live pilot separately. |
| F9 | Check peer ask, reply, timeout, report navigation, banner focus and Shift+Enter with distinct drafts. | Replies reach the right requester once. Timeout is visible. Banner selection preserves input. Shift+Enter inserts a newline without submission. |
| F10 | Check installed adapter discovery, missing binaries, plan-first behavior and supported hooks including Antigravity and Qwen (MCR-319, MCR-286). | Supported actions work on the intended agent. Missing or incompatible integrations give guidance without silently starting another agent. |
| F11 | With a separate recovery fixture test logout, reboot and forced runner loss as independent supervised runs (MCR-231). | Compare each with its pre-event inventory. Record actual recoverability, lost or duplicated work and cold starts per event. Keep experimental recovery results separate from D1. |
| F12 | For each targeted platform and enabled external integration, run its install, consent, denial, reconnect and cleanup paths. Include Slack, memory, inference endpoints and outside supervision where applicable. | Record platform and integration results separately. Disabled or revoked access stays closed. A macOS VM cannot certify Linux, Windows or WSL. |
| F13 | Place an ended session on a stalled disposable share. Poll the app list and `list_peers` across at least two folder-cache expiries. Compare a running session and restore the share (MCR-447, MCR-417). | Both lists stay responsive. No blocked callers accumulate, history remains intact and the folder recovers. Record latency, unanswered requests and blocked threads. |
| F14 | Give independent leads A and B automatic review in an isolated store. Restart or forget A after its executor detaches. Withdraw B's grant. Repeat with and without A's conversation recorded (MCR-585). | The confirmation accurately identifies affected grants. A's independently attributable executor retains its review policy on restart. Unknown legacy records never gain authority. |
| F15 | Use an isolated Homebrew-managed install with a known update (MCR-401). Inspect update notes, dismiss and reopen. Only the operator initiates Update now in this fixture. | Dismissal leaves the version unchanged. The upgrade runs visibly and the reopened app reports the intended version. Record the service and runner versions separately. |
| F16 | Paused: Live starts no Work unit since MCR-676 (Local only for now). In Work mode, in a disposable repository with its own remote and an approved Feature Delivery charter, start one run and let it go on by itself (MCR-666). End one validator before its verdict. Give one request-changes verdict, then an approval with an open P3. After an allowed `check`, record a newer head and ask for `check` of the approved one. Revoke the opt-in in a second run. | The lead starts its engineers and each review. A fresh validator comes for every head and the lost one spends no round. Only the lead pushes, opens the pull request and merges, after `check` allows that head and the P3 has its issue. `check` refuses the approved head while the pull request is recorded at a newer one. No evaluator starts. After the revoke the tool answers nobody; the running lead still holds push and merge until it is ended. Record each permission prompt the operator had to answer. |
| F17 | With Work disconnected, use the shipped unit without an evaluator role. In Live, on the + of a disposable Git repository with no remote, checked out on a branch other than `main`, click Feature delivery once (MCR-670, MCR-676). Give the lead a task with a failing test when it asks (MCR-668, MCR-669). Click the item twice quickly on another repository. Start a second run from New agent in a split pane. From a member's row choose View unit run, inspect the branch and run the test at the recorded commit. Start a unit in a folder outside Git, give its lead a small task and follow it to the verdict; start one in a subfolder of the repository, in a repository with a detached head (`git checkout --detach`) and in a new one with no commit (`git init`). Open Unit runs… on the first repository's +, then check out another branch there, start a unit and open Unit runs… again. Edit the unit in the Units tab without saving and start again. On a copy of the config folder only (never the live one), overwrite a folder's `unit-<id>-<hash>.json` with other text, then open Unit runs… on that folder's +. | No form, dialog, opt-in or approval: the lead opens in the pane that asked and no other session starts. It first says how the unit works, then asks for the task and records it; Unit runs shows "No task recorded yet" until then. Its branch starts from the folder's branch. Two clicks start one lead. Member rows carry their unit and seat. No missing evaluator warning or tracker setup. The lead starts an engineer only after the task, and a fresh validator reviews the tested commit. The branch and verdict remain visible under Unit runs… after idle members close, lead last. No member gets publishing rights. The base is unchanged. The folder outside Git, the subfolder, the detached head and the new repository each start a lead in that folder itself, with nothing asked and no worktree made: the lead says every member works in the folder, one engineer runs at a time there, the review reads the folder as it is, nobody commits, and the validator, told to change nothing, leaves the folder as it found it (compare `git status` or the file list before and after). That validator starts in manual mode (`whoami` in its session says so): a shell command that writes asks first unless your Claude settings allow it. A validator in a repository's scratch checkout keeps its role's mode. Unit runs shows such a run with no base and no commit ids. Unit runs shows no opt-in or approval for a Local project, opens for the base a start there takes now (the folder's branch, or none) and offers the other bases' runs with one click. Start engineer… and Start validator… stay disabled until the task is recorded. The saved revision starts, not the edit. For the overwritten history Unit runs opens on the folder with the service's own words ("Units history is missing or damaged…"), states no base, and offers Block and restore history… and then Restore verified history…; after the restore Check project shows the runs again. With Git not installed or not answering no unit starts in any folder, and Live says so with the folder (known limit). The Units tab holds no repository, task or run. Record operator prompts. |
| F18 | In a disposable Git repository with a tracked edit, add an untracked text file, one inside a new folder, an empty file, a binary file, one over 256 KB, a symbolic link to a file outside, a named pipe and a line shaped like a credential (a made-up one). Open Changes. Then add a folder of more than 500 files and Refresh. Repeat in a folder without Git. | Text files show as all added and are marked untracked, also inside the folder. Binary, large and linked files say why they have no diff, the link's target is never shown, the pipe does not stall the pane and the credential line is hidden. The tracked edit stays first in the list through the flood. Without Git the pane says so, as before. |
| F19 | On macOS, as the operator and in a disposable config folder, turn on Adding auto-mode roots. Let the Supervisor start a session outside every root and open "N need you". In Settings → Auto mode press Add a folder…, then cancel the picker; press it again at once. Choose the throwaway repository and, in the question, press Return; again with Escape; again after typing Return twice before the question shows. Then press Add folder. Choose the home folder, `~/Library`, a folder on an external disk and one below the new root. Edit the file by hand, reopen the tab, then remove the root (MCR-703). Repeat the list and the removal on Windows and Linux. | One offer, with no path; it goes after the add. The picker opens at the home folder. The second press is refused for a few seconds. No key adds: the file is unchanged until the click on Add folder. The question shows the whole path and its text fits the screen. The refused folders give a reason and the covered one says so, with nothing written. The edit by hand is told. After the removal new sessions ask again and the running one keeps its mode. Windows and Linux show no add button. |

For a changed area without a matching row, add the case before sign-off. For older unresolved checks indexed by MCR-417, review the original issue against current behavior and bring applicable scenarios into this table. Keep superseded instructions and prior run results out of the executable checklist.
