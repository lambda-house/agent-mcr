# Perf demo: the bench of performance round 2

MCR-331, lane F of the epic MCR-329. An isolated Agent MCR (its own home folder,
store, sockets, runner, service and, in window mode, window) with a store at
its caps and N stand-in agents that load the harness the way hosted agents do.
A sampler writes a CSV row every 5 seconds.

What keeps it apart from the live app is described below, guard by guard. It
is meant to touch nothing of the live app, its service or runner, launchd, the
Keychain, Slack or memory, and to open no TCP or UDP socket. **No run has
verified that for the code as it is now** (see "Not verified" at the end): the
dry runs of 6 Dec 2026 ran an earlier version (MCR-348).

| File | What it does |
| --- | --- |
| `run.sh` | Checks that the Mac is free (`check`), builds the demo program once (`build`, `build --debug`), starts a run (`services`, `window`), changes its load (`mode`), stops what a run left (`stop`). Also the task driver (`_drive`, started by a run). |
| `lib.sh` | The pure parts: parsers of the load, swap, process, disk and footprint readings, the home, marker and process checks, the budget arithmetic. No side effect. |
| `selftest.sh` | Feeds `lib.sh` fake readings, denied and garbage ones included, and starts nothing (`run.sh selftest`). |
| `perf-agent.sh` | The stand-in put on the demo's PATH as `claude`. No model, no account. |
| `seed-store.mjs` | Writes the store at its caps before the service starts. |
| `sample.sh` | The sampler: one CSV row per interval about the demo's own processes. |

## Before a run: one run per operator go, on a free Mac

The dry runs of 6 Dec 2026 ran beside seven builds and about 40 agent sessions
and loaded the Mac with the rest (MCR-348). So:

- **One run per operator go.** The operator gives the go for each run. An executor never starts a run by itself, nor a second one after a run: it reports the results and waits.
- **The Mac is reserved on the bulletin** for the time of the run: no executor of any lead builds or tests meanwhile. Post the note before the run and take it down after.
- **A free Mac.** `run.sh check` prints the readings and the verdict and starts nothing (exit 0 free, 1 not). A reading that cannot be taken (a denied `sysctl`, a failed or empty process list, no disk counter) counts as **not free**, with the reason printed. `services` and `window` run the same check before anything else and refuse on a busy Mac.
- **No build in a run.** The programs are built once with `build` (offline, `--locked`); a run refuses a program older than any build input (`src-tauri/src`, `build.rs`, `Cargo.toml`, `Cargo.lock`, the Tauri config, `capabilities`, `icons`, `src`, `packages`, `index.html`, `package.json`, `package-lock.json`, `vite.config.ts`, `tsconfig*.json`), and refuses when that comparison fails.
- **An old demo home is refused.** A home made by an earlier version of this script (before review 18396) has a marker that binds nothing; `/tmp/mcr-perf-demo` from the 6 Dec dry runs is one. Remove it by hand, after checking that nothing of it runs.

The limits, in `lib.sh` (not yet accepted by the operator; change them there,
the environment cannot):

| Variable | Value | What |
| --- | --- | --- |
| `PD_MAX_LOAD1` | 8 | 1-minute load average above it: not free |
| `PD_MAX_SWAP_PCT` | 50 | swap in use above this share, compared unrounded: not free |
| `PD_BUSY_PROGRAMS` | `cargo rustc` | a process of one of these names: not free. Also any process whose command is Vitest's (`node …/vitest.mjs`, `vitest`, a worker titled `vitest 1` or `node (vitest 1)`) |
| `PD_DEBUG_MAX_AGENTS`, `PD_DEBUG_MAX_MINUTES` | 5, 2 | `--debug` is a smoke run only; 25 agents take the release program |
| `PD_DRIVER_PARALLEL` | 4 | `task_assign` programs the driver runs at once, enforced in the driver whatever it is asked |
| `PD_WRITE_BUDGET_GB_PER_10_MIN` | 8 | default `--write-budget-gb`, scaled with `--minutes` (1 GB = 10^9 bytes) |
| `PD_SETUP_MAX_S` | 180 | the run's deadline is the lock's time plus this plus `--minutes` |
| `PD_CLI_TIMEOUT_S` | 60 | one call of the demo program's CLI (`session_create`, `session_list`, `task_assign`) |

## Running it

Building the release program is the owner's word "build":

```bash
scripts/perf-demo/run.sh build          # npm run build, then cargo build --release --locked --offline into src-tauri/target/perf-demo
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
scripts/perf-demo/run.sh selftest                  # the pure checks against fake readings. Starts nothing
scripts/perf-demo/run.sh services --debug --agents 5 --minutes 2   # a smoke run with the debug program
scripts/perf-demo/run.sh mode idle                 # from another terminal, while a run goes on
scripts/perf-demo/run.sh stop                      # stop what a run left (a run stops itself at its end)
```

Options: `--agents N` (1 to 40; default 25), `--minutes M` (1 or more; default
10 for `services`, 60 for `window`), `--load busy|idle` (default busy),
`--idle-after M`, `--write-budget-gb N` (default 8 per 10 minutes), `--debug`
(services only, at most 5 agents and 2 minutes).

Environment: `PERF_DEMO_HOME` (default `/tmp/mcr-perf-demo`) and
`PERF_DEMO_RESULTS` (default `/tmp/mcr-perf-demo-results/<date-time>-<mode>`):
letters, digits, `/`, `_` and `-` only. The home's parent folder must exist;
the results folder must not (a run never appends to an earlier run's files),
and must be outside the demo home and outside your `Library`.

A run, in order:

1. Refuses in CI and off macOS. Checks the demo home on its physical path, without creating anything: the parent exists, the home is no symbolic link, is yours if it exists, is outside your home and does not hold it, is not in a system folder. Refuses a program that is missing or older than the build inputs, and a Mac that is not free.
2. Takes the lock (`.<home name>.lock` beside the home; one lifecycle command at a time; a lock left by a run that died is removed by hand), notes the live runners and their start times (`ps -o lstart`) and reads the disk's write counter, all before the home is touched; a reading that fails refuses the run. Prints the write budget and the deadline.
3. Starts the **watchdog**: every 5 s, from here to the end of the cleanup, the free-Mac limits, the disk budget and the deadline. On a breach it writes the reason and stops the run; during the cleanup it only records (`watchdog.log`).
4. Wipes the old home, but only one whose marker binds that very folder (its physical path, device and inode, owner and run token) and only once nothing of it runs: what the last run recorded is stopped, and any other process of the home's program refuses the wipe. Makes the home new, writes the marker and the run's start time.
5. Seeds the store (`seed-store.mjs`, clean environment) and checks its counts against what the seed said.
6. Starts the runner and the service through `scripts/cockpit-demo/run.sh services`, in a clean environment, with `COCKPIT_DEMO_PROGRAM` and `COCKPIT_DEMO_AGENT` (`perf-agent.sh`). Its guards apply unchanged: `env -i`, the home folder, `Library/LaunchAgents` a regular file, `background.state` `stopped`. The home is new, so cockpit-demo's `--stop-background` branch is not reached. Records the runner and the service (pid, start time, exact command), and only if they started during this run.
7. Fails on a store notice (a line in `harness.out`, a `harness-state.unread-*` file, a `notice` in the store, or a store that cannot be read) and when the store's counts differ from the seed's. Fails when the demo's memory or Slack state is on.
8. Pins the stand-in: writes login files in the demo home that put its `bin` first again, then asks the account's login shell (`-l -i -c`, as the harness starts an agent) which `claude` it would run, and refuses anything but the stand-in, before any session starts.
9. Window mode: `caffeinate -d -i -w <run>` (recorded), aborts if the screen is locked or its state cannot be read, opens the window through cockpit-demo's `open`, and notes the WebKit WebContent and GPU processes that appeared with it (one of each, or it aborts).
10. Starts N sessions with `--supervisor-tool session_create` (profile `claude`, folder `<home>/work`, names `perf 01`…), each call clean and limited to 60 s, as an outside supervisor; the seed sets `outside_supervisors`.
11. Starts the driver and the sampler, clean, and records them by their exact command. Then checks every 15 seconds until the time is up: the recorded processes (service, runner, driver, sampler, watchdog), the stand-ins, the store, memory and Slack off and, in window mode, round 1's rules.
12. Stops everything it started, copies the logs into the results, prints means and maxima, and fails if a live runner's pid or start time changed, if the process list could not be read for that comparison, if not everything stopped, or if the disk writes ended above the budget.

Do not edit `run.sh`, `lib.sh` or `sample.sh` while a run goes on: bash reads a
script as it runs it, and an edit breaks the running copy (its cleanup still runs).

**Stopping.** A process is stopped only when it is provably this run's: either
recorded when the run started it (pid, start time and exact command, all still
the same; a reused pid is not), or running the demo home's own program or
stand-in (`<home>/agent-mcr-demo`, `/usr/bin/perl -x <home>/bin/claude`,
compared as text, never as a pattern) and started after the run began. TERM,
then KILL after 3 s; a record is removed only once its process is gone, and
what does not stop is named and fails the run. Only the known record and pid
files are removed. It never calls `--stop-background`: that path asks launchd
about the app's label (`launchctl print`), which belongs to the user and not to
a home folder. `run.sh stop` takes the lock, so it refuses while a run goes on:
stop a run with Ctrl-C in its terminal or `kill -INT <pid>`; its cleanup runs.

**The write budget** counts the bytes written to every disk of the Mac, by
anything, from before the demo home is touched to the end of the cleanup
(`ioreg`'s `Bytes (Write)` of each block storage driver). It is an upper bound
of what the demo writes, so it can abort early on a Mac that writes for other
reasons, never late; a counter that cannot be read, or that went back, counts
as over. The sampler's state-file columns are a lower bound and measure only.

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
that is idle with no open task, at most `PD_DRIVER_PARALLEL` (4) at a time (one
call can take seconds), and the next cycle after the last of them returned. So
in busy mode the stand-ins are mostly in a turn; in idle mode nobody assigns,
sends or draws, and a turn that runs ends. Each cycle writes a line to
`<home>/driver.out`: how long `session_list` and the assigns took, and how many
went out. A service that answers slowly shows there first, as fewer tasks and
gaps between cycles. The driver checks itself: it runs only with the run's
token and without `AGENT_MCR_HARNESS`, one per run (`driver.lock` in the home),
caps its groups at 4 whatever it is asked, and calls the program clean with a
time limit. The run aborts when the driver is gone.

**The stand-in** refuses to start outside a perf demo home: `HOME` must hold
run.sh's marker, `COCKPIT_DEMO_BIN` must be that home's own program, and
`AGENT_MCR_HARNESS`, when set, that home's socket. It asks for peers with an
argument list, not a shell line.

## The CSV

`samples.csv` in the results folder, one row every 5 s. **An empty cell is a
reading that could not be taken, never a measured zero.**

| Column | What |
| --- | --- |
| `time`, `elapsed_s` | clock time; seconds since the sampler started |
| `front` | the app in front (`lsappinfo front`) |
| `<p>_pid`, `<p>_cpu_pct`, `<p>_cpu_s`, `<p>_footprint_mb` | for `service`, `runner`, `app`, `webcontent`, `gpu`, each while it is still the process run.sh recorded: CPU over that process's own interval since its last reading (100 = one core) and in all, from `ps -o time=`; `footprint` total. Empty when the process is not there (no window in services mode) |
| `webcontent_malloc_mb`, `webcontent_graphics_mb`, `gpu_graphics_mb` | `footprint`'s WebKit Malloc and graphics categories (dirty size); empty when footprint shows no such row |
| `agents`, `agents_cpu_pct` | stand-ins running, and the CPU together of those running at both rows (one that starts or ends between rows is not counted) |
| `state_writes`, `state_writes_interval`, `state_written_mb`, `state_size_mb` | writes of `harness-state.json` seen since the sampler started and in this interval, their bytes, the file's size now. A lower bound (see below); empty when the watcher is dead or its count is older than 2 s |
| `page_hidden`, `page_switches` | the page's own readings: empty until MCR-338 adds `page-reading.sh` (see below) |
| `stats` | how many numbers the service's `stats` op (MCR-330) returned; `NA` when it gave none |

`samples-stats.csv` holds those numbers as `time,key,value`, one row per
number, with the keys flattened (`store.writes`, …). At this commit a Perl
client is refused every op but `hello` (only the service's own program may ask
the others), so `stats` is `NA` throughout; reading it is to be validated when
MCR-330 lands.

State-file writes are seen by polling the file every 50 ms: every write is a
new file renamed over the old one, so a new inode is a write. Two writes within
50 ms count as one, so with a busy service `state_writes` is a lower bound and
`state_written_mb` counts each seen write at the file's size then. The write
budget does not use these columns (see "The write budget" above).

## Window mode, and round 1's pitfalls

Round 1 (MCR-139, 23–24 Nov 2026) lost runs to these; the window mode aborts on them:

- **A locked screen.** WebKit stops rendering and the numbers mean nothing. `caffeinate -d -i` keeps the display on; the run aborts when `IOConsoleLocked` or `CGSSessionScreenIsLocked` says locked, and when `ioreg` cannot be read or shows no console state.
- **A covered window.** A covered or background window is throttled by macOS and WebKit. The run aborts when the demo window is not the app in front. That the app is in front does not show that its window is uncovered (another app's window can float over it): the operator keeps the screen clear. Leave the Mac alone for the whole run (60 minutes by default).
- **A hidden page.** `document.hidden` pages are throttled. The page reports it only with MCR-338's driver; until then a covered window is caught by the front-app check alone.
- **Both windows side by side.** Comparing two builds at once (baseline and fix) needs both uncovered and the same size; with only one in front the other is throttled. This bench runs one demo at a time: run the two builds one after the other with the same options.
- **A stalled driver.** Round 1's page driver switched the shown session every 15 s; if it stopped, the web view was idle and its memory flat for the wrong reason. Session switching and this check arrive with MCR-338.

The seam for MCR-338: `sample.sh` runs `scripts/perf-demo/page-reading.sh <demo home>`
when it exists and expects one line `hidden,switches` (1 or 0; a count). It fills
`page_hidden` and `page_switches`, and `run.sh` window mode then aborts on a
hidden page, and when `page_switches` has not grown for 150 s.

The WebContent and GPU processes are the demo window's by timing only: the one pair that appeared after the window opened. macOS does not show this script which app a WebKit process serves; with another web view opening at the same time the run aborts (two of a kind) or, rarely, samples the wrong pair. They are recorded (pid, start time, command) and checked by that record, never stopped by the bench.

The demo window's WebKit data (`~/Library/WebKit/…` under the demo program's
name or identifier) is in your own Library, not in the demo home: WebKit takes
the home folder from the user database. Remove it after a window run if you
want the next one to start clean (not verified for this bench: round 1 found it
at `~/Library/WebKit/<program name>`).

## Not done here

- Session switching in the window and the page's own readings: MCR-338.
- The runner is sampled for CPU and footprint only; attributing its time is MCR-337.

## Not verified

Review 18396 (MCR-331) found the version of 0a7d8ae unsafe to run; this
version answers it. What runs without the demo has been run: `run.sh selftest`
(the pure parts against fake, denied and garbage readings), `run.sh check`,
`run.sh` without arguments, `bash -n`, `shellcheck`, `perl -c`, `node --check`.
**No run of the bench has verified any of the following**, and each run needs
the operator's go:

- the whole `services` path of this version: the lock, the watchdog, the wipe by marker, the records and the stop by identity, the sweep, the login-shell check of the stand-in, the seed and store counts, the driver's token and lock, the sampler's guards;
- that the limits fit: the load limit counts the bench's own processes, so a release run with 25 stand-ins may trip it; the disk budget counts every write of the Mac, so other writers can trip it;
- how long setup takes, and whether `PD_SETUP_MAX_S` (180 s) is enough on the release program;
- the abort latency of the watchdog (up to 5 s plus the end of a running CLI call, at most 60 s);
- window mode, the release program, the WebKit pair, the lock detection and the front-app check: never run;
- the positive `stats` path (MCR-330), footprint's category parsing on real output, and the sampler's timing under load;
- that a fresh home keeps memory and Slack off for a whole run (the run aborts if not; the production program keeps the real Keychain and connector code, and a window shows their controls: do not use them there);
- the 25-agent, 10-minute acceptance run and the MCR-329 baseline.

Isolation here is by the demo's own home, environment and checks; between
programs of the same user these are no wall (a process of yours can still
change the demo home or signal its processes).
