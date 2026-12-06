# shellcheck shell=bash
# The pure parts of the perf bench (MCR-331, review 18396): parsers of the
# Mac's readings, the process match, the pid and home checks and the budget
# arithmetic. Sourced by run.sh, sample.sh and selftest.sh. Nothing here runs a
# program of the demo, reads the live system or writes a file: every function
# takes its readings as arguments and answers on stdout and in its exit status,
# so selftest.sh can feed it fake, denied and garbage readings.
#
# Every guard fails closed: a reading that is missing, empty or unparsable
# makes the answer "not free" or "refuse", never "free" or "fine".
# bash 3.2 (macOS /bin/bash): no associative arrays, no mapfile.

# The limits of a run (MCR-348). Not yet accepted by the operator: change them
# here, nowhere else. Assigned here, so the environment cannot loosen them.
# shellcheck disable=SC2034 # used by run.sh and sample.sh
PD_MAX_LOAD1=8                   # 1-minute load average above this: not free
PD_MAX_SWAP_PCT=50               # swap in use above this per cent of the swap file: not free
PD_BUSY_PROGRAMS="cargo rustc"   # a process of one of these names: a build runs, not free
PD_DEBUG_MAX_AGENTS=5            # --debug is for a smoke run only
PD_DEBUG_MAX_MINUTES=2
PD_DRIVER_PARALLEL=4             # task_assign programs the driver runs at once, at most
PD_WRITE_BUDGET_GB_PER_10_MIN=8  # default --write-budget-gb, scaled with --minutes (1 GB = 10^9 bytes)
PD_SETUP_MAX_S=180               # from the lock to the first sample: the run's deadline adds this to --minutes
PD_CLI_TIMEOUT_S=60              # one call of the demo program's CLI (a read can otherwise wait 630 s)

# --- Paths ---------------------------------------------------------------

# A path the bench accepts for a home or results folder: absolute, only
# letters, digits, `/`, `_` and `-` (no space, no dot, so no `.` or `..`
# component, nothing a regular expression, a shell line or JSON would read
# differently), no `//`, not `/`, no trailing `/`
pd_safe_path() {
  case "$1" in
    /*) ;;
    *) return 1;;
  esac
  case "$1" in
    / | */ | *//* | *[!A-Za-z0-9/_-]*) return 1;;
  esac
  return 0
}

# Whether $1 is $2 or below it (both physical, safe paths)
pd_under() { case "$1/" in "$2/"*) return 0;; *) return 1;; esac; }

# The demo home's verdict, on its physical path and the real home's: prints
# the reason and fails when the home is not acceptable
pd_home_verdict() {
  local home="$1" real="$2" top
  [ -n "$real" ] && pd_safe_path "$real" || { echo "your home folder could not be read safely (${real:-empty})"; return 1; }
  pd_safe_path "$home" || { echo "the demo home ($home) must be an absolute path of letters, digits, /, _ and - only (no space, no dot, no //)"; return 1; }
  pd_under "$home" "$real" && { echo "the demo home ($home) must be outside your home folder ($real)"; return 1; }
  pd_under "$real" "$home" && { echo "the demo home ($home) must not hold your home folder ($real)"; return 1; }
  for top in /Users /System /Library /Applications /Volumes /usr /bin /sbin /etc /var /private/var /private/etc; do
    pd_under "$home" "$top" && { echo "the demo home ($home) must not be in $top"; return 1; }
  done
  # At least two levels: never a folder at the root
  case "$home" in /*/*) ;; *) echo "the demo home ($home) must be at least two levels deep"; return 1;; esac
  return 0
}

# A results folder: a safe path outside the demo home and outside your Library
# (the live app's config is there)
pd_results_verdict() {
  local res="$1" home="$2" real="$3"
  pd_safe_path "$res" || { echo "the results folder ($res) must be an absolute path of letters, digits, /, _ and - only"; return 1; }
  pd_under "$res" "$home" && { echo "the results folder ($res) must not be in the demo home"; return 1; }
  pd_under "$home" "$res" && { echo "the results folder ($res) must not hold the demo home"; return 1; }
  pd_under "$res" "$real/Library" && { echo "the results folder ($res) must not be in $real/Library"; return 1; }
  return 0
}

# The marker that binds a demo home to this script: its physical path, the
# folder's device and inode, the owner's uid and the run's token
pd_marker_text() { echo "mcr-perf-demo home=$1 id=$2 uid=$3 token=$4"; }

# Whether a marker's text binds the folder that is there now: prints the token
pd_marker_token() {
  local text="$1" home="$2" id="$3" uid="$4" prefix token
  case "$id" in '' | *[!0-9:]* ) return 1;; esac
  case "$uid" in '' | *[!0-9]* ) return 1;; esac
  prefix="mcr-perf-demo home=$home id=$id uid=$uid token="
  case "$text" in "$prefix"*) ;; *) return 1;; esac
  token="${text#"$prefix"}"
  case "$token" in '' | *[!A-Za-z0-9-]* ) return 1;; esac
  echo "$token"
}

# --- Readings of the Mac -------------------------------------------------

# A number as awk and the shell can compare it: digits with at most one dot
pd_number() { case "$1" in '' | . | *[!0-9.]* | *.*.* ) return 1;; *) return 0;; esac; }

# `sysctl -n vm.loadavg` ("{ 1.23 4.56 7.89 }"): prints the 1-minute load
pd_parse_load1() {
  local v
  v="$(printf '%s\n' "$1" | sed -n 's/^{ *\([0-9][0-9]*\.[0-9][0-9]*\) [0-9.]* [0-9.]* *}$/\1/p' | head -1)"
  pd_number "$v" || return 1
  echo "$v"
}

# A size of `sysctl vm.swapusage` (15360.00M, 1.50G, 512.00K) in MB
pd_swap_mb() {
  local num unit
  num="${1%[KMG]}"; unit="${1#"$num"}"
  pd_number "$num" || return 1
  case "$unit" in
    K) awk -v n="$num" 'BEGIN { printf "%.6f", n / 1024 }';;
    M) awk -v n="$num" 'BEGIN { printf "%.6f", n }';;
    G) awk -v n="$num" 'BEGIN { printf "%.6f", n * 1024 }';;
    *) return 1;;
  esac
}

# `sysctl -n vm.swapusage` ("total = 15360.00M  used = 13863.25M  free = ..."):
# prints "used_mb total_mb", unrounded
pd_parse_swap() {
  local t u tm um
  t="$(printf '%s\n' "$1" | sed -n 's/^.*total = \([0-9.]*[KMG]\).*$/\1/p' | head -1)"
  u="$(printf '%s\n' "$1" | sed -n 's/^.*used = \([0-9.]*[KMG]\).*$/\1/p' | head -1)"
  tm="$(pd_swap_mb "$t")" || return 1
  um="$(pd_swap_mb "$u")" || return 1
  echo "$um $tm"
}

# Whether a > b, both numbers (fails on a non-number: the caller treats that as over)
pd_gt() { pd_number "$1" && pd_number "$2" && awk -v a="$1" -v b="$2" 'BEGIN { exit !(a > b) }'; }

# Whether used is above max per cent of total, compared unrounded. No swap
# file (total 0) is 0 % when nothing is used; used without a total is over
pd_swap_over() {
  local used="$1" total="$2" max="$3"
  pd_number "$used" && pd_number "$total" && pd_number "$max" || return 0
  awk -v u="$used" -v t="$total" -v m="$max" 'BEGIN { if (t == 0) exit !(u > 0); exit !(u * 100 > m * t) }'
}

# Build and test processes in two process lists. $1: `ps -axo pid=,ucomm=`
# (the executable's name, last column, so a name with spaces stays whole);
# $2: `ps -axww -o pid=,command=`. Prints e.g. " cargo (2) vitest (1)", or
# nothing. A Vitest run shows as node with vitest's script, as `vitest`, or as
# a worker titled `vitest 1` or `node (vitest 1)`
pd_busy() {
  local names="$1" commands="$2" progs="${3:-$PD_BUSY_PROGRAMS}" out="" p n
  for p in $progs; do
    n="$(printf '%s\n' "$names" | P="$p" awk '{ sub(/^ *[0-9]+ /, ""); sub(/ +$/, ""); if ($0 == ENVIRON["P"]) n++ } END { print n + 0 }')"
    [ "$n" -gt 0 ] && out="$out $p ($n)"
  done
  n="$(printf '%s\n' "$commands" | awk '{ sub(/^ *[0-9]+ /, ""); sub(/ +$/, ""); if ($0 ~ /(^|[\/ (])vitest([ )\/]|\.[mc]?js( |$)|$)/) n++ } END { print n + 0 }')"
  [ "$n" -gt 0 ] && out="$out vitest ($n)"
  printf '%s' "$out"
}

# `ioreg -c IOBlockStorageDriver -r -w 0`: prints the bytes written to every
# block device since boot, summed (an upper bound for what the demo writes)
pd_parse_disk_written() {
  local v
  v="$(printf '%s\n' "$1" | awk '{ s = $0; while (match(s, /"Bytes \(Write\)"=[0-9]+/)) { x = substr(s, RSTART, RLENGTH); sub(/.*=/, "", x); t += x; n++; s = substr(s, RSTART + RLENGTH) } } END { if (n) printf "%.0f", t }')"
  case "$v" in '' | *[!0-9]* ) return 1;; esac
  echo "$v"
}

# The verdict on a free Mac, from the raw readings and the exit status of
# each: load ($1 text, $2 status), swap ($3, $4), process names ($5, $6),
# command lines ($7, $8), disk counter ($9, ${10}). Sets `why` to every
# reason; with show=1 (${11}) prints each reading and the verdict
pd_judge() {
  local swap swap_used swap_total swap_pct swap_show busy disk disk_show
  why=""; load1=""
  if [ "$2" = 0 ] && load1="$(pd_parse_load1 "$1")"; then
    pd_gt "$load1" "$PD_MAX_LOAD1" && why="$why load $load1 > $PD_MAX_LOAD1;"
  else
    load1="unreadable"; why="$why the load average could not be read;"
  fi
  if [ "$4" = 0 ] && swap="$(pd_parse_swap "$3")"; then
    swap_used="${swap% *}"; swap_total="${swap#* }"
    swap_pct="$(awk -v u="$swap_used" -v t="$swap_total" 'BEGIN { if (t > 0) printf "%.2f", u * 100 / t; else print (u > 0 ? "100" : "0") }')"
    pd_swap_over "$swap_used" "$swap_total" "$PD_MAX_SWAP_PCT" && why="$why swap $swap_pct % > $PD_MAX_SWAP_PCT %;"
    swap_show="$(printf '%.0f' "$swap_used") of $(printf '%.0f' "$swap_total") MB, $swap_pct %"
  else
    swap_show="unreadable"; why="$why the swap use could not be read;"
  fi
  # A process list always holds the one that listed it: an empty one is an error
  if [ "$6" = 0 ] && [ "$8" = 0 ] && [ -n "$(printf '%s' "$5" | tr -d ' \n')" ] && [ -n "$(printf '%s' "$7" | tr -d ' \n')" ]; then
    busy="$(pd_busy "$5" "$7")"
    [ -n "$busy" ] && why="$why running:$busy;"
  else
    busy=" unreadable"; why="$why the process list could not be read;"
  fi
  if [ "${10}" = 0 ] && disk="$(pd_parse_disk_written "$9")"; then
    disk_show="$disk bytes written since boot"
  else
    disk=""; disk_show="unreadable"; why="$why the disk write counter could not be read (the write budget needs it);"
  fi
  if [ "${11:-0}" = 1 ]; then
    echo "1-minute load average: $load1 (limit $PD_MAX_LOAD1)"
    echo "swap used: $swap_show (limit $PD_MAX_SWAP_PCT %)"
    echo "build and test processes ($PD_BUSY_PROGRAMS, vitest):${busy:- none}"
    echo "disk write counter: $disk_show"
    if [ -z "$why" ]; then echo "Verdict: free"; else echo "Verdict: not free:$why"; fi
  fi
  [ -z "$why" ]
}

# --- Processes -----------------------------------------------------------

# Seconds of a `ps` time or elapsed time ([[dd-]hh:]mm:ss[.cc]); fails on garbage
pd_secs() {
  case "$1" in '' | *[!0-9:.-]* ) return 1;; esac
  printf '%s\n' "$1" | awk '{ d = 0; t = $0; if (index(t, "-")) { d = substr(t, 1, index(t, "-") - 1); t = substr(t, index(t, "-") + 1) }
    n = split(t, a, ":"); if (n < 2 || n > 3) exit 1; s = 0; for (i = 1; i <= n; i++) s = s * 60 + a[i]; printf "%.2f\n", s + d * 86400 }'
}

# Pids in `ps -axww -o pid=,etime=,command=` whose command is exactly $2 or
# starts with "$2 " (compared as text: a path with spaces or regular expression
# characters matches only itself), and that started at most $3 seconds ago
# (empty: any age)
pd_pids_of() {
  printf '%s\n' "$1" | P="$2" A="${3:-}" awk '
    function secs(t,   d, n, a, i, s) { d = 0; if (index(t, "-")) { d = substr(t, 1, index(t, "-") - 1); t = substr(t, index(t, "-") + 1) }
      n = split(t, a, ":"); s = 0; for (i = 1; i <= n; i++) s = s * 60 + a[i]; return s + d * 86400 }
    { pid = $1; et = $2; line = $0; sub(/^ *[0-9]+ +[0-9:.-]+ /, "", line)
      p = ENVIRON["P"]; if (line != p && index(line, p " ") != 1) next
      if (ENVIRON["A"] != "" && secs(et) > ENVIRON["A"] + 0) next
      print pid }'
}

# Whether a recorded process is the one running now under its pid: the same
# start time and the same command. Recorded: $1 start, $2 command; now: $3, $4
pd_same_proc() { [ -n "$1" ] && [ -n "$2" ] && [ "$1" = "$3" ] && [ "$2" = "$4" ]; }

# The live runners in `ps -axww -o pid=,lstart=,command=`: an agent-mcr
# --runner that is not the demo's program ($2)
pd_live_runners() {
  printf '%s\n' "$1" | B="$2" awk '$NF == "--runner" && index($0, "/agent-mcr --runner") && !index($0, ENVIRON["B"] " ") { gsub(/  +/, " "); sub(/^ +/, ""); print }'
}

# The WebKit processes in `ps -axww -o pid=,command=` lines: prints the pids of
# kind $2 (WebContent or GPU). Always succeeds, even when none matches
pd_pick_webkit() {
  printf '%s\n' "$1" | K="$2" awk 'index($0, "com.apple.WebKit." ENVIRON["K"]) { print $1 }'
  return 0
}

# --- The run -------------------------------------------------------------

# The default write budget for M minutes, in GB
pd_default_budget() { awk -v g="$PD_WRITE_BUDGET_GB_PER_10_MIN" -v m="$1" 'BEGIN { printf "%.1f", g * m / 10 }'; }

# A budget in GB as whole bytes; fails on a non-number or zero
pd_budget_bytes() { pd_number "$1" && awk -v g="$1" 'BEGIN { if (g <= 0) exit 1; printf "%.0f", g * 1e9 }'; }

# Whether the bytes written since the start pass the budget: $1 counter now,
# $2 at the start, $3 budget bytes. Unreadable or a counter that went back
# (a reboot, another disk) counts as over
pd_over_budget() {
  case "$1$2$3" in '' | *[!0-9]* ) return 0;; esac
  [ -n "$1" ] && [ -n "$2" ] && [ -n "$3" ] || return 0
  awk -v n="$1" -v s="$2" -v b="$3" 'BEGIN { exit !(n < s || n - s > b) }'
}

# The task driver's groups: runs `$2 <id>` in the background for every id
# after the second argument, at most $1 and never more than PD_DRIVER_PARALLEL
# at a time, each group waited for
pd_batch() {
  local max="$1" fn="$2" running id
  shift 2
  case "$max" in '' | *[!0-9]* ) max=1;; esac
  [ "$max" -ge 1 ] || max=1
  [ "$max" -le "$PD_DRIVER_PARALLEL" ] || max="$PD_DRIVER_PARALLEL"
  running=0
  for id in "$@"; do
    "$fn" "$id" &
    running=$((running + 1))
    if [ "$running" -ge "$max" ]; then wait; running=0; fi
  done
  wait
}

# --- The sampler's parsers -----------------------------------------------

# A size with its unit (footprint's B, bytes, KB, MB, GB) in MB; fails on an
# unknown unit
pd_mb() {
  pd_number "$1" || return 1
  case "$2" in
    B | bytes) awk -v v="$1" 'BEGIN { printf "%.1f", v / 1048576 }';;
    KB) awk -v v="$1" 'BEGIN { printf "%.1f", v / 1024 }';;
    MB) awk -v v="$1" 'BEGIN { printf "%.1f", v }';;
    GB) awk -v v="$1" 'BEGIN { printf "%.1f", v * 1024 }';;
    *) return 1;;
  esac
}

# footprint's total ("... Footprint: 182 MB (16384 bytes per page)"); empty
# when the output has none
pd_fp_total() {
  local pair
  pair="$(printf '%s\n' "$1" | sed -n 's/.*Footprint: \([0-9.][0-9.]*\) \([A-Za-z][A-Za-z]*\) .*/\1 \2/p' | head -1)"
  [ -n "$pair" ] || return 0
  pd_mb "${pair% *}" "${pair#* }" || true
}

# The dirty size of the footprint rows whose category ends with $2, summed in
# MB; empty when no row of that category has a size with a known unit
pd_fp_part() {
  printf '%s\n' "$1" | W="$2" awk '
    function mb(v, u) { if (u == "B" || u == "bytes") return v / 1048576; if (u == "KB") return v / 1024; if (u == "MB") return v; if (u == "GB") return v * 1024; return -1 }
    { w = ENVIRON["W"]; if (length($0) <= length(w) || substr($0, length($0) - length(w) + 1) != w) next
      if ($1 !~ /^[0-9.]+$/) next; m = mb($1, $2); if (m < 0) next; s += m; n++ }
    END { if (n) printf "%.1f", s }'
}

# `lsappinfo info -only name <asn>` ("LSDisplayName"="Finder"): the name
pd_parse_front() { printf '%s\n' "$1" | sed -n 's/^"[^"]*"="\(.*\)"$/\1/p' | head -1 | tr -d ',\n'; }

# Whether the screen is locked, from `ioreg -n Root -d1` ($1) and its XML form
# ($2): 0 locked, 1 unlocked, 2 unknown (the caller treats unknown as locked)
pd_screen_locked() {
  local locked_xml
  case "$1" in *'"CGSSessionScreenIsLocked"=Yes'*) return 0;; esac
  case "$1" in *'"IOConsoleLocked" = Yes'*) return 0;; esac
  locked_xml="$(printf '%s\n' "$2" | tr -d ' \t\n' | sed -n 's/.*<key>CGSSessionScreenIsLocked<\/key><\([a-z]*\)\/>.*/\1/p')"
  [ "$locked_xml" = true ] && return 0
  case "$1" in *'"IOConsoleLocked" = No'*) return 1;; esac
  [ "$locked_xml" = false ] && return 1
  # Neither key: macOS writes CGSSessionScreenIsLocked only while locked
  case "$1" in *'"IOConsoleUsers"'*) return 1;; esac
  return 2
}
