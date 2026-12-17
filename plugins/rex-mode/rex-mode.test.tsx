// @vitest-environment happy-dom
import { act, useEffect, useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { pluginRegistry, harnessApi, type HarnessStatus, type Hosted } from '@agent-mcr/host';
import SimpleWorkspace from './SimpleWorkspace';
import { plugin } from './index';
import { flattenActiveSessions } from './projects';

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
  // The real hook polls the host's own harnessApi, which this mock replaces: read the mock instead
  useHostedSessions: () => {
    const [list, setList] = useState<Hosted[] | null>(null);
    useEffect(() => {
      let on = true;
      void harnessApi.listSince('').then((a) => on && a.sessions && setList(a.sessions));
      return () => {
        on = false;
      };
    }, []);
    return list;
  },
  harnessApi: {
    status: vi.fn(),
    listSince: vi.fn(),
    resumable: vi.fn(),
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
const flush = async () => {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
};

beforeEach(() => {
  vi.resetAllMocks();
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
  vi.mocked(harnessApi.ack).mockResolvedValue(undefined);
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  pluginRegistry.setEnabled(plugin.id, false); // clears the plugin's host-owned state
  pluginRegistry.unregister(plugin.id);
});

describe('rex-mode plugin', () => {
  it('is disabled by default and activates/deactivates Simple Mode solely via plugin enablement', async () => {
    expect(pluginRegistry.isEnabled(plugin.id)).toBe(false);
    expect(pluginRegistry.getAppWrappers().some((w) => w.id === 'rex-mode')).toBe(false);
    expect(pluginRegistry.workbench.items('workbench:window-tool').some((t) => t.id === 'rex-mode-switch')).toBe(false);

    pluginRegistry.setEnabled(plugin.id, true);
    expect(pluginRegistry.isEnabled(plugin.id)).toBe(true);
    const wrapper = pluginRegistry.getAppWrappers().find((w) => w.id === 'rex-mode');
    expect(wrapper).toBeDefined();

    await act(async () => {
      root.render(wrapper!.wrap(<div data-testid="full-workbench">Full</div>));
    });
    await flush();

    expect(host.querySelector('[data-testid="full-workbench"]')).toBeNull();
    expect(host.querySelector('[data-ui-mode="simple"]')).not.toBeNull();
    expect(host.querySelector('button[aria-label="Switch to Full UI"]')).toBeNull();

    pluginRegistry.setEnabled(plugin.id, false);
    expect(pluginRegistry.getAppWrappers().some((w) => w.id === 'rex-mode')).toBe(false);
  });

  it('Control Panel exposes Full-mode panels & views (without sidebar toggle) and can disable the plugin', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();

    const openPanel = () => host.querySelector<HTMLButtonElement>('button[aria-label="Control panel"]')!;
    await act(async () => openPanel().click());

    const dialog = host.querySelector('[role="dialog"][aria-label="Control panel"]')!;
    expect(dialog).not.toBeNull();
    const text = dialog.textContent ?? '';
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

    // Open Changes drawer from Control Panel
    const changesItem = [...dialog.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((b) =>
      b.textContent?.includes('Changes (Git diff)'),
    )!;
    await act(async () => changesItem.click());
    expect(host.querySelector('[data-testid="changes-pane"]')).not.toBeNull();

    // Open All Session Stats overlay from Control Panel
    await act(async () => openPanel().click());
    const statsItem = [...host.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((b) =>
      b.textContent?.includes('All Session Stats'),
    )!;
    await act(async () => statsItem.click());
    expect(host.querySelector('[data-testid="all-stats-view"]')).not.toBeNull();
  });

  it('starts a new session from the empty state when no sessions exist', async () => {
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

  it('renders a flat priority-sorted list of active sessions with project and branch tags', async () => {
    const main = makeSession({ id: 's-main', cwd: '/Users/dev/my-app', name: 'Main task', state: 'working' });
    const wt1 = makeSession({ id: 's-wt1', cwd: '/Users/dev/my-app/.worktrees/feat-oauth', name: 'OAuth fix', state: 'working' });
    const wt2 = makeSession({ id: 's-wt2', cwd: '/Users/dev/my-app/.claude/worktrees/ui-polish', name: 'UI polish', state: 'idle' });
    const ended = makeSession({ id: 's-old', cwd: '/Users/dev/my-app', name: 'Old done task', state: 'idle' });
    ended.exit = { code: 0, signal: null, at: 1_700_000_001_000 };
    (wt1.harness as { attention?: unknown }).attention = { text: 'Allow npm test?', since: 1_700_000_000_000 };

    const flat = flattenActiveSessions([main, wt1, wt2, ended], []);
    expect(flat.map((s) => s.session.id)).toEqual(['s-wt1', 's-main', 's-wt2']);
    expect(flat.every((s) => s.projectRoot === '/Users/dev/my-app')).toBe(true);
    expect(flat.map((s) => s.branchTag)).toEqual(['feat-oauth', undefined, 'ui-polish']);

    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '2', sessions: [main, wt1, wt2, ended] });
    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();

    const list = host.querySelector('ul[aria-label="Active sessions"]')!;
    expect(list).not.toBeNull();
    const rows = list.querySelectorAll('li');
    expect(rows).toHaveLength(3);
    expect(rows[0].textContent).toContain('OAuth fix');
    expect(rows[0].textContent).toContain('Allow npm test?');
    expect(rows[0].textContent).toContain('feat-oauth');
    expect(rows[0].textContent).toContain('my-app');
    expect(list.textContent).not.toContain('Old done task');
  });

  it('keeps the open tab, split, drawer and sidebar across a hot swap and does not auto-open again', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();
    const ids = () => [...host.querySelectorAll('[data-testid="terminal-pane"]')].map((e) => e.getAttribute('data-session-id'));
    expect(ids()).toEqual(['sess-1']);

    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Split right"]')!.click());
    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Control panel"]')!.click());
    const item = [...host.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((b) =>
      b.textContent?.includes('Changes (Git diff)'),
    )!;
    await act(async () => item.click());
    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Toggle sidebar"]')!.click());
    expect(ids()).toEqual(['sess-1', 'sess-2']);
    expect(host.querySelector('[data-testid="changes-pane"]')).not.toBeNull();
    expect(host.querySelector('.rex-sidebar')).toBeNull();

    // A swap unmounts the tree and mounts the new one while the plugin stays enabled
    await act(async () => root.unmount());
    root = createRoot(host);
    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();

    expect(ids()).toEqual(['sess-1', 'sess-2']);
    expect(host.querySelector('[data-testid="changes-pane"]')).not.toBeNull();
    expect(host.querySelector('.rex-sidebar')).toBeNull();
  });
});
