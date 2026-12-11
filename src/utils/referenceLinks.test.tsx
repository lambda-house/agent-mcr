// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { HARNESS_PREFERENCES_CHANGED } from './harness';
import { referenceLinksApi, useReferenceMatchers } from './referenceLinks';
import type { ReferenceMatcher, ReferenceSettings } from './terminalLinks';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const SET: ReferenceSettings = {
  jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR'] }],
  repos: [{ folder: '/work/agent-mcr', kind: 'github', url: 'https://github.com/lambda-house/agent-mcr' }],
};
let root: Root; let host: HTMLDivElement;
let of: (cwd: string) => ReferenceMatcher | null = () => null;
function Probe() { of = useReferenceMatchers(); return null; }
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const urls = (cwd: string, text: string) => of(cwd)?.(text).map(l => l.url) ?? null;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

// One test: the watch is the module's, set up once for the window
it('gives each folder the matcher of the setting, keeps it until the setting changes, and reads again when the window comes back', async () => {
  vi.mocked(invoke).mockResolvedValue({ settings: { jira: [], repos: [] } });
  await act(async () => root.render(<Probe/>)); await flush();
  expect(invoke).toHaveBeenCalledWith('harness_reference_links', {});
  // Nothing set: no terminal looks for anything
  expect(of('/work/agent-mcr')).toBeNull();

  vi.mocked(invoke).mockResolvedValue({ settings: SET });
  await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
  expect(urls('/work/agent-mcr/wt/x', 'MCR-1 #2')).toEqual(['https://teob.atlassian.net/browse/MCR-1', 'https://github.com/lambda-house/agent-mcr/issues/2']);
  // Another folder has the tickets only
  expect(urls('/work/other', 'MCR-1 #2')).toEqual(['https://teob.atlassian.net/browse/MCR-1']);
  // The same folder keeps its function over a read that changed nothing, so its terminal is left alone
  const before = of('/work/agent-mcr');
  await act(async () => { window.dispatchEvent(new Event(HARNESS_PREFERENCES_CHANGED)); }); await flush();
  expect(of('/work/agent-mcr')).toBe(before);

  // A read that fails keeps what was read before
  vi.mocked(invoke).mockRejectedValue('The harness service is not running.');
  await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
  expect(of('/work/agent-mcr')).toBe(before);

  // A save is seen at once, by every terminal
  vi.mocked(invoke).mockImplementation(async (_, args) => ({ settings: (args as { settings: ReferenceSettings }).settings }));
  await act(async () => { await referenceLinksApi.save({ jira: [], repos: SET.repos }); });
  expect(invoke).toHaveBeenLastCalledWith('harness_reference_links', { settings: { jira: [], repos: SET.repos } });
  expect(urls('/work/agent-mcr', 'MCR-1 #2')).toEqual(['https://github.com/lambda-house/agent-mcr/issues/2']);
  expect(of('/work/other')).toBeNull();
  // The remotes of a folder are asked by session id
  await referenceLinksApi.suggest('a27f56d8749b').catch(() => {});
  expect(invoke).toHaveBeenLastCalledWith('harness_reference_links_suggest', { id: 'a27f56d8749b' });
});
