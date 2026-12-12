// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { disableAgentWorkspace, enableAgentWorkspace, getAgentWorkspace } from '../utils/tauri';

// Reading agent documents can be turned on from a session's Memory pane and
// from Settings, behind the backend's native dialog; Settings → Session access
// is where it is turned off. No window draws the old agent documents pane, so
// this is the grant's only off switch: these tests fail if it goes.

vi.mock('../utils/tauri', async (original) => ({
  ...await original<object>(),
  isTauri: () => true,
  getAgentWorkspace: vi.fn(async () => ({ enabled: true, entries: [], folders: [], watching: true })),
  enableAgentWorkspace: vi.fn(async () => true),
  disableAgentWorkspace: vi.fn(async () => {}),
}));

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { for (let i = 0; i < 3; i++) await new Promise(resolve => setTimeout(resolve, 0)); }); };
const button = (text: string) => [...host.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === text);

/** The Session access tab as the main window's Settings dialog draws it. */
async function sessionAccessTab() {
  await import('../App');
  const { pluginRegistry } = await import('../plugins');
  const tab = pluginRegistry.workbench.items('workbench:settings-tab').find(t => t.id === 'session-access');
  expect(tab).toBeDefined();
  await act(async () => root.render(<>{tab!.render()}</>));
  await flush();
}

beforeEach(async () => {
  vi.clearAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const { agents } = await import('../agents');
  agents.store.setState({ enabled: null, entries: [], folders: [], watching: false });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

describe('Settings → Session access', () => {
  it('turns reading agent documents off, and the scan it kept goes', async () => {
    await sessionAccessTab();
    // It asked the backend whether reading is on
    expect(getAgentWorkspace).toHaveBeenCalled();
    expect(host.textContent).toContain('Agent documents');
    expect(host.textContent).toContain('Reading is on');
    await act(async () => button('Stop reading agent documents')!.click()); await flush();
    expect(disableAgentWorkspace).toHaveBeenCalledTimes(1);
    const { agents } = await import('../agents');
    expect(agents.store.getState()).toMatchObject({ enabled: false, entries: [] });
    expect(host.textContent).toContain('Reading is off');
  });

  it('stays off when a scan begun before Stop answers after it', async () => {
    await sessionAccessTab();
    const { agents } = await import('../agents');
    const { refreshAgents } = await import('@lambda-house/agents');
    const { reader } = await import('../readerHost');
    // A scan under way (an agent writes files while the Memory pane is open), its answer held
    let release!: (answer: Awaited<ReturnType<typeof getAgentWorkspace>>) => void;
    vi.mocked(getAgentWorkspace).mockImplementationOnce(() => new Promise(resolve => { release = resolve; }));
    const late = refreshAgents(agents, reader);
    await act(async () => button('Stop reading agent documents')!.click()); await flush();
    expect(disableAgentWorkspace).toHaveBeenCalledTimes(1);
    // The backend's answer as it was when the scan began: on, with what it found
    await act(async () => { release({ enabled: true, entries: [{ path: '/work/repo/CLAUDE.md', kind: 'instructions', title: 'CLAUDE.md', description: null, group: 'Claude Code', scope: 'project', modified: 1, unread: false, isNew: false, folder: '/work/repo' }], folders: ['/work/repo'], watching: true }); await late; });
    await flush();
    expect(agents.store.getState()).toMatchObject({ enabled: false, entries: [], watching: false });
    expect(host.textContent).toContain('Reading is off');
    // Turned on again, a scan counts
    vi.mocked(getAgentWorkspace).mockResolvedValue({ enabled: true, entries: [], folders: [], watching: true });
    await act(async () => button('Read agent documents')!.click()); await flush();
    expect(host.textContent).toContain('Reading is on');
  });

  it('turns it on only through the backend’s own question', async () => {
    vi.mocked(getAgentWorkspace).mockResolvedValue({ enabled: false, entries: [], folders: [], watching: false });
    await sessionAccessTab();
    expect(button('Stop reading agent documents')).toBeUndefined();
    await act(async () => button('Read agent documents')!.click()); await flush();
    expect(enableAgentWorkspace).toHaveBeenCalledTimes(1);
  });
});
