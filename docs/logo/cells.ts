// The Cells mark, live: one cell per agent, a calling agent's cell grows and the others make room.
// A weighted Voronoi diagram (a power diagram) decides every border. No dependencies.
//
//   const mark = mountCells(svgElement, [{ id: 'a' }, { id: 'b', calling: true }])
//   mark.update(agents)   // whenever the list or who is calling changes; it animates there and stops
//   mark.destroy()
//
// Colours come from CSS: `color` for quiet cells, `--cell-calling` for calling ones.
// To draw without the DOM (canvas, export), use createCells() and call step() and paths() yourself.

export interface CellAgent {
  id: string;
  calling?: boolean;
  /** a place nobody takes: drawn faint */
  vacant?: boolean;
}

export interface CellPath {
  id: string;
  calling: boolean;
  vacant: boolean;
  /** SVG path data in a 64 x 64 view box; empty while the cell is too small to see */
  d: string;
}

interface Site {
  id: string;
  x: number;
  y: number;
  /** weight: the more, the further its borders reach */
  w: number;
  calling: boolean;
  vacant: boolean;
  /** its agent is gone: it shrinks, then it is dropped */
  leaving: boolean;
  /** above zero while it has no visible cell: how far its weight is behind the cell it grows out of */
  behind: number;
}

type Point = [number, number];
interface Centre {
  x: number;
  y: number;
  area: number;
}

export const VIEW = 64;
const EDGE = 4;
const SIDE = VIEW - 2 * EDGE;
const GAP = 4;
const RADIUS = 4;
const MIN_AREA = 20;
const TICK_MS = 1000 / 60;
const STILL = 0.008;

/**
 * The logo itself: five cells at rest, the first one calling. src-tauri/icons/icon.svg has the same drawing
 * (cells.test.ts compares them); at 16 px the icon is a simpler one, icon-16.svg.
 */
const LOGO: Point[] = [
  [41.72, 21.59],
  [13.9, 16.72],
  [13, 44.3],
  [30.39, 50.08],
  [50.81, 49.15],
];
export const LOGO_AGENTS: CellAgent[] = LOGO.map((_, i) => ({ id: String(i), calling: i === 0 }));

function polygon(sites: Site[], i: number, gap: number): Point[] {
  const p = sites[i];
  const far = EDGE + SIDE;
  let shape: Point[] = [[EDGE, EDGE], [far, EDGE], [far, far], [EDGE, far]];
  sites.forEach((q, j) => {
    if (i === j) return;
    const dx = q.x - p.x;
    const dy = q.y - p.y;
    const dist = Math.hypot(dx, dy) || 1e-6;
    const nx = dx / dist;
    const ny = dy / dist;
    const limit = (q.x * q.x + q.y * q.y - p.x * p.x - p.y * p.y + p.w - q.w) / 2 / dist - gap / 2;
    const kept: Point[] = [];
    shape.forEach((a, k) => {
      const b = shape[(k + 1) % shape.length];
      const da = a[0] * nx + a[1] * ny - limit;
      const db = b[0] * nx + b[1] * ny - limit;
      if (da <= 0) kept.push(a);
      if (da * db < 0) {
        const t = da / (da - db);
        kept.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
      }
    });
    shape = kept;
  });
  return shape;
}

function centreOf(shape: Point[]): Centre | null {
  let sum = 0;
  let x = 0;
  let y = 0;
  shape.forEach((a, k) => {
    const b = shape[(k + 1) % shape.length];
    const cross = a[0] * b[1] - b[0] * a[1];
    sum += cross;
    x += (a[0] + b[0]) * cross;
    y += (a[1] + b[1]) * cross;
  });
  return Math.abs(sum) < 1e-6 ? null : { x: x / 3 / sum, y: y / 3 / sum, area: Math.abs(sum) / 2 };
}

function rounded(shape: Point[], radius: number): string {
  if (shape.length < 3) return '';
  const n = (v: number) => +v.toFixed(2);
  const corners = shape.map((a, k) => {
    const towards = (u: Point) => {
      const len = Math.hypot(u[0] - a[0], u[1] - a[1]) || 1;
      const m = Math.min(radius, len / 2) / len;
      return `${n(a[0] + (u[0] - a[0]) * m)} ${n(a[1] + (u[1] - a[1]) * m)}`;
    };
    const before = shape[(k + shape.length - 1) % shape.length];
    const after = shape[(k + 1) % shape.length];
    return `${k ? 'L' : 'M'}${towards(before)}Q${n(a[0])} ${n(a[1])} ${towards(after)}`;
  });
  return corners.join('') + 'Z';
}

export function createCells(agents: CellAgent[] = []) {
  let sites: Site[] = [];

  /** How much weight a calling cell has. The more of them call, the less, so the quiet ones keep their room. */
  const pull = () => {
    const quiet = sites.filter((s) => !s.calling).length / sites.length;
    return (1250 / sites.length) * Math.min(1, 1.25 * quiet);
  };

  /** Set who is there and who calls. Cells keep their place by id. The first call only places them. */
  function update(next: CellAgent[]) {
    const wanted = new Map(next.map((a) => [a.id, a]));
    for (const s of sites) {
      const agent = wanted.get(s.id);
      s.leaving = !agent;
      s.calling = !!agent?.calling;
      if (agent) s.vacant = !!agent.vacant;
      wanted.delete(s.id);
    }
    if (!next.length || !sites.length) {
      sites = [...wanted.values()].map(({ id, calling, vacant }, i) => {
        const [x, y] = LOGO[i] ?? [32 + 20 * Math.cos(i * 2.4), 32 + 20 * Math.sin(i * 2.4)];
        return { id, x, y, w: 0, calling: !!calling, vacant: !!vacant, leaving: false, behind: 0 };
      });
      const w = sites.length ? pull() : 0;
      for (const s of sites) if (s.calling) s.w = w;
    } else {
      for (const { id, calling, vacant } of wanted.values())
        sites.push({ id, x: NaN, y: NaN, w: 0, calling: !!calling, vacant: !!vacant, leaving: false, behind: 0 });
    }
  }

  /** One tick, 1/60 s. Returns false once everything stands still. */
  function step(): boolean {
    const placed = sites.filter((s) => !Number.isNaN(s.x));
    const centres = new Map(placed.map((s, i) => [s, centreOf(polygon(placed, i, 0))]));
    // A cell without room grows out of the largest quiet one, or the largest if no quiet one shows.
    const rank = (s: Site) => {
      const area = centres.get(s)?.area ?? 0;
      return area < MIN_AREA ? -Infinity : s.calling || s.leaving ? area - 1e6 : area;
    };
    const called = sites.length ? pull() : 0;
    const host = placed.reduce<Site | null>((best, s) => (!best || rank(s) > rank(best) ? s : best), null);
    const from = host && centres.get(host);
    let moving = false;

    sites = sites.filter((s, i) => {
      const c = centres.get(s);
      if (!c || c.area < MIN_AREA) {
        if (s.leaving) return false;
        moving = true;
        if (!host || !from) return true;
        s.behind = s.behind ? s.behind * 0.9 : 125;
        s.x = from.x + 5 * Math.cos(i * 2.4);
        s.y = from.y + 5 * Math.sin(i * 2.4);
        s.w = host.w - s.behind;
        return true;
      }
      s.behind = 0;
      const dw = s.leaving ? -40 : ((s.calling ? called : 0) - s.w) * 0.1;
      const dx = (c.x - s.x) * 0.12;
      const dy = (c.y - s.y) * 0.12;
      s.w += dw;
      s.x += dx;
      s.y += dy;
      if (Math.max(Math.abs(dw) / 10, Math.abs(dx), Math.abs(dy)) > STILL) moving = true;
      return true;
    });
    return moving;
  }

  /** Go straight to the resting state, for a still frame or reduced motion. */
  function settle() {
    for (let i = 0; i < 2000 && step(); i++);
  }

  function paths(): CellPath[] {
    const visible = sites.filter((s) => !Number.isNaN(s.x));
    // Past eight cells the gaps and corners get finer, or small cells would vanish.
    const scale = Math.min(1, Math.sqrt(8 / Math.max(1, visible.length)));
    return visible.map((s, i) => ({
      id: s.id,
      calling: s.calling,
      vacant: s.vacant,
      d: rounded(polygon(visible, i, GAP * scale), RADIUS * scale),
    }));
  }

  update(agents);
  return { update, step, settle, paths };
}

/** `still`: while it answers true, a change shows at once, without motion. Reduced motion always does. */
export function mountCells(svg: SVGSVGElement, agents: CellAgent[] = LOGO_AGENTS, still: () => boolean = () => false) {
  const cells = createCells(agents);
  const drawn = new Map<string, SVGPathElement>();
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  let frame = 0;
  let last = 0;
  let owed = 0;

  function paint() {
    const paths = cells.paths();
    const ids = new Set(paths.map((p) => p.id));
    for (const [id, el] of drawn)
      if (!ids.has(id)) {
        el.remove();
        drawn.delete(id);
      }
    for (const p of paths) {
      let el = drawn.get(p.id);
      if (!el) {
        el = document.createElementNS('http://www.w3.org/2000/svg', 'path');
        el.dataset.id = p.id;
        el.style.transition = 'fill 250ms ease-out, fill-opacity 250ms ease-out';
        drawn.set(p.id, el);
        svg.append(el);
      }
      el.setAttribute('d', p.d);
      el.style.fill = p.calling ? 'var(--cell-calling, #4fc1ff)' : 'currentColor';
      el.style.fillOpacity = p.vacant ? '0.3' : '1';
    }
  }

  function jump() {
    cancelAnimationFrame(frame);
    frame = 0;
    cells.settle();
    paint();
  }

  function run(now: number) {
    if (still()) return jump();
    // Fixed ticks, so the speed is the same on a 60 Hz and a 120 Hz screen.
    owed = Math.min(owed + now - last, 5 * TICK_MS);
    last = now;
    let moving = true;
    for (; owed >= TICK_MS && moving; owed -= TICK_MS) moving = cells.step();
    paint();
    frame = moving ? requestAnimationFrame(run) : 0;
  }

  svg.setAttribute('viewBox', `0 0 ${VIEW} ${VIEW}`);
  cells.settle();
  paint();

  return {
    update(next: CellAgent[]) {
      cells.update(next);
      if (reduced.matches || still()) jump();
      else if (!frame) {
        last = performance.now();
        owed = 0;
        frame = requestAnimationFrame(run);
      }
    },
    destroy() {
      cancelAnimationFrame(frame);
      svg.replaceChildren();
    },
  };
}
