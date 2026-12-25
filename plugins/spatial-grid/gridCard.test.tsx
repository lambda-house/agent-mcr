// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { Hosted } from '@agent-mcr/host';
import { GridCard, type GridCardProps } from './gridParts';

const MIN = 60_000;
const ACTIONS = ['Bash npm test', 'Edit a.tsx', 'Read b.ts'];

let root: Root;
let host: HTMLDivElement;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function draw(harness: object, extra: object = {}, props: Partial<GridCardProps> = {}) {
  const hosted = {
    id: 's1',
    cwd: '/w/a',
    argv: ['claude'],
    started: Date.now() - 60 * MIN,
    meta: { profile: 'claude' },
    ...extra,
    harness: { profile: 'claude', name: 'Builder', state: 'working', since: Date.now() - 5 * MIN, attention: null, ...harness },
  } as unknown as Hosted;
  const none = () => {};
  act(() =>
    root.render(
      <GridCard
        s={{ hosted, project: '/w/a', projectName: 'a', label: 'Builder', branch: 'feat/x' }}
        rect={{ left: 0, top: 0, width: 360, height: 154 }}
        compact={false}
        executors={0}
        supervisorName={null}
        className=""
        onPointerDown={none}
        onResizePointerDown={none}
        onHover={none}
        onOpen={none}
        onMeasure={none}
        onPeek={none}
        {...props}
      />,
    ),
  );
}

const shell = (pid: number, command: string, extra: object = {}) => ({ pid, command, started: Date.now() - 10 * MIN, quietSince: Date.now(), ...extra });
const quiet = { quietSince: Date.now() - 3 * MIN };
const sub = (id: string, description: string, idleFor = 0) => ({
  id,
  description,
  agentType: 'Explore',
  model: 'haiku',
  started: Date.now() - 10 * MIN,
  lastActivity: Date.now() - idleFor * MIN,
});
const lead = () => host.querySelector('.sg-grid-lead-text')!;
const line = () => host.querySelector('.sg-grid-compact-line')!;
const rows = (label: string) => [...host.querySelectorAll(`ul[aria-label="${label} of Builder"] > li`)];

describe('what a grid card says its agent does now', () => {
  it('leads with the status of a working agent, its latest action quieter under it', () => {
    draw({ status: 'Reading plugin_links.rs' }, {}, { actions: ACTIONS });
    const status = lead().querySelector('.sg-grid-status')!;
    expect(lead().firstElementChild).toBe(status);
    expect(status.textContent).toBe('Reading plugin_links.rs');
    expect([...lead().querySelectorAll('.sg-grid-actions li')].map((li) => [li.textContent, li.className])).toEqual([['Bash npm test', '']]);
  });

  it('keeps a long status whole in the tooltip, and draws it as text', () => {
    const status = `<b>${'long '.repeat(100)}</b>`.trim();
    draw({ status });
    expect(host.querySelector('.sg-grid-lead')!.getAttribute('title')).toBe(status);
    expect(lead().querySelector('b')).toBeNull();
  });

  it('leads with the latest action when there is no status, and is never blank while it works', () => {
    draw({}, {}, { actions: ACTIONS });
    expect(lead().querySelector('.sg-grid-status')).toBeNull();
    expect([...lead().querySelectorAll('li')].map((li) => li.textContent)).toEqual(ACTIONS);
    expect(lead().querySelector('li.now')?.textContent).toBe('Bash npm test');
    draw({});
    expect(lead().textContent).toBe('No status yet');
  });

  it('leads with the question when it needs you, and with the result once it stopped or ended', () => {
    draw({ state: 'waiting', status: 'Reading', attention: { kind: 'permission', text: 'Allow Bash(ls)?', since: 1 } }, {}, { actions: ACTIONS });
    expect(lead().textContent).toBe('Allow Bash(ls)?');
    draw({ state: 'idle', status: 'Reading', lastMessage: 'All done.' }, {}, { actions: ACTIONS });
    expect(lead().textContent).toBe('All done.');
    draw({ state: 'idle', lastMessage: 'All done.' }, { exit: { code: 0, at: Date.now() }, shells: [shell(1, 'npm test')], subagents: [sub('a', 'Map')] });
    expect(lead().textContent).toBe('All done.');
    // Nothing runs in an ended session, whatever its last record says
    expect(host.querySelector('.hs-subs')).toBeNull();
  });

  it('lists running shells in their three states, said in words, a suspended one first', () => {
    draw({ status: 'Testing' }, { shells: [shell(1, 'npm run dev', quiet), shell(2, 'cargo test'), shell(3, 'python3 import.py', { stopped: true })] });
    expect(rows('Running shells').map((li) => [li.className, li.querySelector('strong')?.textContent, li.querySelector('small')?.textContent])).toEqual([
      ['stopped', 'python3 import.py', 'stopped · 10m'],
      ['active', 'cargo test', '10m'],
      ['quiet', 'npm run dev', 'quiet 3m · 10m'],
    ]);
    expect(rows('Running shells')[1].querySelector('svg')?.getAttribute('aria-label')).toBe('active shell');
    expect(rows('Running shells')[2].getAttribute('title')).toContain('npm run dev\npid 1');
  });

  it('shows a few of many shells and subagents and counts the others by state', () => {
    const shells = [shell(1, 'a', quiet), shell(2, 'b'), shell(3, 'c'), shell(4, 'd', { stopped: true }), shell(5, 'e', quiet), shell(6, 'f')];
    const subagents = [sub('q', 'Quiet one', 4), ...['1', '2', '3', '4', '5', '6'].map((n) => sub(n, `Task ${n}`)), { ...sub('x', 'Over'), finished: true }];
    draw({ status: 'Busy' }, { shells });
    expect(rows('Running shells').map((li) => li.textContent)).toEqual(['dstopped · 10m', 'b10m', 'c10m', '+3 more: 1 active, 2 quiet']);
    draw({ status: 'Busy' }, { subagents });
    expect(rows('Subagents').map((li) => li.textContent)).toEqual(['Task 110m', 'Task 210m', 'Task 310m', '+4 more: 3 active, 1 quiet']);
    // One more than fits is shown: its count would take the same line
    draw({ status: 'Busy' }, { shells: shells.slice(0, 4) });
    expect(rows('Running shells')).toHaveLength(4);
    // With both kinds each gives up a line
    draw({ status: 'Busy' }, { shells, subagents });
    expect(rows('Running shells')[2].textContent).toBe('+4 more: 2 active, 2 quiet');
    expect(rows('Subagents')).toHaveLength(3);
  });

  it('folds file watchers into one line that counts as no running shell', () => {
    draw({ status: 'Busy' }, { shells: [shell(1, 'a')], fileWatchers: 14 });
    expect(rows('Running shells').map((li) => li.textContent)).toEqual(['a10m', '14 file watchers']);
    draw({ status: 'Busy' }, { fileWatchers: 1 });
    expect(rows('Running shells').map((li) => li.textContent)).toEqual(['1 file watcher']);
    // No room for them on the lowest card, and none run once the session ended
    draw({ status: 'Busy' }, { fileWatchers: 14 }, { maxRows: 2 });
    expect(host.querySelector('.hs-subs')).toBeNull();
    expect(host.querySelector('.sg-branch-row [role="img"]')).toBeNull();
    draw({ state: 'idle' }, { fileWatchers: 14, exit: { code: 0, at: Date.now() } });
    expect(host.querySelector('.hs-subs')).toBeNull();
  });

  it('ends a short card with the full result button, after the figures', () => {
    draw({ state: 'idle', lastMessage: 'All done. '.repeat(30) }, {}, { compact: true });
    expect(host.querySelector('.sg-grid-compact-foot')!.lastElementChild!.className).toContain('sg-peek-btn');
  });

  it('counts them by the branch on a card held at its lowest', () => {
    draw({ status: 'Busy' }, { shells: [shell(1, 'a'), shell(2, 'b', quiet)] }, { maxRows: 2 });
    expect(host.querySelector('.hs-subs')).toBeNull();
    expect(host.querySelector('.sg-branch-row [role="img"]')?.getAttribute('aria-label')).toBe('2 running shells: 1 active, 1 quiet');
  });

  it('gives a short and a full card the same header', () => {
    const head = () => host.querySelector('.sg-card-head')!.innerHTML.replace(/(Expand|Minimize) card|lucide-(maximize|minimize)-2|<path[^>]*><\/path>/g, '');
    draw({}, {}, { executors: 2, supervisorName: 'Lead', onResize: () => {} });
    const full = head();
    draw({}, {}, { executors: 2, supervisorName: 'Lead', onResize: () => {}, compact: true });
    expect(head()).toBe(full);
  });

  it('has one line on a short card: the status, else the latest action, with small counts', () => {
    const running = { shells: [shell(1, 'a'), shell(2, 'b')], subagents: [sub('1', 'Map')] };
    draw({ status: 'Reading plugin_links.rs' }, running, { compact: true, actions: ACTIONS });
    expect(line().textContent).toBe('Reading plugin_links.rs');
    expect(line().className).not.toContain('mono');
    expect([...host.querySelectorAll('.sg-grid-compact-row [role="img"]')].map((e) => [e.textContent, e.getAttribute('aria-label')])).toEqual([
      ['2', '2 running shells: 2 active'],
      ['1', '1 subagent: 1 active'],
    ]);
    draw({}, {}, { compact: true, actions: ACTIONS });
    expect(line().textContent).toBe('Bash npm test');
    expect(line().className).toContain('mono');
    expect(host.querySelector('.sg-grid-compact-row [role="img"]')).toBeNull();
  });
});

describe('the badge of a session whose agent reports no limits (MCR-702)', () => {
  const mode = { mode: 'bypassPermissions', unrestricted: true, reportedBy: 'agent', reportedAt: Date.now() - 60_000, stale: false };
  const badge = () => host.querySelector('.hs-unrestricted');

  it.each([['full', false], ['short', true]])('stands on a %s card and asks nothing of the person', (_, compact) => {
    draw({ state: 'idle', modeNow: { ...mode, mode: 'auto', unrestricted: false } }, {}, { compact });
    expect(badge()).toBeNull();
    const head = host.querySelector('.sg-card-head')!.outerHTML;
    draw({ state: 'idle', modeNow: mode }, {}, { compact });
    expect(badge()!.textContent).toBe('Unrestricted');
    expect(badge()!.getAttribute('title')).toContain('Its agent reported');
    expect(host.querySelector('.sg-card-head')!.outerHTML).toBe(head);
    expect(host.querySelector('.hs-needs, .sg-grid-hitl')).toBeNull();
    draw({ state: 'idle', modeNow: { ...mode, stale: true } }, {}, { compact });
    expect(badge()!.textContent).toBe('Unrestricted when last reported');
    draw({ state: 'idle', modeNow: { ...mode, mode: 'unknown', unrestricted: null } }, {}, { compact });
    expect(badge()).toBeNull();
    expect(host.querySelector('.hs-mode-unknown')!.textContent).toBe('Mode unknown');
    expect(host.querySelector('.hs-needs, .sg-grid-hitl')).toBeNull();
  });
});

describe('the hint that an executor can be ended (MCR-702)', () => {
  const done = { state: 'idle', attention: { kind: 'notification', report: 'done', text: 'Built', since: Date.now() } };
  const hint = () => host.querySelector('.hs-can-end')?.textContent;

  it.each([['full', false], ['short', true]])('stands on a %s card and asks nothing of the person', (_, compact) => {
    draw(done, {}, { compact });
    expect(hint()).toBeUndefined();
    const head = host.querySelector('.sg-card-head')!.outerHTML;
    draw(done, { canBeEnded: true }, { compact });
    expect(hint()).toBe('Can be ended');
    expect(host.querySelector('.sg-card-head')!.outerHTML).toBe(head);
    expect(host.querySelector('.hs-needs, .sg-grid-hitl')).toBeNull();
  });
});
