// @vitest-environment happy-dom
import { readFileSync } from 'node:fs';
import React, { act, useEffect, useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { renderToStaticMarkup } from 'react-dom/server';
import { GridHostedRow } from './liveRow';
import { toast } from 'sonner';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PLATFORM, pickDirectory, pluginRegistry, harnessApi, usePluginState, useStore, type HarnessStatus, type Hosted } from '@agent-mcr/host';
import { addWindow, initialCanvas, type CanvasState } from './canvasModel';
import GridWorkspace from './GridWorkspace';
import { plugin } from './index';
import { flattenActiveSessions, usualAgent, usualFolder, type PastSession } from './projects';

vi.mock('@lambda-house/journal', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  JournalView: () => <div data-testid="journal-view">Past sessions</div>,
}));

vi.mock('@agent-mcr/host', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  TerminalPane: ({ id, name }: { id: string; name?: string }) => (
    <div data-testid="terminal-pane" data-session-id={id}>
      {name}
    </div>
  ),
  ChangesPane: ({ session }: { session: Hosted }) => (
    <div data-testid="changes-pane" data-session-id={session.id}>
      Changes
    </div>
  ),
  DocumentsPane: ({ folder }: { folder: string }) => <div data-testid="documents-pane">{folder}</div>,
  SessionProfile: ({ session }: { session: Hosted }) => <div data-testid="profile-pane">{session.id}</div>,
  AppCountersList: () => <div data-testid="all-stats-view">Stats</div>,
  PanesView: ({ view }: { view: string }) => <div data-testid={`panes-${view}`}>{view}</div>,
  FeatureGate: ({ children }: { children: React.ReactNode }) => <>{children}</>,
  boardPanes: ['board-reports', 'board-notes', 'board-work'].map((type) => ({
    type,
    render: () => <div data-testid={`view-${type}`}>{type}</div>,
  })),
  // The real hook polls the host's own harnessApi, which this mock replaces: read the mock instead
  useHostedSessions: () => {
    const [list, setList] = useState<Hosted[] | null>(null);
    useEffect(() => {
      let on = true;
      let last = '';
      // Read again now and then, as the real poll does, but only change when the list does
      const read = () =>
        void harnessApi.listSince('')?.then((a) => {
          const key = JSON.stringify(a?.sessions ?? null);
          if (on && a?.sessions && key !== last) {
            last = key;
            setList(a.sessions);
          }
        });
      read();
      const timer = setInterval(read, 200);
      return () => {
        on = false;
        clearInterval(timer);
      };
    }, []);
    return list;
  },
  pickDirectory: vi.fn(),
  harnessApi: {
    status: vi.fn(),
    listSince: vi.fn(),
    list: vi.fn(),
    resumable: vi.fn(),
    installedAgents: vi.fn(),
    spawn: vi.fn(),
    supervisor: vi.fn(),
    signal: vi.fn(),
    forget: vi.fn(),
    ack: vi.fn(),
    allowBackground: vi.fn(),
  },
}));

const makeSession = (
  overrides: { id?: string; cwd?: string; profile?: string; label?: string; name?: string; state?: 'working' | 'idle' } = {},
): Hosted =>
  ({
    id: overrides.id ?? 'sess-1',
    cwd: overrides.cwd ?? '/Users/dev/project-a',
    argv: [overrides.profile ?? 'claude'],
    started: 1_700_000_000_000,
    meta: {
      profile: overrides.profile ?? 'claude',
      label: overrides.label ?? 'Claude Code',
      name: overrides.name ?? 'Fix auth',
    },
    harness: {
      profile: overrides.profile ?? 'claude',
      state: overrides.state ?? 'working',
      name: overrides.name ?? 'Fix auth',
      named: true,
    },
  }) as unknown as Hosted;

const makeStatus = (): HarnessStatus =>
  ({
    home: '/Users/dev',
    profiles: [
      { id: 'claude', label: 'Claude Code', command: 'claude' },
      { id: 'codex', label: 'Codex', command: 'codex' },
      { id: 'shell', label: 'Terminal', command: 'zsh' },
    ],
  }) as unknown as HarnessStatus;

let root: Root;
let host: HTMLDivElement;
/** Lets `ms` pass: with fake timers by hand, so the real clock (a slow runner) moves nothing (MCR-740) */
const settle = async (ms: number) => {
  await act(async () => {
    if (vi.isFakeTimers()) await vi.advanceTimersByTimeAsync(ms);
    else await new Promise((resolve) => setTimeout(resolve, ms));
  });
};
const flush = () => settle(0);
/** For a test that must act before a timer of the app fires. The session poll stays real: it is an interval */
const holdTimeouts = () => vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });

const windowOf = (pane: Element | null) => pane?.closest<HTMLElement>('.sg-window') ?? null;
const windowIds = () => [...host.querySelectorAll<HTMLElement>('.sg-window')].map((w) => w.getAttribute('data-window-id'));
const terminalIds = () =>
  [...host.querySelectorAll<HTMLElement>('[data-testid="terminal-pane"]')].map((e) => e.getAttribute('data-session-id'));
const focusedWindow = () => host.querySelector<HTMLElement>('.sg-window.focused');
const openPalette = async () => {
  await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Control panel"]')!.click());
  await flush();
};
const palette = () => document.querySelector<HTMLElement>('[role="dialog"]:not(.sg-expand)');
const paletteText = () => palette()?.textContent ?? '';
const chooseFromPalette = async (label: string) => {
  const item = [...(palette()?.querySelectorAll<HTMLElement>('[data-slot="command-item"]') ?? [])].find((el) =>
    el.textContent?.includes(label),
  );
  if (!item) throw new Error(`Palette item "${label}" not found in: ${paletteText()}`);
  await act(async () => item.click());
  await flush();
};
const listed = (stamp: string, sessions: Hosted[]) => vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp, sessions });
const idle2 = () => makeSession({ id: 'sess-2', cwd: '/Users/dev/project-b', profile: 'codex', label: 'Codex', name: 'Add tests', state: 'idle' });
const ended = (id: string) =>
  Object.assign(id === 'sess-2' ? idle2() : makeSession({ id, state: 'idle' }), { exit: { code: 0, signal: 'SIGHUP', at: 5 } });
const showGrid = async () => {
  pluginRegistry.setEnabled(plugin.id, true);
  await act(async () => root.render(<GridWorkspace titleBar="native" />));
  await flush();
};
const gridCards = () => [...host.querySelectorAll<HTMLElement>('.sg-canvas-base .sg-grid-card')];
const cardOf = (id: string) => gridCards().find((c) => c.dataset.sessionId === id)!;
const openFromGrid = async (label: string) => {
  const card = gridCards().find((c) => c.getAttribute('aria-label')?.startsWith(`${label},`));
  if (!card) throw new Error(`Grid card not found: ${label}`);
  await act(async () => card.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })));
  await flush();
};
const expanded = () => host.querySelector<HTMLElement>('.sg-expand');
const openWindow = async (label: string) => {
  await openPalette();
  await chooseFromPalette(label);
};
/**
 * A session window as a new session, a resume or the Supervisor opens one. Opening an existing agent
 * (card, "need you", Control Panel) never makes a window, so tests that need one put it on the canvas.
 */
const openSessionWindow = async (sessionId: string) => {
  let set: ((next: (prev: CanvasState) => CanvasState) => void) | undefined;
  function Probe() {
    set = usePluginState<CanvasState>(plugin.id, 'canvas', initialCanvas)[1];
    return null;
  }
  const probeRoot = createRoot(document.createElement('div'));
  await act(async () => probeRoot.render(<Probe />));
  await act(async () => set!((prev) => addWindow(prev, { kind: 'session', sessionId }, { w: 1200, h: 800 })));
  await act(async () => probeRoot.unmount());
  await flush();
};
const clickButton = async (selector: string) => {
  const button = host.querySelector<HTMLButtonElement>(selector);
  if (!button) throw new Error(`Button not found: ${selector}`);
  await act(async () => button.click());
  await flush();
};

const setReducedMotion = (reduce: boolean) =>
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    value: (query: string) => ({
      matches: reduce && query.includes('reduce'),
      media: query,
      addEventListener: () => {},
      removeEventListener: () => {},
    }),
  });

beforeEach(() => {
  vi.resetAllMocks();
  // Most tests check what windows do, not how they move: transitions are off unless a test turns them on
  setReducedMotion(true);
  localStorage.clear();
  pluginRegistry.register(plugin);
  vi.mocked(harnessApi.status).mockResolvedValue(makeStatus());
  vi.mocked(harnessApi.listSince).mockResolvedValue({
    stamp: '1',
    sessions: [
      makeSession({ id: 'sess-1', profile: 'claude', label: 'Claude Code', name: 'Fix auth', state: 'working' }),
      makeSession({ id: 'sess-2', cwd: '/Users/dev/project-b', profile: 'codex', label: 'Codex', name: 'Add tests', state: 'idle' }),
    ],
  });
  vi.mocked(harnessApi.resumable).mockResolvedValue([]);
  vi.mocked(harnessApi.installedAgents).mockResolvedValue(['claude', 'codex']);
  vi.mocked(harnessApi.ack).mockResolvedValue(undefined);
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  vi.useRealTimers();
  host.remove();
  pluginRegistry.setEnabled(plugin.id, false); // clears the plugin's host-owned state
  pluginRegistry.unregister(plugin.id);
});

describe('Spatial Grid Mode plugin', () => {
  it('goes by one name, also where it is turned off', async () => {
    const manifest = JSON.parse(readFileSync(`${process.cwd()}/plugins/spatial-grid/manifest.json`, 'utf8'));
    expect(manifest.name).toBe('Spatial Grid Mode');
    expect([plugin.id, plugin.name, plugin.description]).toEqual([manifest.id, manifest.name, manifest.description]);

    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    await openPalette();
    expect(`${manifest.description} ${document.body.textContent}`).not.toMatch(/\brex\b|simple mode/i);
    await chooseFromPalette('Turn off Spatial Grid Mode');
    expect(pluginRegistry.isEnabled(plugin.id)).toBe(false);
  });

  it('is off by default and shows or hides the grid solely via plugin enablement', async () => {
    expect(pluginRegistry.isEnabled(plugin.id)).toBe(false);
    expect(pluginRegistry.getAppWrappers().some((w) => w.id === 'spatial-grid')).toBe(false);
    expect(pluginRegistry.workbench.items('workbench:window-tool').some((t) => t.id === 'spatial-grid-switch')).toBe(false);

    pluginRegistry.setEnabled(plugin.id, true);
    expect(pluginRegistry.isEnabled(plugin.id)).toBe(true);
    const wrapper = pluginRegistry.getAppWrappers().find((w) => w.id === 'spatial-grid');
    expect(wrapper).toBeDefined();

    await act(async () => {
      root.render(wrapper!.wrap(<div data-testid="full-workbench">Full</div>));
    });
    await flush();

    expect(host.querySelector('[data-testid="full-workbench"]')).toBeNull();
    expect(host.querySelector('[data-ui-mode="simple"]')).not.toBeNull();
    expect(host.querySelector('button[aria-label="Switch to Full UI"]')).toBeNull();

    pluginRegistry.setEnabled(plugin.id, false);
    expect(pluginRegistry.getAppWrappers().some((w) => w.id === 'spatial-grid')).toBe(false);
  });

  it('shows the Spatial Grid as the base surface and opens a session from a card as a panel over it', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();

    expect(host.querySelector('.sg-canvas')).not.toBeNull();
    expect(host.querySelector('.sg-shell > .sg-topbar')).not.toBeNull();
    expect(host.querySelector('.sg-sidebar')).toBeNull();
    expect(host.querySelector('.sg-stage')).toBeNull();

    // The grid is there first, outside any window, with a card per running agent and no window open
    const base = host.querySelector('.sg-canvas > .sg-canvas-base > .sg-grid');
    expect(base).not.toBeNull();
    expect(base!.closest('.sg-window')).toBeNull();
    expect(gridCards().map((c) => c.getAttribute('data-session-id')).sort()).toEqual(['sess-1', 'sess-2']);
    expect(host.querySelectorAll('.sg-window')).toHaveLength(0);
    expect(host.querySelector('.sg-canvas-empty')).toBeNull();

    // A card opens its session as the Spatial Grid did: one large panel over the grid, not a canvas window
    await openFromGrid('Fix auth');
    const panel = expanded()!;
    expect(panel).not.toBeNull();
    expect(panel.getAttribute('role')).toBe('dialog');
    expect(host.querySelectorAll('.sg-window')).toHaveLength(0);
    expect(terminalIds()).toEqual(['sess-1']);
    expect(gridCards()).toHaveLength(2);
    expect(panel.textContent).toContain('Fix auth');
    expect(panel.querySelector('button[aria-label="Changes for Fix auth"]')).not.toBeNull();
    expect(panel.querySelector('button[aria-label="Close (Esc)"]')).not.toBeNull();

    // Esc in the terminal stays the agent's; elsewhere it shrinks the panel back to its card
    await act(async () =>
      panel.querySelector('[data-testid="terminal-pane"]')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })),
    );
    expect(expanded()).not.toBeNull();
    await act(async () => document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
    await settle(320);
    expect(expanded()).toBeNull();
    expect(terminalIds()).toEqual([]);

    // The card is the only way in from the grid: no open-in-window button, on the card or the panel
    expect(host.querySelector('.sg-canvas-base .sg-grid-card button[aria-label^="Open "]')).toBeNull();
    await openFromGrid('Fix auth');
    expect(expanded()!.querySelector('button[aria-label$="as a window"]')).toBeNull();
    await clickButton('.sg-expand button[aria-label="Close (Esc)"]');
    await settle(320);

    // A session that has a window (one a start, resume or the Supervisor opened) is focused there instead of a second view
    await openSessionWindow('sess-1');
    expect(terminalIds()).toEqual(['sess-1']);
    const win = windowOf(host.querySelector('[data-testid="terminal-pane"][data-session-id="sess-1"]'))!;
    expect(win.getAttribute('data-window-kind')).toBe('session');
    await openFromGrid('Fix auth');
    expect(expanded()).toBeNull();
    expect(win.classList.contains('focused')).toBe(true);
  });

  it('opens an agent from the Control Panel Sessions list as its card panel, never as a window', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();

    await openPalette();
    await chooseFromPalette('Add tests');
    expect(palette()).toBeNull();
    const panel = expanded()!;
    expect(panel).not.toBeNull();
    expect(panel.textContent).toContain('Add tests');
    expect(terminalIds()).toEqual(['sess-2']);
    expect(host.querySelectorAll('.sg-window')).toHaveLength(0);

    // Another agent from the list takes the panel over; still no window
    await openPalette();
    await chooseFromPalette('Fix auth');
    expect(expanded()!.textContent).toContain('Fix auth');
    expect(terminalIds()).toEqual(['sess-1']);
    expect(host.querySelectorAll('.sg-window')).toHaveLength(0);
  });

  it('Control Panel lists sessions, panels and workspace views and opens views as canvas windows', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    await openSessionWindow('sess-1');

    await openPalette();
    const dialog = palette();
    expect(dialog).not.toBeNull();
    const text = paletteText();
    expect(text).toContain('Fix auth');
    expect(text).toContain('Add tests');
    expect(text).toContain('New Claude Code');
    expect(text).toContain('Changes (Git diff)');
    expect(text).toContain('Memory & Agent Documents');
    expect(text).toContain('Profile & Usage');
    expect(text).toContain('Past Sessions (Session Inspector)');
    expect(text).toContain('Integrations (Slack)');
    expect(text).toContain('Reports');
    expect(text).toContain('Bulletin Board (Notes)');
    expect(text).toContain('Work');
    expect(text).toContain('All Session Stats');
    expect(text).toContain('Open Supervisor');
    expect(text).toContain('Settings…');
    expect(text).not.toContain('Hide Sidebar');
    expect(text).not.toContain('Show Sidebar');
    // The grid is the base surface, no view to open: the name stands only where the plugin is turned off
    expect(text.replace('Turn off Spatial Grid Mode', '')).not.toContain('Spatial Grid');

    await chooseFromPalette('Changes (Git diff)');
    expect(palette()).toBeNull();
    const changesWindow = windowOf(host.querySelector('[data-testid="changes-pane"]'));
    expect(changesWindow).not.toBeNull();
    expect(changesWindow!.getAttribute('data-window-kind')).toBe('view');
    expect(changesWindow!.textContent).toContain('Changes');
    expect(changesWindow!.classList.contains('focused')).toBe(true);
    expect(windowIds()).toHaveLength(2);
    expect(changesWindow!.querySelector('[data-testid="changes-pane"]')?.getAttribute('data-session-id')).toBe('sess-1');

    // Opening the same view again focuses the existing window instead of duplicating it
    await openPalette();
    await chooseFromPalette('Changes (Git diff)');
    expect(windowIds()).toHaveLength(2);

    await openPalette();
    await chooseFromPalette('All Session Stats');
    const statsWindow = windowOf(host.querySelector('[data-testid="all-stats-view"]'));
    expect(statsWindow).not.toBeNull();
    expect(statsWindow!.getAttribute('data-window-kind')).toBe('view');
    expect(statsWindow!.classList.contains('focused')).toBe(true);
    expect(windowIds()).toHaveLength(3);
  });

  it('keeps the Control Panel dialog top-anchored with auto height so WebKit does not collapse it', () => {
    // The dialog is a fixed popover in the top layer. WebKit collapses a
    // fixed popover with inset: 0 + height: fit-content and a flex-column
    // child to border height (a 4px strip), so the palette must not rely on
    // that combination. Verified in WKWebView: dialog height 558px with items
    // visible and clickable.
    const css = readFileSync(`${process.cwd()}/plugins/spatial-grid/spatial-grid.css`, 'utf8');
    const rule = css.match(/\.sg-palette\s*\{([^}]*)\}/)?.[1] ?? '';
    expect(rule).not.toBe('');
    const declarations = Object.fromEntries(
      rule
        .split(';')
        .map((line) => line.split(':'))
        .filter(([prop, value]) => prop?.trim() && value?.trim())
        .map(([prop, ...rest]) => [prop.trim(), rest.join(':').trim()]),
    );
    expect(declarations.position).toBe('fixed');
    expect(declarations.top).toBe('14vh');
    expect(declarations.bottom).toBe('auto');
    expect(declarations.height).toBe('auto');
    expect(declarations.inset).toBeUndefined();
  });

  describe('with no agent running', () => {
    const past = (over: Partial<PastSession> = {}): PastSession => ({
      agent: 'claude',
      id: 'conv-1',
      cwd: '/Users/dev/app',
      modified: Date.now() - 3_600_000,
      title: 'Old task',
      ...over,
    });
    const card = () => host.querySelector<HTMLElement>('.sg-canvas-empty .sg-empty-card');
    const main = () => card()!.querySelector<HTMLButtonElement>('.sg-primary-btn')!;
    const folder = () => card()!.querySelector<HTMLSelectElement>('select[aria-label="Folder"]')!;
    const chooseFolder = async (value: string) => {
      await act(async () => {
        folder().value = value;
        folder().dispatchEvent(new Event('change', { bubbles: true }));
      });
      await flush();
    };
    const show = async (pinned: string[], sessions: PastSession[] = []) => {
      localStorage.setItem('spatial-grid.pinned-folders', JSON.stringify(pinned));
      vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '1', sessions: [] });
      vi.mocked(harnessApi.resumable).mockResolvedValue(sessions);
      vi.mocked(harnessApi.spawn).mockResolvedValue(makeSession({ id: 'sess-new', cwd: '/Users/dev/app' }));
      pluginRegistry.setEnabled(plugin.id, true);
      await act(async () => root.render(<GridWorkspace titleBar="native" />));
      await flush();
    };

    it('starts the usual agent in the usual folder with one click, from the button that has the focus', async () => {
      await show(['/Users/dev/app', '/Users/dev/site'], [past({ agent: 'codex', cwd: '/Users/dev/site/web' }), past({ id: 'conv-2' })]);
      expect(folder().value).toBe('/Users/dev/site');
      expect(main().textContent).toBe('Start Codex');
      expect(document.activeElement).toBe(main());

      await act(async () => main().click());
      await flush();
      expect(harnessApi.spawn).toHaveBeenCalledWith('codex', '/Users/dev/site', 120, 32, undefined);
      // It opens as its card does: the panel over the grid, no window
      expect(host.querySelectorAll('.sg-window')).toHaveLength(0);
      expect(expanded()?.querySelector('[data-testid="terminal-pane"]')?.getAttribute('data-session-id')).toBe('sess-new');
    });

    it.each([
      ['Codex', 'codex'],
      ['Terminal', 'shell'],
    ])('starts %s from the menu of the other agents', async (label, id) => {
      await show(['/Users/dev/app']);
      expect(main().textContent).toBe('Start Claude Code');
      await clickButton('button[aria-label="Start another agent"]');
      const items = [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')];
      expect(items.map((i) => i.textContent)).toEqual(['Codex', 'Terminal']);
      await act(async () => items.find((i) => i.textContent === label)!.click());
      await flush();
      expect(harnessApi.spawn).toHaveBeenCalledWith(id, '/Users/dev/app', 120, 32, undefined);
    });

    it('has no menu of other agents when there is only one to start', async () => {
      vi.mocked(harnessApi.status).mockResolvedValue({ ...makeStatus(), profiles: makeStatus().profiles.slice(0, 1) });
      await show(['/Users/dev/app']);
      expect(main().textContent).toBe('Start Claude Code');
      expect(host.querySelector('button[aria-label="Start another agent"]')).toBeNull();
    });

    const others = async () => {
      await clickButton('button[aria-label="Start another agent"]');
      return [...host.querySelectorAll('[role="menuitem"]')].map((i) => i.textContent);
    };

    it('offers only installed agents, and the terminal', async () => {
      vi.mocked(harnessApi.installedAgents).mockResolvedValue(['codex']);
      await show(['/Users/dev/app'], [past({ title: 'Of Claude' }), past({ id: 'c2', agent: 'codex', title: 'Of Codex' })]);
      expect(main().textContent).toBe('Start Codex');
      expect([...card()!.querySelectorAll('.sg-empty-past-row strong')].map((t) => t.textContent)).toEqual(['Of Codex']);
      expect(await others()).toEqual(['Terminal']);
      await act(async () => main().click());
      expect(harnessApi.spawn).toHaveBeenCalledWith('codex', '/Users/dev/app', 120, 32, undefined);
    });

    it.each([
      ['no answer', () => Promise.resolve(null)],
      ['a failure', () => Promise.reject(new Error('no shell'))],
    ])('offers every agent after %s to which ones are installed', async (_, answer) => {
      vi.mocked(harnessApi.installedAgents).mockImplementation(answer);
      await show(['/Users/dev/app']);
      expect(main().textContent).toBe('Start Claude Code');
      expect(await others()).toEqual(['Codex', 'Terminal']);
    });

    it('starts nothing until it knows which agents are installed, then gives the button the focus', async () => {
      let answer!: (ids: string[]) => void;
      vi.mocked(harnessApi.installedAgents).mockReturnValue(new Promise((resolve) => (answer = resolve)));
      await show(['/Users/dev/app'], [past({ agent: 'codex' })]);
      expect(main().textContent).toBe('Looking for agents…');
      const buttons = [...card()!.querySelectorAll<HTMLButtonElement>('button')];
      expect(buttons.filter((b) => !b.disabled).map((b) => b.textContent)).toEqual(['All past sessions']);
      await act(async () => answer(['codex']));
      await flush();
      expect(main().textContent).toBe('Start Codex');
      expect(main().disabled).toBe(false);
      expect(document.activeElement).toBe(main());
    });

    it('starts a terminal and says where to get an agent when none is installed, until Settings found one', async () => {
      vi.mocked(harnessApi.installedAgents).mockResolvedValue([]);
      await show(['/Users/dev/app']);
      expect(main().textContent).toBe('Start Terminal');
      expect(main().disabled).toBe(false);
      expect(card()!.textContent).toContain('No agent was found on your PATH');
      expect(host.querySelector('button[aria-label="Start another agent"]')).toBeNull();

      vi.mocked(harnessApi.installedAgents).mockResolvedValue(['codex']);
      await act(async () => useStore.getState().setSettingsOpen(true));
      await act(async () => useStore.getState().setSettingsOpen(false));
      await flush();
      expect(main().textContent).toBe('Start Codex');
      expect(card()!.textContent).not.toContain('No agent was found');
    });

    it('starts an agent rather than a terminal program that is listed before it', async () => {
      const list = [['shell', 'terminal'], ['pi', 'terminal'], ['opencode', 'agent']];
      vi.mocked(harnessApi.status).mockResolvedValue({
        ...makeStatus(),
        profiles: list.map(([id]) => ({ id, label: id, command: id })),
        agents: list.map(([id, kind]) => ({ id, kind })),
      } as unknown as HarnessStatus);
      vi.mocked(harnessApi.installedAgents).mockResolvedValue(['pi', 'opencode']);
      await show(['/Users/dev/app']);
      expect(main().textContent).toBe('Start opencode');
    });

    it('starts in another folder chosen from the list', async () => {
      await show(['/Users/dev/app', '/Users/dev/site']);
      expect(folder().value).toBe('/Users/dev/app');
      await chooseFolder('/Users/dev/site');
      await act(async () => main().click());
      expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/Users/dev/site', 120, 32, undefined);
    });

    it('adds a folder from the list and starts there', async () => {
      await show(['/Users/dev/app'], [past()]);
      vi.mocked(pickDirectory).mockResolvedValue('/Users/dev/new');
      await chooseFolder([...folder().options].find((o) => o.textContent === 'Choose another folder…')!.value);
      expect(folder().value).toBe('/Users/dev/new');
      expect(JSON.parse(localStorage.getItem('spatial-grid.pinned-folders')!)).toEqual(['/Users/dev/new', '/Users/dev/app']);
      await act(async () => main().click());
      expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/Users/dev/new', 120, 32, undefined);
    });

    it('does not default to or offer a pending folder in the empty grid or Control Panel', async () => {
      const pending = past({ cwd: '/pending', title: 'Checking', agent: 'codex', folderPending: true });
      const ready = past({ id: 'ready', cwd: '/ready', title: 'Available' });
      expect(usualFolder([], [pending], '/fallback')).toBe('/fallback');
      await show([], [pending, ready]);
      expect(folder().value).toBe('/ready');
      expect([...folder().options].map(option => option.value)).not.toContain('/pending');
      expect(card()!.textContent).toContain('Available');
      expect(card()!.textContent).not.toContain('Checking');
      await openPalette();
      expect(paletteText()).toContain('Resume: Available');
      expect(paletteText()).not.toContain('Resume: Checking');
    });

    it('resumes one of the last three past sessions that still have their folder', async () => {
      await show(['/Users/dev/app'], [past({ id: 'lost', title: 'Lost', gone: true }), past(), past({ id: 'c2' }), past({ id: 'c3' }), past({ id: 'c4' })]);
      const rows = [...card()!.querySelectorAll<HTMLButtonElement>('.sg-empty-past-row')];
      expect(rows).toHaveLength(3);
      expect(rows[0].getAttribute('aria-label')).toBe('Resume Old task, ~/app, 1 h ago');
      await act(async () => rows[0].click());
      expect(harnessApi.spawn).toHaveBeenCalledWith('', '/Users/dev/app', 120, 32, 'conv-1');
    });

    it('opens all past sessions', async () => {
      await show(['/Users/dev/app'], [past()]);
      await clickButton('.sg-empty-link');
      expect(host.querySelector('.sg-window [data-testid="journal-view"]')).not.toBeNull();
    });

    it('leaves the Control Panel, New session and Settings to the top bar and their keys', async () => {
      await show(['/Users/dev/app']);
      expect(card()!.textContent).not.toContain('Settings');
      expect(host.querySelector('.sg-topbar button[aria-label="Control panel"]')).not.toBeNull();
      await openPalette();
      expect(paletteText()).toContain('New Claude Code');
      await act(async () => document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
      expect(palette()).toBeNull();

      const mac = PLATFORM === 'macos';
      await act(async () =>
        document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 't', metaKey: mac, ctrlKey: !mac, bubbles: true })),
      );
      await flush();
      expect(paletteText()).toContain('Start Claude Code in');

      await clickButton('.sg-topbar button[aria-label="Settings"]');
      expect(useStore.getState().settingsOpen).toBe(true);
      useStore.getState().setSettingsOpen(false);
    });

    it('takes no second start while one is in progress, and gives the button back when it fails', async () => {
      await show(['/Users/dev/app'], [past()]);
      let fail!: (e: Error) => void;
      vi.mocked(harnessApi.spawn).mockReturnValue(new Promise((_, reject) => (fail = reject)));
      await act(async () => main().click());
      expect(main().textContent).toBe('Starting…');
      expect(folder().disabled).toBe(true);
      const buttons = [...card()!.querySelectorAll<HTMLButtonElement>('button')];
      expect(buttons.filter((b) => !b.disabled).map((b) => b.textContent)).toEqual(['All past sessions']);

      await act(async () => fail(new Error('no such command')));
      await flush();
      expect(main().textContent).toBe('Start Claude Code');
      expect(main().disabled).toBe(false);
      expect(host.querySelector('[role="alert"]')?.textContent).toContain('no such command');

      // The next action starts clean, also when the choice is cancelled
      vi.mocked(pickDirectory).mockResolvedValue(null);
      await chooseFolder([...folder().options].find((o) => o.textContent === 'Choose another folder…')!.value);
      expect(pickDirectory).toHaveBeenCalled();
      expect(host.querySelector('[role="alert"]')).toBeNull();
    });

    it('asks only for a folder on the first run, once it knows that it is one', async () => {
      let answer!: (list: PastSession[]) => void;
      vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '1', sessions: [] });
      vi.mocked(harnessApi.resumable).mockReturnValue(new Promise((resolve) => (answer = resolve)));
      pluginRegistry.setEnabled(plugin.id, true);
      await act(async () => root.render(<GridWorkspace titleBar="native" />));
      await flush();
      expect(card()).toBeNull();
      await act(async () => answer([]));
      await flush();
      expect(card()!.querySelector('h2')?.textContent).toBe('No project folder yet');
      expect([...card()!.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Choose folder…']);

      vi.mocked(pickDirectory).mockResolvedValue('/Users/dev/app');
      await act(async () => main().click());
      await flush();
      expect(folder().value).toBe('/Users/dev/app');
      expect(main().textContent).toBe('Start Claude Code');
    });

    it('asks only for the background service before it is allowed, and never gives that button the focus itself', async () => {
      vi.mocked(harnessApi.status).mockRejectedValue(new Error('Background processes are not allowed'));
      await show(['/Users/dev/app']);
      expect(card()!.querySelector('h2')?.textContent).toBe('Allow the background service');
      expect([...card()!.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Allow background service']);
      expect(document.activeElement).not.toBe(main());
      // Said once: not also in the notice strip
      expect(host.querySelector('.sg-consent')).toBeNull();

      vi.mocked(harnessApi.allowBackground).mockRejectedValueOnce(new Error('launchd said no'));
      await act(async () => main().click());
      expect(host.textContent).toContain('launchd said no');

      vi.mocked(harnessApi.allowBackground).mockResolvedValue(true);
      vi.mocked(harnessApi.status).mockResolvedValue(makeStatus());
      vi.mocked(harnessApi.resumable).mockResolvedValue([past({ agent: 'codex' })]);
      await act(async () => main().click());
      await flush();
      expect(harnessApi.allowBackground).toHaveBeenCalledTimes(2);
      expect(host.textContent).not.toContain('launchd said no');
      expect(main().textContent).toBe('Start Codex');
    });

    it('gives the button back when an agent ends, though the status could not be read when the window opened', async () => {
      vi.mocked(harnessApi.status).mockRejectedValueOnce(new Error('no answer'));
      await show(['/Users/dev/app'], [past()]);
      expect(host.querySelector('[role="alert"]')?.textContent).toContain('no answer');
      const running = { stamp: '2', sessions: [makeSession({ id: 'sess-new', cwd: '/Users/dev/app' })] };
      vi.mocked(harnessApi.listSince).mockResolvedValue(running);
      await act(async () => main().click());
      await settle(300);
      expect(card()).toBeNull();
      vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '3', sessions: [] });
      await settle(300);
      expect(main().textContent).toBe('Start Claude Code');
      expect([...card()!.querySelectorAll<HTMLButtonElement>('button')].filter((b) => b.disabled)).toEqual([]);
    });

    it('stays while an agent starts, though neither the status nor the session list could be read', async () => {
      localStorage.setItem('spatial-grid.pinned-folders', JSON.stringify(['/Users/dev/app']));
      vi.mocked(harnessApi.status).mockRejectedValue(new Error('no answer'));
      vi.mocked(harnessApi.listSince).mockReturnValue(new Promise(() => {}));
      vi.mocked(harnessApi.spawn).mockReturnValue(new Promise(() => {}));
      pluginRegistry.setEnabled(plugin.id, true);
      await act(async () => root.render(<GridWorkspace titleBar="native" />));
      await flush();
      await act(async () => main().click());
      expect(card()).not.toBeNull();
      expect(main().textContent).toBe('Starting…');
    });

    it('starts from what ran last when the last agent ends', async () => {
      await show(['/Users/dev/app', '/Users/dev/site']);
      vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '2', sessions: [makeSession({ cwd: '/Users/dev/site' })] });
      await settle(300);
      expect(card()).toBeNull();
      vi.mocked(harnessApi.resumable).mockResolvedValue([past({ agent: 'codex', cwd: '/Users/dev/site' })]);
      vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '3', sessions: [] });
      await settle(300);
      expect(folder().value).toBe('/Users/dev/site');
      expect(main().textContent).toBe('Start Codex');
    });

    it('works out the usual folder and agent from the pinned folders and past sessions', () => {
      const site = past({ agent: 'codex', cwd: '/w/site/web' });
      const elsewhere = past({ agent: 'qwen', cwd: '/tmp/x' });
      expect(usualFolder(['/w/app', '/w/site'], [elsewhere, site], '/home')).toBe('/w/site');
      expect(usualFolder(['/w', '/w/site'], [site], '/home')).toBe('/w/site');
      expect(usualFolder(['/w/app'], [elsewhere], '/home')).toBe('/w/app');
      expect(usualFolder([], [past({ gone: true }), elsewhere], '/home')).toBe('/tmp/x');
      expect(usualFolder([], [], '/home')).toBe('/home');

      const profiles = [{ id: 'shell' }, { id: 'claude' }, { id: 'codex' }];
      expect(usualAgent(profiles, [past({ cwd: '/w/app' }), site], '/w/site').id).toBe('codex');
      expect(usualAgent(profiles, [elsewhere, site], '/w/app').id).toBe('codex');
      expect(usualAgent(profiles, [elsewhere], '/w/app').id).toBe('claude');
      expect(usualAgent([{ id: 'shell' }], [site], '/w/site').id).toBe('shell');
    });
  });

  it('shows Changes, Memory & Documents and Profile beside the terminal inside the agent panel', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    await openFromGrid('Fix auth');

    for (const [button, pane] of [
      ['Changes for Fix auth', 'changes-pane'],
      ['Documents for Fix auth', 'documents-pane'],
      ['Profile for Fix auth', 'profile-pane'],
    ] as const) {
      await clickButton(`.sg-expand button[aria-label="${button}"]`);
      const panel = expanded()!;
      expect(panel).not.toBeNull();
      expect(panel.classList.contains('with-side')).toBe(true);
      // Beside the agent's own terminal, in the panel: no canvas window, the terminal stays
      expect(panel.querySelector(`.sg-expand-side [data-testid="${pane}"]`)).not.toBeNull();
      expect(panel.querySelectorAll('.sg-expand-side > *')).toHaveLength(1);
      expect(panel.querySelector('.sg-expand-main [data-testid="terminal-pane"]')?.getAttribute('data-session-id')).toBe('sess-1');
      expect(panel.querySelector(`button[aria-label="${button}"]`)?.getAttribute('aria-pressed')).toBe('true');
      expect(host.querySelectorAll('.sg-window')).toHaveLength(0);
    }

    // The same button again hides it
    await clickButton('.sg-expand button[aria-label="Profile for Fix auth"]');
    expect(expanded()!.querySelector('.sg-expand-side')).toBeNull();
    expect(expanded()!.classList.contains('with-side')).toBe(false);

    // Another agent's panel starts without the view
    await clickButton('.sg-expand button[aria-label="Changes for Fix auth"]');
    await clickButton('.sg-expand button[aria-label="Close (Esc)"]');
    await settle(320);
    await openFromGrid('Add tests');
    expect(expanded()!.querySelector('.sg-expand-side')).toBeNull();
  });

  it('opens session panels from the window toolbar and closes windows back to the grid', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    await openSessionWindow('sess-1');

    await clickButton('button[aria-label="Documents for Fix auth"]');
    expect(host.querySelector('[data-testid="documents-pane"]')?.textContent).toBe('/Users/dev/project-a');

    await clickButton('button[aria-label="Profile for Fix auth"]');
    expect(host.querySelector('[data-testid="profile-pane"]')?.textContent).toBe('sess-1');

    await clickButton('button[aria-label="Changes for Fix auth"]');
    expect(windowIds()).toHaveLength(4);
    expect(host.querySelector('[data-testid="changes-pane"]')).not.toBeNull();

    const profileWindow = windowOf(host.querySelector('[data-testid="profile-pane"]'))!;
    const closeProfile = profileWindow.querySelector<HTMLButtonElement>('button[aria-label^="Close "]:not([aria-label^="Close session"])')!;
    await act(async () => closeProfile.click());
    await flush();
    expect(host.querySelector('[data-testid="profile-pane"]')).toBeNull();
    expect(windowIds()).toHaveLength(3);

    // Closing every window leaves the grid, with every running agent still on it
    for (const win of [...host.querySelectorAll<HTMLElement>('.sg-window')]) {
      await act(async () => win.querySelector<HTMLButtonElement>('button[aria-label^="Close "]:not([aria-label^="Close session"])')!.click());
      await flush();
    }
    expect(windowIds()).toHaveLength(0);
    expect(gridCards()).toHaveLength(2);
    expect(host.querySelector('.sg-canvas-world .sg-agent-card')).toBeNull();
  });

  it('mounts after the reader and journal providers so host panels like Memory & Documents have their context', () => {
    pluginRegistry.setEnabled(plugin.id, true);
    const wrapper = pluginRegistry.getAppWrappers().find((w) => w.id === 'spatial-grid');
    expect(wrapper?.order).toBeGreaterThan(20); // reader: 10, journal: 20 (Workbench: first order is outermost)
  });

  it('"need you" opens the asking agent as the card panel over the grid, never as a window', async () => {
    const asking = makeSession({ id: 'sess-1', profile: 'claude', label: 'Claude Code', name: 'Fix auth', state: 'idle' });
    (asking.harness as { attention?: unknown }).attention = { kind: 'permission', text: 'Allow npm test?', since: 1_700_000_000_000 };
    vi.mocked(harnessApi.listSince).mockResolvedValue({
      stamp: '1',
      sessions: [
        asking,
        makeSession({ id: 'sess-2', cwd: '/Users/dev/project-b', profile: 'codex', label: 'Codex', name: 'Add tests', state: 'idle' }),
      ],
    });
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();

    const button = host.querySelector<HTMLButtonElement>('.sg-attention-btn')!;
    expect(button.textContent).toContain('1 needs you');
    await clickButton('.sg-attention-btn');

    const panel = expanded()!;
    expect(panel).not.toBeNull();
    expect(panel.textContent).toContain('Fix auth');
    expect(terminalIds()).toEqual(['sess-1']);
    expect(host.querySelectorAll('.sg-window')).toHaveLength(0);
    // Opened is not answered: the live prompt keeps it in "need you", and nothing was acknowledged
    expect(harnessApi.ack).not.toHaveBeenCalled();
    expect(host.querySelector('.sg-attention-btn')?.textContent).toContain('1 needs you');
    expect(panel.querySelector('button[aria-label="Mark seen"]')).toBeNull();

    // A second press while it is open stays on the one asking agent, still as the panel
    await clickButton('.sg-attention-btn');
    expect(expanded()).not.toBeNull();
    expect(terminalIds()).toEqual(['sess-1']);
    expect(host.querySelectorAll('.sg-window')).toHaveLength(0);
  });

  it('opening an agent takes only a notification as seen', async () => {
    const told = makeSession({ id: 'sess-1', profile: 'claude', label: 'Claude Code', name: 'Fix auth', state: 'idle' });
    (told.harness as { attention?: unknown }).attention = { kind: 'notification', text: 'Turn ended', since: 5 };
    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '1', sessions: [told] });
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    expect(host.querySelector('.sg-attention-btn')).toBeNull();
    await openFromGrid('Fix auth');
    expect(harnessApi.ack).toHaveBeenCalledWith('sess-1', 5);
  });

  it('an ended session with an open ask stays in "need you" until Mark seen in its panel', async () => {
    const ended = makeSession({ id: 'sess-9', profile: 'claude', label: 'Claude Code', name: 'Gone', state: 'idle' });
    Object.assign(ended, { exit: { code: 0, signal: null, at: 2 } });
    (ended.harness as { attention?: unknown }).attention = { kind: 'assessment', report: 'needs_human', text: 'Pick one', since: 42 };
    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '1', sessions: [ended] });
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();

    await clickButton('.sg-attention-btn');
    expect(expanded()).not.toBeNull();
    expect(host.querySelectorAll('.sg-window')).toHaveLength(0);
    expect(harnessApi.ack).not.toHaveBeenCalled();
    await clickButton('.sg-expand button[aria-label="Mark seen"]');
    expect(harnessApi.ack).toHaveBeenCalledTimes(1);
    expect(harnessApi.ack).toHaveBeenCalledWith('sess-9', 42);
  });

  it('shows no "need you" for agent messages, done reports or a need the agent moved on from', async () => {
    const messaged = makeSession({ id: 'sess-1', profile: 'claude', label: 'Claude Code', name: 'Fix auth', state: 'idle' });
    Object.assign(messaged, { unread: 3, openTasks: 1 });
    const done = makeSession({ id: 'sess-2', cwd: '/Users/dev/project-b', profile: 'codex', label: 'Codex', name: 'Add tests', state: 'idle' });
    (done.harness as { attention?: unknown }).attention = { kind: 'notification', report: 'done', text: 'Merged', since: 1 };
    const movedOn = makeSession({ id: 'sess-3', name: 'Docs', state: 'working' });
    (movedOn.harness as { attention?: unknown }).attention = { kind: 'assessment', report: 'needs_human', text: 'Pick one', since: 1 };
    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '1', sessions: [messaged, done, movedOn] });
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    expect(gridCards()).toHaveLength(3);
    expect(host.querySelector('.sg-attention-btn')).toBeNull();
  });

  describe('closing a session, with an undo (MCR-686)', () => {
    const FRAME_MS = 16;
    beforeEach(() => {
      vi.useFakeTimers();
      vi.mocked(harnessApi.signal).mockResolvedValue(undefined);
      vi.mocked(harnessApi.forget).mockResolvedValue(null);
    });
    afterEach(async () => {
      await act(async () => void toast.dismiss());
      await tick(1000);
      vi.useRealTimers();
    });
    // A frame at a time, as a window draws: one long `act` would draw only its end, and the toasts would
    // skip the render in which they say that they were dismissed
    const tick = async (ms: number) => {
      for (let left = ms; left > 0; left -= FRAME_MS) {
        await settle(Math.min(left, FRAME_MS));
      }
    };
    const toasts = () => [...host.querySelectorAll<HTMLElement>('[data-sonner-toast]:not([data-removed="true"])')];
    const toastSaying = (text: string) => toasts().find((el) => el.textContent?.includes(text))!;
    const press = async (title: string, label: string) => {
      const button = [...toastSaying(title).querySelectorAll('button')].find((b) => b.textContent === label)!;
      await act(async () => button.click());
      await tick(500);
    };
    const close = async (name: string) => {
      await clickButton(`.sg-card-close[aria-label="Close session ${name}"]`);
      await tick(100);
    };
    const ids = () => gridCards().map((c) => c.dataset.sessionId);

    it('takes the card away at once, and hangs the session up only when the time to undo is over', async () => {
      await showGrid();
      await close('Add tests');
      expect(ids()).toEqual(['sess-1']);
      expect(toastSaying('Closed Add tests').textContent).toContain('Undo');
      expect(toastSaying('Closed Add tests').querySelector('[data-description]')).toBeNull();
      await tick(5000);
      expect(harnessApi.signal).not.toHaveBeenCalled();
      await tick(1500);
      expect(harnessApi.signal).toHaveBeenCalledTimes(1);
      expect(harnessApi.signal).toHaveBeenCalledWith('sess-2', 'HUP');
      // It ended: it is forgotten, with the worktree check of a close
      listed('2', [makeSession(), ended('sess-2')]);
      await tick(1000);
      expect(harnessApi.forget).toHaveBeenCalledWith('sess-2', true);
      expect(ids()).toEqual(['sess-1']);
    });

    it('says what is at stake and gives that longer', async () => {
      await showGrid();
      await close('Fix auth');
      expect(toastSaying('Closed Fix auth').querySelector('[data-description]')!.textContent).toBe('It is working.');
      await tick(8000);
      expect(harnessApi.signal).not.toHaveBeenCalled();
      await tick(2500);
      expect(harnessApi.signal).toHaveBeenCalledWith('sess-1', 'HUP');
    });

    it('undo sends nothing and brings back the card in its place, its window and the panel', async () => {
      await showGrid();
      const place = cardOf('sess-2').getAttribute('style');
      await openSessionWindow('sess-2');
      const windows = windowIds();
      await clickButton('.sg-window button[aria-label="Close session Add tests"]');
      await tick(100);
      expect(windowIds()).toEqual([]);
      expect(ids()).toEqual(['sess-1']);
      await press('Closed Add tests', 'Undo');
      expect(windowIds()).toEqual(windows);
      expect(cardOf('sess-2').getAttribute('style')).toBe(place);

      await openFromGrid('Fix auth');
      await clickButton('.sg-expand button[aria-label="Close session Fix auth"]');
      await tick(100);
      expect(expanded()).toBeNull();
      await press('Closed Fix auth', 'Undo');
      expect(expanded()!.getAttribute('aria-label')).toBe('Fix auth');
      await tick(20_000);
      expect(harnessApi.signal).not.toHaveBeenCalled();
    });

    it('ends nothing when the grid goes away, and the session and its window are there again', async () => {
      await showGrid();
      await openSessionWindow('sess-2');
      await clickButton('.sg-window button[aria-label="Close session Add tests"]');
      await tick(100);
      await act(async () => root.unmount());
      await tick(20_000);
      expect(harnessApi.signal).not.toHaveBeenCalled();
      root = createRoot(host);
      await showGrid();
      await tick(500);
      expect(ids()).toContain('sess-2');
      expect(windowIds()).toHaveLength(1);
      expect(toasts()).toEqual([]);
    });

    it('ends it when the person puts the toast away', async () => {
      await showGrid();
      await close('Add tests');
      await act(async () => void toast.dismiss());
      await tick(500);
      expect(harnessApi.signal).toHaveBeenCalledWith('sess-2', 'HUP');
      expect(harnessApi.signal).toHaveBeenCalledTimes(1);
    });

    it('keeps a toast and an undo for each, also from the Control Panel, and counts neither as needing you', async () => {
      const asking = makeSession();
      Object.assign(asking.harness!, { attention: { kind: 'permission', since: 1, text: 'Run it?' } });
      listed('1', [asking, idle2()]);
      await showGrid();
      expect(host.querySelector('.sg-attention-btn')).not.toBeNull();
      await openPalette();
      await chooseFromPalette('Close session Fix auth');
      await tick(100);
      expect(host.querySelector('.sg-attention-btn')).toBeNull();
      await close('Add tests');
      expect(toasts()).toHaveLength(2);
      await press('Closed Fix auth', 'Undo');
      expect(ids()).toEqual(['sess-1']);
      expect(host.querySelector('.sg-attention-btn')).not.toBeNull();
      await tick(12_000);
      expect(harnessApi.signal).toHaveBeenCalledTimes(1);
      expect(harnessApi.signal).toHaveBeenCalledWith('sess-2', 'HUP');
    });

    it('brings the card back when the service refuses to forget it, with one thing to do', async () => {
      vi.mocked(harnessApi.forget).mockRejectedValue("Mark the session's report as seen before forgetting it");
      await showGrid();
      await close('Add tests');
      await tick(6500);
      listed('2', [makeSession(), ended('sess-2')]);
      await tick(1000);
      await tick(500);
      expect(ids()).toContain('sess-2');
      expect(toastSaying('Add tests was not closed').textContent).toContain('a report you have not seen');
      vi.mocked(harnessApi.forget).mockResolvedValue(null);
      await press('Add tests was not closed', 'Mark as seen and close');
      expect(harnessApi.ack).toHaveBeenCalledWith('sess-2', undefined);
      expect(ids()).toEqual(['sess-1']);
      expect(toasts()).toEqual([]);
    });

    it('brings the card back when the hangup is ignored, and can force it', async () => {
      await showGrid();
      await close('Add tests');
      await tick(6500);
      expect(ids()).toEqual(['sess-1']);
      await tick(8500);
      expect(ids()).toContain('sess-2');
      await tick(60_000);
      await press('Add tests is still running', 'Force close');
      expect(harnessApi.signal).toHaveBeenLastCalledWith('sess-2', 'KILL');
      expect(ids()).toEqual(['sess-1']);
      // The toast that offered it is gone, and the close goes on to its end
      listed('2', [makeSession(), ended('sess-2')]);
      await tick(1000);
      expect(harnessApi.forget).toHaveBeenCalledWith('sess-2', true);
    });

    it('does not end the Supervisor that was opened again while its close could be undone', async () => {
      vi.mocked(harnessApi.supervisor).mockResolvedValue(idle2());
      await showGrid();
      await close('Add tests');
      await openPalette();
      await chooseFromPalette('Open Supervisor');
      await tick(500);
      expect(expanded()!.getAttribute('aria-label')).toBe('Add tests');
      expect(toasts()).toEqual([]);
      await tick(12_000);
      expect(harnessApi.signal).not.toHaveBeenCalled();
      expect(ids()).toEqual(['sess-1', 'sess-2']);
    });

    it('keeps why a session could not be closed when the next status read works', async () => {
      vi.mocked(harnessApi.signal).mockRejectedValue(new Error('no such process'));
      vi.mocked(harnessApi.list).mockResolvedValue([makeSession(), idle2()]);
      await showGrid();
      await close('Add tests');
      const reads = vi.mocked(harnessApi.status).mock.calls.length;
      await tick(6500);
      await tick(500);
      expect(vi.mocked(harnessApi.status).mock.calls.length).toBeGreaterThan(reads);
      expect(ids()).toContain('sess-2');
      expect(toastSaying('Add tests was not closed').textContent).toContain('no such process');
    });

    it('tells of a kept worktree in a plain toast', async () => {
      vi.mocked(harnessApi.forget).mockResolvedValue({ worktree: { status: 'kept', path: '/w', reason: 'it has changes' } } as never);
      await showGrid();
      await close('Add tests');
      await tick(6500);
      listed('2', [makeSession(), ended('sess-2')]);
      await tick(1000);
      await tick(500);
      expect(toastSaying('Its worktree /w is kept: it has changes').querySelector('button')).toBeNull();
    });
  });

  it('stands the Supervisor alone, without a frame, though its folder was kept as collapsed (MCR-686)', async () => {
    const sup = makeSession({ id: 'sup', cwd: '/Users/dev/app', name: 'Supervisor', state: 'idle' });
    sup.meta.role = 'supervisor';
    const terminal = makeSession({ id: 'term', cwd: '/Users/dev/app', profile: 'shell', name: 'zsh' });
    delete (terminal as { harness?: unknown }).harness;
    const place = { col: 0, row: 1, colSpan: 3, rowSpan: 2 };
    localStorage.setItem(
      'spatial-grid.grid-layout',
      JSON.stringify({ cards: { sup: place, term: { ...place, col: 3 } }, projects: { '/Users/dev/app': { collapsed: true, col: 0, row: 1 } } }),
    );
    listed('1', [sup, terminal]);
    await showGrid();
    // The terminal's group stays collapsed, the Supervisor does not count in it and lies clear of its tile
    expect(gridCards().map((c) => c.dataset.sessionId)).toEqual(['sup']);
    const tile = host.querySelector<HTMLElement>('.sg-grid-tile')!;
    expect(tile.textContent).not.toContain('2');
    expect(cardOf('sup').style.transform).not.toBe(tile.style.transform);
    expect(host.querySelectorAll('.sg-grid-frame')).toHaveLength(0);
  });

  it('gives a lone Supervisor no frame, name or + Agent', async () => {
    const sup = makeSession({ id: 'sup', cwd: '/Users/dev/app', name: 'Supervisor', state: 'idle' });
    sup.meta.role = 'supervisor';
    listed('1', [sup]);
    await showGrid();
    expect(cardOf('sup')).toBeDefined();
    expect(host.querySelector('.sg-grid-frame, .sg-grid-tile')).toBeNull();
    expect(host.querySelector('.sg-canvas-base')!.textContent).not.toContain('+ Agent');
  });

  it('shows a result as new until it is opened, and opening answers nothing that asks', async () => {
    const finished = idle2();
    Object.assign(finished.harness!, { lastMessage: 'Totals include tax.', lastMessageAt: 9 });
    listed('1', [finished]);
    await showGrid();
    expect(cardOf('sess-2').querySelector('.sg-new')).not.toBeNull();
    expect(cardOf('sess-2').getAttribute('aria-label')).toContain('new result');
    await openFromGrid('Add tests');
    expect(cardOf('sess-2').querySelector('.sg-new')).toBeNull();
    expect(harnessApi.ack).not.toHaveBeenCalled();
    expect(cardOf('sess-2').querySelector('.hs-state')!.textContent).toContain('Stopped');
  });

  it('says in a window what the card says, with the same badge', async () => {
    const finished = idle2();
    Object.assign(finished.harness!, { lastMessage: 'Ok.', lastMessageAt: 9, attention: { kind: 'notification', report: 'done', since: 8, text: 'Done: Tests pass.' } });
    listed('1', [finished]);
    await showGrid();
    const onCard = cardOf('sess-2').querySelector('.hs-state')!;
    await openFromGrid('Add tests');
    const inPanel = expanded()!.querySelector('.hs-state')!;
    expect(inPanel.textContent).toBe(onCard.textContent);
    expect(inPanel.textContent).toContain('Done');
    expect(inPanel.classList.contains('done')).toBe(true);
  });

  it('has Minimize/Expand and Close session where the badge is, and neither opens the card', async () => {
    await showGrid();
    const slot = () => cardOf('sess-2').querySelector('.sg-badge-slot')!;
    expect([...slot().querySelectorAll('button')].map((b) => b.getAttribute('aria-label'))).toEqual([
      'Minimize card Add tests',
      'Close session Add tests',
    ]);
    await clickButton('button[aria-label="Minimize card Add tests"]');
    expect(cardOf('sess-2').classList.contains('compact')).toBe(true);
    expect(cardOf('sess-1').classList.contains('compact')).toBe(false);
    await clickButton('button[aria-label="Expand card Add tests"]');
    expect(cardOf('sess-2').classList.contains('compact')).toBe(false);
    expect(expanded()).toBeNull();
  });

  it('shows a terminal on the grid without an agent state, and closes it like any other', async () => {
    const terminal = makeSession({ id: 'term', profile: 'shell', name: 'npm run dev' });
    delete (terminal as { harness?: unknown }).harness;
    listed('1', [terminal]);
    await showGrid();
    const shown = cardOf('term');
    expect(shown.classList.contains('terminal')).toBe(true);
    // The operator removed the "Terminal" badge (MCR-686): the word stays for a screen reader
    expect(shown.querySelector('.hs-state')).toBeNull();
    expect(shown.getAttribute('aria-label')).toBe('npm run dev, Terminal');
    expect(shown.querySelectorAll('.sg-badge-slot button')).toHaveLength(2);
    expect(shown.textContent).toContain('/Users/dev/project-a');
    await openFromGrid('npm run dev');
    expect(terminalIds()).toEqual(['term']);
    await clickButton('.sg-expand button[aria-label^="Close session"]');
    expect(cardOf('term')).toBeUndefined();
    expect(harnessApi.signal).not.toHaveBeenCalled();
  });

  it('asks where a new agent starts: the folder after the profile, or the profile from a group', async () => {
    const created = makeSession({ id: 'sess-new', cwd: '/Users/dev/project-b' });
    vi.mocked(harnessApi.spawn).mockResolvedValue(created);
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();

    // New Claude Code no longer starts at once in a guessed folder: it asks for the folder
    await openPalette();
    await chooseFromPalette('New Claude Code');
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    expect(paletteText()).toContain('Start Claude Code in');
    expect(paletteText()).toContain('project-a');
    expect(paletteText()).toContain('project-b');
    expect(paletteText()).toContain('Choose another folder');
    await chooseFromPalette('project-b');
    expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/Users/dev/project-b', 120, 32, undefined);

    // + Agent on a group: the profile is chosen, the folder is the group's
    vi.mocked(harnessApi.spawn).mockClear();
    const add = host.querySelector<HTMLButtonElement>('.sg-canvas-base .sg-grid-frame button[aria-label^="New agent in"][aria-label$="project-a"]')!;
    await act(async () => add.click());
    await flush();
    expect(paletteText()).toContain('New agent in');
    await chooseFromPalette('New Codex');
    expect(harnessApi.spawn).toHaveBeenCalledWith('codex', '/Users/dev/project-a', 120, 32, undefined);
  });

  it('shows no launch permissions on a Codex card', () => {
    const h = makeSession({ id: 's-codex', cwd: '/Users/dev/my-app', name: 'Codex task', state: 'working' });
    h.harness!.profile = 'codex';
    h.harness!.effectiveMode = 'workspace-write (automatic approval review)';
    const html = renderToStaticMarkup(<GridHostedRow hosted={h} under="Fixing the parser" />);
    expect(html).toContain('Fixing the parser');
    expect(html).not.toMatch(/permission|<svg/i);
  });

  it('renders a flat priority-sorted list of active sessions with project and branch tags', () => {
    const main = makeSession({ id: 's-main', cwd: '/Users/dev/my-app', name: 'Main task', state: 'working' });
    const wt1 = makeSession({ id: 's-wt1', cwd: '/Users/dev/my-app/.worktrees/feat-oauth', name: 'OAuth fix', state: 'working' });
    const wt2 = makeSession({ id: 's-wt2', cwd: '/Users/dev/my-app/.claude/worktrees/ui-polish', name: 'UI polish', state: 'idle' });
    const ended = makeSession({ id: 's-old', cwd: '/Users/dev/my-app', name: 'Old done task', state: 'idle' });
    ended.exit = { code: 0, signal: null, at: 1_700_000_001_000 };
    (wt1.harness as { attention?: unknown }).attention = { kind: 'permission', text: 'Allow npm test?', since: 1_700_000_000_000 };

    const flat = flattenActiveSessions([main, wt1, wt2, ended], []);
    expect(flat.map((s) => s.session.id)).toEqual(['s-wt1', 's-main', 's-wt2']);
    expect(flat.every((s) => s.projectRoot === '/Users/dev/my-app')).toBe(true);
    expect(flat.map((s) => s.branchTag)).toEqual(['feat-oauth', undefined, 'ui-polish']);
  });

  it('marks a worktree outside the project with its Live branch tag, also when pinned', () => {
    const path = '/x/mytree', repo = '/work/repo';
    const h = makeSession({ id: 'outside', cwd: path, name: 'Outside', state: 'working' });
    h.harness!.liveTree = { path, repo, branch: 'fix/new' };
    expect(flattenActiveSessions([h], [])[0]).toMatchObject({ projectRoot: repo, branchTag: 'fix/new' });
    expect(flattenActiveSessions([h], [path])[0]).toMatchObject({ projectRoot: path, branchTag: 'fix/new' });
    h.harness!.liveTree.branch = null;
    expect(flattenActiveSessions([h], [])[0].branchTag).toBe('scratch');
  });

  it('resolves wt/<branch> worktrees, percent-encoded branches, and harness.worktree.path fallback', () => {
    const wtSlash = makeSession({
      id: 's-wt-slash',
      cwd: '/Users/dev/wt/feature%2Fvery-long-branch-name',
      name: 'Encoded branch',
      state: 'working',
    });
    const wtMcr = makeSession({
      id: 's-wt-mcr',
      cwd: '/Users/dev/wt/mcr-596-runtime-plugins',
      name: 'MCR 596',
      state: 'working',
    });
    const wtFallback = makeSession({
      id: 's-wt-fallback',
      cwd: '/Users/dev/custom-checkout',
      name: 'Fallback worktree',
      state: 'idle',
    });
    (wtFallback.harness as { worktree?: { path: string } }).worktree = {
      path: '/Users/dev/wt/custom%2Fworktree-branch',
    };

    const flat = flattenActiveSessions([wtSlash, wtMcr, wtFallback], []);
    const byId = new Map(flat.map((item) => [item.session.id, item]));
    expect(byId.get('s-wt-slash')?.projectRoot).toBe('/Users/dev');
    expect(byId.get('s-wt-slash')?.branchTag).toBe('feature/very-long-branch-name');
    expect(byId.get('s-wt-mcr')?.projectRoot).toBe('/Users/dev');
    expect(byId.get('s-wt-mcr')?.branchTag).toBe('mcr-596-runtime-plugins');
    expect(byId.get('s-wt-fallback')?.branchTag).toBe('custom/worktree-branch');
  });

  it('opens, focuses, arranges and fits canvas windows through the Control Panel', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();

    await openSessionWindow('sess-1');
    await openSessionWindow('sess-2');
    expect(terminalIds()).toEqual(['sess-1', 'sess-2']);
    const session2 = windowOf(host.querySelector('[data-testid="terminal-pane"][data-session-id="sess-2"]'))!;
    expect(session2.classList.contains('focused')).toBe(true);
    expect(windowIds()).toHaveLength(2);

    const session1 = windowOf(host.querySelector('[data-testid="terminal-pane"][data-session-id="sess-1"]'))!;
    await act(async () => {
      session1.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 }));
    });
    await flush();
    expect(session1.classList.contains('focused')).toBe(true);
    expect(session2.classList.contains('focused')).toBe(false);

    // No zoom buttons in the corner any more: zoom and fit go by gesture, the keyboard and the Control Panel
    const world = host.querySelector<HTMLElement>('.sg-canvas-world')!;
    expect(host.querySelector('.sg-canvas-hud')).toBeNull();
    for (const label of ['Zoom in', 'Zoom out', 'Reset zoom', 'Fit windows']) {
      expect(host.querySelector(`button[aria-label="${label}"]`)).toBeNull();
    }

    await openPalette();
    await chooseFromPalette('Arrange Windows on Canvas');
    const [first, second] = [...host.querySelectorAll<HTMLElement>('.sg-window')];
    expect(first.style.left).not.toBe(second.style.left);
    expect(second.style.left).not.toBe('28px');
    await openPalette();
    await chooseFromPalette('Fit Canvas to Windows');
    expect(world.style.transform).toContain('scale(');
  });

  it('opens Changes, Profile & Usage and Memory & Documents beside the agent they belong to', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    const box = (el: HTMLElement) => ({
      x: parseFloat(el.style.left),
      y: parseFloat(el.style.top),
      w: parseFloat(el.style.width),
      h: parseFloat(el.style.height),
    });
    const overlaps = (a: ReturnType<typeof box>, b: ReturnType<typeof box>) =>
      a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y;
    const adjacent = (view: ReturnType<typeof box>, agent: ReturnType<typeof box>) =>
      !overlaps(view, agent) &&
      (view.x === agent.x + agent.w + 16 ||
        view.y === agent.y + agent.h + 16 ||
        view.x + view.w + 16 === agent.x ||
        view.y + view.h + 16 === agent.y);

    await openSessionWindow('sess-1');
    await openSessionWindow('sess-2');
    await openPalette();
    await chooseFromPalette('Arrange Windows on Canvas');
    const agent1 = windowOf(host.querySelector('[data-testid="terminal-pane"][data-session-id="sess-1"]'))!;
    const agent2 = windowOf(host.querySelector('[data-testid="terminal-pane"][data-session-id="sess-2"]'))!;
    const b1 = box(agent1);
    const b2 = box(agent2);

    for (const [button, pane] of [
      ['Changes for ', 'changes-pane'],
      ['Profile for ', 'profile-pane'],
      ['Documents for ', 'documents-pane'],
    ] as const) {
      const btn = agent2.querySelector<HTMLButtonElement>(`button[aria-label^="${button}"]`)!;
      await act(async () => btn.click());
      await flush();
      const view = windowOf(host.querySelector(`[data-testid="${pane}"]`))!;
      expect(view).not.toBeNull();
      expect(adjacent(box(view), b2)).toBe(true);
      expect(overlaps(box(view), b1)).toBe(false);
    }
    expect(windowIds()).toHaveLength(5);

    // Asking again focuses the panel already open beside the agent rather than opening another
    const changes = agent2.querySelector<HTMLButtonElement>(
      'button[aria-label^="Changes for "]',
    )!;
    await act(async () => changes.click());
    await flush();
    expect(windowIds()).toHaveLength(5);
    expect(focusedWindow()?.querySelector('[data-testid="changes-pane"]')).not.toBeNull();
  });

  it('opens every app view in its own window and closes each by its button, Esc or the Control Panel', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    await openSessionWindow('sess-1');
    const grid = host.querySelector<HTMLElement>('.sg-canvas-base .sg-grid')!;

    const views: Array<[string, string]> = [
      ['Changes (Git diff)', 'changes-pane'],
      ['Memory & Agent Documents', 'documents-pane'],
      ['Profile & Usage', 'profile-pane'],
      ['Past Sessions (Session Inspector)', 'journal-view'],
      ['Integrations (Slack)', 'panes-slack'],
      ['Reports', 'view-board-reports'],
      ['Bulletin Board (Notes)', 'view-board-notes'],
      ['Work', 'view-board-work'],
      ['All Session Stats', 'all-stats-view'],
    ];
    const closers = ['button', 'escape', 'palette'] as const;
    for (const [i, [label, pane]] of views.entries()) {
      for (const round of [0, 1]) {
        // Opened twice: the second time shows that the first close left nothing behind
        await openWindow(label);
        const win = windowOf(host.querySelector(`[data-testid="${pane}"]`));
        expect(win, `${label} opens in a window`).not.toBeNull();
        expect(win!.getAttribute('data-window-kind')).toBe('view');
        expect(win!.querySelector('.sg-window-body')!.firstElementChild).not.toBeNull();
        const how = closers[(i + round) % closers.length];
        if (how === 'button') {
          await act(async () => win!.querySelector<HTMLButtonElement>('button[aria-label^="Close "]')!.click());
        } else if (how === 'escape') {
          await act(async () =>
            win!.querySelector('.sg-window-body')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })),
          );
        } else {
          const title = win!.getAttribute('aria-label')!;
          await openPalette();
          await chooseFromPalette(`Close ${title}`);
        }
        await flush();
        await settle(20);
        expect(host.querySelector(`[data-testid="${pane}"]`), `${label} closed by ${how}`).toBeNull();
        expect(windowIds()).toHaveLength(1);
        expect(document.activeElement).toBe(grid);
      }
    }

    // Esc in a terminal is the agent's: its window stays
    const terminal = host.querySelector('[data-testid="terminal-pane"]')!;
    await act(async () => terminal.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
    expect(terminalIds()).toEqual(['sess-1']);
  });

  it('grows the agent panel from its card by a transform only, and shrinks it back the same way', async () => {
    holdTimeouts();
    setReducedMotion(false);
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();

    await openFromGrid('Fix auth');
    const panel = expanded()!;
    expect(panel.classList.contains('enter')).toBe(true);
    // Its size never animates, so the terminal inside fits once: only a transform moves it
    expect(panel.style.width).toBe('');
    expect(panel.style.height).toBe('');
    await settle(240);
    expect(panel.classList.contains('open')).toBe(true);
    expect(panel.style.transform).toBe('');
    expect(terminalIds()).toEqual(['sess-1']);

    await clickButton('.sg-expand button[aria-label="Close (Esc)"]');
    expect(expanded()!.classList.contains('leave')).toBe(true);
    // Opened again while it shrinks: it turns back, the same panel and terminal
    await openFromGrid('Fix auth');
    expect(expanded()).toBe(panel);
    expect(panel.classList.contains('open')).toBe(true);
    await settle(200);
    expect(expanded()).toBe(panel);

    // Once it starts to leave it never shows open again before it is gone (that frame was a blink)
    const seen: string[] = [];
    const watch = new MutationObserver(() => {
      const p = expanded();
      seen.push(p ? p.className : 'gone');
    });
    watch.observe(host, { subtree: true, childList: true, attributes: true, attributeFilter: ['class'] });
    await clickButton('.sg-expand button[aria-label="Close (Esc)"]');
    await settle(200);
    watch.disconnect();
    expect(expanded()).toBeNull();
    const left = seen.findIndex((c) => c.includes('leave'));
    expect(left).toBeGreaterThanOrEqual(0);
    expect(seen.slice(left).some((c) => c.includes(' open'))).toBe(false);
  });

  it('plays a short close transition, and a window opened again while closing stays', async () => {
    holdTimeouts();
    setReducedMotion(false);
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    await openWindow('All Session Stats');
    const win = windowOf(host.querySelector('[data-testid="all-stats-view"]'))!;
    expect(win.classList.contains('sg-window-new')).toBe(true);

    await act(async () => win.querySelector<HTMLButtonElement>('button[aria-label^="Close "]')!.click());
    expect(win.classList.contains('closing')).toBe(true);
    await settle(160);
    expect(host.querySelector('[data-testid="all-stats-view"]')).toBeNull();

    await openWindow('All Session Stats');
    const again = windowOf(host.querySelector('[data-testid="all-stats-view"]'))!;
    await act(async () => again.querySelector<HTMLButtonElement>('button[aria-label^="Close "]')!.click());
    // As late as it can be: the timer of the close is due 1 ms later
    await settle(119);
    await openWindow('All Session Stats');
    await settle(160);
    const kept = windowOf(host.querySelector('[data-testid="all-stats-view"]'));
    expect(kept).toBe(again);
    expect(kept!.classList.contains('closing')).toBe(false);
  });

  it('plays the whole close transition of a window closed, opened again and closed', async () => {
    holdTimeouts();
    setReducedMotion(false);
    await showGrid();
    await openWindow('All Session Stats');
    const win = windowOf(host.querySelector('[data-testid="all-stats-view"]'))!;
    const close = () => act(async () => win.querySelector<HTMLButtonElement>('button[aria-label^="Close "]')!.click());
    await close();
    await settle(80);
    await openWindow('All Session Stats');
    await close();
    // The timer of the first close, had it been left, ends it 40 ms into this second transition
    await settle(119);
    expect(win.isConnected).toBe(true);
    expect(win.classList.contains('closing')).toBe(true);
    await settle(1);
    expect(windowIds()).toEqual([]);
  });

  it('keeps canvas windows, focus, window bounds, viewport and the grid across a hot swap', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
    expect(windowIds()).toHaveLength(0);

    // Collapse a project on the grid: that, its cards' places and its pan must survive the swap
    await clickButton('.sg-canvas-base button[aria-label^="Collapse "]');
    await openSessionWindow('sess-1');
    await openSessionWindow('sess-2');
    await openPalette();
    await chooseFromPalette('Changes (Git diff)');
    await openPalette();
    await chooseFromPalette('Arrange Windows on Canvas');
    await openPalette();
    await chooseFromPalette('Fit Canvas to Windows');

    const snapshot = () => ({
      ids: windowIds(),
      geometry: [...host.querySelectorAll<HTMLElement>('.sg-window')].map((w) => [
        w.style.left,
        w.style.top,
        w.style.width,
        w.style.height,
      ]),
      focused: focusedWindow()?.getAttribute('data-window-id') ?? null,
      terminals: terminalIds(),
      transform: host.querySelector<HTMLElement>('.sg-canvas-world')!.style.transform,
      grid: [...host.querySelectorAll<HTMLElement>('.sg-grid-world, .sg-grid-card, .sg-grid-tile')].map(
        (el) => `${el.className}|${el.style.transform}`,
      ),
    });
    const before = snapshot();
    expect(before.ids).toHaveLength(3);
    expect(host.querySelectorAll('.sg-grid-tile')).toHaveLength(1);
    expect(before.terminals.sort()).toEqual(['sess-1', 'sess-2']);
    expect(host.querySelector('[data-testid="changes-pane"]')).not.toBeNull();

    // A swap unmounts the tree and mounts the new one while the plugin stays enabled
    await act(async () => root.unmount());
    root = createRoot(host);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();

    expect(snapshot()).toEqual(before);
    expect(host.querySelector('[data-testid="changes-pane"]')).not.toBeNull();
    expect(terminalIds()).toEqual(['sess-1', 'sess-2']);
  });

  it('draws grid cards as Live rows and opens a card from the keyboard, back to the grid on close', async () => {
    vi.mocked(harnessApi.listSince).mockResolvedValue({
      stamp: '1',
      sessions: [
        makeSession({ id: 'sess-1', cwd: '/Users/dev/wt/feature-x', profile: 'claude', name: 'Fix auth', state: 'working' }),
        makeSession({ id: 'sess-2', cwd: '/Users/dev/project-b', profile: 'codex', name: 'Add tests', state: 'idle' }),
      ],
    });
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();

    const card = gridCards().find((c) => c.getAttribute('data-session-id') === 'sess-1')!;
    expect(card.textContent).toContain('Fix auth');
    expect(card.querySelector('.sg-agent-card-item .hs-item-text')).not.toBeNull();
    expect(card.querySelector('.sg-card-head .hs-state')).not.toBeNull();
    expect(card.querySelector('.sg-branch-row .sg-branch-tag')?.textContent).toBe('feature-x');

    await act(async () => card.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })));
    await flush();
    expect(terminalIds()).toEqual(['sess-1']);
    expect(expanded()).not.toBeNull();

    await clickButton('.sg-expand button[aria-label="Close (Esc)"]');
    await settle(320);
    expect(expanded()).toBeNull();
    expect(windowIds()).toHaveLength(0);
    expect(gridCards()).toHaveLength(2);
  });

  const press = async (key: string, more: KeyboardEventInit = {}) => {
    const mod = key === 'Escape' ? {} : PLATFORM === 'macos' ? { metaKey: true } : { ctrlKey: true };
    const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...mod, ...more });
    await act(async () => void document.body.dispatchEvent(event));
    await flush();
    return event;
  };
  const show = async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<GridWorkspace titleBar="native" />));
    await flush();
  };

  it('the keys and the Control Panel act on the agent in the panel', async () => {
    await show();
    await openFromGrid('Add tests');
    await press('g', { shiftKey: true });
    expect(expanded()!.querySelector('[data-testid="changes-pane"]')?.getAttribute('data-session-id')).toBe('sess-2');
    await openPalette();
    await chooseFromPalette('Profile & Usage');
    expect(expanded()!.querySelector('[data-testid="profile-pane"]')?.textContent).toBe('sess-2');
    expect(windowIds()).toEqual([]);

    // Close is the panel's, not the window's (or the app's) behind it
    expect((await press('w')).defaultPrevented).toBe(true);
    await settle(320);
    expect(expanded()).toBeNull();
    expect((await press('w')).defaultPrevented).toBe(false);
  });

  it('Esc closes a dialog over the panel first', async () => {
    await show();
    await openFromGrid('Fix auth');
    const settings = document.createElement('div');
    settings.setAttribute('role', 'dialog');
    document.body.append(settings);
    expect((await press('Escape')).defaultPrevented).toBe(false);
    await settle(320);
    expect(expanded()).not.toBeNull();
    settings.remove();
    await press('Escape');
    await settle(320);
    expect(expanded()).toBeNull();
  });

  it('forgets a half-made new session however the Control Panel is closed', async () => {
    await show();
    for (const close of [() => press('Escape'), () => press('k')]) {
      await press('t');
      expect(paletteText()).toContain('Start Claude Code in');
      await close();
      await press('k');
      expect(paletteText()).toContain('New Claude Code');
      expect(paletteText()).not.toContain('Start Claude Code in');
      await press('Escape');
    }
  });

  it('"need you" goes round all that ask', async () => {
    const asking = ['a', 'b', 'c'].map((id) => {
      const h = makeSession({ id, name: `Agent ${id}`, state: 'idle' });
      (h.harness as { attention?: unknown }).attention = { kind: 'permission', text: 'Allow?', since: 1 };
      return h;
    });
    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '1', sessions: asking });
    await show();
    const seen: string[] = [];
    for (let i = 0; i < 4; i += 1) {
      await clickButton('.sg-attention-btn');
      seen.push(terminalIds().join());
    }
    expect(seen).toEqual(['a', 'b', 'c', 'a']);
  });

  it('keeps why an action failed when the next status read works', async () => {
    vi.mocked(harnessApi.supervisor).mockRejectedValue(new Error('no such process'));
    await show();
    await openPalette();
    await chooseFromPalette('Open Supervisor');
    const reads = vi.mocked(harnessApi.status).mock.calls.length;
    await openPalette();
    await chooseFromPalette('Refresh Sessions');
    expect(vi.mocked(harnessApi.status).mock.calls.length).toBeGreaterThan(reads);
    expect(host.querySelector('.sg-error')?.textContent).toContain('no such process');

    // The next action starts clean; what a status read said goes with the next one that works
    await openFromGrid('Fix auth');
    await clickButton('.sg-expand button[aria-label^="Close session"]');
    expect(host.querySelector('.sg-error')).toBeNull();
    vi.mocked(harnessApi.status).mockRejectedValueOnce(new Error('service is busy'));
    await openPalette();
    await chooseFromPalette('Refresh Sessions');
    expect(host.querySelector('.sg-error')?.textContent).toContain('service is busy');
    await openPalette();
    await chooseFromPalette('Refresh Sessions');
    expect(host.querySelector('.sg-error')).toBeNull();
  });
});
