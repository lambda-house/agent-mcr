import type { PluginStorage } from '@lambda-house/workbench';
import { FORMER_IDS } from './shipped';

/** What Spatial Grid Mode kept in the window's storage as `rex-mode`, by its name now */
const KEPT: ReadonlyArray<[from: string, to: string]> = [
  ['rex-mode.grid-layout', 'spatial-grid.grid-layout'],
  ['rex-mode.grid-pan', 'spatial-grid.grid-pan'],
  ['agent-mcr-simple-folders', 'spatial-grid.pinned-folders'],
];
const LISTS = ['agent-mcr:enabled-plugins', 'agent-mcr:disabled-plugins'];

function idsIn(storage: PluginStorage, key: string): unknown[] {
  try {
    const list: unknown = JSON.parse(storage.getItem(key) ?? '[]');
    return Array.isArray(list) ? list : [];
  } catch {
    return [];
  }
}

/**
 * Brings what was kept under a plugin's former id to its id now (MCR-686),
 * before the registry reads which plugins are on. Once: what is moved is gone
 * from its old name, and what the new name holds already stays. A damaged
 * value moves as it is, for the plugin reads it with the same care as before.
 */
export function carryOver(storage: PluginStorage & Pick<Storage, 'removeItem'>): void {
  try {
    for (const [from, to] of FORMER_IDS) {
      const lists = LISTS.map((key) => ({ key, ids: idsIn(storage, key) }));
      const decided = lists.some(({ ids }) => ids.includes(to));
      for (const { key, ids } of lists) {
        if (ids.includes(from)) storage.setItem(key, JSON.stringify([...ids.filter((id) => id !== from), ...(decided ? [] : [to])]));
      }
    }
    for (const [from, to] of KEPT) {
      const value = storage.getItem(from);
      if (value === null) continue;
      if (storage.getItem(to) === null) storage.setItem(to, value);
      storage.removeItem(from);
    }
  } catch {
    // Blocked or full: what could not be moved stays under its old name for the next start
  }
}
