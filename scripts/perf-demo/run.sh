#!/bin/bash
# The perf bench of performance round 2 (MCR-331, epic MCR-329): an isolated
# demo with a store at its caps, N stand-in agents that load the harness as
# hosted agents do, and a sampler. See README.md next to this file.
#
#   scripts/perf-demo/run.sh check                 is the Mac free for a run? Prints the readings; exit 0 free, 1 not
#   scripts/perf-demo/run.sh selftest              the pure checks against fake readings; starts nothing
#   scripts/perf-demo/run.sh build                 the release demo program (the owner's word "build")
#   scripts/perf-demo/run.sh build --debug         the debug demo program, for a smoke run
#   scripts/perf-demo/run.sh services [options]    service, runner and agents, no window
#   scripts/perf-demo/run.sh window [options]      the same with the demo window, round 1's rules
#   scripts/perf-demo/run.sh mode busy|idle        change the load of a running bench
#   scripts/perf-demo/run.sh stop                  stop what a run left that it provably started
#
# Options: --agents N (25), --minutes M (1 or more; services 10, window 60),
# --load busy|idle (busy), --idle-after M (switch to idle after M minutes),
# --write-budget-gb N (bytes written to disk, by anything, from before the demo
# home is touched to the end of the cleanup; default 8 per 10 minutes),
# --debug (services only, a smoke run: the debug program, at most 5 agents and
# 2 minutes).
#
# One run per operator go. A run starts only on a free Mac (run.sh check) and
# never builds: the programs are built once, by `build`, and a run refuses a
# program older than the sources.
#
# Environment: PERF_DEMO_HOME (/tmp/mcr-perf-demo; letters, digits, /, _ and -
# only, its parent folder must exist), PERF_DEMO_RESULTS (a new folder for this
# run's CSV and logs; default /tmp/mcr-perf-demo-results/<time>-<mode>).
#
# It starts the runner and the service through scripts/cockpit-demo/run.sh,
# whose guards it reuses: env -i, a home outside yours, Library/LaunchAgents a
# regular file, background.state "stopped". On top: it never runs in CI, holds
# a lock for the whole run, watches the limits from before the demo home is
# touched to the end, wipes only a home whose marker binds that very folder,
# stops only processes it recorded or that run the demo home's own program and
# started during the run, never calls --stop-background (that path reads
# launchd), and checks that the live runner is the same after the run.
set -euo pipefail
repo="$(cd "$(dirname "$0")/../.." && pwd)"
here="$repo/scripts/perf-demo"
# shellcheck source=lib.sh
. "$here/lib.sh"

usage() { awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "$0"; }
refuse() { echo "Refused: $*" >&2; exit 1; }

cmd="${1:-}"; [ $# -gt 0 ] && shift
case "$cmd" in
  selftest) exec /bin/bash "$here/selftest.sh";;
  check | build | services | window | mode | stop | _drive) ;;
  *) usage; exit 2;;
esac

[ -z "${CI:-}${GITHUB_ACTIONS:-}" ] || refuse "the perf demo never runs in CI."
[ "$(uname -s)" = Darwin ] || refuse "the perf demo runs on macOS only."

# The Mac's readings, judged by lib.sh's pd_judge. Each reading's own exit
# status goes with it: a denied or failed reading is "not free"
free_mac() {
  local l s n c d lr sr nr cr dr
  l="$(/usr/sbin/sysctl -n vm.loadavg 2>&1)" && lr=0 || lr=$?
  s="$(/usr/sbin/sysctl -n vm.swapusage 2>&1)" && sr=0 || sr=$?
  n="$(/bin/ps -axo pid=,ucomm= 2>/dev/null)" && nr=0 || nr=$?
  c="$(/bin/ps -axww -o pid=,command= 2>/dev/null)" && cr=0 || cr=$?
  d="$(/usr/sbin/ioreg -c IOBlockStorageDriver -r -w 0 2>/dev/null)" && dr=0 || dr=$?
  pd_judge "$l" "$lr" "$s" "$sr" "$n" "$nr" "$c" "$cr" "$d" "$dr" "${1:-0}"
}
# Bytes written to disk since boot, all block devices
disk_written() { local d; d="$(/usr/sbin/ioreg -c IOBlockStorageDriver -r -w 0 2>/dev/null)" || return 1; pd_parse_disk_written "$d"; }

case "$cmd" in
check)
  # Reads only: nothing is started, written or removed
  free_mac 1 && exit 0
  exit 1
  ;;
build)
  # The owner's word: the release program, in its own target folder, never
  # target/release (in the main checkout that holds the live bundle). With
  # --debug, the debug program for smoke runs, in the same folder. Built once
  # here, offline: a run never builds
  release_target="$repo/src-tauri/target/perf-demo"
  profile=release
  case "${1:-}" in --debug) profile=debug;; "") ;; *) echo "usage: run.sh build [--debug]"; exit 2;; esac
  [ -d "$repo/node_modules" ] || refuse "run npm install in $repo first"
  (cd "$repo" && npm run build >/dev/null)
  window_config="$(cd "$repo/src-tauri" && node -e '
    const fs = require("fs");
    const w = JSON.parse(fs.readFileSync("tauri.macos.conf.json", "utf8")).app.windows[0];
    process.stdout.write(JSON.stringify({ ...w, title: "PERF DEMO - separate home, not your live app", width: 1400, height: 900, resizable: false }));
  ')"
  flag=""; [ "$profile" = release ] && flag=--release
  (cd "$repo/src-tauri" && CARGO_TARGET_DIR="$release_target" TAURI_CONFIG="{\"identifier\":\"cc.lambdahouse.agent-mcr.perfdemo\",\"productName\":\"Agent MCR perf demo\",\"app\":{\"windows\":[$window_config]}}" cargo build $flag --locked --offline)
  echo "Built: $release_target/$profile/agent-mcr"
  exit 0
  ;;
esac

# --- The demo home: checked on its physical path, never created here ---------

uid="$(/usr/bin/id -u)"
real_home="$(eval "cd ~$(/usr/bin/id -un)" 2>/dev/null && pwd -P)" || real_home=""
given="${PERF_DEMO_HOME:-/tmp/mcr-perf-demo}"
pd_safe_path "$given" || refuse "PERF_DEMO_HOME ($given) must be an absolute path of letters, digits, /, _ and - only (no space, no dot, no //, no trailing /)"
parent="${given%/*}"; leaf="${given##*/}"; [ -n "$parent" ] || parent=/
[ -d "$parent" ] || refuse "the demo home's parent folder ($parent) does not exist; this script does not create it"
pphys="$(cd "$parent" && pwd -P)" || refuse "the demo home's parent folder ($parent) cannot be read"
demo="$pphys/$leaf"
why="$(pd_home_verdict "$demo" "$real_home")" || refuse "$why"
[ ! -L "$demo" ] || refuse "the demo home ($demo) is a symbolic link"
if [ -e "$demo" ]; then
  [ -d "$demo" ] || refuse "the demo home ($demo) exists and is not a folder"
  [ "$(/usr/bin/stat -f %u "$demo")" = "$uid" ] || refuse "the demo home ($demo) is not yours"
fi
bin="$demo/agent-mcr-demo"
config="$demo/Library/Application Support/agent-mcr"
marker="$demo/.mcr-perf-demo-home"
standin="/usr/bin/perl -x $demo/bin/claude"
lock="$pphys/.$leaf.lock"
release_program="$repo/src-tauri/target/perf-demo/release/agent-mcr"
debug_program="$repo/src-tauri/target/perf-demo/debug/agent-mcr"

# The demo's clean environment, as cockpit-demo's `clean`
clean() { env -i HOME="$demo" PATH="$demo/bin:/usr/bin:/bin:/usr/sbin:/sbin" SHELL=/bin/zsh USER="$(id -un)" LOGNAME="$(id -un)" LANG=en_US.UTF-8 TERM=xterm-256color COCKPIT_DEMO_BIN="$bin" "$@"; }
# One call of the demo program's CLI, clean and with a time limit (SIGALRM
# survives the exec): a read could otherwise wait 630 s
cli() { local t="$1"; shift; clean /usr/bin/perl -e 'alarm shift @ARGV; exec @ARGV or exit 127' "$t" "$bin" --supervisor-tool "$@"; }
json() { /usr/bin/perl -MJSON::PP -e 'my %h = @ARGV; print JSON::PP->new->canonical->encode(\%h)' "$@"; }
say() { echo "$(date +%H:%M:%S) $*" | tee -a "${log:-/dev/null}"; }

# The marker's token when it binds the folder that is there now: the same
# physical path, device and inode, and owner
marker_token() {
  [ -d "$demo" ] && [ ! -L "$demo" ] && [ -f "$marker" ] && [ ! -L "$marker" ] || return 1
  [ "$(/usr/bin/stat -f %u "$marker")" = "$uid" ] || return 1
  pd_marker_token "$(head -c 400 "$marker")" "$demo" "$(/usr/bin/stat -f '%d:%i' "$demo")" "$uid"
}

# The lock: one lifecycle command at a time for this home, beside it (a wipe
# removes the home). Never taken over: a lock left by a run that died is removed by hand
locked=0
take_lock() {
  local holder
  if mkdir "$lock" 2>/dev/null; then echo $$ > "$lock/pid"; locked=1; return 0; fi
  holder="$(cat "$lock/pid" 2>/dev/null || true)"
  refuse "another perf-demo command holds $lock (pid ${holder:-unknown}). A run is stopped with Ctrl-C in its terminal or kill -INT ${holder:-<pid>}; if no run goes on (ps -p ${holder:-<pid>}), remove that folder yourself"
}
release_lock() {
  [ "$locked" = 1 ] || return 0
  locked=0
  [ ! -L "$lock" ] && [ "$(cat "$lock/pid" 2>/dev/null || true)" = "$$" ] && rm -f "$lock/pid" && rmdir "$lock" || true
}

# --- Processes: recorded identity, or the home's own program started in this run

ps_ok() { [ "$(/bin/ps -o pid= -p $$ 2>/dev/null | tr -d ' ')" = "$$" ]; }
proc_now() {
  now_start="$(/bin/ps -o lstart= -p "$1" 2>/dev/null | sed 's/ *$//' || true)"
  now_cmd="$(/bin/ps -ww -o command= -p "$1" 2>/dev/null | sed 's/ *$//' || true)"
}
# Record a process this run started: its pid, start time and command, once its
# command is the expected one (a subshell becomes it by exec) and, with $4, once
# it is shown to have started at most $4 seconds ago
record_proc() {
  local name="$1" pid="$2" want="$3" age="${4:-}" n=0 et s
  case "$pid" in '' | *[!0-9]*) return 1;; esac
  while :; do
    proc_now "$pid"
    [ "$now_cmd" = "$want" ] && break
    n=$((n + 1)); [ $n -lt 50 ] || return 1; /bin/sleep 0.1
  done
  if [ -n "$age" ]; then
    et="$(/bin/ps -o etime= -p "$pid" 2>/dev/null | tr -d ' ' || true)"
    s="$(pd_secs "$et")" || return 1
    ! pd_gt "$s" "$age" || return 1
  fi
  printf '%s\n%s\n%s\n' "$pid" "$now_start" "$now_cmd" > "$demo/$name.id"
}
rec_pid() { sed -n 1p "$demo/$1.id" 2>/dev/null || true; }
rec_ok() {
  local f="$demo/$1.id"
  [ -f "$f" ] || return 1
  proc_now "$(sed -n 1p "$f")"
  pd_same_proc "$(sed -n 2p "$f")" "$(sed -n 3p "$f")" "$now_start" "$now_cmd"
}
# Seconds since this home's run started, plus a margin; fails when unknown
run_age() {
  local s
  s="$(cat "$demo/run.started" 2>/dev/null || true)"
  case "$s" in '' | *[!0-9]*) return 1;; esac
  echo $(( $(date +%s) - s + 2 ))
}
# Stop a recorded process if it is still the one recorded; its record goes
# only once it is gone
stop_rec() {
  local f="$demo/$1.id" pid n
  [ -f "$f" ] || return 0
  pid="$(rec_pid "$1")"
  if rec_ok "$1"; then
    kill -TERM "$pid" 2>/dev/null || true
    n=0; while rec_ok "$1" && [ $n -lt 30 ]; do n=$((n + 1)); /bin/sleep 0.1; done
    if rec_ok "$1"; then kill -KILL "$pid" 2>/dev/null || true; /bin/sleep 0.5; fi
    if rec_ok "$1"; then echo "still running: $1 (pid $pid)"; return 1; fi
  fi
  rm -f "$f"
}
# The demo's processes without a record: the stand-ins and any call of the
# home's program (hooks, tools, the driver's assigns). Only those started
# since this home's run began; prints what survives and fails then
sweep() {
  local age snap pids n p left
  age="$(run_age)" || { echo "no start time of the run in $demo: nothing swept"; return 1; }
  snap="$(/bin/ps -axww -o pid=,etime=,command=)" || return 1
  pids="$(pd_pids_of "$snap" "$bin" "$age"; pd_pids_of "$snap" "$standin" "$age")"
  [ -n "$pids" ] || return 0
  for p in $pids; do kill -TERM "$p" 2>/dev/null || true; done
  n=0
  while [ $n -lt 30 ]; do
    /bin/sleep 0.1; n=$((n + 1))
    snap="$(/bin/ps -axww -o pid=,etime=,command=)" || return 1
    left="$(pd_pids_of "$snap" "$bin" "$age"; pd_pids_of "$snap" "$standin" "$age")"
    [ -n "$left" ] || return 0
  done
  for p in $left; do kill -KILL "$p" 2>/dev/null || true; done
  /bin/sleep 0.5
  snap="$(/bin/ps -axww -o pid=,etime=,command=)" || return 1
  left="$(pd_pids_of "$snap" "$bin" "$age"; pd_pids_of "$snap" "$standin" "$age")"
  [ -z "$left" ] || { echo "still running: $(printf "%s\n" "$left" | paste -sd" " -)"; return 1; }
}
# Everything a run started, scripts first so nothing starts or assigns again,
# the service before the runner (it would start the runner again)
stop_all() {
  local bad=0 name
  ps_ok || { echo "the process list cannot be read: nothing stopped, no record removed"; return 1; }
  [ -d "$demo" ] || return 0
  for name in driver sampler caffeinate app harness runner; do stop_rec "$name" || bad=1; done
  sweep || bad=1
  [ $bad = 0 ] || return 1
  # Gone, so their records and cockpit-demo's pid files can go: only those names
  rm -f "$demo/wk_webcontent.id" "$demo/wk_gpu.id" "$demo/runner.pid" "$demo/harness.pid" "$demo/app.pid"
}
# Whether any process runs the home's program or stand-in, of any age
anything_runs() {
  local snap
  snap="$(/bin/ps -axww -o pid=,etime=,command=)" || return 0
  [ -n "$(pd_pids_of "$snap" "$bin"; pd_pids_of "$snap" "$standin")" ]
}

case "$cmd" in
stop)
  take_lock
  trap release_lock EXIT
  [ -e "$demo" ] || { echo "No perf demo home at $demo"; exit 0; }
  marker_token >/dev/null || refuse "$demo is not a perf demo home this script made (its marker does not bind it): nothing stopped"
  stop_all || refuse "not everything stopped (above); records of what still runs are kept in $demo"
  echo "Perf demo stopped. Its folder stays: $demo"
  exit 0
  ;;
mode)
  m="${1:-}"
  case "$m" in busy | idle) ;; *) echo "usage: run.sh mode busy|idle"; exit 2;; esac
  marker_token >/dev/null || refuse "no perf demo home of this script at $demo"
  [ -f "$demo/perf.conf" ] && [ ! -L "$demo/perf.conf" ] || refuse "no perf.conf in $demo"
  sed -i '' "s/^mode=.*/mode=$m/" "$demo/perf.conf"
  echo "Load: $m"
  exit 0
  ;;
_drive)
  # The driver, started by a run under env -i with the run's token: every few
  # seconds a task for each stand-in that is idle with none open, while the
  # load is busy. One per run (its lock is in the home, which each run makes
  # new); every call of the program is clean and has a time limit; at most
  # PD_DRIVER_PARALLEL assigns at a time, whatever the caller says
  token="${1:-}"
  [ -z "${AGENT_MCR_HARNESS:-}" ] || refuse "the driver runs only in the clean environment a run gives it"
  t="$(marker_token)" && [ -n "$token" ] && [ "$t" = "$token" ] || refuse "the driver's token is not this home's run"
  mkdir "$demo/driver.lock" 2>/dev/null || refuse "a driver of this run is already there"
  trap 'kill $(jobs -p) 2>/dev/null; exit 0' TERM INT
  words="store write session list harness service runner terminal screen hook task message report review branch commit gate build test lint"
  cycle=0
  # shellcheck disable=SC2329,SC2086 # called through pd_batch; one word each
  assign_one() {
    local text i
    text="perf-demo task $1-$2: $(for i in $(jot 300); do set -- $words; shift $((RANDOM % 20)); printf '%s ' "$1"; done)"
    if cli "$PD_CLI_TIMEOUT_S" task_assign "$(json session "$2" text "$text")" >/dev/null 2>&1; then echo ok; else echo refused; fi >> "$demo/driver.cycle"
  }
  # shellcheck disable=SC2329 # called through pd_batch
  assign_next() { assign_one "$cycle" "$1"; }
  while rec_ok harness; do
    if grep -q '^mode=busy' "$demo/perf.conf" 2>/dev/null; then
      t0=$(date +%s); cycle=$((cycle + 1))
      ids="$(cli "$PD_CLI_TIMEOUT_S" session_list '{}' 2>/dev/null | /usr/bin/perl -MJSON::PP -e '
        my $v = eval { JSON::PP->new->decode(join "", <STDIN>) } or exit 0;
        for my $s (@{ $v->{sessions} // [] }) {
          next unless ($s->{name} // "") =~ /^perf \d+$/ && !defined $s->{exit};
          print "$s->{id}\n" if ($s->{state} // "") eq "idle" && !($s->{openTasks} // 0) && $s->{id} =~ /^[0-9a-f]+$/;
        }' || true)"
      t1=$(date +%s); : > "$demo/driver.cycle"
      # shellcheck disable=SC2086 # one id per word
      pd_batch "$PD_DRIVER_PARALLEL" assign_next $ids
      echo "$(date +%H:%M:%S) session_list $((t1 - t0)) s, assigned $(grep -c '^ok' "$demo/driver.cycle" || true), refused $(grep -c '^refused' "$demo/driver.cycle" || true) in $(( $(date +%s) - t1 )) s"
    fi
    /bin/sleep 5 & wait $!
  done
  exit 0
  ;;
esac

# --- services | window ----------------------------------------------------

mode="$cmd"
agents=25; minutes=""; load=busy; idle_after=""; debug=0; budget_gb=""
while [ $# -gt 0 ]; do
  case "$1" in
    --agents) agents="${2:?}"; shift 2;;
    --minutes) minutes="${2:?}"; shift 2;;
    --load) load="${2:?}"; shift 2;;
    --idle-after) idle_after="${2:?}"; shift 2;;
    --write-budget-gb) budget_gb="${2:?}"; shift 2;;
    --debug) debug=1; shift;;
    *) echo "Unknown option: $1"; exit 2;;
  esac
done
[ -n "$minutes" ] || { [ "$mode" = window ] && minutes=60 || minutes=10; }
case "$agents$minutes${idle_after}" in *[!0-9]*) echo "--agents, --minutes and --idle-after take whole numbers"; exit 2;; esac
[ "$agents" -ge 1 ] && [ "$agents" -le 40 ] || { echo "--agents: 1 to 40 (the service runs at most 40 sessions)"; exit 2; }
[ "$minutes" -ge 1 ] || { echo "--minutes: 1 or more"; exit 2; }
case "$load" in busy | idle) ;; *) echo "--load busy|idle"; exit 2;; esac
[ -n "$budget_gb" ] || budget_gb="$(pd_default_budget "$minutes")"
budget_bytes="$(pd_budget_bytes "$budget_gb")" || { echo "--write-budget-gb takes a number above 0"; exit 2; }
if [ "$debug" = 1 ]; then
  [ "$mode" = services ] || refuse "the window mode measures the release program only (run.sh build)"
  [ "$agents" -le "$PD_DEBUG_MAX_AGENTS" ] && [ "$minutes" -le "$PD_DEBUG_MAX_MINUTES" ] || refuse "--debug is a smoke run, at most $PD_DEBUG_MAX_AGENTS agents and $PD_DEBUG_MAX_MINUTES minutes. More takes the release program (the owner's run.sh build)"
  program="$debug_program"
  [ -f "$program" ] && [ -x "$program" ] || refuse "no debug demo program at $program. Build it once first: run.sh build --debug"
  how="run.sh build --debug"
else
  program="$release_program"
  [ -f "$program" ] && [ -x "$program" ] || refuse "no release demo program at $program. Building it is the owner's step: run.sh build. For a smoke run of the services mode: --debug"
  how="run.sh build, the owner's step"
fi
# The program must be newer than every build input; a failed comparison refuses too
stale() {
  local inputs="" p
  for p in src-tauri/src src-tauri/build.rs src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/tauri.conf.json \
      src-tauri/tauri.macos.conf.json src-tauri/capabilities src-tauri/icons src packages index.html package.json \
      package-lock.json vite.config.ts tsconfig.json tsconfig.node.json public; do
    [ -e "$repo/$p" ] && inputs="$inputs $p"
  done
  [ -n "$inputs" ] || return 1
  # shellcheck disable=SC2086 # the inputs are fixed relative paths
  (cd "$repo" && find $inputs -type f -newer "$1")
}
newer="$(stale "$program")" || refuse "the program could not be compared with the sources"
[ -z "$newer" ] || refuse "$(printf '%s\n' "$newer" | head -1) is newer than $program. A run never builds: build it again first ($how)"

# The Mac must be free, before anything of the demo is touched
free_mac 1 || refuse "the Mac is not free for a run (limits at the top of $here/lib.sh)"
take_lock
trap release_lock EXIT
t_lock=$(date +%s)
deadline=$((t_lock + PD_SETUP_MAX_S + minutes * 60))
# The live runner(s) and the disk counter, before the home is touched; a
# reading that fails refuses the run
live_runners() { local snap; snap="$(/bin/ps -axww -o pid=,lstart=,command=)" || return 1; pd_live_runners "$snap" "$bin"; }
before="$(live_runners)" || refuse "the process list cannot be read: the live runner cannot be compared"
disk0="$(disk_written)" || refuse "the disk write counter cannot be read: the write budget cannot be kept"

# The results: a new folder, outside the demo home and your Library
results="${PERF_DEMO_RESULTS:-}"
if [ -z "$results" ]; then
  # The default's parent is made here; a given folder's parent must exist
  [ -L /tmp/mcr-perf-demo-results ] || mkdir -p /tmp/mcr-perf-demo-results
  results="/tmp/mcr-perf-demo-results/$(date +%Y%m%d-%H%M%S)-$mode"
fi
why="$(pd_results_verdict "$results" "$demo" "$real_home")" || refuse "$why"
[ -d "${results%/*}" ] || refuse "the results folder's parent (${results%/*}) does not exist"
results="$(cd "${results%/*}" && pwd -P)/${results##*/}"
why="$(pd_results_verdict "$results" "$demo" "$real_home")" || refuse "$why"
mkdir "$results" 2>/dev/null || refuse "the results folder $results exists: give a new one (a run never appends to an earlier run's files)"
log="$results/run.log"
csv="$results/samples.csv"
abort_file="$results/abort-reason"
say "Perf demo $mode: $agents agents, $minutes min, load $load${idle_after:+, idle after $idle_after min}, program $program"
say "Live runners before: ${before:-none}"
say "Write budget: $budget_gb GB written to disk by anything, from now to the end of the cleanup (the run aborts past it); disk counter $disk0"
say "Deadline: $(date -r "$deadline" +%H:%M:%S) (setup at most $PD_SETUP_MAX_S s, then $minutes min)"

# The watchdog: from before the home is touched to the end of the cleanup,
# every 5 s, the free-Mac limits, the disk budget and the deadline. On a breach
# it writes the reason and stops the run (TERM to this script, its parent).
# During the cleanup it only records
watchdog() {
  trap - EXIT INT TERM
  local main="$1" reason d w
  while kill -0 "$main" 2>/dev/null; do
    /bin/sleep 5
    kill -0 "$main" 2>/dev/null || exit 0
    reason=""
    free_mac 0 || reason="the Mac is not free:$why"
    d="$(disk_written)" || d=""
    w=""; [ -n "$d" ] && w=$((d - disk0))
    pd_over_budget "$d" "$disk0" "$budget_bytes" && reason="$reason disk writes ${w:-unreadable} bytes, budget $budget_bytes;"
    [ "$(date +%s)" -le "$deadline" ] || reason="$reason the deadline passed;"
    echo "$(date +%H:%M:%S) written=${w:-unreadable}${reason:+ breach:$reason}" >> "$results/watchdog.log"
    [ -f "$results/cleaning" ] && continue
    if [ -n "$reason" ]; then echo "$reason" > "$abort_file"; kill -TERM "$main" 2>/dev/null; exit 0; fi
  done
}
wd_alive() { [ -n "${wd_pid:-}" ] && kill -0 "$wd_pid" 2>/dev/null && [ "$(/bin/ps -o ppid= -p "$wd_pid" 2>/dev/null | tr -d ' ')" = "$$" ]; }

touched=0
finish() {
  status=$?
  trap '' INT TERM
  trap - EXIT
  set +e
  if [ -s "$abort_file" ]; then say "ABORT (watchdog): $(cat "$abort_file")"; status=2; fi
  : > "$results/cleaning"
  if [ "$touched" = 1 ]; then
    out="$(stop_all 2>&1)" || { say "FAIL: not everything the run started stopped: $out"; status=1; }
    for f in harness.out runner.out app.out driver.out sampler.out; do [ -f "$demo/$f" ] && cp "$demo/$f" "$results/$f"; done
  fi
  if after="$(live_runners)"; then
    say "Live runners after: ${after:-none}"
    if [ "$before" != "$after" ]; then say "FAIL: a live runner's start time or pid changed during the run"; status=1; fi
  else
    say "FAIL: the process list cannot be read: the live runner was not compared"; status=1
  fi
  if d="$(disk_written)"; then
    say "Disk: $((d - disk0)) bytes written during the run, by anything (budget $budget_bytes)"
    pd_over_budget "$d" "$disk0" "$budget_bytes" && { say "FAIL: the run ended above the write budget"; status=1; }
  else
    say "FAIL: the disk counter cannot be read at the end"; status=1
  fi
  if [ -s "$csv" ]; then
    say "Rows: $(($(wc -l < "$csv") - 1)) in $csv"
    awk -F, 'NR == 1 { for (i = 1; i <= NF; i++) c[$i] = i; next }
      { n++; for (k in want) { v = $(c[k]); if (v != "") { s[k] += v; m[k] = (v > m[k] ? v : m[k]); cnt[k]++ } } lw = $(c["state_writes"]); le = $(c["elapsed_s"]) }
      BEGIN { split("service_cpu_pct runner_cpu_pct app_cpu_pct webcontent_cpu_pct gpu_cpu_pct agents_cpu_pct service_footprint_mb runner_footprint_mb app_footprint_mb webcontent_footprint_mb gpu_footprint_mb state_size_mb", a, " "); for (i in a) want[a[i]] = 1 }
      END { for (k in want) if (cnt[k]) printf "  %-26s mean %8.1f  max %8.1f\n", k, s[k] / cnt[k], m[k];
        if (le > 0 && lw != "") printf "  state-file writes seen (a lower bound): %d in %d s, %.1f a minute\n", lw, le, lw * 60 / le }' "$csv" | sort | tee -a "$log"
  fi
  if wd_alive; then kill "$wd_pid" 2>/dev/null; fi
  say "Results: $results"
  release_lock
  exit $status
}
on_signal() {
  if [ -s "$abort_file" ]; then say "ABORT: $(cat "$abort_file")"; exit 2; fi
  say "Interrupted"; exit 130
}
abort() { say "ABORT: $*"; exit 2; }
trap finish EXIT
trap on_signal INT TERM
watchdog $$ &
wd_pid=$!
step() { wd_alive || abort "the watchdog stopped (see $results/watchdog.log)"; }

# --- A fresh home every run: the seed must be read before the service writes ---

if [ -e "$demo" ]; then
  marker_token >/dev/null || abort "$demo exists and is not a perf demo home this script made (its marker does not bind it). Remove it yourself or set PERF_DEMO_HOME."
  touched=1
  out="$(stop_all 2>&1)" || abort "what the last run in $demo left does not stop: $out"
  anything_runs && abort "processes of $demo run that this script cannot show it started. Stop them yourself"
  touched=0
  rm -rf -- "$demo"
  [ ! -e "$demo" ] || abort "$demo could not be removed"
fi
mkdir "$demo" || abort "$demo could not be made"
touched=1
token="$(date +%s)-$$-$RANDOM"
mkdir -p "$demo/work" "$config"
pd_marker_text "$demo" "$(/usr/bin/stat -f '%d:%i' "$demo")" "$uid" "$token" > "$marker"
date +%s > "$demo/run.started"
step

# The store at its caps, before the service starts: clean, and checked
node_bin="$(command -v node)" || abort "node is not installed"
seeded="$(env -i HOME="$demo" PATH=/usr/bin:/bin LANG=en_US.UTF-8 "$node_bin" "$here/seed-store.mjs" "$config")" || abort "the seed failed: $seeded"
say "$seeded"
expect="$(printf '%s\n' "$seeded" | sed -n 's/^SEEDED tasks=\([0-9]*\) messages=\([0-9]*\) reports=\([0-9]*\)$/\1 \2 \3/p')"
[ -n "$expect" ] || abort "the seed did not say what it wrote"
# "clean T M R" when the store reads whole without a notice, else a reason
store_state() {
  local f
  grep -q "^harness: .*\(could be read\|was read without\)" "$demo/harness.out" 2>/dev/null && { echo "a store notice in harness.out"; return 1; }
  for f in "$config"/harness-state.unread-*; do [ ! -e "$f" ] || { echo "the service set the store aside ($f)"; return 1; }; done
  /usr/bin/perl -MJSON::PP -e 'local $/; open my $h, "<", $ARGV[0] or do { print "the store cannot be read"; exit 2 };
    my $v = eval { JSON::PP->new->decode(<$h>) }; ref $v eq "HASH" or do { print "the store cannot be decoded"; exit 2 };
    defined $v->{notice} and do { print "a store notice"; exit 1 };
    printf "clean %d %d %d", scalar(keys %{ $v->{tasks} || {} }), scalar(keys %{ $v->{messages} || {} }), scalar(@{ $v->{reports} || [] })' "$config/harness-state.json"
}
s="$(store_state)" && [ "$s" = "clean $expect" ] || abort "the seeded store is not what the seed said ($s; expected clean $expect)"
cat > "$demo/perf.conf" <<EOF
mode=$load
redraw_hz=10
line_every=1.5
burst_every=40
burst_lines=60
tool_every=6
transcript_every=1.5
status_every=45
inbox_every=30
message_every=60
turn_seconds=90
EOF
step

# Through cockpit-demo, unedited guards, in a clean environment: its `services`
# mode copies the program and the stand-in and starts the runner and the
# service. The home is new, so there is no program yet and its --stop-background
# branch is never reached from here
[ ! -e "$bin" ] || abort "$bin is there before cockpit-demo copied it"
cockpit() { env -i HOME="$demo" PATH=/usr/bin:/bin:/usr/sbin:/sbin LANG=en_US.UTF-8 COCKPIT_DEMO_HOME="$demo" COCKPIT_DEMO_AGENT="$here/perf-agent.sh" COCKPIT_DEMO_PROGRAM="$program" /bin/bash "$repo/scripts/cockpit-demo/run.sh" "$1" >> "$results/cockpit.out" 2>&1; }
cockpit services || abort "cockpit-demo services failed (see $results/cockpit.out)"
# cockpit-demo waits 5 s for the sockets; a debug service reading a 5 MB store can take longer
n=0; until { [ -S "$config/runner.sock" ] && [ -S "$config/harness.sock" ]; } || [ $n -ge 60 ]; do n=$((n + 1)); /bin/sleep 1; done
age="$(run_age)"
record_proc runner "$(cat "$demo/runner.pid" 2>/dev/null || true)" "$bin --runner" "$age" || abort "the demo's runner did not start as this run's (see $demo/runner.out)"
record_proc harness "$(cat "$demo/harness.pid" 2>/dev/null || true)" "$bin --harness" "$age" || abort "the demo's service did not start as this run's (see $demo/harness.out)"
step

# The seed must have been read whole: a notice means the format moved on
/bin/sleep 3
s="$(store_state)" && [ "$s" = "clean $expect" ] || abort "the service did not read the seed whole ($s; expected clean $expect): update seed-store.mjs"
say "Store read whole: $(/usr/bin/stat -f %z "$config/harness-state.json") bytes, $(printf %s "$expect" | tr " " /) tasks / messages / reports"
# Memory and Slack stay off: a fresh home has them off; on means something turned them on
connectors_off() {
  /usr/bin/perl -MJSON::PP -e 'for my $f (@ARGV) { next unless -e $f; open my $h, "<", $f or exit 2; local $/;
    my $v = eval { JSON::PP->new->decode(<$h>) }; ref $v eq "HASH" or exit 2; exit 1 if $v->{on} || $v->{enabled} }' \
    "$config/memory-state.json" "$config/slack-state.json"
}
connectors_off || abort "the demo's memory or Slack state is on or unreadable"

# The stand-in, not a real agent: the harness starts `claude` in the account's
# login shell (-l -i -c), whose system files may put other folders first. The
# demo home's login files put its bin first again, and the shell is asked,
# before any session, which `claude` it would run
login_shell="$(/usr/bin/dscl . -read "/Users/$(id -un)" UserShell 2>/dev/null | sed -n 's/^UserShell: //p' || true)"
[ -f "$login_shell" ] || login_shell=/bin/zsh
case "${login_shell##*/}" in sh | bash | zsh | dash | ksh) ;; *) login_shell=/bin/zsh;; esac
for f in .zprofile .zlogin .bash_profile .profile; do
  # shellcheck disable=SC2016 # $HOME is the demo's, read by the login shell
  printf '%s\n' 'export PATH="$HOME/bin:/usr/bin:/bin:/usr/sbin:/sbin"' > "$demo/$f"
done
got="$(clean /usr/bin/perl -e 'alarm shift @ARGV; exec @ARGV or exit 127' 20 "$login_shell" -l -i -c 'command -v claude' </dev/null 2>/dev/null | tail -1 || true)"
[ "$got" = "$demo/bin/claude" ] || abort "the login shell ($login_shell) would run ${got:-no} claude, not the stand-in $demo/bin/claude"
step

# Window mode: display and Mac awake, the WebKit processes of the demo window noted
locked_now() {
  local a b r
  a="$(/usr/sbin/ioreg -n Root -d1 2>/dev/null)" || return 0
  b="$(/usr/sbin/ioreg -n Root -d1 -a 2>/dev/null)" || return 0
  pd_screen_locked "$a" "$b" && r=0 || r=$?
  [ $r -ne 1 ]
}
if [ "$mode" = window ]; then
  ( exec env -i /usr/bin/caffeinate -d -i -w "$$" ) &
  record_proc caffeinate "$!" "/usr/bin/caffeinate -d -i -w $$" || abort "caffeinate did not start"
  locked_now && abort "the screen is locked, or its state cannot be read"
  wk() { /bin/ps -axww -o pid=,command= 2>/dev/null; }
  wk_before="$(wk)" || abort "the process list cannot be read"
  before_wc="$(pd_pick_webkit "$wk_before" WebContent)"; before_gpu="$(pd_pick_webkit "$wk_before" GPU)"
  cockpit open || abort "cockpit-demo open failed (see $results/cockpit.out)"
  record_proc app "$(cat "$demo/app.pid" 2>/dev/null || true)" "$bin" "$(run_age)" || abort "the demo window did not start as this run's"
  # New since the window opened, one of each. That they belong to the demo
  # window is inferred from the timing; macOS does not show it to this script
  wc=""; gpu=""; n=0
  while [ $n -lt 60 ] && { [ -z "$wc" ] || [ -z "$gpu" ]; }; do
    /bin/sleep 1; n=$((n + 1))
    now_list="$(wk)" || abort "the process list cannot be read"
    wc="$(pd_pick_webkit "$now_list" WebContent | grep -vxF -f <(printf '%s\n' "$before_wc") || true)"
    gpu="$(pd_pick_webkit "$now_list" GPU | grep -vxF -f <(printf '%s\n' "$before_gpu") || true)"
  done
  [ "$(printf '%s' "$wc" | grep -c . || true)" = 1 ] && [ "$(printf '%s' "$gpu" | grep -c . || true)" = 1 ] || abort "the demo window's WebKit processes were not found one each (WebContent: ${wc:-none}; GPU: ${gpu:-none}). Close other web views and run again"
  proc_now "$wc"; record_proc wk_webcontent "$wc" "$now_cmd" || abort "WebKit process $wc is gone"
  proc_now "$gpu"; record_proc wk_gpu "$gpu" "$now_cmd" || abort "WebKit process $gpu is gone"
  printf 'webcontent=%s\ngpu=%s\n' "$wc" "$gpu" > "$demo/webkit.pids"
  say "Window: app $(rec_pid app), WebContent $wc, GPU $gpu (by timing)"
  step
fi

# The stand-ins, as sessions an outside supervisor starts (the seed allows it)
count_standins() { local snap; snap="$(/bin/ps -axww -o pid=,etime=,command=)" || { echo 0; return; }; pd_pids_of "$snap" "$standin" | grep -c . || true; }
for i in $(jot "$agents"); do
  name="perf $(printf %02d "$i")"
  out="$(cli "$PD_CLI_TIMEOUT_S" session_create "$(json profile claude cwd "$demo/work" name "$name" role "perf stand-in")" 2>&1)" || abort "session_create for $name failed: $(echo "$out" | head -c 300)"
  step
done
n=0; while [ "$(count_standins)" -lt "$agents" ] && [ $n -lt 60 ]; do /bin/sleep 1; n=$((n + 1)); done
have="$(count_standins)"
[ "$have" -ge "$agents" ] || abort "only $have of $agents stand-ins started (see $demo/harness.out)"
say "Stand-ins: $have"

# The driver and the sampler, clean, recorded by their exact command
( exec env -i HOME="$demo" PATH=/usr/bin:/bin:/usr/sbin:/sbin LANG=en_US.UTF-8 PERF_DEMO_HOME="$demo" /bin/bash "$here/run.sh" _drive "$token" >> "$demo/driver.out" 2>&1 ) &
record_proc driver "$!" "/bin/bash $here/run.sh _drive $token" || abort "the driver did not start"
( exec env -i HOME="$demo" PATH=/usr/bin:/bin:/usr/sbin:/sbin LANG=en_US.UTF-8 /bin/bash "$here/sample.sh" "$demo" "$csv" 5 >> "$demo/sampler.out" 2>&1 ) &
record_proc sampler "$!" "/bin/bash $here/sample.sh $demo $csv 5" || abort "the sampler did not start"

# The watch: round 1's aborts and the run's own processes, every 15 s, until
# the time is up (the watchdog keeps the Mac's limits, the budget and the deadline)
start=$(date +%s); end=$((start + minutes * 60)); [ "$end" -le "$deadline" ] || end=$deadline
idled=0; last_switches=""; switches_since=$start
say "Running until $(date -r "$end" +%H:%M:%S)"
while [ "$(date +%s)" -lt "$end" ]; do
  /bin/sleep 15 & wait $!
  el=$(( $(date +%s) - start ))
  step
  for p in harness runner driver sampler; do rec_ok "$p" || abort "the demo's $p is gone (see $demo/$p.out)"; done
  have="$(count_standins)"
  [ "$have" -ge "$agents" ] || abort "a stand-in ended: $have of $agents run"
  s="$(store_state)" || abort "the store: $s"
  connectors_off || abort "the demo's memory or Slack state is on or unreadable"
  if [ -n "$idle_after" ] && [ $idled = 0 ] && [ $el -ge $((idle_after * 60)) ]; then
    sed -i '' 's/^mode=.*/mode=idle/' "$demo/perf.conf"; idled=1; say "Load: idle from now"
  fi
  if [ "$mode" = window ]; then
    locked_now && abort "the screen locked, or its state cannot be read"
    for p in app wk_webcontent wk_gpu caffeinate; do rec_ok "$p" || abort "the window's $p process is gone"; done
    front_pid="$(lsappinfo info -only pid "$(lsappinfo front)" 2>/dev/null | sed -n 's/.*"pid"=\([0-9]*\).*/\1/p' || true)"
    [ "$front_pid" = "$(rec_pid app)" ] || abort "the demo window is not in front (front pid ${front_pid:-unknown}); it must stay uncovered and untouched"
    # The page's own readings arrive with MCR-338 (sample.sh's page_* columns): used when present
    page="$(tail -1 "$csv" | awk -F, -v h="$(head -1 "$csv")" 'BEGIN { n = split(h, c, ","); for (i = 1; i <= n; i++) at[c[i]] = i } { print $(at["page_hidden"]) "," $(at["page_switches"]) }')"
    [ "${page%,*}" = 1 ] && abort "the page reports itself hidden (throttled)"
    sw="${page#*,}"
    if [ -n "$sw" ]; then
      if [ "$sw" != "$last_switches" ]; then last_switches="$sw"; switches_since=$(date +%s)
      elif [ $(( $(date +%s) - switches_since )) -gt 150 ]; then abort "the page driver stopped switching sessions"; fi
    fi
  fi
  if [ $((el % 60)) -lt 15 ]; then say "ok $((el / 60)) min: $(tail -1 "$csv" | cut -d, -f1-3)"; fi
done
say "DONE"
