import { describe, expect, it } from 'vitest';
import { readSidePane, saveSidePane } from './sidePane';

/** A localStorage stand-in holding `values` */
const store = (values: Record<string, string> = {}) => {
  const held = new Map(Object.entries(values));
  return { getItem: (k: string) => held.get(k) ?? null, setItem: (k: string, v: string) => { held.set(k, v); }, removeItem: (k: string) => { held.delete(k); }, held };
};

describe('the pane beside the terminal, as kept (MCR-495)', () => {
  it('keeps the Timeline open over a reload', () => {
    const s = store();
    saveSidePane(s, 'timeline');
    expect(readSidePane(s)).toBe('timeline');
  });

  it('opens Profile for a viewer who had the Usage pane open', () => {
    expect(readSidePane(store({ 'hs-side': 'usage' }))).toBe('profile');
  });

  it('reads the key from when Usage was the only pane', () => {
    expect(readSidePane(store({ 'hs-stats': '1' }))).toBe('profile');
    expect(readSidePane(store({ 'hs-stats': '0' }))).toBe('');
    // The newer key wins
    expect(readSidePane(store({ 'hs-side': '', 'hs-stats': '1' }))).toBe('');
  });

  it('moves an earlier value once, so what the viewer does next outlives a reload (review P2)', () => {
    const earlier: Record<string, string>[] = [{ 'hs-side': 'usage' }, { 'hs-stats': '1' }, { 'hs-side': 'usage', 'hs-stats': '1' }];
    for (const before of earlier) {
      const s = store(before);
      expect(readSidePane(s)).toBe('profile');
      expect(Object.fromEntries(s.held)).toEqual({ 'hs-side': 'profile' });
      // The viewer closes the pane, then the window starts again: it stays closed
      saveSidePane(s, '');
      expect(readSidePane(s)).toBe('');
    }
    const docs = store({ 'hs-side': 'changes', 'hs-changes-tab': 'documents' });
    expect(readSidePane(docs)).toBe('documents');
    expect(Object.fromEntries(docs.held)).toEqual({ 'hs-side': 'documents' });
    saveSidePane(docs, 'changes');
    expect(readSidePane(docs)).toBe('changes');
    const closed = store({ 'hs-stats': '0' });
    expect(readSidePane(closed)).toBe('');
    expect(Object.fromEntries(closed.held)).toEqual({ 'hs-side': '' });
  });

  it('takes away the fold of Usage an earlier build kept, whatever it says (MCR-557)', () => {
    for (const fold of ['0', '1', 'what is this']) for (const side of ['profile', 'changes', 'documents', ''] as const) {
      const s = store({ 'hs-side': side, 'hs-usage': fold });
      expect(readSidePane(s)).toBe(side);
      expect(Object.fromEntries(s.held)).toEqual({ 'hs-side': side });
    }
    // Also beside a value that is moved, and alone
    const moved = store({ 'hs-side': 'usage', 'hs-stats': '1', 'hs-usage': '0' });
    expect(readSidePane(moved)).toBe('profile');
    expect(Object.fromEntries(moved.held)).toEqual({ 'hs-side': 'profile' });
    expect(readSidePane(store({ 'hs-usage': '0' }))).toBe('');
  });

  it('opens Memory for the Documents tab of the older Changes pane', () => {
    expect(readSidePane(store({ 'hs-side': 'changes', 'hs-changes-tab': 'documents' }))).toBe('documents');
    expect(readSidePane(store({ 'hs-side': 'changes', 'hs-changes-tab': 'changes' }))).toBe('changes');
  });

  it('keeps the current values, and opens nothing for nothing kept or a value it does not know', () => {
    for (const side of ['profile', 'changes', 'documents', ''] as const) {
      const s = store();
      saveSidePane(s, side);
      expect(readSidePane(s)).toBe(side);
    }
    expect(readSidePane(store())).toBe('');
    expect(readSidePane(store({ 'hs-side': 'later' }))).toBe('');
  });

  it('keeps going when the storage refuses a write', () => {
    const refuse = { setItem: () => { throw new Error('quota'); }, removeItem: () => { throw new Error('quota'); } };
    expect(() => saveSidePane({ ...store(), ...refuse }, 'changes')).not.toThrow();
    // An earlier value is still read when the move, or taking the fold away, cannot be written
    expect(readSidePane({ ...store({ 'hs-side': 'usage', 'hs-usage': '0' }), ...refuse })).toBe('profile');
    expect(readSidePane({ ...store({ 'hs-side': 'changes', 'hs-usage': '1' }), ...refuse })).toBe('changes');
  });
});
