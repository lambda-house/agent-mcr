/**
 * Pure geometry of the Spatial Grid view: cells, collisions, free-cell search, panning limits and
 * an A* router that draws orthogonal links through the gutters between cards.
 *
 * Coordinates are world pixels (the grid's own origin, before panning); the view moves the whole
 * world by its pan, so routes do not change while the person scrolls.
 */

export const GRID = {
  CELL_W: 108,
  CELL_H: 72,
  GAP: 18,
  PITCH_X: 126,
  PITCH_Y: 90,
  PAD: 24,
  TOP: 44,
} as const;

/** A collapsed project's tile is this many cells wide, one cell high. */
export const TILE_SPAN = 4;

export interface Cell {
  col: number;
  row: number;
}

export interface GridRect extends Cell {
  colSpan: number;
  rowSpan: number;
}

export interface Obstacle extends GridRect {
  id: string;
}

/** Cell bounds; `maxCol` and `maxRow` are exclusive. */
export interface Bounds {
  minCol: number;
  maxCol: number;
  minRow: number;
  maxRow: number;
}

export interface Point {
  x: number;
  y: number;
}

export interface PxRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface Metrics {
  cumLens: number[];
  totalLen: number;
}

export interface GridEdge {
  id: string;
  from: string;
  to: string;
}

export interface RoutedEdge {
  d: string;
  points: Point[];
  metrics: Metrics;
  start: Point;
  end: Point;
  mid: Point;
  /** Direction of the last segment in degrees, for the arrowhead */
  angle: number;
}

export function clamp(value: number, min: number, max: number): number {
  const v = Number.isFinite(value) ? value : min;
  return min > max ? min : Math.max(min, Math.min(max, v));
}

export function spanPx(span: number, cell: number): number {
  return Math.max(24, span * cell + (span - 1) * GRID.GAP);
}

export function gridToPx(r: GridRect): PxRect {
  return {
    left: GRID.PAD + r.col * GRID.PITCH_X,
    top: GRID.TOP + r.row * GRID.PITCH_Y,
    width: spanPx(r.colSpan, GRID.CELL_W),
    height: spanPx(r.rowSpan, GRID.CELL_H),
  };
}

export function pxToGrid(x: number, y: number): Cell {
  return {
    col: Math.round((x - GRID.PAD) / GRID.PITCH_X),
    row: Math.round((y - GRID.TOP) / GRID.PITCH_Y),
  };
}

export function rectsOverlap(a: GridRect, b: GridRect): boolean {
  return !(
    a.col + a.colSpan <= b.col ||
    a.col >= b.col + b.colSpan ||
    a.row + a.rowSpan <= b.row ||
    a.row >= b.row + b.rowSpan
  );
}

export function hasCollision(candidate: GridRect, obstacles: Obstacle[], ignore?: ReadonlySet<string>): boolean {
  return obstacles.some((o) => !ignore?.has(o.id) && rectsOverlap(candidate, o));
}

export function boundsOf(rects: GridRect[]): Bounds | null {
  if (!rects.length) return null;
  let minCol = Infinity;
  let maxCol = -Infinity;
  let minRow = Infinity;
  let maxRow = -Infinity;
  for (const r of rects) {
    minCol = Math.min(minCol, r.col);
    maxCol = Math.max(maxCol, r.col + r.colSpan);
    minRow = Math.min(minRow, r.row);
    maxRow = Math.max(maxRow, r.row + r.rowSpan);
  }
  return { minCol, maxCol, minRow, maxRow };
}

export function contentBounds(obstacles: GridRect[]): Bounds {
  return boundsOf(obstacles) ?? { minCol: 0, maxCol: 9, minRow: 0, maxRow: 4 };
}

/** The free spot for a rect nearest to the preferred cell. */
export function findFreeCell(
  colSpan: number,
  rowSpan: number,
  obstacles: Obstacle[],
  pref: Cell = { col: 0, row: 0 },
  ignoreId?: string,
): Cell {
  const ignore = ignoreId ? new Set([ignoreId]) : undefined;
  if (!hasCollision({ ...pref, colSpan, rowSpan }, obstacles, ignore)) return pref;
  const b = contentBounds(obstacles);
  const minC = Math.min(b.minCol - colSpan, pref.col);
  // Room for the rect right beside the content on every side
  const maxC = Math.max(b.maxCol + colSpan, pref.col + colSpan);
  const minR = Math.min(b.minRow - rowSpan, pref.row);
  const maxR = Math.max(b.maxRow + rowSpan, pref.row + rowSpan);
  let best: Cell | null = null;
  let bestDist = Infinity;
  for (let row = minR; row <= maxR - rowSpan; row += 1) {
    for (let col = minC; col <= maxC - colSpan; col += 1) {
      if (hasCollision({ col, row, colSpan, rowSpan }, obstacles, ignore)) continue;
      // On a tie, below or right of the preferred cell wins over above or left
      const dist = Math.hypot(col - pref.col, row - pref.row) + (col < pref.col || row < pref.row ? 1e-3 : 0);
      if (dist < bestDist) {
        bestDist = dist;
        best = { col, row };
      }
    }
  }
  return best ?? { col: b.maxCol, row: b.minRow };
}

/** Packs items row by row from an origin, at most `maxRowWidth` cells wide, around the obstacles. */
export function packRects(
  items: Array<{ id: string; colSpan: number; rowSpan: number }>,
  obstacles: Obstacle[],
  origin: Cell,
  maxRowWidth: number,
): Record<string, Cell> {
  const placed = [...obstacles];
  const out: Record<string, Cell> = {};
  for (const item of items) {
    let found: Cell | null = null;
    for (let row = origin.row; row <= origin.row + 24 && !found; row += 1) {
      const lastCol = origin.col + Math.max(item.colSpan, maxRowWidth) - item.colSpan;
      for (let col = origin.col; col <= lastCol; col += 1) {
        if (!hasCollision({ col, row, colSpan: item.colSpan, rowSpan: item.rowSpan }, placed)) {
          found = { col, row };
          break;
        }
      }
    }
    found ??= findFreeCell(item.colSpan, item.rowSpan, placed, origin);
    out[item.id] = found;
    placed.push({ id: item.id, ...found, colSpan: item.colSpan, rowSpan: item.rowSpan });
  }
  return out;
}

/** How much of the content always stays in view, in px, however far it is panned */
export const PAN_KEEP = 160;

/**
 * Keeps some of the content in view: it can be panned until only PAN_KEEP px of it show at an edge.
 * It used to pin the content to its top left edge, so moving the top or left group (which moves that
 * edge) shifted everything else on screen; a pan that already shows the content is now left alone.
 */
export function clampPan(pan: Point, bounds: Bounds, viewW: number, viewH: number): Point {
  const innerW = Math.max(160, viewW - GRID.PAD * 2);
  const innerH = Math.max(120, viewH - GRID.TOP - GRID.PAD);
  const left = bounds.minCol * GRID.PITCH_X;
  const right = bounds.maxCol * GRID.PITCH_X - GRID.GAP;
  const top = bounds.minRow * GRID.PITCH_Y;
  const bottom = bounds.maxRow * GRID.PITCH_Y - GRID.GAP;
  const keepX = Math.min(PAN_KEEP, right - left);
  const keepY = Math.min(PAN_KEEP, bottom - top);
  return {
    x: clamp(pan.x, keepX - right, innerW - keepX - left),
    y: clamp(pan.y, keepY - bottom, innerH - keepY - top),
  };
}

/** The pan that centres a rect in the view, within the limits of `clampPan`. */
export function focusPan(r: GridRect, bounds: Bounds, viewW: number, viewH: number): Point {
  const innerW = Math.max(160, viewW - GRID.PAD * 2);
  const innerH = Math.max(120, viewH - GRID.TOP - GRID.PAD);
  const cx = r.col * GRID.PITCH_X + spanPx(r.colSpan, GRID.CELL_W) / 2;
  const cy = r.row * GRID.PITCH_Y + spanPx(r.rowSpan, GRID.CELL_H) / 2;
  return clampPan({ x: innerW / 2 - cx, y: innerH / 2 - cy }, bounds, viewW, viewH);
}

/* ---------------------------------------------------------------------------------------------
   Polylines
   --------------------------------------------------------------------------------------------- */

/** Drops repeated points and the middle points of straight runs. */
export function simplifyOrthogonal(raw: Point[]): Point[] {
  const pts: Point[] = [];
  for (const p of raw) {
    if (!Number.isFinite(p.x) || !Number.isFinite(p.y)) continue;
    const last = pts[pts.length - 1];
    if (!last || Math.hypot(p.x - last.x, p.y - last.y) >= 0.75) pts.push(p);
  }
  if (pts.length <= 2) return pts;
  const clean = [pts[0]];
  for (let i = 1; i < pts.length - 1; i += 1) {
    const a = clean[clean.length - 1];
    const b = pts[i];
    const c = pts[i + 1];
    const sameX = Math.abs(a.x - b.x) < 0.75 && Math.abs(b.x - c.x) < 0.75;
    const sameY = Math.abs(a.y - b.y) < 0.75 && Math.abs(b.y - c.y) < 0.75;
    if (!sameX && !sameY) clean.push(b);
  }
  clean.push(pts[pts.length - 1]);
  return clean;
}

/** An SVG path through the points with rounded corners. */
export function roundedPath(points: Point[], radius = 10): string {
  const pts = simplifyOrthogonal(points);
  if (!pts.length) return '';
  const cmds = [`M ${pts[0].x} ${pts[0].y}`];
  for (let i = 1; i < pts.length - 1; i += 1) {
    const prev = pts[i - 1];
    const cur = pts[i];
    const next = pts[i + 1];
    const len1 = Math.hypot(cur.x - prev.x, cur.y - prev.y);
    const len2 = Math.hypot(next.x - cur.x, next.y - cur.y);
    if (len1 < 0.5 || len2 < 0.5) continue;
    const r = Math.min(radius, len1 / 2, len2 / 2);
    cmds.push(`L ${cur.x - ((cur.x - prev.x) / len1) * r} ${cur.y - ((cur.y - prev.y) / len1) * r}`);
    cmds.push(`Q ${cur.x} ${cur.y} ${cur.x + ((next.x - cur.x) / len2) * r} ${cur.y + ((next.y - cur.y) / len2) * r}`);
  }
  if (pts.length > 1) cmds.push(`L ${pts[pts.length - 1].x} ${pts[pts.length - 1].y}`);
  return cmds.join(' ');
}

export function polylineMetrics(points: Point[]): Metrics {
  const cumLens = [0];
  let totalLen = 0;
  for (let i = 0; i < points.length - 1; i += 1) {
    totalLen += Math.hypot(points[i + 1].x - points[i].x, points[i + 1].y - points[i].y);
    cumLens.push(totalLen);
  }
  return { cumLens, totalLen };
}

/** The point at fraction `t` (0..1) of the polyline's length. */
export function samplePolyline(points: Point[], t: number, metrics = polylineMetrics(points)): Point {
  if (!points.length) return { x: 0, y: 0 };
  const { cumLens, totalLen } = metrics;
  if (points.length === 1 || totalLen <= 0.001) return points[points.length - 1];
  const target = clamp(t, 0, 1) * totalLen;
  for (let i = 0; i < points.length - 1; i += 1) {
    if (target <= cumLens[i + 1] || i === points.length - 2) {
      const seg = cumLens[i + 1] - cumLens[i];
      const k = seg > 0.001 ? clamp((target - cumLens[i]) / seg, 0, 1) : 1;
      return {
        x: points[i].x + (points[i + 1].x - points[i].x) * k,
        y: points[i].y + (points[i + 1].y - points[i].y) * k,
      };
    }
  }
  return points[points.length - 1];
}

/* ---------------------------------------------------------------------------------------------
   Router: A* over the gutter lattice (the lines between cells), with turn and congestion costs
   --------------------------------------------------------------------------------------------- */

interface GutterNode {
  gx: number;
  gy: number;
}

const segKey = (x1: number, y1: number, x2: number, y2: number) =>
  x1 < x2 || (x1 === x2 && y1 < y2) ? `${x1},${y1}:${x2},${y2}` : `${x2},${y2}:${x1},${y1}`;

/** The vertical gutter line x=gx between rows gy and gy+1 runs through a card. */
function verticalBlocked(gx: number, gy: number, obstacles: Obstacle[]): boolean {
  return obstacles.some((o) => o.col < gx && gx < o.col + o.colSpan && o.row <= gy && gy < o.row + o.rowSpan);
}

/** The horizontal gutter line y=gy between columns gx and gx+1 runs through a card. */
function horizontalBlocked(gx: number, gy: number, obstacles: Obstacle[]): boolean {
  return obstacles.some((o) => o.row < gy && gy < o.row + o.rowSpan && o.col <= gx && gx < o.col + o.colSpan);
}

export function findGutterPath(
  start: GutterNode,
  end: GutterNode,
  limits: Bounds,
  obstacles: Obstacle[],
  congestion: Map<string, number>,
  blocked?: (a: GutterNode, b: GutterNode) => boolean,
): GutterNode[] | null {
  if (start.gx === end.gx && start.gy === end.gy) return [start];
  const TURN = 2.8;
  const CROWD = 2.4;
  type State = GutterNode & { dir: number; g: number; f: number; key: string };
  const key = (gx: number, gy: number, dir: number) => `${gx},${gy},${dir}`;
  const h = (gx: number, gy: number) => Math.abs(gx - end.gx) + Math.abs(gy - end.gy);
  const startKey = key(start.gx, start.gy, 0);
  const open: State[] = [{ ...start, dir: 0, g: 0, f: h(start.gx, start.gy), key: startKey }];
  const gScore = new Map<string, number>([[startKey, 0]]);
  const cameFrom = new Map<string, { prev: string; node: GutterNode }>();
  const closed = new Set<string>();
  const steps = [
    { dx: 1, dy: 0, dir: 1 },
    { dx: -1, dy: 0, dir: 1 },
    { dx: 0, dy: 1, dir: 2 },
    { dx: 0, dy: -1, dir: 2 },
  ];
  let endKey: string | null = null;
  // ponytail: linear scan for the open set's best node; a binary heap if grids grow past a few hundred cells
  while (open.length) {
    let best = 0;
    for (let i = 1; i < open.length; i += 1) if (open[i].f < open[best].f) best = i;
    const cur = open[best];
    open[best] = open[open.length - 1];
    open.pop();
    if (closed.has(cur.key)) continue;
    closed.add(cur.key);
    if (cur.gx === end.gx && cur.gy === end.gy) {
      endKey = cur.key;
      break;
    }
    for (const { dx, dy, dir } of steps) {
      const nx = cur.gx + dx;
      const ny = cur.gy + dy;
      if (nx < limits.minCol || nx > limits.maxCol || ny < limits.minRow || ny > limits.maxRow) continue;
      if (dx !== 0 && horizontalBlocked(Math.min(cur.gx, nx), cur.gy, obstacles)) continue;
      if (dy !== 0 && verticalBlocked(cur.gx, Math.min(cur.gy, ny), obstacles)) continue;
      if (blocked?.(cur, { gx: nx, gy: ny })) continue;
      const nKey = key(nx, ny, dir);
      if (closed.has(nKey)) continue;
      const used = congestion.get(segKey(cur.gx, cur.gy, nx, ny)) ?? 0;
      const g = cur.g + 1 + (cur.dir !== 0 && cur.dir !== dir ? TURN : 0) + used * CROWD;
      const known = gScore.get(nKey);
      if (known === undefined || g < known) {
        gScore.set(nKey, g);
        cameFrom.set(nKey, { prev: cur.key, node: { gx: nx, gy: ny } });
        open.push({ gx: nx, gy: ny, dir, g, f: g + h(nx, ny), key: nKey });
      }
    }
  }
  if (!endKey) return null;
  const path: GutterNode[] = [];
  for (let k: string | undefined = endKey; k; ) {
    const step = cameFrom.get(k);
    if (!step) {
      path.push(start);
      break;
    }
    path.push(step.node);
    k = step.prev;
  }
  return path.reverse();
}

type Side = 'left' | 'right' | 'top' | 'bottom';

const gutterX = (gx: number) => GRID.PAD + gx * GRID.PITCH_X - GRID.GAP / 2;
const gutterY = (gy: number) => GRID.TOP + gy * GRID.PITCH_Y - GRID.GAP / 2;

/** How far a port stays from a card's corner (past its rounding) */
export const PORT_INSET = 14;
/** Several links on one side leave as one bundle: this far apart, and this wide at most */
export const BUNDLE_GAP = 6;
export const BUNDLE_WIDTH = 40;

type Span = [number, number];

/** Room kept round a group's name and buttons */
const HEADER_ROOM = 4;

/**
 * A group's name (folder, name, + Agent) at the left of the line above it and its Collapse button at
 * the right, as spatial-grid.css places them, with room round each. `cards` is the bounds of its cards.
 * The name's width is estimated, generously: nothing is measured while routing.
 */
export function headerRects(cards: PxRect, name: string): PxRect[] {
  const frame = { left: cards.left - 8, top: cards.top - 8, width: cards.width + 16 };
  const label = Math.min(30 + name.length * 7 + 60, frame.width - 34);
  return [
    { left: frame.left + 4, top: frame.top - 24, width: label, height: 22 },
    { left: frame.left + frame.width - 22, top: frame.top - 22, width: 18, height: 18 },
  ].map((r) => ({
    left: r.left - HEADER_ROOM,
    top: r.top - HEADER_ROOM,
    width: r.width + 2 * HEADER_ROOM,
    height: r.height + HEADER_ROOM + 2,
  }));
}

/** The stretch of a side that may hold ports: the side without its rounded corners. */
function portSpan(r: PxRect, alongX: boolean): Span {
  const start = alongX ? r.left : r.top;
  const size = alongX ? r.width : r.height;
  const inset = Math.min(PORT_INSET, size / 2);
  return [start + inset, start + size - inset];
}

/**
 * The stretch of a top side that a line can leave upwards from: a group's name, or its buttons, may
 * stand right above the card. The widest free part, or null when there is none.
 */
function openSpan(r: PxRect, [lo, hi]: Span, blocks: PxRect[]): Span | null {
  let free: Span[] = [[lo, hi]];
  for (const b of blocks) {
    if (b.top >= r.top || b.top + b.height < r.top - HEADER_REACH) continue;
    free = free.flatMap(([from, to]): Span[] =>
      [
        [from, Math.min(to, b.left)],
        [Math.max(from, b.left + b.width), to],
      ].filter(([x, y]) => y - x >= 0) as Span[],
    );
  }
  return free.length ? free.reduce((best, s) => (s[1] - s[0] > best[1] - best[0] ? s : best)) : null;
}

/** How far above a card a group's header can stand and still be in the way of a line leaving it */
const HEADER_REACH = 24;

/**
 * The facing sides with the shortest way between them. Cards that overlap one way face each other
 * the other way; diagonal neighbours leave on the sides across the wider gap, where the line has room.
 */
function facingSides(a: PxRect, b: PxRect): [Side, Side] {
  const gapX = Math.max(b.left - (a.left + a.width), a.left - (b.left + b.width));
  const gapY = Math.max(b.top - (a.top + a.height), a.top - (b.top + b.height));
  if (gapX >= gapY) return b.left + b.width / 2 >= a.left + a.width / 2 ? ['right', 'left'] : ['left', 'right'];
  return b.top + b.height / 2 >= a.top + a.height / 2 ? ['bottom', 'top'] : ['top', 'bottom'];
}

/** Where on two facing sides a line between them is shortest: the same coordinate where they overlap. */
function nearest(a: Span, b: Span): [number, number] {
  const lo = Math.max(a[0], b[0]);
  const hi = Math.min(a[1], b[1]);
  if (lo <= hi) return [(lo + hi) / 2, (lo + hi) / 2];
  return a[0] > b[1] ? [a[0], b[1]] : [a[1], b[0]];
}

/**
 * Where the links of one side leave it: together, in the order of their targets, about the middle of
 * the side, or towards the targets when all of them lie to one side.
 */
export function bundlePorts(toward: number[], [lo, hi]: Span): number[] {
  const n = toward.length;
  const gap = Math.min(BUNDLE_GAP, Math.min(BUNDLE_WIDTH, hi - lo) / (n - 1));
  const half = (gap * (n - 1)) / 2;
  const mid = (lo + hi) / 2;
  const first = Math.min(...toward);
  const last = Math.max(...toward);
  const aim = last < mid ? last : first > mid ? first : mid;
  const centre = clamp(aim, lo + half, hi - half);
  return toward.map((_, i) => centre - half + i * gap);
}

const opposite: Record<Side, Side> = { left: 'right', right: 'left', top: 'bottom', bottom: 'top' };

/** Whether a link can leave `a` on `side` for `b`: `b` is wholly past that side, and not plainly beside it. */
function canFace(a: PxRect, b: PxRect, side: Side): boolean {
  if (side === 'bottom') return b.top >= a.top + a.height;
  if (side === 'top') return b.top + b.height <= a.top;
  if (side === 'right') return b.left >= a.left + a.width;
  return b.left + b.width <= a.left;
}

/**
 * A card with several links keeps to one side where it can: the side most of them face. A target
 * keeps its own side when it lies beside the card (overlaps it along that side).
 */
function preferOneSide(pairs: Array<{ from: string; to: string; sides: [Side, Side] }>, rects: Record<string, PxRect>): void {
  const links = new Map<string, Array<{ pair: (typeof pairs)[number]; end: 0 | 1 }>>();
  for (const pair of pairs) {
    for (const end of [0, 1] as const) {
      const node = end ? pair.to : pair.from;
      links.set(node, [...(links.get(node) ?? []), { pair, end }]);
    }
  }
  const settled = new Set<object>();
  // The busiest card decides first
  for (const [node, list] of [...links].sort((a, b) => b[1].length - a[1].length)) {
    if (list.length < 2) continue;
    const others = list.map(({ pair, end }) => rects[end ? pair.from : pair.to]);
    // The side that reaches the most of them; on a tie below, then above
    const [side] = (['bottom', 'top', 'right', 'left'] as const)
      .map((s) => [s, others.filter((o) => canFace(rects[node], o, s)).length] as const)
      .reduce((best, next) => (next[1] > best[1] ? next : best));
    list.forEach(({ pair, end }, i) => {
      if (!settled.has(pair) && canFace(rects[node], others[i], side)) {
        pair.sides = end ? [opposite[side], side] : [side, opposite[side]];
      }
      settled.add(pair);
    });
  }
}

/**
 * The stretches already drawn, filed by the line they run on, so that a new path is compared only with
 * those that could lie under it.
 */
export function tracks(): { add: (path: Point[]) => void; free: (path: Point[]) => boolean } {
  const lines = new Map<string, Array<{ at: number; lo: number; hi: number }>>();
  const stretches = (path: Point[]) =>
    path.slice(1).map((q, i) => {
      const p = path[i];
      const axis = Math.abs(p.x - q.x) < 0.5 ? 'x' : 'y';
      const other = axis === 'x' ? 'y' : 'x';
      return { axis, at: p[axis], lo: Math.min(p[other], q[other]), hi: Math.max(p[other], q[other]) };
    });
  return {
    add(path) {
      for (const { axis, at, lo, hi } of stretches(path)) {
        const key = `${axis}${Math.floor(at / 4)}`;
        const line = lines.get(key);
        if (line) line.push({ at, lo, hi });
        else lines.set(key, [{ at, lo, hi }]);
      }
    },
    /** Nowhere on top of a drawn one: nearer than 2 px to it, side by side for more than 1 px */
    free: (path) =>
      stretches(path).every(({ axis, at, lo, hi }) => {
        const cell = Math.floor(at / 4);
        return [cell - 1, cell, cell + 1].every((c) =>
          (lines.get(`${axis}${c}`) ?? []).every((s) => Math.abs(s.at - at) >= 2 || Math.min(s.hi, hi) - Math.max(s.lo, lo) <= 1),
        );
      }),
  };
}

/** Whether the path stays out of every card (touching an edge, as a port does, is out). */
export function clearOfCards(points: Point[], cards: PxRect[]): boolean {
  return points.every((b, i) => {
    if (!i) return true;
    const a = points[i - 1];
    return !cards.some(
      (r) =>
        Math.max(a.x, b.x) > r.left + 1 &&
        Math.min(a.x, b.x) < r.left + r.width - 1 &&
        Math.max(a.y, b.y) > r.top + 1 &&
        Math.min(a.y, b.y) < r.top + r.height - 1,
    );
  });
}

/**
 * Routes each edge between the rects of its ends: a single link leaves and enters at the closest
 * points of the two cards, straight where nothing is in the way, else with one crossbar between them,
 * else through the gutters. Several links of one side leave (or arrive) as a bundle, and share the way
 * a few pixels apart, never on top of each other.
 */
export function routeEdges(
  edges: GridEdge[],
  rects: Record<string, PxRect>,
  obstacles: Obstacle[],
  /** What no line may run over: the groups' names and buttons, with their room */
  blocks: PxRect[] = [],
): Record<string, RoutedEdge> {
  if (!edges.length) return {};
  const obsById = new Map(obstacles.map((o) => [o.id, o]));
  const inferred = (r: PxRect): GridRect => ({
    ...pxToGrid(r.left, r.top),
    colSpan: Math.max(1, Math.round((r.width + GRID.GAP) / GRID.PITCH_X)),
    rowSpan: Math.max(1, Math.round((r.height + GRID.GAP) / GRID.PITCH_Y)),
  });
  const b = contentBounds(obstacles);
  const limits: Bounds = { minCol: b.minCol - 1, maxCol: b.maxCol + 1, minRow: b.minRow - 1, maxRow: b.maxRow + 1 };
  const cards = Object.values(rects);
  const solid = [...cards, ...blocks];
  const spans = new Map<string, Span | null>();
  const topSpan = (node: string) => {
    if (!spans.has(node)) spans.set(node, openSpan(rects[node], portSpan(rects[node], true), blocks));
    return spans.get(node)!;
  };
  const sideSpan = (node: string, side: Side): Span =>
    (side === 'top' && topSpan(node)) || portSpan(rects[node], side === 'top' || side === 'bottom');
  /** A top side wholly under a header is entered from the side that looks at the other card */
  const unblocked = (node: string, other: string, side: Side): Side => {
    if (side !== 'top' || topSpan(node)) return side;
    const [a, b] = [rects[node], rects[other]];
    return b.left + b.width / 2 >= a.left + a.width / 2 ? 'right' : 'left';
  };

  interface End {
    node: string;
    side: Side;
    at: number;
    /** The middle of the other card along this side: the order of the ports */
    toward: number;
  }
  const sides = new Map<string, End[]>();
  const metas: Array<{ edge: GridEdge; from: End; to: End; fromObs: GridRect; toObs: GridRect }> = [];
  const drawn = edges.filter((e) => rects[e.from] && rects[e.to]);
  const pairs = drawn.map((e) => ({ from: e.from, to: e.to, sides: facingSides(rects[e.from], rects[e.to]) }));
  preferOneSide(pairs, rects);
  for (const [index, edge] of drawn.entries()) {
    const fr = rects[edge.from];
    const tr = rects[edge.to];
    const fromObs = obsById.get(edge.from) ?? inferred(fr);
    const toObs = obsById.get(edge.to) ?? inferred(tr);
    limits.minCol = Math.min(limits.minCol, fromObs.col - 1, toObs.col - 1);
    limits.maxCol = Math.max(limits.maxCol, fromObs.col + fromObs.colSpan + 1, toObs.col + toObs.colSpan + 1);
    limits.minRow = Math.min(limits.minRow, fromObs.row - 1, toObs.row - 1);
    limits.maxRow = Math.max(limits.maxRow, fromObs.row + fromObs.rowSpan + 1, toObs.row + toObs.rowSpan + 1);
    const fromSide = unblocked(edge.from, edge.to, pairs[index].sides[0]);
    const toSide = unblocked(edge.to, edge.from, pairs[index].sides[1]);
    const alongX = fromSide === 'top' || fromSide === 'bottom';
    const toAlongX = toSide === 'top' || toSide === 'bottom';
    const [a, z] = [sideSpan(edge.from, fromSide), sideSpan(edge.to, toSide)];
    // Sides at right angles (one of them turned away from a header) have no coordinate in common
    const [p, q] = alongX === toAlongX ? nearest(a, z) : [(a[0] + a[1]) / 2, (z[0] + z[1]) / 2];
    const middle = (r: PxRect) => (alongX ? r.left + r.width / 2 : r.top + r.height / 2);
    const from: End = { node: edge.from, side: fromSide, at: p, toward: middle(tr) };
    const to: End = { node: edge.to, side: toSide, at: q, toward: middle(fr) };
    for (const end of [from, to]) {
      const k = `${end.node}\n${end.side}`;
      sides.set(k, [...(sides.get(k) ?? []), end]);
    }
    metas.push({ edge, from, to, fromObs, toObs });
  }

  const span = (end: End) => sideSpan(end.node, end.side);
  const alone = (end: End) => sides.get(`${end.node}\n${end.side}`)!.length === 1;
  for (const list of sides.values()) {
    if (list.length < 2) continue;
    list.sort((a, c) => a.toward - c.toward);
    bundlePorts(list.map((end) => end.toward), span(list[0])).forEach((at, i) => (list[i].at = at));
  }
  // A port alone on its side follows the other end where it can, so the line stays straight
  for (const { from, to } of metas) {
    if (opposite[from.side] !== to.side) continue;
    if (alone(from)) from.at = clamp(to.at, ...span(from));
    else if (alone(to)) to.at = clamp(from.at, ...span(to));
  }

  const portPoint = ({ node, side, at }: End): Point => {
    const r = rects[node];
    if (side === 'left') return { x: r.left, y: at };
    if (side === 'right') return { x: r.left + r.width, y: at };
    return { x: at, y: side === 'top' ? r.top : r.top + r.height };
  };

  const endpoint = (side: Side, obs: GridRect, port: Point) => {
    if (side === 'left' || side === 'right') {
      const gx = side === 'right' ? obs.col + obs.colSpan : obs.col;
      const gy = clamp(Math.round((port.y - GRID.TOP + GRID.GAP / 2) / GRID.PITCH_Y), obs.row, obs.row + obs.rowSpan);
      return { node: { gx, gy }, stub: { x: gutterX(gx), y: port.y } };
    }
    const gy = side === 'bottom' ? obs.row + obs.rowSpan : obs.row;
    const gx = clamp(Math.round((port.x - GRID.PAD + GRID.GAP / 2) / GRID.PITCH_X), obs.col, obs.col + obs.colSpan);
    return { node: { gx, gy }, stub: { x: port.x, y: gutterY(gy) } };
  };

  /** The gutter segments taken, by the card whose link took them: its own links may share them */
  const taken: Array<{ source: string; key: string }> = [];
  const routed = tracks();
  const free = routed.free;
  const lanes = [0, 3, -3, 6, -6, 7.5, -7.5];

  /** Straight, or one crossbar half way across the gap or beside either card; null when cards are in the way. */
  const direct = (from: End, sp: Point, ep: Point): Point[] | null => {
    const alongX = from.side === 'top' || from.side === 'bottom';
    const along = alongX ? 'x' : 'y';
    const out = from.side === 'bottom' || from.side === 'right' ? 1 : -1;
    const [s, e] = alongX ? [sp.y, ep.y] : [sp.x, ep.x];
    if (Math.abs(sp[along] - ep[along]) < 0.75) {
      return clearOfCards([sp, ep], solid) ? [sp, ep] : null;
    }
    const half = GRID.GAP / 2;
    if ((e - s) * out <= 0) return null;
    // Within a bundle the outermost link turns first, so that the others do not cross it
    const bundle = sides.get(`${from.node}\n${from.side}`)!;
    const i = bundle.indexOf(from);
    const rank = ep[along] < sp[along] ? i : bundle.length - 1 - i;
    const own = clamp((rank - (bundle.length - 1) / 2) * 3, -7.5, 7.5) * out;
    for (const bar of [(s + e) / 2, e - out * half, s + out * half]) {
      for (const shift of [own, ...lanes]) {
        const v = bar + shift;
        const path = alongX
          ? [sp, { x: sp.x, y: v }, { x: ep.x, y: v }, ep]
          : [sp, { x: v, y: sp.y }, { x: v, y: ep.y }, ep];
        if (clearOfCards(path, solid) && free(path)) return path;
      }
    }
    return null;
  };

  const viaGutters = (from: End, to: End, fromObs: GridRect, toObs: GridRect, sp: Point, ep: Point): Point[] => {
    const s = endpoint(from.side, fromObs, sp);
    const e = endpoint(to.side, toObs, ep);
    const crowd = new Map<string, number>();
    for (const t of taken) if (t.source !== from.node) crowd.set(t.key, (crowd.get(t.key) ?? 0) + 1);
    const under = (a: GutterNode, b: GutterNode) =>
      !clearOfCards([{ x: gutterX(a.gx), y: gutterY(a.gy) }, { x: gutterX(b.gx), y: gutterY(b.gy) }], blocks);
    // Only when no way round the headers exists does the line pass behind one (it has a ground of its own)
    const path =
      findGutterPath(s.node, e.node, limits, obstacles, crowd, blocks.length ? under : undefined) ??
      findGutterPath(s.node, e.node, limits, obstacles, crowd);
    if (!path?.length) return [sp, s.stub, e.stub, ep];
    for (let i = 0; i < path.length - 1; i += 1) {
      taken.push({ source: from.node, key: segKey(path[i].gx, path[i].gy, path[i + 1].gx, path[i + 1].gy) });
    }
    const shifted = (shift: number) => {
      const pts = path.map((n) => ({ x: gutterX(n.gx) + shift, y: gutterY(n.gy) + shift }));
      const first = pts[0];
      const last = pts[pts.length - 1];
      const inStart = from.side === 'left' || from.side === 'right' ? { x: first.x, y: sp.y } : { x: sp.x, y: first.y };
      const inEnd = to.side === 'left' || to.side === 'right' ? { x: last.x, y: ep.y } : { x: ep.x, y: last.y };
      return simplifyOrthogonal([sp, inStart, ...pts, inEnd, ep]);
    };
    const open = (shift: number) => free(shifted(shift)) && clearOfCards(shifted(shift), blocks);
    return shifted(lanes.find(open) ?? 0);
  };

  const out: Record<string, RoutedEdge> = {};
  for (const { edge, from, to, fromObs, toObs } of metas) {
    const sp = portPoint(from);
    const ep = portPoint(to);
    const points = simplifyOrthogonal(
      (opposite[from.side] === to.side && direct(from, sp, ep)) || viaGutters(from, to, fromObs, toObs, sp, ep),
    );
    if (points.length < 2) continue;
    routed.add(points);
    const metrics = polylineMetrics(points);
    const last = points[points.length - 1];
    const prev = points[points.length - 2];
    const angle = (Math.atan2(last.y - prev.y, last.x - prev.x) * 180) / Math.PI;
    out[edge.id] = {
      d: roundedPath(points),
      points,
      metrics,
      start: points[0],
      end: last,
      mid: samplePolyline(points, 0.5, metrics),
      angle: Number.isFinite(angle) ? angle : 0,
    };
  }
  return out;
}
