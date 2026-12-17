import { useCallback, useLayoutEffect, useRef, type MouseEvent, type RefObject } from 'react';

/** A mouse click this soon after something moved is dropped: it was aimed at what stood there before */
export const SETTLE_MS = 500;

/**
 * How far, in px, a part may shift or grow and still be where it was: a time
 * that ticks ("9m ago", "10m ago") makes its neighbours a little narrower, and
 * the layout rounds. Less than the space between two buttons, so no click
 * reaches another one; small shifts add up, as the place last counted stays.
 */
const ASIDE = 7;
const DOWN = 1;

type Place = { el: Element; left: number; top: number; width: number; height: number };
const same = (a: Place, b: Place) => a.el === b.el
  && Math.abs(a.left - b.left) <= ASIDE && Math.abs(a.width - b.width) <= ASIDE && Math.abs(a.top - b.top) <= DOWN && Math.abs(a.height - b.height) <= DOWN;

/** What a click can hit, and what pushes it when it comes, goes or grows */
const DRAWN = '.nl-notice, section, li, p, button';

/**
 * Drops a mouse click that was aimed before the last move in `box`. What a
 * move is follows from what is drawn, never from a list of the fields a row is
 * drawn from: after each render, and when a part changed its size without one,
 * every part is measured, and one that came, went, stands elsewhere or has
 * another size is a move. Places are the layout's, relative to the content: a
 * scroll by the person moves nothing. The first measure, when the list opens,
 * is a move as well: what was aimed at then stood in what the list covers.
 */
export function useSettleGuard(box: RefObject<HTMLElement | null>) {
  const drawn = useRef<Place[] | null>(null);
  const lastMove = useRef(0);
  const pressedAt = useRef<number | null>(null);
  const watched = useRef(new WeakSet<Element>());
  const watcher = useRef<ResizeObserver | null>(null);

  /** Something moved that is no change of the layout: the app scrolled */
  const moved = useCallback(() => { lastMove.current = Date.now(); }, []);
  const measure = useCallback(() => {
    const root = box.current;
    if (!root) return;
    const now: Place[] = [{ el: root, left: root.offsetLeft, top: root.offsetTop, width: 0, height: 0 }];
    for (const el of root.querySelectorAll<HTMLElement>(DRAWN)) {
      let left = 0; let top = 0;
      // A heading sticks to the top while the person scrolls: the place of what is in it says nothing, its part is measured
      if (!el.closest('h3')) for (let at: Element | null = el; at instanceof HTMLElement && at !== root; at = at.offsetParent) { left += at.offsetLeft; top += at.offsetTop; }
      now.push({ el, left, top, width: el.offsetWidth, height: el.offsetHeight });
      if (watcher.current && el.tagName !== 'BUTTON' && !watched.current.has(el)) { watched.current.add(el); watcher.current.observe(el); }
    }
    const before = drawn.current;
    if (before?.length === now.length && now.every((place, i) => same(place, before[i]))) return;
    drawn.current = now;
    moved();
  }, [box, moved]);

  useLayoutEffect(() => {
    if (typeof ResizeObserver === 'undefined') return;
    watcher.current = new ResizeObserver(() => measure());
    return () => { watcher.current?.disconnect(); watcher.current = null; watched.current = new WeakSet(); };
  }, [measure]);
  useLayoutEffect(measure);

  const onPointerDownCapture = useCallback(() => { pressedAt.current = Date.now(); }, []);
  const onClickCapture = useCallback((e: MouseEvent) => {
    // The keyboard's click counts none: its focus is on a button, not on a place
    if (!e.detail || !e.currentTarget.contains(e.target as Node)) return;
    measure();
    // Aimed when the button went down: a move since then drops it too, however long it was held
    const aimed = pressedAt.current ?? Date.now();
    pressedAt.current = null;
    if (aimed - lastMove.current < SETTLE_MS) { e.preventDefault(); e.stopPropagation(); }
  }, [measure]);
  return { moved, onPointerDownCapture, onClickCapture };
}
