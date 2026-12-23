// @vitest-environment happy-dom
import { act, type ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from 'vitest';
import { Workbench } from '@lambda-house/workbench';
import { createPlugin, pluginRegistry, type PluginApi } from './index';
import { reportPluginStatus, type ReportedPlugin } from './report';
import { RuntimePluginManager, type UiPluginView } from './runtime';
import { usePluginState } from './pluginState';
import { SHIPPED_PLUGINS } from './shipped';

// Spatial Grid Mode as the app ships it (MCR-686): the real entry of
// shipped.ts over a stand-in for the plugin's module, so that a test sees
// when that module is evaluated.

const ID = 'spatial-grid';
const shipped = vi.hoisted(() => ({ evaluated: 0, setup: (_api: unknown): void | (() => void) => {} }));
vi.mock('../../plugins/spatial-grid/plugin', () => {
  shipped.evaluated++;
  return { plugin: { id: 'spatial-grid', name: 'Spatial Grid Mode', setup: (api: unknown) => shipped.setup(api) } };
});
vi.mock('../../plugins/spatial-grid/spatial-grid.css?inline', () => ({ default: '.sg-shell{}' }));
vi.mock('@ui-sdk/core/web.css?inline', () => ({ default: '.controls{}' }));

let host: HTMLDivElement; let root: Root; let mgr: RuntimePluginManager;
let loads: MockInstance;
/** The backend: whether Runtime plugins is on, and what lies in the plugins folder */
let featureOn: boolean; let folder: UiPluginView[]; let unreadable: string;
let changed: (id: string) => void; let policy: () => void;
/** What the person's copies do when they are set up, and which were imported */
let theirs: (api: PluginApi) => void | (() => void); let imported: string[];

const copy = (id = ID, approved = true): UiPluginView => ({
  manifest: { id, name: 'Mine', version: '9', hostApi: '0', dev: true, defaultDisabled: true },
  digest: 'd', approvedDigest: approved ? 'd' : undefined, code: approved ? `code of ${id}` : undefined, css: approved ? '.mine{}' : undefined,
});
const wrap = (text: ReactNode) => (api: PluginApi) => api.registerAppWrapper({ id: 'mode', wrap: () => text });
const manager = (over: ConstructorParameters<typeof RuntimePluginManager>[0] = {}) => new RuntimePluginManager({
  listBundles: async () => ({ dir: '/plugins', enabled: featureOn, plugins: featureOn ? folder : [], errors: [] }),
  readBundle: async (id) => {
    if (unreadable === id) throw new Error('missing index.js');
    return (featureOn && folder.find((p) => p.manifest.id === id)) || null;
  },
  onChanged: async (handler) => { changed = handler; return () => {}; },
  onPolicy: async (handler) => { policy = handler; return () => {}; },
  importBlob: async (code, id) => { imported.push(code); return { plugin: createPlugin({ id, name: 'Mine', defaultDisabled: true, setup: (api) => theirs(api) }) }; },
  ...over,
});
const settle = () => act(async () => { for (let i = 0; i < 10; i++) await new Promise((done) => setTimeout(done, 0)); });
const start = async () => { void mgr.start(); await settle(); };
const notice = async () => { changed(ID); await settle(); };
const switchTo = async (on: boolean) => { act(() => pluginRegistry.setEnabled(ID, on)); await settle(); };
const styles = () => [...document.querySelectorAll(`style[data-mcr-plugin="${ID}"]`)].map((s) => s.textContent);
const listed = () => pluginRegistry.listPlugins().filter((p) => p.id === ID || p.id === 'rex-mode').map((p) => [p.id, p.enabled]);
const FULL = 'full window';

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(console, 'error').mockImplementation(() => {});
  localStorage.clear();
  loads = vi.spyOn(SHIPPED_PLUGINS[0], 'load');
  featureOn = false; folder = []; unreadable = ''; imported = [];
  shipped.setup = (api) => wrap('shipped')(api as PluginApi);
  theirs = wrap('mine');
  host = document.createElement('div'); document.body.append(host);
  root = createRoot(host, { onCaughtError: () => {}, onUncaughtError: () => {} });
  pluginRegistry.workbench.register({ id: 'surface', name: 'Surface', required: true, setup: (api) => api.contribute('workbench:surface', { id: 'sessions', label: 'Sessions', render: () => <p>{FULL}</p> }) });
  act(() => root.render(
    <Workbench registry={pluginRegistry.workbench} surface="sessions" onSurface={() => {}} menu={[]} commandContext={() => null}
      useCommandContext={() => null} settings={{ open: false, onOpenChange: () => {} }} />,
  ));
  mgr = manager();
});
afterEach(() => {
  act(() => { pluginRegistry.setEnabled(ID, false); root.unmount(); mgr.dispose(); pluginRegistry.unregister('surface'); });
  host.remove();
  vi.restoreAllMocks();
});

it('is a switch, off, with nothing of it loaded', async () => {
  await start();
  expect(listed()).toEqual([[ID, false]]);
  // First in this file: a module is evaluated once
  expect([shipped.evaluated, loads.mock.calls, styles(), pluginRegistry.getAppWrappers()]).toEqual([0, [], [], []]);
  expect(host.textContent).toContain(FULL);
});

it('runs once it is switched on, with no feature, no approval and nothing in the folder, and leaves nothing running when it is off again', async () => {
  const cleanup = vi.fn();
  shipped.setup = (api) => { wrap('shipped')(api as PluginApi); return cleanup; };
  await start();
  await switchTo(true);
  expect(host.textContent).toBe('shipped');
  expect(styles()).toEqual(['.sg-shell{}.controls{}']);
  await switchTo(false);
  expect(host.textContent).toContain(FULL);
  expect([cleanup.mock.calls.length, styles()]).toEqual([1, []]);
  await switchTo(true);
  expect(host.textContent).toBe('shipped');
  expect([shipped.evaluated, loads.mock.calls.length, imported]).toEqual([1, 1, []]);
});

it('is not switched on by a load that ends after it was switched off', async () => {
  let arrive!: (code: Awaited<ReturnType<(typeof SHIPPED_PLUGINS)[0]['load']>>) => void;
  loads.mockReturnValueOnce(new Promise((done) => { arrive = done; }));
  await start();
  await switchTo(true);
  await switchTo(false);
  arrive({ plugin: createPlugin({ id: ID, name: '', setup: wrap('late') }), css: '.late{}' });
  await settle();
  expect(listed()).toEqual([[ID, false]]);
  expect(host.textContent).toContain(FULL);
  expect(styles()).toEqual([]);
});

it('runs also when the plugins folder cannot be listed', async () => {
  mgr = manager({ listBundles: async () => { throw new Error('no backend'); } });
  await start();
  await switchTo(true);
  expect(host.textContent).toBe('shipped');
});

it('gives way to an approved copy without being loaded first, under the one switch', async () => {
  pluginRegistry.setEnabled(ID, true);
  featureOn = true; folder = [copy()];
  let list!: () => void;
  const listing = new Promise<void>((done) => { list = done; });
  mgr = manager({ listBundles: async () => { await listing; return { dir: '/plugins', enabled: true, plugins: folder, errors: [] }; } });
  await start();
  // Which one is to run is not known yet
  expect(loads).not.toHaveBeenCalled();
  list();
  await settle();
  expect(host.textContent).toBe('mine');
  expect(styles()).toEqual(['.mine{}']);
  expect(loads).not.toHaveBeenCalled();
  expect(listed()).toEqual([[ID, true]]);
  await switchTo(false);
  expect(host.textContent).toContain(FULL);
  folder = [];
  await notice();
  expect(listed()).toEqual([[ID, false]]);
  await switchTo(true);
  expect(host.textContent).toBe('shipped');
});

const back: Array<[string, () => void | Promise<void>]> = [
  ['its approval is revoked, as unlinking does too', () => { folder = [copy(ID, false)]; return notice(); }],
  ['its files go', () => { folder = []; return notice(); }],
  ['Runtime plugins is switched off', async () => { featureOn = false; policy(); await settle(); }],
  ['its files cannot be read', () => { unreadable = ID; return notice(); }],
  ['its next version fails in setup', () => { folder = [{ ...copy(), digest: 'e', approvedDigest: 'e' }]; theirs = () => { throw new Error('boom'); }; return notice(); }],
  ['its next version is no plugin', () => { folder = [{ ...copy(), manifest: { ...copy().manifest, hostApi: '7' }, digest: 'e', approvedDigest: 'e' }]; return notice(); }],
  ['it crashes', () => { folder = [{ ...copy(), digest: 'e', approvedDigest: 'e' }]; theirs = (api) => { const Boom = () => { throw new Error('boom'); }; wrap(<Boom />)(api); }; return notice(); }],
];
it.each(back)('comes back, still on, when %s, and gives way again to a good approved copy', async (_, end) => {
  featureOn = true; folder = [copy()];
  await start();
  await switchTo(true);
  expect(host.textContent).toBe('mine');
  await end();
  expect(host.textContent).toBe('shipped');
  expect(styles()).toEqual(['.sg-shell{}.controls{}']);
  expect(listed()).toEqual([[ID, true]]);
  expect(mgr.getSnapshot().shippedErrors.size).toBe(0);

  featureOn = true; unreadable = ''; theirs = wrap('mine again');
  folder = [{ ...copy(), digest: 'f', approvedDigest: 'f' }];
  policy();
  await settle();
  expect(host.textContent).toBe('mine again');
  expect(styles()).toEqual(['.mine{}']);
});

it('runs, still switched on, when an approved copy fails as it is switched on', async () => {
  featureOn = true; folder = [copy()]; theirs = () => { throw new Error('boom'); };
  await start();
  await switchTo(true);
  expect(host.textContent).toBe('shipped');
  expect(mgr.getSnapshot().errors.get(ID)).toContain('boom');
  expect(JSON.parse(localStorage.getItem('agent-mcr:enabled-plugins')!)).toContain(ID);
});

it('gives an unapproved copy with its id nothing, and loses nothing to it', async () => {
  let set!: (s: string) => void;
  const Kept = () => { const [text, change] = usePluginState(ID, 'text', 'shipped'); set = change; return text; };
  shipped.setup = (api) => wrap(<Kept />)(api as PluginApi);
  featureOn = true;
  await start();
  await switchTo(true);
  act(() => set('where I was'));
  folder = [copy(ID, false)];
  await notice();
  folder = [];
  await notice();
  expect(host.textContent).toBe('where I was');
  expect(imported).toEqual([]);
  expect(mgr.getSnapshot().loaded.size).toBe(0);
});

it('never runs an old copy under the former id, approved or trusted, and says what to do with it', async () => {
  featureOn = true; folder = [{ ...copy('rex-mode'), trusted: true }];
  await start();
  act(() => pluginRegistry.setEnabled('rex-mode', true));
  await switchTo(true);
  changed('rex-mode');
  await settle();
  expect(host.textContent).toBe('shipped');
  expect(imported).toEqual([]);
  expect(listed()).toEqual([[ID, true]]);
  expect(mgr.getSnapshot().errors.get('rex-mode')).toContain('delete the folder rex-mode in /plugins');
});

it('leaves the full window when the shipped one crashes over what an older version kept, says so, and runs again off and on', async () => {
  localStorage.setItem('spatial-grid.grid-layout', '{"cards":7}');
  const Grid = () => { const { cards } = JSON.parse(localStorage.getItem('spatial-grid.grid-layout')!); return cards.map(() => 'card'); };
  shipped.setup = (api) => wrap(<Grid />)(api as PluginApi);
  const sent: ReportedPlugin[][] = [];
  await start();
  const stop = reportPluginStatus({ send: async (rows) => { sent.push(rows); }, runtime: mgr, delayMs: 0 });
  await switchTo(true);
  expect(host.textContent).toContain(FULL);
  expect(styles()).toEqual([]);
  expect(mgr.getSnapshot().shippedErrors.get(ID)).toMatch(/^crashed while drawing: /);
  expect(sent[sent.length - 1].find((p) => p.id === ID)).toMatchObject({ source: 'built-in', enabled: true, loaded: false });
  stop();

  localStorage.setItem('spatial-grid.grid-layout', '{"cards":[1]}');
  await switchTo(false);
  await switchTo(true);
  expect(host.textContent).toBe('card');
  expect(mgr.getSnapshot().shippedErrors.size).toBe(0);
});
