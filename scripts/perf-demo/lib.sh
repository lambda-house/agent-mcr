# shellcheck shell=bash
# The perf bench's shared parts (MCR-331): the parsers of the Mac's readings,
# the free-Mac verdict, the process match, the stop and the reaper. Sourced by
# run.sh, sample.sh and selftest.sh. The parsers take their readings as
# arguments, so selftest.sh feeds them denied, empty and malformed ones; the
# stop and the reaper act on processes and are tested on copies of /bin/sleep.
# A reading that is denied, empty or not of the expected form is never "fine".
# bash 3.2 (macOS /bin/bash).

# The limits (MCR-348; not yet accepted by the operator). Assigned here, so the
# environment cannot change them.
# shellcheck disable=SC2034 # used by run.sh, sample.sh and selftest.sh
{
PD_RUNS=/private/tmp/mcr-perf            # one fresh home per run below it: run-XXXXXXXX
PD_RESULTS=/private/tmp/mcr-perf-results # one new results folder per run below it
PD_MAX_LOAD1=8                   # 1-minute load average above this: not free
PD_MAX_SWAP_PCT=50               # swap in use above this per cent: not free
PD_BUSY_PROGRAMS="cargo rustc"   # a process of one of these names (or Vitest's): not free
PD_MIN_FREE_GB=10                # free space on /private/tmp's volume, besides the write budget
PD_DEBUG_MAX_AGENTS=5            # --debug is a smoke run only
PD_DEBUG_MAX_MINUTES=2
PD_DRIVER_PARALLEL=4             # task_assign programs the driver runs at once, at most
PD_WRITE_BUDGET_GB_PER_10_MIN=8  # default --write-budget-gb, scaled with --minutes (1 GB = 10^9 bytes)
PD_SETUP_MAX_S=180               # the run's deadline: its start + this + --minutes
PD_CLEANUP_MAX_S=60              # the reaper's hard deadline adds this
PD_CLI_TIMEOUT_S=60              # one call of the demo program's CLI
PD_HEARTBEAT_MAX_S=90            # a watch silent longer than this has stalled
PD_WATCH_S=5                     # the watch's interval
}

# --- Readings ------------------------------------------------------------

pd_number() { case "$1" in '' | . | *[!0-9.]* | *.*.*) return 1;; *) return 0;; esac; }

# `sysctl -n vm.loadavg`, exactly "{ 1.23 4.56 7.89 }": the 1-minute load
pd_parse_load1() {
  local v
  v="$(printf '%s\n' "$1" | sed -En 's/^\{ ([0-9]+\.[0-9]+) [0-9]+\.[0-9]+ [0-9]+\.[0-9]+ \}$/\1/p')"
  pd_number "$v" && echo "$v"
}

# A swap size (15360.00M, 1.50G, 512.00K) in MB
pd_swap_mb() {
  local num="${1%[KMG]}" f
  case "${1#"$num"}" in K) f=0.0009765625;; M) f=1;; G) f=1024;; *) return 1;; esac
  pd_number "$num" && awk -v n="$num" -v f="$f" 'BEGIN { printf "%.6f", n * f }'
}

# `sysctl -n vm.swapusage`, exactly "total = N  used = N  free = N[  (encrypted)]":
# "used_mb total_mb", unrounded
pd_parse_swap() {
  local tu tm um
  tu="$(printf '%s\n' "$1" | sed -En 's/^total = ([0-9]+\.[0-9]+[KMG]) +used = ([0-9]+\.[0-9]+[KMG]) +free = [0-9]+\.[0-9]+[KMG]( +\(encrypted\))?$/\1 \2/p')"
  case "$tu" in *' '*) ;; *) return 1;; esac
  tm="$(pd_swap_mb "${tu% *}")" && um="$(pd_swap_mb "${tu#* }")" && echo "$um $tm"
}

pd_gt() { pd_number "$1" && pd_number "$2" && awk -v a="$1" -v b="$2" 'BEGIN { exit !(a > b) }'; }

# Whether used is above max per cent of total, unrounded; no swap file with
# nothing used is 0 %; anything unreadable is over
pd_swap_over() {
  pd_number "$1" && pd_number "$2" && pd_number "$3" || return 0
  awk -v u="$1" -v t="$2" -v m="$3" 'BEGIN { if (t == 0) exit !(u > 0); exit !(u * 100 > m * t) }'
}

# Whether a process list is whole: at least two rows, each of the form of its
# kind: names (`ps -axo pid=,ucomm=`), etime (`ps -axww -o pid=,etime=,command=`),
# lstart (`ps -axww -o pid=,lstart=,command=`)
pd_ps_valid() {
  printf '%s\n' "$2" | K="$1" awk '
    { k = ENVIRON["K"]
      if (k == "names") ok = ($0 ~ /^ *[0-9]+ +[^ ]/)
      else if (k == "etime") ok = ($0 ~ /^ *[0-9]+ +([0-9]+-)?([0-9][0-9]:)?[0-9][0-9]:[0-9][0-9] +[^ ]/)
      else if (k == "lstart") ok = ($0 ~ /^ *[0-9]+ +[A-Z][a-z][a-z] [A-Z][a-z][a-z] +[0-9]+ [0-9][0-9]:[0-9][0-9]:[0-9][0-9] [0-9][0-9][0-9][0-9] +[^ ]/)
      else ok = 0
      if (!ok) bad = 1; n++ }
    END { exit (bad || n < 2) }'
}

# Build and test processes: names from the names list, Vitest from the command
# lines of the etime list (node with vitest's script, `vitest`, a worker titled
# `vitest 1` or `node (vitest 1)`). Prints e.g. " cargo (2) vitest (1)"
pd_busy() {
  local out="" p n
  for p in $PD_BUSY_PROGRAMS; do
    n="$(printf '%s\n' "$1" | P="$p" awk '{ sub(/^ *[0-9]+ +/, ""); sub(/ +$/, ""); if ($0 == ENVIRON["P"]) n++ } END { print n + 0 }')"
    if [ "$n" -gt 0 ]; then out="$out $p ($n)"; fi
  done
  n="$(printf '%s\n' "$2" | awk '{ sub(/^ *[0-9]+ +[^ ]+ +/, ""); sub(/ +$/, ""); if ($0 ~ /(^|[\/ (])vitest([ )\/]|\.[mc]?js( |$)|$)/) n++ } END { print n + 0 }')"
  if [ "$n" -gt 0 ]; then out="$out vitest ($n)"; fi
  printf '%s' "$out"
}

# `ioreg -c IOBlockStorageDriver -r -d 1 -w 0`: the bytes written to all block
# devices since boot. Every driver must show a whole "Bytes (Write)" counter
pd_parse_disk_written() {
  printf '%s\n' "$1" | awk '
    /^[ |]*\+-o IOBlockStorageDriver / { drivers++; next }
    /"Statistics" = / { stats++; if (match($0, /"Bytes \(Write\)"=[0-9]+[,}]/)) { x = substr($0, RSTART, RLENGTH - 1); sub(/.*=/, "", x); t += x; good++ } }
    END { if (drivers < 1 || drivers != stats || stats != good) exit 1; printf "%.0f\n", t }'
}

# `df -k -P <folder>`: its volume's free bytes. Exactly a header and one row
pd_parse_df_avail() {
  printf '%s\n' "$1" | awk '
    NR == 1 { if ($1 != "Filesystem") bad = 1; next }
    NR == 2 { if ($2 !~ /^[0-9]+$/ || $3 !~ /^[0-9]+$/ || $4 !~ /^[0-9]+$/ || $5 !~ /^[0-9]+%$/) bad = 1; a = $4; next }
    { bad = 1 }
    END { if (bad || NR != 2) exit 1; printf "%.0f\n", a * 1024 }'
}

# The free-Mac verdict from each reading and its own exit status: load ($1 $2),
# swap ($3 $4), names ($5 $6), processes with etime ($7 $8), disk counter ($9
# ${10}), df (${11} ${12}); ${13} the free bytes needed; ${14}=1 prints every
# reading and the verdict. Sets `why` to every reason
pd_judge() {
  local load1 swap sp swap_show busy disk_show avail space_show
  why=""
  if [ "$2" = 0 ] && load1="$(pd_parse_load1 "$1")"; then
    if pd_gt "$load1" "$PD_MAX_LOAD1"; then why="$why load $load1 > $PD_MAX_LOAD1;"; fi
  else load1="unreadable"; why="$why the load average could not be read;"; fi
  if [ "$4" = 0 ] && swap="$(pd_parse_swap "$3")"; then
    sp="$(awk -v u="${swap% *}" -v t="${swap#* }" 'BEGIN { if (t > 0) printf "%.2f", u * 100 / t; else print (u > 0 ? "100" : "0") }')"
    if pd_swap_over "${swap% *}" "${swap#* }" "$PD_MAX_SWAP_PCT"; then why="$why swap $sp % > $PD_MAX_SWAP_PCT %;"; fi
    swap_show="$(printf '%.0f of %.0f MB' "${swap% *}" "${swap#* }"), $sp %"
  else swap_show="unreadable"; why="$why the swap use could not be read;"; fi
  if [ "$6" = 0 ] && pd_ps_valid names "$5"; then :; else why="$why the process names could not be read;"; fi
  if [ "$8" = 0 ] && pd_ps_valid etime "$7"; then :; else why="$why the process list could not be read;"; fi
  case "$why" in *"process"*) busy=" unreadable";; *) busy="$(pd_busy "$5" "$7")"; if [ -n "$busy" ]; then why="$why running:$busy;"; fi;; esac
  if [ "${10}" = 0 ] && disk_show="$(pd_parse_disk_written "$9")"; then disk_show="$disk_show bytes since boot"
  else disk_show="unreadable"; why="$why the disk write counter could not be read;"; fi
  if [ "${12}" = 0 ] && avail="$(pd_parse_df_avail "${11}")"; then
    space_show="$avail bytes free, ${13} needed"
    if pd_gt "${13}" "$avail"; then why="$why free space $avail < ${13} bytes;"; fi
  else space_show="unreadable"; why="$why the free space could not be read;"; fi
  if [ "${14:-0}" = 1 ]; then
    echo "1-minute load average: $load1 (limit $PD_MAX_LOAD1)"
    echo "swap used: $swap_show (limit $PD_MAX_SWAP_PCT %)"
    echo "build and test processes ($PD_BUSY_PROGRAMS, vitest):${busy:- none}"
    echo "disk write counter: $disk_show"
    echo "free space in /private/tmp: $space_show"
    if [ -z "$why" ]; then echo "Verdict: free"; else echo "Verdict: not free:$why"; fi
  fi
  [ -z "$why" ]
}

# --- Processes -----------------------------------------------------------

# Seconds of a `ps` time or elapsed time ([[dd-]hh:]mm:ss[.cc]); fails on garbage
pd_secs() {
  printf '%s\n' "$1" | awk '
    !/^([0-9]+-)?([0-9]+:)?[0-9]+:[0-9]+(\.[0-9]+)?$/ { bad = 1; exit }
    { d = 0; t = $0; if (index(t, "-")) { d = substr(t, 1, index(t, "-") - 1); t = substr(t, index(t, "-") + 1) }
      n = split(t, a, ":"); s = 0; for (i = 1; i <= n; i++) s = s * 60 + a[i]; printf "%.2f\n", s + d * 86400 }
    END { exit bad }'
}

# Pids in an etime list whose command is exactly $2 or starts with "$2 "
# (compared as text, never as a pattern), started at most $3 seconds ago
# (empty: any age). With $4 = exact, only commands equal to $2. A row whose
# elapsed time is not of ps's form is skipped
pd_pids_of() {
  printf '%s\n' "$1" | P="$2" A="${3:-}" X="${4:-}" awk '
    !/^ *[0-9]+ +([0-9]+-)?([0-9][0-9]:)?[0-9][0-9]:[0-9][0-9] / { next }
    { pid = $1; et = $2; line = $0; sub(/^ *[0-9]+ +[^ ]+ /, "", line)
      p = ENVIRON["P"]; if (line != p && (ENVIRON["X"] == "exact" || index(line, p " ") != 1)) next
      if (ENVIRON["A"] != "") { d = 0; t = et; if (index(t, "-")) { d = substr(t, 1, index(t, "-") - 1); t = substr(t, index(t, "-") + 1) }
        n = split(t, a, ":"); s = 0; for (i = 1; i <= n; i++) s = s * 60 + a[i]; if (s + d * 86400 > ENVIRON["A"] + 0) next }
      print pid }'
}

# Pids in an etime list whose command mentions $2 anywhere (an earlier run's)
pd_mentions() { printf '%s\n' "$1" | T="$2" awk '{ l = $0; sub(/^ *[0-9]+ +[^ ]+ +/, "", l); if (index(l, ENVIRON["T"])) print $1 }'; }

# The live runners in an lstart list: an agent-mcr --runner whose line does not mention $2
pd_live_runners() {
  printf '%s\n' "$1" | B="$2" awk '$NF == "--runner" && index($0, "/agent-mcr --runner") && !index($0, ENVIRON["B"]) { gsub(/  +/, " "); sub(/^ +/, ""); print }'
}

# Pids of a run in an etime list: a command of those after $2, started since
# the epoch second $2
pd_ours() {
  local snap="$1" age p
  age=$(( $(date +%s) - $2 + 1 )); shift 2
  for p in "$@"; do pd_pids_of "$snap" "$p" "$age"; done
}

# The live readings, one function each, so that selftest.sh can put a bad one
# in the place of each
pd_read_load() { /usr/sbin/sysctl -n vm.loadavg 2>&1; }
pd_read_swap() { /usr/sbin/sysctl -n vm.swapusage 2>&1; }
pd_read_names() { /bin/ps -axo pid=,ucomm= 2>/dev/null; }
pd_read_procs() { /bin/ps -axww -o pid=,etime=,command= 2>/dev/null; }
pd_read_disk() { /usr/sbin/ioreg -c IOBlockStorageDriver -r -d 1 -w 0 2>/dev/null; }
pd_read_df() { /bin/df -k -P /private/tmp 2>/dev/null; }
# One process's row, read just before a signal to it
pd_read_one() { /bin/ps -ww -o pid=,etime=,command= -p "$1" 2>/dev/null; }

# The free-Mac verdict from the live readings: $1 free bytes needed, $2=1 prints
pd_free_mac() {
  local l s n p d f lr sr nr pr dr fr
  l="$(pd_read_load)" && lr=0 || lr=$?
  s="$(pd_read_swap)" && sr=0 || sr=$?
  n="$(pd_read_names)" && nr=0 || nr=$?
  p="$(pd_read_procs)" && pr=0 || pr=$?
  d="$(pd_read_disk)" && dr=0 || dr=$?
  f="$(pd_read_df)" && fr=0 || fr=$?
  pd_judge "$l" "$lr" "$s" "$sr" "$n" "$nr" "$p" "$pr" "$d" "$dr" "$f" "$fr" "$1" "${2:-0}"
}
# The disk counter, and the free bytes, live; fail when unreadable
pd_disk_written() { local d; d="$(pd_read_disk)" || return 1; pd_parse_disk_written "$d"; }
pd_free_bytes() { local f; f="$(pd_read_df)" || return 1; pd_parse_df_avail "$f"; }

# Stop a run's processes (pd_ours: started since $1, a command of the rest).
# Each signal goes to a pid whose row is read again just before it and is
# still the run's; TERM, then KILL from 3 s. Fails, naming them, when any is
# left after 5 s, or when the process list cannot be read (then it signals nothing)
pd_stop() {
  local started="$1" i=0 snap pids="" p sig
  shift
  while [ $i -lt 50 ]; do
    if ! snap="$(pd_read_procs)" || ! pd_ps_valid etime "$snap"; then echo "the process list cannot be read"; return 2; fi
    pids="$(pd_ours "$snap" "$started" "$@")"
    [ -n "$pids" ] || return 0
    sig=TERM; [ $i -lt 30 ] || sig=KILL
    for p in $pids; do
      if [ -n "$(pd_ours "$(pd_read_one "$p")" "$started" "$@")" ]; then kill -"$sig" "$p" 2>/dev/null || true; fi
    done
    /bin/sleep 0.1; i=$((i + 1))
  done
  echo "still running: $(printf '%s\n' "$pids" | paste -sd' ' -)"
  return 1
}

# Why a run must end now, from the reaper's view: the owner (pid $1, start
# time $2) gone, its heartbeat file $3 older than $4 s or unreadable, the hard
# deadline $5 passed, the disk counter above $6 + budget $7 or unreadable,
# free space below $8 or unreadable. Prints the reason; fails when there is none
pd_reap_why() {
  local now m d f
  now=$(date +%s)
  [ "$(/bin/ps -o lstart= -p "$1" 2>/dev/null | sed 's/ *$//')" = "$2" ] || { echo "the owner is gone"; return 0; }
  m="$(/usr/bin/stat -f %m "$3" 2>/dev/null)"
  case "$m" in '' | *[!0-9]*) echo "the watch's heartbeat cannot be read"; return 0;; esac
  [ $((now - m)) -le "$4" ] || { echo "the watch stalled ($((now - m)) s without a heartbeat)"; return 0; }
  [ "$now" -le "$5" ] || { echo "the hard deadline passed"; return 0; }
  d="$(pd_disk_written)" || { echo "the disk write counter cannot be read"; return 0; }
  if pd_over_budget "$d" "$6" "$7"; then echo "the disk writes passed the budget ($((d - $6)) bytes)"; return 0; fi
  f="$(pd_free_bytes)" || { echo "the free space cannot be read"; return 0; }
  if pd_gt "$8" "$f"; then echo "free space $f < $8 bytes"; return 0; fi
  return 1
}

# The reaper, in a session of its own beside the owner, outliving it: every
# second pd_reap_why with $1 to $8. On a reason it writes it to $9, stops the
# run (pd_stop ${10} and the commands after it), stops the owner if it is
# still there, and ends. Ignores HUP and INT: a closed terminal and Ctrl-C go
# to the owner, whose own cleanup runs
pd_reaper() {
  local a1="$1" a2="$2" a3="$3" a4="$4" a5="$5" a6="$6" a7="$7" a8="$8" log="$9" started="${10}" why
  shift 10
  set +e
  trap '' HUP INT
  while :; do
    /bin/sleep 1
    why="$(pd_reap_why "$a1" "$a2" "$a3" "$a4" "$a5" "$a6" "$a7" "$a8")" || continue
    echo "$(date +%H:%M:%S) reaper: $why; stopping the run" >> "$log"
    pd_stop "$started" "$@" >> "$log" 2>&1
    if [ "$(/bin/ps -o lstart= -p "$a1" 2>/dev/null | sed 's/ *$//')" = "$a2" ]; then kill -TERM "$a1" 2>/dev/null; fi
    return 0
  done
}

# --- The run -------------------------------------------------------------

# A run home: below PD_RUNS, named by mktemp
pd_run_home() {
  case "$1" in "$PD_RUNS"/run-?*) ;; *) return 1;; esac
  case "${1#"$PD_RUNS"/run-}" in *[!A-Za-z0-9]*) return 1;; esac
}

# A run's options: mode, agents, minutes, load, idle-after, debug (0 or 1),
# write budget in GB. Prints why when they are refused (the MCR-348 limits)
pd_options() {
  case "$1" in services | window) ;; *) echo "the mode is services or window"; return 1;; esac
  case "$2$3$5" in '' | *[!0-9]*) echo "--agents, --minutes and --idle-after take whole numbers"; return 1;; esac
  case "$2" in ?????*) echo "--agents: 1 to 40"; return 1;; esac
  case "$3" in ??????*) echo "--minutes: at most 9999"; return 1;; esac
  [ "$2" -ge 1 ] && [ "$2" -le 40 ] || { echo "--agents: 1 to 40 (the service runs at most 40 sessions)"; return 1; }
  [ "$3" -ge 1 ] || { echo "--minutes: 1 or more"; return 1; }
  case "$4" in busy | idle) ;; *) echo "--load busy|idle"; return 1;; esac
  pd_budget_bytes "$7" >/dev/null || { echo "--write-budget-gb takes a number above 0"; return 1; }
  case "$6" in 0) ;; 1)
    [ "$1" = services ] || { echo "--debug: services only (the window mode measures the release program)"; return 1; }
    [ "$2" -le "$PD_DEBUG_MAX_AGENTS" ] && [ "$3" -le "$PD_DEBUG_MAX_MINUTES" ] || { echo "--debug is a smoke run: at most $PD_DEBUG_MAX_AGENTS agents and $PD_DEBUG_MAX_MINUTES minutes"; return 1; };;
    *) echo "--debug takes no value"; return 1;; esac
}

pd_default_budget() { awk -v g="$PD_WRITE_BUDGET_GB_PER_10_MIN" -v m="$1" 'BEGIN { printf "%.1f", g * m / 10 }'; }
pd_budget_bytes() { pd_number "$1" && awk -v g="$1" 'BEGIN { if (g <= 0) exit 1; printf "%.0f", g * 1e9 }'; }

# Whether the bytes written since the start pass the budget: $1 counter now,
# $2 at the start, $3 budget. Unreadable, or a counter that went back, is over
pd_over_budget() {
  case "$1" in '' | *[!0-9]*) return 0;; esac
  case "$2" in '' | *[!0-9]*) return 0;; esac
  case "$3" in '' | *[!0-9]*) return 0;; esac
  awk -v n="$1" -v s="$2" -v b="$3" 'BEGIN { exit !(n < s || n - s > b) }'
}

# The driver's groups: `$2 <id>` in the background for each id after it, at
# most $1 and never more than PD_DRIVER_PARALLEL at a time, each group waited for
pd_batch() {
  local max="$1" fn="$2" running=0 id
  shift 2
  case "$max" in '' | *[!0-9]*) max=1;; esac
  [ "$max" -ge 1 ] || max=1
  [ "$max" -le "$PD_DRIVER_PARALLEL" ] || max="$PD_DRIVER_PARALLEL"
  for id in "$@"; do
    "$fn" "$id" &
    running=$((running + 1))
    if [ "$running" -ge "$max" ]; then wait; running=0; fi
  done
  wait
}

# Whether the screen is locked, from `ioreg -n Root -d1` ($1) and its XML form
# ($2): 0 locked, 1 unlocked, 2 unknown (treated as locked). Unlocked only when
# the text has the line "IOConsoleLocked" = No, neither form says locked, and
# the XML is a plist
pd_screen_locked() {
  local xml
  case "$1" in *'"CGSSessionScreenIsLocked"=Yes'* | *'"IOConsoleLocked" = Yes'*) return 0;; esac
  xml="$(printf '%s\n' "$2" | tr -d ' \t\n')"
  case "$xml" in *'<key>CGSSessionScreenIsLocked</key><true/>'*) return 0;; esac
  case "$xml" in *'<plist'*'</plist>') ;; *) return 2;; esac
  printf '%s\n' "$1" | grep -Eq '^[ |]*"IOConsoleLocked" = No$' && return 1
  return 2
}

# WebKit processes of kind $2 (WebContent, GPU) in `pid command` lines
pd_pick_webkit() { printf '%s\n' "$1" | K="$2" awk 'index($0, "com.apple.WebKit." ENVIRON["K"]) { print $1 }'; }

# --- The sampler's parsers: empty when unreadable, never 0 ----------------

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
pd_fp_total() {
  local pair
  pair="$(printf '%s\n' "$1" | sed -n 's/.*Footprint: \([0-9.][0-9.]*\) \([A-Za-z][A-Za-z]*\) .*/\1 \2/p' | head -1)"
  [ -n "$pair" ] || return 0
  pd_mb "${pair% *}" "${pair#* }" || true
}
pd_fp_part() {
  printf '%s\n' "$1" | W="$2" awk '
    function mb(v, u) { if (u == "B" || u == "bytes") return v / 1048576; if (u == "KB") return v / 1024; if (u == "MB") return v; if (u == "GB") return v * 1024; return -1 }
    { w = ENVIRON["W"]; if (length($0) <= length(w) || substr($0, length($0) - length(w) + 1) != w) next
      if ($1 !~ /^[0-9]+(\.[0-9]+)?$/) next; m = mb($1, $2); if (m < 0) next; s += m; n++ }
    END { if (n) printf "%.1f", s }'
}
pd_parse_front() { printf '%s\n' "$1" | sed -n 's/^"[^"]*"="\(.*\)"$/\1/p' | head -1 | tr -d ',\n'; }
