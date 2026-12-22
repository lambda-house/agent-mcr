// @vitest-environment happy-dom
import { act, type ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Workbench } from '@lambda-house/workbench';
import { createPlugin, pluginRegistry, type McrPlugin, type PluginApi } from './index';
import { reportPluginStatus, type ReportedPlugin } from './report';
import { RuntimePluginManager, type UiPluginView } from './runtime';

// A plugin that throws while it draws, not in setup (MCR-685): without a
// boundary React takes the whole window away, and with it Settings.

let host: HTMLDivElement; let root: Root; let mgr: RuntimePluginManager;
let view: UiPluginView; let setup: McrPlugin['setup'];
let changed: (id: string) => void;

const version = (v: string): UiPluginView => ({
  manifest: { id: 'ext-mode', name: 'Mode', version: v, hostApi: '0', dev: true }, digest: v, approvedDigest: v, code: '//',
});
const Boom = (): ReactNode => { throw new Error('no such pane'); };
const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });
const read = async (v: string, next: McrPlugin['setup']) => {
  view = version(v); setup = next;
  changed('ext-mode');
  await settle();
};
const fullUi = () => host.querySelector('button[title="Settings"]');

beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(console, 'error').mockImplementation(() => {});
  host = document.createElement('div'); document.body.append(host);
  root = createRoot(host, { onCaughtError: () => {}, onUncaughtError: () => {} });
  mgr = new RuntimePluginManager({
    listBundles: async () => ({ dir: '/p', enabled: true, plugins: [view], errors: [] }),
    readBundle: async () => view,
    onChanged: async (handler) => { changed = handler; return () => {}; },
    onPolicy: async () => () => {},
    importBlob: async () => ({ plugin: createPlugin({ id: 'ext-mode', name: 'Mode', setup: (api) => setup(api) }) }),
  });
  view = version('1'); setup = (api) => api.registerAppWrapper({ id: 'mode', wrap: () => <p>Simple mode</p> });
  await mgr.start();
  act(() => root.render(
    <Workbench registry={pluginRegistry.workbench} surface="none" onSurface={() => {}} menu={[]} commandContext={() => null}
      useCommandContext={() => null} settings={{ open: false, onOpenChange: () => {} }} />,
  ));
});

afterEach(() => {
  act(() => { root.unmount(); mgr.dispose(); });
  host.remove();
  vi.restoreAllMocks();
});

const crashing: Array<[string, (api: PluginApi) => void]> = [
  ['a component of the wrapper', (api) => api.registerAppWrapper({ id: 'mode', wrap: (c) => <><Boom />{c}</> })],
  ['the wrap function itself', (api) => api.registerAppWrapper({ id: 'mode', wrap: () => { throw new Error('no such pane'); } })],
  ['a window tool', (api) => api.registerWindowTool({ id: 'mode-tool', render: () => <Boom /> })],
];

it.each(crashing)('falls back to the full UI when %s throws, says why, and loads the next good version', async (_, broken) => {
  expect(host.textContent).toBe('Simple mode');
  const sent: ReportedPlugin[][] = [];
  const stop = reportPluginStatus({ send: async (rows) => { sent.push(rows); }, runtime: mgr, delayMs: 0 });

  await read('2', broken);
  expect(fullUi()).not.toBeNull();
  expect(mgr.getSnapshot().loaded.has('ext-mode')).toBe(false);
  expect(mgr.getSnapshot().errors.get('ext-mode')).toBe('crashed while drawing: no such pane');
  // Agents read it from the window's report
  await act(async () => { await new Promise((done) => setTimeout(done, 5)); });
  expect(sent[sent.length - 1].find((p) => p.id === 'ext-mode')).toMatchObject({ source: 'external', loaded: false, error: 'crashed while drawing: no such pane' });
  stop();

  await read('3', (api) => api.registerAppWrapper({ id: 'mode', wrap: () => <p>Simple mode again</p> }));
  expect(host.textContent).toBe('Simple mode again');
  expect(mgr.getSnapshot().errors.size).toBe(0);
});

it('does not run the crashed files again on every notice, only when asked to', async () => {
  const setups = vi.fn((api: PluginApi) => api.registerAppWrapper({ id: 'mode', wrap: () => <Boom /> }));
  await read('2', setups);
  expect(setups).toHaveBeenCalledTimes(1);
  changed('ext-mode');
  await settle();
  await act(async () => { await mgr.loadAll(); });
  expect(setups).toHaveBeenCalledTimes(1);
  expect(mgr.getSnapshot().errors.get('ext-mode')).toContain('no such pane');

  setup = (api) => api.registerAppWrapper({ id: 'mode', wrap: () => <p>Works now</p> });
  await act(async () => { await mgr.retry('ext-mode'); });
  expect(host.textContent).toBe('Works now');
});
