// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { createPlugin, pluginRegistry } from '../plugins';
import { runtimePlugins, RuntimePluginManager, type UiPluginView } from '../plugins/runtime';
import { useFeatures, type FeaturesStatus } from '../utils/features';
import { HARNESS_PREFERENCES_CHANGED } from '../utils/harness';
import type { LinkDefaults, LinkSnapshot, PluginLink, PluginLinksSnapshot } from '../utils/pluginLinks';
import { PluginsPage } from './PluginsPage';
import { POLL_INTERVAL_MS } from './usePluginLinks';

// The page needs its switch, not its workspace
vi.mock('../../plugins/spatial-grid/plugin', () => ({ plugin: { id: 'spatial-grid', name: 'Spatial Grid Mode', setup: () => {} } }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock('@tauri-apps/api/core', async importOriginal => ({ ...await importOriginal<object>(), invoke: vi.fn() }));

const feature = (on: boolean): FeaturesStatus => ({
  preset: 'beta', chosen: true,
  features: [{ id: 'runtime-plugins', channel: 'alpha', label: 'Runtime plugins', summary: 'Full access.', on, inUse: false, own: null }],
});
const plugin = (id: string, digest: string, approvedDigest?: string): UiPluginView => ({
  manifest: { id, name: `Name of ${id}`, version: '1', hostApi: '0', dev: true }, digest, approvedDigest,
});
const LINK: PluginLink = { id: 'demo', sourceDir: '/repo/plugins/demo', buildCommand: 'npm run plugin:build demo', buildCwd: '/repo' };
const linked = (over: Partial<LinkSnapshot> = {}): LinkSnapshot => ({ ...LINK, status: { state: 'ok', output: 'built', lastBuildAt: 1000, durationMs: 420 }, ...over });

let host: HTMLDivElement; let root: Root;
let on: boolean; let plugins: UiPluginView[]; let links: PluginLinksSnapshot;
/** What a backend command answers instead */
let answers: Record<string, () => Promise<unknown>>;
const called = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd).map(([, args]) => args);
const saved = () => called('harness_plugin_links').filter((args) => (args as { links?: unknown }).links !== undefined);

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  on = true; plugins = []; links = { links: [] }; answers = {};
  vi.mocked(invoke).mockReset().mockImplementation(async (cmd, args) => {
    if (answers[cmd]) return answers[cmd]();
    if (cmd === 'features_status') return feature(on);
    if (cmd === 'ui_plugins_list') return { dir: '/config/plugins', enabled: on, plugins: on ? plugins : [], errors: [] };
    if (cmd === 'ui_plugin_read') return plugins.find(p => p.manifest.id === (args as { id: string }).id) ?? null;
    if (cmd === 'harness_plugin_links') {
      const next = (args as { links?: PluginLink[] }).links;
      if (next) links = { links: next.map(l => ({ ...l, status: { state: 'idle', output: '' } })) };
      return links;
    }
    if (cmd === 'harness_plugin_links_rebuild') return links;
    return undefined;
  });
});
afterEach(() => {
  act(() => { root.unmount(); runtimePlugins.dispose(); });
  host.remove(); useFeatures.setState({ status: null }); vi.useRealTimers();
});

const show = async (load = () => runtimePlugins.loadAll()) => {
  useFeatures.setState({ status: feature(on) });
  await act(async () => { await load(); root.render(<PluginsPage />); });
};
const poll = () => act(async () => { await vi.advanceTimersByTimeAsync(POLL_INTERVAL_MS); });
const card = (id: string) => host.querySelector<HTMLElement>(`[data-plugin="${id}"]`)!;
const button = (text: string, within: Element = host) => {
  const found = [...within.querySelectorAll('button')].find(b => b.textContent === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = (el: HTMLElement) => act(async () => el.click());
const toggle = (label: string) => host.querySelector<HTMLInputElement>(`input[type="checkbox"][aria-label="${label}"]`)!;
const type = (label: string, value: string) => act(async () => {
  const input = host.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value);
  input.dispatchEvent(new Event('input', { bubbles: true }));
});

it('shows a linked plugin once, with its approval, its source and its build, and the technical parts under Details', async () => {
  plugins = [plugin('demo', 'digest-2', 'digest-1')]; links = { links: [linked()] };
  await show();
  expect(host.querySelectorAll('[data-plugin]')).toHaveLength(1);
  const demo = card('demo');
  expect(demo.getAttribute('aria-labelledby')).toBe(demo.querySelector('.settings-plugin-name')!.id);
  expect(demo.textContent).toContain('Waiting for your approval');
  expect(demo.textContent).toContain('420 ms');
  const details = demo.querySelector('details')!;
  expect(details.open).toBe(false);
  for (const text of ['digest-2', 'digest-1', LINK.sourceDir, LINK.buildCommand, 'built']) {
    expect(details.textContent).toContain(text);
    expect(demo.textContent!.split(text)).toHaveLength(details.textContent!.split(text).length);
  }
  expect(host.textContent).toContain('1 needs you');
  expect(host.textContent).not.toContain('src/plugins');
});

it('says on the card what a plugin does, after what the person has to know, and nothing when it does not say', async () => {
  vi.spyOn(runtimePlugins as unknown as { importBlob: (code: string, id: string) => Promise<unknown> }, 'importBlob')
    .mockImplementation(async (_code, id) => ({ plugin: createPlugin({ id, name: id, setup: () => {} }) }));
  const about = (p: UiPluginView, description: string): UiPluginView => ({ ...p, manifest: { ...p.manifest, description } });
  plugins = [
    about({ ...plugin('clock', 'a', 'a'), code: '//' }, 'Shows the hours.'),
    about(plugin('fresh', 'b'), 'Counts words.'),
    { ...plugin('silent', 'c', 'c'), code: '//' },
  ];
  await show();
  const lines = (id: string) => [...card(id).querySelectorAll('.settings-plugin-desc')].map(p => p.textContent);
  expect(lines('clock')).toEqual(['Shows the hours.']);
  expect(lines('fresh')).toEqual(['It does not run until you approve it. Approve it only if you wrote it or trust who did.', 'Counts words.']);
  expect(lines('silent')).toEqual([]);
  expect(host.textContent).not.toContain('It runs with full access');
  expect(host.textContent!.split('Shows the hours.')).toHaveLength(2);
});

it('asks the backend to approve or revoke by id only, and shows why it refused', async () => {
  plugins = [plugin('fresh', 'a'), plugin('changed', 'b2', 'b1')];
  await show();
  await click(button('Review and approve…', card('fresh')));
  expect(called('ui_plugin_approve')).toEqual([{ id: 'fresh' }]);
  await click(button('Revoke approval', card('changed')));
  expect(called('ui_plugin_revoke')).toEqual([{ id: 'changed' }]);
  answers.ui_plugin_approve = () => Promise.reject({ code: 'PLUGIN_ERROR', message: 'The plugin fresh changed while you were asked' });
  await click(button('Review and approve…', card('fresh')));
  expect(host.querySelector('[role="alert"]')!.textContent).toContain('changed while you were asked');
  expect(button('Review and approve…', card('fresh')).disabled).toBe(false);
});

it('trusts a source only as the backend answers, then has it built once more', async () => {
  plugins = [plugin('demo', 'a', 'a')]; links = { links: [linked()] };
  answers.ui_plugin_trust = async () => false;
  await show();
  const trust = () => toggle('Trust the source of Name of demo');
  expect(trust().checked).toBe(false);
  await click(trust());
  expect(called('ui_plugin_trust')).toEqual([{ id: 'demo', on: true }]);
  // Refused in the dialog: nothing is built, and the switch says so
  expect([trust().checked, called('harness_plugin_links_rebuild')]).toEqual([false, []]);

  answers.ui_plugin_trust = async () => { links = { links: [linked({ trusted: true })] }; return true; };
  await click(trust());
  expect(trust().checked).toBe(true);
  expect(called('harness_plugin_links_rebuild')).toEqual([{ id: 'demo' }]);
  expect(card('demo').textContent).toContain('Trusted source');
  expect(card('demo').textContent).toContain('without asking you');

  answers.ui_plugin_trust = async () => { links = { links: [linked()] }; return false; };
  await click(trust());
  expect(called('ui_plugin_trust')[2]).toEqual({ id: 'demo', on: false });
  expect([trust().checked, called('harness_plugin_links_rebuild').length]).toEqual([false, 1]);
  // No save says that a link is trusted
  await click(button('Unlink'));
  expect(JSON.stringify(saved())).not.toContain('trusted');
});

it('says that runtime plugins are off, keeps linked sources there, and offers no trust', async () => {
  on = false; plugins = [plugin('fresh', 'a')]; links = { links: [linked()] };
  await show();
  expect(host.textContent).toContain('is off');
  expect([...host.querySelectorAll('[data-plugin]')].map(c => c.getAttribute('data-plugin'))).toEqual(['demo']);
  expect(card('demo').textContent).toContain('Not running');
  expect(toggle('Trust the source of demo')).toBeNull();
});

it('explains a plugin in one sentence when there is none, and links one', async () => {
  answers.plugin_links_pick_source = async (): Promise<LinkDefaults> => ({ ...LINK });
  await show();
  expect(host.textContent).toContain('A plugin changes how Agent MCR looks or works');
  expect([...host.querySelectorAll('button')].filter(b => b.textContent === 'Link plugin source…')).toHaveLength(1);
  await click(button('Link plugin source…'));
  // The script's command follows the ID until it is the person's own
  await type('New plugin ID', 'demo2');
  expect(host.querySelector<HTMLInputElement>('input[aria-label="New build command"]')!.value).toBe('npm run plugin:build demo2');
  await type('New plugin ID', 'demo');
  await type('New build command', 'npm run plugin:build demo -- --prod');
  await click(button('Link & build'));
  expect(saved()).toEqual([{ links: [{ ...LINK, buildCommand: 'npm run plugin:build demo -- --prod' }], rebuildId: 'demo' }]);
  expect(card('demo').textContent).toContain('No build yet');
  expect(host.querySelector('[aria-label="New plugin source link"]')).toBeNull();

  // A second link for the same plugin is refused here
  await click(button('Link plugin source…'));
  await click(button('Link & build'));
  expect(saved()).toHaveLength(1);
  expect(host.textContent).toContain('Plugin "demo" is already linked');
});

it('keeps an open edit over polls, saves it, rebuilds and unlinks', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  links = { links: [linked({ status: { state: 'idle', output: '' } })] };
  await show();
  await click(button('Edit link'));
  await type('Build command for demo', 'make demo');
  links = { links: [linked()] };
  await poll();
  expect(card('demo').textContent).toContain('420 ms');
  await click(button('Save'));
  expect(saved()).toEqual([{ links: [{ ...LINK, buildCommand: 'make demo' }], rebuildId: null }]);
  await click(button('Build now'));
  expect(called('harness_plugin_links_rebuild')).toEqual([{ id: 'demo' }]);
  await click(button('Unlink'));
  expect(saved()[1]).toEqual({ links: [], rebuildId: null });
  expect(card('demo')).toBeNull();
});

it('says that edits are not watched yet, or that the next build waits, not as an error', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  links = { links: [linked({ status: { state: 'idle', output: '', watchPending: true } })] };
  await show();
  expect(card('demo').textContent).toContain('edits are not watched yet');
  links = { links: [linked({ status: { state: 'idle', output: '', lastBuildAt: 1, nextBuildAt: 61_000 } })] };
  await poll();
  expect(card('demo').textContent).toContain('the source changed during the build, next build at');
  expect(host.querySelector('[role="alert"]')).toBeNull();
});

it('stops asking while background processes are not allowed, and saves nothing over unreadable links', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  answers.harness_plugin_links = () => Promise.reject(new Error('Background processes are not allowed'));
  await show();
  expect(host.textContent).toContain('Background processes are stopped or not allowed');
  expect(button('Link plugin source…').disabled).toBe(true);
  const asked = called('harness_plugin_links').length;
  await poll();
  expect(called('harness_plugin_links')).toHaveLength(asked);

  answers.harness_plugin_links = () => Promise.reject('plugin-links.json is a link');
  await act(async () => { window.dispatchEvent(new Event(HARNESS_PREFERENCES_CHANGED)); });
  expect(host.textContent).toContain('nothing can be saved over them: plugin-links.json is a link');
  expect(button('Link plugin source…').disabled).toBe(true);

  delete answers.harness_plugin_links;
  await poll();
  expect(host.querySelector('[role="alert"]')).toBeNull();
  expect(button('Link plugin source…').disabled).toBe(false);
});

it('switches a running plugin on and off, lists the built-in ones apart, and tries a failed one again', async () => {
  // Registered as the loader does, without importing code from a blob
  const load = vi.spyOn(runtimePlugins as unknown as { importBlob: (code: string, id: string) => Promise<unknown> }, 'importBlob')
    .mockImplementation(async (_code, id) => ({ plugin: createPlugin({ id, name: id, setup: () => {} }) }));
  plugins = [{ ...plugin('demo', 'a', 'a'), code: '//' }];
  await show();
  expect(runtimePlugins).toBeInstanceOf(RuntimePluginManager);
  expect(card('demo').textContent).toContain('Running');
  await click(toggle('Toggle Name of demo'));
  expect(pluginRegistry.isEnabled('demo')).toBe(false);
  expect(card('demo').textContent).toContain('Switched off');
  await click(toggle('Toggle Name of demo'));
  const builtIn = [...host.querySelectorAll('.settings-section')].find(s => s.querySelector('h3')!.textContent === 'Built-in plugins')!;
  expect(builtIn.querySelectorAll('input[type="checkbox"]').length).toBeGreaterThan(0);
  expect(builtIn.textContent).not.toContain('Name of demo');

  vi.spyOn(console, 'error').mockImplementation(() => {});
  load.mockRejectedValueOnce(new Error('bad syntax'));
  plugins = [{ ...plugin('demo', 'b', 'b'), code: '//' }];
  await act(async () => { await runtimePlugins.handleChanged('demo'); });
  expect(card('demo').querySelector('[role="alert"]')!.textContent).toContain('bad syntax');
  await click(button('Try again', card('demo')));
  expect(card('demo').textContent).toContain('Running');
});

const GRID = 'spatial-grid';
const switches = () => host.querySelectorAll('input[aria-label="Toggle Spatial Grid Mode"]');

it('offers Spatial Grid Mode as one built-in switch, off, with runtime plugins off', async () => {
  on = false;
  await show(() => runtimePlugins.start());
  expect(switches()).toHaveLength(1);
  expect(toggle('Toggle Spatial Grid Mode').checked).toBe(false);
  expect(card(GRID)).toBeNull();
  await click(toggle('Toggle Spatial Grid Mode'));
  expect([toggle('Toggle Spatial Grid Mode').checked, pluginRegistry.isEnabled(GRID)]).toEqual([true, true]);
  await click(toggle('Toggle Spatial Grid Mode'));
  expect(pluginRegistry.isEnabled(GRID)).toBe(false);
});

it('keeps that one switch while the copy of a linked source runs, says which one runs, and goes back on unlink', async () => {
  vi.spyOn(runtimePlugins as unknown as { importBlob: (code: string, id: string) => Promise<unknown> }, 'importBlob')
    .mockImplementation(async (_code, id) => ({ plugin: createPlugin({ id, name: 'Mine', setup: () => {} }) }));
  plugins = [{ ...plugin(GRID, 'a', 'a'), code: '//' }];
  links = { links: [linked({ id: GRID, trusted: true })] };
  await show(() => runtimePlugins.start());
  expect(switches()).toHaveLength(1);
  expect(host.querySelector(`[aria-label="Toggle Name of ${GRID}"]`)).toBeNull();
  expect(card(GRID).textContent).toContain('This copy is used instead of the version that comes with Agent MCR.');
  expect(host.querySelector('.settings-plugins-built-in')!.textContent).toContain('Your own copy, version 1, is used instead');

  answers.ui_plugin_revoke = async () => { plugins = [plugin(GRID, 'a')]; await runtimePlugins.handleChanged(GRID); };
  await click(button('Unlink', card(GRID)));
  expect(saved()).toEqual([{ links: [], rebuildId: null }]);
  expect(called('ui_plugin_revoke')).toEqual([{ id: GRID }]);
  expect(card(GRID).textContent).toContain('Not used');
  expect(card(GRID).textContent).toContain('The version that comes with Agent MCR is used instead.');
  expect(host.textContent).not.toContain('needs you');
});

it('moves the link of the former id only as the person confirms it, without its trust', async () => {
  const old: PluginLink = { id: 'rex-mode', sourceDir: '/repo/plugins/rex-mode', buildCommand: 'npm run plugin:build rex-mode', buildCwd: '/repo' };
  links = { links: [linked(), linked({ ...old, trusted: true })] };
  await show(() => runtimePlugins.start());
  expect(card('rex-mode').textContent).toContain('Replaced');
  expect(card('rex-mode').textContent).toContain('The trust does not move with it');
  expect(saved()).toEqual([]);
  await click(button('Move link…', card('rex-mode')));
  expect(host.querySelector('[aria-label="New plugin source link"]')!.textContent).toContain('/repo/plugins/spatial-grid');
  expect(saved()).toEqual([]);
  await click(button('Link & build'));
  expect(saved()).toEqual([{ links: [LINK, { id: GRID, sourceDir: '/repo/plugins/spatial-grid', buildCommand: 'npm run plugin:build spatial-grid', buildCwd: '/repo' }], rebuildId: GRID }]);
  expect(called('ui_plugin_trust')).toEqual([]);
  expect(card('rex-mode')).toBeNull();
});

it('ends an approval or a trust also while the links cannot be read, and changes no link then', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  plugins = [plugin('demo', 'a', 'a'), plugin('fresh', 'b')]; links = { links: [linked({ trusted: true })] };
  await show();
  answers.harness_plugin_links = () => Promise.reject('plugin-links.json is a link');
  await poll();
  for (const text of ['Rebuild now', 'Edit link', 'Unlink']) expect(button(text, card('demo')).disabled, text).toBe(true);
  await click(toggle('Trust the source of Name of demo'));
  expect(called('ui_plugin_trust')).toEqual([{ id: 'demo', on: false }]);
  await poll();
  expect(card('demo').textContent).not.toContain('Trusted source');
  expect(card('demo').textContent).not.toContain('On: whatever is written');
  await click(button('Revoke approval', card('demo')));
  expect(called('ui_plugin_revoke')).toEqual([{ id: 'demo' }]);
  await click(button('Review and approve…', card('fresh')));
  expect(called('ui_plugin_approve')).toEqual([{ id: 'fresh' }]);
  expect(called('harness_plugin_links_rebuild')).toEqual([]);
});

it('says a revoked source is not trusted, and keeps why an approval was refused, while the links cannot be read', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  plugins = [plugin('demo', 'a', 'a'), plugin('fresh', 'b')]; links = { links: [linked({ trusted: true })] };
  await show();
  answers.harness_plugin_links = () => Promise.reject('plugin-links.json is a link');
  await poll();
  await click(button('Revoke approval', card('demo')));
  expect(card('demo').textContent).not.toContain('Trusted source');
  answers.ui_plugin_approve = () => Promise.reject('its files changed while you were asked');
  await click(button('Review and approve…', card('fresh')));
  const alerts = () => [...host.querySelectorAll('.settings-plugin-errors')].map((a) => a.textContent);
  const both = ['its files changed while you were asked', expect.stringContaining('nothing can be saved over them')];
  expect(alerts()).toEqual(both);
  await poll();
  expect(alerts()).toEqual(both);
  delete answers.harness_plugin_links;
  await poll();
  expect(alerts()).toEqual(both.slice(0, 1));
});

it('says once that background processes are not allowed, and keeps another reason why an action failed', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  const alerts = () => [...host.querySelectorAll('.settings-plugin-errors')].map((a) => a.textContent);
  const refused = 'Background processes are not allowed';
  plugins = [plugin('demo', 'a', 'a')]; links = { links: [linked()] };
  await show();
  for (const [why, kept] of [[refused, []], ['no such build', ['no such build']]] as const) {
    delete answers.harness_plugin_links;
    await act(async () => { window.dispatchEvent(new Event(HARNESS_PREFERENCES_CHANGED)); });
    answers.harness_plugin_links_rebuild = () => Promise.reject(why);
    await click(button('Rebuild now', card('demo')));
    expect(alerts()).toEqual([why]);
    answers.harness_plugin_links = () => Promise.reject(refused);
    await poll();
    expect(host.textContent).toContain('Background processes are stopped or not allowed');
    expect(alerts()).toEqual(kept);
  }
});

it('fills an open form again when another folder is picked', async () => {
  answers.plugin_links_pick_source = async () => ({ ...LINK });
  links = { links: [linked({ id: 'other' })] };
  await show();
  await click(button('Link plugin source…'));
  await type('New plugin ID', 'mine');
  answers.plugin_links_pick_source = async () => ({ ...LINK, id: 'two', sourceDir: '/repo/plugins/two' });
  await click(button('Link plugin source…'));
  const form = host.querySelector('[aria-label="New plugin source link"]')!;
  expect(form.querySelector<HTMLInputElement>('input[aria-label="New plugin ID"]')!.value).toBe('two');
  expect(form.textContent).toContain('/repo/plugins/two');
});
