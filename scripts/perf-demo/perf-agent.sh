#!/bin/bash
# A stand-in for `claude` in the perf demo (MCR-331): run.sh puts it on the
# demo's PATH as `claude`, so the demo harness starts it where it would start
# Claude Code. It calls no model, reads no account and sends nothing anywhere
# but to the demo's own service, through the program's own hook and tool
# commands, as an agent would.
#
# What it does, at the rates of $HOME/perf.conf (the run's home, read again
# every second; the owner switches it to idle with --idle-after):
#   - at start: the SessionStart hook, then an empty input box, idle;
#   - a line typed into it (a task from the driver, an inbox notice) starts a
#     turn: UserPromptSubmit, then while the turn lasts a spinner and status
#     line repainted `redraw_hz` times a second under the input box, a
#     transcript line every `line_every` s, a burst of `burst_lines` lines
#     every `burst_every` s (as round 1's load-agent.pl drew it), a
#     PostToolUse hook every `tool_every` s, a record in its transcript file
#     every `transcript_every` s, set_status every `status_every` s,
#     read_inbox every `inbox_every` s and, in busy mode, send_message to a
#     peer every `message_every` s; then the Stop hook with a last message;
#   - a task's turn lasts about `turn_seconds`; an inbox notice's turn reads
#     the inbox and ends after a few seconds; in idle mode a running turn ends.
# Tool calls run in the background, so a slow answer does not stop the drawing,
# at most 2 at a time (MCR-348): a call due while 2 are out is skipped. Each
# call of the program ends by SIGALRM after 60 s, a hook after 30 s.
# It ends by itself when the run's owner (owner_pid in perf.conf) is gone, when
# the owner's heartbeat is older than 90 s, and when perf.conf is gone.
[ "${1:-}" = "--version" ] && { echo "2.0.0 (perf-demo stand-in, not Claude Code)"; exit 0; }
# Only in a run's home (/private/tmp/mcr-perf/run-*, made by run.sh), with that
# home's own program, and with no socket but that home's
home_ok() {
  case "${HOME:-}" in /private/tmp/mcr-perf/run-?*) ;; *) return 1;; esac
  case "${HOME#/private/tmp/mcr-perf/run-}" in *[!A-Za-z0-9]*) return 1;; esac
  [ -f "$HOME/perf.conf" ] && [ ! -L "$HOME/perf.conf" ] || return 1
  [ "${COCKPIT_DEMO_BIN:-}" = "$HOME/agent-mcr-demo" ] && [ -f "$COCKPIT_DEMO_BIN" ] && [ ! -L "$COCKPIT_DEMO_BIN" ] && [ -x "$COCKPIT_DEMO_BIN" ] || return 1
  [ -z "${AGENT_MCR_HARNESS:-}" ] || [ "$AGENT_MCR_HARNESS" = "$HOME/Library/Application Support/agent-mcr/harness.sock" ]
}
home_ok || { echo "perf-agent.sh: not in a run's home with its own program and socket: run it through scripts/perf-demo/run.sh" >&2; exit 1; }
exec /usr/bin/perl -x "$0" "$@"
# The Perl part: bash never reads it (a quoted here-document after exec); perl
# -x starts at the #!perl line and stops at __END__
: <<'__PERL__'
#!perl
use strict; use warnings; use utf8;
use Time::HiRes qw(time sleep);
use IO::Select;
use POSIX qw(strftime :sys_wait_h);
binmode STDOUT, ':encoding(UTF-8)';
$| = 1;

my $bin = $ENV{COCKPIT_DEMO_BIN};
my $home = $ENV{HOME};
my $me = $ENV{AGENT_MCR_SESSION} // '';
my $sid = '';
for (my $i = 0; $i < @ARGV; $i++) { $sid = $ARGV[$i + 1] // '' if $ARGV[$i] eq '--session-id'; }
# Tool calls in the background are reaped in the loop: an ignored SIGCHLD would
# make a hook's close() wait for all of them
$SIG{PIPE} = 'IGNORE';
sub js { my ($s) = @_; $s =~ s/([\\"])/\\$1/g; $s =~ s/[\x00-\x1f]/ /g; return $s; }

# The rates, from the demo home's perf.conf
my %conf = (mode => 'busy', owner_pid => 0, redraw_hz => 10, line_every => 1.5, burst_every => 40, burst_lines => 60,
  tool_every => 6, transcript_every => 1.5, status_every => 45, inbox_every => 30, message_every => 60, turn_seconds => 90);
sub read_conf {
  open(my $f, '<', "$home/perf.conf") or exit 0;
  while (my $l = <$f>) { chomp $l; $conf{$1} = $2 if $l =~ /^\s*(\w+)\s*=\s*(\S+)\s*$/ && exists $conf{$1}; }
  close $f;
}
read_conf();
# The run's owner and its heartbeat: without them the stand-in ends (the owner
# killed, its watch stalled, the home removed)
sub owner_ok {
  return 0 unless $conf{owner_pid} =~ /^[0-9]+$/ && $conf{owner_pid} > 1 && kill(0, $conf{owner_pid});
  my $m = (stat "$home/heartbeat")[9];
  return defined $m && time - $m <= 90;
}
exit 0 unless owner_ok();

# Made-up text, as in seed-store.mjs
my @words = qw(store write session list harness service runner terminal screen hook task message report review branch commit
  gate build test lint clippy cargo vitest worktree track lane round counter sample footprint index scan transcript stamp poll
  tick lock mutex serialise bytes file rename queue inbox notice status peer supervisor executor validator);
sub prose { my ($n) = @_; my $s = ''; $s .= ucfirst(join(' ', map { $words[rand @words] } 1 .. 6 + int(rand 10))) . '. ' while length($s) < $n; return substr($s, 0, $n); }
sub hex_id { return join('', map { sprintf('%x', int(rand 16)) } 1 .. $_[0]); }

# The terminal: keys as they come, nothing echoed; restored when it ends
system('/bin/stty', '-icanon', '-echo', 'min', '1') if -t STDIN;
END { system('/bin/stty', 'sane') if -t STDIN; }
my ($rows, $cols) = (24, 80);
sub size { my $s = `/bin/stty size 2>/dev/null`; ($rows, $cols) = ($1, $2) if $s && $s =~ /^(\d+)\s+(\d+)/; $cols = 40 if $cols < 40; }
size();
my $resized = 0;
$SIG{WINCH} = sub { $resized = 1; };

# Its transcript, where Claude Code keeps one: numbers for the service's context figures
my $cwd = $ENV{PWD} // '.';
(my $slug = $cwd) =~ s/[^A-Za-z0-9]/-/g;
my $dir = "$home/.claude/projects/$slug";
system('/bin/mkdir', '-p', $dir);
my $transcript = "$dir/$sid.jsonl";
my ($jcwd, $jtranscript) = (js($cwd), js($transcript));
my ($context, $parent) = (20000, undef);
sub stamp { my $t = time; return strftime('%Y-%m-%dT%H:%M:%S', gmtime $t) . sprintf('.%03dZ', ($t - int $t) * 1000); }
sub record {
  my ($type, $body) = @_;
  my $uuid = join('-', hex_id(8), hex_id(4), '4' . hex_id(3), 'a' . hex_id(3), hex_id(12));
  my $p = defined $parent ? qq("$parent") : 'null';
  open(my $f, '>>', $transcript) or return;
  print $f qq({"parentUuid":$p,"isSidechain":false,"type":"$type","message":$body,"uuid":"$uuid","timestamp":") . stamp() . qq(","sessionId":"$sid","cwd":"$jcwd","version":"2.0.0"}\n);
  close $f;
  $parent = $uuid;
}
sub assistant_record {
  my $out = 50 + int(rand 400);
  $context += $out + int(rand 2000);
  $context = 20000 if $context > 180000;
  my $text = prose(200 + int(rand 400));
  record('assistant', qq({"id":"msg_perf) . hex_id(16) . qq(","type":"message","role":"assistant","model":"perf-demo","content":[{"type":"text","text":"$text"}],"usage":{"input_tokens":4,"cache_creation_input_tokens":) . int(rand 3000) . qq(,"cache_read_input_tokens":$context,"output_tokens":$out}}));
}

# The harness's own commands: a hook waits (its order matters), a tool call does not
sub hook {
  my ($event, $extra) = @_;
  my $pid = open(my $p, '|-') // return;
  if (!$pid) { alarm 30; exec($bin, '--harness-hook', $event) or POSIX::_exit(1); }
  print $p qq({"session_id":"$sid","hook_event_name":"$event","transcript_path":"$jtranscript","cwd":"$jcwd") . ($extra // '') . '}';
  close $p;
}
# Tool calls out now (pid => 1): at most 2; one due while 2 are out is skipped
my %kids;
sub tool {
  my ($name, $args) = @_;
  return if keys %kids >= 2;
  my $pid = fork();
  return unless defined $pid;
  if ($pid) { $kids{$pid} = 1; return; }
  alarm 60;
  open(STDOUT, '>', '/dev/null'); open(STDERR, '>', '/dev/null'); open(STDIN, '<', '/dev/null');
  exec($bin, '--harness-tool', $name, $args) or POSIX::_exit(1);
}
# Peers to write to: read now and then, synchronously (a few per hour)
my @peers; my $peers_read = 0;
sub peers {
  return @peers if time - $peers_read < 300 && @peers;
  $peers_read = time;
  # A list, not a shell line: the path is data
  my $out = '';
  my $pid = open(my $p, '-|');
  if (defined $pid && !$pid) { open(STDERR, '>', '/dev/null'); alarm 60; exec($bin, '--harness-tool', 'list_peers', '{}') or POSIX::_exit(1); }
  if (defined $pid) { local $/; $out = <$p> // ''; close $p; }
  my %seen; @peers = grep { $_ ne $me && !$seen{$_}++ } ($out =~ /"id":\s*"([0-9a-f]{12})"/g);
  return @peers;
}

# Drawing, as round 1's load-agent.pl: a status line and the input box under the output
my @spin = ('·', '✢', '✳', '✶', '✻', '✽');
my @verbs = qw(Reading Editing Thinking Compiling Testing Reviewing Searching Writing);
my $footer = "  \e[38;5;244m⏵⏵ accept edits on (shift+tab to cycle)\e[0m";
sub rule { return "\e[38;5;244m" . ('─' x $cols) . "\e[0m"; }
sub box { return rule() . "\r\n❯ \r\n" . rule() . "\r\n" . $footer; }
my $drawn = 0;  # lines of status and box on screen below the output, cursor on the last
sub erase { my $o = $drawn ? "\e[" . ($drawn - 1) . "A\r\e[J" : ''; $drawn = 0; return $o; }

my $id8 = substr($sid, 0, 8);
print "\e[2J\e[H\e[1;38;5;209m✻ perf agent $id8\e[0m (MCR-331 bench stand-in: no model, no account)\r\n\r\n";
hook('SessionStart', ',"source":"startup"');
record('user', qq({"role":"user","content":"perf demo session start"}));
print box(); $drawn = 4;

# A turn: from a typed line until its end time
my ($turn, $turn_end, $turn_start, $n) = (0, 0, 0, 0);
# A line typed during a turn waits for its end, as Claude Code queues it
my @queued;
my %next;
sub start_turn {
  my ($line) = @_;
  my $notice = $line =~ /inbox|read_inbox|message/i && $line !~ /^perf-demo task/;
  hook('UserPromptSubmit');
  record('user', qq({"role":"user","content":") . prose(80) . '"}');
  $turn = 1; $turn_start = time;
  my $len = $notice ? 4 + rand 4 : $conf{turn_seconds} * (0.5 + rand);
  $turn_end = $turn_start + $len;
  tool('read_inbox', '{}') if $notice;
  my $t = time;
  %next = (line => $t, burst => $t + rand $conf{burst_every}, tool => $t + rand $conf{tool_every}, transcript => $t,
    status => $t + rand $conf{status_every}, inbox => $t + rand $conf{inbox_every}, message => $t + rand $conf{message_every});
  print erase();
}
sub end_turn {
  print erase();
  print "\e[38;5;114m⏺\e[0m Done. " . prose(120) . "\r\n\r\n";
  assistant_record();
  hook('Stop', qq(,"stop_hook_active":false,"last_assistant_message":") . prose(600 + int(rand 1000)) . '"');
  $turn = 0;
  print box(); $drawn = 4;
}

my $sel = IO::Select->new(\*STDIN);
my ($buf, $line, $paste, $conf_read) = ('', '', 0, time);
my $eof = 0;
while (!$eof) {
  my $hz = $conf{redraw_hz} > 0 ? $conf{redraw_hz} : 10;
  # Keys: a bracketed paste and Enter, as the harness types a task or a notice
  if ($sel->can_read($turn ? 1 / $hz : 0.5)) {
    my $got = sysread(STDIN, my $chunk, 65536);
    if (!$got) { $eof = 1; last; }
    utf8::decode($chunk);
    $buf .= $chunk;
    while ($buf =~ s/^(.*?)(\e\[20[01]~|\r|\n)//s) {
      my ($text, $mark) = ($1, $2);
      $text =~ s/\e\[[0-9;?]*[A-Za-z~]//g;
      $line .= $text;
      if ($mark eq "\e[200~") { $paste = 1; }
      elsif ($mark eq "\e[201~") { $paste = 0; }
      elsif ($paste) { $line .= "\n"; }
      elsif ($line =~ /\S/) { my $l = $line; $line = ''; if ($turn) { push @queued, $l } else { start_turn($l) } }
      else { $line = ''; }
    }
  }
  while ((my $k = waitpid(-1, WNOHANG)) > 0) { delete $kids{$k}; }
  my $t = time;
  if ($t - $conf_read >= 1) { read_conf(); $conf_read = $t; exit 0 unless owner_ok(); }
  if ($resized) { $resized = 0; size(); }
  next unless $turn;
  if ($conf{mode} eq 'idle' || $t >= $turn_end) { end_turn(); start_turn(shift @queued) if @queued; next; }
  my $out = erase();
  if ($t >= $next{line}) {
    $out .= sprintf("\e[38;5;114m⏺\e[0m %s \e[1msrc/components/File%03d.tsx\e[0m line %d: %s\r\n", $verbs[$n % @verbs], $n % 997, $n, 'x' x (20 + $n % 40));
    $next{line} = $t + $conf{line_every};
  }
  if ($t >= $next{burst}) {
    $out .= "  \e[38;5;244m⎿\e[0m  " . sprintf("test %05d ... \e[32mok\e[0m (%d ms) %s\r\n", $_, ($_ * 7) % 300, '-' x ($_ % 30)) for 1 .. $conf{burst_lines};
    $next{burst} = $t + $conf{burst_every};
  }
  if ($t >= $next{tool}) { hook('PostToolUse', ',"tool_name":"Read","tool_use_id":"toolu_' . hex_id(12) . '"'); $next{tool} = $t + $conf{tool_every}; }
  if ($t >= $next{transcript}) { assistant_record(); $next{transcript} = $t + $conf{transcript_every}; }
  if ($t >= $next{status}) { tool('set_status', '{"text":"perf agent ' . $id8 . ': ' . lc(prose(60)) . '"}'); $next{status} = $t + $conf{status_every}; }
  if ($t >= $next{inbox}) { tool('read_inbox', '{}'); $next{inbox} = $t + $conf{inbox_every}; }
  if ($conf{mode} eq 'busy' && $t >= $next{message}) {
    my @p = peers();
    tool('send_message', '{"to":"' . $p[rand @p] . '","text":"' . prose(300 + int(rand 900)) . '"}') if @p;
    $next{message} = $t + $conf{message_every};
  }
  my $el = int($t - $turn_start);
  $out .= sprintf("\e[38;5;209m%s\e[0m %s… \e[38;5;244m(%ds · ↑ %.1fk tokens · esc to interrupt)\e[0m\r\n", $spin[$n % @spin], $verbs[int($el / 7) % @verbs], $el, $context / 1000);
  $out .= box();
  print $out; $drawn = 5;
  $n++;
}
__END__
__PERL__
