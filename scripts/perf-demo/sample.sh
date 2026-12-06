#!/bin/bash
# The perf demo's sampler (MCR-331): a CSV row every 5 s about the demo's own
# processes, read-only. run.sh starts it as `sample.sh <run home> <results folder>`
# and writes samples.csv and samples-stats.csv there, both new (an existing
# file or link is refused). It ends on TERM or INT, when the demo's service
# is gone, and when a row cannot be written. Per row:
#   time, elapsed_s, front (the app in front, from lsappinfo)
#   per process (service, runner, app, webcontent, gpu): pid, cpu_pct over the
#     process's own interval and cpu_s in all (from `ps -o time=`), footprint_mb
#   webcontent_malloc_mb (WebKit Malloc), webcontent_graphics_mb, gpu_graphics_mb
#   agents (stand-ins running), agents_cpu_pct (all of them together)
#   state_writes (since the sampler started), state_writes_interval,
#   state_written_mb (bytes of those writes), state_size_mb (the file now)
#   page_hidden, page_switches: what the demo page says of itself, read by
#     page-reading.sh next to this file when it exists (MCR-338 adds it)
#   stats: how many numbers the service's `stats` op returned (MCR-330); NA
#     when it gave none. The numbers go to samples-stats.csv as time,key,value.
# The service, runner and app are found by their exact command in the home;
# WebContent and GPU by the pids run.sh noted, while each is still WebKit's.
# An empty cell is a reading that could not be taken, never a measured zero.
# State-file writes are seen by polling the file every 50 ms (every write is a
# new file renamed over the old one, so a new inode is a write): a lower
# bound, for measuring only; the write budget is run.sh's, from the disk counter.
set -u
. "$(cd "$(dirname "$0")" && pwd)/lib.sh"
demo="${1:-}"; res="${2:-}"; every=5
pd_run_home "$demo" && [ -d "$demo" ] && [ ! -L "$demo" ] || { echo "sample.sh: not a run's home: $demo"; exit 2; }
case "$res" in "$PD_RESULTS"/?*) ;; *) echo "sample.sh: not a results folder below $PD_RESULTS: $res"; exit 2;; esac
case "$res" in *[!A-Za-z0-9/_-]* | */../* | */..) echo "sample.sh: not a plain results folder: $res"; exit 2;; esac
[ -d "$res" ] && [ ! -L "$res" ] || { echo "sample.sh: no results folder $res"; exit 2; }
bin="$demo/agent-mcr-demo"
config="$demo/Library/Application Support/agent-mcr"
state="$config/harness-state.json"
sock="$config/harness.sock"
out="$res/samples.csv"; stats_out="$res/samples-stats.csv"
# New files only: noclobber opens with O_EXCL, which refuses an existing file or link
set -C
{ : > "$out" && : > "$stats_out"; } 2>/dev/null || { echo "sample.sh: $out or $stats_out exists: a sampler never writes over an earlier file"; exit 2; }
set +C

now() { /usr/bin/perl -MTime::HiRes=time -e 'printf "%.3f", time'; }
# The one process of the home's program with exactly this command, if any
one() { pd_pids_of "$snap" "$1" "" exact | awk 'NR == 1 { p = $1 } END { if (NR == 1) print p }'; }
# A WebKit process run.sh noted (pids: webcontent=, gpu=), while it is still WebKit's of that kind
noted() {
  local p
  p="$(sed -n "s/^$1=\([0-9][0-9]*\)\$/\1/p" "$demo/pids" 2>/dev/null | head -1)"
  [ -n "$p" ] && /bin/ps -ww -o command= -p "$p" 2>/dev/null | grep -q "com\.apple\.WebKit\.$2" && echo "$p"
}
# CPU seconds of a process; empty when it cannot be read
secs() { local t; t="$(/bin/ps -o time= -p "$1" 2>/dev/null | tr -d ' ')" || return 0; pd_secs "$t" || true; }
front() { pd_parse_front "$(lsappinfo info -only name "$(lsappinfo front 2>/dev/null)" 2>/dev/null || true)"; }

# The state file's writes, counted in the background until the sampler ends.
# Its line ("time writes bytes ok"), rewritten once a second; ok is 0 while
# the file cannot be read, and the columns are then empty
watch_file="$demo/sample-state-writes"
/usr/bin/perl -MTime::HiRes=sleep,stat,time -e '
  my ($file, $out, $parent) = @ARGV; my ($writes, $bytes, $last, $told, $ok) = (0, 0, "", 0, 0);
  while (getppid() == $parent) {
    my @s = stat $file; $ok = @s ? 1 : 0;
    if (@s) { my $id = "$s[1]:$s[9]"; if ($last ne "" && $id ne $last) { $writes++; $bytes += $s[7]; } $last = $id; }
    if (time - $told >= 1) { $told = time; if (open(my $f, ">", "$out.tmp")) { print $f "$told $writes $bytes $ok\n"; close $f; rename "$out.tmp", $out; } }
    sleep 0.05;
  }' "$state" "$watch_file" "$$" &
trap 'exit 0' TERM INT

# The service's own counters (MCR-330), asked on the demo's socket. Prints the
# number of numeric fields and writes them to the stats CSV; "NA" when the op
# is unknown, refused, unanswered or gave no number (at this commit a Perl
# client is refused: only hello is open to a program other than the service's
# own, so NA is expected until MCR-330 gives a way that is validated then)
stats() {
  /usr/bin/perl -MIO::Socket::UNIX -MJSON::PP -e '
    my ($sock, $out, $time) = @ARGV;
    local $SIG{ALRM} = sub { print "NA"; exit 0 }; alarm 3;
    my $s = IO::Socket::UNIX->new(Peer => $sock) or do { print "NA"; exit 0 };
    print $s qq({"op":"stats"}\n); my $line = <$s>; close $s; alarm 0;
    my $v = eval { JSON::PP->new->decode($line // "") };
    if (ref $v ne "HASH" || exists $v->{error}) { print "NA"; exit 0 }
    my @rows;
    my $walk; $walk = sub { my ($p, $x) = @_;
      if (ref $x eq "HASH") { $walk->($p eq "" ? $_ : "$p.$_", $x->{$_}) for sort keys %$x }
      elsif (ref $x eq "ARRAY") { $walk->("$p.$_", $x->[$_]) for 0 .. $#$x }
      elsif (defined $x && !ref $x && $x =~ /^-?(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+)(?:[eE][-+]?[0-9]+)?$/) { $p =~ s/[,\s]/_/g; push @rows, "$time,$p,$x" } };
    $walk->("", $v);
    @rows or do { print "NA"; exit 0 };
    open(my $f, ">>", $out) or do { print "NA"; exit 0 }; print $f "$_\n" for @rows; close $f or do { print "NA"; exit 0 }; print scalar @rows;' "$sock" "$stats_out" "$1"
}

# The seam for MCR-338's page driver: "hidden,switches" from page-reading.sh
# when it is there, two empty columns when not
page() {
  reader="$(dirname "$0")/page-reading.sh"
  if [ -x "$reader" ]; then "$reader" "$demo" 2>/dev/null | head -1 | tr -cd '0-9,' | awk -F, '{ printf "%s,%s", $1, $2 }'; else printf ','; fi
}

procs="service runner app webcontent gpu"
head="time,elapsed_s,front"
for p in $procs; do head="$head,${p}_pid,${p}_cpu_pct,${p}_cpu_s,${p}_footprint_mb"; done
head="$head,webcontent_malloc_mb,webcontent_graphics_mb,gpu_graphics_mb,agents,agents_cpu_pct,state_writes,state_writes_interval,state_written_mb,state_size_mb,page_hidden,page_switches,stats"
{ echo "$head" >> "$out" && echo "time,key,value" >> "$stats_out"; } || { echo "sample.sh: the CSV cannot be written" >&2; exit 3; }

t0="$(now)"; last_writes=""; last_agents=""; last_agents_t=""
# Last CPU seconds and the time they were read, per process and pid (bash 3.2:
# no associative arrays): each process's percentage is over its own interval
cpu_last() { eval "echo \${cpu_$1:-}"; }
row=0
while :; do
  row=$((row + 1))
  snap="$(pd_read_procs)" && pd_ps_valid etime "$snap" || snap=""
  service="$(one "$bin --harness")"
  if [ -z "$service" ]; then
    [ -z "$snap" ] || { echo "sample.sh: the demo service is gone; stopping" >&2; exit 3; }
  fi
  line="$(date +%H:%M:%S),$(awk -v a="$t0" -v b="$(now)" 'BEGIN { printf "%.0f", b - a }'),$(front)"
  wc_fp=""; gpu_fp=""
  for p in $procs; do
    case "$p" in
      service) pid="$service";;
      runner) pid="$(one "$bin --runner")";;
      app) pid="$(one "$bin")";;
      webcontent) pid="$(noted webcontent WebContent || true)";;
      gpu) pid="$(noted gpu GPU || true)";;
    esac
    if [ -z "$pid" ]; then line="$line,,,,"; continue; fi
    t="$(now)"; s="$(secs "$pid")"
    prev="$(cpu_last "${p}_$pid")"
    pct=""
    if [ -n "$prev" ] && [ -n "$s" ]; then pct="$(awk -v a="${prev#* }" -v b="$s" -v ta="${prev% *}" -v tb="$t" 'BEGIN { d = tb - ta; if (d > 0) printf "%.1f", (b - a) * 100 / d }')"; fi
    if [ -n "$s" ]; then eval "cpu_${p}_$pid=\"$t $s\""; fi
    fp="$(footprint "$pid" 2>/dev/null || true)"
    [ "$p" = webcontent ] && wc_fp="$fp"
    [ "$p" = gpu ] && gpu_fp="$fp"
    line="$line,$pid,$pct,$s,$(pd_fp_total "$fp")"
  done
  wc_malloc=""; wc_gr=""; gpu_gr=""
  if [ -n "$wc_fp" ]; then wc_malloc="$(pd_fp_part "$wc_fp" "WebKit Malloc")"; wc_gr="$(pd_fp_part "$wc_fp" "(graphics)")"; fi
  if [ -n "$gpu_fp" ]; then gpu_gr="$(pd_fp_part "$gpu_fp" "(graphics)")"; fi
  # The stand-ins: perl running the home's `claude`; empty when the list cannot be read
  n_agents=""; agents_pct=""
  if [ -n "$snap" ]; then
    agents="$(pd_pids_of "$snap" "/usr/bin/perl -x $demo/bin/claude" | paste -sd, - || true)"
    n_agents=0; [ -n "$agents" ] && n_agents="$(printf '%s\n' "$agents" | awk -F, '{ print NF }')"
    t="$(now)"
    now_list=""
    if [ -n "$agents" ]; then now_list="$(/bin/ps -o pid=,time= -p "$agents" 2>/dev/null | while read -r ap at; do printf '%s %s\n' "$ap" "$(pd_secs "$at" || echo x)"; done)"; fi
    if [ -n "$last_agents_t" ]; then
      agents_pct="$(printf '%s\n--\n%s\n' "$last_agents" "$now_list" | awk -v d="$(awk -v a="$last_agents_t" -v b="$t" 'BEGIN { print b - a }')" '$1 == "--" { b = 1; next } $2 == "x" { next } !b { was[$1] = $2; next } ($1 in was) { s += $2 - was[$1] } END { if (d > 0) printf "%.1f", s * 100 / d }')"
    fi
    last_agents="$now_list"; last_agents_t="$t"
  fi
  # The watcher's counts, when its line is at most 2 s old and the file was readable
  writes=""; interval=""; written=""
  if read -r wt w_n w_b w_ok < "$watch_file" 2>/dev/null && [ "$w_ok" = 1 ] \
      && awk -v a="$wt" -v b="$(now)" 'BEGIN { exit !(b - a <= 2) }'; then
    writes="$w_n"; written="$(awk -v b="$w_b" 'BEGIN { printf "%.1f", b / 1048576 }')"
    [ -n "$last_writes" ] && interval=$((writes - last_writes))
    last_writes="$writes"
  else last_writes=""
  fi
  size="$(/usr/bin/stat -f %z "$state" 2>/dev/null || true)"
  [ -n "$size" ] && size="$(awk -v b="$size" 'BEGIN { printf "%.2f", b / 1048576 }')"
  line="$line,$wc_malloc,$wc_gr,$gpu_gr,$n_agents,$agents_pct,$writes,$interval,$written,$size,$(page),$(stats "$(date +%H:%M:%S)")"
  echo "$line" >> "$out" || { echo "sample.sh: a row cannot be written; stopping" >&2; exit 3; }
  # The next row on the grid, not after the time this one took
  wait_s="$(awk -v a="$t0" -v n="$row" -v e="$every" -v now="$(now)" 'BEGIN { w = a + n * e - now; if (w < 0.2) w = 0.2; printf "%.2f", w }')"
  /bin/sleep "$wait_s" &
  wait $!
done
