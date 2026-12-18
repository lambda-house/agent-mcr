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

  it('reuses Live hs-* row markup, supervisor/executor badges, subagents, shells, and full-width branch pill', async () => {
    const longBranch = 'feature/very-long-worktree-branch-name-without-clipping-or-ellipsis';
    const sup = makeSession({ id: 'sup-1', cwd: '/Users/dev/my-app', name: 'Supervisor', state: 'working' });
    sup.meta.role = 'supervisor';
    const exec = makeSession({
      id: 'exec-1',
      cwd: `/Users/dev/my-app/.worktrees/${encodeURIComponent(longBranch)}`,
      name: 'Executor session',
      state: 'working',
    });
    (exec as unknown as {
      harness: Record<string, unknown>;
      program?: unknown;
      shells?: unknown[];
      subagents?: unknown[];
      waits?: unknown[];
    }).harness = {
      profile: 'claude',
      state: 'waiting',
      name: 'Executor session',
      named: true,
      supervisor: 'sup-1',
      attention: { text: 'Approve build?', since: 1_700_000_000_000 },
      status: 'Running sidebar alignment checks',
      refs: ['mcr/w-596'],
    };
    (exec as unknown as { program: unknown }).program = {
      records: [{ state: 'working', app: 'vite', msg: 'building', progress: 50, at: Date.now() }],
    };
    (exec as unknown as { shells: unknown[] }).shells = [
      { pid: 42, command: 'npm run plugin:build rex-mode', started: Date.now() - 10_000 },
    ];
    (exec as unknown as { subagents: unknown[] }).subagents = [
      {
        id: 'sub-1',
        description: 'Inspect CSS parity',
        agentType: 'research',
        model: 'sonnet',
        started: Date.now() - 10_000,
        lastActivity: Date.now() - 1000,
      },
    ];
    (exec as unknown as { waits: unknown[] }).waits = [
      {
        id: 'w-1',
        kind: 'human',
        on: 'operator review',
        ref: 'MCR-596',
        since: Date.now() - 60_000,
        expectBy: Date.now() + 60_000,
        overdue: false,
        escalated: null,
      },
    ];

    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: '3', sessions: [sup, exec] });
    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();

    const listWrap = host.querySelector('.rex-sidebar-list.hs-list');
    expect(listWrap).not.toBeNull();
    const rows = [...listWrap!.querySelectorAll('ul.rex-flat-list > li.hs-row')];
    expect(rows).toHaveLength(2);

    const supRow = rows[0];
    expect(supRow.classList.contains('is-supervisor')).toBe(true);
    expect(supRow.querySelector('.hs-rel.supervisor')?.textContent).toBe('1');
    expect(supRow.querySelector('.hs-meters .hs-state')).not.toBeNull();

    const execRow = rows[1];
    expect(execRow.classList.contains('is-executor')).toBe(true);
    expect(execRow.classList.contains('needs-you')).toBe(true);
    expect(execRow.querySelector('button.hs-item .hs-item-text')).not.toBeNull();
    expect(execRow.querySelector('.hs-rel.executor')).not.toBeNull();
    expect(execRow.querySelector('.hs-needs')?.textContent).toContain('Approve build?');
    expect(execRow.querySelector('.hs-wait')?.textContent).toContain('waits for operator review');
    expect(execRow.querySelector('.hs-work-refs')?.textContent).toContain('on mcr/w-596');
    expect(execRow.querySelector('.hs-status')?.textContent).toContain('Running sidebar alignment checks');
    expect(execRow.querySelector('.hs-program')?.textContent).toContain('building');
    expect(execRow.querySelector('.hs-rel.subdir')?.textContent).toBe('~/my-app');
    expect(execRow.querySelector('.rex-branch-row .hs-rel.subdir.rex-branch-tag')?.textContent).toBe(longBranch);
    expect(execRow.querySelector('.hs-actions > button[aria-label="Stop Executor session"]')).not.toBeNull();
    expect(execRow.querySelector('ul.hs-subs.hs-shells')?.textContent).toContain('npm run plugin:build rex-mode');
    expect(execRow.querySelector('ul.hs-subs:not(.hs-shells)')?.textContent).toContain('Inspect CSS parity');
  });

  it('opens a new terminal in the blank split when chosen from the split picker', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    const created = makeSession({ id: 'sess-split', cwd: '/Users/dev/project-a', profile: 'shell', label: 'Terminal', name: 'Terminal' });
    vi.mocked(harnessApi.spawn).mockResolvedValue(created);
    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();

    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Split down"]')!.click());
    const splitPicker = host.querySelector('[role="dialog"][aria-label="New split"]')!;
    const terminalOption = [...splitPicker.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((b) =>
      b.textContent?.includes('New Terminal'),
    )!;
    await act(async () => terminalOption.click());
    await flush();

    expect(harnessApi.spawn).toHaveBeenCalledWith('shell', '/Users/dev/project-a', 120, 32, undefined);
    const ids = [...host.querySelectorAll('[data-testid="terminal-pane"]')].map((e) => e.getAttribute('data-session-id'));
    expect(ids).toEqual(['sess-1', 'sess-split']);
    expect(host.querySelector('[aria-label="New split"]')).toBeNull();
  });

  it('opens session panels and workspace views inside the split pane full size', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();

    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Split right"]')!.click());
    const pickSplitOption = async (label: string) => {
      const picker = host.querySelector('[role="dialog"][aria-label="New split"]')!;
      const option = [...picker.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((b) =>
        b.textContent?.includes(label),
      )!;
      await act(async () => option.click());
    };

    await pickSplitOption('Changes (Git diff)');
    expect(host.querySelector('.rex-split-view-pane [data-testid="changes-pane"]')).not.toBeNull();
    expect(host.querySelector('.rex-drawer')).toBeNull();
    expect(host.querySelector('[aria-label="New split"]')).toBeNull();

    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Close Changes split pane"]')!.click());
    expect(host.querySelector('.rex-split-view-pane')).toBeNull();
    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Split down"]')!.click());
    await pickSplitOption('All Session Stats');
    expect(host.querySelector('.rex-split-view-pane [data-testid="all-stats-view"]')).not.toBeNull();
    expect(host.querySelector('.rex-sheet-backdrop')).toBeNull();
  });

  it('keeps the open tab, split, drawer and sidebar across a hot swap and does not auto-open again', async () => {
    pluginRegistry.setEnabled(plugin.id, true);
    await act(async () => root.render(<SimpleWorkspace titleBar="native" />));
    await flush();
    const ids = () => [...host.querySelectorAll('[data-testid="terminal-pane"]')].map((e) => e.getAttribute('data-session-id'));
    expect(ids()).toEqual(['sess-1']);

    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Split right"]')!.click());
    // A split opens a blank pane with the control panel's choices, minus the Application group
    const splitPicker = host.querySelector('[role="dialog"][aria-label="New split"]')!;
    expect(splitPicker).not.toBeNull();
    expect(host.querySelector('.ui-split-handle')).not.toBeNull();
    expect(ids()).toEqual(['sess-1']);
    const splitText = splitPicker.textContent ?? '';
    expect(splitText).toContain('New Terminal');
    expect(splitText).toContain('Add tests');
    expect(splitText).not.toContain('Settings…');
    expect(splitText).not.toContain('Split Pane Right');
    expect(splitText).not.toContain('Disable Simple Mode');
    const splitOption = [...splitPicker.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((b) =>
      b.textContent?.includes('Add tests'),
    )!;
    await act(async () => splitOption.click());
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
