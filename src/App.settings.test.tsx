// @vitest-environment happy-dom
// Settings → Memories as this app assembles it (App.tsx): the memory service's
// connection behind its feature, and no "User memories" list (MCR-470).
import { act, type ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import './App';
import { pluginRegistry } from './plugins';
import { useFeatures, type FeaturesStatus } from './utils/features';

vi.mock('@tauri-apps/api/core', async importOriginal => ({ ...await importOriginal<object>(), invoke: vi.fn() }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const status = (on: boolean): FeaturesStatus => ({
  preset: 'stable', chosen: true,
  features: [{ id: 'memory', channel: 'alpha', label: 'Memory for agents', summary: 'A memory service you connect.', on, inUse: false, own: null }],
});

let host: HTMLDivElement; let root: Root;
beforeEach(() => {
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  vi.mocked(invoke).mockReset().mockImplementation(async command => {
    if (command === 'memory_status') return { state: 'disconnected', on: false, endpoint: '', since: 0, defaultMemory: '', problem: null };
    throw new Error(`no backend for ${command}`);
  });
});
afterEach(() => { act(() => root.unmount()); host.remove(); useFeatures.setState({ status: null }); });

const showMemories = async (on: boolean) => {
  useFeatures.setState({ status: status(on) });
  const tab = pluginRegistry.workbench.items('workbench:settings-tab').find(t => t.id === 'memories');
  await act(async () => root.render(tab?.render() as ReactNode));
  await act(async () => {});
};
const noUserMemories = () => {
  expect(host.textContent).not.toMatch(/user memories|agent memories|enable memory access/i);
  // The list asks for its grant as soon as it is drawn
  expect(vi.mocked(invoke).mock.calls.map(c => c[0])).not.toContain('session_memory_access');
};

it('shows the memory connection and no user memories', async () => {
  await showMemories(true);
  expect(host.querySelector('input[aria-label="Use memory"]')).not.toBeNull();
  noUserMemories();
});

it('is no empty page while memory is off: it says so and offers to turn it on', async () => {
  await showMemories(false);
  expect(host.textContent).toContain('Memory for agents Experimental is off.');
  expect([...host.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Turn it on']);
  expect(host.textContent).toContain('Settings → Features');
  noUserMemories();
});
