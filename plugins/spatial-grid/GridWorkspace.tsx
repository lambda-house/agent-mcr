import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import {
  BarChart3,
  Brain,
  Check,
  ClipboardList,
  CornerDownRight,
  Folder,
  FolderPlus,
  GitBranch,
  GitCompare,
  History,
  IdCard,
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
  X,
  Sun,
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
  SessionProfile,
  TerminalPane,
  agentProfileLabel,
  boardPanes,
  harnessApi,
  journal,
  liveSessionLabel,
  needsYou,
  notAllowed,
  pickDirectory,
  pluginRegistry,
  shortPath,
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
import GridCanvas, { WindowBoundary, type CanvasWindowChrome } from './GridCanvas';
import EmptyGrid from './EmptyGrid';
import SpatialGrid, { type GridSession } from './SpatialGrid';
import {
  SCOPED_VIEWS,
  addWindow,
  arrangeWindows,
  beginClose,
  closeWindow,
  closeWindowsForSession,
  finishClose,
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
import { Toaster, toast } from 'sonner';
import { isHidden, useCloseSessions } from './closing';
import { aloneKey } from './gridModel';
import { Results, useResults } from './result';
import { flattenActiveSessions, usablePast } from './projects';
import { HeaderFigures, asksOperator, canMarkSeen, sessionMetrics } from './liveRow';
import { StateBadge } from './gridParts';

const PINNED_KEY = 'spatial-grid.pinned-folders';
const PLUGIN_ID = 'spatial-grid';
/** How long a window's closing transition runs before it is removed (matches spatial-grid.css) */
const WINDOW_CLOSE_MS = 120;
/** The agent panel's grow from its card and shrink back to it (matches spatial-grid.css) */
const EXPAND_ENTER_MS = 200;
const EXPAND_LEAVE_MS = 160;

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


const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** Where a card stands on the grid: in its project, but the Supervisor's alone (its folder is the app's own) */
const gridProject = (h: Hosted, root: string) => (h.meta.role === 'supervisor' ? aloneKey(h.id) : root);
const isAgentProfile = (h: Hosted) => (h.harness?.profile || h.meta.profile || 'shell') !== 'shell';
const modSymbol = PLATFORM === 'macos' ? '⌘' : 'Ctrl+';

const WORKSPACE_VIEWS: { view: CanvasView; label: string; meta: string }[] = [
  { view: 'history', label: 'Past Sessions (Session Inspector)', meta: 'Search transcripts & resume' },
  { view: 'slack', label: 'Integrations (Slack)', meta: 'Approvals & channels' },
  { view: 'board-reports', label: 'Reports', meta: 'Board reports' },
  { view: 'board-notes', label: 'Bulletin Board (Notes)', meta: 'Shared live notes' },
  { view: 'board-work', label: 'Work', meta: 'Work-graph projects' },
  { view: 'stats', label: 'All Session Stats', meta: 'App-wide counters' },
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

export interface GridWorkspaceProps {
  titleBar: TitleBar;
}

export default function GridWorkspace({ titleBar }: GridWorkspaceProps) {
  const theme = useStore((s) => s.theme);
  const setTheme = useStore((s) => s.setTheme);
  const settingsOpen = useStore((s) => s.settingsOpen);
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
  // null until the first read answers
  const [resumableRead, setResumable] = useState<Resumable[] | null>(null);
  const resumable = useMemo(() => resumableRead ?? [], [resumableRead]);
  const [pinned, setPinned] = useState<string[]>(readPinned);
  const [consentNeeded, setConsentNeeded] = useState(false);
  // Once asked for, the empty screen stays after the answer instead of waiting for the first list
  const [consentAsked, setConsentAsked] = useState(false);
  // The first status call answered or failed. `error` cannot tell: the next start clears it
  const [statusAsked, setStatusAsked] = useState(false);
  const [error, setError] = useState('');
  const [starting, setStarting] = useState(false);
  // The folder chosen on the empty screen; the next start takes it, then the usual one shows again
  const [startFolder, setStartFolder] = useState<string | null>(null);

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
  // A new agent's second step in the Control Panel: the folder for a chosen profile, or the profile
  // for a chosen folder (a group's + Agent). Nothing starts in a folder the person did not see.
  const [newStep, setNewStep] = useState<{ profile: string; label: string } | { folder: string } | null>(null);
  // Every way of closing it forgets the step, or the next ⌘K would open in the middle of one
  const closePalette = useCallback(() => {
    setPaletteOpen(false);
    setNewStep(null);
  }, []);

  const [fitRequest, setFitRequest] = useState(0);
  const requestFit = useCallback(() => setFitRequest((n) => n + 1), []);

  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  // What the last read of the status said, if it failed: a read that works again clears that and
  // not what an action said, which stays until the next action
  const statusError = useRef('');
  const showStatusError = useCallback((text: string) => {
    const before = statusError.current;
    statusError.current = text;
    setError((shown) => (shown && shown !== before ? shown : text));
  }, []);

  const refresh = useCallback(async () => {
    try {
      const s = await harnessApi.status();
      if (!mounted.current) return;
      setStatus(s);
      setStatusAsked(true);
      setConsentNeeded(false);
      showStatusError('');
    } catch (e) {
      if (!mounted.current) return;
      setStatusAsked(true);
      if (notAllowed(e)) {
        setConsentNeeded(true);
        setConsentAsked(true);
      } else {
        showStatusError(errText(e));
      }
    }
  }, [showStatusError]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Know whether session access is on (the journal store may not have been asked yet in Spatial Grid Mode)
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
        // resumable requires session workspace access; without it there is nothing to offer
        if (mounted.current) setResumable((prev) => prev ?? []);
      });
  }, []);

  // Drop windows whose session was forgotten
  useEffect(() => {
    if (!live) return;
    setCanvas((prev) => pruneWindows(prev, (id) => hostedById.has(id)));
  }, [live, hostedById, setCanvas]);

  const focusedWin = useMemo(() => {
    const exact = canvas.windows.find((w) => w.id === canvas.focusedId && !w.closing);
    if (exact) return exact;
    return [...canvas.windows].filter((w) => !w.closing).sort((a, b) => b.z - a.z)[0] ?? null;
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

  // The agents the login shell finds, as Live asks for them: null until it answers, undefined when it
  // cannot tell. Asked again when Settings closes, where an agent may have been installed.
  const [foundAgents, setFoundAgents] = useState<string[] | null | undefined>(null);
  useEffect(() => {
    if (settingsOpen) return;
    let alive = true;
    Promise.resolve()
      .then(() => harnessApi.installedAgents())
      .catch(() => undefined)
      .then((ids) => {
        if (alive) setFoundAgents(ids ?? undefined);
      });
    return () => {
      alive = false;
    };
  }, [settingsOpen]);
  const lookingForAgents = foundAgents === null || !statusAsked;

  // The installed agents and the terminal; every one while it is not known which are installed.
  // `status.profiles` alone is every agent this build knows.
  const startable = useMemo(() => {
    const profiles = status?.profiles?.length
      ? status.profiles
      : [
          { id: 'claude', label: 'Claude Code' },
          { id: 'codex', label: 'Codex' },
          { id: 'shell', label: 'Terminal' },
        ];
    // An agent before a terminal program (Pi), as in Live
    const terminal = (id: string) => Number(status?.agents?.find((a) => a.id === id)?.kind === 'terminal');
    return profiles
      .filter((p) => p.id === 'shell' || !foundAgents || foundAgents.includes(p.id))
      .sort((a, b) => terminal(a.id) - terminal(b.id));
  }, [status, foundAgents]);

  // A session opened from the grid grows out of its card into a large panel centred over the grid, as
  // in the Spatial Grid design; Esc (outside the terminal), the backdrop or Close shrink it back.
  const shellRef = useRef<HTMLDivElement>(null);
  // Which agent is open, how it moves and from where are one state, set in one update: as separate
  // stores (the id in the host's, the phase in React's) a click could paint one frame of the full
  // panel before it jumped to its card and grew, a blink. The host keeps the id for a hot swap.
  const [storedExpanded, setStoredExpanded] = usePluginState<string | null>(PLUGIN_ID, 'expandedSession', null);
  type ExpandFrom = { x: number; y: number; w: number; h: number } | null;
  const [expand, setExpand] = useState<{ id: string | null; phase: 'enter' | 'open' | 'leave'; from: ExpandFrom }>(() => ({
    id: storedExpanded,
    phase: 'open',
    from: null,
  }));
  const expandedId = expand.id;
  const expandPhase = expand.phase;
  const expandFrom = expand.from;
  const setExpandedId = useCallback((id: string | null) => setExpand((e) => (e.id === id ? e : { ...e, id })), []);
  const setExpandPhase = useCallback((phase: 'enter' | 'open' | 'leave') => setExpand((e) => (e.phase === phase ? e : { ...e, phase })), []);
  useEffect(() => setStoredExpanded(expand.id), [expand.id, setStoredExpanded]);

  // The agent the person works with: the one in the panel, else that of the focused window
  const focusedSessionId = expandedId ?? contextSessionId;
  const focusedSession = focusedSessionId ? hostedById.get(focusedSessionId) ?? null : null;
  const defaultCwd = useMemo(() => {
    if (focusedSession?.cwd) return focusedSession.cwd;
    if (pinned[0]) return pinned[0];
    if (hosted[0]?.cwd) return hosted[0].cwd;
    return status?.home ?? '';
  }, [focusedSession, pinned, hosted, status]);

  // The panel keeps its final size from the first frame (the terminal inside fits once, never per
  // frame); only a transform takes it from the card's rect and back (FLIP), its content moving with it.
  // `enter` and `leave` are the moving phases.
  const panelRef = useRef<HTMLDivElement>(null);
  // A view shown beside the terminal in the panel, for the agent it was opened on
  const [expandSide, setExpandSide] = useState<{ id: string; view: CanvasView } | null>(null);
  const cardRect = (id: string) => {
    const shell = shellRef.current;
    const card = shell?.querySelector(`.sg-grid-card[data-session-id="${CSS.escape(id)}"]`);
    if (!shell || !card) return null;
    const s = shell.getBoundingClientRect();
    const c = card.getBoundingClientRect();
    // A card scrolled out of view (or inside a collapsed project, so not drawn) gives no rect: the
    // panel then opens and closes in place instead of flying in from outside the window
    const outside = c.right <= s.left || c.left >= s.right || c.bottom <= s.top || c.top >= s.bottom;
    if (s.width && s.height && outside) return null;
    return { x: c.left - s.left, y: c.top - s.top, w: c.width, h: c.height };
  };
  const reducedMotion = () => typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

  const closeTimers = useRef(new Map<string, ReturnType<typeof setTimeout>>());
  /** Closing a window, from any path: a short transition out, then the grid has the focus again. */
  const closeWin = useCallback(
    (id: string) => {
      if (reducedMotion()) {
        setCanvas((prev) => closeWindow(prev, id));
      } else {
        setCanvas((prev) => beginClose(prev, id));
        // Closed, opened again and closed: the first close's timer must not end the second transition
        clearTimeout(closeTimers.current.get(id));
        const timer = setTimeout(() => {
          closeTimers.current.delete(id);
          setCanvas((prev) => finishClose(prev, id));
        }, WINDOW_CLOSE_MS);
        closeTimers.current.set(id, timer);
      }
      requestAnimationFrame(() =>
        shellRef.current?.querySelector<HTMLElement>('.sg-canvas-base .sg-grid')?.focus({ preventScroll: true }),
      );
    },
    [setCanvas],
  );

  const expandSession = useCallback(
    (id: string) => {
      // A session that already has a window is brought forward there: one terminal view per session
      const win = canvas.windows.find((w) => w.content.kind === 'session' && w.content.sessionId === id);
      if (win) {
        setCanvas((prev) => focusWindow(prev, win.id));
      } else if (expandedId === id) {
        // Opened again while it shrinks: it turns back from where it is
        setExpandPhase('open');
      } else {
        const from = reducedMotion() ? null : cardRect(id);
        setExpand({ id, phase: from ? 'enter' : 'open', from });
      }
      // Opening is not answering: only a mark that asks nothing (a notification) is taken as seen
      // here. A prompt or a needs_human ask stays until it is answered or the agent moves on.
      const h = hostedById.get(id);
      if (h && needsYou(h) && !asksOperator(h)) {
        void harnessApi.ack(h.id, h.harness?.attention?.since).catch(() => {});
      }
    },
    [canvas.windows, expandedId, hostedById, setCanvas, setExpandedId],
  );

  const collapseSession = useCallback(
    (animate = true) => {
      if (!expandedId) return;
      if (!animate || reducedMotion()) {
        setExpand({ id: null, phase: 'open', from: null });
        return;
      }
      // Back to where its card is now (the grid may have been panned meanwhile)
      setExpand({ id: expandedId, phase: 'leave', from: cardRect(expandedId) });
    },
    [expandedId, setExpandedId],
  );

  // Drives the panel's transform for the moving phases; the layout size never changes
  useLayoutEffect(() => {
    const el = panelRef.current;
    if (!el) return;
    const toCard = (r: { x: number; y: number; w: number; h: number }) =>
      el.offsetWidth && el.offsetHeight && r.w && r.h
        ? `translate(${r.x - el.offsetLeft}px, ${r.y - el.offsetTop}px) scale(${r.w / el.offsetWidth}, ${r.h / el.offsetHeight})`
        : 'scale(0.96)';
    if (expandPhase === 'enter') {
      if (!expandFrom) {
        setExpandPhase('open');
        return;
      }
      el.style.transition = 'none';
      // Opaque from its first frame: it starts as the card, covering it. Starting half transparent
      // let the card show through the growing panel, which read as the card flashing on top of it
      el.style.transform = toCard(expandFrom);
      void el.offsetWidth; // the start frame is laid out before the transition begins
      el.style.transition = '';
      el.style.transform = '';
      const timer = setTimeout(() => setExpandPhase('open'), EXPAND_ENTER_MS);
      return () => clearTimeout(timer);
    }
    if (expandPhase === 'leave') {
      el.style.transform = expandFrom ? toCard(expandFrom) : 'scale(0.96)';
      // Only the panel goes: its phase stays `leave` until the next open sets it. Setting it back to
      // `open` here could render one frame of the full panel before it unmounts (the id lives in the
      // host's store, the phase in React state), which showed as a blink on close
      const timer = setTimeout(() => setExpandedId(null), EXPAND_LEAVE_MS);
      return () => clearTimeout(timer);
    }
    el.style.transform = '';
  }, [expandPhase, expandFrom, expandedId, setExpandedId]);
  const collapseRef = useRef(collapseSession);
  collapseRef.current = collapseSession;

  // Drop the panel when its session is gone
  useEffect(() => {
    if (expandedId && live && !hostedById.has(expandedId)) setExpandedId(null);
  }, [expandedId, live, hostedById, setExpandedId]);

  const addFolder = useCallback((dir: string) => {
    setPinned((prev) => {
      if (prev.includes(dir)) return prev;
      const next = [dir, ...prev];
      savePinned(next);
      return next;
    });
  }, []);

  const pickAndAddFolder = useCallback(async () => {
    setError('');
    try {
      const dir = await pickDirectory();
      if (dir) {
        addFolder(dir);
        setStartFolder(dir);
      }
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
        setStartFolder(null);
        // It opens as its card does: the panel over the grid, where its card appears
        expandSession(created.id);
      } catch (e) {
        if (mounted.current) setError(errText(e));
      } finally {
        if (mounted.current) setStarting(false);
      }
    },
    [defaultCwd, pickAndAddFolder, expandSession],
  );

  const keepRef = useRef<(id: string) => void>(() => {});
  const openSupervisor = useCallback(async () => {
    setStarting(true);
    setError('');
    try {
      const sup = await harnessApi.supervisor(120, 32);
      if (!mounted.current) return;
      setHosted((prev) => (prev.some((x) => x.id === sup.id) ? prev : [sup, ...prev]));
      // The one that runs is given, also while its close can be undone
      keepRef.current(sup.id);
      // It opens as its card does: the panel over the grid, where its card appears
      expandSession(sup.id);
    } catch (e) {
      if (mounted.current) setError(errText(e));
    } finally {
      if (mounted.current) setStarting(false);
    }
  }, [expandSession]);

  const openIds = [
    ...(expandedId ? [expandedId] : []),
    ...canvas.windows.flatMap((w) => (w.content.kind === 'session' ? [w.content.sessionId] : [])),
  ];
  const { results, see } = useResults(hosted, openIds);
  const closeSessions = useCloseSessions(hostedById, {
    executorsOf: (id) => hosted.filter((h) => !h.exit && h.harness?.supervisor === id).length,
    refresh: () => void refresh(),
    onClosed: (id, kept) => {
      setCanvas((prev) => closeWindowsForSession(prev, id));
      if (kept) toast(kept, { duration: 12_000 });
    },
  });
  const { closing } = closeSessions;
  keepRef.current = closeSessions.keep;
  // Off the grid while their close can be undone, or is under way
  const hidden = useMemo(() => new Set(Object.keys(closing).filter((id) => isHidden(closing[id]))), [closing]);
  const leaving = useMemo(() => new Set(Object.keys(closing).filter((id) => closing[id].step === 'leaving')), [closing]);
  const shownHosted = useMemo(() => hosted.filter((h) => !hidden.has(h.id)), [hosted, hidden]);
  // From a card, the panel, a window or the Control Panel: what covers the card goes with it, and
  // comes back with an undo
  const closeSession = (id: string) => {
    const h = hostedById.get(id);
    if (!h || hidden.has(id) || leaving.has(id)) return;
    setError('');
    const covering = canvas.windows.filter((w) => !w.closing && w.content.sessionId === id);
    const focusedId = canvas.focusedId;
    const panel = expandedId === id;
    if (panel) collapseSession(false);
    setCanvas((prev) => closeWindowsForSession(prev, id));
    closeSessions.close(h, liveSessionLabel(h, sessionTitles), () => {
      setCanvas((prev) => {
        const back = covering.filter((w) => !prev.windows.some((x) => x.id === w.id));
        if (!back.length) return prev;
        return {
          ...prev,
          windows: [...prev.windows, ...back],
          focusedId: back.some((w) => w.id === focusedId) ? focusedId : prev.focusedId,
        };
      });
      if (!panel) return;
      // Also into the host's store: an undo by unmounting has no later render to write it
      setStoredExpanded(id);
      setExpand((e) => (e.id ? e : { id, phase: 'open', from: null }));
    });
  };
  const closeRef = useRef(closeSession);
  closeRef.current = closeSession;

  const allowBackground = useCallback(async () => {
    setError('');
    try {
      const ok = await harnessApi.allowBackground();
      if (ok) void refresh();
    } catch (e) {
      setError(errText(e));
    }
  }, [refresh]);

  // Tidy layout: windows are tiled into an even grid whenever one opens or closes, until the person
  // moves or resizes a window by hand; "Arrange Windows" turns it back on.
  // Off at first: the grid is the base, so one opened window should not be tiled over all of it
  const [tidy, setTidy] = usePluginState<boolean>(PLUGIN_ID, 'canvasTidyOverGrid', false);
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
          // It opens as its card does: the panel over the grid, where its card appears
          expandSession(resumed.id);
        },
      },
    }),
    [expandSession],
  );

  // Sorted into projects with the hidden ones, so nothing else changes its project meanwhile
  const allActive = useMemo(
    () => flattenActiveSessions(hosted, pinned, new Set(Object.keys(closing))),
    [hosted, pinned, closing],
  );
  const activeSessions = useMemo(() => allActive.filter((f) => !hidden.has(f.session.id)), [allActive, hidden]);
  const held = useMemo(
    () => allActive.filter((f) => hidden.has(f.session.id)).map((f) => ({ id: f.session.id, project: gridProject(f.session, f.projectRoot) })),
    [allActive, hidden],
  );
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

  // The Spatial Grid shows every running agent and terminal, named and measured as its Live row is
  const gridSessions = useMemo<GridSession[]>(
    () =>
      activeSessions.map(({ session: h, projectRoot, branchTag }) => {
          const profile = h.harness?.profile || h.meta.profile || '';
          return {
            hosted: h,
            project: gridProject(h, projectRoot),
            projectName: shortPath(tildePath(projectRoot, status?.home ?? '')),
            branch: branchTag,
            label: liveSessionLabel(h, sessionTitles),
            indexed: h.harness?.agentSession ? indexedByKey.get(`${profile}:${h.harness.agentSession}`) : undefined,
          };
        }),
    [activeSessions, status?.home, sessionTitles, indexedByKey],
  );
  const noCards = gridSessions.length === 0;

  // Read again when the service is allowed and when the last agent ends: the empty screen starts
  // from what ran last
  useEffect(() => {
    if (paletteOpen || noCards || canvas.windows.length === 0) loadResumable();
  }, [paletteOpen, noCards, consentNeeded, canvas.windows.length, loadResumable]);

  // Changes, Profile & Usage and Memory & Documents open beside the agent's window when it is open
  const openView = useCallback(
    (view: CanvasView, sessionId?: string) => {
      const scoped = SCOPED_VIEWS.includes(view) ? sessionId : undefined;
      if (scoped && scoped === expandedId) {
        // Its agent is in the panel: a window would open behind it
        setExpandSide({ id: scoped, view });
        return;
      }
      const content: CanvasContent = { kind: 'view', view, sessionId: scoped };
      setCanvas((prev) => {
        const anchor = scoped
          ? prev.windows.find((w) => w.content.kind === 'session' && w.content.sessionId === scoped)
          : undefined;
        return addWindow(prev, content, canvasSizeRef.current, anchor);
      });
    },
    [expandedId, setCanvas],
  );
  const waitingCount = useMemo(
    () => shownHosted.filter((h) => !h.meta.install && asksOperator(h)).length,
    [shownHosted],
  );

  // "need you" opens the next asking agent the way its grid card does: the panel over the grid
  const focusNextWaiting = useCallback(() => {
    const waiting = shownHosted.filter((h) => !h.meta.install && asksOperator(h));
    if (waiting.length === 0) return;
    const current = expandedId ?? contextSessionId;
    // The one after it, round to the first: with three, each has its turn
    const next = waiting[(waiting.findIndex((h) => h.id === current) + 1) % waiting.length];
    expandSession(next.id);
  }, [shownHosted, expandedId, contextSessionId, expandSession]);

  const allControlItems = useMemo<ControlItem[]>(() => {
    const items: ControlItem[] = [];
    const home = status?.home ?? '';
    const active = activeSessions;
    const activeIds = new Set(active.map((entry) => entry.session.id));
    const ordered = [
      ...active,
      ...shownHosted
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
        // The same open as its grid card and "need you": the panel over the grid, never a window
        run: () => expandSession(h.id),
      });
    }

    // 2. New session (installed profiles + custom agent profiles + Add folder)
    for (const p of startable) {
      items.push({
        id: `new:${p.id}`,
        group: 'New Session',
        label: `New ${p.id === 'shell' ? 'Terminal' : p.label}`,
        meta: 'Choose folder…',
        icon: <AgentMark profile={p.id} size={13} />,
        run: () => {
          setNewStep({ profile: p.id, label: p.id === 'shell' ? 'Terminal' : p.label });
          setPaletteOpen(true);
        },
      });
    }
    for (const ap of (status?.agentProfiles ?? []).filter((p) => startable.some((s) => s.id === p.adapter))) {
      items.push({
        id: `new-profile:${ap.id}`,
        group: 'New Session',
        label: `New ${agentProfileLabel(ap)}`,
        meta: 'Choose folder…',
        icon: <AgentMark profile={ap.adapter} size={13} />,
        run: () => {
          setNewStep({ profile: ap.id, label: agentProfileLabel(ap) });
          setPaletteOpen(true);
        },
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
    for (const r of resumable.filter(usablePast).slice(0, 8)) {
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

    // 6. Open windows, to close from here
    const label = (id: string) => {
      const h = hostedById.get(id);
      return h ? liveSessionLabel(h, sessionTitles) : 'Session';
    };
    const titleOf = (w: CanvasWindow) =>
      w.content.kind === 'session'
        ? label(w.content.sessionId)
        : w.content.sessionId
          ? `${viewTitle(w.content.view)} · ${label(w.content.sessionId)}`
          : viewTitle(w.content.view);
    const open = canvas.windows.filter((w) => !w.closing);
    for (const w of open) {
      items.push({
        id: `close:${w.id}`,
        group: 'Windows',
        label: `Close ${titleOf(w)}`,
        icon: <X size={13} />,
        run: () => closeWin(w.id),
      });
    }
    if (open.length > 1) {
      items.push({
        id: 'close:all',
        group: 'Windows',
        label: 'Close All Windows',
        icon: <X size={13} />,
        run: () => open.forEach((w) => closeWin(w.id)),
      });
    }

    for (const { session: h } of active) {
      items.push({
        id: `end:${h.id}`,
        group: 'Close Session',
        label: `Close session ${liveSessionLabel(h, sessionTitles)}`,
        icon: <PowerOff size={13} />,
        run: () => closeRef.current(h.id),
      });
    }

    // 7. Application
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
        label: 'Turn off Spatial Grid Mode',
        meta: 'Return to the full workspace',
        icon: <PowerOff size={13} />,
        run: () => pluginRegistry.setEnabled('spatial-grid', false),
      },
    );

    return items;
  }, [
    canvas.windows,
    closeWin,
    hostedById,
    shownHosted,
    activeSessions,
    sessionTitles,
    status,
    startable,
    defaultCwd,
    resumable,
    focusedSession,
    theme,
    expandSession,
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

  // The folders a new agent may start in: the likely one first (the open or focused agent's, else a
  // pinned folder), then pinned folders, the running agents' projects and recent ones
  const folderChoices = useMemo(() => {
    const all = [
      defaultCwd,
      ...pinned,
      ...activeSessions.map((a) => a.projectRoot),
      ...resumable.filter(usablePast).map((r) => r.cwd),
    ].filter(Boolean);
    return [...new Set(all)].slice(0, 12);
  }, [defaultCwd, pinned, activeSessions, resumable]);

  const stepItems = useMemo<ControlItem[] | null>(() => {
    if (!newStep) return null;
    const home = status?.home ?? '';
    const back: ControlItem = {
      id: 'step:back',
      group: 'Back',
      label: 'Back to Control Panel',
      icon: <CornerDownRight size={13} style={{ transform: 'scaleX(-1)' }} />,
      run: () => {
        setNewStep(null);
        setPaletteOpen(true);
      },
    };
    if ('profile' in newStep) {
      const group = `Start ${newStep.label} in`;
      return [
        ...folderChoices.map((folder) => ({
          id: `step:folder:${folder}`,
          group,
          label: shortPath(tildePath(folder, home)),
          meta: tildePath(folder, home),
          icon: <Folder size={13} />,
          run: () => void startSession(newStep.profile, folder),
        })),
        {
          id: 'step:pick',
          group,
          label: 'Choose another folder…',
          icon: <FolderPlus size={13} />,
          run: () =>
            void pickDirectory()
              .then((dir) => {
                if (!dir) return;
                addFolder(dir);
                return startSession(newStep.profile, dir);
              })
              .catch((e) => setError(errText(e))),
        },
        back,
      ];
    }
    const folder = newStep.folder;
    const group = `New agent in ${shortPath(tildePath(folder, home))}`;
    return [
      ...startable.map((p) => ({
        id: `step:new:${p.id}`,
        group,
        label: `New ${p.id === 'shell' ? 'Terminal' : p.label}`,
        icon: <AgentMark profile={p.id} size={13} />,
        run: () => void startSession(p.id, folder),
      })),
      ...(status?.agentProfiles ?? [])
        .filter((ap) => startable.some((x) => x.id === ap.adapter))
        .map((ap) => ({
          id: `step:new-profile:${ap.id}`,
          group,
          label: `New ${agentProfileLabel(ap)}`,
          icon: <AgentMark profile={ap.adapter} size={13} />,
          run: () => void startSession(ap.id, folder),
        })),
      back,
    ];
  }, [newStep, folderChoices, status, startable, startSession, addFolder]);
  const paletteItems = stepItems ?? allControlItems;

  const controlGroups = useMemo(() => {
    const groups: { name: string; items: ControlItem[] }[] = [];
    for (const item of paletteItems) {
      const last = groups[groups.length - 1];
      if (last && last.name === item.group) last.items.push(item);
      else groups.push({ name: item.group, items: [item] });
    }
    return groups;
  }, [paletteItems]);

  // Keyboard shortcuts (capture phase + stopPropagation prevents Workbench useCommandKeys from firing underneath)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = PLATFORM === 'macos' ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
      const key = e.key.toLowerCase();

      if (e.key === 'Escape') {
        if (paletteOpen) {
          e.preventDefault();
          e.stopPropagation();
          closePalette();
        } else if (
          document.querySelector('.sg-expand') &&
          // Settings or another dialog over the panel takes this Esc
          !document.querySelector('[role="dialog"]:not(.sg-expand, .sg-peek), [role="alertdialog"], [role="menu"]') &&
          !(e.target as Element | null)?.closest?.('.sg-expand .sg-window-body')
        ) {
          // Esc inside the terminal stays the agent's (it interrupts a turn); elsewhere it closes the panel
          e.preventDefault();
          e.stopPropagation();
          collapseRef.current();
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
        if (paletteOpen) closePalette();
        else setPaletteOpen(true);
      } else if (!e.shiftKey && key === ',') {
        claim();
        setSettingsOpen(true);
      } else if (!e.shiftKey && key === 't') {
        claim();
        // New session: the first profile, its folder chosen in the Control Panel
        const first = startable[0];
        setNewStep({ profile: first?.id ?? 'shell', label: !first || first.id === 'shell' ? 'Terminal' : first.label });
        setPaletteOpen(true);
      } else if (!e.shiftKey && key === '0') {
        claim();
        setFitRequest((n) => n + 1);
      } else if (e.shiftKey && key === 'g' && focusedSession) {
        claim();
        openView('changes', focusedSession.id);
      } else if (!e.shiftKey && key === 'w' && expandedId) {
        claim();
        collapseRef.current();
      } else if (!e.shiftKey && key === 'w' && focusedWin) {
        claim();
        closeWin(focusedWin.id);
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
    closePalette,
    expandedId,
    setSettingsOpen,
    startable,
    startSession,
    defaultCwd,
    focusedSession,
    openView,
    focusedWin,
    canvas.windows,
    setCanvas,
    closeWin,
  ]);

  // Esc closes the window that has the focus, unless something inside it uses Esc: the terminal (an
  // agent's interrupt), a field, or a dialog or menu that handled it first
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented || paletteOpen || expandedId) return;
      const target = e.target as Element | null;
      const win = target?.closest?.('.sg-window');
      if (!win || target!.closest('.sg-window-terminal, input, textarea, select, [contenteditable="true"], [role="dialog"], [role="menu"]')) return;
      const id = win.getAttribute('data-window-id');
      if (!id) return;
      e.preventDefault();
      closeWin(id);
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [paletteOpen, expandedId, closeWin]);

  const renderOverlayBody = (view: Exclude<CanvasView, 'changes' | 'documents' | 'profile'>) => {
    if (view === 'history') {
      return (
        <div className="session-cockpit sg-sheet-fill">
          <JournalProvider journal={journalWithResume}>
            <JournalView active={true} />
          </JournalProvider>
        </div>
      );
    }
    if (view === 'slack') {
      return (
        <div className="session-cockpit sg-sheet-fill">
          <FeatureGate id={FEATURE.slack}>
            <PanesView view="slack" />
          </FeatureGate>
        </div>
      );
    }
    if (view === 'stats') {
      return (
        <div className="hs-stats sg-sheet-stats">
          <AppCountersList active={true} />
        </div>
      );
    }
    const boardPane = boardPanes.find((p) => p.type === view);
    if (boardPane) {
      return (
        <div className="session-cockpit sg-sheet-fill">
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
        return <div className="sg-window-missing">The session for this panel is no longer available.</div>;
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
        return <div className="sg-window-missing">This session is no longer running.</div>;
      }
      const label = liveSessionLabel(h, sessionTitles);
      return (
        <div className="sg-window-terminal">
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

  /**
   * `side`: the agent panel's own Changes, Memory & Documents and Profile buttons show the view beside
   * the terminal, inside the panel, instead of opening a canvas window away from it.
   */
  const windowChrome = (win: CanvasWindow, side?: { view: CanvasView | null; toggle: (view: CanvasView) => void }): CanvasWindowChrome => {
    if (win.content.kind === 'session') {
      const h = hostedById.get(win.content.sessionId);
      if (!h) {
        return {
          title: 'Session',
          heading: <span className="sg-window-title-text">Session</span>,
        };
      }
      const label = liveSessionLabel(h, sessionTitles);
      const now = Date.now();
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
            <span className="sg-window-title-text">{label}</span>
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
              <span className="hs-rel subdir sg-window-tag" title={flat?.projectRoot}>
                {projectName}
              </span>
            )}
            {flat?.branchTag && (
              <span className="hs-rel subdir sg-window-tag" title={h.harness?.liveTree?.path ?? h.cwd}>
                <GitBranch size={9} aria-hidden="true" />
                {flat.branchTag}
              </span>
            )}
            <StateBadge h={h} now={now} className="sg-window-state" />
            <HeaderFigures m={sessionMetrics(h, indexed, now)} />
          </>
        ),
        actions: (
          <>
            <button
              type="button"
              className="sg-window-btn"
              aria-label={`Changes for ${label}`}
              title={side ? (side.view === 'changes' ? 'Hide Changes' : 'Show Changes beside the terminal') : 'Open Changes'}
              aria-pressed={side ? side.view === 'changes' : undefined}
              data-side={side ? '' : undefined}
              onClick={(e) => {
                e.stopPropagation();
                if (side) side.toggle('changes');
                else openView('changes', h.id);
              }}
            >
              <GitCompare size={12} />
            </button>
            <button
              type="button"
              className="sg-window-btn"
              aria-label={`Documents for ${label}`}
              title={side ? (side.view === 'documents' ? 'Hide Memory & Documents' : 'Show Memory & Documents beside the terminal') : 'Open Memory & Documents'}
              aria-pressed={side ? side.view === 'documents' : undefined}
              data-side={side ? '' : undefined}
              onClick={(e) => {
                e.stopPropagation();
                if (side) side.toggle('documents');
                else openView('documents', h.id);
              }}
            >
              <Brain size={12} />
            </button>
            <button
              type="button"
              className="sg-window-btn"
              aria-label={`Profile for ${label}`}
              title={side ? (side.view === 'profile' ? 'Hide Profile & Usage' : 'Show Profile & Usage beside the terminal') : 'Open Profile & Usage'}
              aria-pressed={side ? side.view === 'profile' : undefined}
              data-side={side ? '' : undefined}
              onClick={(e) => {
                e.stopPropagation();
                if (side) side.toggle('profile');
                else openView('profile', h.id);
              }}
            >
              <IdCard size={12} />
            </button>
            <button
              type="button"
              className="sg-window-btn"
              aria-label={`Close session ${label}`}
              title="Close session: ends it and removes the agent"
              onClick={(e) => {
                e.stopPropagation();
                closeRef.current(h.id);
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
          <span className="sg-window-title-text">{title}</span>
        </>
      ),
    };
  };

  const home = status?.home ?? '';

  // Nothing shows before it is known which of its states is true: a first run is one only when the
  // session list and the past sessions have both answered
  const nothingPinned = pinned.length === 0;
  const emptyKnown = consentAsked || (statusAsked && !status) || (live !== null && (!nothingPinned || resumableRead !== null));
  const emptyState = noCards && emptyKnown && (
    <EmptyGrid
      chosen={startFolder}
      pinned={pinned}
      folders={folderChoices}
      fallback={defaultCwd}
      profiles={startable}
      looking={lookingForAgents}
      past={resumable}
      firstRun={nothingPinned && resumable.length === 0 && !hosted.some((h) => !h.meta.install)}
      consentNeeded={consentNeeded}
      busy={starting}
      active={!paletteOpen && !expandedId}
      fullFolder={(path) => tildePath(path, home)}
      shortFolder={(path) => shortPath(tildePath(path, home))}
      onStart={(profile, cwd) => void startSession(profile, cwd)}
      onChooseFolder={setStartFolder}
      onPickFolder={() => void pickAndAddFolder()}
      onAllow={() => void allowBackground()}
      onResume={(r) => void startSession('', r.cwd, { resume: r.id })}
      onAllPast={() => openView('history')}
    />
  );

  return (
    <Results.Provider value={results}>
    <div className="sg-shell" data-ui-mode="simple" ref={shellRef}>
      {/* The closes that can still be undone, above windows and the panel, clear of a terminal's left edge.
          All stay counted as shown: a toast Sonner hid would run out unseen */}
      <Toaster className="sg-toaster" position="bottom-right" theme={theme} visibleToasts={100} />
      <GridCanvas
        state={canvas}
        onState={setCanvas}
        chrome={windowChrome}
        renderBody={renderWindowBody}
        empty={emptyState}
        fitRequest={fitRequest}
        onSize={handleCanvasSize}
        onClose={closeWin}
        base={
          <SpatialGrid
            sessions={gridSessions}
            leaving={leaving}
            held={held}
            onSeen={see}
            onCloseSession={(id) => closeRef.current(id)}
            onOpen={expandSession}
            onNewAgent={(folder) => {
              setNewStep({ folder });
              setPaletteOpen(true);
            }}
          />
        }
      />

      {expandedId && hostedById.has(expandedId) && (() => {
        const win: CanvasWindow = { id: 'expanded', content: { kind: 'session', sessionId: expandedId }, x: 0, y: 0, w: 0, h: 0, z: 0 };
        const side = expandSide?.id === expandedId ? expandSide.view : null;
        const chrome = windowChrome(win, {
          view: side,
          toggle: (view) => setExpandSide((cur) => (cur?.id === expandedId && cur.view === view ? null : { id: expandedId, view })),
        });
        const label = chrome.title;
        const expandedHosted = hostedById.get(expandedId)!;
        return (
          <>
            <div
              className={`sg-expand-backdrop${expandPhase === 'leave' ? ' away' : ''}`}
              aria-hidden="true"
              onPointerDown={() => collapseSession()}
            />
            <div key={expandedId} ref={panelRef} className={`sg-expand ${expandPhase}${side ? ' with-side' : ''}`} role="dialog" aria-label={label}>
              <div className="sg-window-strip sg-expand-strip">
                <span className="sg-window-title">{chrome.heading}</span>
                <span className="sg-window-actions">
                  {/* Its views show inside the panel. Nothing here may collapse it from a capture handler: the
                      panel would be gone before the button's own click, which then never ran */}
                  {chrome.actions}
                  {canMarkSeen(expandedHosted) && (
                    <button
                      type="button"
                      className="sg-window-btn"
                      aria-label="Mark seen"
                      title="Mark seen: it ended with this ask open, nothing is left to answer in its terminal"
                      onClick={() =>
                        void harnessApi.ack(expandedHosted.id, expandedHosted.harness?.attention?.since).catch(() => {
                          /* refused while a banner holds acknowledgements (MCR-180): the mark stays */
                        })
                      }
                    >
                      <Check size={12} />
                    </button>
                  )}
                  <button
                    type="button"
                    className="sg-window-btn"
                    aria-label="Close (Esc)"
                    title="Close (Esc)"
                    onClick={() => collapseSession()}
                  >
                    <X size={12} />
                  </button>
                </span>
              </div>
              <div className="sg-window-body sg-expand-body">
                <div className="sg-expand-main">{renderWindowBody(win, true)}</div>
                {side && (
                  <section className="sg-expand-side" aria-label={`${viewTitle(side)} for ${label}`}>
                    <WindowBoundary key={side}>{renderViewBody(side, expandedId)}</WindowBoundary>
                  </section>
                )}
              </div>
            </div>
          </>
        );
      })()}

      {/* Top bar: floating over the full-window canvas */}
      <header className="sg-topbar" {...topRowProps(titleBar)}>
        <div className="sg-topbar-spacer" />
        {waitingCount > 0 && (
          <button
            type="button"
            className="sg-attention-btn"
            aria-label="Focus next waiting session"
            title="Focus next waiting session"
            {...NO_DRAG}
            onClick={focusNextWaiting}
          >
            <span className="sg-dot waiting" />
            <span>{waitingCount} {waitingCount === 1 ? 'needs' : 'need'} you</span>
          </button>
        )}
        <div className="sg-topbar-tools" {...NO_DRAG}>
          <button
            type="button"
            className="sg-icon-btn"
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
            className="sg-icon-btn"
            aria-label="Settings"
            title={`Settings (${modSymbol},)`}
            onClick={() => setSettingsOpen(true)}
          >
            <Settings size={14} />
          </button>
        </div>
      </header>

      {(error || (consentNeeded && gridSessions.length > 0)) && (
        <div className="sg-notices">
          {error && (
            <div className="sg-error" role="alert">
              {error}
            </div>
          )}
          {consentNeeded && gridSessions.length > 0 && (
            <div className="sg-consent">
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
      <Dialog
        open={paletteOpen}
        onOpenChange={(open) => {
          if (open) setPaletteOpen(true);
          else closePalette();
        }}
      >
        <DialogBackdrop className="sg-palette-backdrop" />
        <DialogContent className="sg-palette">
          <DialogTitle className="sg-sr-only">Control panel</DialogTitle>
          <Command
            key={newStep ? JSON.stringify(newStep) : 'root'}
            onAction={(value) => {
              const chosen = paletteItems.find((item) => item.id === value);
              closePalette();
              chosen?.run();
            }}
          >
            <div className="sg-palette-input-wrap">
              <Search size={15} aria-hidden="true" />
              <CommandInput
                className="sg-palette-input"
                aria-label="Search control panel"
                placeholder={
                  !newStep
                    ? 'Search sessions, views, panels, or commands…'
                    : 'profile' in newStep
                      ? `Choose the folder for ${newStep.label}…`
                      : 'Choose the agent to start…'
                }
              />
            </div>
            <CommandEmpty className="sg-palette-empty">
              No matching sessions, views, or commands.
            </CommandEmpty>
            <CommandList className="sg-palette-list">
              {controlGroups.map((group) => (
                <CommandGroup key={group.name} className="sg-palette-group-wrap">
                  <CommandGroupLabel className="sg-palette-group">{group.name}</CommandGroupLabel>
                  {group.items.map((item) => (
                    <CommandItem
                      key={item.id}
                      value={item.id}
                      label={item.label}
                      keywords={item.meta ? [item.group, item.meta] : [item.group]}
                      className="sg-palette-item"
                    >
                      <CommandItemIcon className="sg-palette-item-icon">{item.icon}</CommandItemIcon>
                      <CommandItemText className="sg-palette-item-title">{item.label}</CommandItemText>
                      {item.meta && <span className="sg-palette-item-meta">{item.meta}</span>}
                    </CommandItem>
                  ))}
                </CommandGroup>
              ))}
            </CommandList>
          </Command>
        </DialogContent>
      </Dialog>
    </div>
    </Results.Provider>
  );
}
