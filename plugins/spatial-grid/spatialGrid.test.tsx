// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { harnessApi, journal, type Hosted } from '@agent-mcr/host';
import SpatialGrid, { type GridSession } from './SpatialGrid';
import { GRID } from './gridGeometry';
import { framesClash } from './gridModel';
import { clearPluginState } from '../../src/plugins/pluginState';

vi.mock('@agent-mcr/host', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  harnessApi: { board: vi.fn(), ack: vi.fn() },
}));

const session = (
  id: string,
  project: string,
  label: string,
  extra: { state?: string; supervisor?: string; attention?: string; branch?: string } = {},
): GridSession => ({
  hosted: {
    id,
    cwd: project,
    argv: ['claude'],
    started: 1_700_000_000_000,
    meta: { profile: 'claude' },
    harness: {
      profile: 'claude',
      name: label,
      state: extra.state ?? 'working',
      supervisor: extra.supervisor ?? null,
      attention: extra.attention ? { kind: 'permission', text: extra.attention, since: 1 } : null,
    },
  } as unknown as Hosted,
  project,
  projectName: project.split('/').pop() ?? project,
  branch: extra.branch,
  label,
});

let root: Root;
let host: HTMLDivElement;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  // No frame loop in the test: a flying message is drawn at its start
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 0);
  vi.mocked(harnessApi.board).mockResolvedValue({ reports: [], notes: [] });
  vi.mocked(harnessApi.ack).mockResolvedValue(undefined);
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

describe('SpatialGrid', () => {
  it('draws live sessions as cards in project frames, with links and the needs-you actions', async () => {
    const onOpen = vi.fn();
    const sessions = [
      session('sup', '/w/agent-mcr', 'Supervisor'),
      session('ex', '/w/agent-mcr', 'Implementer of a very long ticket name that will not fit', {
        supervisor: 'sup',
        branch: 'mcr-596-runtime-plugins-with-a-long-branch',
      }),
      session('wait', '/w/other', 'Reviewer', { state: 'waiting', attention: 'Allow Bash(npm test)?' }),
    ];
    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={onOpen} />));

    expect(host.querySelectorAll('.sg-grid-card')).toHaveLength(3);
    expect([...host.querySelectorAll('.sg-grid-frame-name')].map((e) => e.textContent)).toEqual(['agent-mcr', 'other']);
    expect(host.querySelectorAll('.sg-grid-link.executor path')).toHaveLength(1);
    // The grid keeps no summary or search of its own: the title bar has both
    expect(host.querySelector('.sg-grid-toolbar')).toBeNull();

    const waiting = host.querySelector<HTMLElement>('[data-session-id="wait"]')!;
    expect(waiting.classList.contains('needs-you')).toBe(true);
    // What it is doing now leads the card, right under its name: here, its question
    expect(waiting.querySelector('.sg-grid-lead')?.textContent).toBe('Allow Bash(npm test)?');
    // A live prompt is answered in its terminal: no "Mark seen" (the service would not clear it), and
    // "Open to answer" opens it the card's way without taking the mark as seen
    expect([...waiting.querySelectorAll('button')].some((b) => b.textContent?.includes('Mark seen'))).toBe(false);
    await act(async () => [...waiting.querySelectorAll('button')].find((b) => b.textContent?.includes('Open to answer'))!.click());
    expect(onOpen).toHaveBeenCalledWith('wait');
    expect(harnessApi.ack).not.toHaveBeenCalled();

    // Collapsing a project leaves one tile in place of its cards, and the link ends at the tile
    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Collapse agent-mcr"]')!.click());
    expect(host.querySelectorAll('.sg-grid-card')).toHaveLength(1);
    expect(host.querySelector('.sg-grid-tile')?.textContent).toContain('agent-mcr');
    expect(host.querySelectorAll('.sg-grid-link path')).toHaveLength(0);
    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Expand agent-mcr"]')!.click());
    expect(host.querySelectorAll('.sg-grid-card')).toHaveLength(3);
  });

  it('flies a task from a supervisor to its executor when the executor gets one', async () => {
    const sup = session('sup', '/w/a', 'Supervisor');
    const ex = session('ex', '/w/a', 'Executor', { supervisor: 'sup' });
    await act(async () => root.render(<SpatialGrid sessions={[sup, ex]} onOpen={() => {}} />));
    expect(host.querySelector('.sg-grid-pill')).toBeNull();
    const busy = { ...ex, hosted: { ...ex.hosted, openTasks: 1 } as Hosted };
    await act(async () => root.render(<SpatialGrid sessions={[sup, busy]} onOpen={() => {}} />));
    expect(host.querySelector('.sg-grid-pill.task')?.textContent).toContain('task');
  });

  describe('latest actions of a working agent', () => {
    const T0 = Date.parse('2026-12-22T10:00:00Z');
    const event = (kind: string, after: number, command = '') => ({
      seq: after, at: new Date(T0 + after).toISOString(), kind, tool: command ? 'Bash' : null, text: command ? JSON.stringify({ command }) : 'words',
    });
    let events: ReturnType<typeof event>[];
    const show = async (state: string, since: number, lastMessageAt?: number) => {
      const s = session('ag', '/w/turn', 'Agent', { state });
      Object.assign(s.hosted.harness!, { agentSession: 'conv', since: T0 + since, ...(lastMessageAt && { lastMessage: 'Done', lastMessageAt: T0 + lastMessageAt }) });
      await act(async () => root.render(<SpatialGrid sessions={[s]} onOpen={() => {}} />));
      return [...host.querySelectorAll('.sg-grid-actions li')].map((li) => li.textContent);
    };
    beforeEach(() => {
      localStorage.clear();
      clearPluginState('spatial-grid');
      journal.store.getState().setEnabled(true);
      events = [event('user', 0), event('tool', 1_000, 'git push origin main')];
      vi.spyOn(journal.host, 'detail').mockImplementation(async () => ({ events }) as never);
    });
    afterEach(() => journal.store.getState().setEnabled(false));

    it.each([
      ['ended with words', 2_000],
      ['was interrupted', undefined],
    ])('go when a turn starts after one that %s, though the index still ends in that one', async (_, lastMessageAt) => {
      expect(await show('working', 0)).toEqual(['Bash git push origin main']);
      expect(await show('idle', 2_000, lastMessageAt)).toEqual([]);
      expect(await show('working', 60_000, lastMessageAt)).toEqual([]);
      expect(host.querySelector('.sg-grid-status')?.textContent).toBe('No status yet');

      // The index has read on
      events = [...events, event('user', 60_000), event('tool', 61_000, 'npm test')];
      await show('idle', 70_000, 70_000);
      events = [...events, event('user', 80_000), event('tool', 81_000, 'ls')];
      expect(await show('working', 80_000, 70_000)).toEqual(['Bash ls']);
    });

    it('go at once, before the transcript is read again', async () => {
      expect(await show('working', 0)).toHaveLength(1);
      vi.mocked(journal.host.detail).mockReturnValue(new Promise(() => {}));
      // The idle time between was too short to be seen
      expect(await show('working', 3_000, 2_000)).toEqual([]);
    });

    it('stay when the same turn goes on after a permission prompt', async () => {
      expect(await show('working', 0)).toHaveLength(1);
      await show('waiting', 1_500);
      vi.mocked(journal.host.detail).mockReturnValue(new Promise(() => {}));
      expect(await show('working', 5_000)).toEqual(['Bash git push origin main']);
    });
  });

  it('keeps card places, sizes and the pan across a restart of the app, and a restarted session keeps its card', async () => {
    localStorage.clear();
    clearPluginState('spatial-grid');
    localStorage.setItem(
      'spatial-grid.grid-layout',
      JSON.stringify({
        cards: {
          a: { col: 0, row: 0, colSpan: 3, rowSpan: 2 },
          b: { col: 4, row: 0, colSpan: 5, rowSpan: 2 },
          gone: { col: 20, row: 20, colSpan: 3, rowSpan: 2 },
        },
        projects: {},
      }),
    );
    const restarted = session('b2', '/w/keep', 'Restarted');
    (restarted.hosted.harness as { formerIds?: string[] }).formerIds = ['b'];
    const sessions = [session('a', '/w/keep', 'Kept'), restarted];
    const boxes = () =>
      ['a', 'b2'].map((id) => {
        const el = host.querySelector<HTMLElement>(`[data-session-id="${id}"]`)!;
        return [el.style.width, el.style.transform];
      });

    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={() => {}} />));
    const first = boxes();
    // The restarted session took the wide card of its former id
    expect(parseFloat(first[1][0])).toBeGreaterThan(parseFloat(first[0][0]));
    const saved = JSON.parse(localStorage.getItem('spatial-grid.grid-layout')!);
    expect(Object.keys(saved.cards).sort()).toEqual(['a', 'b2']);
    expect(saved.cards.b2).toMatchObject({ col: 4, row: 0, colSpan: 5 });

    // A restart: the host state is gone, the storage is not
    act(() => root.unmount());
    clearPluginState('spatial-grid');
    root = createRoot(host);
    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={() => {}} />));
    expect(boxes()).toEqual(first);

    // A stored value that is not a layout is ignored
    localStorage.setItem('spatial-grid.grid-layout', '{not json');
    localStorage.setItem('spatial-grid.grid-pan', 'nope');
    act(() => root.unmount());
    clearPluginState('spatial-grid');
    root = createRoot(host);
    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={() => {}} />));
    expect(host.querySelectorAll('.sg-grid-card')).toHaveLength(2);
  });

  it('draws every card over a kept layout whose places another version wrote in a form unknown here', async () => {
    const good = { col: 4, row: 0, colSpan: 5, rowSpan: 2 };
    localStorage.setItem('spatial-grid.grid-layout', JSON.stringify({
      cards: { a: null, b: { x: 1, y: 2 }, c: { ...good, col: 1e12 }, d: { ...good, colSpan: '3' }, good },
      projects: { '/w/a': null, '/w/b': { collapsed: true } },
    }));
    clearPluginState('spatial-grid');
    const sessions = ['a', 'b', 'c', 'd', 'good'].map((id) => session(id, id < 'c' ? '/w/a' : '/w/b', id));
    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={() => {}} />));
    expect(host.querySelectorAll('.sg-grid-card')).toHaveLength(5);
    expect(JSON.parse(localStorage.getItem('spatial-grid.grid-layout')!).cards.good).toMatchObject(good);
  });

  it('turns cards short and back with S, and folds a project into a short group with its counts', async () => {
    localStorage.clear();
    clearPluginState('spatial-grid');
    const sessions = [
      session('w1', '/w/a', 'Builder', { branch: 'feat/x' }),
      session('w2', '/w/a', 'Asker', { state: 'waiting', attention: 'Allow Bash(ls)?' }),
      session('w3', '/w/a', 'Writer'),
    ];
    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={() => {}} />));
    const grid = host.querySelector<HTMLElement>('.sg-grid')!;
    const key = (k: string, meta = false) =>
      act(async () => grid.dispatchEvent(new KeyboardEvent('keydown', { key: k, metaKey: meta, bubbles: true })));

    await key('a', true);
    await key('s');
    const cards = [...host.querySelectorAll<HTMLElement>('.sg-grid-card')];
    expect(cards.every((c) => c.classList.contains('compact'))).toBe(true);
    // A short card: its name and state, one line of what it does now, short figures
    const asker = host.querySelector<HTMLElement>('[data-session-id="w2"]')!;
    expect(asker.querySelector('.sg-grid-compact-line')?.textContent).toBe('Allow Bash(ls)?');
    expect(asker.classList.contains('needs-you')).toBe(true);
    expect(host.querySelector('[data-session-id="w1"] .sg-short-figures')?.textContent).toContain('feat/x');

    await key('s');
    expect(host.querySelectorAll('.sg-grid-card.compact')).toHaveLength(0);

    // Folded, the project is one short group: its agents, how many work, who needs you
    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Collapse a"]')!.click());
    const tile = host.querySelector<HTMLElement>('.sg-grid-tile')!;
    expect(tile.querySelector('.sg-grid-tile-needs')).not.toBeNull();
    expect(tile.querySelector('.sg-grid-tile-name')?.textContent).toBe('a');
    expect(tile.textContent).toContain('3 agents');
    expect(tile.querySelector('.sg-grid-tile-working')?.textContent).toBe('2 working');
    expect(tile.querySelector('.sg-grid-tile-needs')?.textContent).toBe('1 needs you');
  });

  it('never drags a full card down to one row; a short card dragged down becomes full', async () => {
    localStorage.clear();
    clearPluginState('spatial-grid');
    const sessions = [session('r1', '/w/r', 'One'), session('r2', '/w/r', 'Two')];
    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={() => {}} />));
    const drag = async (id: string, dy: number) => {
      const grip = host.querySelector<HTMLElement>(`[data-session-id="${id}"] .sg-grid-resize`)!;
      await act(async () => grip.dispatchEvent(new PointerEvent('pointerdown', { button: 0, clientX: 100, clientY: 100, bubbles: true })));
      await act(async () => window.dispatchEvent(new PointerEvent('pointermove', { clientX: 100, clientY: 100 + dy })));
      await act(async () => window.dispatchEvent(new PointerEvent('pointerup', {})));
    };
    const rows = (id: string) => JSON.parse(localStorage.getItem('spatial-grid.grid-layout')!).cards[id];
    await drag('r1', -3 * GRID.PITCH_Y);
    expect(host.querySelector('[data-session-id="r1"]')!.classList.contains('compact')).toBe(false);
    expect(rows('r1').rowSpan).toBe(2);

    // Made short with S, then dragged down: full again, and only that card
    const grid = host.querySelector<HTMLElement>('.sg-grid')!;
    await act(async () => host.querySelector<HTMLElement>('[data-session-id="r1"]')!.dispatchEvent(new PointerEvent('pointerdown', { button: 0, clientX: 5, clientY: 5, bubbles: true })));
    await act(async () => window.dispatchEvent(new PointerEvent('pointerup', {})));
    await act(async () => grid.dispatchEvent(new KeyboardEvent('keydown', { key: 's', bubbles: true })));
    expect(host.querySelector('[data-session-id="r1"]')!.classList.contains('compact')).toBe(true);
    expect(host.querySelector('[data-session-id="r2"]')!.classList.contains('compact')).toBe(false);
    await drag('r1', GRID.PITCH_Y);
    expect(host.querySelector('[data-session-id="r1"]')!.classList.contains('compact')).toBe(false);
  });

  it('moves a whole group by its frame, and swaps two cards of a project when one is dropped on the other', async () => {
    localStorage.clear();
    clearPluginState('spatial-grid');
    localStorage.setItem(
      'spatial-grid.grid-layout',
      JSON.stringify({ cards: { m1: { col: 0, row: 1, colSpan: 3, rowSpan: 2 }, m2: { col: 4, row: 1, colSpan: 3, rowSpan: 2 } }, projects: {} }),
    );
    const sessions = [session('m1', '/w/m', 'Left'), session('m2', '/w/m', 'Right')];
    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={() => {}} />));
    const place = () => JSON.parse(localStorage.getItem('spatial-grid.grid-layout')!).cards;
    const drag = async (el: Element, dx: number, dy: number) => {
      await act(async () => el.dispatchEvent(new PointerEvent('pointerdown', { button: 0, clientX: 300, clientY: 300, bubbles: true })));
      await act(async () => window.dispatchEvent(new PointerEvent('pointermove', { clientX: 300 + dx, clientY: 300 + dy })));
      await act(async () => window.dispatchEvent(new PointerEvent('pointerup', {})));
    };

    // The left card dropped on the right one: they change places
    await drag(host.querySelector('[data-session-id="m1"]')!, 4 * GRID.PITCH_X, 0);
    expect(place().m1).toMatchObject({ col: 4, row: 1 });
    expect(place().m2).toMatchObject({ col: 0, row: 1 });

    // The group moves by its frame, both cards with it
    await drag(host.querySelector('.sg-grid-frame')!, 2 * GRID.PITCH_X, 3 * GRID.PITCH_Y);
    expect(place().m1).toMatchObject({ col: 6, row: 4 });
    expect(place().m2).toMatchObject({ col: 2, row: 4 });
  });

  it('keeps the wheel and the keys over a result for its text, and leaves the grid its own', async () => {
    localStorage.clear();
    clearPluginState('spatial-grid');
    const done = session('p1', '/w/p', 'Client', { state: 'idle' });
    (done.hosted.harness as { lastMessage?: string }).lastMessage = 'Done.';
    await act(async () => root.render(<SpatialGrid sessions={[done]} onOpen={() => {}} />));
    await act(async () => host.querySelector<HTMLButtonElement>('.sg-peek-btn')!.click());
    const body = host.querySelector<HTMLElement>('.sg-peek-body')!;
    expect(document.activeElement).toBe(body);
    const pan = () => host.querySelector<HTMLElement>('.sg-grid-world')!.style.transform;
    const wheel = async (el: Element, init: WheelEventInit = {}) => {
      const e = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 200 });
      // happy-dom drops the modifiers of a wheel event
      for (const [k, v] of Object.entries(init)) Object.defineProperty(e, k, { value: v });
      await act(async () => void el.dispatchEvent(e));
      return e.defaultPrevented;
    };
    const before = pan();
    // Over the text the browser scrolls it (also at its end: overscroll-behavior); elsewhere nothing moves
    expect(await wheel(body.querySelector('.sg-md')!)).toBe(false);
    expect(await wheel(host.querySelector('.sg-peek-head strong')!)).toBe(true);
    expect(await wheel(body, { ctrlKey: true })).toBe(true);
    expect(await wheel(body, { metaKey: true })).toBe(true);
    expect(pan()).toBe(before);
    for (const [key, code] of [[' ', 'Space'], ['s', 'KeyS'], ['/', 'Slash'], ['ArrowDown', 'ArrowDown']]) {
      const e = new KeyboardEvent('keydown', { key, code, bubbles: true, cancelable: true });
      await act(async () => void body.dispatchEvent(e));
      expect(e.defaultPrevented).toBe(false);
    }
    expect(host.querySelector('.sg-grid.space, .sg-grid-command')).toBeNull();
    // Beside the panel the wheel is the grid's, as ever
    expect(await wheel(host.querySelector('.sg-grid-bg')!)).toBe(true);
  });

  it('opens a result in full from the button at its end, not on hover, and closes it', async () => {
    localStorage.clear();
    clearPluginState('spatial-grid');
    const done = session('p1', '/w/p', 'Client', { state: 'idle' });
    (done.hosted.harness as { lastMessage?: string }).lastMessage = '## Done\n- Added **client**';
    await act(async () => root.render(<SpatialGrid sessions={[done]} onOpen={() => {}} />));
    const card = host.querySelector<HTMLElement>('[data-session-id="p1"]')!;
    const lead = card.querySelector<HTMLElement>('.sg-grid-lead')!;
    // Hovering shows nothing: no result card, no raw tooltip
    expect(lead.getAttribute('title')).toBeNull();
    await act(async () => lead.dispatchEvent(new PointerEvent('pointerover', { bubbles: true })));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 1200));
    });
    expect(host.querySelector('.sg-peek')).toBeNull();

    const button = card.querySelector<HTMLButtonElement>('.sg-peek-btn')!;
    expect(button.textContent).toContain('Full result');
    await act(async () => button.click());
    const peek = host.querySelector<HTMLElement>('.sg-peek')!;
    expect(peek.querySelector('.sg-md h4')?.textContent).toBe('Done');
    expect(peek.querySelector('.sg-md li strong')?.textContent).toBe('client');
    expect(button.getAttribute('aria-expanded')).toBe('true');

    // The pointer leaving changes nothing; its X closes it, the button opens it again
    await act(async () => lead.dispatchEvent(new PointerEvent('pointerout', { bubbles: true })));
    expect(host.querySelector('.sg-peek')).not.toBeNull();
    // The word Result and two icon buttons above the text; it keeps its name for a screen reader
    expect([...peek.querySelectorAll('.sg-peek-head button')].map((b) => b.getAttribute('aria-label'))).toEqual(['Copy', 'Close (Esc)']);
    expect(peek.querySelector('.sg-peek-head')!.textContent).toBe('Result');
    expect(peek.getAttribute('aria-label')).toBe('Full result of Client');

    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    await act(async () => peek.querySelector<HTMLButtonElement>('button[aria-label="Copy"]')!.click());
    expect(writeText).toHaveBeenCalledWith(expect.stringContaining('**client**'));
    expect(peek.querySelector('[role="status"]')!.textContent).toBe('Copied');

    await act(async () => peek.querySelector<HTMLButtonElement>('button[aria-label="Close (Esc)"]')!.click());
    expect(host.querySelector('.sg-peek')).toBeNull();
    expect(document.activeElement).toBe(button);
    await act(async () => button.click());
    await act(async () => button.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
    expect(host.querySelector('.sg-peek')).toBeNull();
    expect(document.activeElement).toBe(button);
  });

  it('scrolls an open result with the wheel, and opens no agent for an Enter on a button of its card', async () => {
    localStorage.clear();
    clearPluginState('spatial-grid');
    const done = session('p1', '/w/p', 'Client', { state: 'idle' });
    (done.hosted.harness as { lastMessage?: string }).lastMessage = '## Done';
    const onOpen = vi.fn();
    await act(async () => root.render(<SpatialGrid sessions={[done]} onOpen={onOpen} />));
    const card = host.querySelector<HTMLElement>('[data-session-id="p1"]')!;
    const enter = (el: Element) => act(async () => el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })));
    const button = card.querySelector<HTMLButtonElement>('.sg-peek-btn')!;
    await enter(button);
    expect(onOpen).not.toHaveBeenCalled();
    await enter(card);
    expect(onOpen).toHaveBeenCalledWith('p1');

    await act(async () => button.click());
    // Taken by the grid (it pans), the wheel does not scroll what it is over
    const taken = (el: Element) => {
      const wheel = new WheelEvent('wheel', { deltaY: 40, bubbles: true, cancelable: true });
      act(() => void el.dispatchEvent(wheel));
      return wheel.defaultPrevented;
    };
    expect(taken(host.querySelector('.sg-peek .sg-md')!)).toBe(false);
    expect(taken(card)).toBe(true);
  });

  it('packs a selection over two projects each in its own place, with no frame over another', async () => {
    localStorage.clear();
    clearPluginState('spatial-grid');
    const sessions = ['m1', 'm2'].map((id) => session(id, '/w/m', id)).concat(['n1', 'n2'].map((id) => session(id, '/w/n', id)));
    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={() => {}} />));
    for (const { hosted } of sessions) {
      await act(async () => host.querySelector(`[data-session-id="${hosted.id}"]`)!
        .dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, shiftKey: true })));
    }
    for (let i = 0; i < 2; i += 1) {
      await act(async () => host.querySelector('.sg-grid')!.dispatchEvent(new KeyboardEvent('keydown', { key: 's', bubbles: true })));
      const cards = JSON.parse(localStorage.getItem('spatial-grid.grid-layout')!).cards as Record<string, { col: number; row: number; colSpan: number; rowSpan: number }>;
      expect(Object.values(cards).map((c) => c.rowSpan)).toEqual(Array(4).fill(i ? 2 : 1));
      const nodes = sessions.map((s) => ({ id: s.hosted.id, project: s.project }));
      expect(framesClash(nodes, Object.entries(cards).map(([id, c]) => ({ id, ...c })), new Set(['/w/m', '/w/n']))).toBe(false);
    }
  });
});
