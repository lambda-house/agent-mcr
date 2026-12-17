// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ConnectionsDialog } from './ConnectionsDialog';
import { JournalProvider, type JournalHost } from './host';
import type { Connections, ConnectionStatus } from './sessions';
import { createJournalStore } from './store';

const NONE: ConnectionStatus = { jiraSite: '', jiraReady: false, memoryUrl: '', memoryReady: false };

let root: Root; let container: HTMLDivElement;

/** The dialog asks its host for the connections only. */
async function render(connections: () => Promise<ConnectionStatus>) {
  const configure = vi.fn(async (_connections: Connections) => {});
  const host = { connections, configure } as Partial<JournalHost> as JournalHost;
  const store = createJournalStore({ storage: null, name: 'journal' });
  await act(async () => root.render(<JournalProvider journal={{ store, host }}><ConnectionsDialog close={() => {}} /></JournalProvider>));
  return configure;
}
const values = () => Object.fromEntries([...container.querySelectorAll('label')].map((l) => [l.textContent, l.querySelector('input')!.value]));
const save = () => act(async () => [...container.querySelectorAll('button')].find((b) => b.textContent === 'Save connections')!.click());

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement('div');
  document.body.appendChild(container);
  root = createRoot(container);
});
afterEach(async () => { await act(async () => root.unmount()); container.remove(); });

describe('the connections dialog', () => {
  it('starts empty, before the host answers and when it has no connections', async () => {
    const empty = { 'Jira site': '', 'Account email': '', 'API token': '', 'Memory MCP endpoint': '', 'Access token': '' };
    let answer!: (status: ConnectionStatus) => void;
    const configure = await render(() => new Promise((resolve) => { answer = resolve; }));
    expect(values()).toEqual(empty);
    await act(async () => answer(NONE));
    expect(container.querySelector('[role="status"]')?.textContent).toContain('not configured');
    expect(values()).toEqual(empty);
    await save();
    expect(configure).toHaveBeenCalledWith({ jiraSite: '', jiraEmail: '', jiraToken: '', memoryUrl: '', memoryToken: '' });
  });

  it('stays empty when the host cannot say', async () => {
    await render(async () => { throw 'No session access'; });
    expect(container.querySelector('[role="status"]')?.textContent).toBe('No session access');
    expect(values()).toMatchObject({ 'Jira site': '', 'Memory MCP endpoint': '' });
  });

  it('shows and saves the addresses the host supplies', async () => {
    const jiraSite = 'https://example.atlassian.net'; const memoryUrl = 'https://memory.example.com/mcp';
    const configure = await render(async () => ({ jiraSite, jiraReady: true, memoryUrl, memoryReady: true }));
    expect(values()).toMatchObject({ 'Jira site': jiraSite, 'Memory MCP endpoint': memoryUrl });
    await save();
    expect(configure).toHaveBeenCalledWith(expect.objectContaining({ jiraSite, memoryUrl }));
  });
});
