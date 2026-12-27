/**
 * The pane beside a session's terminal (LiveWorkspace): its Profile with its
 * usage (MCR-495), its Changes (MCR-176), its Memory (the id stays
 * `documents`, MCR-462), its Timeline (MCR-727), or none. A viewer's preference, kept in localStorage.
 */
export type SidePane = '' | 'profile' | 'changes' | 'documents' | 'timeline';

/** The pane that is open, or '' */
export const SIDE_KEY = 'hs-side';

type Storage = Pick<globalThis.Storage, 'getItem' | 'setItem' | 'removeItem'>;

/** Keys of earlier builds: read once by `readSidePane`, then removed */
const LEGACY_STATS_KEY = 'hs-stats';
const LEGACY_CHANGES_TAB_KEY = 'hs-changes-tab';
/** Whether Usage was folded in the Profile pane, until MCR-557 took the fold away: never read, only removed */
const LEGACY_USAGE_OPEN_KEY = 'hs-usage';

/** The pane an earlier build kept, as the current value; null when nothing of it is there */
function legacy(storage: Storage): SidePane | null {
  const kept = storage.getItem(SIDE_KEY);
  if (kept === 'usage') return 'profile';
  if (kept === 'changes' && storage.getItem(LEGACY_CHANGES_TAB_KEY) === 'documents') return 'documents';
  if (kept === null && storage.getItem(LEGACY_STATS_KEY) !== null) return storage.getItem(LEGACY_STATS_KEY) === '1' ? 'profile' : '';
  return null;
}

/**
 * The pane to open. An earlier build's values are moved once (review P2): `usage` (the Usage pane before
 * MCR-495) and `hs-stats` at '1' (from when Usage was the only pane) open Profile, a `changes` with
 * `hs-changes-tab` at `documents` (from when the documents were a tab of the Changes pane) opens Memory.
 * The current key is written and the old ones removed. A storage that refuses keeps the move for this window only
 */
export function readSidePane(storage: Storage): SidePane {
  const moved = legacy(storage);
  try {
    storage.removeItem(LEGACY_USAGE_OPEN_KEY);
    if (moved !== null) {
      storage.setItem(SIDE_KEY, moved);
      storage.removeItem(LEGACY_STATS_KEY);
      storage.removeItem(LEGACY_CHANGES_TAB_KEY);
    }
  } catch { /* not kept */ }
  if (moved !== null) return moved;
  const kept = storage.getItem(SIDE_KEY);
  return kept === 'profile' || kept === 'changes' || kept === 'documents' || kept === 'timeline' ? kept : '';
}

/** Keep the open pane; a storage that refuses keeps it for this window only */
export function saveSidePane(storage: Storage, side: SidePane): void {
  try { storage.setItem(SIDE_KEY, side); } catch { /* not kept */ }
}
