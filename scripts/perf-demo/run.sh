#!/bin/bash
# The perf bench of performance round 2 (MCR-331, epic MCR-329): an isolated
# demo with a store at its caps, N stand-in agents that load the harness as
# hosted agents do, and a sampler. See README.md next to this file.
#
#   scripts/perf-demo/run.sh check                 is the Mac free for a run? Prints the readings; exit 0 free, 1 not
#   scripts/perf-demo/run.sh build                 the release demo program (the owner's word "build")
#   scripts/perf-demo/run.sh build --debug         the debug demo program, for a smoke run
#   scripts/perf-demo/run.sh services [options]    service, runner and agents, no window
#   scripts/perf-demo/run.sh window [options]      the same with the demo window, round 1's rules
#   scripts/perf-demo/run.sh mode busy|idle        change the load of a running bench
#   scripts/perf-demo/run.sh stop                  stop everything the bench started
#
# Options: --agents N (25), --minutes M (services 10, window 60), --load busy|idle
# (busy), --idle-after M (switch to idle after M minutes), --write-budget-gb N
# (state-file bytes written before the run aborts; default 8 per 10 minutes),
# --debug (services only, a smoke run: the debug program, at most 5 agents and
# 2 minutes).
#
# One run per operator go. A run starts only on a free Mac (run.sh check) and
# never builds: the programs are built once, by `build`, and a run refuses a
# program older than the sources.
#
# Environment: PERF_DEMO_HOME (/tmp/mcr-perf-demo), PERF_DEMO_RESULTS (the
# folder for this run's CSV and logs; default /tmp/mcr-perf-demo-results/<time>-<mode>).
#
# It starts through scripts/cockpit-demo/run.sh, whose guards it reuses: a home
# outside yours, env -i, Library/LaunchAgents a regular file, background.state
# "stopped". On top: it never runs in CI, wipes only a home it made itself,
# stops processes by pid file only when their command is the demo's own, never
# calls --stop-background (that path reads launchd), and checks that the live
# runner's start time is the same after the run as before.
set -eu
repo="$(cd "$(dirname "$0")/../.." && pwd)"
here="$repo/scripts/perf-demo"
demo="${PERF_DEMO_HOME:-/tmp/mcr-perf-demo}"
bin="$demo/agent-mcr-demo"
config="$demo/Library/Application Support/agent-mcr"
release_target="$repo/src-tauri/target/perf-demo"
release_program="$release_target/release/agent-mcr"
marker="$demo/.mcr-perf-demo-home"
debug_program="$release_target/debug/agent-mcr"

# The limits of a run (MCR-348). The operator has not accepted these numbers
# yet: change them here, nowhere else
MAX_LOAD1=8                   # 1-minute load average above this: the Mac is not free
MAX_SWAP_PCT=50               # swap in use above this per cent of the swap file: not free
BUSY_PROGRAMS="cargo rustc"   # a process of one of these names: a build runs, not free
BUSY_NODE_ARGS="vitest"       # a node process with this in its arguments: a test run, not free
DEBUG_MAX_AGENTS=5            # --debug is for a smoke run only
DEBUG_MAX_MINUTES=2
DRIVER_PARALLEL=4             # task_assign programs the driver runs at once
WRITE_BUDGET_GB_PER_10_MIN=8  # default --write-budget-gb, scaled with --minutes (1 GB = 10^9 bytes)
# The demo's clean environment, as cockpit-demo's `clean`
clean() { env -i HOME="$demo" PATH="$demo/bin:/usr/bin:/bin:/usr/sbin:/sbin" SHELL=/bin/zsh USER="$(id -un)" LOGNAME="$(id -un)" LANG=en_US.UTF-8 TERM=xterm-256color COCKPIT_DEMO_BIN="$bin" "$@"; }
say() { echo "$(date +%H:%M:%S) $*" | tee -a "${log:-/dev/null}"; }

[ -z "${CI:-}${GITHUB_ACTIONS:-}" ] || { echo "Refused: the perf demo never runs in CI."; exit 1; }
[ "$(uname -s)" = Darwin ] || { echo "The perf demo runs on macOS only."; exit 1; }

# The demo home: absolute, outside the person's home and not holding it (as cockpit-demo checks)
real_home="$(cd "$(eval echo "~$(id -un)")" && pwd -P)"
case "$demo" in /*) ;; *) echo "PERF_DEMO_HOME must be an absolute path"; exit 1;; esac
mkdir -p "$(dirname "$demo")"
demo_real="$(cd "$(dirname "$demo")" && pwd -P)/$(basename "$demo")"
case "$demo_real/" in "$real_home/"*|"/") echo "Refused: the demo home ($demo_real) must be outside your home folder ($real_home)"; exit 1;; esac
case "$real_home/" in "$demo_real/"*) echo "Refused: the demo home ($demo_real) must not hold your home folder"; exit 1;; esac

# Whether a pid runs the demo's program, or a script of this bench for this home
ours() { case "$(ps -p "$1" -o command= 2>/dev/null)" in "$bin"|"$bin "*) return 0;; *) return 1;; esac; }
ours_script() { case "$(ps -p "$1" -o command= 2>/dev/null)" in *"$here/$2"*"$demo"*) return 0;; *) return 1;; esac; }
pid_in() { cat "$demo/$1.pid" 2>/dev/null || echo 0; }
running_any() { pgrep -f "^$bin( --runner| --harness)?\$" >/dev/null 2>&1; }

# The live runner(s), with their start times: the demo must leave them as they are
live_runners() { ps -axo pid=,lstart=,command= | awk -v bin="$bin" '$NF == "--runner" && index($0, "/agent-mcr --runner") && !index($0, bin)' | sed 's/  */ /g'; }

# Whether the Mac is free for a run: the load, swap and build and test
# processes against the limits above. Sets `why` to what is over; with
# `show`, prints every reading and the verdict
free_mac() {
  why=""
  load1="$(sysctl -n vm.loadavg | awk '{ print $2 }')"
  swap="$(sysctl -n vm.swapusage | awk '{ for (i = 1; i < NF; i++) { if ($i == "total") t = $(i + 2); if ($i == "used") u = $(i + 2) }
    tv = t + 0; uv = u + 0; if (t ~ /G$/) tv *= 1024; if (u ~ /G$/) uv *= 1024
    printf "%.0f %.0f %.0f", uv, tv, (tv > 0 ? uv * 100 / tv : 0) }')"
  swap_pct="${swap##* }"
  awk -v a="$load1" -v b="$MAX_LOAD1" 'BEGIN { exit !(a > b) }' && why="$why load $load1 > $MAX_LOAD1;"
  [ "$swap_pct" -gt "$MAX_SWAP_PCT" ] && why="$why swap ${swap_pct} % > $MAX_SWAP_PCT %;"
  busy=""
  for p in $BUSY_PROGRAMS; do
    n="$(pgrep -x "$p" 2>/dev/null | grep -c . || true)"
    [ "$n" -gt 0 ] && busy="$busy $p ($n)"
  done
  for a in $BUSY_NODE_ARGS; do
    n="$(pgrep -f "(^|/)node( |\$).*$a" 2>/dev/null | grep -c . || true)"
    [ "$n" -gt 0 ] && busy="$busy node $a ($n)"
  done
  [ -n "$busy" ] && why="$why running:$busy;"
  if [ "${1:-}" = show ]; then
    echo "1-minute load average: $load1 (limit $MAX_LOAD1; $(sysctl -n hw.ncpu) cores)"
    echo "swap used: ${swap%% *} of $(echo "$swap" | awk '{ print $2 }') MB, $swap_pct % (limit $MAX_SWAP_PCT %)"
    echo "build and test processes ($BUSY_PROGRAMS; node with $BUSY_NODE_ARGS):${busy:- none}"
    if [ -z "$why" ]; then echo "Verdict: free"; else echo "Verdict: not free:$why"; fi
  fi
  [ -z "$why" ]
}

# The first source file newer than a program, if any: a run never builds, so
# it refuses a program that does not match the sources
stale() {
  find "$repo/src-tauri/src" "$repo/src-tauri/Cargo.toml" "$repo/src-tauri/Cargo.lock" "$repo/src-tauri/tauri.conf.json" \
    "$repo/src-tauri/tauri.macos.conf.json" "$repo/src" "$repo/packages" -type f -newer "$1" 2>/dev/null | head -1
}

stop_all() {
  # The bench's own scripts first, so nothing starts or assigns again
  for name in driver sampler; do
    p="$(pid_in "$name")"
    case "$name" in driver) s=run.sh;; sampler) s=sample.sh;; esac
    [ "$p" -gt 0 ] 2>/dev/null && ours_script "$p" "$s" && kill "$p" 2>/dev/null || true
  done
  p="$(pid_in caffeinate)"
  [ "$p" -gt 0 ] 2>/dev/null && ps -p "$p" -o command= 2>/dev/null | grep -q '^caffeinate -d -i' && kill "$p" 2>/dev/null || true
  # The service before the runner: it would start the runner again
  for name in app harness runner; do
    p="$(pid_in "$name")"
    if [ "$p" -gt 0 ] 2>/dev/null && ours "$p"; then
      kill "$p" 2>/dev/null || true
      n=0; while ours "$p" && [ $n -lt 30 ]; do n=$((n+1)); /bin/sleep 0.1; done
    fi
  done
  # What an earlier run left without a pid file: only the demo's program path
  pkill -f "^$bin( --runner| --harness)?\$" 2>/dev/null || true
  # The stand-ins: their command line holds the demo's `claude`
  pkill -f "^/usr/bin/perl -x $demo/bin/claude( |\$)" 2>/dev/null || true
  rm -f "$demo"/*.pid
}

cmd="${1:-}"; [ $# -gt 0 ] && shift
case "$cmd" in
check)
  # Reads only: nothing is started, written or removed
  free_mac show && exit 0
  exit 1
  ;;
stop)
  stop_all
  echo "Perf demo stopped. Its folder stays: $demo"
  exit 0
  ;;
mode)
  m="${1:-}"
  case "$m" in busy|idle) ;; *) echo "usage: run.sh mode busy|idle"; exit 2;; esac
  [ -f "$demo/perf.conf" ] || { echo "No perf demo in $demo"; exit 1; }
  sed -i '' "s/^mode=.*/mode=$m/" "$demo/perf.conf"
  echo "Load: $m"
  exit 0
  ;;
build)
  # The owner's word: the release program, in its own target folder, never
  # target/release (in the main checkout that holds the live bundle). With
  # --debug, the debug program for smoke runs, in the same folder. Built once
  # here: a run never builds
  profile=release
  case "${1:-}" in --debug) profile=debug;; "") ;; *) echo "usage: run.sh build [--debug]"; exit 2;; esac
  case "$release_target" in "$repo/src-tauri/target") echo "Refused: the shared target folder"; exit 1;; esac
  [ -d "$repo/node_modules" ] || { echo "Run npm install in $repo first"; exit 1; }
  (cd "$repo" && npm run build >/dev/null)
  window_config="$(cd "$repo/src-tauri" && node -e '
    const fs = require("fs");
    const w = JSON.parse(fs.readFileSync("tauri.macos.conf.json", "utf8")).app.windows[0];
    process.stdout.write(JSON.stringify({ ...w, title: "PERF DEMO - separate home, not your live app", width: 1400, height: 900, resizable: false }));
  ')"
  flag=""; [ "$profile" = release ] && flag=--release
  (cd "$repo/src-tauri" && CARGO_TARGET_DIR="$release_target" TAURI_CONFIG="{\"identifier\":\"cc.lambdahouse.agent-mcr.perfdemo\",\"productName\":\"Agent MCR perf demo\",\"app\":{\"windows\":[$window_config]}}" cargo build $flag)
  echo "Built: $release_target/$profile/agent-mcr"
  exit 0
  ;;
_drive)
  # The driver (started by this script under env -i): every few seconds, a
  # task for each stand-in that is idle with none open, while the load is busy
  every="${1:-5}"; parallel="${3:-4}"; n=0
  words="store write session list harness service runner terminal screen hook task message report review branch commit gate build test lint"
  # One line per cycle in driver.out: how long session_list and the assigns took
  # (a slow service shows here first) and how many tasks went out
  while ours "$(pid_in harness)"; do
    if grep -q '^mode=busy' "$demo/perf.conf" 2>/dev/null; then
      t0=$(date +%s)
      ids="$("$bin" --supervisor-tool session_list '{}' 2>/dev/null | /usr/bin/perl -MJSON::PP -e '
        my $v = eval { JSON::PP->new->decode(join "", <STDIN>) } or exit 0;
        for my $s (@{ $v->{sessions} // [] }) {
          next unless ($s->{name} // "") =~ /^perf \d+$/ && !defined $s->{exit};
          print "$s->{id}\n" if ($s->{state} // "") eq "idle" && !($s->{openTasks} // 0);
        }')"
      # A few at a time: one task_assign can take seconds (it builds the
      # session list, writes the store and types), so one after the other
      # leaves the last stand-ins idle for minutes, and all at once started up
      # to 25 programs together (MCR-348). Groups of `parallel`, each waited for
      t1=$(date +%s); : > "$demo/driver.cycle"; running=0
      for id in $ids; do
        n=$((n+1))
        text="perf-demo task $n: $(for i in $(jot 300); do set -- $words; shift $((RANDOM % 20)); printf '%s ' "$1"; done)"
        ( if "$bin" --supervisor-tool task_assign "{\"session\":\"$id\",\"text\":\"$text\"}" >/dev/null 2>&1; then echo ok; else echo refused; fi >> "$demo/driver.cycle" ) &
        running=$((running+1))
        if [ "$running" -ge "$parallel" ]; then wait; running=0; fi
      done
      wait
      echo "$(date +%H:%M:%S) session_list $((t1 - t0)) s, assigned $(grep -c '^ok' "$demo/driver.cycle"), refused $(grep -c '^refused' "$demo/driver.cycle") in $(( $(date +%s) - t1 )) s"
    fi
    /bin/sleep "$every"
  done
  exit 0
  ;;
services|window) ;;
*)
  awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "$0"
  exit 2
  ;;
esac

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
case "$load" in busy|idle) ;; *) echo "--load busy|idle"; exit 2;; esac
[ -n "$budget_gb" ] || budget_gb="$(awk -v g="$WRITE_BUDGET_GB_PER_10_MIN" -v m="$minutes" 'BEGIN { printf "%.1f", g * m / 10 }')"
case "$budget_gb" in ''|*[!0-9.]*|*.*.*) echo "--write-budget-gb takes a number"; exit 2;; esac
if [ "$debug" = 1 ]; then
  [ "$mode" = services ] || { echo "Refused: the window mode measures the release program only (run.sh build)"; exit 1; }
  [ "$agents" -le "$DEBUG_MAX_AGENTS" ] && [ "$minutes" -le "$DEBUG_MAX_MINUTES" ] || { echo "Refused: --debug is a smoke run, at most $DEBUG_MAX_AGENTS agents and $DEBUG_MAX_MINUTES minutes. More takes the release program (the owner's run.sh build)"; exit 1; }
  program="$debug_program"
  [ -x "$program" ] || { echo "No debug demo program at $program. Build it once first: run.sh build --debug"; exit 1; }
else
  program="$release_program"
  [ -x "$program" ] || { echo "No release demo program at $program. Building it is the owner's step: run.sh build. For a smoke run of the services mode: --debug"; exit 1; }
fi
newer="$(stale "$program")"
how="run.sh build --debug"; [ "$debug" = 1 ] || how="run.sh build, the owner's step"
[ -z "$newer" ] || { echo "Refused: $newer is newer than $program. A run never builds: build it again first ($how)"; exit 1; }

# The Mac must be free, before anything of the demo is touched
free_mac show || { echo "Refused: the Mac is not free for a run (limits at the top of $0)"; exit 1; }
running_any && { echo "A demo of $demo runs. Stop it first: $0 stop"; exit 1; }

# A fresh home every run: the seed must be read before the service writes.
# Only a home this script made is wiped
if [ -e "$demo" ]; then
  [ -f "$marker" ] || { echo "Refused: $demo exists and is not a perf demo home made by this script. Remove it yourself or set PERF_DEMO_HOME."; exit 1; }
  stop_all
  rm -rf "$demo"
fi
mkdir -p "$demo/work" "$config"
echo "Made by scripts/perf-demo/run.sh; wiped by its next run." > "$marker"

results="${PERF_DEMO_RESULTS:-/tmp/mcr-perf-demo-results/$(date +%Y%m%d-%H%M%S)-$mode}"
mkdir -p "$results"
log="$results/run.log"
csv="$results/samples.csv"
before="$(live_runners)"
say "Perf demo $mode: $agents agents, $minutes min, load $load${idle_after:+, idle after $idle_after min}, program ${program:-debug build}"
say "Live runners before: ${before:-none}"
say "Write budget: $budget_gb GB of state-file writes (the run aborts past it)"

finish() {
  status=$?
  trap - EXIT INT TERM
  set +e
  stop_all
  for f in harness.out runner.out app.out; do [ -f "$demo/$f" ] && cp "$demo/$f" "$results/$f"; done
  after="$(live_runners)"
  say "Live runners after: ${after:-none}"
  if [ "$before" != "$after" ]; then say "FAIL: a live runner's start time or pid changed during the run"; status=1; fi
  if [ -s "$csv" ]; then
    say "Rows: $(($(wc -l < "$csv") - 1)) in $csv"
    awk -F, 'NR == 1 { for (i = 1; i <= NF; i++) c[$i] = i; next }
      { n++; for (k in want) { v = $(c[k]); if (v != "") { s[k] += v; m[k] = (v > m[k] ? v : m[k]); cnt[k]++ } } last = $0; lw = $(c["state_writes"]); le = $(c["elapsed_s"]) }
      BEGIN { split("service_cpu_pct runner_cpu_pct app_cpu_pct webcontent_cpu_pct gpu_cpu_pct agents_cpu_pct service_footprint_mb runner_footprint_mb app_footprint_mb webcontent_footprint_mb gpu_footprint_mb state_size_mb", a, " "); for (i in a) want[a[i]] = 1 }
      END { for (k in want) if (cnt[k]) printf "  %-26s mean %8.1f  max %8.1f\n", k, s[k] / cnt[k], m[k];
        if (le > 0) printf "  state-file writes: %d in %d s, %.1f a minute\n", lw, le, lw * 60 / le }' "$csv" | sort | tee -a "$log"
  fi
  say "Results: $results"
  exit $status
}
trap finish EXIT
trap 'say "Interrupted"; exit 130' INT TERM
abort() { say "ABORT: $*"; exit 2; }

# The store at its caps, before the service starts
node "$here/seed-store.mjs" "$config" | tee -a "$log"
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

# Through cockpit-demo, unedited guards: its `services` mode copies the program
# and the stand-in and starts the runner and the service
COCKPIT_DEMO_HOME="$demo" COCKPIT_DEMO_AGENT="$here/perf-agent.sh" COCKPIT_DEMO_PROGRAM="$program" \
  "$repo/scripts/cockpit-demo/run.sh" services 2>&1 | tail -3 | tee -a "$log"
# cockpit-demo waits 5 s for the sockets; a debug service reading a 5 MB store can take longer
n=0; until { [ -S "$config/runner.sock" ] && [ -S "$config/harness.sock" ]; } || [ $n -ge 60 ]; do n=$((n+1)); /bin/sleep 1; done
ours "$(pid_in harness)" && ours "$(pid_in runner)" || abort "the demo's service or runner did not start"

# The seed must have been read whole: a notice means the format moved on
/bin/sleep 3
notice() {
  grep -q "^harness: .*\(could be read\|was read without\)" "$demo/harness.out" 2>/dev/null && return 0
  ls "$config"/harness-state.unread-* >/dev/null 2>&1 && return 0
  /usr/bin/perl -MJSON::PP -e 'local $/; my $v = JSON::PP->new->decode(<STDIN>); exit(defined $v->{notice} ? 0 : 1)' < "$config/harness-state.json"
}
notice && abort "the service reported a store notice: the seed no longer matches the store format (see $demo/harness.out); update seed-store.mjs"
say "Store read whole: $(stat -f %z "$config/harness-state.json") bytes"

# Window mode: display and Mac awake, the WebKit processes of the demo window noted
if [ "$mode" = window ]; then
  caffeinate -d -i -w $$ &
  echo $! > "$demo/caffeinate.pid"
  locked() { ioreg -n Root -d1 | grep -q '"IOConsoleLocked" = Yes' || ioreg -n Root -d1 -a | grep -q CGSSessionScreenIsLocked; }
  locked && abort "the screen is locked"
  webkit() { ps -axo pid=,command= | awk '/com\.apple\.WebKit\.(WebContent|GPU)/ && !/awk/ { print $1 }' | sort; }
  wk_before="$(webkit)"
  COCKPIT_DEMO_HOME="$demo" "$repo/scripts/cockpit-demo/run.sh" open 2>&1 | tail -2 | tee -a "$log"
  ours "$(pid_in app)" || abort "the demo window did not start"
  wc=""; gpu=""; n=0
  while [ $n -lt 60 ] && { [ -z "$wc" ] || [ -z "$gpu" ]; }; do
    /bin/sleep 1; n=$((n+1))
    new="$(comm -13 <(echo "$wk_before") <(webkit))"
    wc="$(for p in $new; do ps -p "$p" -o command= | grep -q WebContent && echo "$p"; done)"
    gpu="$(for p in $new; do ps -p "$p" -o command= | grep -q 'WebKit.GPU' && echo "$p"; done)"
  done
  [ "$(echo "$wc" | grep -c .)" = 1 ] && [ "$(echo "$gpu" | grep -c .)" = 1 ] || abort "the demo window's WebKit processes were not found one each (WebContent: ${wc:-none}; GPU: ${gpu:-none}). Close other web views and run again"
  printf 'webcontent=%s\ngpu=%s\n' "$wc" "$gpu" > "$demo/webkit.pids"
  say "Window: app $(pid_in app), WebContent $wc, GPU $gpu"
fi

# The stand-ins, as sessions an outside supervisor starts (the seed allows it)
for i in $(jot "$agents"); do
  name="perf $(printf %02d "$i")"
  out="$(clean "$bin" --supervisor-tool session_create "{\"profile\":\"claude\",\"cwd\":\"$demo/work\",\"name\":\"$name\",\"role\":\"perf stand-in\"}" 2>&1)" || abort "session_create for $name failed: $(echo "$out" | head -c 300)"
done
n=0; while [ "$(pgrep -f "^/usr/bin/perl -x $demo/bin/claude" | grep -c . || true)" -lt "$agents" ] && [ $n -lt 60 ]; do /bin/sleep 1; n=$((n+1)); done
have="$(pgrep -f "^/usr/bin/perl -x $demo/bin/claude" | grep -c . || true)"
[ "$have" -ge "$agents" ] || abort "only $have of $agents stand-ins started (see $demo/harness.out)"
say "Stand-ins: $have"

# The driver and the sampler
( exec env -i PERF_DEMO_HOME="$demo" HOME="$demo" PATH="$demo/bin:/usr/bin:/bin:/usr/sbin:/sbin" LANG=en_US.UTF-8 COCKPIT_DEMO_BIN="$bin" /bin/bash "$here/run.sh" _drive 5 "$demo" "$DRIVER_PARALLEL" >> "$demo/driver.out" 2>&1 ) &
echo $! > "$demo/driver.pid"
( exec env -i HOME="$demo" PATH="/usr/bin:/bin:/usr/sbin:/sbin" LANG=en_US.UTF-8 /bin/bash "$here/sample.sh" "$demo" "$csv" 5 >> "$demo/sampler.out" 2>&1 ) &
echo $! > "$demo/sampler.pid"
# Stopped by pid at the end: no job notice from bash then
disown -a

# The watch: round 1's aborts, every 15 s, until the time is up
start=$(date +%s); end=$((start + minutes * 60)); idled=0; last_switches=""; switches_since=$start
say "Running until $(date -r "$end" +%H:%M:%S)"
while [ "$(date +%s)" -lt "$end" ]; do
  /bin/sleep 15
  el=$(( $(date +%s) - start ))
  for name in harness runner; do ours "$(pid_in "$name")" || abort "the demo's $name is gone"; done
  ours_script "$(pid_in sampler)" sample.sh || abort "the sampler stopped (see $demo/sampler.out)"
  have="$(pgrep -f "^/usr/bin/perl -x $demo/bin/claude" | grep -c . || true)"
  [ "$have" -ge "$agents" ] || abort "a stand-in ended: $have of $agents run"
  notice && abort "the service reported a store notice"
  free_mac || abort "the Mac is not free any more:$why"
  written="$(awk '{ print $2 }' "$demo/sample-state-writes" 2>/dev/null || true)"
  awk -v w="${written:-0}" -v b="$budget_gb" 'BEGIN { exit !(w > b * 1e9) }' && abort "the state file's writes passed the budget of $budget_gb GB"
  if [ -n "$idle_after" ] && [ $idled = 0 ] && [ $el -ge $((idle_after * 60)) ]; then
    sed -i '' 's/^mode=.*/mode=idle/' "$demo/perf.conf"; idled=1; say "Load: idle from now"
  fi
  if [ "$mode" = window ]; then
    locked && abort "the screen locked"
    ours "$(pid_in app)" || abort "the demo window's process is gone"
    for p in "$wc" "$gpu"; do kill -0 "$p" 2>/dev/null || abort "WebKit process $p is gone"; done
    front_pid="$(lsappinfo info -only pid "$(lsappinfo front)" 2>/dev/null | sed -n 's/.*"pid"=\([0-9]*\).*/\1/p')"
    [ "$front_pid" = "$(pid_in app)" ] || abort "the demo window is not in front (front pid ${front_pid:-unknown}); it must stay uncovered and untouched"
    # The page's own readings arrive with MCR-338 (sample.sh's page_* columns): used when present
    page="$(tail -1 "$csv" | awk -F, -v h="$(head -1 "$csv")" 'BEGIN { n = split(h, c, ","); for (i = 1; i <= n; i++) at[c[i]] = i } { print $(at["page_hidden"]) "," $(at["page_switches"]) }')"
    [ "${page%,*}" = 1 ] && abort "the page reports itself hidden (throttled)"
    sw="${page#*,}"
    if [ -n "$sw" ]; then
      if [ "$sw" != "$last_switches" ]; then last_switches="$sw"; switches_since=$(date +%s)
      elif [ $(( $(date +%s) - switches_since )) -gt 150 ]; then abort "the page driver stopped switching sessions"; fi
    fi
  fi
  [ $((el % 60)) -lt 15 ] && say "ok $((el / 60)) min: $(tail -1 "$csv" | cut -d, -f1-3)"
done
say "DONE"
