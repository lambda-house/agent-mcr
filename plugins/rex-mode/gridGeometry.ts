/**
 * Pure geometry of the Spatial Grid view: cells, collisions, free-cell search, panning limits and
 * an A* router that draws orthogonal links through the gutters between cards.
 *
 * Coordinates are world pixels (the grid's own origin, before panning); the view moves the whole
 * world by its pan, so routes do not change while the person scrolls.
 */

export const GRID = {
  CELL_W: 108,
  CELL_H: 68,
  GAP: 18,
  PITCH_X: 126,
  PITCH_Y: 86,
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

/**
 * Routes each edge between the rects of its ends: it leaves and enters on the sides that face each
 * other, ports on one side are spread out, and later edges avoid gutters earlier ones took.
 */
export function routeEdges(
  edges: GridEdge[],
  rects: Record<string, PxRect>,
  obstacles: Obstacle[],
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

  const ports = new Map<string, Array<{ edge: string; role: 'from' | 'to'; sort: number }>>();
  const metas: Array<{ edge: GridEdge; fromSide: Side; toSide: Side; fromObs: GridRect; toObs: GridRect }> = [];
  for (const edge of edges) {
    const fr = rects[edge.from];
    const tr = rects[edge.to];
    if (!fr || !tr) continue;
    const fromObs = obsById.get(edge.from) ?? inferred(fr);
    const toObs = obsById.get(edge.to) ?? inferred(tr);
    limits.minCol = Math.min(limits.minCol, fromObs.col - 1, toObs.col - 1);
    limits.maxCol = Math.max(limits.maxCol, fromObs.col + fromObs.colSpan + 1, toObs.col + toObs.colSpan + 1);
    limits.minRow = Math.min(limits.minRow, fromObs.row - 1, toObs.row - 1);
    limits.maxRow = Math.max(limits.maxRow, fromObs.row + fromObs.rowSpan + 1, toObs.row + toObs.rowSpan + 1);
    const dx = tr.left + tr.width / 2 - (fr.left + fr.width / 2);
    const dy = tr.top + tr.height / 2 - (fr.top + fr.height / 2);
    const horizontal = Math.abs(dx) >= Math.abs(dy);
    const fromSide: Side = horizontal ? (dx >= 0 ? 'right' : 'left') : dy >= 0 ? 'bottom' : 'top';
    const toSide: Side = horizontal ? (dx >= 0 ? 'left' : 'right') : dy >= 0 ? 'top' : 'bottom';
    const add = (k: string, v: { edge: string; role: 'from' | 'to'; sort: number }) =>
      ports.set(k, [...(ports.get(k) ?? []), v]);
    add(`${edge.from}\n${fromSide}`, { edge: edge.id, role: 'from', sort: horizontal ? tr.top : tr.left });
    add(`${edge.to}\n${toSide}`, { edge: edge.id, role: 'to', sort: horizontal ? fr.top : fr.left });
    metas.push({ edge, fromSide, toSide, fromObs, toObs });
  }

  const portAt = new Map<string, Point>();
  for (const [k, list] of ports) {
    const [nodeId, side] = k.split('\n') as [string, Side];
    const r = rects[nodeId];
    list.sort((a, c) => a.sort - c.sort);
    list.forEach((item, i) => {
      const f = list.length === 1 ? 0.5 : 0.225 + (0.55 * i) / (list.length - 1);
      portAt.set(
        `${item.edge}:${item.role}`,
        side === 'right'
          ? { x: r.left + r.width, y: r.top + r.height * f }
          : side === 'left'
            ? { x: r.left, y: r.top + r.height * f }
            : side === 'bottom'
              ? { x: r.left + r.width * f, y: r.top + r.height }
              : { x: r.left + r.width * f, y: r.top },
      );
    });
  }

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

  const congestion = new Map<string, number>();
  const lanes = [0, -4, 4, -7, 7];
  const out: Record<string, RoutedEdge> = {};
  for (const { edge, fromSide, toSide, fromObs, toObs } of metas) {
    const sp = portAt.get(`${edge.id}:from`);
    const ep = portAt.get(`${edge.id}:to`);
    if (!sp || !ep) continue;
    const s = endpoint(fromSide, fromObs, sp);
    const e = endpoint(toSide, toObs, ep);
    const path = findGutterPath(s.node, e.node, limits, obstacles, congestion);
    let raw: Point[];
    if (path?.length) {
      let busiest = 0;
      for (let i = 0; i < path.length - 1; i += 1) {
        const k = segKey(path[i].gx, path[i].gy, path[i + 1].gx, path[i + 1].gy);
        const used = congestion.get(k) ?? 0;
        busiest = Math.max(busiest, used);
        congestion.set(k, used + 1);
      }
      const shift = lanes[busiest % lanes.length];
      const pts = path.map((n) => ({ x: gutterX(n.gx) + shift, y: gutterY(n.gy) + shift }));
      const first = pts[0];
      const last = pts[pts.length - 1];
      const inStart = fromSide === 'left' || fromSide === 'right' ? { x: first.x, y: sp.y } : { x: sp.x, y: first.y };
      const inEnd = toSide === 'left' || toSide === 'right' ? { x: last.x, y: ep.y } : { x: ep.x, y: last.y };
      raw = [sp, inStart, ...pts, inEnd, ep];
    } else {
      raw = [sp, s.stub, e.stub, ep];
    }
    const points = simplifyOrthogonal(raw);
    if (points.length < 2) continue;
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
