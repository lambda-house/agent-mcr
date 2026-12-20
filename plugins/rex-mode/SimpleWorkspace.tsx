import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import {
  BarChart3,
  Brain,
  Check,
  ClipboardList,
  CornerDownRight,
  FolderPlus,
  GitBranch,
  GitCompare,
  History,
  IdCard,
  LayoutGrid,
  ListTodo,
  Moon,
  Network,
  Plug,
  PowerOff,
  Radar,
  RefreshCw,
  Search,
  Settings,
  StickyNote,
  Sun,
  Terminal,
  X,
} from 'lucide-react';
import { Button } from '@lambda-house/ui';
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
import {
  Dialog,
  DialogBackdrop,
  DialogContent,
  DialogTitle,
} from '@ui-sdk/react/dialog';
import {
  JournalProvider,
  JournalView,
  formatSessionTitle,
  refreshJournal,
  sessionKey,
  type Journal,
  type Session,
} from '@lambda-house/journal';
import {
  AgentMark,
  AppCountersList,
  ChangesPane,
  DocumentsPane,
  FEATURE,
  FeatureGate,
  NO_DRAG,
  PLATFORM,
  PanesView,
  STATE_LABEL,
  SessionProfile,
  TerminalPane,
  agentProfileLabel,
  boardPanes,
  harnessApi,
  hostedState,
  journal,
  liveSessionLabel,
  needsYou,
  notAllowed,
  pickDirectory,
  pluginRegistry,
  runningFor,
  sessionSummary,
  shortPath,
  subagentActive,
  tildePath,
  topRowProps,
  useHostedSessions,
  usePluginState,
  useStore,
  type HarnessStatus,
  type Hosted,
  type Resumable,
  type TitleBar,
} from '@agent-mcr/host';
import RexCanvas, { type CanvasWindowChrome } from './RexCanvas';
import SpatialGrid, { type GridSession } from './SpatialGrid';
import {
  SCOPED_VIEWS,
  addWindow,
  arrangeWindows,
  closeWindow,
  closeWindowsForSession,
  focusWindow,
  initialCanvas,
  pruneWindows,
  viewTitle,
  type CanvasContent,
  type CanvasSize,
  type CanvasState,
  type CanvasView,
  type CanvasWindow,
} from './canvasModel';
import './rex-mode.css';
import { flattenActiveSessions } from './projects';
import { RexHostedRow, SessionFigures, cacheClass, rowIdle, shellHealth, stateMark } from './liveRow';

const PINNED_KEY = 'agent-mcr-simple-folders';
const PLUGIN_ID = 'rex-mode';

function readPinned(): string[] {
  try {
    const raw = localStorage.getItem(PINNED_KEY);
    const parsed = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === 'string' && x.length > 0) : [];
  } catch {
    return [];
  }
}

function savePinned(folders: string[]) {
  try {
    localStorage.setItem(PINNED_KEY, JSON.stringify(folders));
  } catch {
    /* ignore storage errors */
  }
}


const CARD_W = 360;
const CARD_H = 92;
const CARD_GAP = 14;
const CARD_COLS = 3;

/** Where each closed-agent card sits: where the person dropped it, else a tidy grid below the windows. */
function cardRects(
  windows: CanvasState['windows'],
  ids: string[],
  dropped: Record<string, { x: number; y: number }>,
  heights: Record<string, number> = {},
): Array<{ id: string; x: number; y: number; w: number; h: number }> {
  const minX = windows.length ? Math.min(...windows.map((w) => w.x)) : 24;
  const startY = windows.length ? Math.max(...windows.map((w) => w.y + w.h)) + 24 : 56;
  const rects: Array<{ id: string; x: number; y: number; w: number; h: number }> = [];
  let col = 0;
  let rowY = startY;
  let rowH = 0;
  for (const id of ids) {
    const at = dropped[id];
    if (at) {
      rects.push({ id, x: at.x, y: at.y, w: CARD_W, h: heights[id] ?? CARD_H });
      continue;
    }
    if (col >= CARD_COLS) {
      col = 0;
      rowY += rowH + CARD_GAP;
      rowH = 0;
    }
    const h = heights[id] ?? CARD_H;
    rects.push({ id, x: minX + col * (CARD_W + CARD_GAP), y: rowY, w: CARD_W, h });
    rowH = Math.max(rowH, h);
    col += 1;
  }
  return rects;
}

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const isAgentProfile = (h: Hosted) => (h.harness?.profile || h.meta.profile || 'shell') !== 'shell';
const modSymbol = PLATFORM === 'macos' ? '⌘' : 'Ctrl+';

const WORKSPACE_VIEWS: { view: CanvasView; label: string; meta: string }[] = [
  { view: 'grid', label: 'Spatial Grid', meta: 'Agents by project, with their links' },
  { view: 'history', label: 'Past Sessions (Session Inspector)', meta: 'Search transcripts & resume' },
  { view: 'slack', label: 'Integrations (Slack)', meta: 'Approvals & channels' },
  { view: 'board-reports', label: 'Reports', meta: 'Board reports' },
  { view: 'board-notes', label: 'Bulletin Board (Notes)', meta: 'Shared live notes' },
  { view: 'board-work', label: 'Work', meta: 'Work-graph projects' },
  { view: 'stats', label: 'All Session Stats', meta: 'App-wide counters' },
];

const QUICK_VIEWS: CanvasView[] = [
  'grid',
  'board-reports',
  'board-work',
  'board-notes',
  'history',
  'stats',
  'slack',
];

function ViewIcon({ view, size = 13 }: { view: CanvasView; size?: number }) {
  switch (view) {
    case 'changes':
      return <GitCompare size={size} />;
    case 'documents':
      return <Brain size={size} />;
    case 'profile':
      return <IdCard size={size} />;
    case 'history':
      return <History size={size} />;
    case 'slack':
      return <Plug size={size} />;
    case 'board-reports':
      return <ClipboardList size={size} />;
    case 'board-notes':
      return <StickyNote size={size} />;
    case 'board-work':
      return <ListTodo size={size} />;
    case 'stats':
      return <BarChart3 size={size} />;
    case 'grid':
      return <LayoutGrid size={size} />;
  }
}

interface ControlItem {
  id: string;
  group: string;
  label: string;
  meta?: string;
  icon: React.ReactNode;
  run: () => void;
}

export interface SimpleWorkspaceProps {
  titleBar: TitleBar;
}

export default function SimpleWorkspace({ titleBar }: SimpleWorkspaceProps) {
  const theme = useStore((s) => s.theme);
  const setTheme = useStore((s) => s.setTheme);
  const setSettingsOpen = useStore((s) => s.setSettingsOpen);

  const [status, setStatus] = useState<HarnessStatus | null>(null);
  const live = useHostedSessions();
  const [added, setHosted] = useState<Hosted[]>([]);
  useEffect(() => {
    if (live) setHosted((prev) => (prev.some((a) => live.some((l) => l.id === a.id)) ? prev.filter((a) => !live.some((l) => l.id === a.id)) : prev));
  }, [live]);
  const hosted = useMemo(
    () => (live ? [...added.filter((a) => !live.some((l) => l.id === a.id)), ...live] : added),
    [live, added],
  );
  const hostedById = useMemo(() => new Map(hosted.map((h) => [h.id, h])), [hosted]);
  const [resumable, setResumable] = useState<Resumable[]>([]);
  const [pinned, setPinned] = useState<string[]>(readPinned);
  const [consentNeeded, setConsentNeeded] = useState(false);
  const [error, setError] = useState('');
  const [starting, setStarting] = useState(false);

  // Session figures and titles come from the shared journal index
  const journalState = useSyncExternalStore(journal.store.subscribe, journal.store.getState);

  // Canvas windows, focus and viewport live in the host so a hot swap keeps them
  const [canvas, setCanvas] = usePluginState<CanvasState>(PLUGIN_ID, 'canvas', initialCanvas);
  const canvasSizeRef = useRef<CanvasSize>({
    w: typeof window !== 'undefined' ? window.innerWidth : 1200,
    h: typeof window !== 'undefined' ? window.innerHeight : 800,
  });
  const handleCanvasSize = useCallback((size: CanvasSize) => {
    canvasSizeRef.current = size;
  }, []);

  // Control Panel (Cmd+K / Cmd+Shift+P)
  const [paletteOpen, setPaletteOpen] = useState(false);

  const [fitRequest, setFitRequest] = useState(0);
  const requestFit = useCallback(() => setFitRequest((n) => n + 1), []);

  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const refresh = useCallback(async () => {
    try {
      const s = await harnessApi.status();
      if (!mounted.current) return;
      setStatus(s);
      setConsentNeeded(false);
      setError('');
    } catch (e) {
      if (!mounted.current) return;
      if (notAllowed(e)) {
        setConsentNeeded(true);
      } else {
        setError(errText(e));
      }
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Know whether session access is on (the journal store may not have been asked yet in simple mode)
  useEffect(() => {
    if (journalState.enabled !== null) return;
    let alive = true;
    journal.host
      .access()
      .then((value) => {
        if (alive) journal.store.getState().setEnabled(!!value);
      })
      .catch(() => {
        /* not allowed / not available: no figures */
      });
    return () => {
      alive = false;
    };
  }, [journalState.enabled]);

  // Keep the index fresh for titles and figures
  useEffect(() => {
    if (!journalState.enabled) return;
    void refreshJournal(journal);
    const timer = setInterval(() => {
      if (!document.hidden) void refreshJournal(journal);
    }, 10_000);
    return () => clearInterval(timer);
  }, [journalState.enabled]);

  const indexedByKey = useMemo(() => {
    const map = new Map<string, Session>();
    for (const session of journalState.snapshot.sessions ?? []) map.set(sessionKey(session), session);
    return map;
  }, [journalState.snapshot.sessions]);

  const sessionTitles = useMemo(
    () =>
      Object.fromEntries(
        (journalState.snapshot.sessions ?? [])
          .filter((s) => !s.parentId)
          .map((s) => [s.id, formatSessionTitle(s)]),
      ),
    [journalState.snapshot.sessions],
  );

  // Load recent resumable sessions when Control Panel opens or on empty state
  const loadResumable = useCallback(() => {
    harnessApi
      .resumable()
      .then((list) => {
        if (mounted.current) setResumable(list.slice(0, 15));
      })
      .catch(() => {
        /* resumable requires session workspace access; ignore silently */
      });
  }, []);

  useEffect(() => {
    if (paletteOpen || canvas.windows.length === 0) loadResumable();
  }, [paletteOpen, canvas.windows.length, loadResumable]);

  // Drop windows whose session was forgotten
  useEffect(() => {
    if (!live) return;
    setCanvas((prev) => pruneWindows(prev, (id) => hostedById.has(id)));
  }, [live, hostedById, setCanvas]);

  // Every running session gets its own window: all of them on first mount, new ones as they appear.
  // Sessions already seen are remembered, so a window closed by hand is not reopened.
  const [seenSessions, setSeenSessions] = usePluginState<string[] | null>(PLUGIN_ID, 'canvasSeenSessions', null);
  useEffect(() => {
    if (!live) return;
    const running = hosted.filter((h) => !h.exit && !h.meta.install && isAgentProfile(h));
    const seen = new Set(seenSessions ?? []);
    const fresh = running.filter((h) => !seen.has(h.id));
    if (fresh.length === 0) return;
    const first = seenSessions === null;
    setSeenSessions([...seen, ...fresh.map((h) => h.id)]);
    setCanvas((prev) => {
      let next = prev;
      for (const h of fresh) {
        next = addWindow(next, { kind: 'session', sessionId: h.id }, canvasSizeRef.current);
      }
      if (!first) return next;
      next = arrangeWindows(next, canvasSizeRef.current);
      const top = next.windows.find((w) => w.content.kind === 'session' && w.content.sessionId === fresh[0].id);
      return top ? focusWindow(next, top.id) : next;
    });
    if (first) setFitRequest((n) => n + 1);
  }, [hosted, live, seenSessions, setSeenSessions, setCanvas]);

  const focusedWin = useMemo(() => {
    const exact = canvas.windows.find((w) => w.id === canvas.focusedId);
    if (exact) return exact;
    return [...canvas.windows].sort((a, b) => b.z - a.z)[0] ?? null;
  }, [canvas.windows, canvas.focusedId]);

  const topSessionWindow = useMemo(() => {
    let best: CanvasWindow | null = null;
    for (const w of canvas.windows) {
      if (w.content.kind !== 'session') continue;
      if (!best || w.z > best.z) best = w;
    }
    return best;
  }, [canvas.windows]);

  const focusedWindowSessionId = focusedWin
    ? focusedWin.content.kind === 'session'
      ? focusedWin.content.sessionId
      : focusedWin.content.sessionId ?? null
    : null;
  const contextSessionId =
    focusedWindowSessionId ??
    (topSessionWindow && topSessionWindow.content.kind === 'session'
      ? topSessionWindow.content.sessionId
      : null);
  const focusedSession = contextSessionId ? hostedById.get(contextSessionId) ?? null : null;

  const startable = useMemo(() => {
    const profiles = status?.profiles ?? [];
    if (profiles.length > 0) return profiles;
    return [
      { id: 'claude', label: 'Claude Code' },
      { id: 'codex', label: 'Codex' },
      { id: 'shell', label: 'Terminal' },
    ];
  }, [status]);

  const defaultCwd = useMemo(() => {
    if (focusedSession?.cwd) return focusedSession.cwd;
    if (pinned[0]) return pinned[0];
    if (hosted[0]?.cwd) return hosted[0].cwd;
    return status?.home ?? '';
  }, [focusedSession, pinned, hosted, status]);

  const openSession = useCallback(
    (id: string) => {
      setCanvas((prev) => addWindow(prev, { kind: 'session', sessionId: id }, canvasSizeRef.current));
      const h = hostedById.get(id);
      if (h && needsYou(h)) {
        void harnessApi.ack(h.id, h.harness?.attention?.since).catch(() => {});
      }
    },
    [hostedById, setCanvas],
  );

  const addFolder = useCallback((dir: string) => {
    setPinned((prev) => {
      if (prev.includes(dir)) return prev;
      const next = [dir, ...prev];
      savePinned(next);
      return next;
    });
  }, []);

  const pickAndAddFolder = useCallback(async () => {
    try {
      const dir = await pickDirectory();
      if (dir) addFolder(dir);
    } catch (e) {
      setError(errText(e));
    }
  }, [addFolder]);

  const startSession = useCallback(
    async (profile: string, cwd: string, options?: { resume?: string }) => {
      const folder = cwd || defaultCwd;
      if (!folder) {
        await pickAndAddFolder();
        return;
      }
      setStarting(true);
      setError('');
      try {
        const created = await harnessApi.spawn(profile, folder, 120, 32, options?.resume);
        if (!mounted.current) return;
        setHosted((prev) => (prev.some((x) => x.id === created.id) ? prev : [created, ...prev]));
        setCanvas((prev) =>
          addWindow(prev, { kind: 'session', sessionId: created.id }, canvasSizeRef.current),
        );
      } catch (e) {
        if (mounted.current) setError(errText(e));
      } finally {
        if (mounted.current) setStarting(false);
      }
    },
    [defaultCwd, pickAndAddFolder, setCanvas],
  );

  const openSupervisor = useCallback(async () => {
    setStarting(true);
    setError('');
    try {
      const sup = await harnessApi.supervisor(120, 32);
      if (!mounted.current) return;
      setHosted((prev) => (prev.some((x) => x.id === sup.id) ? prev : [sup, ...prev]));
      setCanvas((prev) =>
        addWindow(prev, { kind: 'session', sessionId: sup.id }, canvasSizeRef.current),
      );
    } catch (e) {
      if (mounted.current) setError(errText(e));
    } finally {
      if (mounted.current) setStarting(false);
    }
  }, [setCanvas]);

  const stopOrForgetSession = useCallback(
    async (h: Hosted) => {
      try {
        if (!h.exit) {
          await harnessApi.signal(h.id, 'HUP');
        } else {
          await harnessApi.forget(h.id, true);
          setCanvas((prev) => closeWindowsForSession(prev, h.id));
        }
        void refresh();
      } catch (e) {
        setError(errText(e));
      }
    },
    [refresh, setCanvas],
  );

  const allowBackground = useCallback(async () => {
    try {
      const ok = await harnessApi.allowBackground();
      if (ok) void refresh();
    } catch (e) {
      setError(errText(e));
    }
  }, [refresh]);

  // Tidy layout: windows are tiled into an even grid whenever one opens or closes, until the person
  // moves or resizes a window by hand; "Arrange Windows" turns it back on.
  const [tidy, setTidy] = usePluginState<boolean>(PLUGIN_ID, 'canvasTidy', true);
  const geometry = (wins: CanvasState['windows']) => wins.map((w) => `${w.x},${w.y},${w.w},${w.h}`).join('|');
  const tidyRef = useRef({ ids: canvas.windows.map((w) => w.id).join(), geo: geometry(canvas.windows) });
  useEffect(() => {
    const ids = canvas.windows.map((w) => w.id).join();
    const geo = geometry(canvas.windows);
    const last = tidyRef.current;
    if (ids !== last.ids) {
      const before = new Set(last.ids ? last.ids.split(',') : []);
      const added = canvas.windows.filter((w) => !before.has(w.id));
      // Changes / Profile / Documents open beside their own agent on purpose: leave them there
      // and keep the viewport where it is, instead of re-tiling the whole canvas over them.
      const besideAgent =
        added.length > 0 && added.every((w) => w.content.kind === 'view' && w.content.sessionId !== undefined);
      if (tidy && canvas.windows.length > 0 && !besideAgent) {
        const arranged = arrangeWindows(canvas, canvasSizeRef.current);
        tidyRef.current = { ids, geo: geometry(arranged.windows) };
        setCanvas(() => arranged);
        setFitRequest((n) => n + 1);
      } else {
        tidyRef.current = { ids, geo };
      }
    } else if (geo !== last.geo) {
      tidyRef.current = { ids, geo };
      if (tidy) setTidy(false);
    }
  }, [canvas, tidy, setTidy, setCanvas]);

  const arrangeCanvas = useCallback(() => {
    const surface = canvasSizeRef.current;
    setTidy(true);
    setCanvas((prev) => {
      const arranged = arrangeWindows(prev, surface);
      tidyRef.current = { ids: arranged.windows.map((w) => w.id).join(), geo: geometry(arranged.windows) };
      return arranged;
    });
    setFitRequest((n) => n + 1);
  }, [setCanvas, setTidy]);

  // Journal wired so resuming a past session opens directly as a canvas window
  const journalWithResume = useMemo<Journal>(
    () => ({
      store: journal.store,
      host: {
        ...journal.host,
        resume: async (s) => {
          const resumed = await harnessApi.spawn('', s.cwd, 120, 32, s.id);
          if (!mounted.current) return;
          setHosted((prev) => (prev.some((x) => x.id === resumed.id) ? prev : [resumed, ...prev]));
          setCanvas((prev) =>
            addWindow(prev, { kind: 'session', sessionId: resumed.id }, canvasSizeRef.current),
          );
        },
      },
    }),
    [setCanvas],
  );

  const activeSessions = useMemo(() => flattenActiveSessions(hosted, pinned), [hosted, pinned]);
  const flatById = useMemo(
    () => new Map(activeSessions.map((f) => [f.session.id, f])),
    [activeSessions],
  );
  const executorCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const h of hosted) {
      if (h.exit) continue;
      const supervisorId = h.harness?.supervisor;
      if (supervisorId) counts.set(supervisorId, (counts.get(supervisorId) ?? 0) + 1);
    }
    return counts;
  }, [hosted]);

  // The Spatial Grid shows every running agent, named and measured as its Live row is
  const gridSessions = useMemo<GridSession[]>(
    () =>
      activeSessions
        .filter((f) => isAgentProfile(f.session))
        .map(({ session: h, projectRoot, branchTag }) => {
          const profile = h.harness?.profile || h.meta.profile || '';
          return {
            hosted: h,
            project: projectRoot,
            projectName: shortPath(tildePath(projectRoot, status?.home ?? '')),
            branch: branchTag,
            label: liveSessionLabel(h, sessionTitles),
            indexed: h.harness?.agentSession ? indexedByKey.get(`${profile}:${h.harness.agentSession}`) : undefined,
          };
        }),
    [activeSessions, status?.home, sessionTitles, indexedByKey],
  );

  // Running agents whose window is closed stay on the canvas as compact cards
  const openSessionIds = useMemo(
    () => new Set(canvas.windows.flatMap((w) => (w.content.kind === 'session' ? [w.content.sessionId] : []))),
    [canvas.windows],
  );
  const closedAgents = useMemo(
    () => activeSessions.filter((f) => isAgentProfile(f.session) && !openSessionIds.has(f.session.id)),
    [activeSessions, openSessionIds],
  );

  // Cards live in the canvas world: where the person dropped them, else a tidy grid below the windows
  const [cardDrops, setCardDrops] = usePluginState<Record<string, { x: number; y: number }>>(PLUGIN_ID, 'canvasCardDrops', () => ({}));
  const closedIds = useMemo(() => closedAgents.map((f) => f.session.id), [closedAgents]);
  // Measured card heights keep a row's taller cards from covering the next row
  const cardEls = useRef(new Map<string, HTMLDivElement>());
  const [cardHeights, setCardHeights] = useState<Record<string, number>>({});
  useLayoutEffect(() => {
    let changed = false;
    const next: Record<string, number> = {};
    for (const id of closedIds) {
      const el = cardEls.current.get(id);
      const h = el ? Math.round(el.getBoundingClientRect().height) : 0;
      if (h > 0) {
        next[id] = h;
        if (cardHeights[id] !== h) changed = true;
      }
    }
    if (changed || Object.keys(next).length !== Object.keys(cardHeights).length) setCardHeights(next);
  });
  const cardBounds = useCallback(
    (windows: CanvasState['windows']) => cardRects(windows, closedIds, cardDrops, cardHeights),
    [closedIds, cardDrops, cardHeights],
  );
  // Changes, Profile & Usage and Memory & Documents open beside the agent they belong to: next to
  // its window, or next to its card when the window is closed.
  const openView = useCallback(
    (view: CanvasView, sessionId?: string) => {
      const scoped = SCOPED_VIEWS.includes(view) ? sessionId : undefined;
      const content: CanvasContent = { kind: 'view', view, sessionId: scoped };
      setCanvas((prev) => {
        let anchor: { x: number; y: number; w: number; h: number } | undefined;
        if (scoped) {
          anchor =
            prev.windows.find((w) => w.content.kind === 'session' && w.content.sessionId === scoped) ??
            cardBounds(prev.windows).find((r) => r.id === scoped);
        }
        return addWindow(prev, content, canvasSizeRef.current, anchor);
      });
    },
    [cardBounds, setCanvas],
  );
  const cardDrag = useRef<{ id: string; sx: number; sy: number; x: number; y: number; moved: boolean } | null>(null);
  const zoom = canvas.viewport.zoom || 1;
  const closedKey = closedIds.join();
  const lastClosedKey = useRef(closedKey);
  useEffect(() => {
    if (lastClosedKey.current === closedKey) return;
    lastClosedKey.current = closedKey;
    setFitRequest((n) => n + 1);
  }, [closedKey]);

  const waitingCount = useMemo(
    () => hosted.filter((h) => !h.meta.install && needsYou(h)).length,
    [hosted],
  );

  const focusNextWaiting = useCallback(() => {
    const waiting = hosted.filter((h) => !h.meta.install && needsYou(h));
    if (waiting.length === 0) return;
    const next = waiting.find((h) => h.id !== contextSessionId) ?? waiting[0];
    openSession(next.id);
  }, [hosted, contextSessionId, openSession]);

  const allControlItems = useMemo<ControlItem[]>(() => {
    const items: ControlItem[] = [];
    const home = status?.home ?? '';
    const active = activeSessions;
    const activeIds = new Set(active.map((entry) => entry.session.id));
    const ordered = [
      ...active,
      ...hosted
        .filter((h) => !h.meta.install && !activeIds.has(h.id))
        .map((h) => ({ session: h, branchTag: undefined as string | undefined })),
    ];

    // 1. Live sessions
    for (const { session: h, branchTag } of ordered) {
      const meta = [branchTag, shortPath(tildePath(h.cwd, home))].filter(Boolean).join(' · ');
      items.push({
        id: `session:${h.id}`,
        group: 'Sessions',
        label: liveSessionLabel(h, sessionTitles),
        meta,
        icon: <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={13} />,
        run: () => openSession(h.id),
      });
    }

    // 2. New session (installed profiles + custom agent profiles + Add folder)
    for (const p of startable) {
      items.push({
        id: `new:${p.id}`,
        group: 'New Session',
        label: `New ${p.id === 'shell' ? 'Terminal' : p.label}`,
        meta: defaultCwd ? shortPath(tildePath(defaultCwd, home)) : 'Choose folder',
        icon: <AgentMark profile={p.id} size={13} />,
        run: () => void startSession(p.id, defaultCwd),
      });
    }
    for (const ap of (status?.agentProfiles ?? []).filter((p) => startable.some((s) => s.id === p.adapter))) {
      items.push({
        id: `new-profile:${ap.id}`,
        group: 'New Session',
        label: `New ${agentProfileLabel(ap)}`,
        meta: defaultCwd ? shortPath(tildePath(defaultCwd, home)) : 'Choose folder',
        icon: <AgentMark profile={ap.adapter} size={13} />,
        run: () => void startSession(ap.id, defaultCwd),
      });
    }
    items.push({
      id: 'new:folder',
      group: 'New Session',
      label: 'Add Project Folder…',
      icon: <FolderPlus size={13} />,
      run: () => void pickAndAddFolder(),
    });

    // 3. Resume recent sessions
    for (const r of resumable.slice(0, 8)) {
      items.push({
        id: `resume:${r.id}`,
        group: 'Resume',
        label: `Resume: ${r.title || r.agent}`,
        meta: shortPath(tildePath(r.cwd, home)),
        icon: <History size={13} />,
        run: () => void startSession('', r.cwd, { resume: r.id }),
      });
    }

    // 4. Session side panels (Changes, Memory/Documents, Profile & Usage)
    if (focusedSession) {
      items.push(
        {
          id: 'panel:changes',
          group: 'Session Panels',
          label: 'Changes (Git diff)',
          meta: `${modSymbol}⇧G`,
          icon: <GitCompare size={13} />,
          run: () => openView('changes', focusedSession.id),
        },
        {
          id: 'panel:documents',
          group: 'Session Panels',
          label: 'Memory & Agent Documents',
          meta: 'CLAUDE.md, AGENTS.md, plans',
          icon: <Brain size={13} />,
          run: () => openView('documents', focusedSession.id),
        },
        {
          id: 'panel:profile',
          group: 'Session Panels',
          label: 'Profile & Usage',
          meta: 'Tokens, context, tools',
          icon: <IdCard size={13} />,
          run: () => openView('profile', focusedSession.id),
        },
      );
    }

    // 5. Full-mode workspace views
    for (const def of WORKSPACE_VIEWS) {
      items.push({
        id: `view:${def.view}`,
        group: 'Workspace Views',
        label: def.label,
        meta: def.meta,
        icon: <ViewIcon view={def.view} />,
        run: () => openView(def.view),
      });
    }
    items.push({
      id: 'view:supervisor',
      group: 'Workspace Views',
      label: 'Open Supervisor',
      meta: 'Supervise other sessions',
      icon: <Radar size={13} />,
      run: () => void openSupervisor(),
    });

    // 6. Application
    items.push(
      {
        id: 'app:settings',
        group: 'Application',
        label: 'Settings…',
        meta: `${modSymbol},`,
        icon: <Settings size={13} />,
        run: () => setSettingsOpen(true),
      },
      {
        id: 'app:arrange',
        group: 'Application',
        label: 'Arrange Windows on Canvas',
        meta: 'Tile windows',
        icon: <ListTodo size={13} />,
        run: () => arrangeCanvas(),
      },
      {
        id: 'app:fit',
        group: 'Application',
        label: 'Fit Canvas to Windows',
        meta: `${modSymbol}0`,
        icon: <Search size={13} />,
        run: () => requestFit(),
      },
      {
        id: 'app:refresh',
        group: 'Application',
        label: 'Refresh Sessions & Index',
        icon: <RefreshCw size={13} />,
        run: () => {
          void refresh();
          void refreshJournal(journal);
        },
      },
      {
        id: 'app:theme',
        group: 'Application',
        label: theme === 'dark' ? 'Switch to Light Theme' : 'Switch to Dark Theme',
        icon: theme === 'dark' ? <Sun size={13} /> : <Moon size={13} />,
        run: () => setTheme(theme === 'dark' ? 'light' : 'dark'),
      },
      {
        id: 'app:disable-plugin',
        group: 'Application',
        label: 'Disable Simple Mode (Rex) Plugin',
        meta: 'Return to Full UI',
        icon: <PowerOff size={13} />,
        run: () => pluginRegistry.setEnabled('rex-mode', false),
      },
    );

    return items;
  }, [
    hosted,
    activeSessions,
    sessionTitles,
    status,
    startable,
    defaultCwd,
    resumable,
    focusedSession,
    theme,
    openSession,
    openView,
    startSession,
    pickAndAddFolder,
    openSupervisor,
    arrangeCanvas,
    requestFit,
    refresh,
    setSettingsOpen,
    setTheme,
  ]);

  const controlGroups = useMemo(() => {
    const groups: { name: string; items: ControlItem[] }[] = [];
    for (const item of allControlItems) {
      const last = groups[groups.length - 1];
      if (last && last.name === item.group) last.items.push(item);
      else groups.push({ name: item.group, items: [item] });
    }
    return groups;
  }, [allControlItems]);

  // Rex keyboard shortcuts (capture phase + stopPropagation prevents Workbench useCommandKeys from firing underneath)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = PLATFORM === 'macos' ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
      const key = e.key.toLowerCase();

      if (e.key === 'Escape') {
        if (paletteOpen) {
          e.preventDefault();
          e.stopPropagation();
          setPaletteOpen(false);
        }
        return;
      }
      if (!mod || e.altKey) return;

      const claim = () => {
        e.preventDefault();
        e.stopPropagation();
      };

      if ((!e.shiftKey && key === 'k') || (e.shiftKey && key === 'p')) {
        claim();
        setPaletteOpen((v) => !v);
      } else if (!e.shiftKey && key === ',') {
        claim();
        setSettingsOpen(true);
      } else if (!e.shiftKey && key === 't') {
        claim();
        const firstProfile = startable[0]?.id ?? 'shell';
        void startSession(firstProfile, defaultCwd);
      } else if (!e.shiftKey && key === '0') {
        claim();
        setFitRequest((n) => n + 1);
      } else if (e.shiftKey && key === 'g' && focusedSession) {
        claim();
        openView('changes', focusedSession.id);
      } else if (!e.shiftKey && key === 'w' && focusedWin) {
        claim();
        const id = focusedWin.id;
        setCanvas((prev) => closeWindow(prev, id));
      } else if (!e.shiftKey && key >= '1' && key <= '9') {
        const win = canvas.windows[Number(key) - 1];
        if (win) {
          claim();
          setCanvas((prev) => focusWindow(prev, win.id));
        }
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [
    paletteOpen,
    setSettingsOpen,
    startable,
    startSession,
    defaultCwd,
    focusedSession,
    openView,
    focusedWin,
    canvas.windows,
    setCanvas,
  ]);

  const renderOverlayBody = (view: Exclude<CanvasView, 'changes' | 'documents' | 'profile'>) => {
    if (view === 'history') {
      return (
        <div className="session-cockpit rex-sheet-fill">
          <JournalProvider journal={journalWithResume}>
            <JournalView active={true} />
          </JournalProvider>
        </div>
      );
    }
    if (view === 'slack') {
      return (
        <div className="session-cockpit rex-sheet-fill">
          <FeatureGate id={FEATURE.slack}>
            <PanesView view="slack" />
          </FeatureGate>
        </div>
      );
    }
    if (view === 'grid') {
      return <SpatialGrid sessions={gridSessions} onOpen={openSession} />;
    }
    if (view === 'stats') {
      return (
        <div className="hs-stats rex-sheet-stats">
          <AppCountersList active={true} />
        </div>
      );
    }
    const boardPane = boardPanes.find((p) => p.type === view);
    if (boardPane) {
      return (
        <div className="session-cockpit rex-sheet-fill">
          {boardPane.render({
            leaf: null,
            pane: { type: boardPane.type, key: view },
            visible: true,
            setState: () => {},
            actions: {},
          } as unknown as Parameters<typeof boardPane.render>[0])}
        </div>
      );
    }
    return null;
  };

  const renderViewBody = (view: CanvasView, sessionId?: string): React.ReactNode => {
    if (view === 'changes' || view === 'documents' || view === 'profile') {
      const session = sessionId ? hostedById.get(sessionId) : undefined;
      if (!session) {
        return <div className="rex-window-missing">The session for this panel is no longer available.</div>;
      }
      if (view === 'changes') return <ChangesPane session={session} active={true} />;
      if (view === 'documents') return <DocumentsPane folder={session.cwd} active={true} />;
      return <SessionProfile session={session} active={true} />;
    }
    return renderOverlayBody(view);
  };

  const renderWindowBody = (win: CanvasWindow, focused: boolean): React.ReactNode => {
    if (win.content.kind === 'session') {
      const h = hostedById.get(win.content.sessionId);
      if (!h) {
        return <div className="rex-window-missing">This session is no longer running.</div>;
      }
      const label = liveSessionLabel(h, sessionTitles);
      return (
        <div className="rex-window-terminal">
          <TerminalPane
            id={h.id}
            name={label}
            active={true}
            focusOnMount={focused}
            newLineOnShiftEnter={isAgentProfile(h)}
          />
        </div>
      );
    }
    return renderViewBody(win.content.view, win.content.sessionId);
  };

  const windowChrome = (win: CanvasWindow): CanvasWindowChrome => {
    if (win.content.kind === 'session') {
      const h = hostedById.get(win.content.sessionId);
      if (!h) {
        return {
          title: 'Session',
          heading: <span className="rex-window-title-text">Session</span>,
        };
      }
      const label = liveSessionLabel(h, sessionTitles);
      const state = hostedState(h);
      const now = Date.now();
      const mark = stateMark(h, now);
      const profile = h.harness?.profile || h.meta.profile || '';
      const indexed = h.harness?.agentSession ? indexedByKey.get(`${profile}:${h.harness.agentSession}`) : undefined;
      const executors = executorCounts.get(h.id) ?? 0;
      const supervisorId = h.harness?.supervisor || '';
      const supervisorSession = supervisorId ? hostedById.get(supervisorId) : undefined;
      const supervisorName = supervisorSession ? liveSessionLabel(supervisorSession, sessionTitles) : 'a session';
      const flat = flatById.get(h.id);
      const projectName = flat ? shortPath(tildePath(flat.projectRoot, status?.home ?? '')) : '';
      return {
        title: label,
        heading: (
          <>
            {supervisorId && (
              <span
                className="hs-rel executor"
                title={`Executor of ${supervisorName}`}
                aria-label="Executor"
              >
                <CornerDownRight size={11} />
              </span>
            )}
            <AgentMark profile={profile} size={12} />
            <span className="rex-window-title-text">{label}</span>
            {executors > 0 && (
              <span
                className="hs-rel supervisor"
                title={`Supervises ${executors} executor${executors > 1 ? 's' : ''}`}
                aria-label={`Supervisor of ${executors}`}
              >
                <Network size={11} />
                {executors}
              </span>
            )}
            {projectName && (
              <span className="hs-rel subdir rex-window-tag" title={flat?.projectRoot}>
                {projectName}
              </span>
            )}
            {flat?.branchTag && (
              <span className="hs-rel subdir rex-window-tag" title={`Worktree / branch: ${flat.branchTag}`}>
                <GitBranch size={9} aria-hidden="true" />
                {flat.branchTag}
              </span>
            )}
            <span className={`hs-state ${mark.kind} rex-window-state`}>
              {mark.kind === 'done' ? (
                <Check size={10} strokeWidth={3} aria-label={STATE_LABEL[state]} />
              ) : (
                <span className={`hs-dot ${state}`} aria-label={STATE_LABEL[state]} />
              )}
              <span className="hs-state-text">{mark.label}</span>
            </span>
            {indexed && (
              <span className="rex-window-figures">
                <SessionFigures session={indexed} cache={!h.exit} />
              </span>
            )}
          </>
        ),
        actions: (
          <>
            <button
              type="button"
              className="rex-window-btn"
              aria-label={`Changes for ${label}`}
              title="Open Changes"
              onClick={(e) => {
                e.stopPropagation();
                openView('changes', h.id);
              }}
            >
              <GitCompare size={12} />
            </button>
            <button
              type="button"
              className="rex-window-btn"
              aria-label={`Documents for ${label}`}
              title="Open Memory & Documents"
              onClick={(e) => {
                e.stopPropagation();
                openView('documents', h.id);
              }}
            >
              <Brain size={12} />
            </button>
            <button
              type="button"
              className="rex-window-btn"
              aria-label={`Profile for ${label}`}
              title="Open Profile & Usage"
              onClick={(e) => {
                e.stopPropagation();
                openView('profile', h.id);
              }}
            >
              <IdCard size={12} />
            </button>
            <button
              type="button"
              className="rex-window-btn"
              aria-label={`${h.exit ? 'Forget' : 'Stop'} ${label}`}
              title={h.exit ? 'Forget session' : 'Stop session'}
              onClick={(e) => {
                e.stopPropagation();
                void stopOrForgetSession(h);
              }}
            >
              <PowerOff size={12} />
            </button>
          </>
        ),
      };
    }
    const view = win.content.view;
    const base = viewTitle(view);
    const session = win.content.sessionId ? hostedById.get(win.content.sessionId) : undefined;
    const title = session ? `${base} · ${liveSessionLabel(session, sessionTitles)}` : base;
    return {
      title,
      heading: (
        <>
          <ViewIcon view={view} size={12} />
          <span className="rex-window-title-text">{title}</span>
        </>
      ),
    };
  };

  const home = status?.home ?? '';

  const emptyState = (
    <div className="rex-empty-card">
      <div className="rex-empty-head">
        <h2>Simple Mode Canvas</h2>
        <p>
          {defaultCwd
            ? `Start an agent or terminal in ${shortPath(tildePath(defaultCwd, home))}, or open a workspace view on the canvas.`
            : 'Choose a project folder to start an agent or terminal, or open a workspace view on the canvas.'}
        </p>
      </div>

      <div className="rex-empty-actions">
        {startable.map((p) => (
          <button
            key={p.id}
            type="button"
            className="rex-launch-btn"
            disabled={starting || consentNeeded}
            onClick={() => void startSession(p.id, defaultCwd)}
          >
            <AgentMark profile={p.id} size={14} />
            <span>{p.id === 'shell' ? 'Terminal' : p.label}</span>
          </button>
        ))}
        <button type="button" className="rex-launch-btn" onClick={() => void pickAndAddFolder()}>
          <FolderPlus size={14} />
          <span>Add folder…</span>
        </button>
      </div>

      <div className="rex-empty-views">
        <span className="rex-empty-views-label">Workspace views</span>
        <div className="rex-empty-view-row">
          {QUICK_VIEWS.map((view) => (
            <button
              key={view}
              type="button"
              className="rex-view-chip"
              onClick={() => openView(view)}
            >
              <ViewIcon view={view} size={13} />
              <span>{viewTitle(view)}</span>
            </button>
          ))}
        </div>
      </div>

      <div className="rex-shortcuts">
        <span>
          <kbd>{modSymbol}K</kbd>Control panel
        </span>
        <span>
          <kbd>{modSymbol}T</kbd>New session
        </span>
        <span>
          <kbd>{modSymbol}0</kbd>Fit canvas
        </span>
        <span>
          <kbd>{modSymbol}W</kbd>Close window
        </span>
        <span>
          <kbd>{modSymbol},</kbd>Settings
        </span>
      </div>
    </div>
  );

  const cardNodes = closedAgents.length > 0 && (
    <>
      {cardBounds(canvas.windows).map((rect) => {
        const f = closedAgents.find((x) => x.session.id === rect.id);
        if (!f) return null;
        const { session: h, projectRoot, branchTag } = f;
        const now = Date.now();
        const state = hostedState(h);
        const label = liveSessionLabel(h, sessionTitles);
        const waiting = needsYou(h) || state === 'waiting';
        const projectName = shortPath(tildePath(projectRoot, status?.home ?? ''));
        const subs = (h.subagents ?? []).filter((a) => !a.finished);
        const shells = h.exit ? [] : h.shells ?? [];
        const profile = h.harness?.profile || h.meta.profile || '';
        const indexed = h.harness?.agentSession ? indexedByKey.get(`${profile}:${h.harness.agentSession}`) : undefined;
        const executors = executorCounts.get(h.id) ?? 0;
        const supervisorId = h.harness?.supervisor || '';
        const supervisorSession = supervisorId ? hostedById.get(supervisorId) : undefined;
        const supervisorName = supervisorSession ? liveSessionLabel(supervisorSession, sessionTitles) : 'a session';
        const cardClass = [
          'rex-agent-card',
          'hs-list',
          'hs-row',
          waiting ? 'is-waiting' : '',
          needsYou(h) ? 'needs-you' : '',
          rowIdle(h) ? 'idle' : '',
          cacheClass(h, indexed, now),
          executors > 0 ? 'is-supervisor' : '',
          supervisorId ? 'is-executor' : '',
        ]
          .filter(Boolean)
          .join(' ');

        return (
          <div
            key={h.id}
            ref={(el) => {
              if (el) cardEls.current.set(h.id, el);
              else cardEls.current.delete(h.id);
            }}
            className={cardClass}
            style={{ left: rect.x, top: rect.y, width: rect.w }}
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              const target = e.target as Element;
              if (target.closest('button')) return;
              e.stopPropagation();
              cardDrag.current = { id: h.id, sx: e.clientX, sy: e.clientY, x: rect.x, y: rect.y, moved: false };
              e.currentTarget.setPointerCapture?.(e.pointerId);
            }}
            onPointerMove={(e) => {
              const d = cardDrag.current;
              if (!d || d.id !== h.id) return;
              const dx = (e.clientX - d.sx) / zoom;
              const dy = (e.clientY - d.sy) / zoom;
              if (!d.moved && Math.hypot(dx, dy) * zoom < 4) return;
              d.moved = true;
              setCardDrops((prev) => ({ ...prev, [h.id]: { x: Math.round(d.x + dx), y: Math.round(d.y + dy) } }));
            }}
            onPointerUp={(e) => {
              const d = cardDrag.current;
              cardDrag.current = null;
              e.currentTarget.releasePointerCapture?.(e.pointerId);
              if (d && d.id === h.id && !d.moved) openSession(h.id);
            }}
            onPointerCancel={() => {
              cardDrag.current = null;
            }}
            role="button"
            tabIndex={0}
            aria-label={`Open ${label}`}
            title={`${STATE_LABEL[state]} · pid ${h.pid ?? '?'}\n${h.argv.join(' ')}\n${h.cwd}`}
            onKeyDown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                openSession(h.id);
              }
            }}
          >
            <div className="rex-agent-card-item">
              <RexHostedRow
                hosted={h}
                label={label}
                session={indexed}
                summary={sessionSummary(h, now)}
                before={
                  supervisorId ? (
                    <span
                      className="hs-rel executor"
                      title={`Executor of ${supervisorName}`}
                      aria-label="Executor"
                    >
                      <CornerDownRight size={11} />
                    </span>
                  ) : undefined
                }
                after={
                  executors > 0 ? (
                    <span
                      className="hs-rel supervisor"
                      title={`Supervises ${executors} executor${executors > 1 ? 's' : ''}`}
                      aria-label={`Supervisor of ${executors}`}
                    >
                      <Network size={11} />
                      {executors}
                    </span>
                  ) : undefined
                }
                under={
                  <small className="hs-under" title={projectRoot}>
                    <span className="hs-rel subdir" title={projectRoot}>
                      {projectName}
                    </span>
                  </small>
                }
              />
            </div>
            <span className="hs-actions rex-agent-card-actions">
              <button
                type="button"
                className="rex-window-btn"
                aria-label={`${h.exit ? 'Forget' : 'Stop'} ${label}`}
                title={h.exit ? 'Forget session' : 'Stop session'}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  void stopOrForgetSession(h);
                }}
              >
                <X size={12} />
              </button>
            </span>
            {branchTag && (
              <span className="rex-branch-row" title={`Worktree / branch: ${branchTag}`}>
                <GitBranch size={10} aria-hidden="true" />
                <span className="rex-branch-tag">{branchTag}</span>
              </span>
            )}
            {shells.length > 0 && (
              <ul className="hs-subs hs-shells" aria-label={`Running shells of ${label}`}>
                {shells.map((sh) => {
                  const health = shellHealth(sh, now);
                  const quiet = health === 'quiet' ? runningFor(sh.quietSince ?? now, now) : '';
                  const why =
                    health === 'stopped'
                      ? 'Suspended: it is not running until it is continued.'
                      : health === 'quiet'
                        ? `No processor use for ${quiet}: it may be waiting (the network, a lock, a sleep) or stuck.`
                        : 'Using the processor: alive.';
                  return (
                    <li
                      key={sh.pid}
                      className={health}
                      title={`${sh.command}\npid ${sh.pid} · running for ${runningFor(sh.started, now)}${sh.cpu !== undefined ? ` · ${sh.cpu < 10 ? sh.cpu.toFixed(1) : Math.round(sh.cpu)}s of processor time` : ''}\n${why}`}
                    >
                      <Terminal size={11} aria-label={`${health} shell`} />
                      <span className="hs-item-text">
                        <strong>{sh.command}</strong>
                      </span>
                      <small>
                        {health === 'stopped' ? 'stopped · ' : quiet ? `quiet ${quiet} · ` : ''}
                        {runningFor(sh.started, now)}
                      </small>
                    </li>
                  );
                })}
              </ul>
            )}
            {subs.length > 0 && (
              <ul className="hs-subs" aria-label={`Subagents of ${label}`}>
                {subs.map((a) => {
                  const liveSub = subagentActive(a, now);
                  return (
                    <li
                      key={a.id}
                      className={liveSub ? 'active' : ''}
                      title={[a.agentType, a.model, liveSub ? 'active' : 'quiet', `started ${runningFor(a.started, now)} ago`]
                        .filter(Boolean)
                        .join(' · ')}
                    >
                      <span
                        className={`hs-dot ${liveSub ? 'working' : ''}`}
                        aria-label={liveSub ? 'active' : 'quiet'}
                      />
                      <span className="hs-item-text">
                        <strong>{a.description || `Subagent ${a.id.slice(0, 8)}`}</strong>
                      </span>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        );
      })}
    </>
  );

  return (
    <div className="rex-shell" data-ui-mode="simple">
      <RexCanvas
        state={canvas}
        onState={setCanvas}
        chrome={windowChrome}
        renderBody={renderWindowBody}
        empty={closedAgents.length > 0 ? undefined : emptyState}
        fitRequest={fitRequest}
        extras={cardNodes || undefined}
        extrasBounds={cardBounds}
        onSize={handleCanvasSize}
      />

      {/* Top bar: floating over the full-window canvas */}
      <header className="rex-topbar" {...topRowProps(titleBar)}>
        <div className="rex-topbar-spacer" />
        {waitingCount > 0 && (
          <button
            type="button"
            className="rex-attention-btn"
            aria-label="Focus next waiting session"
            title="Focus next waiting session"
            {...NO_DRAG}
            onClick={focusNextWaiting}
          >
            <span className="rex-dot waiting" />
            <span>{waitingCount} need you</span>
          </button>
        )}
        <div className="rex-topbar-tools" {...NO_DRAG}>
          <button
            type="button"
            className="rex-icon-btn"
            aria-label="Control panel"
            title={`Control panel (${modSymbol}K)`}
            onClick={() => {
              setPaletteOpen(true);
            }}
          >
            <Search size={14} />
          </button>
          <button
            type="button"
            className="rex-icon-btn"
            aria-label="Settings"
            title={`Settings (${modSymbol},)`}
            onClick={() => setSettingsOpen(true)}
          >
            <Settings size={14} />
          </button>
        </div>
      </header>

      {(error || consentNeeded) && (
        <div className="rex-notices">
          {error && (
            <div className="rex-error" role="alert">
              {error}
            </div>
          )}
          {consentNeeded && (
            <div className="rex-consent">
              <strong>Background service required</strong>
              <span>Allow Agent MCR's background runner to host persistent terminal and agent sessions.</span>
              <Button variant="primary" size="sm" onClick={() => void allowBackground()}>
                Allow background service
              </Button>
            </div>
          )}
        </div>
      )}

      {/* Control Panel (Cmd+K / Cmd+Shift+P) */}
      <Dialog open={paletteOpen} onOpenChange={setPaletteOpen}>
        <DialogBackdrop className="rex-palette-backdrop" />
        <DialogContent className="rex-palette">
          <DialogTitle className="rex-sr-only">Control panel</DialogTitle>
          <Command
            onAction={(value) => {
              const chosen = allControlItems.find((item) => item.id === value);
              setPaletteOpen(false);
              chosen?.run();
            }}
          >
            <div className="rex-palette-input-wrap">
              <Search size={15} aria-hidden="true" />
              <CommandInput
                className="rex-palette-input"
                aria-label="Search control panel"
                placeholder="Search sessions, views, panels, or commands…"
              />
            </div>
            <CommandEmpty className="rex-palette-empty">
              No matching sessions, views, or commands.
            </CommandEmpty>
            <CommandList className="rex-palette-list">
              {controlGroups.map((group) => (
                <CommandGroup key={group.name} className="rex-palette-group-wrap">
                  <CommandGroupLabel className="rex-palette-group">{group.name}</CommandGroupLabel>
                  {group.items.map((item) => (
                    <CommandItem
                      key={item.id}
                      value={item.id}
                      label={item.label}
                      keywords={item.meta ? [item.group, item.meta] : [item.group]}
                      className="rex-palette-item"
                    >
                      <CommandItemIcon className="rex-palette-item-icon">{item.icon}</CommandItemIcon>
                      <CommandItemText className="rex-palette-item-title">{item.label}</CommandItemText>
                      {item.meta && <span className="rex-palette-item-meta">{item.meta}</span>}
                    </CommandItem>
                  ))}
                </CommandGroup>
              ))}
            </CommandList>
          </Command>
        </DialogContent>
      </Dialog>
    </div>
  );
}
