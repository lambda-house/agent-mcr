import { useSyncExternalStore } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { pluginRegistry, type McrPlugin } from './sdk';
import { isBuiltInOrRequiredPlugin } from './index';
import { clearPluginState } from './pluginState';

export const SUPPORTED_HOST_API = '0';
export const PLUGIN_CHANGED_EVENT = 'ui-plugin-changed';

export interface UiPluginManifest {
  id: string;
  name: string;
  version: string;
  hostApi: string;
  dev: boolean;
  description?: string;
  defaultDisabled?: boolean;
}

export interface UiPluginBundle {
  manifest: UiPluginManifest;
  code: string;
  css?: string;
}

export interface UiPluginError {
  id: string;
  message: string;
}

export interface UiPluginsList {
  dir: string;
  plugins: UiPluginBundle[];
  errors: UiPluginError[];
}

export interface LoadedRuntimePlugin {
  manifest: UiPluginManifest;
}

export interface RuntimePluginState {
  dir: string;
  loaded: ReadonlyMap<string, LoadedRuntimePlugin>;
  errors: ReadonlyMap<string, string>;
}

export interface RuntimePluginDeps {
  listBundles?: () => Promise<UiPluginsList>;
  readBundle?: (id: string) => Promise<UiPluginBundle | null>;
  importBlob?: (code: string, id: string) => Promise<{ plugin?: McrPlugin; default?: McrPlugin }>;
  onChanged?: (handler: (id: string) => void) => Promise<() => void>;
  registry?: Pick<typeof pluginRegistry, 'register' | 'unregister' | 'setEnabled'>;
  isReservedId?: (id: string) => boolean;
}

const errorText = (error: unknown): string => (error instanceof Error ? error.message : String(error));

async function defaultImportBlob(code: string): Promise<{ plugin?: McrPlugin; default?: McrPlugin }> {
  const blob = new Blob([code], { type: 'text/javascript' });
  const url = URL.createObjectURL(blob);
  try {
    return (await import(/* @vite-ignore */ url)) as { plugin?: McrPlugin; default?: McrPlugin };
  } finally {
    URL.revokeObjectURL(url);
  }
}

function removePluginStyle(id: string): void {
  if (typeof document === 'undefined') return;
  document.querySelectorAll(`style[data-mcr-plugin="${CSS.escape(id)}"]`).forEach((el) => el.remove());
}

function injectPluginStyle(id: string, css: string | undefined): void {
  removePluginStyle(id);
  if (!css || typeof document === 'undefined') return;
  const style = document.createElement('style');
  style.dataset.mcrPlugin = id;
  style.textContent = css;
  document.head.appendChild(style);
}

export class RuntimePluginManager {
  private readonly listBundles: () => Promise<UiPluginsList>;
  private readonly readBundle: (id: string) => Promise<UiPluginBundle | null>;
  private readonly importBlob: (code: string, id: string) => Promise<{ plugin?: McrPlugin; default?: McrPlugin }>;
  private readonly onChanged: (handler: (id: string) => void) => Promise<() => void>;
  private readonly registry: Pick<typeof pluginRegistry, 'register' | 'unregister' | 'setEnabled'>;
  private readonly isReservedId: (id: string) => boolean;

  private dir = '';
  private loaded = new Map<string, LoadedRuntimePlugin>();
  private errors = new Map<string, string>();
  private snapshot: RuntimePluginState = { dir: '', loaded: this.loaded, errors: this.errors };
  private listeners = new Set<() => void>();
  private queues = new Map<string, Promise<void>>();
  private loadingAll = false;
  private pendingStartupChanges = new Set<string>();
  private unlisten: (() => void) | null = null;
  private startPromise: Promise<void> | null = null;

  constructor(deps: RuntimePluginDeps = {}) {
    this.listBundles = deps.listBundles ?? (() => invoke<UiPluginsList>('ui_plugins_list'));
    this.readBundle = deps.readBundle ?? ((id) => invoke<UiPluginBundle | null>('ui_plugin_read', { id }));
    this.importBlob = deps.importBlob ?? ((code) => defaultImportBlob(code));
    this.onChanged = deps.onChanged ?? (async (handler) =>
      listen<{ id: string }>(PLUGIN_CHANGED_EVENT, (event) => {
        if (event.payload?.id) handler(event.payload.id);
      }));
    this.registry = deps.registry ?? pluginRegistry;
    this.isReservedId = deps.isReservedId ?? isBuiltInOrRequiredPlugin;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  getSnapshot = (): RuntimePluginState => this.snapshot;

  private notify(): void {
    this.snapshot = {
      dir: this.dir,
      loaded: new Map(this.loaded),
      errors: new Map(this.errors),
    };
    this.listeners.forEach((fn) => fn());
  }

  private failPlugin(id: string, message: string, error?: unknown): void {
    console.error(`[runtime-plugin:${id}] ${message}`, error ?? '');
    this.errors.set(id, message);
  }

  async loadAll(): Promise<void> {
    const res = await this.listBundles();
    this.dir = res.dir;
    this.errors.clear();
    for (const err of res.errors) {
      this.failPlugin(err.id, err.message);
    }
    for (const bundle of res.plugins) {
      await this.enqueue(bundle.manifest.id, async () => {
        try {
          await this.loadBundle(bundle);
        } catch (error) {
          this.failPlugin(bundle.manifest.id, errorText(error), error);
        }
      });
    }
    this.notify();
  }

  async loadBundle(bundle: UiPluginBundle): Promise<boolean> {
    const { manifest } = bundle;
    const id = manifest.id;

    if (manifest.hostApi !== SUPPORTED_HOST_API) {
      this.failPlugin(id, `unsupported hostApi "${manifest.hostApi}" (expected "${SUPPORTED_HOST_API}")`);
      return false;
    }

    if (this.isReservedId(id)) {
      this.failPlugin(id, `plugin id "${id}" collides with a built-in plugin`);
      return false;
    }

    let mod: { plugin?: McrPlugin; default?: McrPlugin };
    try {
      mod = await this.importBlob(bundle.code, id);
    } catch (error) {
      this.failPlugin(id, `failed to import plugin: ${errorText(error)}`, error);
      return false;
    }

    const candidate = mod.plugin ?? mod.default;
    if (!candidate || typeof candidate.id !== 'string' || typeof candidate.setup !== 'function') {
      this.failPlugin(id, 'plugin module must export `plugin` or default made with createPlugin');
      return false;
    }

    if (candidate.id !== id) {
      this.failPlugin(id, `exported plugin id "${candidate.id}" does not match manifest id "${id}"`);
      return false;
    }

    if (this.isReservedId(candidate.id)) {
      this.failPlugin(id, `plugin id "${candidate.id}" collides with a built-in plugin`);
      return false;
    }

    let setupError: unknown = null;
    let registering = true;
    const wrapped: McrPlugin = {
      ...candidate,
      name: candidate.name || manifest.name,
      version: candidate.version ?? manifest.version,
      description: candidate.description ?? manifest.description,
      defaultDisabled: candidate.defaultDisabled ?? manifest.defaultDisabled,
      setup: (api) => {
        injectPluginStyle(id, bundle.css);
        let userCleanup: void | (() => void);
        try {
          userCleanup = candidate.setup(api);
        } catch (error) {
          setupError = error;
          removePluginStyle(id);
          this.failPlugin(id, `plugin setup failed: ${errorText(error)}`, error);
          if (!registering) {
            // Setup threw during a later enable (e.g. defaultDisabled toggled ON):
            // revert enabled persistence and take the broken plugin back.
            this.registry.setEnabled(id, false);
            this.registry.unregister(id);
            this.loaded.delete(id);
          }
          this.notify();
          throw error;
        }
        if (this.errors.delete(id) && !registering) {
          this.notify();
        }
        return () => {
          try {
            if (typeof userCleanup === 'function') userCleanup();
          } finally {
            removePluginStyle(id);
          }
        };
      },
    };

    // Unregister previous version and register replacement synchronously to avoid flicker
    if (this.loaded.has(id)) {
      this.registry.unregister(id);
    }
    try {
      this.registry.register(wrapped);
    } finally {
      registering = false;
    }

    if (setupError !== null) {
      this.registry.unregister(id);
      this.loaded.delete(id);
      this.notify();
      return false;
    }

    this.loaded.set(id, { manifest });
    this.errors.delete(id);
    this.notify();
    return true;
  }

  private enqueue(id: string, task: () => Promise<void>): Promise<void> {
    const prev = this.queues.get(id) ?? Promise.resolve();
    const next = prev
      .catch(() => {})
      .then(task);
    this.queues.set(id, next);
    return next.finally(() => {
      if (this.queues.get(id) === next) {
        this.queues.delete(id);
      }
    });
  }

  handleChanged(id: string): Promise<void> {
    return this.enqueue(id, () => this.processChanged(id));
  }

  private async processChanged(id: string): Promise<void> {
    if (this.isReservedId(id)) {
      return;
    }

    const existing = this.loaded.get(id);
    if (existing && !existing.manifest.dev) {
      console.info(`[runtime-plugin:${id}] ignoring change because dev is false`);
      return;
    }

    let bundle: UiPluginBundle | null;
    try {
      bundle = await this.readBundle(id);
    } catch (error) {
      if (existing) {
        this.registry.unregister(id);
        this.loaded.delete(id);
      }
      this.failPlugin(id, errorText(error), error);
      this.notify();
      return;
    }

    if (!bundle) {
      if (existing) {
        this.registry.unregister(id);
        this.loaded.delete(id);
      }
      clearPluginState(id);
      this.errors.delete(id);
      this.notify();
      return;
    }

    if (!bundle.manifest.dev) {
      console.info(`[runtime-plugin:${id}] skipping auto-swap because dev is false`);
      return;
    }

    const ok = await this.loadBundle(bundle);
    if (!ok && this.loaded.has(id)) {
      this.registry.unregister(id);
      this.loaded.delete(id);
      this.notify();
    } else if (!ok) {
      this.notify();
    }
  }

  start(): Promise<void> {
    if (this.startPromise) return this.startPromise;
    this.startPromise = (async () => {
      this.loadingAll = true;
      this.pendingStartupChanges.clear();
      this.unlisten = await this.onChanged((id) => {
        if (this.loadingAll) {
          this.pendingStartupChanges.add(id);
          return;
        }
        void this.handleChanged(id);
      });
      try {
        await this.loadAll();
      } finally {
        this.loadingAll = false;
      }
      const replay = [...this.pendingStartupChanges];
      this.pendingStartupChanges.clear();
      await Promise.all(replay.map((id) => this.handleChanged(id)));
    })().catch((error) => {
      this.loadingAll = false;
      this.pendingStartupChanges.clear();
      console.error('[runtime-plugin] failed to start runtime plugin loader', error);
      this.startPromise = null;
    });
    return this.startPromise;
  }

  dispose(): void {
    this.unlisten?.();
    this.unlisten = null;
    this.loadingAll = false;
    this.pendingStartupChanges.clear();
    for (const id of [...this.loaded.keys()]) {
      this.registry.unregister(id);
      removePluginStyle(id);
      clearPluginState(id);
    }
    this.loaded.clear();
    this.errors.clear();
    this.startPromise = null;
    this.notify();
  }
}

export const runtimePlugins = new RuntimePluginManager();

export function startRuntimePlugins(): Promise<void> {
  return runtimePlugins.start();
}

export function useRuntimePluginState(): RuntimePluginState {
  return useSyncExternalStore(runtimePlugins.subscribe, runtimePlugins.getSnapshot);
}
