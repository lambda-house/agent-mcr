# Changelog

## Unreleased

- Agent MCR now tells you when a session looks stuck: it has worked for 30 minutes without a sign, it is idle with a task that is not finished, or a message can't reach it. The session's row says which, it counts in the "N need you" list, and its supervisor or whoever gave the task gets one message. An agent that waits for a session is told when that session ends without having been asked to. Nothing is stopped, restarted, answered or typed in the session itself. The 30 minutes can be changed in Settings (MCR-726).
- Questions and reports no longer get lost behind something else. A question an agent asked you stays in the "N need you" list while its session stands at a permission prompt, and Enter at that prompt no longer closes it. The list now comes from the service in one piece, so a row does not appear twice or vanish for a moment. If you go back to an earlier version, a report that stands behind a prompt at that moment is lost (MCR-724).
- Agent MCR now keeps a journal of each session you start and of the agents below it: starts, ends, states, reports, questions, waits, messages and tasks. It is a new file, `tracker/journal.sqlite`, in the app's config folder, and it stays on your Mac. Nothing shows it yet (MCR-723, MCR-724, MCR-725).
- A message or a task is typed into a session at most once, also when Agent MCR's service stops in the middle. When it cannot be known whether the text was sent, the session's row says so, the task is shown as failed and whoever gave it is told to look; before, the text could be typed a second time or its notice lost. Unread messages are no longer dropped when there are many (MCR-725).
- A report, message, task or status that looks as if it holds a token or key is refused, and the agent is told why (MCR-724, MCR-725).
- Messages and tasks no longer wait behind a prompt that Claude Code only suggests: when you typed something and removed it, and Claude Code then drew its suggestion into the empty input box, Agent MCR sees that no line of yours is there. After a key that changed nothing in the box it still waits, until you press Enter or use Clear hold. A Supervisor or lead that reads a terminal is now told when the words in the input box are the agent's own suggestion and not yours; for Qwen Code this can't be told (MCR-761).
- A session's Git file watchers are now one line, such as "14 file watchers", on its row and on its grid card. A short grid card, and a full one held at its lowest height, have no room for the line and leave it out. Claude Code starts one for each checkout it works in. Before, each had a row that looked like a command left running; twelve of them could hide a command that really ran, kept an idle session from being dimmed, and counted as running commands when you closed a card.
- Agents are now told to end an executor once its result is accepted. A Supervisor is told to ask for the steps it needs from you in one request before a round, and neither it nor a lead is to report a permission prompt that the session's row already shows. An agent whose message or task waits at a blocked input box is told so (MCR-700).
- An executor's row and card now say **Can be ended** when its lead read its last result at least 30 minutes ago and it has been idle since, with nothing open. Its lead finds one notice of it at its next inbox read and is not woken for it. It asks nothing of you, and nothing is ended automatically. A lead that reports a piece of work done is shown which of its executors are still open, and an agent that gives a task naming a path outside the other session's folder gets a warning (MCR-702).
- A session that works without limits now says **Unrestricted** on its row and card: a Codex session without a sandbox, or a Claude Code session that skips its permission prompts. It comes from what the agent itself reports, so Agent MCR shows it even when the mode was switched in the terminal after the launch, but hasn't verified it. If the report may be old, the badge says **Unrestricted when last reported**. If Agent MCR does not know the mode an agent reports, the row and card say **Mode unknown**. A lead or the Supervisor sees the same in `overview`, and is told when a finished piece of work, such as a review's verdict, comes from an unrestricted session or one whose mode is not known. The result still counts, and nothing is refused or ended (MCR-702).
- You can see what permission prompts cost. A session's Profile pane shows how many prompts it waited at and for how long, by kind, and **All session stats** shows the same for all sessions still listed and for each supervisor with the sessions below it. The time is the sum of the sessions' waits. Agent MCR keeps the kind, the tool's name and the times, never what was asked (MCR-702).
- The list behind "N need you" groups its rows by what you do: **Answer a prompt**, **Decide**, **Get someone's approval** or **Do it yourself**. An agent can now ask you the same question again without a second row or a second notification: the row keeps its place and its first time, and says how often it was asked. If the question changed, or you typed in that session since, you are notified. It can't change while an answer you placed from the list still stands unsent (MCR-702).
- The Memory pane beside a session shows each note on one line, with what it is about cut to fit. New and changed notes come first, and the ones you have read are folded by type (MCR-714).
- With many sessions, the list of earlier sessions is read much faster: Agent MCR opens only the newest transcripts, each only as far as needed, and starts no second read beside one that has no answer yet. Before, a busy Mac could show "Earlier sessions could not be read … (os error 35)". Starting a session now waits up to two minutes behind other starts, and an answer that comes too late says so in plain words (MCR-746).
- Before you start an agent, Agent MCR now says what is known to ask you there. The New agent dialog tells you when none of your auto-mode roots covers it, or when Codex may send its approval requests to you. The folder's "+" menu marks such a folder too, and each agent in it says the same when you hold the pointer over it. No line doesn't mean that nothing will ask. An agent that starts sessions gets the same as short codes, and a Supervisor is told to collect the steps it needs from you before it gives out work (MCR-703).
- Agent Units: a hand-in now gives, for each acceptance criterion, where it is met, the test or command that shows it, and the result; a criterion without evidence is listed as not verified. The validator checks that evidence. The engineer also hands in the pull request text, which says what to look at, what was verified and what was not, and the lead uses it for the pull request. In a Local unit only the engineer is told of the evidence, and nobody of a pull request text. These instructions are part of the unit's charter, so install this update while no unit runs: members already running are told to stop and ask you, also after a new approval. In a Work project, choose **Opt in…** and then **Review charter…** before anything starts there: the update restarts the service, which ends the opt-in too. A Local unit needs neither. To go on with a run that was under way, end its lead, then use **Replace ended lead…** in **Unit runs**; its new lead starts a fresh engineer, as the old one can no longer record its work as ready. In a folder with no branch one engineer works at a time, so end the old engineer too. A preset you saved keeps its own text until you choose **Reset to shipped** and **Save preset** (MCR-711, MCR-745).
- Agent Units: the lead can start the next review as soon as the last verdict is recorded. Before, it was refused until the earlier validator's session had ended. A validator without a verdict still holds the next review back, and the unit still ends only after all its members, the lead last (MCR-742).
- Agent Units: the engineer's instructions no longer ask for a push or a pull request, which only the lead may make: the engineer commits, records the commit as ready and tells the lead. It is in the new charter that the MCR-745 entry above already asks a Work project to review, so nobody updating from a release reviews one more. The message for a full Units history now says what was refused, and that a run under way can go on while its own steps are still saved (MCR-753).
- Agent Units: the history of a folder's or project's runs now has room for about 5,000 charters instead of 330 to 410. It keeps the text of the preset, the skills and the roles once, not again with each charter. An older history is taken over as it is, at the first step of a unit after the update, and nothing in it is lost. If you then go back to an older version of Agent MCR, that version says that the Units history is missing or damaged, and starts and changes no unit there. Don't revoke anything there: update again, and the history is back as it was. If you did revoke, choose **Restore verified history…** after the update. It brings back every run, and a Work project then asks for your consent again (MCR-678).
- Agent Units: the shipped preset's engineer no longer asks for the rights to push a branch and to open or update a pull request. It never had them in a run, and only the lead delivers. This too is part of the new charter that the MCR-745 entry above asks a Work project to review, so a project updating from a release still reviews one. A preset you saved keeps its own text. The preview now says that a validator has one session per review, and that the next review waits for its verdict; so does the message when a review is asked for too early (MCR-760).
- Every session with the implementer role, also outside a unit, is now told to hand in one line for each acceptance criterion: where it is met, the test or command that shows it, and the result. A criterion without evidence is listed as not verified (MCR-711).
- A memory call no longer hangs when the memory service's name can't be looked up or its secure connection stalls: it ends in its own time and says that memory could not be reached. The same holds while the sign-in is renewed, but the time macOS asks you about the Keychain does not count for an agent's call. A call that was still waiting for its turn when you signed in again goes out under the new sign-in (MCR-434). If the call had already been sent, the agent is also told that a change it asked for may still have been made. When the authorization server is the one that doesn't answer, the message names it (MCR-759).
- **Settings → Auto mode** lists the folders where agents work without asking (the roots in `auto-mode.json`), also the ones that are missing or not used and why, and removes them. It says what stays after a removal, and tells you when the file was changed outside Agent MCR. On macOS you can also add a folder there: you choose it in the system's own dialog, and a second one names everything it allows before anything is written. Folders that would cover too much, or that others can write to, are refused. When your Supervisor first starts a session in a folder without a root, "N need you" offers this once. Adding is experimental and off by default: turn it on in Settings → Features (MCR-703).
- The **Work** pane in Live has its own switch in Settings → Features, apart from **Memory for agents**, and needs both. It is experimental: if you use memory on the Stable or Beta preset, switch the pane on once, in the pane itself or in Settings → Features. After this update, type the project's name in the pane once more: the service restarts, and the pane reads no project chosen before that (MCR-431).
- Three small faults of the panes beside a session are mended. In the Memory pane a second memory folder has its gap above its name again, the refresh button of Changes no longer lights up under the pointer while it cannot be used, and in Spatial Grid the ticket links of the Profile pane look like links (MCR-728, MCR-719).
- A fault in the older `local-model-server.json` is now named by the field and the place it has in that file (MCR-752).
- A session that starts while the secret store is locked now has its memory tools, if the Agent MCR service had listed them since it started and memory is still connected by the same sign-in. A call is refused until the store can be read, and then works without a reconnect. After a restart of the service, such a session still has to be reconnected (MCR-741).
- The **User memories** list is gone from Settings → Memories, which now holds only the connection to a memory service. To read the memories of a session, open it in **Past** and choose its **Memories** tab: it has those of the session, of its project and the user-wide ones, and asks you the first time (MCR-470).

## Agent MCR 202612.24.1 (2026-12-24)

- A Claude Code session is idle again a few seconds after you press Esc, or after an API error stops its turn; before, it stayed "working" until its next turn ended. An open task of that turn is shown as failed, and the session that gave it is told that no end was reported and to check the work. Some cases still stay "working", such as Esc at a plan or while a background subagent runs, and a turn that was already running when this update was installed (MCR-695, MCR-173).
- When a message or a task can't be typed into a session, its row now says so under an open report too: an unsent line stands in the input box, or Agent MCR can't see an empty input box, or can't tell that the conversation in the terminal is the session's own. You and its supervisor are told once. If you close the report while the session is idle and the work still waits, the row keeps showing it, without a second notification. Before, a session that had asked you something stayed silently blocked (MCR-691).
- **Spatial Grid Mode** now comes with Agent MCR: all your agents as cards on one grid, grouped by project. Open a card to use its terminal, and show Changes, Memory & Documents or Profile & Usage beside it (MCR-683). Switch it on in Settings → Plugins, under Built-in plugins. It is off by default, needs no build and no approval, and is updated with each release. It was the external plugin Simple Mode (`rex-mode`), and the grid takes the place of that plugin's sidebar and tabs. Whether it was on, your card places and your pinned folders carry over. If the grid opens and you do not want it, switch it off in Settings → Plugins. An old `rex-mode` copy no longer runs, and Settings → Plugins says what to do with it and with its linked source. If you build Spatial Grid Mode yourself, your approved copy is used in place of the shipped one while Runtime plugins is on in Settings → Features, and its card says so (MCR-686).
- **Spatial Grid Mode**: a single link leaves and reaches cards at their closest points, and a card's several links leave it as one bundle, from one side where the linked cards allow it. No link runs over a group's name or buttons. Each state has its own badge, as wide as its words and the same on a card and in a window, with **needs you** the strongest; the card itself looks the same in every state. Terminals are on the grid too, told apart by their prompt icon. **Full result** stands under the result's text, a group's **Collapse** button at its top right, and a folded group shows how many of its agents work, have something new or need you. **Close session** is in an opened card, in the Control Panel and on every card (point at a card: its badge gives way to **Minimize/Expand** and **Close session**), and asks no question: the card goes at once and a toast offers **Undo** for 6 seconds, 10 when work is at stake. Nothing is sent to the session until the toast is gone; if it cannot be closed, the card comes back and a toast says why. The Supervisor's card stands alone, without its folder's frame. A finished agent's card says **Done** (it handed in a done report) or **Stopped**, shows what came out in a few lines, and stays marked **New** until you open it; an agent that failed stays on the grid until you close it (MCR-686).
- Linked plugin sources: edits made while the service starts to watch a folder are now built, and Settings → Plugins shows that time. Late macOS events, the app's own files and a build's own output no longer start extra builds. If the source changes during five builds in a row, the next one waits, from ten seconds up to five minutes, and Settings shows when it starts. An edit that macOS never reports is built too, usually within 15 seconds, in a source of up to about 20,000 files. If the source folder goes away during a build and comes back, the edit is built then. A folder that was away for a moment is watched again, without a lasting "Cannot watch source folder". After a build hangs in a working folder that stopped answering, relinking or changing the command starts a new one (MCR-610).
- Agents learn how to change Agent MCR with a UI plugin (guide topic `plugins`, skill `agent-mcr:plugins`), and the `ui_plugins` tool shows each plugin's approval, whether the app window runs it, and its last load or setup error. Only you approve a plugin or trust its source (MCR-597).
- Settings → Plugins shows each of your plugins once, on a card that says in plain words where it stands. Plugins that need you come first, and paths and the build log are under **Details** (MCR-685).
- **Trust this source** on a linked plugin lets its new builds run without asking you each time, also with code an agent wrote. It is off by default and asks you to confirm. It ends when you change the link, unlink it or revoke the approval (MCR-685).
- A plugin that crashes while it draws no longer takes the whole window with it. It is stopped, the usual window comes back, and Settings → Plugins shows the error (MCR-685).
- Agent MCR has a new logo and app icon. Settings → About and the welcome card show the logo too (MCR-701).

## Agent MCR 202612.21.1 (2026-12-21)

- Claude Code sessions again use Claude’s standard built-in tools unless a role specifies a tool list.

## Agent MCR 202612.20.1 (2026-12-20)

- With Experimental Agent Units enabled and Git installed, use **+** in Live to start a Local unit in any session folder. The lead asks for the task. Use **Unit runs** to check the folder or recover damaged history.
- Settings → Links shows references and their destinations together. Choosing a folder without a usable remote clears the previous GitHub or GitLab address.
- Needs You gives each title its own line. Session names appear once in prompts and holds, with status badges below.
- When a Codex restart lacks an automatic review grant, the message suggests starting a new session.
- After a runner restart, idle sessions whose prompt cache has expired stay stopped until you resume them.

- **Changes** shows new text files that Git does not track yet, also inside new folders, with their content as added lines. Binary files, large files and symbolic links are listed without content, and lines shaped like credentials stay hidden.
- External UI plugins are Experimental and off by default. In Settings → Plugins, approve only plugins you trust. They have full access to the app. A changed plugin needs approval again. Simple Mode (`rex-mode`) is now an external plugin (MCR-596).
- Settings → Plugins lets you link a source folder and run its build command on changes. Source watchers start in the background so an unavailable folder no longer delays the service. You can inspect the last build, rebuild or unlink the folder (MCR-610).
- Antigravity keeps its configuration folder guard and refuses to start with role restrictions it cannot enforce reliably (MCR-460).

- Profile shows assigned and self-linked tickets, changes and work items first. Expand Other mentions to see references from the transcript. Agents can use `link_work`, `unlink_work` and `list_work` for their own session. The Work pane matches existing items without changing memory or claims (MCR-444, MCR-61, MCR-427).
- Claude Code sessions now start with a smaller set of built-in tools to reduce startup context. External MCP servers and skills keep their settings. WebSearch, WebFetch, NotebookEdit and Monitor are omitted. For the full set, start with a role. Open Settings → Roles, select a Claude role, check **Use only listed built-in tools** and enter `default`. Explicit lists and permission restrictions still apply. Older versions cannot load roles or pinned profiles using the optional `inventory` field (MCR-609).

- A line you type at a permission prompt, or one half written when a prompt opens, now keeps tasks and notices out of the input box until you send or clear it. Only the first single key at a question counts as its answer. When a task can't be typed because Agent MCR doesn't see the input box, the Supervisor is told too (MCR-375).
- A Codex session that asks for your approval no longer shows as working, with no mark and no notice, when its hook did not report the request or an earlier request or another tool call hid it: Agent MCR now also goes by Codex's terminal title and screen there. With Codex's own keys remapped, an MCP tool's approval or that of a very long command can still be missed (MCR-187).
- In the Conversation view, web and mail links in messages open in the browser or mail app, on a click or with Enter. Hover a link to see its real address. Any other link stays plain text, and so does a bare name such as `README.md` or `example.com/page`. `MCR-417`, `#88`, `!42` and a commit hash open there too, as in a terminal, when Settings → Links names them for the session's folder. A message over 12,000 characters is cut, and there only links written as Markdown links open (MCR-506).
- Settings → Terminal sets the font and size of hosted terminals: any monospaced font installed on the computer, including ones you installed yourself (on macOS, in `~/Library/Fonts`) such as Fira Code or a Nerd Font, or the JetBrains Mono that comes with Agent MCR, at 8 to 32 pixels (13 by default). The list offers every monospaced font Agent MCR finds installed; any other installed font can be typed by name. Open terminals change at once and are fitted to their pane again once the setting stops changing. A preview shows the font, and Settings says when the font named is not installed or is not monospaced. Reset goes back to the default: the system's monospaced font at 13.
- Settings opens larger and remembers its size. Drag the bottom right corner to resize it or double-click to reset it (MCR-563).
- Profile omits Jira keys found only in tool calls and results. Live and search still include them (MCR-622).
- On Stable, a connected Slack account keeps its panes in Live. Choose Show Integrations tab in Settings → Features to see pending approvals in the tab (MCR-617).
- The session toolbar's Usage button is now Profile: its pane shows the profile the session was launched with (name, model and effort), with the session's usage below it, and an open Usage pane comes back as Profile. The app-wide Live list and terminal attach counters moved to a new All session stats button left of Settings in the top bar (MCR-495).
- Releases are now full GitHub releases, marked latest, no longer pre-releases titled "(preview)"; 202612.13.1 was changed to one by hand.
- In the Conversation view, table columns no longer collapse to one letter per line: words stay whole, a ticket key that is a link, short or written in full, stays on one line, cells have less space at their sides, and a table too wide for the pane scrolls sideways. Bold text in a message has the size of the text around it (MCR-505).
- The Conversation view no longer labels messages You and Assistant: your own messages have a clearer background instead. A screen reader still reads who wrote each one (MCR-507).
- The switch between Terminal and Conversation is now two icons in the session's title, left of Changes, Memory and Profile, and no longer takes a line above the terminal. In a narrow pane those three show only their icons, and the folder and then the session's name shorten, so the title's buttons stay within reach in a pane of about 335 px or wider (MCR-530).
- Agent MCR itself no longer adds the `Write(…)` deny rule that Claude Code never matches and warns of at each start (MCR-494).
- A new session or executor in a folder or repository on a network share that no longer answers holds up only itself, not other starts. Not covered: a session resumed from History or restarted in such a folder, a share that goes away while the start is under way, and an auto-mode root on such a share (MCR-447).
- Conversation: a tool call that the transcript records twice no longer shows as both requested and failed (MCR-504).
- A task given to a session that is still starting now waits until Agent MCR has recorded the session, so it is no longer typed too early or into another Codex conversation. A session whose start was never recorded gets no task: the Supervisor is told to end it and start a new one. A task is also refused when the session ends or asks for permission just before it is queued (MCR-465).
- A task, a message notice, text typed by the Supervisor or an interrupt that had to wait its turn is no longer sent into a permission prompt that opened in the meantime: a task or a notice waits and is typed once after you answer, the others are refused. When a prompt opens in the quarter second between a text and its Enter, the Enter is not sent: the task fails with "typed but not sent", and the session is held, and says why, until you have looked at its input box. "Clear hold" in the session's row menu ends a hold on an empty box, also without a Supervisor (MCR-339).
- A cockpit click no longer takes an agent's input box that newer output has pushed off the screen for one that is there: it places nothing and says so. Nor does such a box end the hold for an unsent line (MCR-309).
- An executor that an agent starts without naming a folder no longer starts outside the agent's folder when that folder was replaced by a link: the call is refused (MCR-508).
- Ending an executor now waits up to 5 seconds for its agent to leave, as a restart does. Claude Code often needs about 3 and the wait was 2, so its worktree was left unchecked and its row stayed in Live (MCR-525).
- A session that was closed or ended by its supervisor no longer shows as "Failed · exited with 129" in Live on macOS and Linux: it shows as ended. A crash still shows as failed (MCR-525).
- Close session no longer says that a worktree "is kept" when its folder is not there. If Git still lists that worktree, Live says so: it may be on a disk that is away (MCR-525).
- A task, a notice or a cockpit click is no longer typed over a line you just began, and a task's Enter no longer sends a key you pressed in the same moment: the text already typed then stays in the box, unsent. This needs a restart of the runner, which ends every session; until then only part of it works (MCR-170, MCR-374).
- On macOS, a zsh hook that sets `TMPDIR` when the folder changes (`chpwd`) no longer replaces the private temporary folder of a Codex session on an inference endpoint of your own. Its sandbox could then write the folder the hook named. Agent MCR's check of Codex's sandbox before a start had the same fault, for other Codex sessions too. A session that is already running keeps the folder it has until you restart it (MCR-387).
- The Conversation view is now a Beta feature, with its switch in Settings → Features. On Stable, eligible sessions start in Terminal. The Conversation button opts all sessions into the Beta view. An explicit off hides the switch. Switching the view off brings an open conversation back to its terminal, where nothing is typed, sent or cleared. A draft you wrote in the view is kept while the window is open, and the session's pane says so (MCR-567).
- Back and Forward in the top bar no longer stand in a box with a scrollbar, which could also cut off their tooltips. They had taken over the style of the update history in Settings → About (MCR-554).
- The Profile pane is much shorter: each section shows its main figure beside its heading, small figures stand two to a line, and a row's share is a light fill behind it. The session's usage is always shown and no longer folds. The rows that open, and other plain buttons in the Work pane, Changes, the Cockpit and the Live list, no longer have a box around them (MCR-557).
- What needs you now stands in one list, behind an "N need you" button above the sessions, in place of the bell. It holds prompts, unsent lines, plans, questions with their choices, waits past their time, and the open report of a session that ended. Done reports stand under it, with "Mark all seen". It works without a Supervisor; a need link in a terminal opens it at the question. A choice is still placed unsent, and the session's pane says that Enter sends it. The Supervisor's cockpit shows the tracks only (MCR-568).
- The mark on a session's row in Live that said "Board 3" now says "Cockpit 3", the name of the panel it counts. The guide and tool texts that agents read no longer name a Board view, which is gone: they say Reports (MCR-98).

### MCP servers that a Claude Code session in an auto-mode root may use without asking

- Agent MCR no longer trusts any MCP server by name of its own accord, besides the two it brings itself. Until now a Claude Code session under a root in `auto-mode.json` could use every tool of a server named `atlassian`, `teob-memory` or `teob-harness` without asking, on every computer and also to write. Now you name those servers yourself, and without names none is allowed this way: Claude Code then decides about their tools as about any other, and may ask.
- To allow a server again, add `allowedMcpServers` to `auto-mode.json`, for example `{"roots": ["~/work"], "allowedMcpServers": ["atlassian"]}`. Each name is the server's name as in its tools, `mcp__<name>__…`: at most 32 names, each of at most 64 letters, digits, `-` and `_`. It allows all tools of any server with that name. It counts from the next start of a session, and only for Claude Code under a root, never for the root Supervisor.
- **Install and open this version first, then add the key.** The old service runs on until you open the new app, and an earlier version refuses a file with a key it does not know, the roots included: new Claude Code sessions then do not start in any folder, and Codex sessions start without what the root gives them. Before you go back to an earlier version, take the key out.
- A name that is not valid refuses the whole file in the same way, and so does one that contains `supervisor` or is a server of Agent MCR's own (MCR-25).

### The roles the app brings

- The built-in roles no longer name things only the makers of Agent MCR have: the skills `main-line`, `discovered-work` and `close-out`, the MCP servers `atlassian` and `kubernetes`, and the reservations `mac-gate` and `mermaid`. The SRE role is no longer built in. The other eight roles start with the same model, mode and permissions as before (MCR-25).
- **If you use the roles as they are and never saved them, save them before you install this version:** open Settings → Roles and press **Save**. That writes `roles.yaml`, and this version leaves a saved file as it is, the SRE role included. The tab says "Not saved yet" while there is no file.
- Without a saved file, the SRE role and those names are gone after the update. A session that runs as SRE keeps its role when you restart it; only a Supervisor's restart that asks for the role as it is now is refused. You can add a role with the rules `sre` yourself in Settings → Roles.

### Codex approval review under an auto-mode root

- In a configured auto-mode root such as `~/work`, eligible Codex sessions start with automatic approval review. Codex can review a request to read a remote Git ref on your behalf. The workspace sandbox and its network rules still apply. The session row in Live shows its launch mode and the reason when the harness requests operator review.
- Codex implementers, and every Codex session below an implementer, always ask you. Read-only sessions, the root Supervisor, custom inference endpoints and executors with a lower permission ceiling explicitly request operator review. So does a project with a Codex config of its own that you have not trusted in Codex. Managed Codex policy has the final say. A new launch or restart checks the installed Codex CLI and its managed settings. An existing terminal keeps the permissions it started with. Start a fresh session to opt in when an older session has no recorded approval ceiling, or allow it as below.
- A Claude Code lead that was started before this rule, and resumed since, can now get automatic review for the Codex executors it starts from then on: **Allow automatic review for its Codex executors** in its row menu in Live, after a question that says what Agent MCR does not know of how the conversation ran. The item is there only where it can be given: never for an implementer or a session below one, a conversation that a record shows an implementer ran, a lead that delivers, or a session below one that does not have it. **Withdraw automatic review** takes it back, also from every session below; executors that run with Codex's reviewer keep it until they end. An executor's row now names the session above it that is the reason for operator review (MCR-548).

### Links for tickets and pull requests: the cockpit and the Live list (Beta)

- A reference in the cockpit (a track's refs, a task's ref and the refs of a decision it asks for) is now a link when the Settings → **Links** of the folder of the agent that published it name where it goes. A click shows where it goes first, as an action's link does, and opens it in your browser only after you confirm. A full address an agent wrote is shown as the agent's, with a warning when Settings → Links does not name its site or project. A list shows six references and folds the rest behind **N more**. The cockpit opens only public `https://` addresses: a reference on a self-hosted GitLab over http, on a port or on a local host stays text there, and is still a link in the terminal.
- The cockpit and the "N need you" list no longer know any Jira site of their own accord. A link to an issue page (`/browse/MCR-417`) on a Jira site you named in Settings → Links asks first, as every link does, but without the stronger warning. Every other page there, such as a board, a filter, a project or a sign-in page, shows that warning, and so does every Jira link until you name your site (MCR-25, MCR-592).
- The Work pane no longer knows a Jira site of its own accord either. A work item's Jira key opens the site that Settings → Links names for its project, and its address shows under the mouse. A key with no site there is plain text (MCR-25).
- A row in the Live list shows the tickets, pull requests and commits it names (in what it asks you, in what it waits for, and in its work) as links under the row. **Tickets**, under Session in the session's Profile pane, links the keys you named. A click opens the browser, as a link in the terminal does, and does not select the row.
- Agents may now write the short forms in a cockpit's refs. Elsewhere outside the terminal they still write the full address.
- An executor that ended without a failure and still holds its worktree no longer stays among the sessions in Live. It is under "Ended executors" at the end of the list, with its folder and the same Close session, and nothing is closed or removed by itself. One that failed, has an open report, or that you started yourself stays where it was (MCR-600).

## Agent MCR 202612.13.1 (2026-12-13)

The first release with a Linux package, beside the macOS disk image and the Windows installer.

### Linux (preview)

- Each release now also carries a .deb for 64-bit Linux (x86_64), built on Ubuntu 22.04, so it runs there and on later Debian and Ubuntu releases, such as Debian 12. Install it with `sudo apt install ./Agent-MCR_<version>_amd64.deb`; it does not update itself. The release workflow installs it in a clean Ubuntu 22.04 container and removes it again; the Linux build has not yet been validated on a Linux desktop.

## Agent MCR 202612.12.1 (2026-12-12)

Agent MCR now numbers releases by calendar date. This is the first build for 12 December 2026. It includes the changes prepared for 0.4.0 and 0.4.1 since the published 0.3.2 preview.

### A session on its own branch (Beta)

- **New agent** can start a session on a branch. Tick **Work on a branch, in a worktree of its own**, name the branch, and give the base of a new branch, or leave the base empty to start from what the folder has checked out. Agent MCR makes the Git worktree in a `wt` folder beside the repository and starts the session there. A branch that exists is checked out as it is. Before, only a supervising agent could ask for a worktree.
- The folder you choose must be the top folder of a Git checkout, and a new branch needs Git 2.52 or later. When the worktree cannot be made, the dialog says why, stays open, and no session starts.
- When a start fails after Agent MCR made the new branch, the checkout is undone and the branch stays. The refusal now says so, and how to reuse or delete the branch.
- **Changed behaviour:** **Close session** in the Live list now checks the worktree Agent MCR made for that session, whether you or an agent started it. A clean checkout whose commits are merged into its base or pushed is removed, with its `target`, `node_modules` and `dist`. A checkout with changes, unpushed commits or other files is kept, and the Live list and Reports say why. Git keeps the branch either way. When the worktree cannot be checked (the runner does not answer, another running session works in it, its folder cannot be read, Git does not start, or the check runs out of time), the session is not closed: it stays in the list, and you can close it again. Before, a session you closed left its worktree behind, and nothing in Agent MCR removed it later.
- In the app only **Close session** does this. A session that ends by itself, or that you quit from its terminal, stays in the Live list as ended while it holds a worktree; **Close session** in its row's menu closes it. **Forget ended sessions** in Settings → Harnesses leaves such sessions and says how many.
- Two repositories in one parent folder share one `wt` folder. A branch name used in both is refused for the second ("Worktree path already exists").
- It is offered with roles and supervision (Beta), for Claude Code, Codex and Qwen Code. A terminal, OpenCode and Antigravity get no worktree.
- Not in this version: a setting for where worktrees go and how they are named.

### Memory beside a session

- The **Documents** button of a session's pane is now **Memory**. The pane opens on the memory notes Claude Code keeps for the session's folder: the index (`MEMORY.md`) first, then the notes by type (feedback, project, reference, user), the newest first. The folder's CLAUDE.md, AGENTS.md, rules, plans and skills follow, as before.
- A session in a git work tree, or in a subfolder of a repository, now shows the memory of the repository's main work tree: Claude Code keeps one memory for a repository. Before, such a session showed no memory notes.
- An open note shows its type, its description, when it changed and which session wrote it. A `[[name]]` link in a note opens the note it names; a name with no note stays text.
- A description with quotation marks inside it no longer shows backslashes.
- In the Memory index, links and their descriptions flow together in normal Markdown lists.

### Ask about a selection (Beta)

- Select lines in an agent's terminal, right-click and choose **Ask in a sub-session…** (or press Cmd+Shift+C), then type your question. A new session answers it in a pane beside the one you asked in.
- By default the answer comes from a copy of that session's conversation, so it already knows what the lines are about; the session itself goes on as it was. Claude Code, Codex and Qwen Code can be copied. For another agent, or if you choose, a new session answers with only the lines you selected.
- The new session is listed under the one you asked in, which is not told of it: its reports reach you only. A Claude Code session starts in plan mode, because a copy works in the same folder; Codex and Qwen Code have no plan mode and start in their usual mode. You can turn both off in the dialog.
- **Copy as task** is still there, beside Ask. Text that looks like a token or a key is refused, as before.
- It is a Beta feature: Settings → Features shows it as **Ask about a selection**.

### Features: Stable, Beta and Experimental

- Agent MCR now says how far along each part of it is. What is ready for everyone is Stable. What works but is still being checked is **Beta**. What is early is **Experimental**. `docs/FEATURES.md` lists every feature with its stage.
- On a first run, the welcome card asks which to offer, after the background question: Stable (the default), Beta or Experimental. Settings → **Features** changes the choice later, and switches each Beta or Experimental feature on or off by itself. **Follow the preset** drops your own switches.
- Beta: roles and supervision (roles in a folder's **+** menu, Settings → Roles, Open supervisor, New executor), and plan first as the default for a Claude Code session you start by hand.
- Experimental: memory, Slack, the local model server, Codex hooks, program status queries, outside supervisors, and roles that push and merge without asking (delivering leads).
- What the choice changes is what Agent MCR offers you, never what a running session may do. A Supervisor that runs keeps its tile and Cockpit.
- A feature you use stays on, whatever you choose, and is turned off in its own settings: memory that is on, a connected Slack, a local model server, or Codex hooks, program status or outside supervisors that are on.
- An install from before this version keeps what it had. It starts on Beta with delivering leads on, and keeps every Experimental feature it uses.
- Every agent you have installed is offered whatever you choose. Its badge says how far its support is: Qwen Code and OpenCode are Beta, and Antigravity and Pi are Experimental.
- `previews.json`'s `{"supervision": false}` still turns roles and supervision off.

### One permission ladder

- Every agent now has the same four steps of what it may do without asking you: read-only, ask, edit, and auto. Each agent calls them by its own names (Claude Code: plan, manual, acceptEdits, auto; Codex: read-only, workspace-write; Qwen Code: plan, default, auto-edit, auto; Antigravity: plan, accept-edits, auto; OpenCode: read-only, ask, edit). A role names one of them, and an executor's step is never above the step of the session that started it. Auto stays refused in every role until it has a decision and a security review of its own. Modes that skip your prompts altogether (Claude Code's bypassPermissions, Qwen Code's yolo, Antigravity's `--dangerously-skip-permissions`, OpenCode's `--auto`) are never offered.
- **Changed behaviour:** a Claude Code session you start without a role now gets the same guard of the Agent MCR config folder that a role session already had: its file tools may not edit or write there (`--disallowedTools Edit(…) Write(…)`). The same guard now reaches a Qwen Code session (as `--exclude-tools`), on macOS and Linux. An OpenCode session gets it only best-effort: a project's own OpenCode agent settings can widen it, and a write into the config folder from inside the session's folder (a session started in your home folder) is not reliably denied (MCR-442). A shell command that writes there still asks you, as before.
- OpenCode sessions now ask before every shell command, every web fetch and every file outside the session's folder; edits inside it pass, as in the other agents. Before, OpenCode's own defaults applied, and it wrote outside the folder without asking. A role on OpenCode can set read-only, ask or edit. These rules are best-effort: a project's own OpenCode agent settings can widen them, read-only included, until MCR-442; Settings → Agents and Settings → Roles say so.
- Qwen Code roles can now have deny rules, such as `Bash(git push:*)`. A Qwen Code executor gets its creator's deny rules, as a Claude Code executor does, instead of being lowered to plan.
- Antigravity takes its mode from its role: plan or accept-edits. It still starts in accept-edits without one. Antigravity takes no deny rules, so the config folder's guard does not reach it.
- If the guard of the Agent MCR config folder cannot be written for an agent, because the folder's path holds characters that agent's rules would misread, or is not valid UTF-8, that agent's session is not started, and the error says so. Before, the guard was left out without a word. A `%` in the path is no longer such a character for Claude Code and Qwen Code; for Qwen Code, `|` and `,` are, and `!`, `+` and `@` only before `(`, so a folder such as `/home/team@work/.config` works there; for OpenCode only `*` and `?` are, so a folder such as `team[1]` works there. OpenCode's error calls its rule best-effort.
- A Qwen Code deny rule with a comma is refused, in a role and when an executor would inherit it: Qwen Code would split it into other rules.
- OpenCode sessions get their permission settings after your shell's startup files have run, given to OpenCode by `/usr/bin/env`, so an `OPENCODE_CONFIG_CONTENT` your startup exports, even a read-only one, no longer replaces them.
- A Claude Code, Qwen Code or OpenCode session that works for a lead that pushes and merges is denied `git push` and `gh pr merge`, whether a Supervisor or the app started it, bare or from a role; so are the executors such a session starts in turn, at any depth. A Claude Code or Qwen Code session keeps them when it is restarted; an OpenCode session cannot be restarted. Before, only an executor that lead started itself was denied them. OpenCode's denies are best-effort, as its other rules.
- On Windows, Settings → Roles says that OpenCode's edit mode asks before each edit there. A role saved with the mode auto shows it as refused.
- Changing a role's agent in Settings → Roles keeps its mode on the same step: a read-only Codex role moved to Antigravity is on plan, not accept-edits. Where the new agent has no such step (Claude Code's manual on Codex or Antigravity), the mode is shown as refused until you choose one. A role that named no mode keeps naming none where the new agent's mode is optional (OpenCode, Antigravity), so it runs in that agent's default; moved to any other agent, it gets that agent's lowest step, which you can change: an Antigravity role without a mode moved to Codex is read-only, not Codex's default workspace-write.
- **After updating, restart the harness service before you start a session.** Until then, while a harness service from before this version still runs, Agent MCR asks it to start, resume or restart no session at all, of any agent and terminals included, nor a Supervisor, and every such launch says "Restart the harness service". This holds for the app and for your agents' and the Supervisor's tools alike. The app restarts the service itself after an update when it can; Settings → Harnesses → Background processes says why when it cannot. Everything else, a runner restart among it, works as before.
- The session-analysis bridge (`--mcp`) relays nothing until the socket it was given says it is the Agent MCR analysis service; given another socket, such as the harness service's or another MCP server's, it stops with an error and sends nothing there. If the Agent MCR app that is running is from before this version, the bridge asks you to quit and reopen it. A line that is not an MCP message, a batch or `{}` included, is answered by the bridge as an invalid request and never sent; a notification gets no answer.
- An agent's connection to the harness service (its tools, the Supervisor's, memory, Antigravity's plugin) and a shell tool call (`--harness-tool`, `--supervisor-tool`) check that the service took the connection before anything of the agent's is sent, and send it only MCP messages. A harness service from before memory, which would have read the agent's messages as the app's requests, now gets none of them, and the connection says "Restart the harness service".
- The same connections, and a reconnect to a restarted harness service, wait at most 10 seconds in all for the service's first answers, however slowly they come or are taken; before, a service that accepted the connection and then said nothing, or answered a byte at a time, held them indefinitely. So does the start of the service by an outside Supervisor's connection.
- A memory connection whose first answer is long, from long instructions of the memory service, reconnects to a restarted harness service as before. Instructions longer than 4 MB are no longer passed on; the session is told they were too long. So is an error of the memory service that long. An `initialize` whose request id is longer than 256 bytes is refused as an invalid request.
- On macOS and Linux, a connection that keeps failing to reach a stalled harness service gives up each try at its deadline, the connect included, and starts no extra threads, so it holds no growing number of threads or sockets, and it reaches a new harness service as soon as one takes the old one's place. On Windows the connect itself still has no time limit.
- Putting a session under a supervisor no longer holds up the start of other sessions while Agent MCR checks the folders of ended sessions, such as one on a network share that went away.
- A lead that pushes and merges is refused below a session other than the Supervisor also when it is put there while its own start is still being recorded; before, that moment let it through with its push and merge rights. A session is no longer put below one that ended while the binding waited, and a runner that stalls does not hold up the start of other sessions while a session is put under a supervisor: the binding waits for the runner's answer at most two seconds, and on Windows, where connecting has no time limit, it connects before it holds anything up (MCR-446).
- An outside Supervisor's connection that has to start the harness service waits for that start at most until its deadline, even when `launchctl` does not return, and starts the service once at a time however often it tries; when the service's first answer took the whole deadline, it starts nothing. A slow disk where Agent MCR keeps its settings no longer holds that connection past its deadline either (MCR-448).
- Linux: when the runner's or the harness service's connection queue is full, Agent MCR asks it again instead of starting another runner or service each time, also when a later try connects but gets no answer (MCR-449).
- An agent's connection to a restarting harness service ends when the agent closes it during the reconnect, instead of staying open.
- The session-analysis bridge ends, and frees its place at the analysis service, when its client stops reading its answers.
- A role's executor below a worker that works for a lead that pushes and merges keeps `git push` and `gh pr merge` denied when it is restarted with its profile refreshed, also after that worker was moved away from the lead. An executor started right after its worker was put under such a lead has them too.
- An OpenCode or Antigravity role you wrote before this version, without a mode, still loads. It runs in that agent's default (edit, accept-edits), with the same guards, and Settings → Roles, the start menus and `whoami` show the mode as "edit (adapter default)". Every other agent's role still needs a mode.

### Every agent is on

- There is no switch per agent any more: every agent you have installed is offered. A folder's **+** menu and New agent list the installed agents, and only Terminal when none is; while Agent MCR looks, the menu says so.
- The welcome card checks every agent, Antigravity and OpenCode too, and links the install guide of one it has no command for.
- Settings → **Agents** lists every agent with what Agent MCR can rely on from it: its level, permission modes, history and what it still lacks, and the install guide of one that is not installed.
- The Supervisor's agent is its role's, in Settings → Roles (Claude Code today). Saving a role that changes it asks first. The Supervisor choice in Settings → Harnesses is gone, and a Supervisor runs on Codex, Antigravity, OpenCode or Pi no more.
- Pi is a terminal: Agent MCR hosts it, and gives it no tasks, roles or supervisor seat.
- Antigravity starts in `accept-edits`, not `auto`.

### Inference endpoints

- Settings → **Inference** replaces Local model server. Add your own model servers (Ollama, LM Studio, llama.cpp, vLLM, a gateway), each with the API it speaks: OpenAI chat completions, OpenAI Responses or Anthropic messages.
- Every agent that speaks an endpoint's API can use it: Claude Code (Anthropic messages), Codex (Responses) and OpenCode (chat completions). Give an agent a default endpoint there, or name one in a role in Settings → Roles, with one of its models.
- Qwen Code can't use an endpoint yet: it reads `.env` files from your home and from the folders above the project, and nothing turns that off. A role that names an endpoint for Qwen Code is refused.
- No key is used. Agent MCR never sends your credentials to an endpoint itself. A session on an endpoint starts apart from your own agent settings, logins and environment: in an agent home of its own under Agent MCR's folder, with only your PATH, home, locale and terminal passed on. Your claude.ai login, API keys and agent config are not in what it starts with.
- What that doesn't cover: what the agent can reach with its own tools once it runs (a shell command can still read files in your home or run your login profile again), and the project's or your organisation's own settings, which apply as they do without an endpoint.
- Endpoint sessions ask to trust each new folder, and their conversations don't appear in History yet. A restart or a resume of one stays on its endpoint. On an endpoint, a session uses the endpoint's model, also when its role names a vendor model.
- An endpoint's name can't contain `{` or `}`: OpenCode would read `{env:…}` or `{file:…}` there as a variable or a file. A 0.3.x server's name is carried over with parentheses in their place, and without invisible characters.
- Some endpoint launches are refused, with the file named, because the agent would read something of yours in a folder above the session's, up to `/`, that can set headers, MCP servers or agents, and nothing turns that off. OpenCode: a `.opencode` folder, an `opencode.json` or an `opencode.jsonc` (for example `~/.opencode`). Claude Code: a `.mcp.json` or a `.claude/agents` folder (for example `~/.mcp.json` or `~/.claude/agents`). Codex: a `.codex` folder between the session's folder and its repository root (with a stray `~/.git` file, your own `~/.codex` too). This includes the root of the session's own repository when it starts in a subfolder. A folder above that can't be read refuses too, and so does a folder whose name isn't valid text. Move the file, or start that session without an endpoint.
- An endpoint session starts in the folder that was checked, even when your shell's startup file changes folder or defines its own `cd`. If it can't get there, it doesn't start. Codex is told that folder too. On an endpoint, an OpenCode session isn't continued, because OpenCode would reopen it in the folder it stored.
- A restarted session stays on the endpoint it started on, even when it has no conversation yet or the default has changed since. If that endpoint is gone, the restart is refused rather than started on your own provider. A session started without an endpoint restarts without one.
- At a linked worktree, a Codex endpoint launch also checks the main checkout for a `.codex` folder, at its root and in the folders that match the session's. A restart knows a session's endpoint even if Agent MCR lost the reply to its start. If it can't tell, it refuses the restart.
- Also not covered: your skills in `~/.agents/skills` (Codex and OpenCode send their names and descriptions to the endpoint), `CLAUDE.md` and other instruction files in folders above the session's, a link you or a program of yours places inside an endpoint home, and another account that can write a folder above Agent MCR's config folder.
- **Windows: known regression.** Every launch on an endpoint is refused on Windows for now, including OpenCode with the local model server from 0.3.x, which worked there before. Start those sessions without an endpoint until it's fixed.
- Your local model server from 0.3.x becomes the endpoint `local`. When you had chosen a default model for it, OpenCode uses it by default as before; otherwise give OpenCode a default endpoint in Settings → Inference.

### Update history

- Settings → About → **Update history** shows what changed in each version, newest first.
- After an update, the top of the Live list says "Agent MCR is now X", with **What's new** for every version since the one you had, and **Dismiss**. After the update from 0.3.2 or earlier, it shows this version's notes once.
- Before you update, **What's new** shows what the newer version brings, from the copy of the changelog in the Homebrew tap, which `brew update` already fetched. Agent MCR sends no request of its own. A tap without the copy (releases before this one) still links to the release page.
- A release's page on GitHub now leads with that version's changelog.

### Memory: the Work pane (Experimental)

- With memory on, Live has a **Work** pane: the work items of a memory project, read only, with memory's own "held by …" for each (MCR-426).
- An agent that starts an executor or gives it a task can name the items it is about, with an optional `refs` list on `executor_create` and `task_assign`. The Supervisor can on `task_assign`. A ref is written as `<project>/w-<N>` for a memory work item or `jira:KEY-<N>` for a Jira issue (MCR-427). At most 8; a wrong one refuses the whole call and is never repeated back. The app has no field for refs yet.
- A session cannot name items for itself in this version: `report`, `wait_register` and a need take no work refs (MCR-444).
- The Work pane shows which sessions an item was assigned to ("assigned to lead-2"), and the last work call a session made on it through memory ("last call here: lead-2, claim, 2 min ago"). A session's row shows its items as text ("on demo/w-4"). A Jira ref is row text only; name the memory item for the pane.
- Refs bind only to a session Agent MCR has registered. A task with refs for a session it hasn't registered yet (a launch whose reply was lost, or a restart's replacement before it registers) is refused.
- The Work pane shows only what was noted under the current memory sign-in and the current run of the harness service: after any new sign-in, also with the same account, or a restart of the service, "assigned to" and "last call here" are gone for what came before. A session row's "on demo/w-4" stays. Agent MCR keeps its note of a work call only while the harness service runs: it is never written to disk, and holds no bodies or comment text.

### Links for tickets and pull requests (Beta)

- A ticket key, a pull request number and a commit hash in a session's terminal are now links, once you name where they live. Settings → **Links** takes your Jira sites with their project keys, and for each folder the repository its sessions work in (GitHub or GitLab). `MCR-417`, `#88`, GitLab's `!42`, `owner/repo#88` and a commit hash such as `be6884b` then open in your browser on a click, and the address shows under the mouse first.
- Only the project keys you name are links, so `UTF-8` never is. A reference has to stand alone: a branch name, a path or a session id that holds one stays plain text.
- A folder's repository holds for the folder and everything below it, its worktrees too. **From a session…** fills in a running session's folder and the project page its git remotes name; when the folder has more than one remote, you pick.
- Agent MCR sends nothing to Jira, GitHub or GitLab and keeps no key for them: a click opens your browser, nothing more.
- Agents are told. `whoami` lists the forms that are links in a session's folder with what each opens, and the working rules ask for the short form in the terminal and the full address everywhere else, such as a report, a Jira comment or a pull request.
- Not yet: the same links in the Cockpit, on the Board and in Past's ticket mentions.
- It is a Beta feature: Settings → Features shows it as **Links for tickets and pull requests**.

### Usage: what fills the context

- The Usage pane shows what a Claude session's context starts with: tool names per MCP server (with the servers that connected late), the skill listing and how often it was sent, MCP instructions and instruction files (MCR-47).
- It also shows the average context per response, the share of responses above 200K tokens, and tools ranked by what their answers cost while they stay in context.
- With two or more sessions running, an **All sessions** list (closed until clicked) shows each with its start, average and peak context, compactions, cold wakeups and cost, over the session's whole life.
- After Claude compacts a session, Usage shows the token count recorded at compaction. When the transcript omits that count, Usage estimates it from the summary. Existing session history is reread once after updating (MCR-317).

### Smaller answers from the mcr tools

- The mcr tools a session calls at its start answer with less (MCR-463). `list_peers` gives short entries; `verbose: true` gives the whole entry. `bulletin_read` with `short: true` gives a note the session read before as its first line; without it every note is whole. `guide` takes a topic: peers, reporting, role or context.
- `whoami`, `overview` and `session_status` carry a one-line `contextNote` instead of the whole explanation of the context figures, which is now `guide` with topic `context`. Each `list_peers` entry now also gives `formerIds`, the ids a session had before.

### Agents working together

- Two sessions that answer each other faster than about one message every 25 seconds between them, or in a chain of more than 8 replies, are refused. A pair may send each other 24 messages in ten minutes, and one chain of replies may hold 8; past either, the message is refused with the reason (`pair_limit` or `hop_limit`), nothing is sent, and you get one notification for the pair. A slower loop of new messages is not refused, only held to 24 messages per ten minutes. Harness notices, reports and Slack messages do not count (MCR-296).
- A question that a peer has read and not yet answered is no longer the first message to go when the message store is full (2,000 messages). Before, any new message could then remove it: the peer's `reply` failed with "No message", and the session that asked got no answer. Such a question now stays while both sessions run: every other message goes before it, read ones before unread ones. This holds for up to 1,000 such questions; with more of them in a full store, messages go by age as before (MCR-302).
- A message is no longer lost as read when an agent's client gives up on a waiting call (`listen`, or `ask` with `wait`) before the answer arrives, for example at the client's own time limit for one tool call. When the client says that it gave up before the answer came, or when the program that made the call (the session's `mcr` bridge, or `agent-mcr --harness-tool`) has ended before the answer is written, the message is unread again and the session is told of it as usual. This holds for sessions started after the update. Not noticed: a client that drops an answer without saying so, a client that says it gave up only after the answer was already on its way, and a client that closed its side of a bridge that is still running. `read_inbox` with `all` still shows such a message. `listen` with `reply_to` still returns a reply that was already read (MCR-300).
- The peer guide names the default time limits for one tool call: 60 seconds in Codex, 600 in Qwen Code. Claude Code has none below the 600 seconds a wait may last.

### Fixes

- A session Agent MCR starts is no longer left without its record: an executor from `executor_create`, a session started or resumed in the app, the new session of a restart, and the sessions resumed after a runner restart. A list of sessions asked for just before the start could take the record away. The session then ran with no supervisor, role or state: an executor's lead could not follow, task or end it, its own reports were refused, and a restarted lead could lose its executors (MCR-322).
- An answer from the runner without its session list no longer makes the harness forget every session's record at once (supervisor, profile, tasks, role): the harness asks again at its next look instead (MCR-476).

### Known issues

- Starting an executor can wait on the folders of ended sessions while it holds the launch lock, so a network share that went away can hold up other starts and putting a session under a supervisor (MCR-447).
- A task the Supervisor assigns, without refs, to a session Agent MCR has not registered yet is tracked with no agent profile. It can be typed before the agent is ready or into a different Codex conversation, counts as delivered as soon as it is typed, and later tasks for that session are refused until it registers, which a session whose launch reply was lost never does (MCR-465; on earlier versions too; fixed in 202612.20.1).
- Linux: when the runner's or the harness service's connection queue is full only for a moment, Agent MCR can still start a second one. On Linux and Windows, two callers that start the runner or service at the same moment can each start one. On macOS too, a caller can wait until its deadline when the start could not begin (MCR-452).
- Putting a session under a supervisor, or taking it away, can report an error after the change was already made, if the runner is lost at that moment (MCR-453).

## Agent MCR 0.3.2 (2026-12-09)

### Sessions

- `mcr:<id>` in a terminal still leads to a session after it was restarted or taken up again from Past, which gives it a new id: the session keeps its earlier ids, and `list_peers` shows them as `formerIds`. A pointer to a session that has ended is drawn struck through; under the mouse it says so, and a click shows Past.

### Install

- Agent MCR runs on Intel Macs too: the macOS release is one universal app for Apple silicon and Intel, on macOS 26 or later. The disk image is now `Agent-MCR_<version>_universal.dmg`, and the Homebrew cask installs on both.

## Agent MCR 0.3.1 (2026-12-09)

### Updates

- This is the first version that can update itself. To get it from 0.3.0 or earlier, run `brew upgrade --cask agent-mcr` once; later versions are offered in the app.
- Agent MCR looks for a new version once a day, when Homebrew installed it: it asks Homebrew, which fetches the tap; the app sends no request of its own. A newer version is offered at the top of the Live list. **Update…** says what happens, and **Update now** runs `brew upgrade --cask agent-mcr` in a terminal shown in the window, where you answer Homebrew if it asks. When the new version is installed, Agent MCR starts again on it. Sessions keep running. Settings → About turns the daily look off and has **Check now**; a newer version found there is offered right there, with **Update now**.
- The first time a new version opens while the runner still runs an earlier build, it asks once whether to restart the runner, with who continues and who ends. **Later** leaves a line with the same button at the top of the Live list.
- A copy that Homebrew did not install, and Windows, are not updated this way.

## Agent MCR 0.3.0 (2026-12-09)

### Roles

- Every agent role the app offers is now in one file, `roles.yaml` in Agent MCR's config folder, and Settings has a **Roles** tab to edit it: the list of roles beside the selected role's form, or the whole file as YAML. A role runs on one agent, with its model, fallback model, effort, permissions, contract and limits, and an optional definition in your own words. Save checks the file first. A role with a fault is not offered; the others are.
- Without the file, the app offers the roles it had built in: Supervisor, Lead, Lead Codex, Validator, Validator Claude, Implementer, Implementer Codex, SRE and Backlog. Only the Supervisor cannot be deleted.
- A role's id is now `<rules>@<name>` (`lead@lead`, `validator@validator`). The earlier built-in ids (`lead@claude-opus`, `implementer@codex`, …) still name the same roles, so running and pinned sessions keep theirs. The start menu names a role by its label.
- Profile files in `profiles/` are no longer read, and there is no approval step any more. Move a profile of your own into Settings → Roles (**Add a role…**).
- A role's definition reaches its session through the role's skill (Claude Code) and the `guide` tool, after the harness's own rules for that kind of role, which win. It is never typed into a terminal.
- Any program you run, agents included, can write `roles.yaml`. Claude Code sessions with a role are denied editing Agent MCR's config folder with their file tools (a shell command still asks you), and Codex's sandbox writes only in its folder. When the file changed since you last saved it in Settings → Roles, the tab says so; the file is still read as it is. Read a role before you start it.

### Live

- Each agent session's pane shows its own board over its terminal, with what it published for you (a lead's also holds its executors'), when there is anything on it.
- A session's row has two columns: its words, and a meter column with one state mark, the context bar and the board mark.
- A session whose turn ended says "Stopped", not "Done": its task may go on.
- Shift+Enter in an agent's terminal starts a new line instead of sending the line (Claude Code, Codex and Qwen Code).
- A tile in the Live list can have one of seven colours (**Colour…** in its menu). A sub-chat without a colour of its own shows its parent's.
- **Changes** shows the work tree the agent works in: the folder its transcript last names, when session access is on, or the one you pick in the pane's header when the repository has several work trees.
- The Usage pane shows the estimated cost when it is known, the models used, every tool, and the session's effort, events, times, tickets and memory references. History's Usage tab adds cache writes and reasoning per model.
- When an Enter is eaten after dropped keys, the terminal now says so. A click on a session held only by an unsent line places its line once Claude Code's input box is shown empty (MCR-354).

### Agents working together

- A delivering lead on Claude Code is denied pushing a version tag: a tag starts a release, and that is yours (MCR-254).
- A Codex role may use effort `xhigh` (codex-cli 0.173 and later).

### Fixes

- A screen the harness could not read decides nothing: it neither marks a session nor ends the hold on your unsent line (MCR-362).
- A second harness service refuses to start (MCR-385).
- The harness service builds the full session list less often and skips writes that change nothing (MCR-333, MCR-335).
- On Windows, a transcript replaced at the same path is told apart by its file id, no longer by its creation time (MCR-392).

### OpenCode

- Settings has a Local model server tab: an OpenAI-compatible address (Ollama, LM Studio, llama.cpp, vLLM, on this Mac or another), its model ids and a default model, and the agents it is given to. New OpenCode sessions get it as the provider `mcr-local` when OpenCode is switched on there. No key is used or stored, and your own OpenCode configuration is not changed.
- OpenCode sessions now get the `mcr` tools (and the memory tools while memory is on) as MCP servers. The `agent-mcr --harness-tool` shell form remains the fallback.
- The Usage pane works for OpenCode sessions, and History lists them. OpenCode keeps no transcript; Agent MCR reads its session database (`~/.local/share/opencode/opencode.db`) read-only, with the same session access as the transcripts. It shows token counts (input, from cache, output, reasoning), context size, compactions and tools. It shows no cost, because OpenCode records none, and no context limit or cache state, because OpenCode records neither.
- If you turned on session access before this version, your grant now also covers OpenCode's session database. You are not asked again. To turn it off, use Settings → Session access, which also deletes the index.
- A new OpenCode session tells Agent MCR which conversation it started through a small plugin. Agent MCR writes the plugin to its own config folder and passes it in the config the session starts with; your own OpenCode configuration is not changed. The plugin reports only the conversation's id, and only for a conversation that began after the session was launched. A session started before this version shows its usage once it is restarted.

### Security

- On macOS and Linux, hooks registered in Git configuration (`hook.<name>.command` with `hook.<name>.event`, new in Git 2.54) no longer run when the harness creates or removes a session's worktree (MCR-204). On Windows the harness turns off the ones it finds, but one registered at the very moment of a step can still run (MCR-191). Before, such a hook in a repository's shared `.git/config`, a file it includes, `config.worktree`, or your global or system Git config ran as you, outside any agent sandbox, each time the harness added a worktree or checked it out. Any agent that could write the repository's config could place one there. The harness now turns off every such hook it finds, and on macOS and Linux every step that changes a branch or the index runs a Git that can start no other program. A hook registered in the moment between the two cannot start either: a step that changes a branch then fails, and the worktree is not created. The harness now creates a new session branch itself before it adds the worktree. If the worktree then cannot be made, the branch is kept, because another checkout may already use it, and the error names it: a retry with the same name checks it out, and `git branch -d <name>` deletes it. A branch name that is a symbolic ref is refused; if it becomes one during the creation, the worktree Git made is kept and the error says where it is, that a retry with that name is refused, and that you can use another branch or settle the name first. A worktree the harness cannot take back is named in the error; the error says how to remove it only when the checkout is still the one the harness made and holds nothing, and otherwise leaves it to you to look at what it holds. Creating a new session branch now needs Git 2.52 or later; with an older Git, create the branch yourself and ask for it as an existing branch.

### Security: xcrun's cache (MCR-243)

- On macOS each Codex session gets a temporary folder of its own as `TMPDIR` (`/var/folders/…/C/amcr/<session id>/`, in your per-user cache folder, private to you). Your per-user temporary folder holds xcrun's cache, which decides what `/usr/bin/git`, `clang`, `make` and the other developer-tool commands run for you and every session. With the default Codex profiles a session whose `TMPDIR` is its own folder can no longer write that shared folder, or another session's folder. Agent MCR sets `TMPDIR` again right before Codex starts, so a `TMPDIR` set in your shell's startup files does not replace it; if a startup file makes `TMPDIR` read-only, the session does not start. Limits: a session can write everything below its working folder and the other folders its sandbox lets it write, so one that covers the cache folder or the shared temporary folder (a session started in `/`, or a writable folder you add to a Codex profile) opens it to that session; a `DEBUG` trap in your bash or ksh startup files can still replace `TMPDIR`; a Codex session started before this version keeps the shared folder until you restart it; a tool that asks macOS for its own temporary folder, not `TMPDIR`, can be refused its writes inside the sandbox.
- These folders are never removed automatically, also when a session ends or does not start: they stay until you remove them. They are in `$(getconf DARWIN_USER_CACHE_DIR)amcr/`, one per session id. Before removing one, check that no running Agent MCR (including a separate demo run) still has that session and that no process uses the folder (`lsof +D <folder>`). macOS does not clean this folder routinely; a safe boot clears it. Automatic cleanup is a separate issue (MCR-343).
- Agent MCR's own Git runner no longer goes through xcrun: it takes `usr/bin/git` of the developer folder `xcode-select -p` names, and runs it only when, as it checks, root alone can change it and every folder above it (no group or other write, no ACL; `/Applications` may be writable by the `admin` group, as macOS makes it). It trusts your installed developer tools: root, and an admin outside a sandbox, can still change them afterwards. Otherwise the Git operation fails with the reason. An Xcode you unpacked yourself is owned by you and is refused: select the Command Line Tools or reinstall Xcode from the App Store.
- Not changed: anything unsandboxed can still rewrite xcrun's cache. Your own Terminal and every session's commands still trust it; only Agent MCR's own Git runner no longer does.

### Plan first

- A Claude Code session you start by hand now starts in plan mode: it looks around and shows you its plan before it changes anything. The New agent dialog has **Start in plan mode**, on by default; turn it off to start as before. A folder's **+** menu follows the default.
- The Lead role (`lead@lead`, formerly `lead@claude-opus`) starts in plan mode too (`plan_first` in `roles.yaml`): a lead plans its track, and starts its executors once you approved the plan. Its implementers start as before, in auto under an auto-mode root.
- The plan reaches the Board: when a session presents its plan, Reports shows it under **Plan** (a long one with **Show whole plan**), the session is marked as waiting for you, and you get a notification when it starts to wait (a second plan presented while it already waits sends none). You answer the plan in the session's terminal, as before. The session's next plan replaces it; an approved one says so, with the text as the session first presented it.
- A plan's text is kept in memory only, never in the state file, and is shown to you alone: after a restart of the harness service the Plan row sends you to the terminal, and `reports_list` gives other sessions the row without the text.
- The state file's layout number is 3. A downgrade to an earlier build keeps a copy of the file aside before it writes its own.
- While a plan waits for your answer, no task or notice is typed into the session, and a supervisor cannot assign, type or interrupt there.
- Under an auto-mode root, a session that plans first and would otherwise have started in auto there is trusted and allowed as any other session there. Which mode it works in after the plan is your choice in Claude Code's plan dialog.
- A lead started below a session whose tool list leaves out `ExitPlanMode` does not start in plan mode, since it could not present a plan there; the result of `executor_create` says so. A role of your own with `plan_first` needs that tool.
- A restart puts a session back into plan mode if the mode it last reported was plan, or if it started in plan mode and has reported no mode since. The Supervisor never starts in plan mode, at a restart either. A role of your own whose mode is plan starts in plan at every start, as before.
- Codex, Qwen Code and the other agents start as before: plan first is Claude Code's only.
- A plan that looks as if it held a credential is not shown under Reports and never leaves the session; read it in the terminal.

### Antigravity

- When `agy` is not installed, starting an Antigravity session no longer ends in "command not found". Agent MCR shows the install panel instead: `brew install --cask antigravity-cli`, which Install for me runs in a terminal you watch, Google's installer to copy, and a link to Google's install guide. An `agy` installed in `~/.local/bin` that your PATH misses gets the PATH line to add. On Windows the installer is offered to copy only.
- Antigravity sessions start in `agy`'s `auto` mode, which is also `agy`'s own default: file edits and the commands `agy` judges safe run without asking, and other commands still ask. Before, they started in `accept-edits`, which asked before every shell command.

### Qwen Code

- Qwen Code is a third agent in Live, beside Claude Code and Codex, and it is on by default. A folder's **+** menu starts it, an earlier Qwen Code conversation of the folder can be resumed there, and a session can be restarted.
- A Qwen Code session reports its state through Qwen Code's own hooks (working, idle, waiting for you), takes tasks, and reaches the other sessions through the `mcr` tools. Agent MCR passes the hooks and the tools for each launch and writes nothing into your Qwen Code settings.
- It starts with `--approval-mode auto-edit`: file edits pass, shell commands ask you. Auto-mode roots do not apply to it.
- The welcome card looks for `qwen` too. When it is missing, the card offers `brew install qwen-code` or `npm install -g @qwen-code/qwen-code@latest` (Node.js 22 or newer).
- The Usage pane of a Qwen Code session shows what it spends and what fills its context, read from its transcript like the other agents': tokens (cached input and reasoning counted as parts of input and output, never added again), the context window Qwen Code records, tool calls and the bytes each tool returned, and skills invoked.
- When Qwen Code compresses a conversation (by `/compress` or by itself near the window's end), the compaction is counted and the context figures show the size it left, estimated when Qwen Code's own count is an estimate. The index version stays 8: Qwen Code chats are indexed for the first time by this change, and Claude Code's and Codex's parsing is unchanged, so no stored history is read again.
- A Qwen Code session's subagents are listed in `session_status`, `overview` and `whoami`, read from a bounded tail of the session's own chat: each run by its id, with its name and kind. Qwen Code writes no end record to the chat, so a subagent is listed as active while its last line is less than 90 seconds old, then quiet with its last activity, never as finished; it leaves the list when its last line is older than the lookup's window (an hour). One whose lines all lie before the read tail is not listed. No subagent text is read.
- A Qwen Code session's token totals include its subagents' work, read from the telemetry records Qwen Code writes for them (cached input and reasoning are parts of the totals there too, never added again). The context figures stay the main conversation's own.
- Session access that is already on now covers Qwen Code conversations too: the same grant, no new question. Turn it off in Settings → Session access, which also deletes the index.
- `whoami`, `session_status` and `overview` carry context figures for a Qwen Code session: tokens, window, turns and rounds, with the cache lifetime assumed (one hour, as Codex's) because Qwen Code records none. `inputEquivalent` is null for it: no list-price study of its models has been made.
- Qwen Code conversations appear in Past (the Journal) with their titles, token figures and tool activity, and earlier Qwen Code conversations in the Live list show the title of the first prompt. The Session access dialog names Qwen Code beside Claude Code and Codex.
- A Qwen Code session's Documents tab shows what Qwen Code reads and writes: `QWEN.md` (in your home folder and in the project), the project's `.qwen/QWEN.local.md`, its skills, and its project memory under `~/.qwen/projects/<folder>/memory`, attributed to the project its chats name. A memory whose project cannot be told is shown nowhere. Settings, sign-in and history files are never read.
- A cockpit click places a line in a Qwen Code session's input box only when the box is proved empty from the screen (the frame at the bottom, the prompt alone or its placeholder). The session survey line on screen, or a suggestion Qwen Code draws in the box, prevents it; so do dialogs, menus and anything the harness cannot prove. A hold for your unsent line still ends at Enter or Ctrl+C.
- Known limit: a task or a message notice typed at the very start of a restarted Qwen Code session can be lost, because Qwen Code reports its start before it reads keys (MCR-303, to be fixed later). The session then gets the same "not taken" mark as for Claude Code once the wait time in Settings → Harnesses has passed: look at its terminal and send it again.
- A Qwen Code subagent's hooks no longer change the session's own state: a background subagent that finishes while Qwen Code asks you something no longer clears the "waiting for you" mark.
- Qwen Code usage and history: subagent tokens are counted when the provider gives no response id; a tool call is counted once when a record is read again; notifications are no longer shown as your prompt or used as a title; only `~/.qwen/projects/<folder>/chats/<id>.jsonl` files are read as conversations; and `.qwen/QWEN.local.md` is shown in Documents only as that file.
- Qwen Code: a subagent's permission dialog now marks the session as waiting for you, so a supervisor cannot assign a task, type into the terminal or interrupt it, and no queued task or message notice is typed into it, until the subagent goes on. The session then returns to what it was doing, and what waited goes in. Agent MCR also passes Qwen Code's `SubagentStop` and `PostToolUseFailure` hooks, so a subagent that ends after you denied its dialog, or whose tool fails, ends the wait (MCR-310). In Claude Code, the session's next turn ends the wait, as before this version. Known limit: Qwen Code sends no `SubagentStop` for a subagent that is cancelled, so after a denied dialog such a subagent holds tasks and notices until Qwen Code is restarted.
- Qwen Code: only `~/.qwen/projects/<folder>/chats/<id>.jsonl` files are offered to resume.
- Qwen Code: a subagent's permission dialog no longer discards or clears a line you began in the session's input box.
- Qwen Code: a subagent's open permission dialog still marks the session after the harness service restarts. The state file's layout number is now 2. If you go back to 0.2.3, it keeps the file aside once, as for any later layout, and when it writes the file again it leaves out the "not taken" marks, their wait time setting and the subagent dialogs; your sessions and their history are kept.
- Qwen Code: a task or a notice that goes unanswered gets the same "not taken" mark as for Claude Code (MCR-301).
- Not yet: Qwen Code as Supervisor. In the shared journal package (changed in its own repository first): a Qwen option in Past's provider filter and the assumed-cache display.
- If you chose your harnesses in Settings → Harnesses before this version, your choice is kept: turn Qwen Code on there.

## Agent MCR 0.2.3 (2026-12-04)

### Signed and notarized (macOS)

- The macOS app and its disk image are signed with an Apple Developer ID and notarized by Apple, and both carry their notarization ticket. macOS opens Agent MCR after its usual question about an app downloaded from the internet, also on a Mac that is offline; the **Open Anyway** step of the earlier previews is gone, and the cask no longer prints its Gatekeeper note.
- After the upgrade from an earlier preview to 0.2.3, macOS may ask once more whether Agent MCR may use each stored sign-in it reads (memory and Slack, if you connected them). The earlier previews asked this after every upgrade.
- The release workflow signs in the job that publishes, after the owner's approval; the job that builds the app has no certificate. The disk image is now made from the signed app, so it has no volume icon. `SHA256SUMS` is attested beside the two files.
- The Windows installer is still not code-signed.

### Starting a session without its agent

- When Claude Code or Codex is not installed, starting a session no longer ends in a pane that dies with `command not found`. The app checks for the agent before a start; a session that exits at once because its agent is missing shows the same install panel in its pane.
- The install panel shows the agent's official install line. **Install for me** runs it in a visible terminal pane, only after a click; when it succeeds, the panel checks again and offers **Start here**. **Copy commands**, the install guide and **Check again** are there too. Installers that edit your shell profile are offered for copying only.
- When the agent is installed in a known place that your PATH misses, the panel shows the line to add to your shell profile. It never writes it.
- On Windows, the check for an agent now works, through PATH and PATHEXT.

### Live

- After **Restart now**, every pane, the selection and the Back/Forward history follow the sessions that were resumed; before, they stayed on the sessions that had ended.
- A resumed conversation no longer appears a second time as an "Earlier" row under its folder.

### Agents working together

- An agent that asks a peer can wait for the answer in the same call: `ask` takes `wait` and `timeout_seconds`, and `listen` takes `reply_to`. Only a reply from the peer that was asked, to that question, ends the wait; a timeout leaves the question open.
- A delivering lead on Claude Code is no longer pre-approved for the explicit ways of pushing a tag (MCR-254). Its pre-approved `git push origin <branch>` also matched `git push origin v0.2.4`, and a pushed `v*` tag starts the release workflow. Each launch now denies these forms in the command text: a name that starts with `v` and a digit (as `v0.2.4`, `'v0.2.4'`, `"v0.2.4"`, `some-tag:v0.2.5`), `tags/v...`, `refs/tags/...`, `tag <name>`, `--tags` and `--follow-tags`. Sessions started from an earlier pinned profile get them too. Ordinary branch pushes stay pre-approved, `validator-fix` included. A branch named like `v2-redesign` or `tags/v2-notes` is pushed as `HEAD:refs/heads/<branch>`. The lead's role guide says a version tag is the owner's, like a release, on Claude Code and Codex alike. What this does not cover: git can still push tags through its own config (`push.followTags`, a `remote.<name>.push` refspec) when the command names only a branch. `git -C`, `git -c`, aliases and scripts are not pre-approved, so they prompt, or go to the auto-mode classifier under an auto-mode root. On Windows the launch leaves out the rules for double-quoted names, because cmd.exe cannot pass a `"`. Claude Code was seen to match deny rules against the parsed arguments as well, so the plain rule probably still catches a quoted name there, but native Windows enforcement is not verified. GitHub cannot tell an agent's push from the owner's, since agents use the owner's credentials (MCR-254 comment 18061), and the `release` environment gates publishing only after the run has started. A ruleset on `v*` tags is the owner's step (MCR-195).

### Fixes

- The in-app Keychain text says that macOS may ask again after an update, once for each Keychain item Agent MCR reads.

## Agent MCR 0.2.2 (2026-12-01)

### Windows installer (preview)

- Each release now also has a Windows installer, `Agent-MCR_<version>_x64-setup.exe`, for 64-bit Windows 10 (1903 or later) and Windows 11. It installs Agent MCR for the current user into `%LOCALAPPDATA%\Agent MCR`, without administrator rights, and downloads Microsoft's WebView2 Runtime when Windows does not have it.
- The installer is not code-signed: SmartScreen says "Windows protected your PC", and **More info**, then **Run anyway** starts it.
- The release workflow builds it from the tag on a GitHub-hosted Windows runner, installs and uninstalls it there silently, lists it in `SHA256SUMS` beside the disk image and attests it. Windows support is still a preview: this build has not been validated on a real Windows machine.

## Agent MCR 0.2.1 (2026-11-30)

### First run

- On a first run a welcome card replaces the background question. It shows which of Claude Code and Codex it found on this Mac, with their version numbers. Then it asks before it starts the two background processes, macOS asks whether Agent MCR may send notifications, and you choose a project folder and start your first session there. When neither agent is found, the card shows their install commands with a Copy button and **Check again**.
- To find the agents, the app runs your login shell once to learn its PATH, then each agent's `--version`, with a time limit for each. Only the version number is shown.
- After the first session, while Session access is off, the Live list shows one quiet row: "See your earlier Claude and Codex sessions and continue them here", with **Show earlier sessions…** (the Session access dialog) and **Not now**, which hides the row for good. An install that already has Session access never sees it. When the earlier sessions cannot be read for another reason, the list says so instead of showing none.
- The dialogs for the background processes and Session access are reworded.

### Upgrades

- After an upgrade, the app restarts the harness service when it runs an earlier build, once, and only when its program, LaunchAgent file and process are this app's own. Sessions keep running. When the app cannot restart it, Settings → Harnesses → Background processes says why.
- The runner, which holds the sessions' terminals, is never restarted without asking. Background processes says "The runner is version 0.2.0 and holds 3 sessions; it updates when they end", with **Restart now (restarts 3 sessions)…** (**Restart now…** when it holds none). A native dialog says what the restart does. After the restart, Claude Code and Codex sessions continue their conversations. Terminals, and conversations that cannot be found again, end, and unsaved work in them is lost.
- While the harness service restarts, a session's hooks try to reach it for up to 2 seconds, so the end of a turn is not missed.
- A runner too old for this version says to restart it in Background processes.
- While Agent MCR is a preview, macOS may ask after an upgrade whether Agent MCR may use each stored sign-in it reads: memory keeps several Keychain items and Slack its own, so it may ask more than once. While macOS asks, the memory status says so, and Settings → Memories shows a **Last problem** line: "macOS is asking whether Agent MCR may use its stored sign-in. Answer the question on screen; memory works again once you allow it." If you choose Deny, the status says that macOS did not let Agent MCR read its sign-in, and that macOS asks again the next time memory is used.

### Memory (preview)

- Memory is off until you turn on **Use memory** in Settings → Memories. While it is off, sessions get no `mcr-memory` server and Agent MCR connects to no memory service. When it is on, new and restarted sessions get the server. Turning it off while connected disconnects (the sign-in is revoked) and keeps the address; a session that is already running keeps its server, which says memory is turned off.
- You enter the memory service's address yourself: there is no built-in address any more. The address a sign-in's token is sent to is kept with the sign-in in the Keychain, never taken from a file agents can write. To use another address, disconnect first.
- The "Connect memory" card in the Live list shows only while memory is on and not connected, and asks for the address too.
- An install that signed in with 0.2.0 keeps working: its sign-in counts as on, at the address 0.2.0 used.

### Live

- A session's agent documents (CLAUDE.md, AGENTS.md, rules, memory, plans and skills of its folder) have their own **Documents** button in the session's header, beside **Changes** and **Usage**, and open in a side pane of their own. **Changes** shows the Git work tree only; in 0.2.0, Documents was a tab of Changes. A pane that was left on that tab opens Documents.

### Fixes

- On Windows, recording Claude Code's trust of a folder in `.claude.json` retries for up to a second when Windows briefly refuses the file or its lock, as it can while Claude Code writes the same file. Each try reads the file again, so another writer's change is never overwritten.

## Agent MCR 0.2.0 (2026-11-30)

### Install and background

- Homebrew: `brew install --cask lambda-house/tap/agent-mcr` (Apple silicon, macOS 26 or later), from 0.2.0 on. A tag on main builds the disk image without write access; after the owner approves it in the GitHub environment `release`, it is published as a GitHub pre-release with `SHA256SUMS` and a provenance attestation, and the cask is updated. `brew uninstall --zap` also removes the background items' files, the settings and Agent MCR's session index and state; the agents' own transcripts stay.
- The app asks before it installs and starts its two background processes (the runner and the harness service), in a native dialog that says what they do. Until then nothing is installed, and no agent or outside supervisor can start them.
- **Background processes** in Settings → Harnesses (**Manage…**) shows both processes, since when they run and their LaunchAgent files, with **Stop everything** (ends every session and both processes; nothing restarts them until you allow it) and **Remove background items** (also deletes the LaunchAgent files); session history and settings stay. `agent-mcr --stop-background [--uninstall]` does the same from a terminal. Quit from the menu or with Cmd-Q says how many sessions keep running and offers **Quit and Stop Them**; quitting from the Dock does not ask.

### Sessions and Live

- One top bar, which is the title bar on macOS, switches between the views Live, Past and Integrations. Live is a layout of panes: split, swap and close them, or pick one pane, two columns or a 2×2 grid; each pane shows a session or a panel, and the panes come back at the next launch. A terminal no pane shows stops parsing its output and catches up when it is shown again.
- The command panel (Shift-Cmd-P) finds sessions by folder, with a preview, and the views. Back and Forward (Cmd-[ and Cmd-]) step through the sessions you looked at.
- The Live list: hide a folder; removed and temporary folders go to Hidden folders by themselves (Settings → Harnesses); ended sessions leave the list, and Settings → Harnesses forgets them; an executor working in a folder below its lead's is listed under its lead.
- In a terminal, `mcr:<id>` is an underlined link to that session, and an http(s) address opens in your browser, after a question when it may not go where it looks. **Copy as task** (right click or Shift-Cmd-C on a selection) puts the passage and your instruction on the clipboard.
- A folder's "+" menu also starts a plain Terminal, and Settings → Harnesses → **Supervisor** chooses the harness of the next Supervisor (Claude Code by default).
- Nothing is typed into a session (a task, a peer's notice) while you have an unsent line in its input box, and its row says what waits for it.
- Settings → Harnesses offers Antigravity, OpenCode and Pi as optional terminals without state tracking, and **Use Codex hooks**, which reports a Codex session's state from Codex's own hooks; all are off by default. A Codex session at an approval prompt shows as waiting, and tells you when another Codex conversation is opened in its terminal.
- An optional `auto-mode.json` in the config folder (`{"roots": ["~/work"]}`) starts Claude sessions below those folders in auto mode; on macOS, Codex sessions there may also use Unix sockets, build caches and, with the macOS firewall on, local ports, once a launch check passes.

### Past and documents

- Search is now **Past** (the journal): it draws a found session like a Live row and opens its details beside the list (Cmd-click for another one). Its User memories are in Settings → Memories, and Agent access in Settings → Session access.
- **Changes** beside a session's terminal: **Git** reads its work tree (branch, commits ahead, uncommitted files, diffs; lines shaped like credentials are hidden) and changes nothing; **Documents** shows the CLAUDE.md, AGENTS.md, rules, memory, plans and skills of its folder and the agents' own, read only, once you allow it.
- The main window has no Documents surface any more: the list of every folder's agent documents, document tabs, the table of contents, find and editing (Edit Document, Save, Export) are gone. Read a session's documents in Changes → Documents, read only.

### Supervision

- A **Cockpit** panel over the Supervisor's terminal lists what waits for you (prompts, unsent lines, reports, questions a session asks with choices) and the tracks sessions publish. A click places an answer in a session's input box unsent, copies a command or opens a checked link; it never sends or runs anything.
- Sessions can start executors, also in a Git worktree that the harness makes and removes when it is clean, give them tasks, register waits and post status reports, which the Reports panel shows. **New executor** in a row's menu is a preview. The Board view is gone: Reports and the Bulletin board are panels that open in a Live pane.
- A folder's "+" menu starts sessions from agent profiles (role, model, permission mode, tool limits), on a fresh install too; `{"supervision": false}` in `previews.json` in the config folder hides them. `lead@claude-opus` pushes to origin (main included) and merges pull requests without asking, as its tooltip says; `lead@codex` asks first.

### Memory and Slack (previews)

- **Memory for agents** (Settings, Preview, off until you sign in): signs in to the team's memory service at `mcp.memory.teob.cc`, an address fixed in this version. Every Claude and Codex session gets the MCP server `mcr-memory`, which says memory is not connected until you sign in. The Live list offers the sign-in only when an earlier one has lapsed or is under way.
- **Integrations** (Preview) connects a Slack app: messages from senders you allow reach a session's inbox as data, and a post goes out only once it is approved, by you or by a channel's policy.

## Agent MCR 0.1.1 (2026-11-17)

- A session pointer (copied, or dragged into a terminal) is `mcr:<id> '<name>'`: the name is in single quotes and loses quotes, `$`, backticks, backslashes and control characters, so a name set by an agent cannot run a command when the pointer lands in a shell.
- A session name chosen by the Supervisor and the text of bulletin notes lose control characters.

## Agent MCR 0.1.0 (2026-11-17)

- Agent MCR has its own identity: app name, bundle id `cc.lambdahouse.agent-mcr`, binary `agent-mcr` and config folder `agent-mcr`.
- Opens on Sessions. It doesn't register as the handler for Markdown files and doesn't offer updates. Builds are published as GitHub pre-releases, not signed with a Developer ID and not notarized.
- macOS only.
