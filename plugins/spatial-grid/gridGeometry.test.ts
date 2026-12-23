import { describe, expect, it } from 'vitest';
import type { Hosted } from '@agent-mcr/host';
import {
  GRID,
  headerRects,
  PAN_KEEP,
  PORT_INSET,
  BUNDLE_GAP,
  tracks,
  clampPan,
  findFreeCell,
  gridToPx,
  hasCollision,
  packRects,
  pxToGrid,
  rectsOverlap,
  routeEdges,
  samplePolyline,
  simplifyOrthogonal,
  type Obstacle,
  type PxRect,
} from './gridGeometry';
import { MAX_CARD_ROWS, expandProject, fitRows, makeRoom, moveItems, settleRows, framesClash, isCompact, placeNewCards, reportTraffic, sessionLinks, sessionTraffic, trafficSnapshot, visibleObstacles } from './gridModel';

const runsOver = (a: Array<{ x: number; y: number }>, b: Array<{ x: number; y: number }>) => {
  const drawn = tracks();
  drawn.add(a);
  return !drawn.free(b);
};
const card = (id: string, col: number, row: number, colSpan = 3, rowSpan = 2): Obstacle => ({ id, col, row, colSpan, rowSpan });
const inside = (p: { x: number; y: number }, r: PxRect) =>
  p.x > r.left + 0.5 && p.x < r.left + r.width - 0.5 && p.y > r.top + 0.5 && p.y < r.top + r.height - 0.5;

describe('grid geometry', () => {
  it('maps cells to pixels and back', () => {
    const px = gridToPx(card('a', 2, 3));
    expect(px).toEqual({ left: GRID.PAD + 2 * GRID.PITCH_X, top: GRID.TOP + 3 * GRID.PITCH_Y, width: 3 * GRID.CELL_W + 2 * GRID.GAP, height: 2 * GRID.CELL_H + GRID.GAP });
    expect(pxToGrid(px.left, px.top)).toEqual({ col: 2, row: 3 });
  });

  it('finds the nearest free cell and packs rows around obstacles', () => {
    const obstacles = [card('a', 0, 0)];
    expect(hasCollision(card('b', 2, 1), obstacles)).toBe(true);
    expect(hasCollision(card('b', 3, 0), obstacles)).toBe(false);
    const free = findFreeCell(3, 2, obstacles, { col: 1, row: 0 });
    expect(hasCollision({ ...free, colSpan: 3, rowSpan: 2 }, obstacles)).toBe(false);
    expect(free).toEqual({ col: 3, row: 0 });
    const packed = packRects([{ id: 'x', colSpan: 3, rowSpan: 1 }, { id: 'y', colSpan: 3, rowSpan: 1 }], obstacles, { col: 0, row: 0 }, 6);
    expect(packed).toEqual({ x: { col: 3, row: 0 }, y: { col: 3, row: 1 } });
  });

  it('leaves a pan that shows the content alone, and keeps some of the content in view', () => {
    const bounds = { minCol: 0, maxCol: 3, minRow: 0, maxRow: 2 };
    // Content that fits is not pinned to its top left any more: moving a group does not shift the rest
    expect(clampPan({ x: 120, y: 60 }, bounds, 1200, 800)).toEqual({ x: 120, y: 60 });
    const wide = { minCol: 0, maxCol: 30, minRow: 0, maxRow: 2 };
    const right = 30 * GRID.PITCH_X - GRID.GAP;
    // Panned far left: its right PAN_KEEP px stay in view; far right: its left PAN_KEEP px
    expect(clampPan({ x: -99_999, y: 0 }, wide, 800, 800).x).toBe(PAN_KEEP - right);
    expect(clampPan({ x: 99_999, y: 0 }, wide, 800, 800).x).toBe(800 - GRID.PAD * 2 - PAN_KEEP);
  });

  it('simplifies straight runs and samples along the length', () => {
    const pts = simplifyOrthogonal([{ x: 0, y: 0 }, { x: 5, y: 0 }, { x: 10, y: 0 }, { x: 10, y: 10 }]);
    expect(pts).toEqual([{ x: 0, y: 0 }, { x: 10, y: 0 }, { x: 10, y: 10 }]);
    expect(samplePolyline(pts, 0.5)).toEqual({ x: 10, y: 0 });
    expect(samplePolyline(pts, 1)).toEqual({ x: 10, y: 10 });
  });

  it('routes an orthogonal link around a card that stands between its ends', () => {
    const obstacles = [card('a', 0, 0), card('wall', 3, 0, 1, 2), card('b', 4, 0)];
    const rects = Object.fromEntries(obstacles.map((o) => [o.id, gridToPx(o)]));
    const routes = routeEdges([{ id: 'a>b', from: 'a', to: 'b' }], rects, obstacles);
    const r = routes['a>b'];
    expect(r).toBeDefined();
    expect(r.start.x).toBe(rects.a.left + rects.a.width);
    expect(r.end.x).toBe(rects.b.left);
    for (let i = 0; i < r.points.length - 1; i += 1) {
      const [p, q] = [r.points[i], r.points[i + 1]];
      expect(p.x === q.x || p.y === q.y).toBe(true);
      for (let k = 0.05; k < 1; k += 0.05) {
        expect(inside({ x: p.x + (q.x - p.x) * k, y: p.y + (q.y - p.y) * k }, rects.wall)).toBe(false);
      }
    }
    expect(r.d.startsWith(`M ${r.start.x} ${r.start.y}`)).toBe(true);
  });

  it('spreads two links leaving the same side over separate ports', () => {
    const obstacles = [card('s', 0, 0), card('x', 4, 0), card('y', 4, 3)];
    const rects = Object.fromEntries(obstacles.map((o) => [o.id, gridToPx(o)]));
    const routes = routeEdges(
      [
        { id: 's>x', from: 's', to: 'x' },
        { id: 's>y', from: 's', to: 'y' },
      ],
      rects,
      obstacles,
    );
    expect(routes['s>x'].start).not.toEqual(routes['s>y'].start);
  });

  const link = (from: string, to: string) => ({ id: `${from}>${to}`, from, to });
  const lay = (obstacles: Obstacle[]) => Object.fromEntries(obstacles.map((o) => [o.id, gridToPx(o)]));
  const through = (points: Array<{ x: number; y: number }>, r: PxRect) =>
    points.slice(1).some((q, i) => {
      const p = points[i];
      return Array.from({ length: 40 }, (_, k) => (k + 0.5) / 40).some((t) => inside({ x: p.x + (q.x - p.x) * t, y: p.y + (q.y - p.y) * t }, r));
    });

  it('draws a straight line at the closest points where the cards overlap along a side', () => {
    // A tall card and a compact one beside its lower end: not middle to middle
    const obstacles = [card('a', 0, 0, 3, 4), card('b', 5, 3, 3, 1)];
    const rects = lay(obstacles);
    const r = routeEdges([link('a', 'b')], rects, obstacles)['a>b'];
    expect(r.points).toHaveLength(2);
    expect(r.start.x).toBe(rects.a.left + rects.a.width);
    expect(r.end.x).toBe(rects.b.left);
    expect(r.start.y).toBe(rects.b.top + rects.b.height / 2);

    // A wide card over a narrow one near its end: top to bottom, straight down
    const wide = [card('w', 0, 0, 8, 1), card('n', 6, 3, 2, 1)];
    const down = routeEdges([link('w', 'n')], lay(wide), wide)['w>n'];
    expect(down.points).toHaveLength(2);
    expect(down.start.x).toBe(lay(wide).n.left + lay(wide).n.width / 2);
  });

  it('leaves a diagonal neighbour from the point nearest to it, clear of the rounded corner', () => {
    const obstacles = [card('a', 0, 0), card('b', 6, 3)];
    const rects = lay(obstacles);
    const r = routeEdges([link('a', 'b')], rects, obstacles)['a>b'];
    expect(r.start).toEqual({ x: rects.a.left + rects.a.width, y: rects.a.top + rects.a.height - PORT_INSET });
    expect(r.end).toEqual({ x: rects.b.left, y: rects.b.top + PORT_INSET });
  });

  it('leaves a supervisor in one bundle for six executors, in their order, on top of nothing and through no card', () => {
    const at = [[0, 4], [3, 4], [6, 4], [0, 7], [3, 7], [6, 7]];
    const obstacles = [card('s', 3, 0), ...at.map(([c, row], i) => card(`e${i}`, c, row))];
    const rects = lay(obstacles);
    const routes = routeEdges(at.map((_, i) => link('s', `e${i}`)), rects, obstacles);
    const starts = at.map((_, i) => routes[`s>e${i}`].start);
    expect(new Set(starts.map((p) => `${p.x},${p.y}`)).size).toBe(6);
    expect(Math.max(starts[0].x, starts[3].x)).toBeLessThan(Math.min(starts[2].x, starts[5].x));
    // One side, one bundle about its middle, 6px apart
    const xs = starts.map((p) => p.x).sort((a, c) => a - c);
    expect(new Set(starts.map((p) => p.y))).toEqual(new Set([rects.s.top + rects.s.height]));
    expect(xs.slice(1).map((x, i) => x - xs[i])).toEqual(Array(5).fill(BUNDLE_GAP));
    expect((xs[0] + xs[5]) / 2).toBe(rects.s.left + rects.s.width / 2);
    const all = at.map((_, i) => routes[`s>e${i}`].points);
    all.forEach((a, i) => all.slice(i + 1).forEach((c, j) => expect(runsOver(a, c), `e${i} on e${i + 1 + j}`).toBe(false)));
    for (const [i] of at.entries()) {
      for (const o of obstacles) expect(through(routes[`s>e${i}`].points, rects[o.id]), `e${i} through ${o.id}`).toBe(false);
    }
  });

  it('moves a bundle towards targets that all lie to one side, and keeps a side link for one beside', () => {
    const obstacles = [card('s', 8, 0), card('a', 0, 4), card('b', 3, 4), card('beside', 13, 0)];
    const rects = lay(obstacles);
    const routes = routeEdges([link('s', 'a'), link('s', 'b'), link('s', 'beside')], rects, obstacles);
    const [a, b] = [routes['s>a'].start, routes['s>b'].start];
    expect([a.y, b.y]).toEqual([rects.s.top + rects.s.height, rects.s.top + rects.s.height]);
    expect(b.x - a.x).toBe(BUNDLE_GAP);
    expect(a.x).toBe(rects.s.left + PORT_INSET);
    expect(routes['s>beside'].start.x).toBe(rects.s.left + rects.s.width);
  });

  it('brings the links of one card in as a bundle too', () => {
    const obstacles = [card('a', 0, 0), card('b', 4, 0), card('t', 2, 5)];
    const routes = routeEdges([link('a', 't'), link('b', 't')], lay(obstacles), obstacles);
    expect(routes['b>t'].end.y).toBe(routes['a>t'].end.y);
    expect(routes['b>t'].end.x - routes['a>t'].end.x).toBe(BUNDLE_GAP);
  });

  it('runs over no group name, + Agent or Collapse button, its own group or another', () => {
    // A supervisor in one group, executors in two others below; one-card groups with long names
    const obstacles = [
      card('s', 3, 0), card('s2', 7, 0),
      card('long', 4, 4, 2, 2),
      card('e1', 0, 8), card('e2', 4, 8), card('e3', 4, 11),
    ];
    const groups = [
      { name: '~/shop', ids: ['s', 's2'] },
      { name: '~/a-very-long-project-name-that-fills-its-group', ids: ['long'] },
      { name: '~/blog', ids: ['e1', 'e2', 'e3'] },
    ];
    const rects = lay(obstacles);
    const headers = groups.flatMap((g) => {
      const members = g.ids.map((id) => rects[id]);
      const left = Math.min(...members.map((r) => r.left));
      const top = Math.min(...members.map((r) => r.top));
      const width = Math.max(...members.map((r) => r.left + r.width)) - left;
      return headerRects({ left, top, width, height: 0 }, g.name);
    });
    const edges = ['long', 'e1', 'e2', 'e3'].flatMap((to) => [link('s', to), ...(to === 'e3' ? [link('s2', to)] : [])]);
    const routes = routeEdges(edges, rects, obstacles, headers);
    for (const e of edges) {
      const points = routes[e.id].points;
      for (const [i, h] of headers.entries()) expect(through(points, h), `${e.id} over header ${i}`).toBe(false);
      for (const o of obstacles) expect(through(points, rects[o.id]), `${e.id} through ${o.id}`).toBe(false);
    }
  });

  it('links a folded project tile and a compact card through no card', () => {
    const obstacles = [card('proj:/p', 0, 0, 4, 1), card('wall', 0, 2, 4, 1), card('c', 1, 4, 3, 1)];
    const rects = lay(obstacles);
    const r = routeEdges([link('proj:/p', 'c')], rects, obstacles)['proj:/p>c'];
    expect(through(r.points, rects.wall)).toBe(false);
    expect(r.start.y).toBe(rects['proj:/p'].top + rects['proj:/p'].height);
  });
});

const hosted = (id: string, extra: Partial<Hosted> & { supervisor?: string } = {}): Hosted =>
  ({ id, cwd: '/p', argv: [], started: 0, meta: {}, ...extra, harness: { supervisor: extra.supervisor ?? null } }) as unknown as Hosted;

describe('grid model', () => {
  it('places a project together and a new project in a band below, a cell apart', () => {
    const nodes = [
      { id: 'a1', project: '/a' },
      { id: 'a2', project: '/a' },
      { id: 'b1', project: '/b' },
      { id: 'a3', project: '/a' },
    ];
    const layout = placeNewCards({ cards: {}, projects: {} }, nodes);
    const obs = visibleObstacles(nodes, layout);
    for (const o of obs) expect(hasCollision(o, obs.filter((x) => x.id !== o.id))).toBe(false);
    const { a1, a2, a3, b1 } = layout.cards;
    expect(a2.row).toBe(a1.row);
    expect(b1.row).toBeGreaterThan(a1.row + a1.rowSpan);
    // a3 joins its project and keeps a cell away from b's cards
    expect(a3.row + a3.rowSpan).toBeLessThan(b1.row);
    expect(placeNewCards(layout, nodes)).toBe(layout);
  });

  it('keeps project frames apart when sessions of different projects arrive interleaved', () => {
    const nodes = ['a', 'a', 'b', 'c', 'a', 'b', 'a'].map((project, i) => ({ id: `${project}${i}`, project: `/${project}` }));
    const layout = placeNewCards({ cards: {}, projects: {} }, nodes);
    const obs = visibleObstacles(nodes, layout);
    for (const p of ['/a', '/b', '/c']) expect(framesClash(nodes, obs, new Set([p]))).toBe(false);
    // A newcomer to the first project later still does not stretch its frame over the others
    const more = [...nodes, { id: 'a9', project: '/a' }];
    const grown = placeNewCards(layout, more);
    expect(framesClash(more, visibleObstacles(more, grown), new Set(['/a']))).toBe(false);
  });

  it('sizes a full card to whole rows of its content, up to a maximum', () => {
    // One row holds 72px: 61px of content plus 11px of border and padding
    // A full card never drops to one row, the short card's height
    expect(fitRows(10, 11, GRID.PITCH_Y, GRID.GAP)).toBe(2);
    expect(fitRows(57, 11, GRID.PITCH_Y, GRID.GAP)).toBe(2);
    expect(fitRows(62 + GRID.PITCH_Y, 11, GRID.PITCH_Y, GRID.GAP)).toBe(3);
    expect(fitRows(2000, 11, GRID.PITCH_Y, GRID.GAP)).toBe(MAX_CARD_ROWS);
    // A working card only grows; a stopped one fits its content again
    expect(settleRows(2, 3, true)).toBe(3);
    expect(settleRows(4, 3, true)).toBe(4);
    expect(settleRows(2, 3, false)).toBe(2);
    // The grip caps a full card's height, never under two rows
    expect(settleRows(4, 2, false, 3)).toBe(3);
    expect(settleRows(4, 2, true, 1)).toBe(2);
    // A layout from before the compact flag: one row meant compact
    expect(isCompact({ col: 0, row: 0, colSpan: 3, rowSpan: 1 })).toBe(true);
    expect(isCompact({ col: 0, row: 0, colSpan: 3, rowSpan: 1, compact: false })).toBe(false);
  });

  it('hides a collapsed project behind one tile', () => {
    const nodes = [
      { id: 'a1', project: '/a' },
      { id: 'a2', project: '/a' },
    ];
    const layout = placeNewCards({ cards: {}, projects: { '/a': { collapsed: true, col: 0, row: 5 } } }, nodes);
    expect(visibleObstacles(nodes, layout)).toEqual([{ id: 'proj:/a', col: 0, row: 5, colSpan: 4, rowSpan: 1 }]);
  });

  it('refuses a move that makes project frames cross', () => {
    const nodes = [
      { id: 'a1', project: '/a' },
      { id: 'b1', project: '/b' },
    ];
    const ok = [card('a1', 0, 0), card('b1', 0, 3)];
    expect(framesClash(nodes, ok, new Set(['/a']))).toBe(false);
    // Right above b's frame its label row is taken
    expect(framesClash(nodes, [card('a1', 0, 1), card('b1', 0, 3)], new Set(['/a']))).toBe(true);
    // A tile counts as a frame too
    expect(framesClash(nodes, [card('a1', 0, 0), { id: 'proj:/c', col: 2, row: 1, colSpan: 4, rowSpan: 1 }], new Set(['/a']))).toBe(true);
  });

  it('links supervisors to executors and peers once', () => {
    const sessions = [
      hosted('sup', { peers: ['ex'] }),
      hosted('ex', { supervisor: 'sup', peers: ['sup', 'other'] }),
      hosted('other', { peers: ['ex', 'gone'] }),
    ];
    expect(sessionLinks(sessions).map((l) => l.id)).toEqual(['exec:sup>ex', 'peer:ex|other']);
  });

  it('turns rising task and unread counts and new reports into traffic', () => {
    const before = trafficSnapshot([hosted('sup'), hosted('ex', { supervisor: 'sup' }), hosted('p', { peers: ['q'] }), hosted('q')]);
    const after = [
      hosted('sup', { unread: 1, peers: ['ex', 'q'] }),
      hosted('ex', { supervisor: 'sup', openTasks: 1, unread: 1 }),
      hosted('p', { unread: 2, peers: ['q'] }),
      hosted('q'),
    ];
    expect(sessionTraffic(before, after)).toEqual([
      { from: null, to: 'sup', kind: 'message', text: 'message' },
      { from: 'sup', to: 'ex', kind: 'task', text: 'task' },
      { from: 'q', to: 'p', kind: 'message', text: 'message' },
    ]);
    const live = new Set(['sup', 'ex']);
    const reports = [
      { id: 'r1', session: 'ex', supervisor: 'sup', kind: 'done', text: 'Shipped the fix\nmore' },
      { id: 'r2', session: 'ex', supervisor: 'sup', kind: 'plan', text: 'plan' },
      { id: 'r3', session: 'ex', kind: 'needs_human', text: 'no supervisor' },
      { id: 'r0', session: 'ex', supervisor: 'sup', kind: 'done', text: 'old' },
    ];
    expect(reportTraffic(reports, new Set(['r0']), live)).toEqual([{ from: 'ex', to: 'sup', kind: 'done', text: 'Shipped the fix' }]);
  });

  it('makeRoom moves the groups a dropped group lands on down, and the ones they land on in turn', () => {
    const nodes = [
      { id: 'a', project: '/a' },
      { id: 'b', project: '/b' },
      { id: 'c', project: '/c' },
    ];
    const layout = {
      // /a was dropped onto /b; /c sits right under /b
      cards: { a: { col: 0, row: 1, colSpan: 3, rowSpan: 2 }, b: { col: 1, row: 2, colSpan: 3, rowSpan: 2 }, c: { col: 1, row: 5, colSpan: 3, rowSpan: 2 } },
      projects: {},
    };
    const next = makeRoom(layout, nodes, '/a');
    expect(next.cards.a).toEqual(layout.cards.a);
    // /b's name row starts right under /a; /c then moves under /b
    expect(next.cards.b.row).toBe(4);
    expect(next.cards.c.row).toBe(7);
    // Nothing to move: the same layout back
    expect(makeRoom(next, nodes, '/a')).toBe(next);
  });

  const at = (col: number, row: number, more = {}) => ({ col, row, colSpan: 3, rowSpan: 2, ...more });
  const abc = ['a', 'b', 'c'].map((id) => ({ id, project: `/${id}` }));
  const clash = (layout: Parameters<typeof makeRoom>[0], nodes = abc) =>
    framesClash(nodes, visibleObstacles(nodes, layout), new Set(nodes.map((n) => n.project)));

  it('makeRoom keeps two groups it pushes down off each other', () => {
    // /a, tall, dropped over /b and /c, which are one under the other
    const layout = { cards: { a: at(0, 1, { rowSpan: 12 }), b: at(0, 4), c: at(0, 8) }, projects: {} };
    const next = makeRoom(layout, abc, '/a');
    expect(next.cards.a).toEqual(layout.cards.a);
    expect(clash(next)).toBe(false);
    expect(next.cards.c.row).toBeGreaterThan(next.cards.b.row);
  });

  it('a collapsed project moves with the cards it hides, by hand and when it makes room', () => {
    const layout = { cards: { a: at(0, 1), b: at(0, 9) }, projects: { '/b': { col: 0, row: 9, collapsed: true } } };
    const moved = moveItems(layout, abc, new Set(['proj:/b']), 4, -2);
    expect([moved.projects['/b'], moved.cards.b]).toMatchObject([{ col: 4, row: 7 }, { col: 4, row: 7 }]);
    expect(moved.cards.a).toEqual(layout.cards.a);

    const under = { ...layout, projects: { '/b': { col: 0, row: 2, collapsed: true } } };
    const next = makeRoom(under, abc, '/a');
    expect([next.projects['/b'].row, next.cards.b.row]).toEqual([3, 10]);
  });

  it('a project opens as one block where it is, and what is there now makes room', () => {
    const nodes = [...abc, { id: 'b2', project: '/b' }];
    // /a was moved to where /b's cards are; b2 came while /b was closed and lies on b
    const layout = { cards: { a: at(1, 5), b: at(0, 5), b2: at(1, 5), c: at(0, 20) }, projects: { '/b': { col: 0, row: 5, collapsed: true } } };
    const next = expandProject(layout, nodes, '/b');
    expect(next.projects['/b'].collapsed).toBe(false);
    expect(next.cards.b).toEqual(layout.cards.b);
    expect(rectsOverlap(next.cards.b, next.cards.b2)).toBe(false);
    expect(clash(next, nodes)).toBe(false);
    expect(next.cards.c).toEqual(layout.cards.c);
  });
});
