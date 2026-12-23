// @vitest-environment happy-dom
import { act, useState, type ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Workbench } from '@lambda-house/workbench';
import type { Resumable } from '../utils/harness';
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
  act(() => { root.unmount(); mgr.dispose(); pluginRegistry.unregister('surface'); });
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

/** The window with the palette open. Sessions, which draws the overlays, stands in as a surface of its own */
const palette = async () => {
  const Overlays = () => <>{pluginRegistry.getGlobalOverlays().map((o) => <div key={o.id}>{o.render({} as never)}</div>)}</>;
  act(() => pluginRegistry.workbench.register({ id: 'surface', name: 'Surface', required: true, setup: (api) => api.contribute('workbench:surface', { id: 'sessions', label: 'Sessions', render: () => <Overlays /> }) }));
  act(() => root.render(
    <Workbench registry={pluginRegistry.workbench} surface="sessions" onSurface={() => {}} commandContext={() => null} useCommandContext={() => null}
      menu={[{ id: 'app.command', label: 'A command', run: () => {} }]} palette={{ open: true, onOpenChange: () => {} }} settings={{ open: false, onOpenChange: () => {} }} />,
  ));
  await settle();
};
const search = (query: string) => act(async () => {
  const input = document.querySelector<HTMLInputElement>('.cmd-search__input')!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, query);
  input.dispatchEvent(new Event('input', { bubbles: true }));
});
// Without the built-in command panel's own groups
const found = () => [...document.querySelectorAll('.cmd-group:is([aria-label="Mode"], [aria-label="Commands"]) .cmd-item__label')].map((l) => l.textContent);

it('lists what a plugin finds in the palette, by the query and its own state', async () => {
  let more!: (n: number) => void;
  await read('2', (api) => api.registerPaletteProvider({ id: 'mode-items', order: 1, useResults: (query) => {
    const [count, setCount] = useState(1);
    more = setCount;
    return { items: Array.from({ length: count }, (_, i) => ({ id: `i${i}`, group: 'Mode', label: `${query}#${i}`, run: () => {} })), toolbar: <b data-filter>all</b> };
  } }));
  await palette();
  expect(found()).toEqual(['#0', 'A command']);
  expect(document.querySelector('.cmd-subbar [data-filter]')).not.toBeNull();
  await search('comm');
  expect(found()).toEqual(['comm#0', 'A command']);
  act(() => more(2));
  expect(found()).toEqual(['comm#0', 'comm#1', 'A command']);
});

const inPalette: Array<[string, (query: string) => ReturnType<Parameters<PluginApi['registerPaletteProvider']>[0]['useResults']>]> = [
  ['its hook throws', () => { throw new Error('no such pane'); }],
  // Fewer hooks than the render before: React blames the component that called them
  ['its hook throws on a later query, before its other hooks', (query) => {
    if (query) throw new Error('no such pane');
    useState(0);
    return { items: [] };
  }],
  ['it answers with no list', () => ({}) as never],
  ['a row it made throws', () => ({ items: [{ id: 'x', group: 'Mode', label: 'x', row: <Boom />, run: () => {} }] })],
  ['its filters throw', () => ({ items: [], toolbar: <Boom /> })],
];
it.each(inPalette)('keeps the palette and the window when %s', async (_, useResults) => {
  await read('2', (api) => api.registerPaletteProvider({ id: 'mode-items', useResults }));
  await palette();
  await search('comm');
  expect(found()).toEqual(['A command']);
  expect(fullUi()).not.toBeNull();
  expect(mgr.getSnapshot().errors.get('ext-mode')).toMatch(/^crashed while drawing: /);
  expect(mgr.getSnapshot().loaded.has('ext-mode')).toBe(false);
});

it.each(['registerTopTab', 'registerSettingsTab', 'registerEmptyAction'] as const)('keeps the window when the icon given to %s throws', async (register) => {
  await read('2', (api) => (api[register] as (x: object) => void)({ id: 'mode-x', label: 'Mode', title: 'Mode', subtitle: '', icon: <Boom />, render: () => null, onClick: () => {} }));
  const icons = [...pluginRegistry.getTopTabs(), ...pluginRegistry.getSettingsTabs(), ...pluginRegistry.getEmptyActions()].filter((x) => x.id === 'mode-x');
  expect(icons).toHaveLength(1);
  act(() => root.render(<p>Still here{icons[0].icon}</p>));
  expect(host.textContent).toBe('Still here');
  expect(mgr.getSnapshot().errors.get('ext-mode')).toContain('no such pane');
});

it('takes no error and nothing but words from what a plugin says of past sessions', async () => {
  const past = { id: 's' } as Resumable;
  const say = () => pluginRegistry.getSessionEnrichers().map((e) => e.enrichResumable?.(past));
  await read('2', (api) => api.registerSessionEnricher({ id: 'mode-tags', enrichResumable: () => ({ role: { evil: 1 } as never, tags: ['ok', 7 as never] }) }));
  expect(say()).toEqual([{ role: undefined, tags: ['ok'] }]);
  expect(mgr.getSnapshot().errors.size).toBe(0);

  await read('3', (api) => api.registerSessionEnricher({ id: 'mode-tags', enrichResumable: () => { throw new Error('no such pane'); } }));
  expect(say()).toEqual([null]);
  await settle();
  expect(mgr.getSnapshot().errors.get('ext-mode')).toContain('no such pane');
  expect(say()).toEqual([]);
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

it('draws a new version afresh, though it calls other hooks than the one before', async () => {
  await read('2', (api) => api.registerAppWrapper({ id: 'mode', wrap: () => { useState(0); return <p>One hook</p>; } }));
  expect(host.textContent).toBe('One hook');
  await read('3', (api) => api.registerAppWrapper({ id: 'mode', wrap: () => { useState(0); const [n] = useState('Two'); return <p>{n} hooks</p>; } }));
  expect(host.textContent).toBe('Two hooks');
  expect(mgr.getSnapshot().errors.size).toBe(0);
});

it('blames no plugin for an error of the app drawn inside it', async () => {
  const own = new Error('the app is broken');
  let fail!: (always?: boolean) => void;
  let always = false;
  const Flaky = () => {
    const [bad, setBad] = useState(false);
    fail = (still = false) => { always = still; setBad(true); };
    if (bad || always) throw own;
    return <b>app</b>;
  };
  await read('2', (api) => {
    api.registerAppWrapper({ id: 'mode', wrap: (app) => <section>{app}</section> });
    api.overrideComponent('live:sidebar', (ctx) => <section>{ctx.defaultRender()}</section>);
  });
  const inPlugin = [
    () => pluginRegistry.getAppWrappers().filter((w) => w.id === 'mode').reduce<ReactNode>((app, w) => w.wrap(app), <Flaky />),
    () => pluginRegistry.getOverride('live:sidebar')!({ controller: {} as never, defaultRender: () => <Flaky /> }),
  ];
  for (const [i, draw] of inPlugin.entries()) {
    for (const still of [false, true]) {
      always = false;
      const box = document.createElement('div');
      const other = createRoot(box, { onCaughtError: () => {} });
      act(() => other.render(draw()));
      const error = (now?: boolean) => { try { act(() => fail(now)); } catch (e) { return e; } return null; };
      // Gone when drawn afresh: the plugin's UI stays, and the window
      if (!still) {
        expect(error(), `${i}`).toBeNull();
        expect(box.innerHTML).toBe('<section><b>app</b></section>');
      }
      // Still there, or there again: out as it was thrown, as without the plugin
      expect(error(still), `${i} ${still}`).toBe(own);
      act(() => other.unmount());
    }
  }
  await settle();
  expect(mgr.getSnapshot().errors.size).toBe(0);
  expect(mgr.getSnapshot().loaded.has('ext-mode')).toBe(true);
});
