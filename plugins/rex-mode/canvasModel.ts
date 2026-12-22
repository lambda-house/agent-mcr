export type CanvasView =
  | 'changes'
  | 'documents'
  | 'profile'
  | 'history'
  | 'slack'
  | 'board-reports'
  | 'board-notes'
  | 'board-work'
  | 'stats';

export const SCOPED_VIEWS: readonly CanvasView[] = ['changes', 'documents', 'profile'];

export const VIEW_TITLE: Record<CanvasView, string> = {
  changes: 'Changes',
  documents: 'Memory & Documents',
  profile: 'Profile & Usage',
  history: 'Past Sessions',
  slack: 'Integrations (Slack)',
  'board-reports': 'Reports',
  'board-notes': 'Bulletin Board',
  'board-work': 'Work',
  stats: 'All Session Stats',
};

export type CanvasContent =
  | { kind: 'session'; sessionId: string }
  | { kind: 'view'; view: CanvasView; sessionId?: string };

export interface CanvasWindow {
  id: string;
  content: CanvasContent;
  x: number;
  y: number;
  w: number;
  h: number;
  z: number;
  /** Playing its closing transition: drawn, not interactive, removed by `finishClose` */
  closing?: boolean;
}

export interface CanvasViewport {
  x: number;
  y: number;
  zoom: number;
}

export interface CanvasSize {
  w: number;
  h: number;
}

export interface CanvasPadding {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface CanvasState {
  windows: CanvasWindow[];
  focusedId: string | null;
  nextZ: number;
  nextWindowId: number;
  viewport: CanvasViewport;
}

export const DEFAULT_SESSION_SIZE = { w: 760, h: 470 };
export const DEFAULT_VIEW_SIZE = { w: 580, h: 440 };
export const MIN_WINDOW_W = 320;
export const MIN_WINDOW_H = 220;
export const MAX_WINDOW_W = 2400;
export const MAX_WINDOW_H = 1800;
export const MIN_ZOOM = 0.35;
export const MAX_ZOOM = 2;
export const CANVAS_PADDING: CanvasPadding = { top: 54, right: 24, bottom: 66, left: 24 };

export function initialCanvas(): CanvasState {
  return {
    windows: [],
    focusedId: null,
    nextZ: 1,
    nextWindowId: 1,
    viewport: { x: 0, y: 0, zoom: 1 },
  };
}

const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));

export function contentKey(content: CanvasContent): string {
  if (content.kind === 'session') return `session:${content.sessionId}`;
  return content.sessionId ? `view:${content.view}:${content.sessionId}` : `view:${content.view}`;
}

export function viewTitle(view: CanvasView): string {
  return VIEW_TITLE[view];
}

export function defaultWindowSize(content: CanvasContent): { w: number; h: number } {
  if (content.kind === 'session') return { ...DEFAULT_SESSION_SIZE };
  return { ...DEFAULT_VIEW_SIZE };
}

export function placeWindow(
  state: CanvasState,
  size: { w: number; h: number },
  viewportSize?: CanvasSize,
): { x: number; y: number } {
  const viewport = state.viewport;
  const zoom = viewport.zoom || 1;
  const surfaceW = viewportSize?.w ?? 1200;
  const surfaceH = viewportSize?.h ?? 800;
  const left = -viewport.x / zoom;
  const top = -viewport.y / zoom;
  const step = state.windows.length % 7;
  const cascadeX = (28 + step * 26) / zoom;
  const cascadeY = (58 + step * 24) / zoom;
  const visibleW = surfaceW / zoom;
  const visibleH = surfaceH / zoom;
  const maxX = left + Math.max(0, visibleW - Math.min(size.w, 160));
  const maxY = top + Math.max(0, visibleH - Math.min(size.h, 120));
  const x = Math.min(left + cascadeX, maxX);
  const y = Math.min(top + cascadeY, maxY);
  return { x: Math.round(x), y: Math.round(y) };
}

export function focusWindow(state: CanvasState, id: string): CanvasState {
  const index = state.windows.findIndex((w) => w.id === id);
  if (index < 0) return state;
  const topZ = state.windows.reduce((max, w) => Math.max(max, w.z), 0);
  const win = state.windows[index];
  if (state.focusedId === id && win.z === topZ) return state;
  const z = Math.max(state.nextZ, topZ + 1);
  const windows = state.windows.map((w, i) => (i === index ? { ...w, z } : w));
  return { ...state, windows, focusedId: id, nextZ: z + 1 };
}

export interface WindowRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

const WINDOW_GAP = 16;

function overlaps(a: WindowRect, b: WindowRect): boolean {
  return a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y;
}

/**
 * Where a window opens beside another one: to its right, below it, left or above, taking the first
 * spot that overlaps nothing and sits in view, then any free spot, then a cascade off its corner.
 */
export function placeWindowNear(
  state: CanvasState,
  anchor: WindowRect,
  size: { w: number; h: number },
  viewportSize?: CanvasSize,
): { x: number; y: number } {
  const zoom = state.viewport.zoom || 1;
  const surfaceW = viewportSize?.w ?? 1200;
  const surfaceH = viewportSize?.h ?? 800;
  const left = -state.viewport.x / zoom;
  const top = -state.viewport.y / zoom;
  const right = left + surfaceW / zoom;
  const bottom = top + surfaceH / zoom;
  const candidates = [
    { x: anchor.x + anchor.w + WINDOW_GAP, y: anchor.y },
    { x: anchor.x, y: anchor.y + anchor.h + WINDOW_GAP },
    { x: anchor.x - size.w - WINDOW_GAP, y: anchor.y },
    { x: anchor.x, y: anchor.y - size.h - WINDOW_GAP },
    { x: anchor.x + anchor.w + WINDOW_GAP, y: anchor.y + anchor.h - size.h },
    { x: anchor.x + anchor.w - size.w, y: anchor.y + anchor.h + WINDOW_GAP },
  ].map((p) => ({ x: Math.round(p.x), y: Math.round(p.y) }));
  const inView = (p: { x: number; y: number }) =>
    p.x >= left - 1 && p.y >= top - 1 && p.x + size.w <= right + 1 && p.y + size.h <= bottom + 1;
  const clear = (p: { x: number; y: number }) =>
    !state.windows.some((w) => overlaps({ x: p.x, y: p.y, w: size.w, h: size.h }, w));
  const spot = candidates.find((p) => inView(p) && clear(p)) ?? candidates.find(clear);
  if (spot) return spot;
  // Crowded around the anchor: step away from its corner until a free spot opens up.
  for (let step = 1; step <= 40; step += 1) {
    const p = { x: candidates[0].x + step * 24, y: candidates[0].y + step * 24 };
    if (clear(p)) return p;
  }
  return candidates[0];
}

export function addWindow(
  state: CanvasState,
  content: CanvasContent,
  viewportSize?: CanvasSize,
  anchor?: WindowRect | null,
): CanvasState {
  const key = contentKey(content);
  const existing = state.windows.find((w) => contentKey(w.content) === key);
  if (existing?.closing) {
    // Opened again while it was closing: it stays, and is the window in front
    const reopened = { ...state, windows: state.windows.map((w) => (w.id === existing.id ? { ...w, closing: false } : w)) };
    return focusWindow({ ...reopened, focusedId: null }, existing.id);
  }
  if (existing) return focusWindow(state, existing.id);
  const size = defaultWindowSize(content);
  const { x, y } = anchor
    ? placeWindowNear(state, anchor, size, viewportSize)
    : placeWindow(state, size, viewportSize);
  const id = `win-${state.nextWindowId}`;
  const win: CanvasWindow = {
    id,
    content,
    x,
    y,
    w: size.w,
    h: size.h,
    z: state.nextZ,
  };
  return {
    ...state,
    windows: [...state.windows, win],
    focusedId: id,
    nextZ: state.nextZ + 1,
    nextWindowId: state.nextWindowId + 1,
  };
}

export function moveWindow(state: CanvasState, id: string, x: number, y: number): CanvasState {
  const nextX = Math.round(x);
  const nextY = Math.round(y);
  const win = state.windows.find((w) => w.id === id);
  if (!win || (win.x === nextX && win.y === nextY)) return state;
  return {
    ...state,
    windows: state.windows.map((w) => (w.id === id ? { ...w, x: nextX, y: nextY } : w)),
  };
}

export function resizeWindow(state: CanvasState, id: string, w: number, h: number): CanvasState {
  const nextW = Math.round(clamp(w, MIN_WINDOW_W, MAX_WINDOW_W));
  const nextH = Math.round(clamp(h, MIN_WINDOW_H, MAX_WINDOW_H));
  const win = state.windows.find((candidate) => candidate.id === id);
  if (!win || (win.w === nextW && win.h === nextH)) return state;
  return {
    ...state,
    windows: state.windows.map((candidate) =>
      candidate.id === id ? { ...candidate, w: nextW, h: nextH } : candidate,
    ),
  };
}

function refocusAfterRemoval(
  previous: CanvasState,
  windows: CanvasWindow[],
): CanvasState {
  let focusedId = previous.focusedId;
  if (!windows.some((w) => w.id === focusedId && !w.closing)) {
    const top = windows.filter((w) => !w.closing).reduce<CanvasWindow | undefined>(
      (best, w) => (!best || w.z > best.z ? w : best),
      undefined,
    );
    focusedId = top?.id ?? null;
  }
  return { ...previous, windows, focusedId };
}

export function closeWindow(state: CanvasState, id: string): CanvasState {
  if (!state.windows.some((w) => w.id === id)) return state;
  return refocusAfterRemoval(
    state,
    state.windows.filter((w) => w.id !== id),
  );
}

/** Starts a window's closing transition; focus moves to the window behind it. */
export function beginClose(state: CanvasState, id: string): CanvasState {
  const win = state.windows.find((w) => w.id === id);
  if (!win || win.closing) return state;
  return refocusAfterRemoval(
    state,
    state.windows.map((w) => (w.id === id ? { ...w, closing: true } : w)),
  );
}

/** Removes a window whose closing transition ended, unless it was opened again meanwhile. */
export function finishClose(state: CanvasState, id: string): CanvasState {
  return state.windows.some((w) => w.id === id && w.closing) ? closeWindow(state, id) : state;
}

export function closeWindowsForSession(state: CanvasState, sessionId: string): CanvasState {
  const windows = state.windows.filter((w) =>
    w.content.kind === 'session'
      ? w.content.sessionId !== sessionId
      : w.content.sessionId !== sessionId,
  );
  if (windows.length === state.windows.length) return state;
  return refocusAfterRemoval(state, windows);
}

export function pruneWindows(
  state: CanvasState,
  hasSession: (sessionId: string) => boolean,
): CanvasState {
  const windows = state.windows.filter((w) => {
    if (w.content.kind === 'session') return hasSession(w.content.sessionId);
    return w.content.sessionId === undefined || hasSession(w.content.sessionId);
  });
  if (windows.length === state.windows.length) return state;
  return refocusAfterRemoval(state, windows);
}

export function setViewport(state: CanvasState, viewport: CanvasViewport): CanvasState {
  const zoom = clamp(viewport.zoom, MIN_ZOOM, MAX_ZOOM);
  const next = { x: viewport.x, y: viewport.y, zoom };
  if (
    next.x === state.viewport.x &&
    next.y === state.viewport.y &&
    next.zoom === state.viewport.zoom
  ) {
    return state;
  }
  return { ...state, viewport: next };
}

export function zoomViewportAt(
  viewport: CanvasViewport,
  factor: number,
  surfaceX: number,
  surfaceY: number,
): CanvasViewport {
  const zoom = clamp(viewport.zoom * factor, MIN_ZOOM, MAX_ZOOM);
  if (zoom === viewport.zoom) return viewport;
  const worldX = (surfaceX - viewport.x) / viewport.zoom;
  const worldY = (surfaceY - viewport.y) / viewport.zoom;
  return {
    x: surfaceX - worldX * zoom,
    y: surfaceY - worldY * zoom,
    zoom,
  };
}

export function fitViewport(
  windows: Array<Pick<CanvasWindow, 'x' | 'y' | 'w' | 'h'>>,
  surface: CanvasSize,
  padding: CanvasPadding = CANVAS_PADDING,
): CanvasViewport {
  if (windows.length === 0) return { x: 0, y: 0, zoom: 1 };
  const minX = Math.min(...windows.map((w) => w.x));
  const minY = Math.min(...windows.map((w) => w.y));
  const maxX = Math.max(...windows.map((w) => w.x + w.w));
  const maxY = Math.max(...windows.map((w) => w.y + w.h));
  const boxW = Math.max(1, maxX - minX);
  const boxH = Math.max(1, maxY - minY);
  const availW = Math.max(1, surface.w - padding.left - padding.right);
  const availH = Math.max(1, surface.h - padding.top - padding.bottom);
  const zoom = clamp(Math.min(availW / boxW, availH / boxH), MIN_ZOOM, 1);
  const x = padding.left + (availW - boxW * zoom) / 2 - minX * zoom;
  const y = padding.top + (availH - boxH * zoom) / 2 - minY * zoom;
  return { x, y, zoom };
}

export function arrangeWindows(
  state: CanvasState,
  surface: CanvasSize,
  padding: CanvasPadding = CANVAS_PADDING,
): CanvasState {
  const count = state.windows.length;
  if (count === 0) return state;
  const zoom = state.viewport.zoom || 1;
  const left = -state.viewport.x / zoom + padding.left / zoom;
  const top = -state.viewport.y / zoom + padding.top / zoom;
  const availW = Math.max(MIN_WINDOW_W, surface.w / zoom - (padding.left + padding.right) / zoom);
  const availH = Math.max(MIN_WINDOW_H, surface.h / zoom - (padding.top + padding.bottom) / zoom);
  const cols = count === 1 ? 1 : Math.ceil(Math.sqrt(count));
  const rows = Math.ceil(count / cols);
  const gap = 14 / zoom;
  const cellW = Math.max(MIN_WINDOW_W, (availW - gap * (cols - 1)) / cols);
  const cellH = Math.max(MIN_WINDOW_H, (availH - gap * (rows - 1)) / rows);
  const windows = state.windows.map((win, index) => {
    const col = index % cols;
    const row = Math.floor(index / cols);
    return {
      ...win,
      x: Math.round(left + col * (cellW + gap)),
      y: Math.round(top + row * (cellH + gap)),
      w: Math.round(Math.min(cellW, MAX_WINDOW_W)),
      h: Math.round(Math.min(cellH, MAX_WINDOW_H)),
    };
  });
  return { ...state, windows };
}
