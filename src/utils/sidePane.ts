/**
 * The pane beside a session's terminal (LiveWorkspace): its Profile with
 * Usage below it (MCR-495), its Changes (MCR-176), its Memory (the id stays
 * `documents`, MCR-462), or none. A viewer's preference, kept in localStorage.
 */
export type SidePane = '' | 'profile' | 'changes' | 'documents';

/** The pane that is open, or '' */
export const SIDE_KEY = 'hs-side';
/** '0' while Usage is folded in the Profile pane; anything else, or nothing, is open */
export const USAGE_OPEN_KEY = 'hs-usage';

type Storage = Pick<globalThis.Storage, 'getItem' | 'setItem'>;

/**
 * The pane to open and whether Usage is unfolded in it. Older values stay
 * readable: `usage` (the Usage pane before MCR-495) opens Profile with Usage
 * open; `hs-stats` is the key from when Usage was the only pane; a `changes`
 * with `hs-changes-tab` at `documents` is from when the documents were a tab
 * of the Changes pane.
 */
export function readSidePane(storage: Storage): { side: SidePane; usageOpen: boolean } {
  const usageOpen = storage.getItem(USAGE_OPEN_KEY) !== '0';
  const kept = storage.getItem(SIDE_KEY);
  if (kept === 'usage') return { side: 'profile', usageOpen: true };
  if (kept === 'changes' && storage.getItem('hs-changes-tab') === 'documents') return { side: 'documents', usageOpen };
  if (kept === 'profile' || kept === 'changes' || kept === 'documents' || kept === '') return { side: kept, usageOpen };
  return storage.getItem('hs-stats') === '1' ? { side: 'profile', usageOpen: true } : { side: '', usageOpen };
}

/** Keep the open pane; a storage that refuses keeps it for this window only */
export function saveSidePane(storage: Storage, side: SidePane): void {
  try { storage.setItem(SIDE_KEY, side); } catch { /* not kept */ }
}

/** Keep whether Usage is unfolded in the Profile pane */
export function saveUsageOpen(storage: Storage, open: boolean): void {
  try { storage.setItem(USAGE_OPEN_KEY, open ? '1' : '0'); } catch { /* not kept */ }
}
