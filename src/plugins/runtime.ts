import { useSyncExternalStore } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { pluginRegistry, type CrashHandler, type McrPlugin } from './sdk';
import { isBuiltInOrRequiredPlugin } from './index';
import { isolatedPalette } from './isolatedPalette';
import { clearPluginState } from './pluginState';
import { FORMER_IDS, SHIPPED_PLUGINS, type ShippedPlugin } from './shipped';

export const SUPPORTED_HOST_API = '0';
export const PLUGIN_CHANGED_EVENT = 'ui-plugin-changed';
/** The feature may have been switched, in this window or another */
export const PLUGINS_POLICY_EVENT = 'ui-plugins-policy';

export interface UiPluginManifest {
  id: string;
  name: string;
  version: string;
  hostApi: string;
  dev: boolean;
  description?: string;
  defaultDisabled?: boolean;
}

/** A plugin as ui_plugins.rs shows it: with `code` only while the person's approval is for exactly these files */
export interface UiPluginView {
  manifest: UiPluginManifest;
  /** The files as they are now */
  digest: string;
  /** The files the person approved; other than `digest` once they changed */
  approvedDigest?: string;
  /** The person trusts its linked source: the approval follows the service's builds */
  trusted?: boolean;
  code?: string;
  css?: string;
}

export interface UiPluginError {
  id: string;
  message: string;
}

export interface UiPluginsList {
  dir: string;
  /** Whether the Runtime plugins feature is on; off, nothing is listed and nothing runs */
  enabled: boolean;
  plugins: UiPluginView[];
  errors: UiPluginError[];
}

export interface LoadedRuntimePlugin {
  manifest: UiPluginManifest;
  digest: string;
}

/** A plugin in the folder, approved or not; never its code */
export type KnownRuntimePlugin = Pick<UiPluginView, 'manifest' | 'digest' | 'approvedDigest'>;

export interface RuntimePluginState {
  dir: string;
  known: ReadonlyMap<string, KnownRuntimePlugin>;
  loaded: ReadonlyMap<string, LoadedRuntimePlugin>;
  errors: ReadonlyMap<string, string>;
  /** Why the app's own copy of a shipped plugin did not load, or crashed; tried again when it is switched on */
  shippedErrors: ReadonlyMap<string, string>;
}

export interface RuntimePluginDeps {
  listBundles?: () => Promise<UiPluginsList>;
  readBundle?: (id: string) => Promise<UiPluginView | null>;
  importBlob?: (code: string, id: string) => Promise<{ plugin?: McrPlugin; default?: McrPlugin }>;
  onChanged?: (handler: (id: string) => void) => Promise<() => void>;
  onPolicy?: (handler: () => void) => Promise<() => void>;
  onCrash?: (handler: CrashHandler) => () => void;
  registry?: Pick<typeof pluginRegistry, 'register' | 'unregister' | 'setEnabled'>;
  isReservedId?: (id: string) => boolean;
  shipped?: readonly ShippedPlugin[];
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
  private readonly readBundle: (id: string) => Promise<UiPluginView | null>;
  private readonly importBlob: (code: string, id: string) => Promise<{ plugin?: McrPlugin; default?: McrPlugin }>;
  private readonly onChanged: (handler: (id: string) => void) => Promise<() => void>;
  private readonly onPolicy: (handler: () => void) => Promise<() => void>;
  private readonly onCrash: (handler: CrashHandler) => () => void;
  private readonly registry: Pick<typeof pluginRegistry, 'register' | 'unregister' | 'setEnabled'>;
  private readonly isReservedId: (id: string) => boolean;
  private readonly shipped: ReadonlyMap<string, ShippedPlugin>;

  private dir = '';
  private known = new Map<string, KnownRuntimePlugin>();
  private loaded = new Map<string, LoadedRuntimePlugin>();
  private errors = new Map<string, string>();
  /** Files that threw while they drew, and what: not run again until they change or the person asks */
  private crashes = new Map<string, { digest: string; message: string }>();
  private shippedCode = new Map<string, Awaited<ReturnType<ShippedPlugin['load']>>>();
  private shippedErrors = new Map<string, string>();
  /** What stands in the registry for each shipped plugin while no copy of the person's does */
  private offered = new Map<string, McrPlugin>();
  /** Until it is known whether the person's own copy takes its place, no shipped plugin is loaded */
  private looked!: () => void;
  private readonly firstLook = new Promise<void>((resolve) => { this.looked = resolve; });
  private snapshot: RuntimePluginState = { dir: '', known: this.known, loaded: this.loaded, errors: this.errors, shippedErrors: this.shippedErrors };
  private listeners = new Set<() => void>();
  private queues = new Map<string, Promise<void>>();
  private policyVersion = 0;
  private syncing: Promise<void> = Promise.resolve();
  private unlisten: (() => void)[] = [];
  private startPromise: Promise<void> | null = null;

  constructor(deps: RuntimePluginDeps = {}) {
    this.listBundles = deps.listBundles ?? (() => invoke<UiPluginsList>('ui_plugins_list'));
    this.readBundle = deps.readBundle ?? ((id) => invoke<UiPluginView | null>('ui_plugin_read', { id }));
    this.importBlob = deps.importBlob ?? ((code) => defaultImportBlob(code));
    this.onChanged = deps.onChanged ?? (async (handler) =>
      listen<{ id: string }>(PLUGIN_CHANGED_EVENT, (event) => {
        if (event.payload?.id) handler(event.payload.id);
      }));
    this.onPolicy = deps.onPolicy ?? (async (handler) => listen(PLUGINS_POLICY_EVENT, () => handler()));
    this.onCrash = deps.onCrash ?? pluginRegistry.onCrash;
    this.registry = deps.registry ?? pluginRegistry;
    this.isReservedId = deps.isReservedId ?? isBuiltInOrRequiredPlugin;
    this.shipped = new Map((deps.shipped ?? SHIPPED_PLUGINS).map((plugin) => [plugin.id, plugin]));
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
      known: new Map(this.known),
      loaded: new Map(this.loaded),
      errors: new Map(this.errors),
      shippedErrors: new Map(this.shippedErrors),
    };
    this.listeners.forEach((fn) => fn());
  }

  private failPlugin(id: string, message: string, error?: unknown): void {
    console.error(`[runtime-plugin:${id}] ${message}`, error ?? '');
    this.errors.set(id, message);
  }

  /**
   * Brings this window in line with the folder, the feature and the
   * approvals, at start and when the feature is switched. Every plugin is
   * read in its own queue, so a change that arrives meanwhile is never
   * overtaken by what the list said.
   */
  loadAll(): Promise<void> {
    const next = this.syncing.catch(() => {}).then(async () => {
      const res = await this.listBundles();
      this.dir = res.dir;
      this.errors.clear();
      for (const err of res.errors) {
        this.failPlugin(err.id, err.message);
      }
      // What runs here but is no longer listed is read as well, and unloaded by the answer
      const ids = [...new Set([...res.plugins.map((p) => p.manifest.id), ...this.known.keys(), ...this.loaded.keys()])];
      // The copies of shipped plugins first: those wait for no other plugin
      for (const id of ids.filter((id) => this.shipped.has(id))) await this.handleChanged(id);
      this.looked();
      for (const id of ids.filter((id) => !this.shipped.has(id))) await this.handleChanged(id);
      this.notify();
    });
    this.syncing = next;
    return next;
  }

  private unload(id: string): void {
    if (this.loaded.has(id)) this.takeOut(id);
  }

  /** The person's copy goes; the shipped one of its id comes back */
  private takeOut(id: string): void {
    this.registry.unregister(id);
    this.loaded.delete(id);
    if (!this.shipped.has(id)) return;
    // The two may be different versions
    clearPluginState(id);
    this.offerShipped(id);
  }

  /** The files are gone or may not run: what they kept is forgotten, but not what the shipped copy of the id keeps */
  private forget(id: string): void {
    if (!this.shipped.has(id)) clearPluginState(id);
  }

  private failShipped(id: string, message: string, error: unknown): void {
    console.error(`[plugin:${id}] ${message}`, error);
    this.shippedErrors.set(id, message);
    this.notify();
  }

  /**
   * Registers the app's own copy of a shipped plugin: a switch, off until the
   * person turns it on, and its code is imported only then. `crashed`: it
   * just did, so it runs again only once it is switched off and on.
   */
  private offerShipped(id: string, crashed = false): void {
    const shipped = this.shipped.get(id);
    if (!shipped) return;
    const { load, ...about } = shipped;
    const entry: McrPlugin = {
      ...about,
      defaultDisabled: true,
      setup: (api) => {
        if (crashed) {
          crashed = false;
          return;
        }
        if (this.shippedErrors.delete(id)) this.notify();
        const code = this.shippedCode.get(id);
        if (code) {
          injectPluginStyle(id, code.css);
          try {
            const cleanup = code.plugin.setup(api);
            return () => {
              try {
                cleanup?.();
              } finally {
                removePluginStyle(id);
              }
            };
          } catch (error) {
            removePluginStyle(id);
            this.failShipped(id, `plugin setup failed: ${errorText(error)}`, error);
            throw error;
          }
        }
        let wanted = true;
        this.firstLook
          .then(async () => {
            if (!wanted) return;
            this.shippedCode.set(id, await load());
            // Runs this setup again, now with the code
            if (wanted) this.registry.register(entry);
          })
          .catch((error) => {
            if (wanted) this.failShipped(id, `failed to load: ${errorText(error)}`, error);
          });
        return () => {
          wanted = false;
        };
      },
    };
    this.offered.set(id, entry);
    this.registry.register(entry);
  }

  /** What a plugin drew threw: the window goes on without it, and Settings → Plugins says why */
  private crashed(id: string, error: unknown, plugin?: McrPlugin): void {
    const digest = this.loaded.get(id)?.digest;
    const message = `crashed while drawing: ${errorText(error)}`;
    if (plugin && plugin === this.offered.get(id)) {
      if (digest !== undefined) return;
      this.offerShipped(id, true);
      this.failShipped(id, message, error);
      return;
    }
    // A built-in, or unloaded since
    if (digest === undefined) return;
    this.crashes.set(id, { digest, message });
    this.unload(id);
    this.failPlugin(id, message, error);
    this.notify();
  }

  /** The person's "Try again" after a failed load or a crash */
  retry(id: string): Promise<void> {
    this.crashes.delete(id);
    return this.handleChanged(id);
  }

  /** Runs the plugin's code: only `processChanged` calls it, with code the backend gave for the approved files */
  private async loadBundle(bundle: UiPluginView & { code: string }): Promise<boolean> {
    const { manifest } = bundle;
    const version = this.policyVersion;
    const id = manifest.id;

    let mod: { plugin?: McrPlugin; default?: McrPlugin };
    try {
      mod = await this.importBlob(bundle.code, id);
    } catch (error) {
      this.failPlugin(id, `failed to import plugin: ${errorText(error)}`, error);
      return false;
    }

    if (version !== this.policyVersion) return false;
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
          userCleanup = candidate.setup({
            ...api,
            registerPaletteProvider: (theirs) => {
              const { provider, source } = isolatedPalette(theirs, (error) => this.crashed(id, error));
              api.registerPaletteProvider(provider);
              api.registerGlobalOverlay({ id: `palette:${theirs.id}`, render: source });
            },
          });
        } catch (error) {
          setupError = error;
          removePluginStyle(id);
          this.failPlugin(id, `plugin setup failed: ${errorText(error)}`, error);
          if (!registering) {
            // Setup threw during a later enable (e.g. defaultDisabled toggled ON):
            // revert enabled persistence and take the broken plugin back.
            // A shipped one stays on: the app's own copy runs instead.
            if (!this.shipped.has(id)) this.registry.setEnabled(id, false);
            this.takeOut(id);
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
      this.takeOut(id);
      this.notify();
      return false;
    }

    this.loaded.set(id, { manifest, digest: bundle.digest });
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
    const version = this.policyVersion;
    let bundle: UiPluginView | null;
    try {
      bundle = await this.readBundle(id);
      // A policy refresh may have finished while this first read was pending.
      if (version !== this.policyVersion) return;
    } catch (error) {
      this.unload(id);
      this.known.delete(id);
      this.failPlugin(id, errorText(error), error);
      this.notify();
      return;
    }

    const now = FORMER_IDS.get(id);
    if (bundle && (now || this.isReservedId(id))) {
      this.failPlugin(id, now
        ? `this plugin comes with Agent MCR now, as "${now}", so this copy never runs; delete the folder ${id} in ${this.dir}`
        : `plugin id "${id}" collides with a built-in plugin`);
      this.notify();
      return;
    }

    // Removed, or the feature is off
    if (!bundle) {
      this.unload(id);
      this.known.delete(id);
      if (!this.isReservedId(id)) this.forget(id);
      this.errors.delete(id);
      this.notify();
      return;
    }

    const { manifest, digest, approvedDigest, code } = bundle;
    this.known.set(id, { manifest, digest, approvedDigest });

    if (code === undefined || digest !== approvedDigest) {
      // Not approved as it is now. The version that runs stays only while it is the approved one, or
      // while builds of a trusted source follow each other: the approval may be one build ahead of this window
      if (approvedDigest === undefined || (!bundle.trusted && this.loaded.get(id)?.digest !== approvedDigest)) this.unload(id);
      if (approvedDigest === undefined) this.forget(id);
      this.errors.delete(id);
      this.notify();
      return;
    }

    if (manifest.hostApi !== SUPPORTED_HOST_API) {
      this.unload(id);
      this.failPlugin(id, `unsupported hostApi "${manifest.hostApi}" (expected "${SUPPORTED_HOST_API}")`);
      this.notify();
      return;
    }

    const crash = this.crashes.get(id);
    if (crash?.digest === digest) {
      this.errors.set(id, crash.message);
      this.notify();
      return;
    }
    this.crashes.delete(id);

    // `dev` decides nothing here: files run only after the person approved exactly them
    if (this.loaded.get(id)?.digest !== digest && !(await this.loadBundle({ ...bundle, code }))) {
      this.unload(id);
    }
    this.notify();
  }

  start(): Promise<void> {
    if (this.startPromise) return this.startPromise;
    // At once: they are the app's own, whatever the folder and the feature say
    for (const id of this.shipped.keys()) if (!this.loaded.has(id)) this.offerShipped(id);
    this.startPromise = (async () => {
      // Listening first: what changes during the load is read after it
      this.unlisten.push(this.onCrash((id, error, plugin) => this.crashed(id, error, plugin)));
      this.unlisten.push(await this.onChanged((id) => void this.handleChanged(id)));
      this.unlisten.push(await this.onPolicy(() => {
        this.policyVersion++;
        this.loadAll().catch((error) => console.error('[runtime-plugin] failed to follow the feature', error));
      }));
      await this.loadAll();
    })().catch((error) => {
      console.error('[runtime-plugin] failed to start runtime plugin loader', error);
      this.stopListening();
      this.startPromise = null;
      this.looked();
    });
    return this.startPromise;
  }

  private stopListening(): void {
    this.unlisten.splice(0).forEach((stop) => stop());
  }

  dispose(): void {
    this.policyVersion++;
    this.stopListening();
    for (const id of [...this.loaded.keys()]) {
      this.registry.unregister(id);
      removePluginStyle(id);
      clearPluginState(id);
    }
    for (const id of this.shipped.keys()) this.registry.unregister(id);
    this.shippedErrors.clear();
    this.loaded.clear();
    this.known.clear();
    this.errors.clear();
    this.crashes.clear();
    this.startPromise = null;
    this.notify();
  }
}

export const runtimePlugins = new RuntimePluginManager();

/** The person's approval is asked in a native dialog; every window then hears `ui-plugin-changed` */
export const runtimePluginApi = {
  approve: (id: string) => invoke<boolean>('ui_plugin_approve', { id }),
  revoke: (id: string) => invoke<void>('ui_plugin_revoke', { id }),
  /** On asks in a native dialog as well; answers whether the source is trusted now */
  trust: (id: string, on: boolean) => invoke<boolean>('ui_plugin_trust', { id, on }),
};

export function startRuntimePlugins(): Promise<void> {
  return runtimePlugins.start();
}

export function useRuntimePluginState(): RuntimePluginState {
  return useSyncExternalStore(runtimePlugins.subscribe, runtimePlugins.getSnapshot);
}
