import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { duration, flagName, line, newest, runFigures, withOlder, type RunStats, type TimelinePage, type TrackEvent } from './timeline';

const event = (seq: number, what: TrackEvent['what'] = { kind: 'ended' }): TrackEvent => ({ seq, at: seq * 1000, what });
const page = (from: number, to: number, prev: number | null, track = 'trk-1'): TimelinePage =>
  ({ track, head: to, prev, events: Array.from({ length: to - from + 1 }, (_, i) => event(from + i)) });
const seqs = (p: TimelinePage) => p.events.map(e => e.seq);
const said = (item: Record<string, unknown>) => line(event(1, { kind: 'item', author: 'a', item }), 'root');

describe('the pages of a timeline', () => {
  it('puts an earlier page ahead of what is shown', () => {
    const all = withOlder(page(5, 8, 5), page(1, 4, null));
    expect(seqs(all)).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
    expect(all.prev).toBeNull();
    expect(all.head).toBe(8);
  });

  it('keeps the earlier events over a refresh while the two meet, and never joins over a hole', () => {
    const held = page(1, 8, null);
    const next = newest(held, page(7, 10, 7));
    expect(seqs(next)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    expect(next.prev).toBeNull();
    expect(seqs(newest(held, page(9, 12, 9)))).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    const apart = newest(held, page(20, 22, 20));
    expect(seqs(apart)).toEqual([20, 21, 22]);
    expect(apart.prev).toBe(20);
  });

  it('does not mix two tracks', () => {
    expect(seqs(newest(page(1, 3, null), page(3, 4, 3, 'trk-2')))).toEqual([3, 4]);
    expect(seqs(withOlder(page(5, 6, 5), page(1, 4, null, 'trk-2')))).toEqual([5, 6]);
  });
});

describe('the lines of a timeline', () => {
  it('names every watchdog rule in plain words', () => {
    const source = readFileSync(new URL('../../src-tauri/src/tracker/watchdog.rs', import.meta.url), 'utf8');
    const rules = source.match(/pub enum Rule \{([^}]+)\}/)?.[1].split(',').map(s => s.trim()).filter(Boolean);
    expect(rules).toContain('LostStop');
    for (const name of rules ?? []) {
      const rule = name.replace(/([a-z])([A-Z])/g, '$1-$2').toLowerCase();
      expect(flagName(rule)).not.toBe(rule);
    }
    expect(said({ change: 'flagged', rule: 'lost-stop' })?.what).toBe('Flagged: the transcript suggests the turn ended without a Stop signal');
  });

  it('says who did what, with the words that were said', () => {
    expect(line(event(1, { kind: 'state', member: 'b', from: 'working', to: 'waiting' }), 'root')).toEqual({ who: 'b', what: 'working → waiting for you' });
    expect(said({ change: 'reportFiled', report: { kind: 'needs_human', text: 'Merge?' } })).toEqual({ who: 'a', what: 'Asked you', text: 'Merge?', tone: 'ask' });
    expect(said({ change: 'taskEnded', state: 'failed', result: 'no build' })).toEqual({ who: 'a', what: 'Task failed', text: 'no build', tone: 'warn' });
    expect(said({ change: 'flagged', rule: 'silent' })).toEqual({ who: 'a', what: 'Flagged: working for a long time with no sign of it', tone: 'warn' });
    expect(said({ change: 'messagePosted', message: { from: 's1', fromName: '', text: 'hi' } })).toEqual({ who: 'a', what: 'Message from', from: 's1', text: 'hi' });
    expect(said({ change: 'messagePosted', message: { from: '', slack: { channel: 'C1' }, text: 'hi' } })?.what).toBe('Message from Slack');
    expect(said({ change: 'messagePosted', message: { from: '', text: 'hi' } })?.what).toBe('Message from Agent MCR');
    // An event of the track itself is its root's
    expect(line(event(1), 'root')).toEqual({ who: 'root', what: 'Nobody is at work' });
  });

  it('leaves out what says nothing to a reader', () => {
    expect(line(event(1, { kind: 'same' }), 'root')).toBeNull();
    expect(said({ change: 'messageTold' })).toBeNull();
    expect(said({ change: 'needAsked', need: { text: 'Merge?' } })).toBeNull();
  });

  it('says each step of a unit run', () => {
    const step = (step: string, over: Record<string, unknown> = {}) => line(event(1, { kind: 'run', run: 'r', member: 'b', when: 1, step, ...over }), 'root');
    expect(step('started', { issue: 'AB-1', local: false })?.what).toBe('Unit run started: AB-1');
    expect(step('started', { issue: null, local: true })?.what).toBe('Unit run started');
    expect(step('manifestApproved', { digest: 'abcdef0123456789' })?.what).toBe("You approved the run's manifest abcdef012345");
    expect(step('criteriaRecorded', { version: 1, count: 1 })?.what).toBe('Recorded 1 criterion');
    expect(step('criteriaRecorded', { version: 2, count: 3 })?.what).toBe('Corrected the criteria: version 2, 3 criteria');
    expect(step('launched', { seat: 'supervisor', session: 's', replaces: 'x' })?.what).toBe("Launched as the run's lead, in place of one that ended");
    expect(step('ready', { head: null })?.what).toBe('Reported its work built and tested');
    expect(step('roundStarted', { round: 2, head: 'abcdef0123456789' })?.what).toBe('Review round 2 began at abcdef01');
    expect(step('verdict', { round: 1, verdict: 'request-changes', p1: 1, p2: 0, p3: 2 })).toEqual({ who: 'b', what: 'Verdict of round 1: changes asked for, P1 1, P2 0, P3 2', tone: 'warn' });
    expect(step('verdict', { round: 2, verdict: 'approve', p1: 0, p2: 0, p3: 0 })).toEqual({ who: 'b', what: 'Verdict of round 2: approved, no findings' });
    expect(step('checkRefused', { head: 'a', pr: 7, blockers: 1 })).toEqual({ who: 'b', what: 'Merge check refused: 1 reason', tone: 'warn' });
    expect(step('memberEnded', { seat: 'validator', lost: true })).toEqual({ who: 'b', what: 'Ended as validator without a verdict', tone: 'warn' });
    expect(step('ended', { outcome: 'merged' })).toEqual({ who: 'b', what: 'Unit run ended: merged' });
    expect(step('ended', { outcome: 'abandoned' })?.what).toBe('Unit run ended: ended with no merge recorded');
    expect(step('fromLater')?.what).toBe('Unit run: fromLater');
  });

  it('says that you typed, and which work item memory was told of', () => {
    expect(line(event(1, { kind: 'typed', member: 'b' }), 'root')).toEqual({ who: 'b', what: 'You typed in its terminal' });
    expect(line(event(1, { kind: 'memory', member: 'b', tool: 'work_close', item: 'p/w-1', class: 'c' }), 'root')).toEqual({ who: 'b', what: 'Closed p/w-1 in memory c' });
    expect(line(event(1, { kind: 'memory', member: 'b', tool: 'work_later', item: 'p/w-1', class: 'c' }), 'root')?.what).toBe('work_later p/w-1 in memory c');
  });

  it('names an event or a rule of a later build instead of failing on it', () => {
    expect(line(event(1, { kind: 'slackPosted', member: 'b' }), 'root')).toEqual({ who: 'b', what: 'slackPosted' });
    expect(said({ change: 'flagged', rule: 'new-rule' })?.what).toBe('Flagged: new-rule');
    expect(said({ change: 'reportFiled' })?.what).toBe('Report ');
  });
});

const run = (over: Partial<RunStats> = {}): RunStats => ({
  run: 'r', issue: 'AB-1', local: false, started: 1, ended: 7_200_001, outcome: 'merged', pr: 7, took: 7_200_000, firstVerdict: 3_600_000, readyToVerdict: 600_000, verdictToMerge: 3_600_000,
  rounds: 2, maxRounds: 4, round: 2, lost: 0, refused: 1, findings: { P1: 1, P2: 0, P3: 0 }, waited: 300_000, waits: [{ member: 'b', ms: 300_000, stops: 2 }], unknown: {}, ...over,
});
const figures = (over?: Partial<RunStats>) => Object.fromEntries(runFigures(run(over), m => m.toUpperCase()));

describe('a unit run in numbers', () => {
  it('says how long it took, where it waited, how many rounds and what it ended with', () => {
    expect(figures()).toMatchObject({ Outcome: 'merged', Took: '2 h', 'Review rounds': '2 of at most 4', 'Waited for you, all its sessions': '5 min', 'Waited in B': '5 min, 2 times', 'Merge checks refused': '1', Findings: 'P1 1, P2 0, P3 0' });
  });

  it('gives the reason for what is not known, never a 0', () => {
    const open = figures({ ended: null, outcome: null, rounds: 0, round: 1, firstVerdict: null, readyToVerdict: null, verdictToMerge: null, findings: null, lost: null, refused: null, waited: null, waits: null,
      unknown: { firstVerdict: 'No verdict yet', readyToVerdict: 'No verdict yet', verdictToMerge: 'No merge yet', findings: 'No verdict yet', lost: 'A part is not here', refused: 'Taken up later', waited: 'Events were lost' } });
    expect(open).toEqual({
      Outcome: 'still running', 'Running for': '2 h', 'Review rounds': '0 of at most 4, round 1 under way', 'Time to the first verdict': 'Not known: No verdict yet', 'From work reported ready to it': 'Not known: No verdict yet',
      'From the first verdict to the merge': 'Not known: No merge yet', Findings: 'Not known: No verdict yet', 'Validators without a verdict': 'Not known: A part is not here', 'Merge checks refused': 'Not known: Taken up later',
      'Waited for you, all its sessions': 'Not known: Events were lost',
    });
  });
});

it('gives a time in its two largest units', () => {
  expect([0, 999, 59_000, 60_000, 7_500_000, 90_000_000].map(duration)).toEqual(['0 s', '0 s', '59 s', '1 min', '2 h 5 min', '1 d 1 h']);
});
