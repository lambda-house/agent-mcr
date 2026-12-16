# Runner

## What it does

- `agent-mcr --runner` (`runner.rs`) owns the agents' terminals, 4 MB of scrollback per session and the exit codes, on `runner.sock` in the config folder. It runs outside the app's process tree, so agents outlive the app.
- It holds no policy, MCP or SQLite, because its crash or restart ends every hosted session: keep it small and change it rarely. Policy is the service's (`--harness`, [harness-service.md](harness-service.md)).
- `harness_commands.rs` is the app's side; `TerminalPane.tsx` draws ([tools.md](tools.md), "Terminals"). The person's consent: [consent.md](consent.md).

## Background units, the runner and its protocol

### The unit and its gate

- `may_manage` is the one gate to query, install, start, replace or remove a background unit. It is false in every test and for any folder but the app's own config folder. On 17 Nov 2026 a test that opened a `Harness` in a temporary folder took the installed units for consent, rewrote the live runner's LaunchAgent to a test binary and ended every hosted session. Never weaken it, and add no path to `launchctl` that doesn't pass it.
- `start` never re-registers a label that launchd is running: another build's runner may hold sessions of its own.
- On Windows and Linux the unit is a detached process, not a service.

### The protocol

- Change `PROTOCOL` only additively: the app speaks N−1, and a new runner goes live only when the owner restarts it, which ends every session. So each newer field can be absent (`from`, `replay`, `inputMark`, `viewInputs`); don't ask for a restart because of one.
- `write` with `ifViewInputs` or `ifInputMark` is refused (`INPUT_MOVED`) when input came since. An older runner ignores both and types, so send one only where the `list` row has its value. Without the count (`keys_so_far`: `None`) only the app's word (`Draft`) guards the line (MCR-170). Why: [typing-holds.md](typing-holds.md).
- The webview only picks a profile id and a folder the app granted (one it opened, a session's, or home); the command line is built in Rust.
- Every JSON line made from a `Value` goes out through `ipc::write_line` (MCR-337). Never `writeln!(stream, "{value}")`: `Display` writes each piece with its own system call, which was nearly all of the live runner's busy time.

### Ends and open files (MCR-151)

- An ended session gives back its terminal at the exit, not at `forget`, even while a job it left behind holds the terminal open (`Drained`, at most `EXIT_DRAIN`).
- On Unix the writer is the runner's own descriptor, not portable-pty's, whose destructor waits to write a newline and EOF into the terminal. The master is non-blocking and `type_in` gives up at the exit, so a full input queue that nobody reads can't hold the end.
- `type_in`'s last look at `Session.ended` and its write happen under that marker's lock, so no byte is typed once the end is published.
- On Windows the writer is dropped before the master: before Windows 11 24H2, `ClosePseudoConsole` can wait for good while the synchronous writer is open.
- The runner and the service raise their limit on open files (`note_open_files`): a live session takes three pty descriptors, each view three sockets, and launchd starts both with 256.
- A view leaves `Output.views` on every way out of `attach` (`Leave`), and a quiet session looks for a gone client every `VIEW_LOOK`. Otherwise each detached view kept a thread and a socket.

### Output to the web view

- A frame is never shorter than `FRAME_MIN` (1,024 bytes; `frame`, and `unframe` in `utils/harness.ts`). Tauri sends a shorter channel message as JavaScript source that the web view compiles, and that garbage was most of its weight under load (MCR-139).
- `replay` is taken under the lock that fixes `from`, so later output is never counted as replay. It feeds only the attach counts of the Usage pane.
- Known limit: when a stream breaks, the pane shows "The session ended."; only a later attach resumes (MCR-366).

### Keys on their way in

- `terminal_input` writes the key and returns. Never put a blocking call to the service into it: one worker thread (`Told`) tells the service, and its failure is no terminal error.
- The same command is the only witness of the person's unsent line (`Draft`, MCR-85), because the service never sees a key. It errs towards unsent. Escape doesn't end a line: pressed twice it empties the box in Claude Code only.

### A screen that could not be read (MCR-362)

A `snapshot` announces its length, and `runner::snapshot` returns exactly that many bytes or an error. A screen cut short can show an empty input box where the operator has a line (MCR-85), or a prompt where a question was drawn after it.

**Rules**
- An unread screen isn't a screen without a prompt. On a failed read nothing is typed, no hold is cleared and no output time is recorded, except by `look` (below). The readers that decide typing answer `None` (`at_prompt`, `new_conversation_on_screen`, `own_conversation_shown`) or "not found" (`input_box`, `empty_box`).
- `pump` and `nudge` then do nothing on that tick, also no mark. Their marks after 15 s need a whole screen that doesn't show the prompt or doesn't prove the conversation.
- A failed read spends `check_drafts`' rate stamp: that bounds the retries and errs towards holding.
- A task for a program that isn't an agent fails when its screen can't be read, since the screen says whether it takes a bracketed paste (rejected: typing it without).
- `look` makes at most one read of a session per `LOOK_AGAIN_MS`: the check and the stamp (`look_tried`) are one step, as the timer and the title watcher run on their own threads. A title that asks raises its mark even when the screen can't be read: the title is the evidence.
- Accepted (ruling 18558): after new output but no whole read, `look` takes back a mark found on the screen and records the output time. That can end a hold (`answered`; not Claude Code's): one key up to `ANSWER_LEAD_MS` before the mark (`DraftWord::One`), or any from then on by an earlier app's word (`Old`). Rejected: keeping the mark, which let text in over a person's line between two threads' looks.

**Known limits**
- The operator isn't told that a screen can't be read (MCR-376).
- Two reads can still overlap: after a runner list from before the session started, and when one read stays open past `LOOK_AGAIN_MS` (MCR-383). Each costs one request and no write.
- A mark set from the title keeps its generic words for good after two failed reads (accepted: it is text only).
- Four places still take a failed read for "nothing on the screen", and none of them types (MCR-369): the guessed mark in `stalled`, `idle` after a failed proof at the write, the words of the cockpit's refusal, and a mark that a title takes back after a restart without a read.

## Socket callers (`peer.rs`)

**Rules**
- Identity comes from the kernel only: the peer's process, its program file and its parent chain. Never trust an id a caller sends. These checks fail closed and are no wall between programs of the same user; don't describe them as one.
- The runner answers anything but `hello` only to this program outside every live session (`Runner::trusts`): typing into a terminal answers its prompts, and `spawn` runs a command outside every sandbox.
- The service answers everybody `hello` and `stats` (numbers only). A `hook` counts for the session its process descends from (`Harness::who`). `supervise` is for the Supervisor's session, and for outside callers only while the operator allows it (`Store.outside_supervisors`, set after a native dialog). Every other request but the agents' own tools needs this program outside all sessions.
- `terminal_write` is never pre-approved (MCR-76): only a hosted Supervisor whose agent asks the operator at each call may use it (`Adapter::asks_before_terminal_write`), over MCP, never through the CLI and never as an outside agent (`allows_terminal_write`). A caller that would be refused doesn't see the tool listed (`without_terminal_write`, the owner's decision of 18 Nov 2026).
- Keep any new tool that can run a command out of the Supervisor's pre-approved list. Its tasks are refused for shell sessions, because there a task is a command.
- What `deliver` types passes `plain_prompt` (no leading `!`, `#` or `/`). The inbox notice carries no sender name, because a session titles itself.

**Command lines and files**
- Agents start through the login shell, so that they see the operator's `PATH` and keys. A shell that isn't POSIX (fish) is replaced by `/bin/zsh` (`login_argv`).
- On Windows the agent's line goes to `cmd.exe` in `AMCR_LAUNCH`, and characters that `cmd.exe` would read are refused (`unsupported_cmd_char`). A free-text first task is typed once the agent is ready, instead of passed as an argument.
- Sockets, state and logs are the user's alone: 0600 on Unix; on Windows `ipc::private_dir` requires a protected DACL, below `%LOCALAPPDATA%\agent-mcr`.

## Program status (`program.rs`, OSC 7501)

What a program says of itself in its output (MCR-115): OSC 7501 (spec rev 0.4), OSC 133 prompt marks, OSC 9;4 progress. The runner parses and keeps it, so a change is live only after a runner restart.

**Rules**
- Any output can print these sequences, also a file shown in the terminal. Nothing may take them for the agent's or the owner's word: they set no state, attention, draft or `operator_sent`, and type nothing. They stay in the runner's memory, never in a store, message, report or log.
- The app shows them as the program's word (`programHint`, `ProgramLine`), in plain weight, because bold is a session's name and a program may call itself Supervisor. Where the hooks' state disagrees, the report is struck through and the state stays.
- A feature query gets the fixed `QUERY_REPLY` only while the operator turned that on (off by default, a native dialog), only in a plain terminal of a profile this build knows, and never while a line is `held` (`answers_program_query`). An agent's screen never asks: an answer there would stay in its input box and go out with the next Enter. Ask `agents::plain_terminal`, not `!is_agent`, which lets Pi, OpenCode and Antigravity through.
- The answer takes the writer's lock with `try_lock` and gives up when someone writes, because it runs on the thread that reads the runner's events.

**Not built**
- The hint on the supervisor's tools (with MCR-113).
- OSC 133 as an idle signal for tasks: output would then decide when the harness types.
