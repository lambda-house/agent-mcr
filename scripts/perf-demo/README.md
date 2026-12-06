# Perf demo: the bench of performance round 2

MCR-331, lane F of the epic MCR-329. An isolated Agent MCR with a store at its
caps and N stand-in agents that load the harness the way hosted agents do. Each
run gets its own fresh home, store, sockets, runner, service and, in window
mode, window. A sampler writes a CSV row every 5 seconds.

It is meant to touch nothing of the live app, its service or runner, launchd,
the Keychain, Slack or memory, and to open no TCP or UDP socket. **No run has
verified that for this version** (see "Not verified" at the end). The dry runs
of 6 Dec 2026 ran an earlier version (MCR-348).

| File | What it does |
| --- | --- |
| `run.sh` | `check` (is the Mac free?), `build` (the demo program, once), `services` and `window` (a run). `_drive` and `_reap` are started by a run. |
| `lib.sh` | Parsers of the Mac's readings, the free-Mac verdict, the process match, the stop and the reaper. |
| `selftest.sh` | Feeds `lib.sh` bad readings, and runs the stop, the reaper and the stand-in against small scripts (`run.sh selftest`). Starts nothing of the demo. |
| `perf-agent.sh` | The stand-in for `claude`. No model, no account. |
| `seed-store.mjs` | Writes the store at its caps before the service starts. |
| `sample.sh` | The sampler. |

## One run per operator go, on a free Mac

The 6 Dec dry runs ran beside seven builds and about 40 agent sessions, and the
Mac was overloaded until every hosted session ended (MCR-348). So:

- **One go per run.** The operator gives the go for each run. An executor never starts a run, or a second one, by itself.
- **Reserve the Mac on the bulletin** for the run: no executor builds or tests meanwhile.
- **A free Mac.** `run.sh check` prints each reading and the verdict and creates nothing (exit 0 free, 1 not). `build`, `services` and `window` take the same verdict first and refuse on a busy Mac. Any reading that is denied, empty or not of its exact form counts as **not free**, with the reason: load, swap, process names, process list, disk counter or free space.
- **No build in a run.** `build` makes the program once (`--locked --offline`, into `src-tauri/target/perf-demo`, never `target/release`). A run refuses a program older than any build input, and refuses when an input is missing.

The limits are in `lib.sh` (not yet accepted by the operator). The environment cannot change them:

| Variable | Value | What |
| --- | --- | --- |
| `PD_MAX_LOAD1` | 8 | 1-minute load average above it: not free |
| `PD_MAX_SWAP_PCT` | 50 | swap in use above this share, unrounded: not free |
| `PD_BUSY_PROGRAMS` | `cargo rustc` | a process of one of these names, or Vitest's (`node …/vitest.mjs`, `vitest`, `vitest 1`, `node (vitest 1)`): not free |
| `PD_MIN_FREE_GB` | 10 | free space on `/private/tmp`'s volume. A run needs this plus its write budget at the start, and this throughout |
| `PD_DEBUG_MAX_AGENTS`, `PD_DEBUG_MAX_MINUTES` | 5, 2 | `--debug` is a smoke run only |
| `PD_DRIVER_PARALLEL` | 4 | `task_assign` calls at once, at most |
| `PD_WRITE_BUDGET_GB_PER_10_MIN` | 8 | default `--write-budget-gb`, scaled with `--minutes` (1 GB = 10^9 bytes) |
| `PD_SETUP_MAX_S`, `PD_CLEANUP_MAX_S` | 180, 60 | deadline: start + 180 s + `--minutes`. The reaper's hard deadline adds 60 s |
| `PD_CLI_TIMEOUT_S` | 60 | one call of the demo program's CLI |
| `PD_HEARTBEAT_MAX_S`, `PD_WATCH_S` | 90, 5 | the watch beats every 5 s. A heartbeat older than 90 s means the watch stalled |

A stand-in has at most 2 tool calls out at once; a call that falls due while 2 are out is skipped. Each call ends after 60 s (`SIGALRM`), each hook after 30 s.

## Running it

```bash
scripts/perf-demo/run.sh check                     # is the Mac free? Creates nothing
scripts/perf-demo/run.sh selftest                  # bad readings, the stop, the reaper, the stand-in; about 75 s
scripts/perf-demo/run.sh build                     # owner's word "build": npm run build, cargo build --release --locked --offline
scripts/perf-demo/run.sh build --debug             # the debug program, for a smoke run
scripts/perf-demo/run.sh services                  # 25 agents, 10 minutes, busy: for the service lanes
scripts/perf-demo/run.sh services --idle-after 5   # busy, then idle for the rest
scripts/perf-demo/run.sh window                    # 25 agents, 60 minutes, with the demo window
scripts/perf-demo/run.sh services --debug --agents 5 --minutes 2   # a smoke run
```

Options: `--agents N` (1 to 40; default 25), `--minutes M` (default 10, window 60),
`--load busy|idle`, `--idle-after M`, `--write-budget-gb N` (default 8 per 10
minutes), `--debug` (services only, at most 5 agents and 2 minutes). There are
no other options and no environment settings: no custom home or results path,
and no separate `stop` or `mode` command.

**The shape.** The `services` or `window` command is the run's one owner. It
starts the run, watches it and stops it, and returns only when everything it
started is gone.

1. Before any write: refuses in CI and off macOS, refuses an old or missing program, and refuses a Mac that is not free or lacks room for the budget. Also refuses when a process of an earlier run still runs (any command that mentions `/private/tmp/mcr-perf/`), or when the live runners cannot be read. Notes the live runners, the disk counter and its own start time.
2. Makes `/private/tmp/mcr-perf` and `/private/tmp/mcr-perf-results` (0700, yours, no symbolic link) if they are missing. Then makes the run's **home** with `mktemp -d /private/tmp/mcr-perf/run-XXXXXXXX` and its **results** folder with `mktemp -d` below the other. Both are new and 0700. Folders of earlier runs are only listed, for you to remove by hand.
3. Starts the **reaper** (below), then seeds the store and checks its counts against what the seed said.
4. Calls `scripts/cockpit-demo/run.sh` **once**: `services`, or `start` in window mode. It runs in a clean environment, with `COCKPIT_DEMO_HOME` set to the fresh home and `COCKPIT_DEMO_PROGRAM` and `COCKPIT_DEMO_AGENT` set. Its guards apply unchanged: `env -i`, `Library/LaunchAgents` a regular file, `background.state` `stopped`. In a fresh home nothing of it runs yet, so its `pgrep` checks, which take an error for "no process", cannot misjudge; the bench never calls its `stop`.
5. Checks that the service read the seed whole, and that memory and Slack are plainly off: no state file, or one that says `false` for `on` and `enabled`. Asks the account's login shell, started as the harness starts it, which `claude` it runs; anything but the stand-in, or a lookup that fails, aborts.
6. Starts N sessions, then the driver and the sampler. Watches every 5 s until the time is up.
7. Cleanup: stops every process of the run, copies the logs into the results, ends the reaper and removes the home. It then fails the run if a live runner changed, if the write budget was passed, if the reaper acted, or if anything survived. A home with a survivor is kept and named.

**What the run signals.** Only processes whose command is one of the run's own:

- the home's program (`<home>/agent-mcr-demo …`) or stand-in (`/usr/bin/perl -x <home>/bin/claude …`);
- its driver, sampler or `caffeinate -w <owner>`.

Each must also have started since the run began. Commands are compared as text, never as a pattern. Each signal goes to a pid whose row was read again just before it. TERM, then KILL from 3 s. Whatever is left after 5 s is named and fails the run. No pid is read from a file.

**The reaper** runs in a session of its own (`setsid`), so Ctrl-C and a closed terminal do not reach it, and it outlives the owner. Every second it checks:

- that the owner is there (pid and start time);
- that the owner's heartbeat is at most 90 s old;
- the hard deadline;
- the disk counter against the budget;
- free space against the margin.

On any failure, or a reading it cannot take, it writes the reason to `reaper.log`, stops the run as above and stops the owner. The stand-ins end by themselves within a second when the owner's pid is gone, and when the heartbeat is older than 90 s or the home is removed. The driver ends with a stale heartbeat. The sampler's file watcher ends with the sampler.

**The real abort latency.**

- **Disk budget and free space:** the reaper sees a breach within about a second and the watch within 5 s. Stopping then takes up to 5 s.
- **Load, swap, build processes, deadline:** the watch sees them within 5 s once the run is up. During setup it checks between steps, and a step can take up to 60 s (one CLI call).
- **Owner killed:** within a second, if its parent reaps it; otherwise within 90 s by the heartbeat.
- **Stalled watch:** 90 s.

The budget counts every byte written to any disk of the Mac, by anything (`ioreg`'s `Bytes (Write)` of each block storage driver). It is read from before the home exists to the end of the cleanup, so it is an upper bound of what the demo writes. **It can still be passed** by what is written within one interval, by writes the kernel has not yet flushed, and in the last steps of the cleanup (removing the home, the final readings), which the owner checks only after they are done.

Do not edit the scripts while a run goes on: bash reads a script as it runs it.

## The load

**The store** (`seed-store.mjs`): 500 tasks, 2,000 messages, 500 reports and 60
ended sessions, about 4.9 MB, as the owner's store was on 6 Dec 2026 (5.3 MB).
The caps and `STORE_SCHEMA` are read from `src-tauri/src/harness.rs`. The text is
word salad from a fixed list.

**The stand-ins** (`perf-agent.sh`), at the rates in `<home>/perf.conf`, read every second:

| Rate | Default | What |
| --- | --- | --- |
| `redraw_hz` | 10 | spinner, status line and input box repainted during a turn |
| `line_every` | 1.5 s | a transcript line in the terminal |
| `burst_every`, `burst_lines` | 40 s, 60 | a burst of tool output |
| `tool_every` | 6 s | a `PostToolUse` hook |
| `transcript_every` | 1.5 s | an assistant record in its transcript file |
| `status_every` | 45 s | `set_status` |
| `inbox_every` | 30 s | `read_inbox` |
| `message_every` | 60 s | `send_message` to a peer (busy mode only) |
| `turn_seconds` | 90 | a task's turn lasts 0.5 to 1.5 times this |

A stand-in waits at an empty input box. A typed line starts a turn
(`UserPromptSubmit`), which ends with `Stop`. Hooks go through
`--harness-hook` and tools through `--harness-tool`, one process per call. A
real Claude Code keeps one MCP bridge open instead, so each call here costs
the service an extra connection and `initialize`. A stand-in refuses to start
outside a run's home, with another program, or with a socket other than its home's.

**The driver** (`run.sh _drive`, every 5 s while the load is busy) calls
`session_list`, then `task_assign` with a task of about 2 kB for every idle
stand-in with no open task, 4 at a time. It logs each cycle to
`<home>/driver.out`. The run aborts if a busy driver logs no cycle for 300 s,
or if the driver ends (it ends after three failed `session_list` calls in a row).

## The CSV

`samples.csv` and `samples-stats.csv` in the results folder, created new (an
existing file or link is refused). A row every 5 s; the run aborts when no row
came for 30 s. **An empty cell is a reading that could not be taken, never a
measured zero.**

| Column | What |
| --- | --- |
| `time`, `elapsed_s`, `front` | clock time, seconds since the start, the app in front |
| `<p>_pid`, `<p>_cpu_pct`, `<p>_cpu_s`, `<p>_footprint_mb` | for `service`, `runner`, `app` (found by their exact command in the home), `webcontent`, `gpu` (the pids the run noted, while still WebKit's): CPU over that process's own interval (100 = one core), CPU in all, `footprint` total |
| `webcontent_malloc_mb`, `webcontent_graphics_mb`, `gpu_graphics_mb` | `footprint`'s WebKit Malloc and graphics categories |
| `agents`, `agents_cpu_pct` | stand-ins running; CPU of those running at both rows |
| `state_writes`, `state_writes_interval`, `state_written_mb`, `state_size_mb` | writes of `harness-state.json` seen by polling every 50 ms: a lower bound, for measuring only. Empty when the file could not be read or the count is older than 2 s |
| `page_hidden`, `page_switches` | the page's own readings, empty until MCR-338 adds `page-reading.sh` |
| `stats` | how many numbers the service's `stats` op (MCR-330) returned; `NA` when none |

## Window mode

Round 1 (MCR-139) lost runs to a locked screen, a covered window and a hidden
page. Window mode runs `caffeinate -d -i -w <owner>`. It aborts when the screen
is locked or its state cannot be read: unlocked only on the line
`"IOConsoleLocked" = No` and a readable plist with no lock. It also aborts when
the demo window is not the app in front. Leave the Mac alone for the whole run
(60 minutes by default). Run two builds one after the other, never side by side.

## Not defended

The bench guards against accidents and failures on the operator's own Mac, not
against an attacker with the same user:

- **Hostile input:** crafted tool output; files, links or records planted in the run's 0700 home or results folder; a race between a check and an open; a pid reused between its last reading and its signal (milliseconds).
- **Removed options**, rather than guarded: custom home or results paths, `stop`, `mode`.
- **What a script cannot attest:** that the program's Keychain and connector code stays unused, and that it opens no network connection or file outside the home (WebKit keeps its data in your own `~/Library/WebKit`). Also which WebKit processes are the demo's (taken by timing), that a window in front is uncovered, and a build input deleted since the build (`find -newer` sees changed files only).

## The first run's checklist

Each item needs a supervised run with the operator's go:

- the readings in every session the operator uses (this session reads them all);
- that the shape holds: the fresh home, cockpit-demo's single call, the reaper's session, the stop by command, and nothing surviving or written outside the home and results (and `~/Library/WebKit`);
- abort and cleanup under Ctrl-C, a closed terminal, `kill -9` of the owner, and a stalled watch;
- setup time against `PD_SETUP_MAX_S`; whether the load limit trips on the bench's own 25 stand-ins; the write delta and free space;
- that memory and Slack state files are absent or plainly off (a file written at startup in another form aborts the run);
- the login shell's answer, the seed's acceptance at the caps, and the outstanding-call bound under a slow service;
- the CSV: footprint categories on real output; `stats` stays `NA` until MCR-330 gives a client a way in; `agents_cpu_pct` leaves out stand-ins that start or end between rows; `state_*` is a lower bound; the page columns wait for MCR-338;
- window mode: lock detection, the WebKit pair, the front-app check.

## Not verified

Run here: `run.sh selftest` (all pass), `run.sh check`, `run.sh` without
arguments, `bash -n`, `shellcheck`, `perl -c`, `node --check`. **No run of the
bench has verified anything on the checklist above**, and the 25-agent,
10-minute acceptance run and the MCR-329 baseline remain open.
