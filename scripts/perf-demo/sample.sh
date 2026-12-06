#!/bin/bash
# The perf demo's sampler (MCR-331): a CSV row every few seconds about the
# demo's own processes, read-only. run.sh starts it; by hand:
#
#   scripts/perf-demo/sample.sh <demo home> <out.csv> [seconds between rows, default 5]
#
# It reads the pids the demo wrote (harness.pid, runner.pid, app.pid and, in
# window mode, webkit.pids) and samples a pid only while its command is still
# the demo's: the program in the demo home, or a WebKit process run.sh found
# for the demo window. It ends on TERM or INT, or when the demo's service is
# gone. Per row:
#   time, elapsed_s, front (the app in front, from lsappinfo)
#   per process (service, runner, app, webcontent, gpu): pid, cpu_pct over the
#     row's interval and cpu_s in all (from `ps -o time=`), footprint_mb
#   webcontent_malloc_mb (WebKit Malloc), webcontent_graphics_mb, gpu_graphics_mb
#   agents (stand-ins running), agents_cpu_pct (all of them together)
#   state_writes (since the sampler started), state_writes_interval,
#   state_written_mb (bytes of those writes), state_size_mb (the file now)
#   page_hidden, page_switches: what the demo page says of itself (1 when
#     hidden, the driver's session switches so far), read by page-reading.sh
#     next to this file when it exists (MCR-338 adds it); empty until then
#   stats: how many numbers the service's `stats` op returned (MCR-330);
#     empty when the service has no such op. The numbers go to <out>-stats.csv
#     as time,key,value, one row per number.
# State-file writes are seen by polling the file every 50 ms: every write is
# a new file renamed over the old one, so a new inode is a write. Two writes
# within 50 ms count as one; the `stats` counters, where present, are exact.
set -u
demo="${1:?usage: sample.sh <demo home> <out.csv> [seconds]}"
out="${2:?usage: sample.sh <demo home> <out.csv> [seconds]}"
every="${3:-5}"
bin="$demo/agent-mcr-demo"
config="$demo/Library/Application Support/agent-mcr"
state="$config/harness-state.json"
sock="$config/harness.sock"
stats_out="${out%.csv}-stats.csv"
case "$every" in ''|*[!0-9]*) echo "seconds must be a whole number"; exit 2;; esac
[ -x "$bin" ] || { echo "No demo program in $demo"; exit 2; }

now() { /usr/bin/perl -MTime::HiRes=time -e 'printf "%.3f", time'; }
pid_of() { cat "$demo/$1.pid" 2>/dev/null || echo 0; }
# A pid of the demo's program, or of the WebKit process run.sh noted for its window
ours() { case "$(ps -p "$1" -o command= 2>/dev/null)" in "$bin"|"$bin "*) return 0;; *) return 1;; esac; }
webkit_ours() { ps -p "$1" -o command= 2>/dev/null | grep -q "com.apple.WebKit.$2"; }
webkit_pid() { sed -n "s/^$1=\([0-9][0-9]*\)$/\1/p" "$demo/webkit.pids" 2>/dev/null | head -1; }
# CPU seconds of a process (ps prints [[dd-]hh:]mm:ss.cc)
to_secs='{ n = split($NF, a, /[-:]/); s = 0; split("1 60 3600 86400", m, " "); for (i = n; i >= 1; i--) s += a[i] * m[n - i + 1]; $NF = s; print }'
secs() { ps -o time= -p "$1" 2>/dev/null | awk "$to_secs"; }
# Megabytes of footprint's total, of one category, or of all graphics categories
mb() { awk '{ v = $1; u = $2; if (u == "GB") v *= 1024; else if (u == "KB") v /= 1024; else if (u == "B" || u == "bytes") v /= 1048576; printf "%.1f", v }'; }
fp_total() { printf '%s\n' "$1" | sed -n 's/.*Footprint: \([0-9.]*\) \([KMG]*B\).*/\1 \2/p' | head -1 | mb; }
fp_part() { printf '%s\n' "$1" | awk -v want="$2" 'length($0) > length(want) && substr($0, length($0) - length(want) + 1) == want { print $1, $2 }' | awk '{ v = $1; u = $2; if (u == "GB") v *= 1024; else if (u == "KB") v /= 1024; else if (u == "B") v /= 1048576; s += v } END { printf "%.1f", s }'; }
front() { lsappinfo info -only name "$(lsappinfo front 2>/dev/null)" 2>/dev/null | sed -n 's/^"\([^"]*\)".*/\1/p' | head -1 | tr -d ',\n'; }

# The state file's writes, counted in the background until the sampler ends
watch_file="$demo/sample-state-writes"
rm -f "$watch_file"
/usr/bin/perl -MTime::HiRes=sleep,stat -e '
  my ($file, $out, $parent) = @ARGV; my ($writes, $bytes, $last, $told) = (0, 0, "", "");
  while (kill 0, $parent) {
    my @s = stat $file;
    if (@s) { my $id = "$s[1]:$s[9]"; if ($last ne "" && $id ne $last) { $writes++; $bytes += $s[7]; } $last = $id; }
    my $line = "$writes $bytes";
    if ($line ne $told && open(my $f, ">", "$out.tmp")) { print $f "$line\n"; close $f; rename "$out.tmp", $out; $told = $line; }
    sleep 0.05;
  }' "$state" "$watch_file" "$$" &
watcher=$!
trap 'kill "$watcher" 2>/dev/null; exit 0' TERM INT
trap 'kill "$watcher" 2>/dev/null' EXIT

# The service's own counters (MCR-330), asked like `hello` on the demo's socket.
# Prints the number of numeric fields and writes them to the stats CSV; nothing
# when the op is unknown or the service does not answer
stats() {
  /usr/bin/perl -MIO::Socket::UNIX -MJSON::PP -e '
    my ($sock, $out, $time) = @ARGV;
    my $s = IO::Socket::UNIX->new(Peer => $sock) or exit 0;
    $s->timeout(3); local $SIG{ALRM} = sub { exit 0 }; alarm 3;
    print $s qq({"op":"stats"}\n); my $line = <$s>; close $s; alarm 0;
    my $v = eval { JSON::PP->new->decode($line // "") }; exit 0 if ref $v ne "HASH" || exists $v->{error};
    my @rows;
    my $walk; $walk = sub { my ($p, $x) = @_;
      if (ref $x eq "HASH") { $walk->($p eq "" ? $_ : "$p.$_", $x->{$_}) for sort keys %$x }
      elsif (ref $x eq "ARRAY") { $walk->("$p.$_", $x->[$_]) for 0 .. $#$x }
      elsif (defined $x && !ref $x && $x =~ /^-?[0-9.]+(?:[eE][-+]?[0-9]+)?$/) { $p =~ s/[,\s]/_/g; push @rows, "$time,$p,$x" } };
    $walk->("", $v);
    open(my $f, ">>", $out) or exit 0; print $f "$_\n" for @rows; close $f; print scalar @rows;' "$sock" "$stats_out" "$1"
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
[ -s "$out" ] || echo "$head" > "$out"
[ -s "$stats_out" ] || echo "time,key,value" > "$stats_out"

t0="$(now)"; last_t="$t0"; last_writes=0; last_agents=""
# Last CPU seconds per process, by pid (bash 3.2: no associative arrays)
cpu_last() { eval "echo \${cpu_$1:-}"; }
row=0
while :; do
  row=$((row + 1))
  service="$(pid_of harness)"
  ours "$service" || { echo "sample.sh: the demo service (pid $service) is gone; stopping" >&2; exit 3; }
  t="$(now)"; dt="$(awk -v a="$last_t" -v b="$t" 'BEGIN { d = b - a; if (d <= 0) d = 1; print d }')"
  line="$(date +%H:%M:%S),$(awk -v a="$t0" -v b="$t" 'BEGIN { printf "%.0f", b - a }'),$(front)"
  wc_fp=""; gpu_fp=""
  for p in $procs; do
    case "$p" in
      service) pid="$service";;
      runner) pid="$(pid_of runner)"; ours "$pid" || pid="";;
      app) pid="$(pid_of app)"; ours "$pid" || pid="";;
      webcontent) pid="$(webkit_pid webcontent)"; [ -n "$pid" ] && webkit_ours "$pid" WebContent || pid="";;
      gpu) pid="$(webkit_pid gpu)"; [ -n "$pid" ] && webkit_ours "$pid" GPU || pid="";;
    esac
    if [ -z "$pid" ] || [ "$pid" = 0 ]; then line="$line,,,,"; continue; fi
    s="$(secs "$pid")"
    prev="$(cpu_last "${p}_$pid")"
    pct=""; [ -n "$prev" ] && [ -n "$s" ] && pct="$(awk -v a="$prev" -v b="$s" -v d="$dt" 'BEGIN { printf "%.1f", (b - a) * 100 / d }')"
    eval "cpu_${p}_$pid=$s"
    fp="$(footprint "$pid" 2>/dev/null)"
    [ "$p" = webcontent ] && wc_fp="$fp"
    [ "$p" = gpu ] && gpu_fp="$fp"
    line="$line,$pid,$pct,$s,$(fp_total "$fp")"
  done
  wc_malloc=""; wc_gr=""; gpu_gr=""
  [ -n "$wc_fp" ] && { wc_malloc="$(fp_part "$wc_fp" "WebKit Malloc")"; wc_gr="$(fp_part "$wc_fp" "(graphics)")"; }
  [ -n "$gpu_fp" ] && gpu_gr="$(fp_part "$gpu_fp" "(graphics)")"
  # The stand-ins: their command line holds the demo's `claude`
  agents="$(pgrep -f "$demo/bin/claude" 2>/dev/null | paste -sd, -)"
  n_agents=0; agents_pct=""
  if [ -n "$agents" ]; then
    n_agents="$(printf '%s\n' "$agents" | awk -F, '{ print NF }')"
    # CPU of the stand-ins that ran at both rows, so one that starts or ends does not count
    now_list="$(ps -o pid=,time= -p "$agents" 2>/dev/null | awk "$to_secs")"
    [ -n "$last_agents" ] && agents_pct="$(printf '%s\n--\n%s\n' "$last_agents" "$now_list" | awk -v d="$dt" '$1 == "--" { b = 1; next } !b { was[$1] = $2; next } ($1 in was) { s += $2 - was[$1] } END { printf "%.1f", s * 100 / d }')"
    last_agents="$now_list"
  fi
  read -r writes written < "$watch_file" 2>/dev/null || { writes=0; written=0; }
  size="$(stat -f %z "$state" 2>/dev/null || echo 0)"
  line="$line,$wc_malloc,$wc_gr,$gpu_gr,$n_agents,$agents_pct,$writes,$((writes - last_writes)),$(awk -v b="$written" 'BEGIN { printf "%.1f", b / 1048576 }'),$(awk -v b="$size" 'BEGIN { printf "%.2f", b / 1048576 }'),$(page),$(stats "$(date +%H:%M:%S)")"
  last_writes="$writes"; last_t="$t"
  echo "$line" >> "$out"
  # The next row on the grid, not after the time this one took
  wait_s="$(awk -v a="$t0" -v n="$row" -v e="$every" -v now="$(now)" 'BEGIN { w = a + n * e - now; if (w < 0.2) w = 0.2; printf "%.2f", w }')"
  /bin/sleep "$wait_s" &
  wait $!
done
