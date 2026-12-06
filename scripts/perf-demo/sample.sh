#!/bin/bash
# The perf demo's sampler (MCR-331): a CSV row every few seconds about the
# demo's own processes, read-only. run.sh starts it; by hand:
#
#   scripts/perf-demo/sample.sh <demo home> <out.csv> [seconds between rows, default 5]
#
# It samples only the processes run.sh recorded (<name>.id: pid, start time
# and command) and only while each is still the recorded process, and refuses
# a home without run.sh's marker and an output file that exists. It ends on
# TERM or INT, or when the demo's service is gone. Per row:
#   time, elapsed_s, front (the app in front, from lsappinfo)
#   per process (service, runner, app, webcontent, gpu): pid, cpu_pct over the
#     process's own interval and cpu_s in all (from `ps -o time=`), footprint_mb
#   webcontent_malloc_mb (WebKit Malloc), webcontent_graphics_mb, gpu_graphics_mb
#   agents (stand-ins running), agents_cpu_pct (all of them together)
#   state_writes (since the sampler started), state_writes_interval,
#   state_written_mb (bytes of those writes), state_size_mb (the file now)
#   page_hidden, page_switches: what the demo page says of itself (1 when
#     hidden, the driver's session switches so far), read by page-reading.sh
#     next to this file when it exists (MCR-338 adds it); empty until then
#   stats: how many numbers the service's `stats` op returned (MCR-330);
#     NA when it gave none (unknown op, refused or no answer). The numbers go to <out>-stats.csv
#     as time,key,value, one row per number.
# An empty cell is a reading that could not be taken, never a measured zero.
# State-file writes are seen by polling the file every 50 ms: every write is
# a new file renamed over the old one, so a new inode is a write. Two writes
# within 50 ms count as one, so these columns are a lower bound and measure
# only; the write budget is kept by run.sh from the disk's own counter.
# The stand-ins' CPU counts the stand-ins running at both rows.
set -u
. "$(cd "$(dirname "$0")" && pwd)/lib.sh"
demo="${1:?usage: sample.sh <demo home> <out.csv> [seconds]}"
out="${2:?usage: sample.sh <demo home> <out.csv> [seconds]}"
every="${3:-5}"
bin="$demo/agent-mcr-demo"
config="$demo/Library/Application Support/agent-mcr"
state="$config/harness-state.json"
sock="$config/harness.sock"
case "$every" in ''|*[!0-9]*) echo "seconds must be a whole number"; exit 2;; esac
# Only a perf demo home whose marker binds it, and a new output file outside
# it and outside your Library
real_home="$(eval "cd ~$(/usr/bin/id -un)" 2>/dev/null && pwd -P)" || real_home=""
pd_home_verdict "$demo" "$real_home" >/dev/null || { echo "sample.sh: not an acceptable demo home: $demo"; exit 2; }
[ -d "$demo" ] && [ ! -L "$demo" ] && [ -f "$demo/.mcr-perf-demo-home" ] && [ ! -L "$demo/.mcr-perf-demo-home" ] \
  && pd_marker_token "$(head -c 400 "$demo/.mcr-perf-demo-home")" "$demo" "$(/usr/bin/stat -f '%d:%i' "$demo")" "$(/usr/bin/id -u)" >/dev/null \
  || { echo "sample.sh: $demo is not a perf demo home made by run.sh"; exit 2; }
[ -x "$bin" ] || { echo "No demo program in $demo"; exit 2; }
out_dir="$(cd "$(dirname "$out")" 2>/dev/null && pwd -P)" || { echo "sample.sh: the output folder does not exist"; exit 2; }
out="$out_dir/$(basename "$out")"
stats_out="${out%.csv}-stats.csv"
pd_results_verdict "$out_dir" "$demo" "$real_home" >/dev/null || { echo "sample.sh: the output folder ($out_dir) is in the demo home or your Library, or not a plain path"; exit 2; }
[ ! -e "$out" ] && [ ! -e "$stats_out" ] || { echo "sample.sh: $out or $stats_out exists: a sampler never appends to an earlier run"; exit 2; }

now() { /usr/bin/perl -MTime::HiRes=time -e 'printf "%.3f", time'; }
# A process run.sh recorded (<name>.id: pid, start time, command), while it is
# still that process: prints its pid
rec() {
  local f="$demo/$1.id" pid s c
  [ -f "$f" ] || return 1
  pid="$(sed -n 1p "$f")"
  s="$(/bin/ps -o lstart= -p "$pid" 2>/dev/null | sed 's/ *$//' || true)"
  c="$(/bin/ps -ww -o command= -p "$pid" 2>/dev/null | sed 's/ *$//' || true)"
  pd_same_proc "$(sed -n 2p "$f")" "$(sed -n 3p "$f")" "$s" "$c" && echo "$pid"
}
# CPU seconds of a process; empty when it cannot be read
secs() { local t; t="$(/bin/ps -o time= -p "$1" 2>/dev/null | tr -d ' ')" || return 0; pd_secs "$t" || true; }
front() { pd_parse_front "$(lsappinfo info -only name "$(lsappinfo front 2>/dev/null)" 2>/dev/null || true)"; }

# The state file's writes, counted in the background until the sampler ends
watch_file="$demo/sample-state-writes"
rm -f "$watch_file"
/usr/bin/perl -MTime::HiRes=sleep,stat,time -e '
  my ($file, $out, $parent) = @ARGV; my ($writes, $bytes, $last, $told) = (0, 0, "", "");
  while (kill 0, $parent) {
    my @s = stat $file;
    if (@s) { my $id = "$s[1]:$s[9]"; if ($last ne "" && $id ne $last) { $writes++; $bytes += $s[7]; } $last = $id; }
    my $line = time . " $writes $bytes";
    if (open(my $f, ">", "$out.tmp")) { print $f "$line\n"; close $f; rename "$out.tmp", $out; }
    sleep 0.05;
  }' "$state" "$watch_file" "$$" &
watcher=$!
trap 'kill "$watcher" 2>/dev/null; exit 0' TERM INT
trap 'kill "$watcher" 2>/dev/null' EXIT

# The service's own counters (MCR-330), asked on the demo's socket. Prints the
# number of numeric fields and writes them to the stats CSV; "NA" when the op
# is unknown, refused or unanswered (at this commit a Perl client is refused:
# only hello is open to a program other than the service's own, so NA is
# expected until MCR-330 gives a way that is validated then)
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
      elsif (defined $x && !ref $x && $x =~ /^-?[0-9.]+(?:[eE][-+]?[0-9]+)?$/) { $p =~ s/[,\s]/_/g; push @rows, "$time,$p,$x" } };
    $walk->("", $v);
    open(my $f, ">>", $out) or do { print "NA"; exit 0 }; print $f "$_\n" for @rows; close $f; print scalar @rows;' "$sock" "$stats_out" "$1"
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
echo "$head" > "$out"
echo "time,key,value" > "$stats_out"

t0="$(now)"; last_writes=""; last_agents=""; last_agents_t=""
# Last CPU seconds and the time they were read, per process and pid (bash 3.2:
# no associative arrays): each process's percentage is over its own interval
cpu_last() { eval "echo \${cpu_$1:-}"; }
row=0
while :; do
  row=$((row + 1))
  service="$(rec harness || true)"
  [ -n "$service" ] || { echo "sample.sh: the demo service is gone; stopping" >&2; exit 3; }
  line="$(date +%H:%M:%S),$(awk -v a="$t0" -v b="$(now)" 'BEGIN { printf "%.0f", b - a }'),$(front)"
  wc_fp=""; gpu_fp=""
  for p in $procs; do
    case "$p" in
      service) pid="$service";;
      runner) pid="$(rec runner || true)";;
      app) pid="$(rec app || true)";;
      webcontent) pid="$(rec wk_webcontent || true)";;
      gpu) pid="$(rec wk_gpu || true)";;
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
  # The stand-ins: their command line starts with perl running the demo's `claude`
  n_agents=""; agents_pct=""
  if snap="$(/bin/ps -axww -o pid=,etime=,command= 2>/dev/null)"; then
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
  # The watcher's counts, when it is alive and its line is fresh (at most 2 s old)
  writes=""; interval=""; written=""
  if kill -0 "$watcher" 2>/dev/null && read -r wt w_n w_b < "$watch_file" 2>/dev/null \
      && awk -v a="$wt" -v b="$(now)" 'BEGIN { exit !(b - a <= 2) }'; then
    writes="$w_n"; written="$(awk -v b="$w_b" 'BEGIN { printf "%.1f", b / 1048576 }')"
    [ -n "$last_writes" ] && interval=$((writes - last_writes))
    last_writes="$writes"
  fi
  size="$(/usr/bin/stat -f %z "$state" 2>/dev/null || true)"
  [ -n "$size" ] && size="$(awk -v b="$size" 'BEGIN { printf "%.2f", b / 1048576 }')"
  line="$line,$wc_malloc,$wc_gr,$gpu_gr,$n_agents,$agents_pct,$writes,$interval,$written,$size,$(page),$(stats "$(date +%H:%M:%S)")"
  echo "$line" >> "$out"
  # The next row on the grid, not after the time this one took
  wait_s="$(awk -v a="$t0" -v n="$row" -v e="$every" -v now="$(now)" 'BEGIN { w = a + n * e - now; if (w < 0.2) w = 0.2; printf "%.2f", w }')"
  /bin/sleep "$wait_s" &
  wait $!
done
