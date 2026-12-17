// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createPlugin, isBuiltInOrRequiredPlugin, pluginRegistry } from './index';
import { RuntimePluginManager, type UiPluginBundle } from './runtime';

function makeBundle(overrides: Partial<UiPluginBundle['manifest']> & { code?: string; css?: string } = {}): UiPluginBundle {
  const id = overrides.id ?? 'ext-demo';
  return {
    manifest: {
      id,
      name: overrides.name ?? `Plugin ${id}`,
      version: overrides.version ?? '1.0.0',
      hostApi: overrides.hostApi ?? '0',
      dev: overrides.dev ?? true,
      description: overrides.description,
      defaultDisabled: overrides.defaultDisabled,
    },
    code: overrides.code ?? `// ${id}`,
    css: overrides.css,
  };
}

describe('RuntimePluginManager', () => {
  const managers: RuntimePluginManager[] = [];

  afterEach(() => {
    while (managers.length > 0) {
      managers.pop()?.dispose();
    }
    localStorage.removeItem('agent-mcr:disabled-plugins');
    localStorage.removeItem('agent-mcr:enabled-plugins');
    document.querySelectorAll('style[data-mcr-plugin]').forEach((el) => el.remove());
    vi.restoreAllMocks();
  });

  it('loads a valid plugin, injects style.css, and invokes setup cleanup + removes style on unregister', async () => {
    const cleanup = vi.fn();
    const bundle = makeBundle({ id: 'ext-one', css: '.ext-one { color: red; }' });

    const mgr = new RuntimePluginManager({
      listBundles: async () => ({ dir: '/plugins', plugins: [bundle], errors: [] }),
      importBlob: async () => ({
        plugin: createPlugin({
          id: 'ext-one',
          name: 'Ext One',
          setup(api) {
            api.registerTopTab({ id: 'ext-one-tab', label: 'Ext One', icon: null, render: () => null });
            return cleanup;
          },
        }),
      }),
    });
    managers.push(mgr);

    await mgr.loadAll();

    expect(pluginRegistry.listPlugins().some((p) => p.id === 'ext-one')).toBe(true);
    expect(pluginRegistry.getTopTabs().some((t) => t.id === 'ext-one-tab')).toBe(true);
    const style = document.querySelector('style[data-mcr-plugin="ext-one"]');
    expect(style?.textContent).toBe('.ext-one { color: red; }');
    expect(mgr.getSnapshot().errors.size).toBe(0);

    mgr.dispose();

    expect(cleanup).toHaveBeenCalledTimes(1);
    expect(pluginRegistry.listPlugins().some((p) => p.id === 'ext-one')).toBe(false);
    expect(pluginRegistry.getTopTabs().some((t) => t.id === 'ext-one-tab')).toBe(false);
    expect(document.querySelector('style[data-mcr-plugin="ext-one"]')).toBeNull();
  });

  it('refuses built-in and required id collisions and id spoofing without touching built-ins', async () => {
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const collideBuiltin = makeBundle({ id: 'command-panel' });
    const spoofBuiltin = makeBundle({ id: 'ext-spoof' });
    const collideRequired = makeBundle({ id: 'agent-mcr' });
    const valid = makeBundle({ id: 'ext-ok' });

    const mgr = new RuntimePluginManager({
      listBundles: async () => ({
        dir: '/plugins',
        plugins: [collideBuiltin, spoofBuiltin, collideRequired, valid],
        errors: [],
      }),
      isReservedId: (id) => isBuiltInOrRequiredPlugin(id) || id === 'agent-mcr',
      importBlob: async (_code, id) => {
        if (id === 'ext-spoof') {
          return { plugin: createPlugin({ id: 'command-panel', name: 'Spoof', setup: () => {} }) };
        }
        return { plugin: createPlugin({ id, name: id, setup: () => {} }) };
      },
    });
    managers.push(mgr);

    await mgr.loadAll();

    const snap = mgr.getSnapshot();
    expect(snap.loaded.has('ext-ok')).toBe(true);
    expect(snap.loaded.has('command-panel')).toBe(false);
    expect(snap.loaded.has('ext-spoof')).toBe(false);
    expect(snap.loaded.has('agent-mcr')).toBe(false);
    expect(snap.errors.get('command-panel')).toMatch(/collides/);
    expect(snap.errors.get('agent-mcr')).toMatch(/collides/);
    expect(snap.errors.get('ext-spoof')).toMatch(/does not match/);
    // Built-in command-panel stayed intact
    expect(pluginRegistry.listPlugins().some((p) => p.id === 'command-panel')).toBe(true);
    expect(errSpy).toHaveBeenCalled();
  });

  it('takes back a plugin whose import or setup throws while loading siblings', async () => {
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const importFail = makeBundle({ id: 'ext-import-fail' });
    const setupFail = makeBundle({ id: 'ext-setup-fail', css: '.broken { color: red; }' });
    const good = makeBundle({ id: 'ext-good' });

    const mgr = new RuntimePluginManager({
      listBundles: async () => ({
        dir: '/plugins',
        plugins: [importFail, setupFail, good],
        errors: [{ id: 'ext-rust-err', message: 'missing index.js' }],
      }),
      importBlob: async (_code, id) => {
        if (id === 'ext-import-fail') throw new SyntaxError('Unexpected token');
        if (id === 'ext-setup-fail') {
          return {
            plugin: createPlugin({
              id: 'ext-setup-fail',
              name: 'Setup Fail',
              setup(api) {
                api.registerTopTab({ id: 'partial-tab', label: 'Partial', icon: null, render: () => null });
                throw new Error('setup exploded');
              },
            }),
          };
        }
        return {
          plugin: createPlugin({
            id: 'ext-good',
            name: 'Good',
            setup(api) {
              api.registerTopTab({ id: 'good-tab', label: 'Good', icon: null, render: () => null });
            },
          }),
        };
      },
    });
    managers.push(mgr);

    await mgr.loadAll();

    const snap = mgr.getSnapshot();
    expect(snap.loaded.has('ext-good')).toBe(true);
    expect(snap.loaded.has('ext-import-fail')).toBe(false);
    expect(snap.loaded.has('ext-setup-fail')).toBe(false);
    expect(snap.errors.get('ext-rust-err')).toBe('missing index.js');
    expect(snap.errors.get('ext-import-fail')).toMatch(/Unexpected token/);
    expect(snap.errors.get('ext-setup-fail')).toMatch(/setup exploded/);
    expect(pluginRegistry.listPlugins().some((p) => p.id === 'ext-setup-fail')).toBe(false);
    expect(pluginRegistry.getTopTabs().some((t) => t.id === 'partial-tab')).toBe(false);
    expect(pluginRegistry.getTopTabs().some((t) => t.id === 'good-tab')).toBe(true);
    expect(document.querySelector('style[data-mcr-plugin="ext-setup-fail"]')).toBeNull();
    expect(errSpy).toHaveBeenCalled();
  });

  it('hot-swaps dev:true plugins, skips dev:false, and handles broken swap + removal', async () => {
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const infoSpy = vi.spyOn(console, 'info').mockImplementation(() => {});

    const cleanups: string[] = [];
    let devBundle: UiPluginBundle | null = makeBundle({ id: 'ext-dev', dev: true, code: 'v1', css: '.v1{}' });
    let prodBundle: UiPluginBundle | null = makeBundle({ id: 'ext-prod', dev: false, code: 'p1', css: '.p1{}' });
    let emitChange: ((id: string) => void) | null = null;

    const mgr = new RuntimePluginManager({
      listBundles: async () => ({
        dir: '/plugins',
        plugins: [devBundle!, prodBundle!],
        errors: [],
      }),
      readBundle: async (id) => (id === 'ext-dev' ? devBundle : id === 'ext-prod' ? prodBundle : null),
      onChanged: async (handler) => {
        emitChange = handler;
        return () => {
          emitChange = null;
        };
      },
      importBlob: async (code, id) => {
        if (code === 'broken') throw new Error('broken v2');
        return {
          plugin: createPlugin({
            id,
            name: `${id}:${code}`,
            setup(api) {
              api.registerTopTab({ id: `${id}-tab`, label: code, icon: null, render: () => null });
              return () => cleanups.push(code);
            },
          }),
        };
      },
    });
    managers.push(mgr);

    await mgr.start();
    expect(pluginRegistry.getTopTabs().find((t) => t.id === 'ext-dev-tab')?.label).toBe('v1');
    expect(document.querySelector('style[data-mcr-plugin="ext-dev"]')?.textContent).toBe('.v1{}');

    // 1. Non-dev change is ignored
    prodBundle = makeBundle({ id: 'ext-prod', dev: false, code: 'p2', css: '.p2{}' });
    emitChange!('ext-prod');
    await mgr.handleChanged('ext-prod');
    expect(pluginRegistry.getTopTabs().find((t) => t.id === 'ext-prod-tab')?.label).toBe('p1');
    expect(infoSpy).toHaveBeenCalled();

    // 2. Dev change swaps cleanly and calls v1 cleanup
    devBundle = makeBundle({ id: 'ext-dev', dev: true, code: 'v2', css: '.v2{}' });
    await mgr.handleChanged('ext-dev');
    expect(cleanups).toEqual(['v1']);
    expect(pluginRegistry.getTopTabs().find((t) => t.id === 'ext-dev-tab')?.label).toBe('v2');
    expect(document.querySelector('style[data-mcr-plugin="ext-dev"]')?.textContent).toBe('.v2{}');

    // 3. Broken dev swap takes back v2 and records error
    devBundle = makeBundle({ id: 'ext-dev', dev: true, code: 'broken', css: '.broken{}' });
    await mgr.handleChanged('ext-dev');
    expect(cleanups).toEqual(['v1', 'v2']);
    expect(pluginRegistry.listPlugins().some((p) => p.id === 'ext-dev')).toBe(false);
    expect(document.querySelector('style[data-mcr-plugin="ext-dev"]')).toBeNull();
    expect(mgr.getSnapshot().errors.get('ext-dev')).toMatch(/broken v2/);

    // 4. Fixing dev plugin reloads it cleanly and clears error
    devBundle = makeBundle({ id: 'ext-dev', dev: true, code: 'v3', css: '.v3{}' });
    await mgr.handleChanged('ext-dev');
    expect(mgr.getSnapshot().errors.has('ext-dev')).toBe(false);
    expect(pluginRegistry.getTopTabs().find((t) => t.id === 'ext-dev-tab')?.label).toBe('v3');

    // 5. Removing dev plugin unregisters it
    devBundle = null;
    await mgr.handleChanged('ext-dev');
    expect(cleanups).toEqual(['v1', 'v2', 'v3']);
    expect(pluginRegistry.listPlugins().some((p) => p.id === 'ext-dev')).toBe(false);
    expect(errSpy).toHaveBeenCalled();
  });

  it('reverts toggle and unregisters a defaultDisabled plugin whose setup throws when enabled later', async () => {
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const bundle = makeBundle({
      id: 'ext-lazy-fail',
      defaultDisabled: true,
      css: '.lazy-fail { color: red; }',
    });

    const mgr = new RuntimePluginManager({
      listBundles: async () => ({ dir: '/plugins', plugins: [bundle], errors: [] }),
      importBlob: async () => ({
        plugin: createPlugin({
          id: 'ext-lazy-fail',
          name: 'Lazy Fail',
          defaultDisabled: true,
          setup(api) {
            api.registerTopTab({ id: 'lazy-fail-tab', label: 'Lazy Fail', icon: null, render: () => null });
            throw new Error('deferred setup failure');
          },
        }),
      }),
    });
    managers.push(mgr);

    await mgr.loadAll();
    expect(pluginRegistry.isEnabled('ext-lazy-fail')).toBe(false);
    expect(mgr.getSnapshot().loaded.has('ext-lazy-fail')).toBe(true);
    expect(mgr.getSnapshot().errors.size).toBe(0);

    // Enabling later triggers setup() which throws: must roll back toggle, persistence, and registration
    pluginRegistry.setEnabled('ext-lazy-fail', true);

    expect(pluginRegistry.isEnabled('ext-lazy-fail')).toBe(false);
    expect(JSON.parse(localStorage.getItem('agent-mcr:enabled-plugins') ?? '[]')).not.toContain('ext-lazy-fail');
    expect(pluginRegistry.listPlugins().some((p) => p.id === 'ext-lazy-fail')).toBe(false);
    expect(pluginRegistry.getTopTabs().some((t) => t.id === 'lazy-fail-tab')).toBe(false);
    expect(document.querySelector('style[data-mcr-plugin="ext-lazy-fail"]')).toBeNull();
    expect(mgr.getSnapshot().loaded.has('ext-lazy-fail')).toBe(false);
    expect(mgr.getSnapshot().errors.get('ext-lazy-fail')).toMatch(/deferred setup failure/);
    expect(errSpy).toHaveBeenCalled();
  });

  it('clears a stale error when a plugin setup later succeeds on enable', async () => {
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    let shouldThrow = true;
    const bundle = makeBundle({ id: 'ext-recover', dev: true });

    const mgr = new RuntimePluginManager({
      listBundles: async () => ({ dir: '/plugins', plugins: [bundle], errors: [] }),
      readBundle: async () => bundle,
      importBlob: async () => ({
        plugin: createPlugin({
          id: 'ext-recover',
          name: 'Recoverable',
          setup(api) {
            if (shouldThrow) throw new Error('transient boom');
            api.registerTopTab({ id: 'recover-tab', label: 'Recovered', icon: null, render: () => null });
          },
        }),
      }),
    });
    managers.push(mgr);

    await mgr.loadAll();
    expect(mgr.getSnapshot().errors.get('ext-recover')).toMatch(/transient boom/);

    // Subsequent hot-swap succeeds and clears the error
    shouldThrow = false;
    await mgr.handleChanged('ext-recover');
    expect(mgr.getSnapshot().errors.has('ext-recover')).toBe(false);
    expect(pluginRegistry.getTopTabs().some((t) => t.id === 'recover-tab')).toBe(true);
    expect(errSpy).toHaveBeenCalled();
  });

  it('serializes startup onChanged events arriving while loadAll() is in flight so newer code wins', async () => {
    const cleanups: string[] = [];
    const registrations: string[] = [];
    const v1Bundle = makeBundle({ id: 'ext-race', dev: true, code: 'v1' });
    const v2Bundle = makeBundle({ id: 'ext-race', dev: true, code: 'v2' });

    let resolveV1Import!: () => void;
    const v1Gate = new Promise<void>((resolve) => {
      resolveV1Import = resolve;
    });
    let emitChange: ((id: string) => void) | null = null;

    const mgr = new RuntimePluginManager({
      listBundles: async () => ({ dir: '/plugins', plugins: [v1Bundle], errors: [] }),
      readBundle: async () => v2Bundle,
      onChanged: async (handler) => {
        emitChange = handler;
        return () => {
          emitChange = null;
        };
      },
      importBlob: async (code, id) => {
        if (code === 'v1') {
          await v1Gate;
        }
        return {
          plugin: createPlugin({
            id,
            name: `${id}:${code}`,
            setup(api) {
              registrations.push(code);
              api.registerTopTab({ id: 'ext-race-tab', label: code, icon: null, render: () => null });
              return () => cleanups.push(code);
            },
          }),
        };
      },
    });
    managers.push(mgr);

    const startDone = mgr.start();
    // Wait a microtask so onChanged is attached and loadAll() is suspended inside v1's importBlob
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(emitChange).not.toBeNull();

    // Fire ui-plugin-changed while loadAll() is still awaiting v1 import
    emitChange!('ext-race');
    resolveV1Import();
    await startDone;

    expect(registrations).toEqual(['v1', 'v2']);
    expect(cleanups).toEqual(['v1']);
    expect(pluginRegistry.getTopTabs().find((t) => t.id === 'ext-race-tab')?.label).toBe('v2');
  });
});
