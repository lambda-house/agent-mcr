#!/bin/bash
# The perf bench of performance round 2 (MCR-331, epic MCR-329): an isolated
# demo with a store at its caps, N stand-in agents that load the harness as
# hosted agents do, and a sampler. See README.md next to this file.
#
#   scripts/perf-demo/run.sh check                 is the Mac free for a run? Reads only; exit 0 free, 1 not
#   scripts/perf-demo/run.sh selftest              the checks against fake readings and waiting scripts
#   scripts/perf-demo/run.sh build [--debug]       the demo program (the owner's word "build"); only on a free Mac
#   scripts/perf-demo/run.sh services [options]    service, runner and agents, no window
#   scripts/perf-demo/run.sh window [options]      the same with the demo window, round 1's rules
#
# Options: --agents N (25), --minutes M (services 10, window 60), --load
# busy|idle (busy), --idle-after M, --write-budget-gb N (bytes written to disk
# by anything during the run; default 8 per 10 minutes), --debug (services
# only, a smoke run: the debug program, at most 5 agents and 2 minutes).
#
# One run per operator go. The command is the run's one owner: it makes a fresh
# home (mktemp -d below /private/tmp/mcr-perf), starts the run, watches it,
# stops everything it started and returns only then. A reaper beside it stops
# the run when the owner dies or its watch stalls. Results go to a new folder
# below /private/tmp/mcr-perf-results. The runner and the service start through
# scripts/cockpit-demo/run.sh, whose guards apply unchanged.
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
  check | build | services | window | _drive | _reap) ;;
  *) usage; exit 2;;
esac
[ -z "${CI:-}${GITHUB_ACTIONS:-}" ] || refuse "the perf demo never runs in CI."
[ "$(uname -s)" = Darwin ] || refuse "the perf demo runs on macOS only."

free_mac() { pd_free_mac "$@"; }
disk_written() { pd_disk_written; }
procs() { local p; p="$(pd_read_procs)" && pd_ps_valid etime "$p" && printf '%s\n' "$p"; }
live_runners() { local p; p="$(/bin/ps -axww -o pid=,lstart=,command= 2>/dev/null)" && pd_ps_valid lstart "$p" && pd_live_runners "$p" "$PD_RUNS/"; }
min_free=$(( PD_MIN_FREE_GB * 1000000000 ))

# What a run needs before it writes anything: a free Mac with room for the
# budget, no process of an earlier run, and the live runners readable. Lists
# earlier runs' folders for the operator to remove
preflight() {
  local ok=0 snap left d
  free_mac "$1" "${2:-0}" || ok=1
  if snap="$(procs)"; then
    left="$(pd_mentions "$snap" "$PD_RUNS/")"
    if [ -n "$left" ]; then echo "Processes of an earlier run still run (pids $(printf '%s\n' "$left" | paste -sd' ' -)): stop them by hand"; ok=1; fi
  else echo "The process list cannot be read"; ok=1; fi
  live_runners >/dev/null || { echo "The live runners cannot be read"; ok=1; }
  for d in "$PD_RUNS"/run-* /private/tmp/mcr-perf-demo; do
    [ ! -e "$d" ] || echo "Left by an earlier run, to remove by hand: $d"
  done
  return $ok
}

case "$cmd" in
check)
  budget="$(pd_budget_bytes "$(pd_default_budget 10)")"
  preflight $((budget + min_free)) 1 && exit 0
  exit 1
  ;;
build)
  # The owner's word, and only on a free Mac: the program, offline, in its own
  # target folder (never target/release, which holds the live bundle there)
  profile=release
  case "${1:-}" in --debug) profile=debug;; "") ;; *) echo "usage: run.sh build [--debug]"; exit 2;; esac
  free_mac "$min_free" 1 || refuse "the Mac is not free for a build"
  [ -d "$repo/node_modules" ] || refuse "run npm install in $repo first"
  (cd "$repo" && npm run build >/dev/null)
  window_config="$(cd "$repo/src-tauri" && node -e '
    const fs = require("fs");
    const w = JSON.parse(fs.readFileSync("tauri.macos.conf.json", "utf8")).app.windows[0];
    process.stdout.write(JSON.stringify({ ...w, title: "PERF DEMO - separate home, not your live app", width: 1400, height: 900, resizable: false }));
  ')"
  flag=""; [ "$profile" = release ] && flag=--release
  (cd "$repo/src-tauri" && CARGO_TARGET_DIR="$repo/src-tauri/target/perf-demo" TAURI_CONFIG="{\"identifier\":\"cc.lambdahouse.agent-mcr.perfdemo\",\"productName\":\"Agent MCR perf demo\",\"app\":{\"windows\":[$window_config]}}" cargo build $flag --locked --offline)
  echo "Built: $repo/src-tauri/target/perf-demo/$profile/agent-mcr"
  exit 0
  ;;
esac

# --- A run's names (the driver gets its home as an argument) ---------------

# The run's names; `ours`: the commands of every process this run starts (the
# home's program and stand-in, its driver, sampler and caffeinate). The stop
# and the reaper signal only processes of these commands started since the
# run's start, each read again just before its signal. $1 home, $2 results, $3 owner pid
set_home() {
  home="$1"; bin="$home/agent-mcr-demo"; config="$home/Library/Application Support/agent-mcr"
  standin="/usr/bin/perl -x $home/bin/claude"
  drive_cmd="/bin/bash $here/run.sh _drive $home"
  sample_cmd="/bin/bash $here/sample.sh $home ${2:-}"
  caff_cmd="/usr/bin/caffeinate -d -i -w ${3:-}"
  ours=("$bin" "$standin" "$drive_cmd" "$sample_cmd" "$caff_cmd")
}

if [ "$cmd" = _reap ]; then
  # The reaper (lib.sh's pd_reaper), started by the owner in a session of its
  # own: owner pid, owner start time, home, results, run start, hard
  # deadline, disk counter at the start, budget bytes, free bytes needed
  if ! { [ $# = 9 ] && pd_run_home "$3" && case "$4" in "$PD_RESULTS"/?*) true;; *) false;; esac; }; then refuse "the reaper runs only for a run"; fi
  set_home "$3" "$4" "$1"
  pd_reaper "$1" "$2" "$home/heartbeat" "$PD_HEARTBEAT_MAX_S" "$6" "$7" "$8" "$9" "$4/reaper.log" "$5" "${ours[@]}"
  exit 0
fi
clean() { env -i HOME="$home" PATH="$home/bin:/usr/bin:/bin:/usr/sbin:/sbin" SHELL=/bin/zsh USER="$(id -un)" LOGNAME="$(id -un)" LANG=en_US.UTF-8 TERM=xterm-256color COCKPIT_DEMO_BIN="$bin" "$@"; }
# One CLI call of the demo program: clean, and killed by SIGALRM after the limit
cli() { local t="$1"; shift; clean /usr/bin/perl -e 'alarm shift @ARGV; exec @ARGV or exit 127' "$t" "$bin" --supervisor-tool "$@"; }
json() { /usr/bin/perl -MJSON::PP -e 'my %h = @ARGV; print JSON::PP->new->canonical->encode(\%h)' "$@"; }
# Whether the owner's heartbeat is at most PD_HEARTBEAT_MAX_S old
beat_fresh() { local m; m="$(/usr/bin/stat -f %m "$home/heartbeat" 2>/dev/null)" || return 1; [ $(( $(date +%s) - m )) -le "$PD_HEARTBEAT_MAX_S" ]; }

if [ "$cmd" = _drive ]; then
  # The driver, started by the owner: every 5 s while the load is busy, a task
  # for each stand-in that is idle with none open, at most PD_DRIVER_PARALLEL
  # at a time. It ends with the owner's heartbeat, and after three failed
  # session lists in a row (the owner then aborts the run)
  pd_run_home "${1:-}" && [ -d "$1" ] && [ ! -L "$1" ] || refuse "the driver runs only in a run's home"
  [ -z "${AGENT_MCR_HARNESS:-}" ] || refuse "the driver runs only in the clean environment the owner gives it"
  set_home "$1"
  mkdir "$home/driver.lock" 2>/dev/null || refuse "a driver of this run is already there"
  words="store write session list harness service runner terminal screen hook task message report review branch commit gate build test lint"
  cycle=0; fails=0
  # shellcheck disable=SC2329,SC2086 # called through pd_batch; one word each
  assign() {
    local text i
    text="perf-demo task $cycle-$1: $(for i in $(jot 300); do set -- $words; shift $((RANDOM % 20)); printf '%s ' "$1"; done)"
    if cli "$PD_CLI_TIMEOUT_S" task_assign "$(json session "$1" text "$text")" >/dev/null 2>&1; then echo ok; else echo refused; fi >> "$home/driver.cycle"
  }
  while beat_fresh; do
    if grep -q '^mode=busy' "$home/perf.conf"; then
      cycle=$((cycle + 1)); t0=$(date +%s)
      if ids="$(cli "$PD_CLI_TIMEOUT_S" session_list '{}' 2>/dev/null | /usr/bin/perl -MJSON::PP -e '
          my $v = eval { JSON::PP->new->decode(join "", <STDIN>) }; ref $v eq "HASH" && ref $v->{sessions} eq "ARRAY" or exit 1;
          for my $s (@{ $v->{sessions} }) {
            next unless ($s->{name} // "") =~ /^perf \d+$/ && !defined $s->{exit} && ($s->{id} // "") =~ /^[0-9a-f]+$/;
            print "$s->{id}\n" if ($s->{state} // "") eq "idle" && !($s->{openTasks} // 0);
          }')"; then
        fails=0; t1=$(date +%s); : > "$home/driver.cycle"
        # shellcheck disable=SC2086 # one id per word
        pd_batch "$PD_DRIVER_PARALLEL" assign $ids
        echo "$(date +%H:%M:%S) session_list $((t1 - t0)) s, assigned $(grep -c '^ok' "$home/driver.cycle" || true), refused $(grep -c '^refused' "$home/driver.cycle" || true) in $(( $(date +%s) - t1 )) s"
      else
        fails=$((fails + 1)); echo "$(date +%H:%M:%S) session_list failed ($fails in a row)"
        [ "$fails" -lt 3 ] || exit 1
      fi
    fi
    /bin/sleep 5 & wait $!
  done
  exit 0
fi

# --- services | window: the owner ------------------------------------------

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
case "$minutes" in '' | *[!0-9]* | ??????*) ;; *) [ -n "$budget_gb" ] || budget_gb="$(pd_default_budget "$minutes")";; esac
why="$(pd_options "$mode" "$agents" "$minutes" "$load" "${idle_after:-0}" "$debug" "${budget_gb:-x}")" || refuse "$why"
budget_bytes="$(pd_budget_bytes "$budget_gb")"
if [ "$debug" = 1 ]; then
  program="$repo/src-tauri/target/perf-demo/debug/agent-mcr"; how="run.sh build --debug"
else
  program="$repo/src-tauri/target/perf-demo/release/agent-mcr"; how="run.sh build, the owner's step"
fi
[ -f "$program" ] && [ -x "$program" ] || refuse "no demo program at $program ($how)"
# Every build input must be there and older than the program
inputs="src-tauri/src src-tauri/build.rs src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/tauri.conf.json src-tauri/tauri.macos.conf.json src-tauri/capabilities src-tauri/icons src packages index.html package.json package-lock.json vite.config.ts tsconfig.json tsconfig.node.json"
for i in $inputs; do [ -e "$repo/$i" ] || refuse "the build input $i is missing"; done
# shellcheck disable=SC2086 # fixed relative paths
newer="$(cd "$repo" && find $inputs -type f -newer "$program")" || refuse "the program could not be compared with the sources"
[ -z "$newer" ] || refuse "$(printf '%s\n' "$newer" | head -1) is newer than $program: build it again ($how)"

# Before the first write: a free Mac with room, the live runners, the disk counter
preflight $((budget_bytes + min_free)) 1 || refuse "the Mac is not ready for a run (above; limits in $here/lib.sh)"
before="$(live_runners)" || refuse "the live runners cannot be read"
disk0="$(disk_written)" || refuse "the disk write counter cannot be read"
owner_start="$(/bin/ps -o lstart= -p $$ | sed 's/ *$//')"
[ -n "$owner_start" ] || refuse "this command's own start time cannot be read"
started=$(date +%s)
deadline=$((started + PD_SETUP_MAX_S + minutes * 60))
hard=$((deadline + PD_CLEANUP_MAX_S))

# The two fixed parents, then this run's own folders, each new (mktemp, 0700)
for d in "$PD_RUNS" "$PD_RESULTS"; do
  [ -L "$d" ] && refuse "$d is a symbolic link"
  [ -d "$d" ] || mkdir -m 700 "$d"
  [ "$(/usr/bin/stat -f %u "$d")" = "$(id -u)" ] || refuse "$d is not yours"
done
results="$(mktemp -d "$PD_RESULTS/$(date +%Y%m%d-%H%M%S)-$mode-XXXXXX")"
made="$(mktemp -d "$PD_RUNS/run-XXXXXXXX")"
pd_run_home "$made" || { rmdir "$made"; refuse "mktemp made an unexpected name: $made"; }
set_home "$made" "$results" $$
log="$results/run.log"; csv="$results/samples.csv"
say() { echo "$(date +%H:%M:%S) $*" | tee -a "$log"; }
beat() { touch "$home/heartbeat"; }
beat

# The reaper, in a session of its own (no terminal: a closed window or Ctrl-C
# does not reach it), before anything but the two empty folders and the heartbeat
( exec env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin LANG=en_US.UTF-8 /usr/bin/perl -MPOSIX -e 'POSIX::setsid() > 0 or exit 1; exec @ARGV or exit 127' \
    /bin/bash "$here/run.sh" _reap $$ "$owner_start" "$home" "$results" "$started" "$hard" "$disk0" "$budget_bytes" "$min_free" </dev/null >/dev/null 2>&1 ) &
reaper=$!
reaper_ok() { kill -0 "$reaper" 2>/dev/null && [ "$(/bin/ps -o ppid= -p "$reaper" 2>/dev/null | tr -d ' ')" = "$$" ]; }
/bin/sleep 1
reaper_ok || { rm -rf -- "$home"; refuse "the reaper did not start"; }

say "Perf demo $mode: $agents agents, $minutes min, load $load${idle_after:+, idle after $idle_after min}, program $program"
say "Home $home, results $results"
say "Live runners before: ${before:-none}"
say "Write budget: $budget_gb GB written to disk by anything until the end of the cleanup; deadline $(date -r "$deadline" +%H:%M:%S), hard $(date -r "$hard" +%H:%M:%S)"

finish() {
  local status=$? out kept="" after d f
  trap '' INT TERM HUP; trap - EXIT; set +e
  beat
  if out="$(pd_stop "$started" "${ours[@]}" 2>&1)"; then :; else say "FAIL: not everything this run started stopped: $out"; status=1; kept=1; fi
  for f in harness.out runner.out app.out driver.out sampler.out; do [ -f "$home/$f" ] && cp "$home/$f" "$results/$f"; done
  if [ -s "$results/reaper.log" ]; then say "FAIL: the reaper acted: $(cat "$results/reaper.log")"; status=1
  elif reaper_ok; then kill "$reaper" 2>/dev/null
  else say "FAIL: the reaper was gone before the end"; status=1; fi
  if [ -z "$kept" ] && pd_run_home "$home"; then rm -rf -- "$home"; else say "Kept $home (something of it still runs)"; fi
  if after="$(live_runners)"; then
    say "Live runners after: ${after:-none}"
    [ "$before" = "$after" ] || { say "FAIL: a live runner's start time or pid changed during the run"; status=1; }
  else say "FAIL: the live runners cannot be read at the end"; status=1; fi
  if d="$(disk_written)"; then
    say "Disk: $((d - disk0)) bytes written during the run, by anything (budget $budget_bytes)"
    pd_over_budget "$d" "$disk0" "$budget_bytes" && { say "FAIL: the run ended above the write budget"; status=1; }
  else say "FAIL: the disk counter cannot be read at the end"; status=1; fi
  free_mac "$min_free" 0 || say "At the end:$why"
  if [ -s "$csv" ]; then
    say "Rows: $(($(wc -l < "$csv") - 1)) in $csv"
    awk -F, 'NR == 1 { for (i = 1; i <= NF; i++) c[$i] = i; next }
      { for (k in want) { v = $(c[k]); if (v != "") { s[k] += v; m[k] = (v > m[k] ? v : m[k]); cnt[k]++ } } lw = $(c["state_writes"]); le = $(c["elapsed_s"]) }
      BEGIN { split("service_cpu_pct runner_cpu_pct app_cpu_pct webcontent_cpu_pct gpu_cpu_pct agents_cpu_pct service_footprint_mb runner_footprint_mb app_footprint_mb webcontent_footprint_mb gpu_footprint_mb state_size_mb", a, " "); for (i in a) want[a[i]] = 1 }
      END { for (k in want) if (cnt[k]) printf "  %-26s mean %8.1f  max %8.1f\n", k, s[k] / cnt[k], m[k];
        if (le > 0 && lw != "") printf "  state-file writes seen (a lower bound): %d in %d s\n", lw, le }' "$csv" | sort | tee -a "$log"
  fi
  say "Results: $results"
  exit $status
}
abort() { say "ABORT: $*"; exit 2; }
trap finish EXIT
trap 'say "Interrupted"; exit 130' INT TERM HUP

# The watch's check, between every step and every PD_WATCH_S seconds after:
# the heartbeat, the free Mac, the budget, the deadline, the reaper
check() {
  local d
  beat
  free_mac "$min_free" 0 || abort "the Mac is not free any more:$why"
  d="$(disk_written)" || abort "the disk write counter cannot be read"
  if pd_over_budget "$d" "$disk0" "$budget_bytes"; then abort "the disk writes passed the budget ($((d - disk0)) bytes)"; fi
  [ "$(date +%s)" -le "$deadline" ] || abort "the deadline passed"
  reaper_ok || abort "the reaper is gone"
}
# Exactly one process of this run with command $1 (exact): prints its pid
one_of() { local snap p; snap="$(procs)" || return 1; p="$(pd_pids_of "$snap" "$1" $(( $(date +%s) - started + 1 )) exact)"; [ -n "$p" ] && [ "$(printf '%s\n' "$p" | grep -c .)" = 1 ] && echo "$p"; }
count_standins() { local snap; snap="$(procs)" || { echo 0; return; }; pd_ours "$snap" "$started" "$standin" | grep -c . || true; }

# The store at its caps, before the service starts, checked against the seed's own count
mkdir -p "$config"
node_bin="$(command -v node)" || abort "node is not installed"
seeded="$(env -i HOME="$home" PATH=/usr/bin:/bin LANG=en_US.UTF-8 "$node_bin" "$here/seed-store.mjs" "$config")" || abort "the seed failed"
say "$seeded"
expect="$(printf '%s\n' "$seeded" | sed -n 's/^SEEDED tasks=\([0-9]*\) messages=\([0-9]*\) reports=\([0-9]*\)$/\1 \2 \3/p')"
[ -n "$expect" ] || abort "the seed did not say what it wrote"
# "clean T M R" when the store reads whole without a notice, else a reason; $1 = up: the service runs
store_state() {
  local f
  if [ "${1:-}" = up ]; then
    [ -r "$home/harness.out" ] || { echo "harness.out cannot be read"; return 1; }
    if grep -q "^harness: .*\(could be read\|was read without\)" "$home/harness.out"; then echo "a store notice in harness.out"; return 1; fi
  fi
  for f in "$config"/harness-state.unread-*; do [ ! -e "$f" ] || { echo "the service set the store aside"; return 1; }; done
  /usr/bin/perl -MJSON::PP -e 'local $/; open my $h, "<", $ARGV[0] or do { print "the store cannot be read"; exit 2 };
    my $v = eval { JSON::PP->new->decode(<$h>) }; ref $v eq "HASH" or do { print "the store cannot be decoded"; exit 2 };
    defined $v->{notice} and do { print "a store notice"; exit 1 };
    printf "clean %d %d %d", scalar(keys %{ $v->{tasks} || {} }), scalar(keys %{ $v->{messages} || {} }), scalar(@{ $v->{reports} || [] })' "$config/harness-state.json"
}
s="$(store_state)" && [ "$s" = "clean $expect" ] || abort "the seeded store is not what the seed said ($s; expected clean $expect)"
printf '%s\n' "mode=$load" "owner_pid=$$" redraw_hz=10 line_every=1.5 burst_every=40 burst_lines=60 tool_every=6 transcript_every=1.5 \
  status_every=45 inbox_every=30 message_every=60 turn_seconds=90 > "$home/perf.conf"
check

# Window mode, before the window opens: caffeinate for the run, the screen
# unlocked, the WebKit processes that are already there
locked_now() { local a b r; a="$(/usr/sbin/ioreg -n Root -d1 2>/dev/null)" || return 0; b="$(/usr/sbin/ioreg -n Root -d1 -a 2>/dev/null)" || return 0; pd_screen_locked "$a" "$b" && r=0 || r=$?; [ $r -ne 1 ]; }
webkit() { local p; p="$(/bin/ps -axww -o pid=,command= 2>/dev/null)" && [ "$(printf '%s\n' "$p" | grep -c .)" -ge 2 ] && pd_pick_webkit "$p" "$1"; }
if [ "$mode" = window ]; then
  ( exec env -i /usr/bin/caffeinate -d -i -w "$$" ) &
  locked_now && abort "the screen is locked, or its state cannot be read"
  { wc_before="$(webkit WebContent)" && gpu_before="$(webkit GPU)"; } || abort "the process list cannot be read"
fi

# One call of cockpit-demo, unedited, in a clean environment, on the fresh
# home: it copies the program and the stand-in, starts the runner and the
# service and, in window mode, the window. In a fresh home nothing of it runs
# yet, so its pgrep checks (an error counts as no process) cannot misjudge
cockpit_arg=services; [ "$mode" = window ] && cockpit_arg=start
env -i HOME="$home" PATH=/usr/bin:/bin:/usr/sbin:/sbin LANG=en_US.UTF-8 COCKPIT_DEMO_HOME="$home" COCKPIT_DEMO_AGENT="$here/perf-agent.sh" COCKPIT_DEMO_PROGRAM="$program" \
  /bin/bash "$repo/scripts/cockpit-demo/run.sh" "$cockpit_arg" >> "$results/cockpit.out" 2>&1 || abort "cockpit-demo failed (see $results/cockpit.out)"
n=0; until { [ -S "$config/runner.sock" ] && [ -S "$config/harness.sock" ]; } || [ $n -ge 60 ]; do n=$((n + 1)); /bin/sleep 1; check; done
runner="$(one_of "$bin --runner")" || abort "not one runner of this run (see $home/runner.out)"
service="$(one_of "$bin --harness")" || abort "not one service of this run (see $home/harness.out)"
printf 'service=%s\nrunner=%s\n' "$service" "$runner" > "$home/pids"
/bin/sleep 3
s="$(store_state up)" && [ "$s" = "clean $expect" ] || abort "the service did not read the seed whole ($s; expected clean $expect)"
say "Store read whole: $(printf %s "$expect" | tr ' ' /) tasks/messages/reports"
# Memory and Slack: a state file that is not there is off (a fresh home has
# none); one that is there must say off in so many words; anything else aborts
connectors_off() {
  /usr/bin/perl -MJSON::PP -MErrno=ENOENT -e 'my %key = (0 => "on", 1 => "enabled");
    for my $i (0, 1) { my $f = $ARGV[$i];
      if (!lstat $f) { $!{ENOENT} or exit 2; next }
      -f _ or exit 2; open my $h, "<", $f or exit 2; local $/;
      my $v = eval { JSON::PP->new->decode(<$h>) }; ref $v eq "HASH" or exit 2;
      my $k = $v->{ $key{$i} }; JSON::PP::is_bool($k) && !$k or exit 1 }' \
    "$config/memory-state.json" "$config/slack-state.json"
}
connectors_off || abort "the demo's memory or Slack state is not plainly off"
check

if [ "$mode" = window ]; then
  # The window and its WebKit pair, by timing: macOS does not say which app they serve
  app=""; n=0; while [ -z "$app" ] && [ $n -lt 30 ]; do /bin/sleep 1; n=$((n + 1)); app="$(one_of "$bin" || true)"; done
  [ -n "$app" ] || abort "the demo window did not start"
  wc=""; gpu=""; n=0
  while [ $n -lt 60 ] && { [ -z "$wc" ] || [ -z "$gpu" ]; }; do
    /bin/sleep 1; n=$((n + 1)); check
    { wc="$(webkit WebContent)" && gpu="$(webkit GPU)"; } || abort "the process list cannot be read"
    wc="$(printf '%s\n' "$wc" | grep -vxF -e "" -f <(printf '%s\n' "$wc_before") || true)"
    gpu="$(printf '%s\n' "$gpu" | grep -vxF -e "" -f <(printf '%s\n' "$gpu_before") || true)"
  done
  [ "$(printf '%s' "$wc" | grep -c . || true)" = 1 ] && [ "$(printf '%s' "$gpu" | grep -c . || true)" = 1 ] || abort "not one new WebContent and GPU process (WebContent: ${wc:-none}; GPU: ${gpu:-none}). Close other web views and run again"
  printf 'app=%s\nwebcontent=%s\ngpu=%s\n' "$app" "$wc" "$gpu" >> "$home/pids"
  say "Window: app $app, WebContent $wc, GPU $gpu (by timing)"
fi

# The stand-in, not a real agent: the harness starts `claude` in the account's
# shell (getpwuid's if it is a file, else the service's SHELL, /bin/zsh; a
# shell that is not POSIX gets zsh) as `-l -i -c`. The home's login files put
# its bin first again; that shell is asked which `claude` it runs, before any session
login_shell="$(/usr/bin/perl -e 'my $s = (getpwuid($<))[8]; defined $s && length $s or exit 1; print $s')" || abort "the account's shell cannot be read"
[ -f "$login_shell" ] || login_shell=/bin/zsh
case "${login_shell##*/}" in sh | bash | zsh | dash | ksh) ;; *) login_shell=/bin/zsh;; esac
for f in .zprofile .zlogin .bash_profile .profile; do
  # shellcheck disable=SC2016 # $HOME is the demo's, read by the login shell
  printf '%s\n' 'export PATH="$HOME/bin:/usr/bin:/bin:/usr/sbin:/sbin"' > "$home/$f"
done
out="$(clean /usr/bin/perl -e 'alarm shift @ARGV; exec @ARGV or exit 127' 20 "$login_shell" -l -i -c 'command -v claude' </dev/null 2>/dev/null)" || abort "the login shell ($login_shell) failed to look up claude"
got="$(printf '%s\n' "$out" | tail -1)"
[ "$got" = "$home/bin/claude" ] || abort "the login shell ($login_shell) would run ${got:-no} claude, not the stand-in"
check

# The stand-ins, as sessions an outside supervisor starts (the seed allows it)
for i in $(jot "$agents"); do
  out="$(cli "$PD_CLI_TIMEOUT_S" session_create "$(json profile claude cwd "$home/work" name "perf $(printf %02d "$i")" role "perf stand-in")" 2>&1)" || abort "session_create $i failed: $(printf '%s' "$out" | head -c 300)"
  check
done
n=0; while [ "$(count_standins)" -lt "$agents" ] && [ $n -lt 60 ]; do /bin/sleep 1; n=$((n + 1)); check; done
have="$(count_standins)"
[ "$have" -ge "$agents" ] || abort "only $have of $agents stand-ins started (see $home/harness.out)"
say "Stand-ins: $have"

# The driver and the sampler, clean
( exec env -i HOME="$home" PATH=/usr/bin:/bin:/usr/sbin:/sbin LANG=en_US.UTF-8 /bin/bash "$here/run.sh" _drive "$home" >> "$home/driver.out" 2>&1 ) &
( exec env -i HOME="$home" PATH=/usr/bin:/bin:/usr/sbin:/sbin LANG=en_US.UTF-8 /bin/bash "$here/sample.sh" "$home" "$results" >> "$home/sampler.out" 2>&1 ) &
/bin/sleep 2
one_of "$drive_cmd" >/dev/null || abort "the driver did not start (see $home/driver.out)"
one_of "$sample_cmd" >/dev/null || abort "the sampler did not start (see $home/sampler.out)"

# The watch, every PD_WATCH_S seconds until the time is up
start=$(date +%s); end=$((start + minutes * 60)); [ "$end" -le "$deadline" ] || end=$deadline
idled=0
say "Running until $(date -r "$end" +%H:%M:%S)"
while [ "$(date +%s)" -lt "$end" ]; do
  /bin/sleep "$PD_WATCH_S" & wait $!
  check
  el=$(( $(date +%s) - start ))
  [ "$(one_of "$bin --runner")" = "$runner" ] || abort "the demo's runner is gone or changed"
  [ "$(one_of "$bin --harness")" = "$service" ] || abort "the demo's service is gone or changed"
  one_of "$drive_cmd" >/dev/null || abort "the driver ended (see $home/driver.out)"
  one_of "$sample_cmd" >/dev/null || abort "the sampler ended (see $home/sampler.out)"
  # Progress: a busy driver logs a line each cycle (one session_list and its
  # groups of assigns, each call at most 60 s); the sampler a row each 5 s
  if [ $idled = 0 ] && [ "$load" = busy ] && [ $el -ge 300 ]; then
    m="$(/usr/bin/stat -f %m "$home/driver.out" 2>/dev/null)" && [ $(( $(date +%s) - m )) -le 300 ] || abort "the driver logged no cycle for 300 s"
  fi
  if [ $el -ge 30 ]; then
    m="$(/usr/bin/stat -f %m "$csv" 2>/dev/null)" && [ $(( $(date +%s) - m )) -le 30 ] || abort "the sampler wrote no row for 30 s"
  fi
  have="$(count_standins)"
  [ "$have" -ge "$agents" ] || abort "a stand-in ended: $have of $agents run"
  s="$(store_state up)" || abort "the store: $s"
  connectors_off || abort "the demo's memory or Slack state is not plainly off"
  if [ -n "$idle_after" ] && [ $idled = 0 ] && [ $el -ge $((idle_after * 60)) ]; then
    sed -i '' 's/^mode=.*/mode=idle/' "$home/perf.conf"; idled=1; say "Load: idle from now"
  fi
  if [ "$mode" = window ]; then
    locked_now && abort "the screen locked, or its state cannot be read"
    [ "$(one_of "$bin")" = "$app" ] || abort "the demo window's process is gone"
    for p in "$wc" "$gpu"; do /bin/ps -p "$p" -o command= 2>/dev/null | grep -q com.apple.WebKit || abort "WebKit process $p is gone"; done
    front="$(lsappinfo info -only pid "$(lsappinfo front)" 2>/dev/null | sed -n 's/.*"pid"=\([0-9]*\).*/\1/p' || true)"
    [ "$front" = "$app" ] || abort "the demo window is not in front (front pid ${front:-unknown}); it must stay uncovered and untouched"
  fi
  if [ $((el % 60)) -lt "$PD_WATCH_S" ]; then say "ok $((el / 60)) min: $(tail -1 "$csv" | cut -d, -f1-3)"; fi
done
say "DONE"
