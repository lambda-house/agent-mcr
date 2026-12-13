import { describe, expect, it } from 'vitest';
import { readSidePane, saveSidePane, saveUsageOpen } from './sidePane';

/** A localStorage stand-in holding `values` */
const store = (values: Record<string, string> = {}) => {
  const held = new Map(Object.entries(values));
  return { getItem: (k: string) => held.get(k) ?? null, setItem: (k: string, v: string) => { held.set(k, v); }, removeItem: (k: string) => { held.delete(k); }, held };
};

describe('the pane beside the terminal, as kept (MCR-495)', () => {
  it('opens Profile with Usage unfolded for a viewer who had the Usage pane open', () => {
    expect(readSidePane(store({ 'hs-side': 'usage' }))).toEqual({ side: 'profile', usageOpen: true });
    // A fold kept beside it (only a build of MCR-495 before the move wrote one) is the viewer's (review P2)
    expect(readSidePane(store({ 'hs-side': 'usage', 'hs-usage': '0' }))).toEqual({ side: 'profile', usageOpen: false });
  });

  it('reads the key from when Usage was the only pane', () => {
    expect(readSidePane(store({ 'hs-stats': '1' }))).toEqual({ side: 'profile', usageOpen: true });
    expect(readSidePane(store({ 'hs-stats': '0' }))).toEqual({ side: '', usageOpen: true });
    // The newer key wins
    expect(readSidePane(store({ 'hs-side': '', 'hs-stats': '1' })).side).toBe('');
  });

  it('moves an earlier value once, so a later fold of Usage outlives a reload (review P2)', () => {
    const earlier: Record<string, string>[] = [{ 'hs-side': 'usage' }, { 'hs-stats': '1' }, { 'hs-side': 'usage', 'hs-stats': '1' }];
    for (const before of earlier) {
      const s = store(before);
      expect(readSidePane(s)).toEqual({ side: 'profile', usageOpen: true });
      expect(Object.fromEntries(s.held)).toEqual({ 'hs-side': 'profile', 'hs-usage': '1' });
      // The viewer folds Usage, then the window starts again
      saveUsageOpen(s, false);
      expect(readSidePane(s)).toEqual({ side: 'profile', usageOpen: false });
      // And closes the pane: it stays closed
      saveSidePane(s, '');
      expect(readSidePane(s)).toEqual({ side: '', usageOpen: false });
    }
    // A fold a build of MCR-495 kept beside the earlier value is the viewer's, and stays
    const foldedBefore = store({ 'hs-side': 'usage', 'hs-stats': '1', 'hs-usage': '0' });
    expect(readSidePane(foldedBefore)).toEqual({ side: 'profile', usageOpen: false });
    expect(Object.fromEntries(foldedBefore.held)).toEqual({ 'hs-side': 'profile', 'hs-usage': '0' });
    const docs = store({ 'hs-side': 'changes', 'hs-changes-tab': 'documents', 'hs-usage': '0' });
    expect(readSidePane(docs)).toEqual({ side: 'documents', usageOpen: false });
    expect(Object.fromEntries(docs.held)).toEqual({ 'hs-side': 'documents', 'hs-usage': '0' });
    saveSidePane(docs, 'changes');
    expect(readSidePane(docs).side).toBe('changes');
    const closed = store({ 'hs-stats': '0' });
    expect(readSidePane(closed)).toEqual({ side: '', usageOpen: true });
    expect(Object.fromEntries(closed.held)).toEqual({ 'hs-side': '' });
  });

  it('opens Memory for the Documents tab of the older Changes pane', () => {
    expect(readSidePane(store({ 'hs-side': 'changes', 'hs-changes-tab': 'documents' })).side).toBe('documents');
    expect(readSidePane(store({ 'hs-side': 'changes', 'hs-changes-tab': 'changes' })).side).toBe('changes');
  });

  it('keeps the current values, and the fold of Usage', () => {
    for (const side of ['profile', 'changes', 'documents', ''] as const) expect(readSidePane(store({ 'hs-side': side })).side).toBe(side);
    expect(readSidePane(store({ 'hs-side': 'profile', 'hs-usage': '0' }))).toEqual({ side: 'profile', usageOpen: false });
    expect(readSidePane(store({ 'hs-side': 'profile', 'hs-usage': '1' }))).toEqual({ side: 'profile', usageOpen: true });
  });

  it('opens nothing for nothing kept or a value it does not know', () => {
    expect(readSidePane(store())).toEqual({ side: '', usageOpen: true });
    expect(readSidePane(store({ 'hs-side': 'later' }))).toEqual({ side: '', usageOpen: true });
  });

  it('writes the new values, and reads them back', () => {
    const s = store({ 'hs-side': 'usage' });
    saveSidePane(s, 'profile');
    saveUsageOpen(s, false);
    expect(s.held.get('hs-side')).toBe('profile');
    expect(s.held.get('hs-usage')).toBe('0');
    expect(readSidePane(s)).toEqual({ side: 'profile', usageOpen: false });
    saveUsageOpen(s, true);
    expect(readSidePane(s).usageOpen).toBe(true);
  });

  it('keeps going when the storage refuses a write', () => {
    const full = { getItem: () => null, setItem: () => { throw new Error('quota'); }, removeItem: () => { throw new Error('quota'); } };
    expect(() => { saveSidePane(full, 'changes'); saveUsageOpen(full, false); }).not.toThrow();
    // An earlier value is still read when the move cannot be written
    const refusing = { ...store({ 'hs-side': 'usage' }), setItem: () => { throw new Error('quota'); } };
    expect(readSidePane(refusing)).toEqual({ side: 'profile', usageOpen: true });
  });
});
