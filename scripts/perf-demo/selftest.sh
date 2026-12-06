#!/bin/bash
# The perf bench's self-test (MCR-331, review 18396): feeds lib.sh's pure
# functions fake readings, including denied, empty and garbage ones, and checks
# that every guard fails closed. It starts nothing of the demo, reads nothing
# of the live system and writes only a temporary file of its own.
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

section "paths: only letters, digits, /, _ and -"
yes_ "plain home" pd_safe_path /tmp/mcr-perf-demo
no_ "relative" pd_safe_path tmp/demo
no_ "root" pd_safe_path /
no_ "trailing /" pd_safe_path /tmp/demo/
no_ "//" pd_safe_path /tmp//demo
no_ "dot (regex: /tmp/demo.A would match /tmp/demo-A)" pd_safe_path /tmp/demo.A
no_ "brackets (regex)" pd_safe_path '/tmp/demo[2]'
no_ "space" pd_safe_path '/tmp/my demo'
no_ ".. component" pd_safe_path /Users/other/..
no_ "quote" pd_safe_path '/tmp/a"b'
no_ "dollar" pd_safe_path '/tmp/$x'
no_ "empty" pd_safe_path ''

section "the demo home's verdict (real home /Users/example)"
yes_ "/private/tmp/mcr-perf-demo" pd_home_verdict /private/tmp/mcr-perf-demo /Users/example
no_ "inside the real home" pd_home_verdict /Users/example/demo /Users/example
no_ "the real home itself" pd_home_verdict /Users/example /Users/example
no_ "holding the real home" pd_home_verdict /Users /Users/example
no_ "another user's home" pd_home_verdict /Users/other /Users/example
no_ "/Users/other/.. (spelled)" pd_home_verdict /Users/other/.. /Users/example
no_ "one level deep" pd_home_verdict /tmp /Users/example
no_ "in /private/var" pd_home_verdict /private/var/folders/x /Users/example
no_ "in /Applications" pd_home_verdict /Applications/demo /Users/example
no_ "real home unreadable" pd_home_verdict /private/tmp/mcr-perf-demo ''
no_ "real home with a space" pd_home_verdict /private/tmp/mcr-perf-demo '/Users/ex ample'

section "the results folder's verdict"
yes_ "beside the home" pd_results_verdict /private/tmp/mcr-perf-demo-results/1 /private/tmp/mcr-perf-demo /Users/example
no_ "inside the demo home" pd_results_verdict /private/tmp/mcr-perf-demo/res /private/tmp/mcr-perf-demo /Users/example
no_ "holding the demo home" pd_results_verdict /private/tmp /private/tmp/mcr-perf-demo /Users/example
no_ "in your Library" pd_results_verdict /Users/example/Library/x /private/tmp/mcr-perf-demo /Users/example
no_ "the live config (space)" pd_results_verdict '/Users/example/Library/Application Support/agent-mcr' /private/tmp/mcr-perf-demo /Users/example

section "the marker binds path, folder identity and owner"
m="$(pd_marker_text /private/tmp/mcr-perf-demo 16777232:12345 501 1765000000-42-7)"
is "token" 1765000000-42-7 "$(pd_marker_token "$m" /private/tmp/mcr-perf-demo 16777232:12345 501)"
no_ "another inode (marker copied into another folder)" pd_marker_token "$m" /private/tmp/mcr-perf-demo 16777232:99999 501
no_ "another path" pd_marker_token "$m" /private/tmp/other 16777232:12345 501
no_ "another owner" pd_marker_token "$m" /private/tmp/mcr-perf-demo 16777232:12345 502
no_ "an old marker (94606d8's text)" pd_marker_token "Made by scripts/perf-demo/run.sh; wiped by its next run." /private/tmp/mcr-perf-demo 16777232:12345 501
no_ "empty marker" pd_marker_token "" /private/tmp/mcr-perf-demo 16777232:12345 501
no_ "unreadable folder identity" pd_marker_token "$m" /private/tmp/mcr-perf-demo "" 501
no_ "token with a shell character" pd_marker_token "$(pd_marker_text /private/tmp/mcr-perf-demo 1:2 501 'a;b')" /private/tmp/mcr-perf-demo 1:2 501

section "load average"
is "normal" 1.23 "$(pd_parse_load1 '{ 1.23 4.56 7.89 }')"
is "busy" 43.53 "$(pd_parse_load1 '{ 43.53 40.10 38.20 }')"
no_ "denied (empty)" pd_parse_load1 ''
no_ "denied (error text)" pd_parse_load1 'sysctl: sysctl fmt -1 1024 1: Operation not permitted'
no_ "garbage" pd_parse_load1 '{ abc def ghi }'
no_ "a fourth field" pd_parse_load1 '{ 1.0 2.0 3.0 4.0 }'

section "swap use, unrounded"
is "normal" "13863.250000 15360.000000" "$(pd_parse_swap 'total = 15360.00M  used = 13863.25M  free = 1496.75M  (encrypted)')"
is "gigabytes" "1536.000000 2048.000000" "$(pd_parse_swap 'total = 2.00G  used = 1.50G  free = 0.50G  (encrypted)')"
is "kilobytes" "0.500000 1.000000" "$(pd_parse_swap 'total = 1024.00K  used = 512.00K  free = 512.00K')"
no_ "denied (empty)" pd_parse_swap ''
no_ "garbage" pd_parse_swap 'total = lots used = some'
no_ "unknown unit" pd_parse_swap 'total = 15360.00X  used = 1.00X'
yes_ "501 of 1000 is over 50 % (was rounded to 50 and passed)" pd_swap_over 501 1000 50
no_ "500 of 1000 is not over 50 %" pd_swap_over 500 1000 50
no_ "no swap file, nothing used" pd_swap_over 0 0 50
yes_ "used without a total" pd_swap_over 1 0 50
yes_ "a non-number counts as over" pd_swap_over x 1000 50

section "build and test processes"
names='  101 cargo
  102 rustc
  103 Google Chrome Helper
  104 cargo-watch
  105 node
  106 rustc '
commands='  201 node /a/node_modules/vitest/vitest.mjs run
  202 vitest
  203 vitest 1
  204 node (vitest 2)
  205 /a/node_modules/.bin/vitest run
  206 node /a/node_modules/vitest/dist/cli.js
  207 node /a/server.js
  208 /usr/bin/less vitest-notes.txt'
is "names and command lines" " cargo (1) rustc (2) vitest (6)" "$(pd_busy "$names" "$commands")"
is "nothing busy" "" "$(pd_busy '  1 launchd
  2 zsh' '  1 /sbin/launchd
  2 -zsh')"

section "disk write counter (ioreg)"
io='+-o IOBlockStorageDriver  <class IOBlockStorageDriver>
    "Statistics" = {"Operations (Write)"=10,"Bytes (Read)"=999,"Bytes (Write)"=4096000,"Latency Time (Write)"=0}
+-o IOBlockStorageDriver  <class IOBlockStorageDriver>
    "Statistics" = {"Bytes (Write)"=1000,"Bytes (Read)"=5}'
is "summed over devices" 4097000 "$(pd_parse_disk_written "$io")"
no_ "no counter" pd_parse_disk_written '+-o IOBlockStorageDriver'
no_ "denied (empty)" pd_parse_disk_written ''

section "the free-Mac verdict"
load_ok='{ 1.50 1.20 1.00 }'; swap_ok='total = 2048.00M  used = 100.00M  free = 1948.00M  (encrypted)'
idle_names='  1 launchd
  2 zsh'; idle_cmds='  1 /sbin/launchd
  2 -zsh'
yes_ "all readings good and low" pd_judge "$load_ok" 0 "$swap_ok" 0 "$idle_names" 0 "$idle_cmds" 0 "$io" 0
pd_judge "" 1 "" 1 "" 1 "" 1 "" 1 >/dev/null; r=$?
is "everything denied: not free" 1 "$r"
is "everything denied: every reason" " the load average could not be read; the swap use could not be read; the process list could not be read; the disk write counter could not be read (the write budget needs it);" "$why"
# The case 18396 reproduced: both sysctls denied, process lists fine
pd_judge 'sysctl: Operation not permitted' 1 'sysctl: Operation not permitted' 1 "$idle_names" 0 "$idle_cmds" 0 "$io" 0 >/dev/null; r=$?
is "sysctls denied (18396): not free" 1 "$r"
pd_judge 'garbage' 0 'garbage' 0 "$idle_names" 0 "$idle_cmds" 0 'garbage' 0 >/dev/null; r=$?
is "garbage with exit 0: not free" 1 "$r"
pd_judge "$load_ok" 0 "$swap_ok" 0 '' 0 '' 0 "$io" 0 >/dev/null; r=$?
is "empty process lists with exit 0: not free" 1 "$r"
pd_judge "$load_ok" 0 "$swap_ok" 0 "$idle_names" 1 "$idle_cmds" 0 "$io" 0 >/dev/null; r=$?
is "process listing failed: not free" 1 "$r"
pd_judge '{ 43.53 40.10 38.20 }' 0 'total = 15360.00M  used = 13863.25M  free = 1496.75M  (encrypted)' 0 "$names" 0 "$commands" 0 "$io" 0 >/dev/null; r=$?
is "busy Mac (18396's readings): not free" 1 "$r"
is "busy Mac: reasons" " load 43.53 > 8; swap 90.26 % > 50 %; running: cargo (1) rustc (2) vitest (6);" "$why"
pd_judge '{ 8.00 1.0 1.0 }' 0 'total = 1000.00M  used = 501.00M  free = 499.00M' 0 "$idle_names" 0 "$idle_cmds" 0 "$io" 0 >/dev/null; r=$?
is "load exactly 8, swap 50.1 %: not free (swap)" " swap 50.10 % > 50 %;" "$why"
pd_judge "$load_ok" 0 "$swap_ok" 0 "$idle_names" 0 "$idle_cmds" 0 "$io" 1 >/dev/null; r=$?
is "disk counter denied: not free" 1 "$r"

section "times"
is "cpu time mm:ss.cc" 241.25 "$(pd_secs 04:01.25)"
is "elapsed d-hh:mm:ss" 93784.00 "$(pd_secs 1-02:03:04)"
is "elapsed mm:ss" 65.00 "$(pd_secs 01:05)"
no_ "garbage" pd_secs abc
no_ "empty" pd_secs ''
no_ "one field" pd_secs 42

section "processes: exact text, never a pattern"
snap='  11     00:30 /tmp/demo.A/agent-mcr-demo --runner
  12     00:30 /tmp/demo-A/agent-mcr-demo --runner
  13     00:30 /tmp/demo[2]/agent-mcr-demo --harness
  14     00:30 /tmp/demo2/agent-mcr-demo --harness
  15     00:30 /tmp/my demo/agent-mcr-demo --runner
  16     00:30 /tmp/my demox/agent-mcr-demo --runner
  17     00:30 /tmp/demo.A/agent-mcr-demo
  18  01:00:00 /tmp/demo.A/agent-mcr-demo --harness-hook Stop
  19     00:10 /usr/bin/perl -x /tmp/demo.A/bin/claude --permission-mode acceptEdits
  20     00:10 /usr/bin/perl -x /tmp/demo.A/bin/claudex
  21     00:10 /tmp/demo.A/agent-mcr-demo-other --runner'
is "home with a dot: only its own" "11 17" "$(pd_pids_of "$snap" /tmp/demo.A/agent-mcr-demo 60 | paste -sd' ' -)"
is "home with a dot, any age" "11 17 18" "$(pd_pids_of "$snap" /tmp/demo.A/agent-mcr-demo | paste -sd' ' -)"
is "home with brackets: its literal path" "13" "$(pd_pids_of "$snap" '/tmp/demo[2]/agent-mcr-demo' | paste -sd' ' -)"
is "home with a space" "15" "$(pd_pids_of "$snap" '/tmp/my demo/agent-mcr-demo' | paste -sd' ' -)"
is "stand-ins: perl on the home's claude only" "19" "$(pd_pids_of "$snap" '/usr/bin/perl -x /tmp/demo.A/bin/claude' | paste -sd' ' -)"
yes_ "the same process" pd_same_proc 'Sat Dec  6 14:01:02 2026' '/usr/bin/caffeinate -d -i -w 111' 'Sat Dec  6 14:01:02 2026' '/usr/bin/caffeinate -d -i -w 111'
no_ "another owner pid in caffeinate -w (18396)" pd_same_proc 'Sat Dec  6 14:01:02 2026' '/usr/bin/caffeinate -d -i -w 111' 'Sat Dec  6 14:01:02 2026' '/usr/bin/caffeinate -d -i -w 222'
no_ "the pid reused later" pd_same_proc 'Sat Dec  6 14:01:02 2026' '/tmp/d/agent-mcr-demo --runner' 'Sat Dec  6 15:30:00 2026' '/tmp/d/agent-mcr-demo --runner'
no_ "gone (empty now)" pd_same_proc 'Sat Dec  6 14:01:02 2026' '/tmp/d/agent-mcr-demo --runner' '' ''
no_ "no record" pd_same_proc '' '' '' ''
live='  301 Fri Dec  5 10:36:51 2026 /Applications/Agent MCR.app/Contents/MacOS/agent-mcr --runner
  302 Sat Dec  6 14:01:02 2026 /private/tmp/mcr-perf-demo/agent-mcr-demo --runner
  303 Sat Dec  6 14:01:02 2026 /bin/zsh -c agent-mcr --runner-notes'
is "live runner, not the demo's" "301 Fri Dec 5 10:36:51 2026 /Applications/Agent MCR.app/Contents/MacOS/agent-mcr --runner" "$(pd_live_runners "$live" /private/tmp/mcr-perf-demo/agent-mcr-demo)"

section "window: WebKit pair (18396: the assignment failed under set -e)"
wk_a='101 /System/Library/Frameworks/WebKit.framework/XPCServices/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent
102 /System/Library/Frameworks/WebKit.framework/XPCServices/com.apple.WebKit.GPU.xpc/Contents/MacOS/com.apple.WebKit.GPU'
wk_b="$(printf '%s\n' "$wk_a" | sort -r)"
r="$(set -e; wc="$(pd_pick_webkit "$wk_a" WebContent)"; gpu="$(pd_pick_webkit "$wk_a" GPU)"; echo "$wc $gpu")"
is "WebContent first" "101 102" "$r"
r="$(set -e; wc="$(pd_pick_webkit "$wk_b" WebContent)"; gpu="$(pd_pick_webkit "$wk_b" GPU)"; echo "$wc $gpu")"
is "GPU first" "101 102" "$r"
r="$(set -e; wc="$(pd_pick_webkit "" WebContent)"; echo "[$wc]")"
is "none, still no failure" "[]" "$r"
pd_screen_locked '"IOConsoleLocked" = No' ''; is "unlocked" 1 $?
pd_screen_locked '"IOConsoleLocked" = Yes' ''; is "locked" 0 $?
pd_screen_locked '"IOConsoleUsers" = ({"CGSSessionScreenIsLocked"=Yes})' ''; is "locked, text form" 0 $?
pd_screen_locked '' '<dict><key>CGSSessionScreenIsLocked</key><true/></dict>'; is "locked, XML" 0 $?
pd_screen_locked '' '<dict><key>CGSSessionScreenIsLocked</key><false/></dict>'; is "key present, false: unlocked (was taken as locked)" 1 $?
pd_screen_locked '' ''; is "unreadable: unknown (treated as locked)" 2 $?

section "write budget"
is "default for 10 minutes" 8.0 "$(pd_default_budget 10)"
is "default for 2 minutes" 1.6 "$(pd_default_budget 2)"
is "8 GB in bytes" 8000000000 "$(pd_budget_bytes 8)"
is "1.6 GB in bytes" 1600000000 "$(pd_budget_bytes 1.6)"
no_ "zero" pd_budget_bytes 0
no_ "not a number" pd_budget_bytes 8GB
no_ "within" pd_over_budget 5000000000000 4999000000000 8000000000
no_ "exactly the budget" pd_over_budget 5008000000000 5000000000000 8000000000
yes_ "one byte over" pd_over_budget 5008000000001 5000000000000 8000000000
yes_ "counter unreadable now" pd_over_budget "" 5000000000000 8000000000
yes_ "counter unreadable at the start" pd_over_budget 5000000000000 "" 8000000000
yes_ "counter went back" pd_over_budget 4000000000000 5000000000000 8000000000
yes_ "garbage" pd_over_budget abc 5000000000000 8000000000

section "the driver's groups: never more than $PD_DRIVER_PARALLEL at once"
tmp="$(mktemp -t perf-demo-selftest)"
now_() { /usr/bin/perl -MTime::HiRes=time -e 'printf "%.4f", time'; }
probe() { echo "$(now_) 1" >> "$tmp"; /bin/sleep 0.2; echo "$(now_) -1" >> "$tmp"; }
peak() { sort -n "$tmp" | awk '{ c += $2; if (c > m) m = c } END { print m + 0 }'; }
: > "$tmp"; pd_batch 4 probe a b c d e f g h i j; is "asked 4: peak" 4 "$(peak)"; is "asked 4: all ran" 10 "$(grep -c ' 1$' "$tmp")"
: > "$tmp"; pd_batch 9 probe a b c d e f g h i j; is "asked 9 (18396 reached 9): peak" 4 "$(peak)"
: > "$tmp"; pd_batch garbage probe a b c; is "asked garbage: one at a time" 1 "$(peak)"
rm -f "$tmp"

section "sampler parsers: missing is empty, never zero"
is "512 bytes is 0.0 MB, not 512 (18396)" 0.0 "$(pd_fp_part '     512 bytes        0 B        0 B      1    VM (graphics)' '(graphics)')"
is "KB rows summed" 1.5 "$(pd_fp_part '    1024 KB    0 B    0 B   2    IOSurface (graphics)
     512 KB    0 B    0 B   1    IOAccelerator (graphics)' '(graphics)')"
is "unrecognised table: empty, not 0.0" "" "$(pd_fp_part 'something else entirely' '(graphics)')"
is "unknown unit: empty" "" "$(pd_fp_part '     512 parsecs   0 B   0 B   1    VM (graphics)' '(graphics)')"
is "total" 182.0 "$(pd_fp_total 'agent-mcr-demo [123]: 64-bit    Footprint: 182 MB (16384 bytes per page)')"
is "total in KB" 1.5 "$(pd_fp_total 'bash [1]: 64-bit    Footprint: 1536 KB (16384 bytes per page)')"
is "no total: empty" "" "$(pd_fp_total 'footprint: permission denied')"
is "front app (18396 got LSDisplayName)" Finder "$(pd_parse_front '"LSDisplayName"="Finder"')"
is "front app with a space" "Agent MCR perf demo" "$(pd_parse_front '"LSDisplayName"="Agent MCR perf demo"')"
is "front app unreadable: empty" "" "$(pd_parse_front '')"

echo
echo "selftest: $pass passed, $fail failed"
[ "$fail" = 0 ]
