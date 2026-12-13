// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import AllSessionStats from './AllSessionStats';
import { harnessApi } from '../utils/harness';
import { useStore } from '../store';
import { buildMenu } from '../utils/commands';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { appCounters: vi.fn() } }));

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(harnessApi.appCounters).mockResolvedValue({
    liveList: { full: 3, unchanged: 40, fullBytes: 3 * 1024 },
    attach: { fresh: 1, since: 2, fellBack: 0, replayBytes: 100, replayUnknown: 0 },
    index: null,
  });
  useStore.setState({ allStatsOpen: false });
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); useStore.setState({ allStatsOpen: false }); });

const button = () => host.querySelector<HTMLButtonElement>('button[aria-label="All session stats"]')!;
const popover = () => document.querySelector<HTMLElement>('[role="dialog"][aria-label="All session stats"]');
const fields = () => Object.fromEntries([...popover()!.querySelectorAll('dt')].map(dt => [`${dt.closest('section')?.querySelector('h4')?.textContent}: ${dt.textContent}`, dt.nextElementSibling?.textContent]));

describe('All session stats (MCR-495)', () => {
  it('opens the app-wide counters from the chart button, and reads them only while open', async () => {
    await act(async () => root.render(<AllSessionStats/>)); await flush();
    expect(button().title).toBe('All session stats');
    expect(button().getAttribute('aria-expanded')).toBe('false');
    expect(popover()).toBeNull();
    expect(harnessApi.appCounters).not.toHaveBeenCalled();
    await act(async () => button().click()); await flush();
    expect(button().getAttribute('aria-expanded')).toBe('true');
    expect(fields()).toEqual({
      'Live list polls: Full': '3 · 3 KB',
      'Live list polls: Unchanged': '40',
      'Terminal attaches: Fresh': '1',
      'Terminal attaches: Since': '2',
      'Terminal attaches: Fell back': '0',
    });
    await act(async () => button().click());
    expect(popover()).toBeNull();
  });

  it('closes on Escape and on a click elsewhere', async () => {
    await act(async () => root.render(<AllSessionStats/>));
    await act(async () => button().click()); await flush();
    await act(async () => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); });
    expect(popover()).toBeNull();
    await act(async () => button().click()); await flush();
    // A click inside keeps it
    await act(async () => { popover()!.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); });
    expect(popover()).not.toBeNull();
    await act(async () => { document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); });
    expect(popover()).toBeNull();
  });

  it('opens from the View menu as well', async () => {
    await act(async () => root.render(<AllSessionStats/>));
    const view = buildMenu().find(item => typeof item === 'object' && 'items' in item && item.label === 'View');
    const command = (view as { items: { id?: string; run?: () => void; checked?: (s: unknown) => boolean }[] }).items.find(i => i.id === 'view.allSessionStats')!;
    await act(async () => command.run!()); await flush();
    expect(popover()).not.toBeNull();
    expect(command.checked!(useStore.getState())).toBe(true);
  });

  it('reads nothing while the window is hidden (review 18311)', async () => {
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
    try {
      await act(async () => root.render(<AllSessionStats/>));
      await act(async () => button().click()); await flush();
      expect(harnessApi.appCounters).not.toHaveBeenCalled();
      expect(popover()?.textContent).toContain('Reading…');
    } finally { hidden.mockRestore(); }
  });
});
