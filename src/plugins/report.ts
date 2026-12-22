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

/** After a failed send, the next try (ponytail: fixed, a backoff if the service stays away long) */
const RETRY_MS = 5000;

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
  let retry: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;

  const snapshot = (): ReportedPlugin[] => {
    const state = runtime.getSnapshot();
    // A registered runtime plugin is a loaded one; an id the folder shares with a built-in stays the built-in's
    const rows: ReportedPlugin[] = registry.listPlugins().map((p) => {
      const external = state.loaded.has(p.id);
      return { id: p.id, version: p.version, source: external ? 'external' : 'built-in', enabled: p.enabled, loaded: p.enabled && (external || !state.shippedErrors.has(p.id)) };
    });
    // A runtime plugin that failed before it registered is still named
    for (const id of state.errors.keys()) {
      if (!rows.some((r) => r.id === id && r.source === 'external')) rows.push({ id, version: state.known.get(id)?.manifest.version, source: 'external', enabled: false, loaded: false });
    }
    for (const id of [...since.keys()]) if (!state.errors.has(id)) since.delete(id);
    return rows.map((row) => {
      // Errors are the runtime loader's: never a built-in's
      const message = row.source === 'external' ? state.errors.get(row.id) : undefined;
      if (message === undefined) return row;
      const seen = since.get(row.id);
      const at = seen?.message === message ? seen.at : now();
      since.set(row.id, { message, at });
      return { ...row, error: message, errorAt: at };
    });
  };

  const flush = () => {
    timer = undefined;
    if (stopped) return;
    const rows = snapshot();
    const text = JSON.stringify(rows);
    if (text === last) return;
    last = text;
    send(rows).catch((error) => {
      last = '';
      console.error('[runtime-plugin] could not report plugin status', error);
      clearTimeout(retry);
      if (!stopped) retry = setTimeout(schedule, RETRY_MS);
    });
  };
  const schedule = () => {
    if (timer === undefined) timer = setTimeout(flush, delayMs);
  };

  const stops = [registry.subscribe(schedule), runtime.subscribe(schedule)];
  schedule();
  return () => {
    stopped = true;
    if (timer !== undefined) clearTimeout(timer);
    if (retry !== undefined) clearTimeout(retry);
    stops.forEach((stop) => stop());
  };
}
