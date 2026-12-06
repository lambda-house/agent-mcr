# Perf demo: the bench of performance round 2

MCR-331, lane F of the epic MCR-329. An isolated Agent MCR (its own home folder,
store, sockets, runner, service and, in window mode, window) with a store at
its caps and N stand-in agents that load the harness the way hosted agents do.
A sampler writes a CSV row every 5 seconds. Nothing here touches the live app,
its service or runner, launchd, the Keychain, Slack or memory, and nothing
opens a TCP or UDP socket.

| File | What it does |
| --- | --- |
| `run.sh` | Checks that the Mac is free (`check`), builds the demo program once (`build`, `build --debug`), starts a run (`services`, `window`), changes its load (`mode`), stops it (`stop`). Also the task driver (`_drive`, started by itself). |
| `perf-agent.sh` | The stand-in put on the demo's PATH as `claude`. No model, no account. |
| `seed-store.mjs` | Writes the store at its caps before the service starts. |
| `sample.sh` | The sampler: one CSV row per interval about the demo's own processes. |

## Before a run: one run per operator go, on a free Mac

The dry runs of 6 Dec 2026 ran beside seven builds and about 40 agent sessions
and loaded the Mac with the rest (MCR-348). So:

- **One run per operator go.** The operator gives the go for each run. An executor never starts a run by itself, nor a second one after a run: it reports the results and waits.
- **The Mac is reserved on the bulletin** for the time of the run: no executor of any lead builds or tests meanwhile. Post the note before the run and take it down after.
- **A free Mac.** `run.sh check` prints the readings and the verdict and starts nothing (exit 0 free, 1 not). `services` and `window` run the same check first, before the demo home is touched, and refuse on a busy Mac; the watch aborts a run when the Mac stops being free.
- **No build in a run.** The programs are built once with `build`; a run refuses a program older than any file of `src-tauri/src`, `src`, `packages`, `Cargo.toml`, `Cargo.lock` or the Tauri config.

The limits, as variables at the top of `run.sh` (not yet accepted by the
operator; change them there):

| Variable | Value | What |
| --- | --- | --- |
| `MAX_LOAD1` | 8 | 1-minute load average above it: not free |
| `MAX_SWAP_PCT` | 50 | swap in use above this share: not free |
| `BUSY_PROGRAMS` | `cargo rustc` | a process of one of these names: not free |
| `BUSY_NODE_ARGS` | `vitest` | a node process with this in its arguments: not free |
| `DEBUG_MAX_AGENTS`, `DEBUG_MAX_MINUTES` | 5, 2 | `--debug` is a smoke run only; 25 agents take the release program |
| `DRIVER_PARALLEL` | 4 | `task_assign` programs the driver runs at once |
| `WRITE_BUDGET_GB_PER_10_MIN` | 8 | default `--write-budget-gb`, scaled with `--minutes`: the run aborts when the state file's written bytes pass it (1 GB = 10^9 bytes) |

## Running it

Building the release program is the owner's word "build":

```bash
scripts/perf-demo/run.sh build          # npm run build, then cargo build --release into src-tauri/target/perf-demo
scripts/perf-demo/run.sh build --debug  # the same, debug profile: the program of a smoke run
```

It builds into `src-tauri/target/perf-demo`, never `src-tauri/target/release`
(in the main checkout that holds the live app's bundle), with its own app
identifier (`cc.lambdahouse.agent-mcr.perfdemo`), a fixed 1400×900 window that
cannot be resized, and the title "PERF DEMO - separate home, not your live app".

```bash
scripts/perf-demo/run.sh services                  # 25 agents, 10 minutes, busy: for the service lanes
scripts/perf-demo/run.sh services --idle-after 5   # busy, then idle for the rest
scripts/perf-demo/run.sh window                    # 25 agents, 60 minutes, with the demo window
scripts/perf-demo/run.sh check                     # is the Mac free? Starts nothing
scripts/perf-demo/run.sh services --debug --agents 5 --minutes 2   # a smoke run with the debug program
scripts/perf-demo/run.sh mode idle                 # from another terminal, while a run goes on
scripts/perf-demo/run.sh stop                      # stop everything a run left (a run stops itself at its end)
```

Options: `--agents N` (1 to 40; default 25), `--minutes M` (default 10 for
`services`, 60 for `window`), `--load busy|idle` (default busy),
`--idle-after M`, `--write-budget-gb N` (default 8 per 10 minutes), `--debug`
(services only, at most 5 agents and 2 minutes).

Environment: `PERF_DEMO_HOME` (default `/tmp/mcr-perf-demo`), `PERF_DEMO_RESULTS`
(default `/tmp/mcr-perf-demo-results/<date-time>-<mode>`).

A run, in order:

1. Refuses in CI and off macOS; checks the demo home as cockpit-demo does (absolute, outside your home, not holding it); refuses a program that is missing or older than the sources, and a Mac that is not free.
2. Prints the write budget, notes the live runners and their start times (`ps -o lstart`).
3. Wipes the demo home, but only one this script made (it holds `.mcr-perf-demo-home`), and seeds the store (`seed-store.mjs`).
4. Starts the runner and the service through `scripts/cockpit-demo/run.sh services`, with `COCKPIT_DEMO_PROGRAM` (the release program, or with `--debug` the debug one: cockpit-demo then builds nothing) and `COCKPIT_DEMO_AGENT` (`perf-agent.sh`). Its guards apply unchanged: `env -i`, the home folder, `Library/LaunchAgents` a regular file, `background.state` `stopped`.
5. Fails if the service reports a store notice: a line in `harness.out`, a `harness-state.unread-*` file or a `notice` in the store. That means the seed no longer matches the store format; fix `seed-store.mjs` rather than measure a smaller store.
6. Window mode: `caffeinate -d -i` for the run, aborts if the screen is locked, opens the window through cockpit-demo's `open`, and notes the WebKit WebContent and GPU processes that appeared with it (one of each, or it aborts).
7. Starts N sessions with `--supervisor-tool session_create` (profile `claude`, folder `<home>/work`, names `perf 01`…), as an outside supervisor; the seed sets `outside_supervisors`.
8. Starts the driver and the sampler, both under `env -i` (neither inherits the terminal's `AGENT_MCR_HARNESS`), then checks every 15 seconds until the time is up: the demo's processes, the stand-ins, a store notice, a free Mac, the write budget and, in window mode, round 1's rules.
9. Stops everything it started, copies `harness.out`, `runner.out` and `app.out` into the results, prints means and maxima, and fails if a live runner's pid or start time changed.

Do not edit `run.sh` or `sample.sh` while a run goes on: bash reads a script
as it runs it, and an edit breaks the running copy (its cleanup still runs).

Stopping is by pid file, and only a pid whose command is still the demo's
program (or this bench's script for this home) is killed; the stand-ins are
matched by their command line, which holds the demo home's `bin/claude`. It
never calls `--stop-background`: that path asks launchd about the app's label
(`launchctl print`), which belongs to the user and not to a home folder.

## The load

**The store** (`seed-store.mjs`): 500 tasks, 2,000 messages, 500 reports and 60
ended sessions, about 4.9 MB, as the owner's store was on 6 Dec 2026 (5.3 MB).
The caps and `STORE_SCHEMA` are read from `src-tauri/src/harness.rs`. The text is
word salad from a fixed list; the same `--seed` gives the same store.

**The stand-ins** (`perf-agent.sh`), at the rates in `<home>/perf.conf`, read again every second:

| Rate | Default | What |
| --- | --- | --- |
| `redraw_hz` | 10 | spinner, status line and input box repainted during a turn |
| `line_every` | 1.5 s | a transcript line in the terminal |
| `burst_every`, `burst_lines` | 40 s, 60 | a burst of tool output |
| `tool_every` | 6 s | a `PostToolUse` hook |
| `transcript_every` | 1.5 s | an assistant record in its transcript file (`<home>/.claude/projects/…/<session id>.jsonl`), with token figures |
| `status_every` | 45 s | `set_status` |
| `inbox_every` | 30 s | `read_inbox` |
| `message_every` | 60 s | `send_message` to a peer (busy mode only) |
| `turn_seconds` | 90 | a task's turn lasts 0.5 to 1.5 times this |

A stand-in starts with `SessionStart` and waits at an empty input box (the
frame Claude Code draws, so the service's screen checks see an empty box). A
line typed into it starts a turn (`UserPromptSubmit`); the turn ends with
`Stop` and a last message. An inbox notice gets a short turn that reads the
inbox. Hooks go through `--harness-hook`, tools through `--harness-tool`, one
process per call; a real Claude Code keeps one MCP bridge open instead, so
the tool calls here cost the service a connection and an `initialize` more
than they would.

**The driver** (`run.sh _drive`, every 5 s while the load is busy): one
`session_list`, then `task_assign` of a task of about 2 kB to every stand-in
that is idle with no open task, at most `DRIVER_PARALLEL` (4) at a time (one
call can take seconds), and the next cycle after the last of them returned. So in busy mode the stand-ins are mostly in a
turn; in idle mode nobody assigns, sends or draws, and a turn that runs ends.
Each cycle writes a line to `<home>/driver.out`: how long `session_list` and
the assigns took, and how many went out. A service that answers slowly shows
there first, as fewer tasks and gaps between cycles.

## The CSV

`samples.csv` in the results folder, one row every 5 s:

| Column | What |
| --- | --- |
| `time`, `elapsed_s` | clock time; seconds since the sampler started |
| `front` | the app in front (`lsappinfo front`) |
| `<p>_pid`, `<p>_cpu_pct`, `<p>_cpu_s`, `<p>_footprint_mb` | for `service`, `runner`, `app`, `webcontent`, `gpu`: CPU over the row's interval (100 = one core) and in all, from `ps -o time=`; `footprint` total. Empty when the process is not there (no window in services mode) |
| `webcontent_malloc_mb`, `webcontent_graphics_mb`, `gpu_graphics_mb` | `footprint`'s WebKit Malloc and graphics categories |
| `agents`, `agents_cpu_pct` | stand-ins running, and their CPU together |
| `state_writes`, `state_writes_interval`, `state_written_mb`, `state_size_mb` | writes of `harness-state.json` seen since the start and in this interval, their bytes, the file's size now |
| `page_hidden`, `page_switches` | the page's own readings: empty until MCR-338 adds `page-reading.sh` (see below) |
| `stats` | how many numbers the service's `stats` op (MCR-330) returned; empty when the service has no such op |

`samples-stats.csv` holds those numbers as `time,key,value`, one row per
number, with the keys flattened (`store.writes`, …).

State-file writes are seen by polling the file every 50 ms: every write is a
new file renamed over the old one, so a new inode is a write. Two writes within
50 ms count as one, so with a busy service `state_writes` is a lower bound;
the `stats` counters, where present, are exact.

## Window mode, and round 1's pitfalls

Round 1 (MCR-139, 23–24 Nov 2026) lost runs to these; the window mode aborts on them:

- **A locked screen.** WebKit stops rendering and the numbers mean nothing. `caffeinate -d -i` keeps the display on; the run aborts on `IOConsoleLocked` or `CGSSessionScreenIsLocked`.
- **A covered window.** A covered or background window is throttled by macOS and WebKit. The run aborts when the demo window is not the app in front. Leave the Mac alone for the whole run (60 minutes by default).
- **A hidden page.** `document.hidden` pages are throttled. The page reports it only with MCR-338's driver; until then a covered window is caught by the front-app check alone.
- **Both windows side by side.** Comparing two builds at once (baseline and fix) needs both uncovered and the same size; with only one in front the other is throttled. This bench runs one demo at a time: run the two builds one after the other with the same options.
- **A stalled driver.** Round 1's page driver switched the shown session every 15 s; if it stopped, the web view was idle and its memory flat for the wrong reason. Session switching and this check arrive with MCR-338.

The seam for MCR-338: `sample.sh` runs `scripts/perf-demo/page-reading.sh <demo home>`
when it exists and expects one line `hidden,switches` (1 or 0; a count). It fills
`page_hidden` and `page_switches`, and `run.sh` window mode then aborts on a
hidden page, and when `page_switches` has not grown for 150 s.

The demo window's WebKit data (`~/Library/WebKit/…` under the demo program's
name or identifier) is in your own Library, not in the demo home: WebKit takes
the home folder from the user database. Remove it after a window run if you
want the next one to start clean (not verified for this bench: round 1 found it
at `~/Library/WebKit/<program name>`).

## Not done here

- Session switching in the window and the page's own readings: MCR-338.
- The runner is sampled for CPU and footprint only; attributing its time is MCR-337.
