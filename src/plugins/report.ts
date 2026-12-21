import { invoke } from '@tauri-apps/api/core';
import { pluginRegistry } from './sdk';
import { runtimePlugins, type RuntimePluginState } from './runtime';

/** One plugin as this window runs it, for the agents' `ui_plugins` tool (MCR-597). */
export interface ReportedPlugin {
  id: string;
  version?: string;
  source: 'built-in' | 'external';
  enabled: boolean;
  loaded: boolean;
  error?: string;
  errorAt?: number;
}

interface ReportDeps {
  send: (plugins: ReportedPlugin[]) => Promise<unknown>;
  registry: Pick<typeof pluginRegistry, 'subscribe' | 'listPlugins'>;
  runtime: { subscribe: (fn: () => void) => () => void; getSnapshot: () => RuntimePluginState };
  now: () => number;
  delayMs: number;
}

const defaults: ReportDeps = {
  send: (plugins) => invoke('ui_plugins_report', { plugins }),
  registry: pluginRegistry,
  runtime: runtimePlugins,
  now: Date.now,
  delayMs: 500,
};

/**
 * Tells the service which plugins this window runs and each one's last load
 * or setup error with when it began, whenever that changes. Returns a stop.
 */
export function reportPluginStatus(deps: Partial<ReportDeps> = {}): () => void {
  const { send, registry, runtime, now, delayMs } = { ...defaults, ...deps };
  const since = new Map<string, { message: string; at: number }>();
  let last = '';
  let timer: ReturnType<typeof setTimeout> | undefined;

  const snapshot = (): ReportedPlugin[] => {
    const state = runtime.getSnapshot();
    const rows: ReportedPlugin[] = registry.listPlugins().map((p) => {
      const external = state.known.has(p.id);
      return { id: p.id, version: p.version, source: external ? 'external' : 'built-in', enabled: p.enabled, loaded: external ? state.loaded.has(p.id) : p.enabled };
    });
    // A runtime plugin that failed before it registered is still named
    for (const id of state.errors.keys()) {
      if (!rows.some((r) => r.id === id)) rows.push({ id, version: state.known.get(id)?.manifest.version, source: 'external', enabled: false, loaded: false });
    }
    for (const id of [...since.keys()]) if (!state.errors.has(id)) since.delete(id);
    return rows.map((row) => {
      const message = state.errors.get(row.id);
      if (message === undefined) return row;
      const seen = since.get(row.id);
      const at = seen?.message === message ? seen.at : now();
      since.set(row.id, { message, at });
      return { ...row, error: message, errorAt: at };
    });
  };

  const flush = () => {
    timer = undefined;
    const rows = snapshot();
    const text = JSON.stringify(rows);
    if (text === last) return;
    last = text;
    send(rows).catch((error) => {
      last = '';
      console.error('[runtime-plugin] could not report plugin status', error);
    });
  };
  const schedule = () => {
    if (timer === undefined) timer = setTimeout(flush, delayMs);
  };

  const stops = [registry.subscribe(schedule), runtime.subscribe(schedule)];
  schedule();
  return () => {
    if (timer !== undefined) clearTimeout(timer);
    stops.forEach((stop) => stop());
  };
}
