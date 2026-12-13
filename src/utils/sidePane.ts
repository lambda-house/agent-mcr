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

type Storage = Pick<globalThis.Storage, 'getItem' | 'setItem' | 'removeItem'>;

/** Keys of earlier builds, read once by `readSidePane` and then removed */
const LEGACY_STATS_KEY = 'hs-stats';
const LEGACY_CHANGES_TAB_KEY = 'hs-changes-tab';

/** What an earlier build kept, as the current values; null when nothing of it is there */
function legacy(storage: Storage): { side: SidePane; usageOpen?: true } | null {
  const kept = storage.getItem(SIDE_KEY);
  if (kept === 'usage') return { side: 'profile', usageOpen: true };
  if (kept === 'changes' && storage.getItem(LEGACY_CHANGES_TAB_KEY) === 'documents') return { side: 'documents' };
  if (kept === null && storage.getItem(LEGACY_STATS_KEY) !== null) return storage.getItem(LEGACY_STATS_KEY) === '1' ? { side: 'profile', usageOpen: true } : { side: '' };
  return null;
}

/**
 * The pane to open and whether Usage is unfolded in it. An earlier build's values are moved once (review P2):
 * `usage` (the Usage pane before MCR-495) and `hs-stats` at '1' (from when Usage was the only pane) open
 * Profile with Usage unfolded (unless `hs-usage` already says folded), a `changes` with `hs-changes-tab` at `documents` (from when the documents were
 * a tab of the Changes pane) opens Memory. The current keys are written and the old ones removed, so a later
 * fold of Usage is what the next start reads. A storage that refuses keeps the move for this window only
 */
export function readSidePane(storage: Storage): { side: SidePane; usageOpen: boolean } {
  const moved = legacy(storage);
  if (moved) {
    // A fold kept already (a build of MCR-495 before this move) is the viewer's choice and stays
    const folded = storage.getItem(USAGE_OPEN_KEY) === '0';
    try {
      storage.setItem(SIDE_KEY, moved.side);
      if (moved.usageOpen && !folded) storage.setItem(USAGE_OPEN_KEY, '1');
      storage.removeItem(LEGACY_STATS_KEY);
      storage.removeItem(LEGACY_CHANGES_TAB_KEY);
    } catch { /* not kept */ }
    return { side: moved.side, usageOpen: !folded };
  }
  const usageOpen = storage.getItem(USAGE_OPEN_KEY) !== '0';
  const kept = storage.getItem(SIDE_KEY);
  if (kept === 'profile' || kept === 'changes' || kept === 'documents' || kept === '') return { side: kept, usageOpen };
  return { side: '', usageOpen };
}

/** Keep the open pane; a storage that refuses keeps it for this window only */
export function saveSidePane(storage: Storage, side: SidePane): void {
  try { storage.setItem(SIDE_KEY, side); } catch { /* not kept */ }
}

/** Keep whether Usage is unfolded in the Profile pane */
export function saveUsageOpen(storage: Storage, open: boolean): void {
  try { storage.setItem(USAGE_OPEN_KEY, open ? '1' : '0'); } catch { /* not kept */ }
}
