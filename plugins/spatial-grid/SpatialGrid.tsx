import React, { useCallback, useContext, useEffect, useId, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { Folder, Search } from 'lucide-react';
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandGroupLabel,
  CommandInput,
  CommandItem,
  CommandItemIcon,
  CommandItemText,
  CommandList,
} from '@ui-sdk/react/command';
import { AgentMark, harnessApi, journal, usePluginState, type Hosted } from '@agent-mcr/host';
import { recentActions } from './activity';
import { asksOperator } from './liveRow';
import {
  GRID,
  TILE_SPAN,
  boundsOf,
  clampPan,
  contentBounds,
  findFreeCell,
  focusPan,
  gridToPx,
  hasCollision,
  headerRects,
  packRects,
  rectsOverlap,
  routeEdges,
  type GridEdge,
  type GridRect,
  type Obstacle,
  type Point,
  type PxRect,
} from './gridGeometry';
import {
  CARD_SIZE,
  carryLayout,
  emptyLayout,
  parseLayout,
  savedLayout,
  MAX_CARD_ROWS,
  MIN_FULL_ROWS,
  fitRows,
  settleRows,
  framesClash,
  isAlone,
  isCompact,
  makeRoom,
  placeNewCards,
  reportTraffic,
  sessionLinks,
  sessionTraffic,
  tileId,
  trafficSnapshot,
  visibleObstacles,
  type CardPlace,
  type GridLayout,
  type GridNode,
  type LinkKind,
  type TrafficEvent,
  type TrafficSnapshot,
} from './gridModel';
import {
  CARD_CHROME_PX,
  GridCard,
  LinksLayer,
  MessagesLayer,
  ProjectFrame,
  PEEK_WIDTH,
  ProjectTile,
  ResultPeek,
  peekText,
  SHOWN_MS,
  SelectionBar,
  TRAVEL_MS,
  type FlyingMessage,
  type GridSession,
} from './gridParts';
import { Results } from './result';

export type { GridSession } from './gridParts';

const PLUGIN_ID = 'spatial-grid';
const HOVER_REST_MS = 120;
const LAYOUT_KEY = 'spatial-grid.grid-layout';
const PAN_KEY = 'spatial-grid.grid-pan';

function readStored(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function parseLayoutPan(raw: string | null): Point | null {
  try {
    return raw ? (JSON.parse(raw) as Point) : null;
  } catch {
    return null;
  }
}

function writeStored(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* storage full or blocked: the layout still lives for this run */
  }
}
const BOARD_POLL_MS = 10_000;
/** How often a working agent's latest actions are read from its transcript */
const ACTIONS_POLL_MS = 4_000;
const FLASH_MS = 1500;

type MoveState = {
  type: 'move';
  ids: ReadonlySet<string>;
  dx: number;
  dy: number;
  dCol: number;
  dRow: number;
  preview: Obstacle[];
  valid: boolean;
  /** A card of the same project dropped on: it takes the moved card's place */
  swap?: Obstacle;
  /** A whole group dropped where other groups are: they move down to make room */
  room?: string;
};
type ResizeState = { type: 'resize'; id: string; dw: number; dh: number; preview: Obstacle[]; valid: boolean };
type Interaction = { type: 'pan' } | { type: 'marquee'; rect: PxRect } | MoveState | ResizeState;

const REDUCED_MOTION = '(prefers-reduced-motion: reduce)';

function useReducedMotion(): boolean {
  return useSyncExternalStore(
    (notify) => {
      const query = window.matchMedia?.(REDUCED_MOTION);
      query?.addEventListener?.('change', notify);
      return () => query?.removeEventListener?.('change', notify);
    },
    () => window.matchMedia?.(REDUCED_MOTION).matches ?? false,
  );
}

/** How much the canvas zoom scales the grid: pointer distances are divided by it. */
function scaleOf(el: HTMLElement | null): number {
  if (!el?.offsetWidth) return 1;
  const scale = el.getBoundingClientRect().width / el.offsetWidth;
  return scale > 0 ? scale : 1;
}

/** Follows a pointer from a pointerdown until it is released; distances are in grid pixels. */
function follow(
  e: React.PointerEvent,
  scale: number,
  onMove: (dx: number, dy: number) => void,
  onEnd: (moved: boolean) => void,
  threshold = 4,
) {
  const sx = e.clientX;
  const sy = e.clientY;
  let moved = false;
  const move = (ev: PointerEvent) => {
    if (!moved && Math.hypot(ev.clientX - sx, ev.clientY - sy) < threshold) return;
    moved = true;
    onMove((ev.clientX - sx) / scale, (ev.clientY - sy) / scale);
  };
  const end = () => {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', end);
    window.removeEventListener('pointercancel', end);
    onEnd(moved);
  };
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', end);
  window.addEventListener('pointercancel', end);
}

const mod = (n: number, m: number) => ((n % m) + m) % m;
const stop = (e: React.SyntheticEvent) => e.stopPropagation();

function unionPx(rects: PxRect[]): PxRect | null {
  if (!rects.length) return null;
  const left = Math.min(...rects.map((r) => r.left));
  const top = Math.min(...rects.map((r) => r.top));
  const right = Math.max(...rects.map((r) => r.left + r.width));
  const bottom = Math.max(...rects.map((r) => r.top + r.height));
  return { left, top, width: right - left, height: bottom - top };
}

export interface SpatialGridProps {
  sessions: GridSession[];
  /** Opens the session's window on the canvas (where the person answers it) */
  onOpen: (id: string) => void;
  /** + Agent on a group: start a new agent in that project */
  onNewAgent?: (project: string) => void;
  /** Cards on their way out: closed, and about to leave the grid */
  leaving?: ReadonlySet<string>;
  /** Sessions off the grid while their close can be undone: each keeps its place */
  held?: GridNode[];
  onCloseSession?: (id: string) => void;
  /** The person opened a session's result here */
  onSeen?: (id: string) => void;
}

const NONE: ReadonlySet<string> = new Set();
const NOBODY: GridNode[] = [];

/**
 * Agents as cards on a grid, grouped in project frames, with links between supervisors and their
 * executors and between sessions that talk, and what passes between them drawn along those links.
 */
export default function SpatialGrid({ sessions, onOpen, onNewAgent, leaving = NONE, held = NOBODY, onCloseSession, onSeen }: SpatialGridProps) {
  const reducedMotion = useReducedMotion();
  const rootRef = useRef<HTMLDivElement>(null);
  const patternId = `sg-grid-${useId().replace(/[^a-zA-Z0-9_-]/g, '')}`;

  // Places, sizes, collapsed projects and the pan outlive a hot swap (host state) and a restart of
  // the app (local storage)
  const [stored, setStored] = usePluginState<GridLayout>(PLUGIN_ID, 'gridLayout', () => parseLayout(readStored(LAYOUT_KEY)) ?? emptyLayout());
  const nodes = useMemo<GridNode[]>(() => sessions.map((s) => ({ id: s.hosted.id, project: s.project })), [sessions]);
  // With the held ones: a new card takes no place that an undo gives back
  const placed = useMemo(() => [...nodes, ...held], [nodes, held]);
  const layout = useMemo(
    () =>
      placeNewCards(
        carryLayout(stored, sessions.map((s) => ({ id: s.hosted.id, former: s.hosted.harness?.formerIds }))),
        placed,
      ),
    [stored, sessions, placed],
  );
  useEffect(() => {
    if (layout !== stored) setStored(layout);
  }, [layout, stored, setStored]);
  useEffect(() => {
    // Nothing is written before the first list of sessions: an empty grid would drop every card
    if (placed.length) writeStored(LAYOUT_KEY, JSON.stringify(savedLayout(layout, placed.map((n) => n.id))));
  }, [layout, placed]);

  const [view, setView] = useState({ w: 800, h: 500 });
  // Pan, like the layout, lives in the host so a hot swap keeps it
  const [wantedPan, setPan] = usePluginState<Point | null>(PLUGIN_ID, 'gridPan', () => {
    const p = parseLayoutPan(readStored(PAN_KEY));
    return p && Number.isFinite(p.x) && Number.isFinite(p.y) ? p : null;
  });
  useEffect(() => {
    if (wantedPan) writeStored(PAN_KEY, JSON.stringify(wantedPan));
  }, [wantedPan]);
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set());
  const [selectedProject, setSelectedProject] = useState<string | null>(null);
  const [hovered, setHoveredNow] = useState<string | null>(null);
  // The hover focus (the card, its links, the others dimmed) follows the pointer after a short rest,
  // so passing over cards does not flicker the whole grid; it eases in and out in CSS
  const hoverTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const setHovered = useCallback((next: (cur: string | null) => string | null) => {
    if (hoverTimer.current) clearTimeout(hoverTimer.current);
    hoverTimer.current = setTimeout(() => setHoveredNow(next), HOVER_REST_MS);
  }, []);
  useEffect(() => () => {
    if (hoverTimer.current) clearTimeout(hoverTimer.current);
  }, []);
  const [flash, setFlash] = useState<string | null>(null);
  const [interaction, setInteraction] = useState<Interaction | null>(null);
  const [space, setSpace] = useState(false);
  const [commandOpen, setCommandOpen] = useState(false);
  const [messages, setMessages] = useState<FlyingMessage[]>([]);
  const [clock, setClock] = useState(0);

  const hostedList = useMemo(() => sessions.map((s) => s.hosted), [sessions]);
  const byId = useMemo(() => new Map(sessions.map((s) => [s.hosted.id, s])), [sessions]);
  const projects = useMemo(() => {
    const map = new Map<string, { name: string; members: GridSession[] }>();
    for (const s of sessions) {
      const p = map.get(s.project) ?? { name: s.projectName, members: [] };
      p.members.push(s);
      map.set(s.project, p);
    }
    return map;
  }, [sessions]);
  const collapsed = useMemo(
    () => new Set(Object.entries(layout.projects).flatMap(([id, p]) => (p.collapsed ? [id] : []))),
    [layout.projects],
  );
  const obstacles = useMemo(() => visibleObstacles(nodes, layout), [nodes, layout]);
  const bounds = useMemo(() => contentBounds(obstacles), [obstacles]);
  const homePan = { x: -bounds.minCol * GRID.PITCH_X, y: -bounds.minRow * GRID.PITCH_Y };
  const pan = clampPan(wantedPan ?? homePan, bounds, view.w, view.h);
  // The first pan is the content's top left; from then on the grid stays where it is when groups
  // move (the home pan follows the content's edge, so keeping it would shift everything)
  useEffect(() => {
    if (!wantedPan && nodes.length) setPan(pan);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantedPan, nodes.length]);

  const live = useRef({ layout, nodes, obstacles, bounds, pan, view, selected, byId, reducedMotion });
  live.current = { layout, nodes, obstacles, bounds, pan, view, selected, byId, reducedMotion };

  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const measure = () => setView({ w: el.offsetWidth || 800, h: el.offsetHeight || 500 });
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  /* ---- panning ---- */

  const panAnim = useRef(0);
  const stopPanAnim = () => {
    cancelAnimationFrame(panAnim.current);
    panAnim.current = 0;
  };
  const animatePanTo = useCallback((target: Point) => {
    cancelAnimationFrame(panAnim.current);
    if (live.current.reducedMotion) {
      setPan(target);
      return;
    }
    const from = live.current.pan;
    const t0 = performance.now();
    const step = (t: number) => {
      const k = Math.min(1, (t - t0) / 280);
      const ease = 1 - (1 - k) ** 3;
      setPan({ x: from.x + (target.x - from.x) * ease, y: from.y + (target.y - from.y) * ease });
      panAnim.current = k < 1 ? requestAnimationFrame(step) : 0;
    };
    panAnim.current = requestAnimationFrame(step);
  }, []);

  const flashTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const flashWith = useCallback((id: string) => {
    setFlash(id);
    clearTimeout(flashTimer.current);
    flashTimer.current = setTimeout(() => setFlash(null), FLASH_MS);
  }, []);
  useEffect(
    () => () => {
      cancelAnimationFrame(panAnim.current);
      clearTimeout(flashTimer.current);
    },
    [],
  );

  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      const target = e.target as Element | null;
      if (target?.closest?.('.sg-grid-command')) return;
      // Over the result the wheel is its text's, never the grid's. Nothing else there takes it: no pinch
      // or Cmd+wheel zooms the page, and over the header nothing moves. At an end of the text it stops
      // there (spatial-grid.css)
      if (target?.closest?.('.sg-peek')) {
        if (e.ctrlKey || e.metaKey || !target.closest('.sg-peek-body')) e.preventDefault();
        return;
      }
      e.preventDefault();
      cancelAnimationFrame(panAnim.current);
      const unit = e.deltaMode === 1 ? 16 : 1;
      const sideways = e.shiftKey && !e.deltaX;
      const dx = (sideways ? e.deltaY : e.deltaX) * unit;
      const dy = (sideways ? 0 : e.deltaY) * unit;
      const { pan: p, bounds: b, view: v } = live.current;
      setPan(clampPan({ x: p.x - dx, y: p.y - dy }, b, v.w, v.h));
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, []);

  /* ---- traffic: tasks, messages and reports, drawn along the links ---- */

  const seq = useRef(0);
  const launch = useCallback((events: TrafficEvent[]) => {
    if (!events.length) return;
    const at = performance.now();
    setMessages((prev) => [...prev, ...events.map((e) => ({ ...e, id: `m${(seq.current += 1)}`, at }))]);
  }, []);

  const snapshot = useRef<TrafficSnapshot | null>(null);
  useEffect(() => {
    const prev = snapshot.current;
    snapshot.current = trafficSnapshot(hostedList);
    if (prev) launch(sessionTraffic(prev, hostedList));
  }, [hostedList, launch]);

  const seenReports = useRef<Set<string> | null>(null);
  useEffect(() => {
    let alive = true;
    const poll = () => {
      if (document.hidden) return;
      Promise.resolve()
        .then(() => harnessApi.board())
        .then((board) => {
          if (!alive) return;
          if (seenReports.current) launch(reportTraffic(board.reports, seenReports.current, new Set(live.current.byId.keys())));
          seenReports.current = new Set(board.reports.map((r) => r.id));
        })
        .catch(() => {
          /* no board (the service is away): the grid shows no report traffic */
        });
    };
    poll();
    const timer = setInterval(poll, BOARD_POLL_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [launch]);

  // One frame loop while something flies; none at rest or when the person asked for less motion
  useEffect(() => {
    if (!messages.length) return;
    if (reducedMotion) {
      const timer = setTimeout(() => setMessages((m) => m.filter((x) => performance.now() - x.at < SHOWN_MS)), SHOWN_MS);
      return () => clearTimeout(timer);
    }
    let raf = 0;
    const tick = () => {
      const t = performance.now();
      setClock(t);
      if (messages.every((m) => t - m.at >= SHOWN_MS)) {
        setMessages([]);
        return;
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [messages, reducedMotion]);

  /* ---- what working agents are doing: their latest tool calls, from the session index ---- */

  // Each with the end of the turn before it: once that moves, a new turn runs and they no longer show
  const [actions, setActions] = useState<Record<string, { after: number; lines: string[] }>>({});
  // When each agent's last turn ended: its last words, or the last time it was seen idle, as an
  // interrupted turn leaves no words
  const idleSince = useRef<Record<string, number>>({});
  for (const { hosted: h } of sessions) if (h.harness?.state === 'idle') idleSince.current[h.id] = h.harness.since;
  const turnEnd = (h: Hosted) => Math.max(idleSince.current[h.id] ?? 0, h.harness?.lastMessageAt ?? 0);
  // Working agents whose transcript the index knows: id, provider, conversation id and that end
  const watched = sessions
    .flatMap((s) => {
      const t = s.hosted.harness;
      const provider = t?.profile || s.hosted.meta.profile || '';
      return t?.state === 'working' && t.agentSession && (provider === 'claude' || provider === 'codex')
        ? [`${s.hosted.id}|${provider}|${t.agentSession}|${turnEnd(s.hosted)}`]
        : [];
    })
    .join('\n');
  useEffect(() => {
    if (!watched) return;
    const targets = watched.split('\n').map((line) => line.split('|'));
    let alive = true;
    const poll = async () => {
      // Only with session access on, as the rest of the app reads transcripts
      if (document.hidden || !journal.store.getState().enabled) return;
      for (const [id, provider, conversation, end] of targets) {
        const after = Number(end);
        try {
          const lines = recentActions((await journal.host.detail(provider, conversation)).events ?? [], undefined, after);
          if (!alive) return;
          setActions((prev) =>
            prev[id]?.after === after && prev[id].lines.join('\n') === lines.join('\n') ? prev : { ...prev, [id]: { after, lines } },
          );
        } catch {
          /* no record of that conversation yet: the card shows what the agent says it is doing */
        }
      }
    };
    void poll();
    const timer = setInterval(() => void poll(), ACTIONS_POLL_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [watched]);

  /* ---- geometry of what is drawn ---- */

  const rects = useMemo(() => {
    const map: Record<string, PxRect> = {};
    for (const o of obstacles) {
      const r = gridToPx(o);
      if (interaction?.type === 'move' && interaction.ids.has(o.id)) {
        map[o.id] = { ...r, left: r.left + interaction.dx, top: r.top + interaction.dy };
      } else if (interaction?.type === 'resize' && interaction.id === o.id) {
        map[o.id] = {
          ...r,
          width: Math.max(2 * GRID.CELL_W + GRID.GAP, r.width + interaction.dw),
          height: Math.max(GRID.CELL_H, r.height + interaction.dh),
        };
      } else {
        map[o.id] = r;
      }
    }
    return map;
  }, [obstacles, interaction]);

  const visual = useCallback(
    (id: string) => {
      const s = byId.get(id);
      if (!s) return null;
      return collapsed.has(s.project) ? tileId(s.project) : id;
    },
    [byId, collapsed],
  );

  const links = useMemo(() => sessionLinks(hostedList), [hostedList]);
  const edges = useMemo(() => {
    const seen = new Set<string>();
    const out: Array<GridEdge & { kind: LinkKind }> = [];
    for (const l of links) {
      const from = visual(l.from);
      const to = visual(l.to);
      if (!from || !to || from === to) continue;
      const id = `${from}>${to}:${l.kind}`;
      if (seen.has(id)) continue;
      seen.add(id);
      out.push({ id, from, to, kind: l.kind });
    }
    return out;
  }, [links, visual]);
  // The groups' names and Collapse buttons: no line runs over them
  const headers = useMemo(
    () =>
      [...projects].flatMap(([id, p]) => {
        if (collapsed.has(id) || isAlone(id)) return [];
        const box = unionPx(p.members.flatMap((m) => (rects[m.hosted.id] ? [rects[m.hosted.id]] : [])));
        return box ? headerRects(box, p.name) : [];
      }),
    [projects, collapsed, rects],
  );
  const routes = useMemo(() => routeEdges(edges, rects, obstacles, headers), [edges, rects, obstacles, headers]);

  const flying = useMemo(
    () =>
      messages
        .filter((m) => clock - m.at < SHOWN_MS)
        .map((m) => {
          const from = m.from ? visual(m.from) : null;
          const to = visual(m.to);
          if (!from || !to || from === to) return { ...m, route: null, pill: null };
          const own = edges.find((e) => e.from === from && e.to === to);
          const route = (own && routes[own.id]) || routeEdges([{ id: m.id, from, to }], rects, obstacles, headers)[m.id] || null;
          // A short link between neighbours runs in an 18px gutter: its label goes in the gap above the receiver instead
          const target = rects[to];
          const pill =
            route && route.metrics.totalLen < 160 && target
              ? { x: target.left + target.width / 2, y: target.top - GRID.GAP / 2 }
              : route?.mid ?? null;
          return { ...m, route, pill };
        }),
    [messages, clock, visual, edges, routes, rects, obstacles],
  );
  const receiving = new Set<string>();
  const sending = new Set<string>();
  for (const m of flying) {
    const age = clock - m.at;
    const to = visual(m.to);
    if (to && (reducedMotion || (age >= TRAVEL_MS && age < TRAVEL_MS + 1200))) receiving.add(to);
    const from = m.from && visual(m.from);
    if (from && (reducedMotion || age < 750)) sending.add(from);
  }

  const focusNode = interaction ? null : hovered ?? (selected.size === 1 ? [...selected][0] : null);
  const focusVisual = focusNode ? visual(focusNode) : null;
  const { highlighted, related } = useMemo(() => {
    if (!focusVisual) return { highlighted: null, related: null };
    const hi = new Set<string>();
    const rel = new Set<string>([focusVisual]);
    for (const e of edges) {
      if (e.from !== focusVisual && e.to !== focusVisual) continue;
      hi.add(e.id);
      rel.add(e.from);
      rel.add(e.to);
    }
    return { highlighted: hi, related: rel };
  }, [edges, focusVisual]);

  const executors = useMemo(() => {
    const counts = new Map<string, number>();
    for (const h of hostedList) {
      const sup = h.exit ? '' : h.harness?.supervisor;
      if (sup) counts.set(sup, (counts.get(sup) ?? 0) + 1);
    }
    return counts;
  }, [hostedList]);

  /* ---- layout changes ---- */

  /** Layout writes build on the latest stored layout, so two in one tick both land. */
  const update = (fn: (l: GridLayout) => GridLayout) => setStored((prev) => fn(placeNewCards(prev, live.current.nodes)));

  const commitMove = (ids: ReadonlySet<string>, dCol: number, dRow: number) =>
    update((l) => {
      const cards = { ...l.cards };
      const places = { ...l.projects };
      for (const id of ids) {
        if (id.startsWith('proj:')) {
          const p = id.slice(5);
          const place = places[p];
          if (place) places[p] = { ...place, col: place.col + dCol, row: place.row + dRow };
        } else if (cards[id]) {
          cards[id] = { ...cards[id], col: cards[id].col + dCol, row: cards[id].row + dRow };
        }
      }
      return { cards, projects: places };
    });

  const setCard = (id: string, patch: Partial<CardPlace>) =>
    update((l) => (l.cards[id] ? { ...l, cards: { ...l.cards, [id]: { ...l.cards[id], ...patch } } } : l));

  /** Where the cards and tiles would be after a change: free of each other and of other projects' frames. */
  const fits = (preview: Obstacle[], ignore: ReadonlySet<string>) => {
    const { obstacles: obs, nodes: ns, byId: sessionsById } = live.current;
    if (preview.some((r) => hasCollision(r, obs, ignore))) return false;
    const moved = new Map(preview.map((r) => [r.id, r]));
    const projectsOf = new Set(
      preview.map((r) => (r.id.startsWith('proj:') ? r.id.slice(5) : sessionsById.get(r.id)?.project ?? '')),
    );
    return !framesClash(ns, obs.map((o) => moved.get(o.id) ?? o), projectsOf);
  };

  /** The project whose whole group `ids` is (all its cards, or its tile), if it is one */
  const groupOf = (ids: ReadonlySet<string>): string | null => {
    const [first] = ids;
    if (ids.size === 1 && first?.startsWith('proj:')) return first.slice(5);
    const project = first ? live.current.byId.get(first)?.project : undefined;
    if (!project || isAlone(project)) return null;
    const members = live.current.nodes.filter((n) => n.project === project).map((n) => n.id);
    return members.length === ids.size && members.every((id) => ids.has(id)) ? project : null;
  };

  /** Drags cards or tiles by whole cells; a press without a drag is a click. */
  const startMove = (e: React.PointerEvent, ids: ReadonlySet<string>, onClick?: () => void) => {
    e.preventDefault();
    e.stopPropagation();
    rootRef.current?.focus({ preventScroll: true });
    const startPan = live.current.pan;
    const moving = live.current.obstacles.filter((o) => ids.has(o.id));
    let last = null as MoveState | null;
    follow(
      e,
      scaleOf(rootRef.current),
      (dx, dy) => {
        const p = live.current.pan;
        const wx = dx - (p.x - startPan.x);
        const wy = dy - (p.y - startPan.y);
        const dCol = Math.round(wx / GRID.PITCH_X);
        const dRow = Math.round(wy / GRID.PITCH_Y);
        const preview = moving.map((o) => ({ ...o, col: o.col + dCol, row: o.row + dRow }));
        let valid = fits(preview, ids);
        let swap: Obstacle | undefined;
        // One card dropped on another card of its project: the two change places
        if (!valid && moving.length === 1 && !moving[0].id.startsWith('proj:')) {
          const [from] = moving;
          const [to] = preview;
          const project = live.current.byId.get(from.id)?.project;
          const hit = live.current.obstacles.filter((o) => o.id !== from.id && rectsOverlap(to, o));
          const other = hit.length === 1 ? hit[0] : undefined;
          if (other && !other.id.startsWith('proj:') && live.current.byId.get(other.id)?.project === project) {
            const back = { ...other, col: from.col, row: from.row };
            if (!rectsOverlap(to, back) && fits([to, back], new Set([from.id, other.id]))) {
              valid = true;
              swap = back;
            }
          }
        }
        // A whole group (its cards, or its tile) may land on others: they make room on the drop
        let room: string | undefined;
        if (!valid && !swap) {
          const group = groupOf(ids);
          if (group) {
            valid = true;
            room = group;
          }
        }
        last = { type: 'move', ids, dx: wx, dy: wy, dCol, dRow, preview, valid, swap, room };
        setInteraction(last);
      },
      (moved) => {
        setInteraction(null);
        if (!moved) onClick?.();
        else if (last?.valid && (last.dCol || last.dRow)) {
          commitMove(ids, last.dCol, last.dRow);
          const swap = last.swap;
          if (swap) setCard(swap.id, { col: swap.col, row: swap.row });
          const room = last.room;
          if (room) update((l) => makeRoom(l, live.current.nodes, room));
        }
      },
    );
  };

  const onCardPointerDown = (e: React.PointerEvent, id: string) => {
    if (e.button !== 0) return;
    if (e.shiftKey || e.metaKey || e.ctrlKey) {
      e.stopPropagation();
      setSelected((prev) => {
        const next = new Set(prev);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        return next;
      });
      setSelectedProject(null);
      return;
    }
    const current = live.current.selected;
    const ids = current.has(id) ? current : new Set([id]);
    if (!current.has(id)) {
      setSelected(ids);
      setSelectedProject(null);
    }
    startMove(e, ids);
  };

  const onResizePointerDown = (e: React.PointerEvent, id: string) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const card = live.current.layout.cards[id];
    if (!card) return;
    const ignore = new Set([id]);
    const wasShort = isCompact(card);
    let last = null as ResizeState | null;
    let short = wasShort;
    follow(
      e,
      scaleOf(rootRef.current),
      (dw, dh) => {
        // Width is free. A full card's height goes from two rows to four: never one, the short card's
        // (S or Short makes a card short). A short card dragged down becomes a full one
        const rows = card.rowSpan + Math.round(dh / GRID.PITCH_Y);
        short = wasShort && rows <= 1;
        const preview: Obstacle[] = [
          {
            id,
            col: card.col,
            row: card.row,
            colSpan: Math.max(2, card.colSpan + Math.round(dw / GRID.PITCH_X)),
            rowSpan: short ? 1 : Math.min(MAX_CARD_ROWS, Math.max(MIN_FULL_ROWS, rows)),
          },
        ];
        last = { type: 'resize', id, dw, dh, preview, valid: fits(preview, ignore) };
        setInteraction(last);
      },
      () => {
        setInteraction(null);
        if (!last?.valid) return;
        const { colSpan, rowSpan } = last.preview[0];
        setCard(id, short ? { colSpan } : { colSpan, rowSpan, compact: false, maxRows: rowSpan });
      },
      0,
    );
  };

  // A full card's height follows what it shows, snapped to whole rows; a working card does not shrink. It grows into
  // free rows; where the rows below are taken, everything below its bottom moves down to make room, so
  // nothing overlaps and the layout keeps its shape.
  const [heights, setHeights] = useState<Record<string, number>>({});
  const onMeasure = useCallback(
    (id: string, height: number) => setHeights((prev) => (prev[id] === height ? prev : { ...prev, [id]: height })),
    [],
  );
  useEffect(() => {
    update((l) => {
      let obs = visibleObstacles(nodes, l);
      let cards = l.cards;
      let places = l.projects;
      for (const n of nodes) {
        const c = cards[n.id];
        const height = heights[n.id];
        if (!c || !height || isCompact(c) || !obs.some((o) => o.id === n.id)) continue;
        const working = byId.get(n.id)?.hosted.harness?.state === 'working';
        const rows = settleRows(fitRows(height, CARD_CHROME_PX, GRID.PITCH_Y, GRID.GAP), c.rowSpan, working, c.maxRows);
        if (rows === c.rowSpan) continue;
        const next = { id: n.id, col: c.col, row: c.row, colSpan: c.colSpan, rowSpan: rows };
        const moved = obs.map((o) => (o.id === n.id ? next : o));
        if (rows > c.rowSpan && (hasCollision(next, obs, new Set([n.id])) || framesClash(nodes, moved, new Set([n.project])))) {
          const bottom = c.row + c.rowSpan;
          const delta = rows - c.rowSpan;
          cards = Object.fromEntries(
            Object.entries(cards).map(([id, k]) => [id, id !== n.id && k.row >= bottom ? { ...k, row: k.row + delta } : k]),
          );
          places = Object.fromEntries(
            Object.entries(places).map(([id, p]) => [id, p.collapsed && p.row >= bottom ? { ...p, row: p.row + delta } : p]),
          );
        }
        cards = { ...cards, [n.id]: { ...c, rowSpan: rows, compact: false } };
        obs = visibleObstacles(nodes, { cards, projects: places });
      }
      return cards === l.cards ? l : { cards, projects: places };
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [heights, nodes, byId]);

  const pack = (mode: 'compact' | 'expand' | 'arrange', ids?: ReadonlySet<string>) => {
    const { layout: l, obstacles: obs, selected } = live.current;
    const sel = ids ?? selected;
    const chosen = obs.filter((o) => sel.has(o.id) && l.cards[o.id]).sort((a, b) => a.row - b.row || a.col - b.col);
    if (!chosen.length) return;
    const sizeOf = (o: Obstacle) => {
      if (mode === 'compact') return { colSpan: o.colSpan, rowSpan: 1, compact: true };
      // Expanded cards start at the default height and then grow to their content
      if (mode === 'expand' && isCompact(l.cards[o.id])) return { colSpan: o.colSpan, rowSpan: CARD_SIZE.rowSpan, compact: false };
      return { colSpan: o.colSpan, rowSpan: o.rowSpan, compact: isCompact(l.cards[o.id]) };
    };
    const items = chosen.map((o) => ({ id: o.id, ...sizeOf(o) }));
    const origin = { col: Math.min(...chosen.map((o) => o.col)), row: Math.min(...chosen.map((o) => o.row)) };
    const width = Math.min(12, Math.max(6, Math.min(items.length, 3) * 3));
    const at = packRects(items, obs.filter((o) => !sel.has(o.id)), origin, width);
    update((cur) => {
      const cards = { ...cur.cards };
      for (const it of items) {
        cards[it.id] = { ...at[it.id], colSpan: it.colSpan, rowSpan: it.rowSpan, compact: it.compact };
      }
      return { ...cur, cards };
    });
  };

  const toggleProject = (project: string) => {
    const { layout: l, nodes: ns } = live.current;
    const place = l.projects[project];
    const members = ns.filter((n) => n.project === project);
    if (!place?.collapsed) {
      const others = visibleObstacles(ns.filter((n) => n.project !== project), l);
      const b = boundsOf(members.flatMap((m) => (l.cards[m.id] ? [l.cards[m.id]] : [])));
      const at = findFreeCell(TILE_SPAN, 1, others, b ? { col: b.minCol, row: b.minRow } : { col: 0, row: 0 });
      update((cur) => ({ ...cur, projects: { ...cur.projects, [project]: { collapsed: true, ...at } } }));
      setSelected((prev) => new Set([...prev].filter((id) => !members.some((m) => m.id === id))));
      return;
    }
    const places = { ...l.projects, [project]: { ...place, collapsed: false } };
    const placed = visibleObstacles(ns.filter((n) => n.project !== project), { ...l, projects: places });
    const cards = { ...l.cards };
    for (const m of members) {
      const c = cards[m.id];
      if (!c) continue;
      cards[m.id] = { ...c, ...findFreeCell(c.colSpan, c.rowSpan, placed, c) };
      placed.push({ id: m.id, col: cards[m.id].col, row: cards[m.id].row, colSpan: c.colSpan, rowSpan: c.rowSpan });
    }
    update(() => ({ cards, projects: places }));
  };

  const focusRect = (r: GridRect) => {
    const b = boundsOf([...live.current.obstacles, r]) ?? live.current.bounds;
    animatePanTo(focusPan(r, b, live.current.view.w, live.current.view.h));
  };

  const focusSession = (id: string) => {
    const s = live.current.byId.get(id);
    const card = live.current.layout.cards[id];
    if (!s || !card) return;
    if (live.current.layout.projects[s.project]?.collapsed) toggleProject(s.project);
    focusRect(card);
    setSelected(new Set([id]));
    setSelectedProject(null);
    flashWith(id);
  };

  const focusProject = (project: string) => {
    const { layout: l, nodes: ns } = live.current;
    const place = l.projects[project];
    const r = place?.collapsed
      ? { col: place.col, row: place.row, colSpan: TILE_SPAN, rowSpan: 1 }
      : (() => {
          const b = boundsOf(ns.filter((n) => n.project === project).flatMap((n) => (l.cards[n.id] ? [l.cards[n.id]] : [])));
          return b && { col: b.minCol, row: b.minRow, colSpan: b.maxCol - b.minCol, rowSpan: b.maxRow - b.minRow };
        })();
    if (r) focusRect(r);
    flashWith(`project:${project}`);
  };

  const waiting = sessions.filter((s) => asksOperator(s.hosted));
  /* ---- background: marquee selection or panning ---- */

  const onRootPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    const target = e.target as Element;
    if (target.closest('.sg-grid-card, .sg-grid-tile, .sg-grid-frame, .sg-grid-selbar, .sg-grid-selection, .sg-grid-command')) return;
    rootRef.current?.focus({ preventScroll: true });
    if (commandOpen) setCommandOpen(false);
    setPeek(null);
    const scale = scaleOf(rootRef.current);
    if (e.button === 1 || (e.button === 0 && space)) {
      e.preventDefault();
      stopPanAnim();
      const start = live.current.pan;
      setInteraction({ type: 'pan' });
      follow(
        e,
        scale,
        (dx, dy) => {
          const { bounds: b, view: v } = live.current;
          setPan(clampPan({ x: start.x + dx, y: start.y + dy }, b, v.w, v.h));
        },
        () => setInteraction(null),
        0,
      );
      return;
    }
    if (e.button !== 0 || !rootRef.current) return;
    e.preventDefault();
    const box = rootRef.current.getBoundingClientRect();
    const sx = (e.clientX - box.left) / scale;
    const sy = (e.clientY - box.top) / scale;
    const additive = e.shiftKey;
    const initial = live.current.selected;
    follow(
      e,
      scale,
      (dx, dy) => {
        const rect = { left: Math.min(sx, sx + dx), top: Math.min(sy, sy + dy), width: Math.abs(dx), height: Math.abs(dy) };
        setInteraction({ type: 'marquee', rect });
        const { pan: p, obstacles: obs } = live.current;
        const hit = new Set<string>();
        for (const o of obs) {
          if (o.id.startsWith('proj:')) continue;
          const r = gridToPx(o);
          const l = r.left + p.x;
          const t = r.top + p.y;
          if (!(l + r.width < rect.left || l > rect.left + rect.width || t + r.height < rect.top || t > rect.top + rect.height)) {
            hit.add(o.id);
          }
        }
        if (additive) {
          const merged = new Set(initial);
          for (const id of hit) {
            if (initial.has(id)) merged.delete(id);
            else merged.add(id);
          }
          setSelected(merged);
        } else {
          setSelected(hit);
        }
        setSelectedProject(null);
      },
      (moved) => {
        if (!moved && !additive) {
          setSelected(new Set());
          setSelectedProject(null);
        }
        setInteraction(null);
      },
    );
  };

  // An agent's result in full, opened by the button at the end of its card's result; it stays until
  // closed (its X, Esc, the button again, or a press on the grid)
  const [peek, setPeek] = useState<{ id: string } | null>(null);
  const results = useContext(Results);
  /** Closing the result gives the focus back to the button that opened it */
  const closePeek = () => {
    if (peek) rootRef.current?.querySelector<HTMLElement>(`[data-session-id="${CSS.escape(peek.id)}"] .sg-peek-btn`)?.focus({ preventScroll: true });
    setPeek(null);
  };
  // Opening it gives its text the focus. Not on a redraw of the same one, as after a drag of the grid
  useEffect(() => {
    if (peek) rootRef.current?.querySelector<HTMLElement>('.sg-peek-body')?.focus({ preventScroll: true });
  }, [peek]);
  const onPeek = useCallback(
    (id: string) => {
      onSeen?.(id);
      setPeek((cur) => (cur?.id === id ? null : { id }));
    },
    [onSeen],
  );
  // Nothing to show any more (it started working or asking, or went away): the card goes
  useEffect(() => {
    if (peek && (!byId.get(peek.id) || !(results[peek.id] || peekText(byId.get(peek.id)!.hosted, Date.now())))) setPeek(null);
  }, [peek, byId, results]);

  const onKeyDown = (e: React.KeyboardEvent) => {
    // Before the rule for buttons: the focus is on one of the result's, or on the one that opened it
    if (e.key === 'Escape' && peek) {
      e.stopPropagation();
      closePeek();
      return;
    }
    // The keys of the result's text scroll it (arrows, Space, Home), not the grid
    if ((e.target as Element).closest('input, textarea, button, .sg-peek')) return;
    if (e.key === 'Escape') {
      if (selected.size || selectedProject) {
        e.stopPropagation();
        setSelected(new Set());
        setSelectedProject(null);
      }
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      setSelected(new Set(obstacles.filter((o) => !o.id.startsWith('proj:')).map((o) => o.id)));
    } else if (!e.metaKey && !e.ctrlKey && !e.altKey && e.key.toLowerCase() === 's' && selected.size) {
      // S: the selected cards become short cards, or full ones when all of them are short already
      e.preventDefault();
      const allShort = [...selected].every((id) => layout.cards[id] && isCompact(layout.cards[id]));
      pack(allShort ? 'expand' : 'compact');
    } else if (e.key === '/') {
      e.preventDefault();
      setCommandOpen(true);
    } else if (e.code === 'Space' && !e.repeat) {
      e.preventDefault();
      setSpace(true);
    }
  };

  const runCommand = (value: string) => {
    const at = value.indexOf(':');
    const kind = value.slice(0, at);
    const arg = value.slice(at + 1);
    if (kind === 'need' || kind === 'session') focusSession(arg);
    else if (kind === 'project') focusProject(arg);
    else if (kind === 'toggle') toggleProject(arg);
  };

  /* ---- render ---- */

  const frames = [...projects].flatMap(([id, p]) => {
    if (collapsed.has(id) || isAlone(id)) return [];
    const rect = unionPx(p.members.flatMap((m) => (rects[m.hosted.id] ? [rects[m.hosted.id]] : [])));
    return rect ? [{ id, name: p.name, members: p.members, rect }] : [];
  });
  const selection =
    !interaction || interaction.type === 'move'
      ? unionPx([...selected].flatMap((id) => (rects[id] ? [rects[id]] : [])))
      : null;
  const moving = interaction?.type === 'move' ? interaction.ids : null;

  return (
    <div
      ref={rootRef}
      className={`sg-grid${space ? ' space' : ''}${interaction?.type === 'pan' ? ' panning' : ''}`}
      tabIndex={-1}
      aria-label="Spatial grid of agent sessions"
      onPointerDown={onRootPointerDown}
      onKeyDown={onKeyDown}
      onKeyUp={(e) => {
        if (e.code === 'Space') setSpace(false);
      }}
      onBlur={() => setSpace(false)}
    >
      <svg className="sg-grid-bg" aria-hidden="true">
        <defs>
          <pattern
            id={patternId}
            width={GRID.PITCH_X}
            height={GRID.PITCH_Y}
            patternUnits="userSpaceOnUse"
            x={mod(GRID.PAD + pan.x, GRID.PITCH_X)}
            y={mod(GRID.TOP + pan.y, GRID.PITCH_Y)}
          >
            <rect x="0.5" y="0.5" width={GRID.CELL_W - 1} height={GRID.CELL_H - 1} rx="8" ry="8" />
          </pattern>
        </defs>
        <rect width="100%" height="100%" fill={`url(#${patternId})`} />
      </svg>

      <div className="sg-grid-world" style={{ transform: `translate(${pan.x}px, ${pan.y}px)` }}>
        {frames.map((f) => (
          <ProjectFrame
            key={f.id}
            name={f.name}
            rect={f.rect}
            selected={selectedProject === f.id || f.members.every((m) => selected.has(m.hosted.id))}
            flash={flash === `project:${f.id}`}
            dragging={!!moving && f.members.some((m) => moving.has(m.hosted.id))}
            onLabelPointerDown={(e) => {
              if (e.button !== 0) return;
              const ids = new Set(f.members.map((m) => m.hosted.id));
              startMove(e, ids, () => {
                setSelectedProject(f.id);
                setSelected(ids);
              });
            }}
            onCollapse={() => toggleProject(f.id)}
            onAdd={onNewAgent ? () => onNewAgent(f.id) : undefined}
          />
        ))}

        {selection && selected.size > 1 && (
          <SelectionBar
            rect={{ left: selection.left - 7, top: selection.top - 7, width: selection.width + 14, height: selection.height + 14 }}
            count={selected.size}
            onPointerDown={(e) => {
              if (e.button === 0) startMove(e, live.current.selected);
            }}
            onPack={pack}
            onClear={() => {
              setSelected(new Set());
              setSelectedProject(null);
            }}
          />
        )}

        <LinksLayer links={edges} routes={routes} highlighted={highlighted} leaving={leaving} />

        {interaction && 'preview' in interaction &&
          interaction.preview.map((r) => {
            const px = gridToPx(r);
            return (
              <div
                key={`ghost-${r.id}`}
                className={`sg-grid-ghost${interaction.valid ? '' : ' invalid'}`}
                style={{ width: px.width, height: px.height, transform: `translate(${px.left}px, ${px.top}px)` }}
              />
            );
          })}

        {[...projects].map(([id, p]) => {
          const tile = rects[tileId(id)];
          if (!collapsed.has(id) || !tile) return null;
          return (
            <ProjectTile
              key={`tile-${id}`}
              name={p.name}
              rect={tile}
              members={p.members}
              onAdd={onNewAgent ? () => onNewAgent(id) : undefined}
              selected={selectedProject === id}
              dimmed={!!hovered && !!related && !related.has(tileId(id))}
              dragging={!!moving?.has(tileId(id))}
              onPointerDown={(e) => {
                if (e.button !== 0) return;
                startMove(e, new Set([tileId(id)]), () => {
                  setSelectedProject(id);
                  setSelected(new Set());
                });
              }}
              onExpand={() => toggleProject(id)}
            />
          );
        })}

        {obstacles.map((o) => {
          const s = byId.get(o.id);
          const rect = rects[o.id];
          if (!s || !rect) return null;
          const sup = s.hosted.harness?.supervisor;
          const classes = [
            selected.has(o.id) ? 'selected' : '',
            hovered && related && !related.has(o.id) ? 'dimmed' : '',
            moving?.has(o.id) || (interaction?.type === 'resize' && interaction.id === o.id) ? 'dragging' : '',
            flash === o.id ? 'flash' : '',
            receiving.has(o.id) ? 'msg-in' : sending.has(o.id) ? 'msg-out' : '',
            leaving.has(o.id) ? 'closing-leaving' : '',
          ];
          return (
            <GridCard
              key={o.id}
              s={s}
              rect={rect}
              compact={isCompact(layout.cards[o.id] ?? o)}
              executors={executors.get(o.id) ?? 0}
              supervisorName={sup ? byId.get(sup)?.label ?? 'a session' : null}
              className={classes.filter(Boolean).join(' ')}
              onPointerDown={onCardPointerDown}
              onResizePointerDown={onResizePointerDown}
              onHover={(id) => setHovered((cur) => (id ?? (cur === o.id ? null : cur)))}
              onOpen={onOpen}
              onMeasure={onMeasure}
              actions={actions[o.id]?.after === turnEnd(s.hosted) ? actions[o.id].lines : undefined}
              maxRows={layout.cards[o.id]?.maxRows}
              onPeek={onPeek}
              peeking={peek?.id === o.id}
              onCloseSession={onCloseSession}
              onResize={(id) => pack(isCompact(live.current.layout.cards[id]) ? 'expand' : 'compact', new Set([id]))}
            />
          );
        })}

        {peek && !interaction && rects[peek.id] && byId.get(peek.id) && (() => {
          const r = rects[peek.id];
          // Beside the card on the side with room in the view
          const side = r.left + r.width + 12 + PEEK_WIDTH + pan.x <= view.w || r.left - 12 - PEEK_WIDTH + pan.x < 0 ? 'right' : 'left';
          return (
            <ResultPeek
              key={peek.id}
              s={byId.get(peek.id)!}
              rect={r}
              side={side}
              onClose={closePeek}
            />
          );
        })()}

        <MessagesLayer messages={flying} clock={clock} reducedMotion={reducedMotion} />
      </div>

      {interaction?.type === 'marquee' && (
        <div
          className="sg-grid-marquee"
          style={{
            left: interaction.rect.left,
            top: interaction.rect.top,
            width: interaction.rect.width,
            height: interaction.rect.height,
          }}
        />
      )}

      {commandOpen && (
        <div
          className="sg-grid-command"
          onPointerDown={stop}
          onKeyDown={(e) => {
            if (e.key !== 'Escape') return;
            e.stopPropagation();
            setCommandOpen(false);
            rootRef.current?.focus({ preventScroll: true });
          }}
        >
          <Command
            onAction={(value) => {
              setCommandOpen(false);
              rootRef.current?.focus({ preventScroll: true });
              runCommand(value);
            }}
          >
            <div className="sg-palette-input-wrap">
              <Search size={14} aria-hidden="true" />
              <CommandInput className="sg-palette-input" aria-label="Find on the grid" placeholder="Find a session or project…" autoFocus />
            </div>
            <CommandEmpty className="sg-palette-empty">No matching sessions or projects.</CommandEmpty>
            <CommandList className="sg-palette-list">
              {waiting.length > 0 && (
                <CommandGroup className="sg-palette-group-wrap">
                  <CommandGroupLabel className="sg-palette-group">Needs you</CommandGroupLabel>
                  {waiting.map((s) => (
                    <CommandItem key={s.hosted.id} value={`need:${s.hosted.id}`} label={s.label} keywords={[s.projectName, 'needs you']} className="sg-palette-item">
                      <CommandItemIcon className="sg-palette-item-icon">
                        <AgentMark profile={s.hosted.harness?.profile || s.hosted.meta.profile || ''} size={13} />
                      </CommandItemIcon>
                      <CommandItemText className="sg-palette-item-title">{s.label}</CommandItemText>
                      <span className="sg-palette-item-meta">{s.hosted.harness?.attention?.text}</span>
                    </CommandItem>
                  ))}
                </CommandGroup>
              )}
              <CommandGroup className="sg-palette-group-wrap">
                <CommandGroupLabel className="sg-palette-group">Sessions</CommandGroupLabel>
                {sessions.map((s) => (
                  <CommandItem
                    key={s.hosted.id}
                    value={`session:${s.hosted.id}`}
                    label={s.label}
                    keywords={[s.projectName, s.branch ?? '']}
                    className="sg-palette-item"
                  >
                    <CommandItemIcon className="sg-palette-item-icon">
                      <AgentMark profile={s.hosted.harness?.profile || s.hosted.meta.profile || ''} size={13} />
                    </CommandItemIcon>
                    <CommandItemText className="sg-palette-item-title">{s.label}</CommandItemText>
                    <span className="sg-palette-item-meta">{[s.projectName, s.branch].filter(Boolean).join(' · ')}</span>
                  </CommandItem>
                ))}
              </CommandGroup>
              <CommandGroup className="sg-palette-group-wrap">
                <CommandGroupLabel className="sg-palette-group">Projects</CommandGroupLabel>
                {[...projects].filter(([id]) => !isAlone(id)).map(([id, p]) => (
                  <React.Fragment key={id}>
                    <CommandItem value={`project:${id}`} label={`Go to ${p.name}`} keywords={[id]} className="sg-palette-item">
                      <CommandItemIcon className="sg-palette-item-icon">
                        <Folder size={13} />
                      </CommandItemIcon>
                      <CommandItemText className="sg-palette-item-title">{`Go to ${p.name}`}</CommandItemText>
                      <span className="sg-palette-item-meta">
                        {p.members.length} {p.members.length === 1 ? 'session' : 'sessions'}
                      </span>
                    </CommandItem>
                    <CommandItem
                      value={`toggle:${id}`}
                      label={`${collapsed.has(id) ? 'Expand' : 'Collapse'} ${p.name}`}
                      keywords={[id]}
                      className="sg-palette-item"
                    >
                      <CommandItemIcon className="sg-palette-item-icon">
                        <Folder size={13} />
                      </CommandItemIcon>
                      <CommandItemText className="sg-palette-item-title">{`${collapsed.has(id) ? 'Expand' : 'Collapse'} ${p.name}`}</CommandItemText>
                    </CommandItem>
                  </React.Fragment>
                ))}
              </CommandGroup>
            </CommandList>
          </Command>
        </div>
      )}
    </div>
  );
}
