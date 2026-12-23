import type { Hosted } from '@agent-mcr/host';
import { TILE_SPAN, boundsOf, findFreeCell, hasCollision, packRects, rectsOverlap, type Cell, type GridRect, type Obstacle } from './gridGeometry';

/**
 * Where a card sits. A compact card is one row; a full card's height follows its content (see
 * `fitRows`), so only its width is the person's. Older layouts have no `compact`: one row meant compact.
 */
export interface CardPlace extends GridRect {
  compact?: boolean;
  /** The tallest the person let a full card be (its grip); it still fits its content below that */
  maxRows?: number;
}

export const isCompact = (c: CardPlace) => c.compact ?? c.rowSpan === 1;

/** A full card grows to at most this many rows; past it its content fades out */
export const MAX_CARD_ROWS = 4;

/** Rows a full card needs for content `height` px tall plus `chrome` px of border and padding. */
export function fitRows(height: number, chrome: number, pitch: number, gap: number): number {
  // One row is the short card's: a full card with little to show keeps two, or it reads as broken
  return Math.max(MIN_FULL_ROWS, Math.min(MAX_CARD_ROWS, Math.ceil((height + chrome + gap) / pitch)));
}

/**
 * The rows a full card takes now. While its agent works, its latest actions come and go: it only grows
 * then, so it does not jump at every tool call; once the turn ends it fits its content again.
 */
export const settleRows = (fitted: number, current: number, working: boolean, maxRows = MAX_CARD_ROWS): number =>
  Math.min(Math.max(MIN_FULL_ROWS, maxRows), working ? Math.max(fitted, current) : fitted);

/** The fewest rows a full card has; a short card has one. */
export const MIN_FULL_ROWS = 2;

export interface ProjectPlace extends Cell {
  collapsed: boolean;
}

/** What the person arranged on the grid, kept across hot swaps by session id and project root. */
export interface GridLayout {
  cards: Record<string, CardPlace>;
  projects: Record<string, ProjectPlace>;
}

export interface GridNode {
  id: string;
  /** The project root the session works in */
  project: string;
}

export type LinkKind = 'executor' | 'peer';

export interface GridLink {
  id: string;
  from: string;
  to: string;
  kind: LinkKind;
}

export type MessageKind = 'task' | 'message' | 'done' | 'needs' | 'status';

/** Something that went between sessions, as the host shows it; `from` is null when the sender is not known. */
export interface TrafficEvent {
  from: string | null;
  to: string;
  kind: MessageKind;
  text: string;
}

/** The fields of a board report the grid reads. */
export interface ReportLike {
  id: string;
  session: string;
  kind: string;
  text: string;
  supervisor?: string;
}

export type TrafficSnapshot = Record<string, { unread: number; openTasks: number }>;

export const CARD_SIZE = { colSpan: 3, rowSpan: 2 } as const;

export const emptyLayout = (): GridLayout => ({ cards: {}, projects: {} });

export const tileId = (project: string) => `proj:${project}`;

/** The Supervisor's card belongs to no project: its `project` is a key of its own, with no frame, name or tile. */
export const aloneKey = (id: string) => `alone:${id}`;
export const isAlone = (project: string) => project.startsWith('alone:');

/** Cards of open projects and the tiles of collapsed ones: what the grid draws and routes around. */
export function visibleObstacles(nodes: GridNode[], layout: GridLayout): Obstacle[] {
  const out: Obstacle[] = [];
  const tiles = new Set<string>();
  for (const n of nodes) {
    const place = layout.projects[n.project];
    if (place?.collapsed) {
      if (!tiles.has(n.project)) {
        tiles.add(n.project);
        out.push({ id: tileId(n.project), col: place.col, row: place.row, colSpan: TILE_SPAN, rowSpan: 1 });
      }
      continue;
    }
    const card = layout.cards[n.id];
    if (card) out.push({ id: n.id, col: card.col, row: card.row, colSpan: card.colSpan, rowSpan: card.rowSpan });
  }
  return out;
}

/**
 * The layout as kept across restarts of the app: only the cards of the sessions on the grid now
 * (others are gone for good), and every project place. A session the harness restarted under a new
 * id keeps the card of an id it had before (`formerIds`).
 */
export function carryLayout(layout: GridLayout, live: { id: string; former?: string[] }[]): GridLayout {
  let cards: Record<string, CardPlace> | null = null;
  for (const n of live) {
    if (layout.cards[n.id]) continue;
    const old = n.former?.find((id) => layout.cards[id]);
    if (old) (cards ??= { ...layout.cards })[n.id] = layout.cards[old];
  }
  return cards ? { ...layout, cards } : layout;
}

/** What is written to storage: the live sessions' cards and all project places. */
export function savedLayout(layout: GridLayout, liveIds: string[]): GridLayout {
  const cards: Record<string, CardPlace> = {};
  for (const id of liveIds) if (layout.cards[id]) cards[id] = layout.cards[id];
  return { cards, projects: layout.projects };
}

/** Beyond so many cells no one put a card, and a search for a free place would take for ever */
const FARTHEST = 1000;
const onGrid = (n: unknown, least = -FARTHEST) => Number.isInteger(n) && (n as number) >= least && (n as number) <= FARTHEST;

/**
 * A stored layout read back, or null when it is not one. Another version of the plugin may have
 * written it: a place this one cannot use is left out, and its card gets a new place.
 */
export function parseLayout(raw: string | null): GridLayout | null {
  if (!raw) return null;
  try {
    const v = JSON.parse(raw) as GridLayout;
    if (!v || typeof v.cards !== 'object' || !v.cards || typeof v.projects !== 'object' || !v.projects) return null;
    const kept = <T extends Cell>(places: Record<string, T>, usable: (p: T) => boolean) =>
      Object.fromEntries(Object.entries(places).filter(([, p]) => p && onGrid(p.col) && onGrid(p.row) && usable(p)));
    return { cards: kept(v.cards, (c) => onGrid(c.colSpan, 1) && onGrid(c.rowSpan, 1)), projects: kept(v.projects, () => true) };
  } catch {
    return null;
  }
}

/**
 * Gives every session without a place one: beside the other cards of its project, where its frame
 * does not cross another project's, or in a new band below everything for a new project.
 */
export function placeNewCards(layout: GridLayout, nodes: GridNode[]): GridLayout {
  // A card alone has no group to hold its kept place free: one that now lies on another is placed again
  const covered = nodes.filter((n) => {
    const card = isAlone(n.project) && layout.cards[n.id];
    return !!card && hasCollision(card, visibleObstacles(nodes, layout), new Set([n.id]));
  });
  if (!covered.length && nodes.every((n) => layout.cards[n.id])) return layout;
  const cards = { ...layout.cards };
  for (const n of covered) delete cards[n.id];
  // A project's cards are placed together, so a project that arrives later does not split another's band
  const order = new Map<string, number>();
  for (const n of nodes) if (!order.has(n.project)) order.set(n.project, order.size);
  // A card alone goes first
  const rank = (n: GridNode) => (isAlone(n.project) ? -1 : order.get(n.project)!);
  const queue = [...nodes].sort((a, b) => rank(a) - rank(b));
  for (const n of queue) {
    if (cards[n.id]) continue;
    const placed = nodes.filter((m) => cards[m.id]);
    const obstacles: Obstacle[] = placed.map((m) => ({ id: m.id, ...cards[m.id] }));
    for (const [project, place] of Object.entries(layout.projects)) {
      if (place.collapsed) obstacles.push({ id: tileId(project), col: place.col, row: place.row, colSpan: TILE_SPAN, rowSpan: 1 });
    }
    const own = boundsOf(placed.filter((m) => m.project === n.project).map((m) => cards[m.id]));
    let at: Cell | null = null;
    if (own) {
      // Beside its project's cards, where the frame grows without crossing another project's frame;
      // first within a nine-cell band, then further right
      const fits = (c: Cell) => {
        const candidate = { id: n.id, ...c, ...CARD_SIZE };
        return !hasCollision(candidate, obstacles) && !framesClash(nodes, [...obstacles, candidate], new Set([n.project]));
      };
      const width = Math.max(9, own.maxCol - own.minCol);
      for (const span of [width, width + 30]) {
        for (let row = own.minRow; row <= own.minRow + 24 && !at; row += 1) {
          for (let col = own.minCol; col <= own.minCol + span - CARD_SIZE.colSpan && !at; col += 1) {
            if (fits({ col, row })) at = { col, row };
          }
        }
        if (at) break;
      }
      // ponytail: a project boxed in on every side takes the nearest free cell, even if its frame then crosses another
      at ??= packRects([{ id: n.id, ...CARD_SIZE }], obstacles, { col: own.minCol, row: own.minRow }, width)[n.id];
    } else {
      const all = boundsOf(obstacles);
      at = all ? { col: all.minCol, row: all.maxRow + 1 } : { col: 0, row: 0 };
    }
    cards[n.id] = { ...at, ...CARD_SIZE };
  }
  return { ...layout, cards };
}

/**
 * Whether the frame of one of `projects` (its cards' bounds with the label row above them) would
 * overlap another project's frame or tile: cards may not move where frames would cross.
 */
export function framesClash(nodes: GridNode[], rects: Obstacle[], projects: ReadonlySet<string>): boolean {
  const byId = new Map(rects.map((r) => [r.id, r]));
  const members = new Map<string, GridRect[]>();
  for (const n of nodes) {
    const r = byId.get(n.id);
    if (r) members.set(n.project, [...(members.get(n.project) ?? []), r]);
  }
  const boxes: Array<{ project: string; box: GridRect }> = [];
  for (const [project, rs] of members) {
    const b = boundsOf(rs);
    const head = isAlone(project) ? 0 : 1;
    if (b) boxes.push({ project, box: { col: b.minCol, row: b.minRow - head, colSpan: b.maxCol - b.minCol, rowSpan: b.maxRow - b.minRow + head } });
  }
  for (const r of rects) if (r.id.startsWith('proj:')) boxes.push({ project: r.id.slice(5), box: r });
  return boxes.some(
    (a) => projects.has(a.project) && boxes.some((b) => b.project !== a.project && rectsOverlap(a.box, b.box)),
  );
}

/** Each project's room on the grid: its open cards with the row above for its name, or its tile. */
function projectBoxes(nodes: GridNode[], layout: GridLayout): Map<string, GridRect> {
  const boxes = new Map<string, GridRect>();
  for (const r of visibleObstacles(nodes, layout)) {
    if (r.id.startsWith('proj:')) {
      boxes.set(r.id.slice(5), r);
      continue;
    }
    const project = nodes.find((n) => n.id === r.id)?.project;
    if (!project) continue;
    const b = boxes.get(project);
    const head = isAlone(project) ? 0 : 1;
    const minCol = Math.min(b?.col ?? r.col, r.col);
    const minRow = Math.min(b ? b.row + head : r.row, r.row);
    const maxCol = Math.max(b ? b.col + b.colSpan : r.col + r.colSpan, r.col + r.colSpan);
    const maxRow = Math.max(b ? b.row + b.rowSpan : r.row + r.rowSpan, r.row + r.rowSpan);
    boxes.set(project, { col: minCol, row: minRow - head, colSpan: maxCol - minCol, rowSpan: maxRow - minRow + head });
  }
  return boxes;
}

/** A whole project moved: its cards, and its tile. A collapsed one keeps its cards under its tile. */
function shiftProject(layout: GridLayout, nodes: GridNode[], project: string, dCol: number, dRow: number): GridLayout {
  const cards = { ...layout.cards };
  for (const n of nodes) {
    const c = n.project === project && cards[n.id];
    if (c) cards[n.id] = { ...c, col: c.col + dCol, row: c.row + dRow };
  }
  const place = layout.projects[project];
  if (!place?.collapsed) return { ...layout, cards };
  return { cards, projects: { ...layout.projects, [project]: { ...place, col: place.col + dCol, row: place.row + dRow } } };
}

/** Moves cards and tiles by whole cells; a tile takes its hidden cards along, so it opens where it is. */
export function moveItems(layout: GridLayout, nodes: GridNode[], ids: ReadonlySet<string>, dCol: number, dRow: number): GridLayout {
  const cards = { ...layout.cards };
  for (const id of ids) if (cards[id]) cards[id] = { ...cards[id], col: cards[id].col + dCol, row: cards[id].row + dRow };
  let next: GridLayout = { ...layout, cards };
  for (const id of ids) if (id.startsWith('proj:')) next = shiftProject(next, nodes, id.slice(5), dCol, dRow);
  return next;
}

/**
 * After a group is dropped or grows where others are: it stays, and every group that is in the way
 * moves down until it is clear of it and of the others. Taken from top to bottom, each against all
 * that have their place already, so two groups pushed down never land on each other.
 */
export function makeRoom(layout: GridLayout, nodes: GridNode[], project: string): GridLayout {
  const boxes = projectBoxes(nodes, layout);
  const fixed = boxes.get(project);
  if (!fixed) return layout;
  const settled = [fixed];
  let next = layout;
  const others = [...boxes].filter(([p]) => p !== project).sort(([, a], [, b]) => a.row - b.row || a.col - b.col);
  for (const [other, box] of others) {
    const at = { ...box };
    // Only downwards, so it always ends
    for (let hit = settled.find((s) => rectsOverlap(at, s)); hit; hit = settled.find((s) => rectsOverlap(at, s))) {
      at.row = hit.row + hit.rowSpan;
    }
    settled.push(at);
    if (at.row !== box.row) next = shiftProject(next, nodes, other, 0, at.row - box.row);
  }
  return next;
}

/** A collapsed project opened: its cards where they were, as one block; other groups make room for it. */
export function expandProject(layout: GridLayout, nodes: GridNode[], project: string): GridLayout {
  const place = layout.projects[project];
  if (!place?.collapsed) return layout;
  const cards = { ...layout.cards };
  const placed: Obstacle[] = [];
  for (const n of nodes) {
    const c = n.project === project && cards[n.id];
    if (!c) continue;
    // Free of each other: one that arrived while the project was closed may be on another
    cards[n.id] = { ...c, ...findFreeCell(c.colSpan, c.rowSpan, placed, { col: c.col, row: c.row }) };
    placed.push({ id: n.id, ...cards[n.id] });
  }
  return makeRoom({ cards, projects: { ...layout.projects, [project]: { ...place, collapsed: false } } }, nodes, project);
}

const pairKey = (a: string, b: string) => (a < b ? `${a}|${b}` : `${b}|${a}`);

/** Supervisor-to-executor lines, then a line between sessions that exchanged messages today. */
export function sessionLinks(sessions: Hosted[]): GridLink[] {
  const ids = new Set(sessions.map((s) => s.id));
  const seen = new Set<string>();
  const links: GridLink[] = [];
  for (const h of sessions) {
    const sup = h.harness?.supervisor;
    if (!sup || sup === h.id || !ids.has(sup)) continue;
    seen.add(pairKey(sup, h.id));
    links.push({ id: `exec:${sup}>${h.id}`, from: sup, to: h.id, kind: 'executor' });
  }
  for (const h of sessions) {
    for (const p of h.peers ?? []) {
      if (p === h.id || !ids.has(p)) continue;
      const key = pairKey(h.id, p);
      if (seen.has(key)) continue;
      seen.add(key);
      const [from, to] = h.id < p ? [h.id, p] : [p, h.id];
      links.push({ id: `peer:${key}`, from, to, kind: 'peer' });
    }
  }
  return links;
}

export function trafficSnapshot(sessions: Hosted[]): TrafficSnapshot {
  return Object.fromEntries(sessions.map((h) => [h.id, { unread: h.unread ?? 0, openTasks: h.openTasks ?? 0 }]));
}

/**
 * What arrived since the last snapshot: a task from its supervisor when a session's open tasks
 * rise, a message when its unread count rises (its sender only when it has exactly one live peer).
 */
export function sessionTraffic(prev: TrafficSnapshot, sessions: Hosted[]): TrafficEvent[] {
  const ids = new Set(sessions.map((s) => s.id));
  const events: TrafficEvent[] = [];
  for (const h of sessions) {
    const before = prev[h.id];
    if (!before) continue;
    const sup = h.harness?.supervisor;
    if ((h.openTasks ?? 0) > before.openTasks && sup && ids.has(sup)) {
      events.push({ from: sup, to: h.id, kind: 'task', text: 'task' });
      continue;
    }
    if ((h.unread ?? 0) > before.unread) {
      const peers = (h.peers ?? []).filter((p) => p !== h.id && ids.has(p));
      events.push({ from: peers.length === 1 ? peers[0] : null, to: h.id, kind: 'message', text: 'message' });
    }
  }
  return events;
}

const REPORT_KIND: Record<string, MessageKind | undefined> = { done: 'done', needs_human: 'needs', status: 'status' };

/** New reports of an executor go to its supervisor; a plan, or one without a live supervisor, draws nothing. */
export function reportTraffic(reports: ReportLike[], seen: ReadonlySet<string>, live: ReadonlySet<string>): TrafficEvent[] {
  const events: TrafficEvent[] = [];
  for (const r of reports) {
    const kind = REPORT_KIND[r.kind];
    if (seen.has(r.id) || !kind || !r.supervisor || !live.has(r.supervisor) || !live.has(r.session)) continue;
    const line = r.text.split('\n')[0].trim();
    events.push({ from: r.session, to: r.supervisor, kind, text: line.length > 48 ? `${line.slice(0, 47)}…` : line || r.kind });
  }
  return events;
}
