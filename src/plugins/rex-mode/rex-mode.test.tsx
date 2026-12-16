// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { pluginRegistry } from '../index';
import SimpleWorkspace from './SimpleWorkspace';
import { plugin, useRexMode } from './index';
import { harnessApi, type HarnessStatus, type Hosted } from '../../utils/harness';

vi.mock('../../components/TerminalPane', () => ({
  default: ({ id, name }: { id: string; name?: string }) => (
    <div data-testid="terminal-pane" data-session-id={id}>
      {name}
    </div>
  ),
}));

vi.mock('../../components/ChangesPane', () => ({
  default: ({ session }: { session: Hosted }) => (
    <div data-testid="changes-pane" data-session-id={session.id}>
      Changes
    </div>
  ),
}));

vi.mock('../../utils/harness', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  harnessApi: {
    status: vi.fn(),
    listSince: vi.fn(),
    resumable: vi.fn(),
    spawn: vi.fn(),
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
const flush = async () => {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
};

beforeEach(() => {
  vi.resetAllMocks();
  localStorage.clear();
  useRexMode.setState({ enabled: false });
  vi.mocked(harnessApi.status).mockResolvedValue(makeStatus());
  vi.mocked(harnessApi.listSince).mockResolvedValue({
    stamp: '1',
    sessions: [
      makeSession({ id: 'sess-1', profile: 'claude', label: 'Claude Code', name: 'Fix auth', state: 'working' }),
      makeSession({ id: 'sess-2', cwd: '/Users/dev/project-b', profile: 'codex', label: 'Codex', name: 'Add tests', state: 'idle' }),
    ],
  });
  vi.mocked(harnessApi.resumable).mockResolvedValue([]);
  vi.mocked(harnessApi.ack).mockResolvedValue(undefined);
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  useRexMode.setState({ enabled: false });
});

describe('rex-mode plugin', () => {
  it('auto-registers in pluginRegistry with wrapper, window tool, and palette provider', () => {
    expect(pluginRegistry.listPlugins().some((p) => p.id === plugin.id)).toBe(true);
    expect(pluginRegistry.getAppWrappers().some((w) => w.id === 'rex-mode')).toBe(true);
    expect(pluginRegistry.workbench.items('workbench:window-tool').some((t) => t.id === 'rex-mode-switch')).toBe(true);
    expect(pluginRegistry.workbench.items('workbench:palette-provider').some((p) => p.id === 'rex-mode')).toBe(true);
  });

  it('app wrapper renders Full UI by default and swaps to SimpleWorkspace when enabled', async () => {
    const wrapper = pluginRegistry.getAppWrappers().find((w) => w.id === 'rex-mode')!;
    const tool = pluginRegistry.workbench.items('workbench:window-tool').find((t) => t.id === 'rex-mode-switch')!;

    await act(async () => {
      root.render(
        wrapper.wrap(
          <div data-testid="full-workbench">
            {tool.render()}
          </div>,
        ),
      );
    });
    await flush();

    // Initially renders Full UI with the Simple switch button
    expect(host.querySelector('[data-testid="full-workbench"]')).not.toBeNull();
    expect(host.querySelector('[data-ui-mode="simple"]')).toBeNull();

    // Clicking "Simple" switches into SimpleWorkspace
    const toSimple = host.querySelector<HTMLButtonElement>('button[aria-label="Switch to Simple Mode"]')!;
    await act(async () => toSimple.click());
    await flush();

    expect(host.querySelector('[data-testid="full-workbench"]')).toBeNull();
    expect(host.querySelector('[data-ui-mode="simple"]')).not.toBeNull();
    expect(host.querySelector('[data-testid="terminal-pane"]')?.getAttribute('data-session-id')).toBe('sess-1');

    // Clicking "Full UI" restores Full UI
    const toFull = host.querySelector<HTMLButtonElement>('button[aria-label="Switch to Full UI"]')!;
    await act(async () => toFull.click());
    await flush();

    expect(host.querySelector('[data-testid="full-workbench"]')).not.toBeNull();
    expect(host.querySelector('[data-ui-mode="simple"]')).toBeNull();
  });

  it('splits panes, toggles sidebar and changes drawer, and opens Quick Palette', async () => {
    useRexMode.setState({ enabled: true });
    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();

    const splitRight = host.querySelector<HTMLButtonElement>('button[aria-label="Split right"]')!;
    await act(async () => splitRight.click());
    expect(host.querySelectorAll('[data-testid="terminal-pane"]')).toHaveLength(2);

    const toggleSidebar = host.querySelector<HTMLButtonElement>('button[aria-label="Toggle sidebar"]')!;
    await act(async () => toggleSidebar.click());
    expect(host.querySelector('aside[aria-label="Sessions"]')).toBeNull();

    const toggleChanges = host.querySelector<HTMLButtonElement>('button[aria-label="Toggle git changes"]')!;
    await act(async () => toggleChanges.click());
    expect(host.querySelector('[data-testid="changes-pane"]')).not.toBeNull();

    const paletteBtn = host.querySelector<HTMLButtonElement>('button[aria-label="Command palette"]')!;
    await act(async () => paletteBtn.click());
    expect(host.querySelector('[role="dialog"][aria-label="Command palette"]')).not.toBeNull();
  });

  it('starts a new session from the empty state when no sessions exist', async () => {
    useRexMode.setState({ enabled: true });
    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '1', sessions: [] });
    const created = makeSession({ id: 'sess-new', cwd: '/Users/dev' });
    vi.mocked(harnessApi.spawn).mockResolvedValue(created);

    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();

    const claudeBtn = [...host.querySelectorAll<HTMLButtonElement>('.rex-launch-btn')].find((b) =>
      b.textContent?.includes('Claude Code'),
    )!;
    await act(async () => claudeBtn.click());
    await flush();

    expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/Users/dev', 120, 32, undefined);
    expect(host.querySelector('[data-testid="terminal-pane"]')?.getAttribute('data-session-id')).toBe('sess-new');
  });
});
