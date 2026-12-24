// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AllPromptStats, SessionPromptStats } from './PromptStats';
import AllSessionStats from './AllSessionStats';
import SessionProfile from './SessionProfile';
import { harnessApi, type Hosted, type SessionPrompts } from '../utils/harness';
import { promptTrees, sumPrompts } from '../utils/promptStats';
import { resetHostedSessions } from '../plugins/hostedSessions';
import { useStore } from '../store';

vi.mock('./SessionStats', () => ({ default: () => <div data-usage/> }));
vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { appCounters: vi.fn(), listSince: vi.fn(), launchProfile: vi.fn() } }));

const MIN = 60_000;
const hosted = (id: string, prompts?: SessionPrompts, supervisor: string | null = null): Hosted => ({
  id, pid: 1, argv: [], cwd: '/work/repo', started: 1, cols: 80, rows: 24, title: '', exit: null, meta: { profile: 'codex' }, prompts,
  harness: { name: `Name of ${id}`, named: true, profile: 'codex', state: 'idle', since: 1, precise: true, agentSession: null, attention: null, lastMessage: null, supervisor },
});
const ended = (e: SessionPrompts['ended'], open: SessionPrompts['open'] = []): SessionPrompts => ({ ended: e, open });

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const show = async (node: React.ReactNode) => { await act(async () => root.render(node)); await flush(); };
const rows = (el: ParentNode) => [...el.querySelectorAll('section[aria-label="Permission prompts"] dt')].map(dt => [dt.textContent, dt.nextElementSibling?.textContent]);
const lists = (sessions: Hosted[]) => vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: 's', sessions } as never);

beforeEach(() => {
  vi.resetAllMocks();
  resetHostedSessions();
  useStore.setState({ allStatsOpen: false });
  vi.mocked(harnessApi.appCounters).mockReturnValue(new Promise(() => {}));
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); useStore.setState({ allStatsOpen: false }); });

describe('the prompts of sessions (MCR-702)', () => {
  it('sums the ended prompts by kind, and counts an open one as open only', () => {
    const a = hosted('a', ended({ tool: { count: 2, ms: 10 * MIN }, held: { count: 1, ms: MIN } }, [{ kind: 'plan', start: 5 }]));
    const b = hosted('b', ended({ tool: { count: 1, ms: 5 * MIN } }));
    expect(sumPrompts([a, b, hosted('c')])).toEqual({
      count: 4, ms: 16 * MIN, open: 1,
      kinds: [{ kind: 'tool', label: 'Tool or other', count: 3, ms: 15 * MIN }, { kind: 'held', label: 'Held input box', count: 1, ms: MIN }],
    });
  });

  it('takes a supervisor tree as a round: all levels, only with more than one session, and no endless loop', () => {
    const list = [hosted('exec', undefined, 'lead'), hosted('alone'), hosted('lead', undefined, 'top'), hosted('top'), hosted('left', undefined, 'gone')];
    expect(promptTrees(list).map(t => [t.id, t.name, t.sessions.map(h => h.id)])).toEqual([['top', 'Name of top', ['exec', 'lead', 'top']]]);
    // Two that name each other: followed no further than once around
    expect(promptTrees([hosted('x', undefined, 'y'), hosted('y', undefined, 'x')])).toEqual([]);
  });

  it('shows a session\'s own in its Profile pane, between the profile and what it used', async () => {
    vi.mocked(harnessApi.launchProfile).mockResolvedValue(null);
    const start = new Date(2026, 11, 24, 14, 5).getTime();
    await show(<SessionProfile session={hosted('a', ended({ tool: { count: 2, ms: 12 * MIN }, trust: { count: 1, ms: 30_000 } }, [{ kind: 'tool', tool: 'Bash', start }]))} active/>);
    const time = new Date(start).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    expect(rows(host)).toEqual([['Ended', '3 · 12m'], ['Tool or other', '2 · 12m'], ['Trust at start', '1 · 30s'], ['Open: Tool or other', `since ${time}`]]);
    const parts = [...host.querySelector('.hs-profile')!.children].map(e => e.tagName + (e.hasAttribute('data-usage') ? ' usage' : ''));
    expect(parts).toEqual(['HEADER', 'SECTION', 'DIV usage']);
  });

  it('shows nothing for a session without a prompt, or from an older service', async () => {
    await show(<SessionPromptStats session={hosted('a')}/>);
    expect(host.innerHTML).toBe('');
  });

  it('shows the total and one line per tree in All session stats, says what the time is, and reads the list only while open', async () => {
    lists([
      hosted('lead', ended({ held: { count: 1, ms: 10 * MIN } })),
      hosted('exec', ended({ tool: { count: 3, ms: 10 * MIN } }, [{ kind: 'tool', start: 5 }]), 'lead'),
      hosted('alone', ended({ tool: { count: 1, ms: 60 * MIN } })),
    ]);
    await show(<AllSessionStats/>);
    expect(harnessApi.listSince).not.toHaveBeenCalled();
    await act(async () => useStore.getState().setAllStatsOpen(true)); await flush();
    const popover = document.querySelector('[role="dialog"]')!;
    expect(rows(popover)).toEqual([
      ['All', '5 · 1h 20m'], ['Tool or other', '4 · 1h 10m'], ['Held input box', '1 · 10m'], ['Open now', '1'],
      ['Under Name of lead', '4 · 20m · 1 open'],
    ]);
    expect(popover.textContent).toContain('sessions still listed');
    expect(popover.textContent).toContain("The time is the sum of the sessions' waits");
  });

  it('says so when no prompt is recorded', async () => {
    lists([hosted('a'), hosted('b', undefined, 'a')]);
    await show(<AllPromptStats/>);
    expect(host.textContent).toContain('None recorded.');
    expect(rows(host)).toEqual([]);
  });
});
