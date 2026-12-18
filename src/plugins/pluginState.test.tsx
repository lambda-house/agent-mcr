// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { createPlugin, pluginRegistry } from './index';
import { RuntimePluginManager, type UiPluginView } from './runtime';
import { usePluginState } from './pluginState';

const ID = 'state-demo';

function Counter() {
  const [n, setN] = usePluginState(ID, 'n', 0);
  const [list, setList] = usePluginState<string[]>(ID, 'list', []);
  return (
    <button
      data-n={n}
      data-list={list.join(',')}
      onClick={() => {
        setN((v) => v + 1);
        setList((l) => [...l, 'x']);
      }}
    />
  );
}

const bundle = (code: string): UiPluginView => ({
  manifest: { id: ID, name: 'State demo', version: '1.0.0', hostApi: '0', dev: true },
  digest: code,
  approvedDigest: code,
  code,
});

describe('usePluginState', () => {
  let root: Root;
  let host: HTMLDivElement;
  let current: UiPluginView | null;
  let mgr: RuntimePluginManager;

  const read = () => host.querySelector('button')!;
  const mount = async () => {
    root = createRoot(host);
    await act(async () => root.render(<Counter />));
  };

  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    host = document.createElement('div');
    document.body.appendChild(host);
    current = bundle('v1');
    mgr = new RuntimePluginManager({
      listBundles: async () => ({ dir: '/plugins', enabled: true, plugins: current ? [current] : [], errors: [] }),
      readBundle: async () => current,
      importBlob: async (code) => ({ plugin: createPlugin({ id: ID, name: code, setup: () => {} }) }),
    });
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    mgr.dispose();
    localStorage.removeItem('agent-mcr:disabled-plugins');
    localStorage.removeItem('agent-mcr:enabled-plugins');
  });

  it('keeps its value (and an object initial) across a hot swap, with the plugin still enabled', async () => {
    await mgr.loadAll();
    await mount();
    await act(async () => read().click());
    await act(async () => read().click());
    expect(read().dataset.n).toBe('2');

    // a swap is unregister + register: the tree remounts
    await act(async () => root.unmount());
    current = bundle('v2');
    await mgr.handleChanged(ID);
    expect(pluginRegistry.listPlugins().find((p) => p.id === ID)?.name).toBe('v2');
    await mount();

    expect(read().dataset.n).toBe('2');
    expect(read().dataset.list).toBe('x,x');
  });

  it('clears when the plugin is disabled, and when its bundle is removed', async () => {
    await mgr.loadAll();
    await mount();
    await act(async () => read().click());
    expect(read().dataset.n).toBe('1');

    await act(async () => pluginRegistry.setEnabled(ID, false));
    await act(async () => root.unmount());
    await act(async () => pluginRegistry.setEnabled(ID, true));
    await mount();
    expect(read().dataset.n).toBe('0');

    await act(async () => read().click());
    expect(read().dataset.n).toBe('1');
    await act(async () => root.unmount());
    current = null;
    await mgr.handleChanged(ID);
    current = bundle('v3');
    await mgr.loadAll();
    await mount();
    expect(read().dataset.n).toBe('0');
  });
});
