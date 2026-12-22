// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { Hosted } from '@agent-mcr/host';
import { GridCard, type GridCardProps } from './gridParts';

const MIN = 60_000;
const ACTIONS = ['Running tests', 'Editing a.tsx', 'Reading b.ts'];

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
const beside = () => host.querySelector<HTMLElement>('.sg-grid-beside');
const tip = (el: HTMLElement) => {
  act(() => el.focus());
  return [...document.querySelectorAll('.sg-tip li')].map((li) => li.textContent);
};
const status = () => host.querySelector<HTMLElement>('.sg-grid-status')!;

describe('what a grid card says its agent does now', () => {
  it('says one thing for a working agent: its own status, its latest steps in the tooltip', () => {
    draw({ status: 'Writing the card validation' }, {}, { actions: ACTIONS });
    expect(lead().textContent).toBe('Writing the card validation');
    expect(tip(status())).toEqual(['Writing the card validation', ...ACTIONS]);
  });

  it('keeps a long status whole in the tooltip, and draws it as text', () => {
    const text = `<b>${'long '.repeat(100)}</b>`.trim();
    draw({ status: text });
    expect(tip(status())).toEqual([text]);
    expect(lead().querySelector('b')).toBeNull();
  });

  it('says the latest step without a status, or one from the turn before, and is never blank', () => {
    draw({}, {}, { actions: ACTIONS });
    expect(lead().textContent).toBe('Running tests');
    draw({ status: 'Old words', statusSince: 100 }, {}, { actions: ACTIONS, turnEnd: 200 });
    expect(lead().textContent).toBe('Running tests');
    draw({ status: 'New words', statusSince: 300 }, {}, { actions: ACTIONS, turnEnd: 200 });
    expect(lead().textContent).toBe('New words');
    draw({ since: Date.now() - MIN / 2 });
    expect(lead().textContent).toBe('Starting on it');
    draw({ since: Date.now() - 2 * MIN });
    expect(lead().textContent).toBe('Working');
  });

  it('leads with the question when it needs you, and with the result once it stopped or ended', () => {
    draw({ state: 'waiting', status: 'Reading', attention: { kind: 'permission', text: 'Allow Bash(ls)?', since: 1 } }, {}, { actions: ACTIONS });
    expect(lead().textContent).toBe('Allow Bash(ls)?');
    draw({ state: 'idle', status: 'Reading', lastMessage: 'All done.' }, {}, { actions: ACTIONS });
    expect(lead().textContent).toBe('All done.');
    expect(beside()).toBeNull();
    draw({ state: 'idle', lastMessage: 'All done.' }, { exit: { code: 0, at: Date.now() }, shells: [shell(1, 'npm test')], subagents: [sub('a', 'Map')] });
    expect(lead().textContent).toBe('All done.');
    // Nothing runs in an ended session, whatever its last record says
    expect(beside()).toBeNull();
  });

  it('counts what runs beside the turn in one line, with no command in the card', () => {
    draw({ status: 'Testing' }, { shells: [shell(1, 'cargo test'), shell(2, 'npm run dev')], subagents: [sub('1', 'Map'), { ...sub('x', 'Over'), finished: true }] });
    expect(beside()!.textContent).toBe('2 commands · 1 helper running');
    expect(host.textContent).not.toContain('cargo');
    const details = tip(beside()!);
    expect(details).toHaveLength(3);
    expect(details[0]).toBe('cargo test (active, running 10m)');
    expect(details[2]).toContain('Map (active');
  });

  it('says first, in words, what needs a look', () => {
    draw({ status: 'Testing' }, { shells: [shell(1, 'a', quiet), shell(2, 'b'), shell(3, 'c', { stopped: true })] });
    expect(beside()!.textContent).toBe('1 command stopped · 1 command may be stuck · 1 command running');
    draw({ state: 'idle', lastMessage: 'Done.' }, { shells: [shell(1, 'a', quiet)] });
    expect(beside()!.textContent).toBe('1 command may be stuck');
  });

  it('ends a short card with the full result button, after the figures', () => {
    draw({ state: 'idle', lastMessage: 'All done. '.repeat(30) }, {}, { compact: true });
    expect(host.querySelector('.sg-grid-compact-foot')!.lastElementChild!.className).toContain('sg-peek-btn');
  });

  it('has one line on a short card: the same words, with small counts', () => {
    const running = { shells: [shell(1, 'a'), shell(2, 'b')], subagents: [sub('1', 'Map')] };
    draw({ status: 'Reading plugin_links.rs' }, running, { compact: true, actions: ACTIONS });
    expect(line().textContent).toBe('Reading plugin_links.rs');
    expect([...host.querySelectorAll('.sg-grid-compact-row [role="img"]')].map((e) => [e.textContent, e.getAttribute('aria-label')])).toEqual([
      ['2', '2 running shells: 2 active'],
      ['1', '1 subagent: 1 active'],
    ]);
    draw({}, {}, { compact: true, actions: ACTIONS });
    expect(line().textContent).toBe('Running tests');
    expect(host.querySelector('.sg-grid-compact-row [role="img"]')).toBeNull();
  });
});
