#!/bin/bash
# The perf bench's self-test (MCR-331): feeds lib.sh's parsers denied, empty
# and malformed readings, each on its own with all others good; runs the stop,
# the reaper and the stand-in's Perl part against small waiting scripts and a
# fake program in a temporary folder of its own (scripts: macOS kills a copy
# of /bin/sleep). It starts nothing of the demo; the only signals go to its
# own scripts.
#
#   scripts/perf-demo/selftest.sh        (or: scripts/perf-demo/run.sh selftest)
set -u
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib.sh
. "$here/lib.sh"

pass=0; fail=0
is() { if [ "$2" = "$3" ]; then pass=$((pass + 1)); else fail=$((fail + 1)); echo "FAIL $1: expected [$2], got [$3]"; fi; }
yes_() { if "${@:2}" >/dev/null 2>&1; then pass=$((pass + 1)); else fail=$((fail + 1)); echo "FAIL $1: expected success"; fi; }
no_() { if "${@:2}" >/dev/null 2>&1; then fail=$((fail + 1)); echo "FAIL $1: expected failure"; else pass=$((pass + 1)); fi; }
section() { echo "== $*"; }
tmp="$(mktemp -d "${TMPDIR:-/tmp}/perf-selftest.XXXXXX")"
# shellcheck disable=SC2046 # one pid per word
trap 'kill $(jobs -p) 2>/dev/null; rm -rf "$tmp"' EXIT
nl='
'

# Good readings
load_ok='{ 1.50 1.20 1.00 }'
swap_ok='total = 2048.00M  used = 100.00M  free = 1948.00M  (encrypted)'
names_ok="    1 launchd$nl  200 zsh"
procs_ok="    1   01:02:03 /sbin/launchd$nl  200      00:05 -zsh"
disk_ok='+-o IOBlockStorageDriver  <class IOBlockStorageDriver, id 0x1, registered, matched, active, busy 0 (1 ms), retain 7>
    {
      "Statistics" = {"Operations (Write)"=10,"Bytes (Read)"=999,"Bytes (Write)"=4096000,"Latency Time (Write)"=0}
    }
+-o IOBlockStorageDriver  <class IOBlockStorageDriver, id 0x2, registered, matched, active, busy 0 (1 ms), retain 7>
    {
      "Statistics" = {"Bytes (Read)"=5,"Bytes (Write)"=1000}
    }'
df_ok="Filesystem   1024-blocks      Used Available Capacity  Mounted on$nl/dev/disk3s5  971350180 500000000 400000000    56%    /System/Volumes/Data"
need=50000000000

section "load average: exactly sysctl's form"
is "normal" 1.50 "$(pd_parse_load1 "$load_ok")"
is "busy" 43.53 "$(pd_parse_load1 '{ 43.53 40.10 38.20 }')"
no_ "denied (error text)" pd_parse_load1 'sysctl: sysctl fmt -1 1024 1: Operation not permitted'
no_ "empty" pd_parse_load1 ''
no_ "trailing garbage (18419)" pd_parse_load1 '{ 1.50 1.20 1.00 }x'
no_ "malformed field (18419)" pd_parse_load1 '{ 1.5x 1.20 1.00 }'
no_ "two fields" pd_parse_load1 '{ 1.50 1.20 }'
no_ "four fields" pd_parse_load1 '{ 1.0 2.0 3.0 4.0 }'

section "swap use: exactly sysctl's form, unrounded"
is "normal" "13863.250000 15360.000000" "$(pd_parse_swap 'total = 15360.00M  used = 13863.25M  free = 1496.75M  (encrypted)')"
is "gigabytes" "1536.000000 2048.000000" "$(pd_parse_swap 'total = 2.00G  used = 1.50G  free = 0.50G  (encrypted)')"
is "kilobytes, not encrypted" "0.500000 1.000000" "$(pd_parse_swap 'total = 1024.00K  used = 512.00K  free = 512.00K')"
no_ "empty" pd_parse_swap ''
no_ "unit suffix garbage (18419)" pd_parse_swap 'total = 2048.00M  used = 100.00Mx  free = 1948.00M'
no_ "unknown unit" pd_parse_swap 'total = 2048.00X  used = 100.00X  free = 1948.00X'
no_ "trailing garbage" pd_parse_swap "$swap_ok junk"
no_ "free missing" pd_parse_swap 'total = 2048.00M  used = 100.00M'
yes_ "501 of 1000 is over 50 %" pd_swap_over 501 1000 50
no_ "500 of 1000 is not over 50 %" pd_swap_over 500 1000 50
no_ "no swap file, nothing used" pd_swap_over 0 0 50
yes_ "a non-number counts as over" pd_swap_over x 1000 50

section "process lists: every row of its form, two rows at least"
yes_ "names" pd_ps_valid names "$names_ok"
yes_ "etime" pd_ps_valid etime "$procs_ok"
yes_ "etime with days" pd_ps_valid etime "  1 2-01:02:03 /sbin/launchd$nl  2 00:01 x"
yes_ "lstart" pd_ps_valid lstart "  301 Fri Dec  5 10:36:51 2026 /a/agent-mcr --runner$nl  302 Sat Dec  6 14:01:02 2026 /bin/zsh"
no_ "names: empty" pd_ps_valid names ''
no_ "names: one row" pd_ps_valid names '    1 launchd'
no_ "names: a garbage row (18419)" pd_ps_valid names "$names_ok${nl}garbage"
no_ "etime: a row without its time (18419)" pd_ps_valid etime "$procs_ok$nl  300 abc /bin/x"
no_ "etime: :: (18419)" pd_ps_valid etime "$procs_ok$nl  300 :: /bin/x"
no_ "lstart: an etime list" pd_ps_valid lstart "$procs_ok"
no_ "unknown kind" pd_ps_valid other "$names_ok"

section "build and test processes"
names="  101 cargo$nl  102 rustc$nl  103 Google Chrome Helper$nl  104 cargo-watch$nl  105 node$nl  106 rustc "
commands="  201      00:05 node /a/node_modules/vitest/vitest.mjs run
  202      00:05 vitest
  203      00:05 vitest 1
  204      00:05 node (vitest 2)
  205      00:05 /a/node_modules/.bin/vitest run
  206      00:05 node /a/node_modules/vitest/dist/cli.js
  207      00:05 node /a/server.js
  208      00:05 /usr/bin/less vitest-notes.txt"
is "names and command lines" " cargo (1) rustc (2) vitest (6)" "$(pd_busy "$names" "$commands")"
is "a padded row (18419: 12    cargo)" " cargo (1)" "$(pd_busy "   12    cargo$nl    1 launchd" "$procs_ok")"
is "nothing busy" "" "$(pd_busy "$names_ok" "$procs_ok")"

section "disk write counter: every driver's counter whole"
is "summed over drivers" 4097000 "$(pd_parse_disk_written "$disk_ok")"
no_ "empty" pd_parse_disk_written ''
no_ "a driver without statistics (18419: partial listing)" pd_parse_disk_written "$disk_ok$nl+-o IOBlockStorageDriver  <class IOBlockStorageDriver>"
no_ "a numeric prefix (18419)" pd_parse_disk_written "${disk_ok/4096000/4096000abc}"
no_ "a driver without its write counter" pd_parse_disk_written "${disk_ok/\"Bytes (Write)\"=1000/\"Bytes (Other)\"=1000}"
no_ "statistics without a driver" pd_parse_disk_written '"Statistics" = {"Bytes (Write)"=1000}'

section "free space: df -k -P, a header and one row"
is "free bytes" 409600000000 "$(pd_parse_df_avail "$df_ok")"
no_ "empty" pd_parse_df_avail ''
no_ "header only" pd_parse_df_avail "${df_ok%%"$nl"*}"
no_ "available not a number" pd_parse_df_avail "${df_ok/400000000/40000000x}"
no_ "a third line" pd_parse_df_avail "$df_ok${nl}extra"
no_ "no header" pd_parse_df_avail "${df_ok#*"$nl"}"

section "the free-Mac verdict: each reading bad on its own (B1)"
# judge <which reading 0-5> <value> <exit status>: the others good
judge() {
  local a=("$load_ok" 0 "$swap_ok" 0 "$names_ok" 0 "$procs_ok" 0 "$disk_ok" 0 "$df_ok" 0)
  a[$1 * 2]="$2"; a[$1 * 2 + 1]="$3"
  pd_judge "${a[@]}" "$need" 0
}
judge 0 "$load_ok" 0; is "all good: free" 0 $?
reasons=(" the load average could not be read;" " the swap use could not be read;" " the process names could not be read;" " the process list could not be read;" " the disk write counter could not be read;" " the free space could not be read;")
labels=(load swap "process names" "process list" "disk counter" "free space")
# Malformed readings with exit 0: bad_v[n] is bad for the reading bad_i[n]
bad_i=(0 0 0 1 1 1 2 2 2 3 3 3 4 4 4 5 5 5)
bad_v=('sysctl: Operation not permitted' '{ 1.50 1.20 1.00 }x' '{ 1.5x 1.20 1.00 }'
  'sysctl: Operation not permitted' 'total = 2048.00M  used = 100.00Mx  free = 1948.00M' "$swap_ok junk"
  '    1 launchd' "$names_ok${nl}garbage" 'PID UCOMM'
  '    1      00:05 /sbin/launchd' "$procs_ok$nl  300 :: /bin/x" "$procs_ok${nl}garbage"
  "$disk_ok$nl+-o IOBlockStorageDriver  <class IOBlockStorageDriver>" "${disk_ok/4096000/4096000abc}" 'garbage'
  "${df_ok%%"$nl"*}" "${df_ok/400000000/40000000x}" "$df_ok${nl}extra")
for i in 0 1 2 3 4 5; do
  judge "$i" "" 1; r=$?; is "${labels[$i]} denied (exit 1, empty): not free" "1 ${reasons[$i]}" "$r $why"
  judge "$i" "" 0; r=$?; is "${labels[$i]} empty with exit 0: not free" "1 ${reasons[$i]}" "$r $why"
done
for n in "${!bad_i[@]}"; do
  i="${bad_i[$n]}"; judge "$i" "${bad_v[$n]}" 0; r=$?; is "${labels[$i]} malformed with exit 0 ($((n % 3 + 1))): not free" "1 ${reasons[$i]}" "$r $why"
done
judge 5 "${df_ok/400000000/40000000}" 0; r=$?
is "free space below the budget and margin: not free" "1  free space 40960000000 < 50000000000 bytes;" "$r $why"
pd_judge '{ 43.53 40.10 38.20 }' 0 'total = 15360.00M  used = 13863.25M  free = 1496.75M  (encrypted)' 0 "$names" 0 "$commands" 0 "$disk_ok" 0 "$df_ok" 0 "$need" 0; r=$?
is "busy Mac (18396's readings): every reason" "1  load 43.53 > 8; swap 90.26 % > 50 %; running: cargo (1) rustc (2) vitest (6);" "$r $why"

section "the same in the watch: the live readers, each replaced on its own (B1)"
good_readers() {
  pd_read_load() { printf '%s\n' "$load_ok"; }; pd_read_swap() { printf '%s\n' "$swap_ok"; }
  pd_read_names() { printf '%s\n' "$names_ok"; }; pd_read_procs() { printf '%s\n' "$procs_ok"; }
  pd_read_disk() { printf '%s\n' "$disk_ok"; }; pd_read_df() { printf '%s\n' "$df_ok"; }
}
good_readers; pd_free_mac "$need"; is "all good" 0 $?
pd_read_load() { echo 'sysctl: Operation not permitted'; return 1; }; pd_free_mac "$need"; is "load denied" "1 ${reasons[0]}" "$? $why"; good_readers
pd_read_swap() { return 1; }; pd_free_mac "$need"; is "swap denied" "1 ${reasons[1]}" "$? $why"; good_readers
pd_read_names() { echo garbage; }; pd_free_mac "$need"; is "names garbage" "1 ${reasons[2]}" "$? $why"; good_readers
pd_read_procs() { return 1; }; pd_free_mac "$need"; is "process list denied" "1 ${reasons[3]}" "$? $why"; good_readers
pd_read_disk() { :; }; pd_free_mac "$need"; is "disk counter empty" "1 ${reasons[4]}" "$? $why"; good_readers
pd_read_df() { return 1; }; pd_free_mac "$need"; is "df failed" "1 ${reasons[5]}" "$? $why"; good_readers
# shellcheck disable=SC2329 # called by pd_disk_written and pd_free_bytes
pd_read_disk() { :; }; no_ "pd_disk_written: empty" pd_disk_written; good_readers
# shellcheck disable=SC2329 # called by pd_free_bytes
pd_read_df() { echo x; }; no_ "pd_free_bytes: garbage" pd_free_bytes; good_readers
. "$here/lib.sh"

section "times"
is "cpu time mm:ss.cc" 241.25 "$(pd_secs 04:01.25)"
is "elapsed d-hh:mm:ss" 93784.00 "$(pd_secs 1-02:03:04)"
is "elapsed mm:ss" 65.00 "$(pd_secs 01:05)"
no_ ":: (18419)" pd_secs ::
no_ "garbage" pd_secs abc
no_ "empty" pd_secs ''
no_ "one field" pd_secs 42

section "processes: exact text, never a pattern"
snap='  11     00:30 /tmp/demo.A/agent-mcr-demo --runner
  12     00:30 /tmp/demo-A/agent-mcr-demo --runner
  13     00:30 /tmp/demo[2]/agent-mcr-demo --harness
  15     00:30 /tmp/my demo/agent-mcr-demo --runner
  17     00:30 /tmp/demo.A/agent-mcr-demo
  18  01:00:00 /tmp/demo.A/agent-mcr-demo --harness-hook Stop
  19     00:10 /usr/bin/perl -x /tmp/demo.A/bin/claude --permission-mode acceptEdits
  20     00:10 /usr/bin/perl -x /tmp/demo.A/bin/claudex
  21     00:10 /tmp/demo.A/agent-mcr-demo-other --runner
  22        :: /tmp/demo.A/agent-mcr-demo --runner'
is "a dot is a dot; started within 60 s" "11 17" "$(pd_pids_of "$snap" /tmp/demo.A/agent-mcr-demo 60 | paste -sd' ' -)"
is "any age; :: skipped (18419)" "11 17 18" "$(pd_pids_of "$snap" /tmp/demo.A/agent-mcr-demo | paste -sd' ' -)"
is "exact command only" "17" "$(pd_pids_of "$snap" /tmp/demo.A/agent-mcr-demo "" exact | paste -sd' ' -)"
is "brackets: the literal path" "13" "$(pd_pids_of "$snap" '/tmp/demo[2]/agent-mcr-demo' | paste -sd' ' -)"
is "a space" "15" "$(pd_pids_of "$snap" '/tmp/my demo/agent-mcr-demo' | paste -sd' ' -)"
is "stand-ins: perl on the home's claude only" "19" "$(pd_pids_of "$snap" '/usr/bin/perl -x /tmp/demo.A/bin/claude' | paste -sd' ' -)"
is "an earlier run's processes, by mention" "11 17 18 19 20 21 22" "$(pd_mentions "$snap" /tmp/demo.A/ | paste -sd' ' -)"
live='  301 Fri Dec  5 10:36:51 2026 /Applications/Agent MCR.app/Contents/MacOS/agent-mcr --runner
  302 Sat Dec  6 14:01:02 2026 /private/tmp/mcr-perf/run-ab12/agent-mcr-demo --runner
  303 Sat Dec  6 14:01:02 2026 /bin/zsh -c agent-mcr --runner-notes'
is "live runner, not a run's" "301 Fri Dec 5 10:36:51 2026 /Applications/Agent MCR.app/Contents/MacOS/agent-mcr --runner" "$(pd_live_runners "$live" /private/tmp/mcr-perf/)"

section "a run's home and options (B2, B6, B7)"
yes_ "mktemp's name" pd_run_home /private/tmp/mcr-perf/run-Ab3dE5fG
no_ "the parent" pd_run_home /private/tmp/mcr-perf
no_ "no suffix" pd_run_home /private/tmp/mcr-perf/run-
no_ "nested" pd_run_home /private/tmp/mcr-perf/run-ab/run-cd
no_ "dot dot" pd_run_home /private/tmp/mcr-perf/run-ab/..
no_ "a case alias (18419)" pd_run_home /private/tmp/MCR-PERF/run-ab
no_ "/tmp spelling" pd_run_home /tmp/mcr-perf/run-ab
no_ "the 6 Dec home" pd_run_home /private/tmp/mcr-perf-demo
yes_ "services defaults" pd_options services 25 10 busy 0 0 8
yes_ "window defaults" pd_options window 25 60 busy 0 0 48
yes_ "debug: 5 agents, 2 minutes" pd_options services 5 2 busy 0 1 1.6
no_ "debug: 6 agents (MCR-348)" pd_options services 6 2 busy 0 1 1.6
no_ "debug: 3 minutes" pd_options services 5 3 busy 0 1 1.6
no_ "debug in window mode" pd_options window 5 2 busy 0 1 1.6
no_ "41 agents" pd_options services 41 10 busy 0 0 8
no_ "0 agents" pd_options services 0 10 busy 0 0 8
no_ "0 minutes" pd_options services 25 0 busy 0 0 8
no_ "a huge number" pd_options services 25 99999999999999999999 busy 0 0 8
no_ "--load other" pd_options services 25 10 other 0 0 8
no_ "budget 0" pd_options services 25 10 busy 0 0 0
no_ "budget not a number" pd_options services 25 10 busy 0 0 8GB
no_ "idle-after not a number" pd_options services 25 10 busy x 0 8
no_ "debug=2" pd_options services 5 2 busy 0 2 1

section "write budget"
is "default for 10 minutes" 8.0 "$(pd_default_budget 10)"
is "8 GB in bytes" 8000000000 "$(pd_budget_bytes 8)"
no_ "within" pd_over_budget 5000000000000 4999000000000 8000000000
no_ "exactly the budget" pd_over_budget 5008000000000 5000000000000 8000000000
yes_ "one byte over" pd_over_budget 5008000000001 5000000000000 8000000000
yes_ "counter unreadable now" pd_over_budget "" 5000000000000 8000000000
yes_ "counter went back" pd_over_budget 4000000000000 5000000000000 8000000000

section "the driver's groups: never more than $PD_DRIVER_PARALLEL at once (B7)"
log="$tmp/batch"
now_() { /usr/bin/perl -MTime::HiRes=time -e 'printf "%.4f", time'; }
# shellcheck disable=SC2329 # called through pd_batch
probe() { echo "$(now_) 1" >> "$log"; /bin/sleep 0.2; echo "$(now_) -1" >> "$log"; }
peak() { sort -n "$log" | awk '{ c += $2; if (c > m) m = c } END { print m + 0 }'; }
: > "$log"; pd_batch 4 probe a b c d e f g h i j; is "asked 4: peak" 4 "$(peak)"; is "asked 4: all ran" 10 "$(grep -c ' 1$' "$log")"
: > "$log"; pd_batch 9 probe a b c d e f g h i j; is "asked 9: peak" 4 "$(peak)"

section "the stop: only this run's processes, each checked at its signal (B2)"
# bash reports every killed job on stderr; the checks report on stdout
exec 4>&2 2>/dev/null
for f in work workx owner; do printf '%s\n' '#!/bin/bash' 'while :; do /bin/sleep 1; done' > "$tmp/$f"; chmod +x "$tmp/$f"; done
work="/bin/bash $tmp/work"
alive() { [ -n "$(/bin/ps -o pid= -p "$1" 2>/dev/null)" ] && [ "$(/bin/ps -o stat= -p "$1" 2>/dev/null | cut -c1)" != Z ]; }
/bin/bash "$tmp/work" 120 & old=$!
/bin/sleep 3
started=$(date +%s)
/bin/bash "$tmp/work" 120 & mine=$!
/bin/bash "$tmp/workx" 120 & other=$!
/bin/sleep 1
pd_stop "$started" "$work" >/dev/null; r=$?; wait "$mine" 2>/dev/null
is "stopped" 0 "$r"
no_ "its own process is gone" alive "$mine"
yes_ "the same command started before the run lives" alive "$old"
yes_ "a command that only starts with its text lives" alive "$other"
/bin/bash "$tmp/work" 120 & mine=$!
/bin/sleep 1
pd_read_one() { echo "  $1      00:01 /bin/other"; }
pd_stop "$started" "$work" >/dev/null; r=$?
is "a pid whose row changed before its signal: not signalled, named" 1 "$r"
yes_ "and still there" alive "$mine"
. "$here/lib.sh"
pd_read_procs() { echo garbage; }
pd_stop "$started" "$work" >/dev/null; r=$?
is "process list unreadable: nothing signalled" 2 "$r"
yes_ "and still there" alive "$mine"
. "$here/lib.sh"
kill "$mine" "$old" "$other" 2>/dev/null; wait "$mine" "$old" "$other" 2>/dev/null

section "the reaper: the run ends without its owner (B3, B4)"
disk_file="$tmp/disk"; df_file="$tmp/df"
pd_read_disk() { cat "$disk_file"; }; pd_read_df() { cat "$df_file"; }
# reap <what goes wrong> <seconds it may take> [<hard deadline, s after the
# start>]: an owner, a workload, another command and the reaper; after two
# good seconds one thing goes wrong; the workload must be gone within the
# time, the other command alive. The heartbeat is kept fresh but in its own cases
reap() {
  local owner owner_start wpid rp n=0 gone=""
  printf '%s\n' "$disk_ok" > "$disk_file"; printf '%s\n' "$df_ok" > "$df_file"; touch "$tmp/beat"; : > "$tmp/reaper.log"
  /bin/bash "$tmp/owner" 120 & owner=$!
  /bin/sleep 1; started=$(date +%s)
  owner_start="$(/bin/ps -o lstart= -p "$owner" | sed 's/ *$//')"
  /bin/bash "$tmp/work" 120 & wpid=$!
  /bin/bash "$tmp/workx" 120 & other=$!
  pd_reaper "$owner" "$owner_start" "$tmp/beat" 30 "$((started + ${3:-100}))" 4097000 1000 "$need" "$tmp/reaper.log" "$started" "$work" & rp=$!
  /bin/sleep 1; touch "$tmp/beat"; /bin/sleep 1; touch "$tmp/beat"
  case "$1" in
    owner) kill -9 "$owner"; wait "$owner" 2>/dev/null;;
    heartbeat) touch -t "$(date -v-1M +%Y%m%d%H%M.%S)" "$tmp/beat";;
    heartbeat-gone) rm -f "$tmp/beat";;
    disk) : > "$disk_file";;
    budget) printf '%s\n' "${disk_ok/4096000/4098000}" > "$disk_file";;
    df) printf 'garbage\n' > "$df_file";;
    space) printf '%s\n' "${df_ok/400000000/40000000}" > "$df_file";;
  esac
  while [ $n -lt "$2" ]; do
    case "$1" in heartbeat*) ;; *) touch "$tmp/beat";; esac
    /bin/sleep 1; n=$((n + 1)); alive "$wpid" || { gone=1; break; }
  done
  if [ "$1" = nothing ]; then
    is "nothing wrong: the workload lives, the reaper watches" "alive watching" "$(alive "$wpid" && echo alive) $(kill -0 "$rp" 2>/dev/null && echo watching)"
  else
    is "$1: the workload gone within $2 s" 1 "${gone:-0}"
    is "$1: the reaper wrote why" 1 "$(grep -c reaper: "$tmp/reaper.log")"
    if [ "$1" != owner ]; then /bin/sleep 1; no_ "$1: the owner stopped too" alive "$owner"; fi
    echo "   $1: $(grep reaper: "$tmp/reaper.log" | sed 's/^[0-9:]* reaper: //')"
  fi
  yes_ "$1: another command lives" alive "$other"
  kill "$rp" "$wpid" "$other" "$owner" 2>/dev/null; wait "$rp" "$wpid" "$other" "$owner" 2>/dev/null
}
reap nothing 3
reap owner 3
reap heartbeat 3
reap heartbeat-gone 3
reap disk 3
reap budget 3
reap df 3
reap space 3
reap deadline 6 3
. "$here/lib.sh"

section "the stand-in: at most 2 calls out, ends without its owner (B3, B7)"
mkdir -p "$tmp/agent" "$tmp/calls"
cat > "$tmp/fakebin" <<EOF
#!/bin/bash
case "\$1" in
  --harness-hook) cat >/dev/null;;
  --harness-tool) [ "\$2" = list_peers ] && { echo '{}'; exit 0; }; mkdir "$tmp/calls/\$\$"; /bin/sleep 1; rmdir "$tmp/calls/\$\$";;
esac
EOF
chmod +x "$tmp/fakebin"
# standin <owner pid>: the Perl part in a busy turn, a tool call due every 50 ms
standin() {
  printf '%s\n' mode=busy "owner_pid=$1" redraw_hz=20 status_every=0.05 inbox_every=0.05 message_every=100000 tool_every=100000 \
    line_every=1 transcript_every=1 burst_every=100000 turn_seconds=60 > "$tmp/agent/perf.conf"
  touch "$tmp/agent/heartbeat"
  ( printf 'perf-demo task 1\r'; exec /bin/sleep 10 ) | env -i HOME="$tmp/agent" PWD="$tmp/agent" COCKPIT_DEMO_BIN="$tmp/fakebin" PATH=/usr/bin:/bin \
    /usr/bin/perl -x "$here/perf-agent.sh" --session-id selftest >/dev/null 2>&1 &
  agent=$!
}
/bin/bash "$tmp/owner" 120 & owner=$!
standin "$owner"
max=0; i=0
while [ $i -lt 40 ]; do c="$(find "$tmp/calls" -mindepth 1 -maxdepth 1 | grep -c .)"; [ "$c" -le "$max" ] || max=$c; /bin/sleep 0.05; i=$((i + 1)); done
is "calls out at once, at most (one due every 50 ms, each 1 s)" 2 "$max"
yes_ "the stand-in runs while its owner does" alive "$agent"
kill "$owner"; wait "$owner" 2>/dev/null
n=0; while alive "$agent" && [ $n -lt 30 ]; do /bin/sleep 0.1; n=$((n + 1)); done
no_ "owner gone: the stand-in ended within 3 s" alive "$agent"
/bin/bash "$tmp/owner" 120 & owner=$!
standin "$owner"
/bin/sleep 1
touch -t "$(date -v-5M +%Y%m%d%H%M.%S)" "$tmp/agent/heartbeat"
n=0; while alive "$agent" && [ $n -lt 30 ]; do /bin/sleep 0.1; n=$((n + 1)); done
no_ "heartbeat 5 min old: the stand-in ended within 3 s" alive "$agent"
rm -f "$tmp/agent/heartbeat"
( exec /bin/sleep 5 ) | env -i HOME="$tmp/agent" COCKPIT_DEMO_BIN="$tmp/fakebin" PATH=/usr/bin:/bin /usr/bin/perl -x "$here/perf-agent.sh" --session-id s2 >/dev/null 2>&1 & agent=$!
/bin/sleep 1
no_ "no heartbeat at its start: it does not start" alive "$agent"
kill "$owner" 2>/dev/null; wait "$owner" 2>/dev/null

exec 2>&4 4>&-

section "the window's readings"
wk='101 /System/Library/Frameworks/WebKit.framework/XPCServices/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent
102 /System/Library/Frameworks/WebKit.framework/XPCServices/com.apple.WebKit.GPU.xpc/Contents/MacOS/com.apple.WebKit.GPU'
r="$(set -e; wc="$(pd_pick_webkit "$wk" WebContent)"; gpu="$(pd_pick_webkit "$wk" GPU)"; echo "$wc $gpu")"
is "WebKit pair" "101 102" "$r"
plist='<?xml version="1.0"?><plist version="1.0"><dict><key>IOConsoleLocked</key><false/></dict></plist>'
pd_screen_locked '  |   "IOConsoleLocked" = No' "$plist"; is "unlocked" 1 $?
pd_screen_locked '  |   "IOConsoleLocked" = Yes' "$plist"; is "locked" 0 $?
pd_screen_locked '"IOConsoleUsers" = ({"CGSSessionScreenIsLocked"=Yes})' "$plist"; is "locked, text form" 0 $?
pd_screen_locked '' '<plist><dict><key>CGSSessionScreenIsLocked</key><true/></dict></plist>'; is "locked, XML" 0 $?
pd_screen_locked '"IOConsoleUsers" = garbage' "$plist"; is "garbage (18419): unknown" 2 $?
pd_screen_locked 'x "IOConsoleLocked" = No y' "$plist"; is "No inside another line: unknown" 2 $?
pd_screen_locked '  |   "IOConsoleLocked" = No' ''; is "XML unreadable: unknown" 2 $?

section "sampler parsers: missing is empty, never zero"
is "512 bytes is 0.0 MB" 0.0 "$(pd_fp_part '     512 bytes        0 B        0 B      1    VM (graphics)' '(graphics)')"
is "KB rows summed" 1.5 "$(pd_fp_part "    1024 KB    0 B    0 B   2    IOSurface (graphics)$nl     512 KB    0 B    0 B   1    IOAccelerator (graphics)" '(graphics)')"
is "unrecognised table: empty" "" "$(pd_fp_part 'something else entirely' '(graphics)')"
is "total" 182.0 "$(pd_fp_total 'agent-mcr-demo [123]: 64-bit    Footprint: 182 MB (16384 bytes per page)')"
is "no total: empty" "" "$(pd_fp_total 'footprint: permission denied')"
is "front app" "Agent MCR perf demo" "$(pd_parse_front '"LSDisplayName"="Agent MCR perf demo"')"
is "front app unreadable: empty" "" "$(pd_parse_front '')"

echo
echo "selftest: $pass passed, $fail failed"
[ "$fail" = 0 ]
