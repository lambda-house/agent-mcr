// The Timeline of a session (D20, MCR-727): the events of its track, from the
// tracker's journal, and the track in numbers. `tracker/track.rs` and
// `tracker/items.rs` write the events, `tracker/tally.rs` the numbers.
import { invoke } from '@tauri-apps/api/core';

/** An event as the journal holds it. A later build may write kinds this one does not know */
export interface TrackEvent {
  seq: number; at: number;
  /** Found when the service started, not seen when it happened */
  swept?: boolean;
  what: { kind: string } & Record<string, unknown>;
}
export interface Tally {
  turns: number; prompts: number; reports: Record<string, number>; messages: number;
  tasks: number; failed: number; waits: number; flags: Record<string, number>; told: number;
  /** Milliseconds in which something of it waited for the person */
  asking: number;
}
export interface TrackMember {
  member: string; session: string | null; sessions: string[]; profile: string;
  /** Null when it is not in the track any more */
  state: string | null;
  time: Record<string, number>; counts: Tally;
}
/** A unit run in numbers (`tracker/runs.rs`). A measure that is not known is null, and `unknown` has the reason by its name */
export interface RunStats {
  run: string; issue: string | null; local: boolean; started: number; ended: number | null; outcome: string | null; pr: number | null;
  took: number | null; firstVerdict: number | null; readyToVerdict: number | null; verdictToMerge: number | null;
  /** Verdicts recorded, how many may be, and the last round that began */
  rounds: number; maxRounds: number | null; round: number;
  lost: number | null; refused: number | null;
  findings: { P1: number; P2: number; P3: number } | null;
  waited: number | null; waits: { member: string; ms: number; stops: number }[] | null;
  unknown: Record<string, string>;
}
export interface TrackStats {
  root: string; opened: number; ended: number | null; lost: number;
  /** Set when an earlier build recorded the start of the track without counting */
  countedFrom: number | null;
  members: TrackMember[]; time: Record<string, number>; counts: Tally;
  runs?: RunStats[];
}
export interface TimelinePage { track: string; events: TrackEvent[]; head: number; prev: number | null }
/** With the numbers, or `statsNote`: why there are none now */
export type Timeline = TimelinePage & { stats?: TrackStats; statsNote?: string };

export const timelineApi = {
  /** The newest events and the numbers; nothing polls it (MCR-139) */
  read: (id: string) => invoke<Timeline>('harness_timeline', { id, track: null, before: null }),
  /** The events of the track that is shown, ahead of `before` */
  older: (id: string, track: string, before: number) => invoke<TimelinePage>('harness_timeline', { id, track, before }),
};

/** What is shown after a read of the newest page: the older events stay while the two still meet */
export function newest(held: TimelinePage | null, page: TimelinePage): TimelinePage {
  const last = held?.events[held.events.length - 1]?.seq ?? 0;
  if (!held || held.track !== page.track || page.prev === null || page.prev > last + 1) return page;
  return { ...page, events: [...held.events.filter(e => e.seq < page.prev!), ...page.events], prev: held.prev };
}

/** What is shown with the page ahead of it */
export const withOlder = (held: TimelinePage, page: TimelinePage): TimelinePage =>
  held.track === page.track && held.prev !== null ? { ...held, events: [...page.events.filter(e => e.seq < held.prev!), ...held.events], prev: page.prev } : held;

const UNITS: [string, number][] = [['d', 86_400_000], ['h', 3_600_000], ['min', 60_000], ['s', 1000]];
/** `2 h 5 min`: the two largest units */
export function duration(ms: number): string {
  const at = UNITS.findIndex(([, size]) => ms >= size);
  if (at < 0) return '0 s';
  const [unit, size] = UNITS[at];
  const next = UNITS[at + 1];
  const rest = next ? Math.floor((ms % size) / next[1]) : 0;
  return `${Math.floor(ms / size)} ${unit}${rest ? ` ${rest} ${next[0]}` : ''}`;
}

const STATES: Record<string, string> = { waiting: 'waiting for you' };
export const stateName = (state: string) => STATES[state] ?? state;

const FLAGS: Record<string, string> = {
  untaken: 'a notice or a task was entered and not taken',
  uncertain: 'it is not known whether a notice or a task was typed',
  held: 'a message or a task waits and cannot be delivered',
  silent: 'working for a long time with no sign of it',
  'lost-stop': 'the transcript suggests the turn ended without a Stop signal',
  'idle-owing': 'idle with a task that is not finished',
  'wait-late': 'a wait is late',
  'lost-member': 'a member ended before its result',
  outdated: 'a question may be answered',
};
export const flagName = (rule: string) => FLAGS[rule] ?? rule;

const REPORTS: Record<string, string> = { needs_human: 'Asked you', done: 'Reported done', status: 'Status', plan: 'Showed a plan' };

/** One line of the Timeline: whose (a member's key), what, of which session (its id), and the words said with it */
export interface TimelineLine { who: string; what: string; from?: string; text?: string; tone?: 'ask' | 'warn' }

const text = (v: unknown) => typeof v === 'string' ? v : '';
const part = (v: unknown) => (v ?? {}) as Record<string, unknown>;

function item(who: string, i: Record<string, unknown>): TimelineLine | null {
  const line = (what: string, said?: unknown, tone?: TimelineLine['tone']): TimelineLine => ({ who, what, ...(text(said) ? { text: text(said) } : {}), ...(tone ? { tone } : {}) });
  switch (i.change) {
    case 'reportFiled': {
      const r = part(i.report);
      return line(REPORTS[text(r.kind)] ?? `Report ${text(r.kind)}`, r.text, r.kind === 'needs_human' ? 'ask' : undefined);
    }
    case 'reportClosed': return line(`Report closed: ${text(part(i.end).outcome)}`);
    case 'planApproved': return line('Plan approved');
    // Its report says the question in the same words
    case 'needAsked': return null;
    case 'needClosed': return line(`Question closed: ${text(part(i.how).outcome)}`, part(i.how).note);
    case 'needOutdated': return line('You typed where the answer to its question goes');
    case 'waitRegistered': return line(`Waits for ${text(part(i.wait).kind)}`, part(i.wait).on);
    case 'waitCleared': return line('Wait over', i.outcome);
    case 'waitLate': return line('A wait is late', undefined, 'warn');
    // The journal holds no names: the sender is an id, and none for what no session sent
    case 'messagePosted': {
      const m = part(i.message);
      if (text(m.from)) return { ...line('Message from', m.text), from: text(m.from) };
      return line(m.slack ? 'Message from Slack' : 'Message from Agent MCR', m.text);
    }
    case 'messageRead': return line('Read a message');
    case 'messageAnswered': return line('Answered a message');
    case 'messageDropped': return line('A message was dropped');
    case 'taskGiven': return line('Got a task', part(i.task).text);
    case 'taskStarted': return line('Started a task');
    case 'taskRequeued': return line('A task waits again: it was not typed');
    case 'taskEnded': return line(`Task ${text(i.state)}`, i.result, i.state === 'completed' ? undefined : 'warn');
    case 'flagged': return line(`Flagged: ${flagName(text(i.rule))}`, undefined, 'warn');
    case 'flagEnded': return line(`Flag over: ${flagName(text(i.rule))}`);
    case 'judged': return line(i.to ? 'The watchdog told a session' : 'The watchdog told you', flagName(text(i.rule)), 'warn');
    // Bookkeeping of the delivery
    case 'messageTold': return null;
    default: return line(text(i.change));
  }
}

const OUTCOMES: Record<string, string> = {
  merged: 'merged', approved: 'approved', roundLimit: 'its review rounds were used up', abandoned: 'ended with no merge recorded', elsewhere: 'went on in another timeline',
};
const outcomeName = (outcome: string) => OUTCOMES[outcome] ?? outcome;
const SEATS: Record<string, string> = { supervisor: 'lead' };
const seatName = (seat: string) => SEATS[seat] ?? seat;
const VERDICTS: Record<string, string> = { approve: 'approved', 'request-changes': 'changes asked for', reject: 'rejected' };
const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const findings = (f: { P1: number; P2: number; P3: number }) => f.P1 + f.P2 + f.P3 ? `P1 ${f.P1}, P2 ${f.P2}, P3 ${f.P3}` : 'no findings';

/** What a unit run's own record says happened */
function step(who: string, s: Record<string, unknown>): TimelineLine {
  const n = (v: unknown) => typeof v === 'number' ? v : 0;
  const line = (what: string, tone?: TimelineLine['tone']): TimelineLine => ({ who, what, ...(tone ? { tone } : {}) });
  const head = text(s.head) && ` at ${text(s.head).slice(0, 8)}`;
  switch (s.step) {
    case 'started': return line(`Unit run started${text(s.issue) && `: ${text(s.issue)}`}`);
    case 'manifestApproved': return line(`You approved the run's manifest ${text(s.digest).slice(0, 12)}`);
    case 'criteriaRecorded': return line(n(s.version) > 1 ? `Corrected the criteria: version ${n(s.version)}, ${count(n(s.count), 'criterion', 'criteria')}` : `Recorded ${count(n(s.count), 'criterion', 'criteria')}`);
    case 'launched': return line(`Launched as the run's ${seatName(text(s.seat))}${s.replaces ? ', in place of one that ended' : ''}`);
    case 'roundStarted': return line(`Review round ${n(s.round)} began${head}`);
    case 'ready': return line(`Reported its work built and tested${head}`);
    case 'pullRequest': return line(`Pull request ${n(s.pr)}${head}`);
    case 'verdict': return line(`Verdict of round ${n(s.round)}: ${VERDICTS[text(s.verdict)] ?? text(s.verdict)}, ${findings({ P1: n(s.p1), P2: n(s.p2), P3: n(s.p3) })}`, s.verdict === 'approve' ? undefined : 'warn');
    case 'followUp': return line(`Finding ${text(s.finding)} goes on as ${text(s.issue)}`);
    case 'checkAllowed': return line(`Merge check passed for pull request ${n(s.pr)}`);
    case 'checkRefused': return line(`Merge check refused: ${count(n(s.blockers), 'reason')}`, 'warn');
    case 'merged': return line(`Merge of pull request ${n(s.pr)} recorded`);
    case 'memberEnded': return s.lost ? line(`Ended as ${seatName(text(s.seat))} without a verdict`, 'warn') : line(`Ended as ${seatName(text(s.seat))}`);
    case 'ended': return line(`Unit run ended: ${outcomeName(text(s.outcome))}`, s.outcome === 'roundLimit' || s.outcome === 'abandoned' ? 'warn' : undefined);
    default: return line(`Unit run: ${text(s.step)}`);
  }
}

/** A run in numbers, by label. What is not known says why, and is never a 0 */
export function runFigures(run: RunStats, name: (member: string) => string): [string, string][] {
  const or = <T,>(key: string, value: T | null, say: (value: T) => string) => value === null ? `Not known: ${run.unknown[key] ?? 'no reason was given'}` : say(value);
  const under = run.ended === null && run.round > run.rounds ? `, round ${run.round} under way` : '';
  const waits = run.waits?.filter(w => w.stops > 0 || w.ms > 0) ?? [];
  return [
    ['Outcome', run.outcome ? outcomeName(run.outcome) : 'still running'],
    [run.ended === null ? 'Running for' : 'Took', or('took', run.took, duration)],
    ['Review rounds', `${run.rounds}${run.maxRounds === null ? '' : ` of at most ${run.maxRounds}`}${under}`],
    ['Time to the first verdict', or('firstVerdict', run.firstVerdict, duration)],
    ['From work reported ready to it', or('readyToVerdict', run.readyToVerdict, duration)],
    ['From the first verdict to the merge', or('verdictToMerge', run.verdictToMerge, duration)],
    ['Findings', or('findings', run.findings, findings)],
    ['Validators without a verdict', or('lost', run.lost, String)],
    ['Merge checks refused', or('refused', run.refused, String)],
    // Two that waited at once count twice
    ['Waited for you, all its sessions', or('waited', run.waited, duration)],
    ...waits.map((w): [string, string] => [`Waited in ${name(w.member)}`, `${duration(w.ms)}, ${count(w.stops, 'time')}`]),
  ];
}

const MEMORY: Record<string, string> = {
  work_claim: 'Claimed or released', work_close: 'Closed', work_comment: 'Commented on', work_create: 'Created', work_update: 'Changed',
};

/** The line of an event, null for one that says nothing to a reader */
export function line(event: TrackEvent, root: string): TimelineLine | null {
  const w = event.what;
  const who = text(w.member) || root;
  switch (w.kind) {
    case 'opened': return { who: text(w.root) || root, what: 'Timeline begins' };
    case 'joined': return { who, what: `Joined, ${stateName(text(w.state))}` };
    case 'left': return w.why === 'moved' ? { who, what: 'Went on in a timeline of its own' } : { who, what: w.why === 'ended' ? 'Ended' : 'Gone' };
    case 'restarted': return { who, what: 'Restarted' };
    case 'placed': return { who, what: 'Works for another session or runs another agent now' };
    case 'state': return { who, what: `${stateName(text(w.from))} → ${stateName(text(w.to))}` };
    case 'promptRaised': return { who, what: 'Stands at a prompt', tone: 'ask' };
    case 'promptAnswered': return { who, what: 'Prompt answered' };
    case 'gap': return { who, what: 'Some events were lost here', tone: 'warn' };
    case 'unread': return { who, what: 'The sessions could not be read when the service started', tone: 'warn' };
    case 'ended': return { who, what: 'Nobody is at work' };
    case 'reopened': return { who, what: 'At work again' };
    case 'item': return item(text(w.author), part(w.item));
    case 'run': return step(who, w);
    case 'typed': return { who, what: 'You typed in its terminal' };
    case 'memory': return { who, what: `${MEMORY[text(w.tool)] ?? text(w.tool)} ${text(w.item)} in memory ${text(w.class)}`.trimEnd() };
    case 'same': return null;
    default: return { who, what: w.kind };
  }
}
