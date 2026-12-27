import { describe, expect, it } from 'vitest';
import { duration, line, newest, withOlder, type TimelinePage, type TrackEvent } from './timeline';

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

  it('names an event or a rule of a later build instead of failing on it', () => {
    expect(line(event(1, { kind: 'slackPosted', member: 'b' }), 'root')).toEqual({ who: 'b', what: 'slackPosted' });
    expect(said({ change: 'flagged', rule: 'new-rule' })?.what).toBe('Flagged: new-rule');
    expect(said({ change: 'reportFiled' })?.what).toBe('Report ');
  });
});

it('gives a time in its two largest units', () => {
  expect([0, 999, 59_000, 60_000, 7_500_000, 90_000_000].map(duration)).toEqual(['0 s', '0 s', '59 s', '1 min', '2 h 5 min', '1 d 1 h']);
});
