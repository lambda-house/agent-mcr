// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import TimelinePane from './TimelinePane';
import { timelineApi, type Tally, type Timeline } from '../utils/timeline';
import type { Hosted } from '../utils/harness';

vi.mock('../utils/timeline', async importOriginal => ({ ...await importOriginal<object>(), timelineApi: { read: vi.fn(), older: vi.fn() } }));

const hosted = (id = 'h1', name = 'Lead'): Hosted => ({ id, pid: 1, argv: [], cwd: '/work', started: 1, cols: 80, rows: 24, title: '', exit: null, meta: { profile: 'claude' }, harness: { name } } as unknown as Hosted);
const tally = (over: Partial<Tally> = {}): Tally => ({ turns: 0, prompts: 0, reports: {}, messages: 0, tasks: 0, failed: 0, waits: 0, flags: {}, told: 0, asking: 0, ...over });
const timeline = (over: Partial<NonNullable<Timeline['stats']>> = {}): Timeline => ({
  track: 'trk-1', head: 9, prev: 8,
  events: [
    { seq: 8, at: 1000, what: { kind: 'joined', member: 'm2', state: 'starting' } },
    { seq: 9, at: 2000, what: { kind: 'item', author: 'm1', item: { change: 'reportFiled', report: { kind: 'needs_human', text: '<img src=x onerror=alert(1)> **Merge?**' } } } },
  ],
  stats: {
    root: 'm1', opened: 1, ended: null, lost: 0, countedFrom: null,
    time: { working: 60_000 }, counts: tally({ turns: 12, asking: 300_000, tasks: 3, failed: 1, flags: { silent: 2 } }),
    members: [
      { member: 'm1', session: 'h1', sessions: ['h1'], profile: 'claude', state: 'idle', time: { working: 60_000, idle: 200 }, counts: tally() },
      { member: 'm2', session: 'abcdef123456', sessions: ['abcdef123456'], profile: 'codex', state: null, time: {}, counts: tally() },
    ],
    ...over,
  },
});

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const show = async (session = hosted(), active = true) => { await act(async () => root.render(<TimelinePane session={session} hosted={[session]} active={active}/>)); await flush(); };
const button = (text: string) => [...host.querySelectorAll('button')].find(b => (b.getAttribute('aria-label') ?? b.textContent) === text)!;
const click = async (text: string) => { await act(async () => button(text).click()); await flush(); };
beforeEach(() => {
  vi.resetAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

describe('Timeline pane', () => {
  it('shows the numbers and the events, newest first, and what a session wrote as text', async () => {
    vi.mocked(timelineApi.read).mockResolvedValue(timeline());
    await show();
    expect(timelineApi.read).toHaveBeenCalledWith('h1');
    const figures = Object.fromEntries([...host.querySelectorAll('dl > div')].map(d => [d.querySelector('dt')!.textContent, d.querySelector('dd')!.textContent]));
    expect(figures).toMatchObject({ Turns: '12', 'Waited for you, all sessions': '5 min', Tasks: '3, 1 not completed', 'Watchdog flags': '2' });
    expect([...host.querySelectorAll('.hs-timeline-members li')].map(l => l.textContent)).toEqual(['Lead working 1 min', 'codex abcdef none yet · left']);
    const events = [...host.querySelectorAll('.hs-timeline-events li')];
    expect(events.map(l => l.querySelector('div')!.textContent)).toEqual(['Lead Asked you<img src=x onerror=alert(1)> **Merge?**', 'codex abcdef Joined, starting']);
    expect(events[0].className).toBe('is-ask');
    expect(host.querySelector('img')).toBeNull();
    expect(host.textContent).not.toContain('Counted since');
  });

  it('shows each unit run of the track in numbers, and none for a track without one', async () => {
    const run = { run: 'r', issue: 'AB-1', local: false, started: 1, ended: 2, outcome: 'merged', pr: 7, took: 7_200_000, firstVerdict: null, readyToVerdict: null, verdictToMerge: null, rounds: 2, maxRounds: 4, round: 2, lost: 0, refused: 0, findings: null,
      waited: 300_000, waits: [{ member: 'm2', ms: 300_000, stops: 1 }], unknown: { firstVerdict: 'The clock was set back meanwhile' } };
    vi.mocked(timelineApi.read).mockResolvedValueOnce(timeline({ runs: [run] })).mockResolvedValueOnce(timeline());
    await show();
    const shown = host.querySelector('.hs-timeline-run')!;
    expect(shown.querySelector('h4')!.textContent).toBe('Unit run · AB-1 · pull request 7');
    const figures = Object.fromEntries([...shown.querySelectorAll('dl > div')].map(d => [d.querySelector('dt')!.textContent, d.querySelector('dd')!.textContent]));
    expect(figures).toMatchObject({ Outcome: 'merged', Took: '2 h', 'Review rounds': '2 of at most 4', 'Waited in codex abcdef': '5 min, 1 time', 'Time to the first verdict': 'Not known: The clock was set back meanwhile' });
    await click('Refresh timeline');
    expect(host.querySelector('.hs-timeline-run')).toBeNull();
  });

  it('names the session a message came from, also by an id it had before a restart', async () => {
    const from = (seq: number, id: string) => ({ seq, at: seq, what: { kind: 'item', author: 'm1', item: { change: 'messagePosted', message: { from: id, text: '' } } } });
    vi.mocked(timelineApi.read).mockResolvedValue({ ...timeline({ members: timeline().stats!.members.map(m => m.member === 'm1' ? { ...m, sessions: ['h0', 'h1'] } : m) }), events: [from(1, 'h0'), from(2, 'abcdef123456'), from(3, 'elsewhere')] });
    await show();
    expect([...host.querySelectorAll('.hs-timeline-events li div')].map(l => l.textContent)).toEqual(['Lead Message from session elsewh', 'Lead Message from codex abcdef', 'Lead Message from Lead']);
  });

  it('says from when an earlier version\'s track is counted, and that events were lost', async () => {
    vi.mocked(timelineApi.read).mockResolvedValue(timeline({ countedFrom: 5000, lost: 2 }));
    await show();
    expect(host.textContent).toContain('Counted since');
    expect(host.textContent).toContain('2 events were lost');
  });

  it('shows the events with a note in place of numbers that fail, and the numbers again later', async () => {
    const { stats: _, ...page } = timeline();
    vi.mocked(timelineApi.read).mockResolvedValueOnce({ ...page, statsNote: 'The journal could not be read' }).mockResolvedValueOnce(timeline()).mockResolvedValueOnce({ ...page, statsNote: 'Again' });
    await show();
    expect(host.textContent).toContain('No numbers now: The journal could not be read');
    expect(host.querySelector('dl')).toBeNull();
    expect([...host.querySelectorAll('.hs-timeline-events li div')].map(l => l.textContent)[1]).toBe('m2 Joined, starting');
    await click('Refresh timeline');
    expect(host.textContent).not.toContain('No numbers now');
    expect(host.querySelector('dl')).not.toBeNull();
    // Numbers of an earlier read are not shown as those of now; the names they gave stay
    await click('Refresh timeline');
    expect(host.querySelector('dl')).toBeNull();
    expect([...host.querySelectorAll('.hs-timeline-events li div')].map(l => l.textContent)[1]).toBe('codex abcdef Joined, starting');
  });

  it('reads the earlier events on a press, and takes the button away at the first one', async () => {
    vi.mocked(timelineApi.read).mockResolvedValue(timeline());
    vi.mocked(timelineApi.older).mockResolvedValue({ track: 'trk-1', head: 9, prev: null, events: [{ seq: 1, at: 1, what: { kind: 'opened', root: 'm1' } }] });
    await show();
    await click('Show earlier events');
    expect(timelineApi.older).toHaveBeenCalledWith('h1', 'trk-1', 8);
    expect([...host.querySelectorAll('.hs-timeline-events li div')].map(l => l.textContent).pop()).toBe('Lead Timeline begins');
    expect(button('Show earlier events')).toBeUndefined();
    // They stay over a refresh
    await click('Refresh timeline');
    expect(host.querySelectorAll('.hs-timeline-events li')).toHaveLength(3);
  });

  it('keeps what it shows when a read fails, and says why', async () => {
    vi.mocked(timelineApi.read).mockResolvedValueOnce(timeline()).mockRejectedValueOnce('The session tracker is not running');
    await show();
    await click('Refresh timeline');
    expect(host.querySelector('.hs-changes-error')?.textContent).toBe('The session tracker is not running');
    expect(host.querySelectorAll('.hs-timeline-events li')).toHaveLength(2);
  });

  it('drops the answer of a session it does not show any more', async () => {
    let late!: (t: Timeline) => void;
    vi.mocked(timelineApi.read).mockReturnValueOnce(new Promise(r => { late = r; })).mockResolvedValueOnce({ ...timeline(), track: 'trk-2', events: [], prev: null });
    await show();
    await show(hosted('h2', 'Other'));
    await act(async () => late(timeline())); await flush();
    expect(host.querySelectorAll('.hs-timeline-events li')).toHaveLength(0);
  });

  it('reads nothing while Live is not shown, and again when the window comes to the front', async () => {
    vi.mocked(timelineApi.read).mockResolvedValue(timeline());
    await show(hosted(), false);
    expect(timelineApi.read).not.toHaveBeenCalled();
    await show();
    await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
    expect(timelineApi.read).toHaveBeenCalledTimes(2);
  });
});
