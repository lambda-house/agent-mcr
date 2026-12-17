import { useCallback, useSyncExternalStore } from 'react';
import { pluginRegistry } from './sdk';

/**
 * Host-owned per-plugin state for runtime plugins. A hot swap unmounts and remounts the plugin's
 * tree, so view state in `useState` is lost; this survives it. It is cleared when the plugin is
 * disabled or removed, never on a swap (a swap is unregister + register with the plugin still on).
 */
const states = new Map<string, Map<string, unknown>>();
const listeners = new Set<() => void>();

const notify = () => listeners.forEach((fn) => fn());
const subscribe = (fn: () => void) => {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
};

/** Forget a plugin's state (disable, removal). */
export function clearPluginState(pluginId: string): void {
  if (states.delete(pluginId)) notify();
}

// Disabling goes through the workbench's registry from Settings, so watch it rather than wrap setEnabled.
pluginRegistry.subscribe(() => {
  for (const id of [...states.keys()]) {
    if (!pluginRegistry.isEnabled(id)) clearPluginState(id);
  }
});

function read<T>(pluginId: string, key: string, initial: T | (() => T)): T {
  let bag = states.get(pluginId);
  if (!bag) states.set(pluginId, (bag = new Map()));
  // Stored on first read so an object `initial` is one value across renders.
  if (!bag.has(key)) bag.set(key, typeof initial === 'function' ? (initial as () => T)() : initial);
  return bag.get(key) as T;
}

/** `useState` whose value outlives a hot swap of the plugin `pluginId`. */
export function usePluginState<T>(
  pluginId: string,
  key: string,
  initial: T | (() => T),
): [T, (next: T | ((prev: T) => T)) => void] {
  const value = useSyncExternalStore(subscribe, () => read(pluginId, key, initial));
  const set = useCallback(
    (next: T | ((prev: T) => T)) => {
      const prev = read(pluginId, key, initial);
      const value = typeof next === 'function' ? (next as (p: T) => T)(prev) : next;
      if (Object.is(value, prev)) return;
      states.get(pluginId)?.set(key, value);
      notify();
    },
    // `initial` only matters before the first read
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [pluginId, key],
  );
  return [value, set];
}
