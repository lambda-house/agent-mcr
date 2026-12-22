import { describe, expect, it } from 'vitest';
import {
  MAX_WINDOW_H,
  MAX_WINDOW_W,
  MIN_WINDOW_H,
  MIN_WINDOW_W,
  addWindow,
  arrangeWindows,
  closeWindow,
  closeWindowsForSession,
  contentKey,
  defaultWindowSize,
  fitViewport,
  focusWindow,
  initialCanvas,
  moveWindow,
  pruneWindows,
  resizeWindow,
  setViewport,
  zoomViewportAt,
} from './canvasModel';

const surface = { w: 1200, h: 800 };

describe('canvasModel', () => {
  it('adds windows with default sizes, cascades positions, and focuses duplicates instead of cloning', () => {
    let state = initialCanvas();
    state = addWindow(state, { kind: 'session', sessionId: 's1' }, surface);
    expect(state.windows).toHaveLength(1);
    expect(state.windows[0]).toMatchObject({ id: 'win-1', content: { kind: 'session', sessionId: 's1' } });
    expect(state.windows[0].w).toBe(defaultWindowSize({ kind: 'session', sessionId: 's1' }).w);
    expect(state.focusedId).toBe('win-1');

    state = addWindow(state, { kind: 'view', view: 'changes', sessionId: 's1' }, surface);
    expect(state.windows).toHaveLength(2);
    expect(state.windows[1].content).toEqual({ kind: 'view', view: 'changes', sessionId: 's1' });
    expect(contentKey(state.windows[0].content)).not.toBe(contentKey(state.windows[1].content));

    const same = addWindow(state, { kind: 'session', sessionId: 's1' }, surface);
    expect(same.windows).toHaveLength(2);
    expect(same.windows.find((w) => w.id === 'win-1')?.z).toBeGreaterThan(
      same.windows.find((w) => w.id === 'win-2')!.z,
    );
    expect(same.focusedId).toBe('win-1');

    state = addWindow(state, { kind: 'session', sessionId: 's2' }, surface);
    expect(state.windows).toHaveLength(3);
    state = addWindow(state, { kind: 'view', view: 'changes', sessionId: 's2' }, surface);
    expect(state.windows).toHaveLength(4);
    expect(contentKey(state.windows[1].content)).not.toBe(contentKey(state.windows[2].content));
    expect(contentKey(state.windows[2].content)).not.toBe(contentKey(state.windows[3].content));
    expect(contentKey(state.windows[1].content)).not.toBe(contentKey(state.windows[3].content));
  });

  it('focuses, moves, resizes and closes windows while keeping one focused window', () => {
    let state = initialCanvas();
    state = addWindow(state, { kind: 'session', sessionId: 's1' }, surface);
    state = addWindow(state, { kind: 'session', sessionId: 's2' }, surface);
    expect(state.focusedId).toBe('win-2');

    state = focusWindow(state, 'win-1');
    expect(state.focusedId).toBe('win-1');
    expect(state.windows[0].z).toBeGreaterThan(state.windows[1].z);

    state = moveWindow(state, 'win-1', 120.4, 88.6);
    expect(state.windows[0]).toMatchObject({ x: 120, y: 89 });

    state = resizeWindow(state, 'win-1', 40, 10);
    expect(state.windows[0]).toMatchObject({ w: MIN_WINDOW_W, h: MIN_WINDOW_H });
    state = resizeWindow(state, 'win-1', 9000, 9000);
    expect(state.windows[0]).toMatchObject({ w: MAX_WINDOW_W, h: MAX_WINDOW_H });

    state = closeWindow(state, 'win-1');
    expect(state.windows.map((w) => w.id)).toEqual(['win-2']);
    expect(state.focusedId).toBe('win-2');
  });

  it('closes session windows and their scoped views without closing unscoped or other-session views', () => {
    let state = initialCanvas();
    state = addWindow(state, { kind: 'session', sessionId: 's1' }, surface);
    state = addWindow(state, { kind: 'session', sessionId: 's2' }, surface);
    state = addWindow(state, { kind: 'view', view: 'changes', sessionId: 's1' }, surface);
    state = addWindow(state, { kind: 'view', view: 'stats' }, surface);
    state = addWindow(state, { kind: 'view', view: 'documents', sessionId: 's2' }, surface);

    const closed = closeWindowsForSession(state, 's1');
    expect(closed.windows.map((w) => w.id)).toEqual(['win-2', 'win-4', 'win-5']);
    expect(closed.focusedId).toBe('win-5');

    const pruned = pruneWindows(state, (id) => id === 's2');
    expect(pruned.windows.map((w) => w.id)).toEqual(['win-2', 'win-4', 'win-5']);
  });

  it('opens a window beside its anchor: right when in view, below when the right is blocked', () => {
    const roomy = { w: 2000, h: 1200 };
    let state = addWindow(initialCanvas(), { kind: 'session', sessionId: 's1' }, roomy);
    const anchor = state.windows[0];
    const beside = addWindow(state, { kind: 'view', view: 'changes', sessionId: 's1' }, roomy, anchor);
    const view = beside.windows[1];
    expect(view).toMatchObject({ x: anchor.x + anchor.w + 16, y: anchor.y });

    // A second panel for the same agent takes the next free side instead of covering the first
    const second = addWindow(beside, { kind: 'view', view: 'profile', sessionId: 's1' }, roomy, anchor);
    const profile = second.windows[2];
    const overlaps = (a: typeof anchor, b: typeof anchor) =>
      a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y;
    expect(overlaps(profile, anchor)).toBe(false);
    expect(overlaps(profile, view)).toBe(false);
    expect(profile.y).toBe(anchor.y + anchor.h + 16);

    // In a tight viewport the panel drops below the agent window when there is no room on its right
    const tight = { w: 1200, h: 1500 };
    let small = addWindow(initialCanvas(), { kind: 'session', sessionId: 's1' }, tight);
    const only = small.windows[0];
    const under = addWindow(small, { kind: 'view', view: 'documents', sessionId: 's1' }, tight, only);
    expect(under.windows[1]).toMatchObject({ x: only.x, y: only.y + only.h + 16 });
  });

  it('tiles windows in the visible area and fits the viewport around all windows', () => {
    let state = initialCanvas();
    state = addWindow(state, { kind: 'session', sessionId: 's1' }, surface);
    state = addWindow(state, { kind: 'session', sessionId: 's2' }, surface);
    state = addWindow(state, { kind: 'view', view: 'stats' }, surface);
    state = addWindow(state, { kind: 'session', sessionId: 's3' }, surface);

    const arranged = arrangeWindows(state, surface);
    expect(arranged.windows.every((w) => w.x >= 0 && w.y >= 0)).toBe(true);
    expect(new Set(arranged.windows.map((w) => `${w.x},${w.y}`)).size).toBe(4);

    const fit = fitViewport(arranged.windows, surface);
    expect(fit.zoom).toBeGreaterThanOrEqual(0.35);
    expect(fit.zoom).toBeLessThanOrEqual(1);
    const minX = Math.min(...arranged.windows.map((w) => w.x));
    const maxX = Math.max(...arranged.windows.map((w) => w.x + w.w));
    expect(minX * fit.zoom + fit.x).toBeGreaterThanOrEqual(0);
    expect(maxX * fit.zoom + fit.x).toBeLessThanOrEqual(surface.w);
  });

  it('zooms around an anchor point and clamps the zoom range', () => {
    const base = { x: 0, y: 0, zoom: 1 };
    const zoomed = zoomViewportAt(base, 2, 400, 300);
    expect(zoomed).toEqual({ x: -400, y: -300, zoom: 2 });
    expect((400 - zoomed.x) / zoomed.zoom).toBe(400);
    expect((300 - zoomed.y) / zoomed.zoom).toBe(300);

    let state = setViewport(initialCanvas(), { x: 10, y: 20, zoom: 100 });
    expect(state.viewport).toEqual({ x: 10, y: 20, zoom: 2 });
    state = setViewport(state, { x: 10, y: 20, zoom: 0 });
    expect(state.viewport).toEqual({ x: 10, y: 20, zoom: 0.35 });
  });
});
