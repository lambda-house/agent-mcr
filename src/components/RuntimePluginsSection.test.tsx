// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { runtimePlugins, type UiPluginView } from '../plugins/runtime';
import { useFeatures, type FeaturesStatus } from '../utils/features';
import RuntimePluginsSection from './RuntimePluginsSection';

vi.mock('@tauri-apps/api/core', async importOriginal => ({ ...await importOriginal<object>(), invoke: vi.fn() }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const feature = (on: boolean): FeaturesStatus => ({
  preset: 'beta', chosen: true,
  features: [{ id: 'runtime-plugins', channel: 'alpha', label: 'Runtime plugins', summary: 'Full access.', on, inUse: false, own: null }],
});
const plugin = (id: string, digest: string, approvedDigest?: string): UiPluginView => ({
  manifest: { id, name: `Name of ${id}`, version: '1', hostApi: '0', dev: true }, digest, approvedDigest,
});

let host: HTMLDivElement; let root: Root; let on: boolean; let plugins: UiPluginView[]; let approve: () => Promise<boolean>;
const called = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd).map(([, args]) => args);
beforeEach(() => {
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  approve = async () => true;
  vi.mocked(invoke).mockReset().mockImplementation(async (cmd, args) => {
    if (cmd === 'features_status') return feature(on);
    if (cmd === 'ui_plugins_list') return { dir: '/config/plugins', enabled: on, plugins, errors: [] };
    if (cmd === 'ui_plugin_read') return plugins.find(p => p.manifest.id === (args as { id: string }).id) ?? null;
    if (cmd === 'ui_plugin_approve') return approve();
    return undefined;
  });
});
afterEach(() => { act(() => { root.unmount(); runtimePlugins.dispose(); }); host.remove(); useFeatures.setState({ status: null }); });

const show = async () => {
  useFeatures.setState({ status: feature(on) });
  await act(async () => { await runtimePlugins.loadAll(); root.render(<RuntimePluginsSection />); });
};
const card = (id: string) => host.querySelector(`[data-runtime-plugin="${id}"]`)!;
const buttons = (id: string) => [...card(id).querySelectorAll('button')].map(b => b.textContent);

it('offers only the switch while the feature is off', async () => {
  on = false; plugins = [plugin('fresh', 'a')];
  await show();
  expect(host.querySelector('[data-runtime-plugin]')).toBeNull();
  expect(host.textContent).toContain('is off');
});

it('says what each plugin waits for, and asks the backend to approve or revoke by id only', async () => {
  on = true; plugins = [plugin('fresh', 'a'), plugin('changed', 'b2', 'b1')];
  await show();
  expect(host.textContent).toContain("app's full access");
  expect(card('fresh').textContent).toContain('Not approved');
  expect(buttons('fresh')).toEqual(['Review and approve…']);
  expect(card('changed').textContent).toContain('Its files changed since you approved it. It does not run');
  expect(buttons('changed')).toEqual(['Review and approve…', 'Revoke']);

  await act(async () => card('fresh').querySelector('button')!.click());
  expect(called('ui_plugin_approve')).toEqual([{ id: 'fresh' }]);
  await act(async () => [...card('changed').querySelectorAll('button')][1].click());
  expect(called('ui_plugin_revoke')).toEqual([{ id: 'changed' }]);
});

it('shows why an approval was refused', async () => {
  on = true; plugins = [plugin('fresh', 'a')];
  approve = () => Promise.reject({ code: 'PLUGIN_ERROR', message: 'The plugin fresh changed while you were asked' });
  await show();
  await act(async () => card('fresh').querySelector('button')!.click());
  expect(host.querySelector('[role="alert"]')!.textContent).toContain('changed while you were asked');
  expect(card('fresh').querySelector('button')!.disabled).toBe(false);
});
