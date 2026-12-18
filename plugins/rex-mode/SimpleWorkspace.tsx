import React, { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import {
  BarChart3,
  Brain,
  ClipboardList,
  Columns2,
  CornerDownRight,
  FolderPlus,
  GitBranch,
  GitCompare,
  History,
  IdCard,
  ListTodo,
  Moon,
  Network,
  PanelLeft,
  Plug,
  Plus,
  PowerOff,
  Radar,
  RefreshCw,
  Rows2,
  Search,
  Settings,
  StickyNote,
  Sun,
  Terminal,
  X,
} from 'lucide-react';
import { Button, Menu, SplitHandle } from '@lambda-house/ui';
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
import { RexHostedRow, cacheClass, rowIdle, shellHealth } from './liveRow';
import { flattenActiveSessions } from './projects';
import './rex-mode.css';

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

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const isAgentProfile = (h: Hosted) => (h.harness?.profile || h.meta.profile || 'shell') !== 'shell';
const modSymbol = PLATFORM === 'macos' ? '⌘' : 'Ctrl+';
const SIDEBAR_MIN = 200;
const SIDEBAR_DEFAULT = 290;
const SIDEBAR_MAX = 560;
const clampSidebarWidth = (w: number) => {
  const viewportMax = typeof window !== 'undefined' ? Math.max(240, Math.floor(window.innerWidth * 0.5)) : SIDEBAR_MAX;
  return Math.min(SIDEBAR_MAX, viewportMax, Math.max(SIDEBAR_MIN, Math.round(w)));
};

type SideDrawer = '' | 'changes' | 'documents' | 'profile';
type OverlayView = '' | 'history' | 'slack' | 'board-reports' | 'board-notes' | 'board-work' | 'stats';
type SplitView = '' | Exclude<SideDrawer, ''> | Exclude<OverlayView, ''>;

const OVERLAY_TITLE: Record<Exclude<OverlayView, ''>, string> = {
  history: 'Past Sessions',
  slack: 'Integrations (Slack)',
  'board-reports': 'Reports',
  'board-notes': 'Bulletin Board',
  'board-work': 'Work',
  stats: 'All Session Stats',
};

const DRAWER_TITLE: Record<Exclude<SideDrawer, ''>, string> = {
  changes: 'Changes',
  documents: 'Memory & Documents',
  profile: 'Profile & Usage',
};

const viewTitle = (view: Exclude<SplitView, ''>): string =>
  view in DRAWER_TITLE ? DRAWER_TITLE[view as Exclude<SideDrawer, ''>] : OVERLAY_TITLE[view as Exclude<OverlayView, ''>];

interface ControlItem {
  id: string;
  group: string;
  label: string;
  meta?: string;
  icon: React.ReactNode;
  run: () => void;
  /** Used by a pane's picker so the choice opens in that pane instead of the focused one. */
  runInPane?: (leafId: string) => void;
}

// Arbitrary split tree: each leaf is one pane (terminal session, panel/view, or the blank picker)
type PaneContent =
  | { kind: 'session'; id: string }
  | { kind: 'view'; view: Exclude<SplitView, ''> }
  | { kind: 'picker' };
interface PaneLeaf {
  kind: 'leaf';
  id: string;
  content: PaneContent;
}
interface PaneSplitChild {
  size: number;
  node: PaneNode;
}
interface PaneSplit {
  kind: 'split';
  id: string;
  dir: 'row' | 'col';
  children: PaneSplitChild[];
}
type PaneNode = PaneLeaf | PaneSplit;

let paneSeq = 0;
const newPaneId = (prefix: string) => `${prefix}-${Date.now().toString(36)}-${(++paneSeq).toString(36)}`;
const makeLeaf = (content: PaneContent): PaneLeaf => ({ kind: 'leaf', id: newPaneId('leaf'), content });

function collectLeaves(node: PaneNode | null | undefined): PaneLeaf[] {
  if (!node) return [];
  if (node.kind === 'leaf') return [node];
  return node.children.flatMap((c) => collectLeaves(c.node));
}

function updateLeafContent(node: PaneNode, leafId: string, content: PaneContent): PaneNode {
  if (node.kind === 'leaf') return node.id === leafId ? { ...node, content } : node;
  return { ...node, children: node.children.map((c) => ({ ...c, node: updateLeafContent(c.node, leafId, content) })) };
}

function splitLeafAt(root: PaneNode, leafId: string, dir: 'row' | 'col', newLeaf: PaneLeaf): PaneNode {
  const walk = (node: PaneNode): PaneNode => {
    if (node.kind === 'leaf') {
      if (node.id !== leafId) return node;
      return {
        kind: 'split',
        id: newPaneId('split'),
        dir,
        children: [
          { size: 0.5, node },
          { size: 0.5, node: newLeaf },
        ],
      };
    }
    // A split already running the same way gets the new pane as its sibling (halving the target's share)
    if (node.dir === dir) {
      const idx = node.children.findIndex((c) => c.node.kind === 'leaf' && c.node.id === leafId);
      if (idx >= 0) {
        const target = node.children[idx];
        const half = target.size / 2;
        const children = [...node.children];
        children.splice(idx, 1, { size: half, node: target.node }, { size: half, node: newLeaf });
        return { ...node, children };
      }
    }
    return { ...node, children: node.children.map((c) => ({ ...c, node: walk(c.node) })) };
  };
  return walk(root);
}

function removeLeafAt(node: PaneNode, leafId: string): PaneNode | null {
  if (node.kind === 'leaf') return node.id === leafId ? null : node;
  const kids = node.children
    .map((c) => ({ ...c, node: removeLeafAt(c.node, leafId) }))
    .filter((c): c is PaneSplitChild => c.node !== null);
  if (kids.length === 0) return null;
  if (kids.length === 1) return kids[0].node;
  const total = kids.reduce((sum, c) => sum + c.size, 0);
  return { ...node, children: kids.map((c) => ({ ...c, size: c.size / total })) };
}

function updateSplitChildren(node: PaneNode, splitId: string, update: (split: PaneSplit) => PaneSplit): PaneNode {
  if (node.kind === 'leaf') return node;
  if (node.id === splitId) return update(node);
  return { ...node, children: node.children.map((c) => ({ ...c, node: updateSplitChildren(c.node, splitId, update) })) };
}

/** Renders a split node and its SplitHandle resizers using the same handle the full UI uses. */
function RexSplitGroup({
  node,
  renderChild,
  onSizes,
}: {
  node: PaneSplit;
  renderChild: (node: PaneNode) => React.ReactNode;
  onSizes: (splitId: string, sizes: number[]) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const drag = useRef<{ sizes: number[]; total: number } | null>(null);
  const minShare = 0.08;
  const resizeBy = (divider: number, fraction: number, base: number[]) => {
    const sizes = base.slice();
    const move = Math.max(minShare - sizes[divider], Math.min(sizes[divider + 1] - minShare, fraction));
    sizes[divider] += move;
    sizes[divider + 1] -= move;
    onSizes(node.id, sizes);
  };
  const measure = () => {
    const el = ref.current;
    if (!el) return 0;
    return node.dir === 'row' ? el.clientWidth : el.clientHeight;
  };
  return (
    <div ref={ref} className={`rex-split rex-split-${node.dir}`}>
      {node.children.map((child, index) => (
        <React.Fragment key={child.node.id}>
          {index > 0 && (
            <SplitHandle
              orientation={node.dir === 'row' ? 'vertical' : 'horizontal'}
              label="split panes"
              onDragStart={() => {
                drag.current = { sizes: node.children.map((c) => c.size), total: measure() };
              }}
              onDrag={(delta) => {
                const start = drag.current;
                if (!start || start.total <= 0) return;
                resizeBy(index - 1, delta / start.total, start.sizes);
              }}
              onDragEnd={() => {
                drag.current = null;
              }}
              onStep={(delta) => {
                const total = measure();
                if (total <= 0) return;
                resizeBy(index - 1, delta / total, node.children.map((c) => c.size));
              }}
              onToggle={() =>
                onSizes(
                  node.id,
                  node.children.map(() => 1 / node.children.length),
                )
              }
            />
          )}
          <div className="rex-split-child" style={{ flexGrow: child.size, flexBasis: 0, flexShrink: 1 }}>
            {renderChild(child.node)}
          </div>
        </React.Fragment>
      ))}
    </div>
  );
}

function filterControlItems(items: ControlItem[], query: string): ControlItem[] {
  const q = query.trim().toLowerCase();
  if (!q) return items;
  return items.filter(
    (item) =>
      item.label.toLowerCase().includes(q) ||
      item.group.toLowerCase().includes(q) ||
      (item.meta && item.meta.toLowerCase().includes(q)),
  );
}

export interface SimpleWorkspaceProps {
  titleBar: TitleBar;
}

/**
 * Rex-inspired simplified UI for Agent MCR (self-contained plugin):
 * - Collapsible sidebar with folders and live sessions
 * - Top bar = tabs for open sessions + splits + Control Panel
 * - Clean terminal stage with single pane or 2-pane split (right / down)
 * - Control Panel (Cmd+K / Cmd+Shift+P) with everything from Full mode except the sidebar
 */
export default function SimpleWorkspace({ titleBar }: SimpleWorkspaceProps) {
  const theme = useStore((s) => s.theme);
  const setTheme = useStore((s) => s.setTheme);
  const setSettingsOpen = useStore((s) => s.setSettingsOpen);

  const [status, setStatus] = useState<HarnessStatus | null>(null);
  // The host's shared list (null until its first read) plus sessions started here that it has not listed yet
  const live = useHostedSessions();
  const [added, setHosted] = useState<Hosted[]>([]);
  useEffect(() => {
    if (live) setHosted((prev) => (prev.some((a) => live.some((l) => l.id === a.id)) ? prev.filter((a) => !live.some((l) => l.id === a.id)) : prev));
  }, [live]);
  const hosted = useMemo(
    () => (live ? [...added.filter((a) => !live.some((l) => l.id === a.id)), ...live] : added),
    [live, added],
  );
  const [resumable, setResumable] = useState<Resumable[]>([]);
  const [pinned, setPinned] = useState<string[]>(readPinned);
  const [consentNeeded, setConsentNeeded] = useState(false);
  const [error, setError] = useState('');
  const [starting, setStarting] = useState(false);

  // Shared tick for the sidebar's durations (state pill, waits, cache)
  const [clock, setClock] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setClock(Date.now()), 5000);
    return () => clearInterval(timer);
  }, []);

  // Session figures (context, cache, compactions, cost) come from the shared journal index, as in full mode
  const journalState = useSyncExternalStore(journal.store.subscribe, journal.store.getState);

  // Rex layout state lives in the host (usePluginState) so a hot swap of this plugin keeps it
  const [sidebarOpen, setSidebarOpen] = usePluginState(PLUGIN_ID, 'sidebarOpen', true);
  const [sidebarWidth, setSidebarWidth] = usePluginState(PLUGIN_ID, 'sidebarWidth', SIDEBAR_DEFAULT);
  const [tabs, setTabs] = usePluginState<string[]>(PLUGIN_ID, 'tabs', []);
  // The pane tree lives in the host plugin state so splits, ratios and pane contents survive a hot swap
  const [layout, setLayout] = usePluginState<PaneNode | null>(PLUGIN_ID, 'paneLayout', null);
  const [focusedLeafId, setFocusedLeafId] = usePluginState<string>(PLUGIN_ID, 'focusedLeafId', '');
  // Pre-tree state from earlier builds; only read once to carry the open session over a hot swap
  const [legacyPrimaryId, setLegacyPrimaryId] = usePluginState<string | null>(PLUGIN_ID, 'primaryId', null);

  // On-demand session drawer & full-mode overlay views (all driven from Control Panel)
  const [drawer, setDrawer] = usePluginState<SideDrawer>(PLUGIN_ID, 'drawer', '');
  const [overlay, setOverlay] = usePluginState<OverlayView>(PLUGIN_ID, 'overlay', '');

  // Control Panel (Cmd+K / Cmd+Shift+P)
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState('');
  const [paletteIndex, setPaletteIndex] = useState(0);

  // Blank split pane picker (shown right after a split until a session is chosen)
  const [splitQuery, setSplitQuery] = useState('');
  const [splitIndex, setSplitIndex] = useState(0);

  // Popup menu for "+" buttons (top bar or folder)
  const [spawnMenu, setSpawnMenu] = useState<{ cwd: string; top: number; left: number } | null>(null);

  const mounted = useRef(true);
  const [sidebarResizing, setSidebarResizing] = useState(false);
  const sidebarRef = useRef<HTMLElement>(null);
  const paletteInputRef = useRef<HTMLInputElement>(null);
  const paneInputs = useRef(new Map<string, HTMLInputElement>());
  const leaves = useMemo(() => collectLeaves(layout), [layout]);
  const focusedLeaf = useMemo(
    () => leaves.find((l) => l.id === focusedLeafId) ?? leaves[0] ?? null,
    [leaves, focusedLeafId],
  );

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

  // Keep the index fresh while the sidebar shows session figures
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
    if (paletteOpen || tabs.length === 0) loadResumable();
  }, [paletteOpen, tabs.length, loadResumable]);

  const hostedById = useMemo(() => new Map(hosted.map((h) => [h.id, h])), [hosted]);

  const executorCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const h of hosted) {
      if (h.exit) continue;
      const supervisorId = h.harness?.supervisor;
      if (supervisorId) counts.set(supervisorId, (counts.get(supervisorId) ?? 0) + 1);
    }
    return counts;
  }, [hosted]);

  // Drop stale tab / pane references if a session was forgotten
  useEffect(() => {
    if (!live) return; // not read yet: a swap must not drop tabs against an empty list
    setTabs((prev) => {
      const next = prev.filter((id) => hostedById.has(id));
      return next.length === prev.length ? prev : next;
    });
    if (!layout) return;
    const stale = collectLeaves(layout).filter((l) => l.content.kind === 'session' && !hostedById.has(l.content.id));
    if (stale.length === 0) return;
    let next: PaneNode | null = layout;
    for (const leaf of stale) next = next ? removeLeafAt(next, leaf.id) : null;
    if (!next) {
      const fallback = hosted.find((h) => !h.exit)?.id ?? hosted[0]?.id ?? null;
      if (fallback) {
        const leaf = makeLeaf({ kind: 'session', id: fallback });
        next = leaf;
        setTabs((prev) => (prev.includes(fallback) ? prev : [...prev, fallback]));
        setFocusedLeafId(leaf.id);
      }
    }
    setLayout(next);
  }, [live, hosted, hostedById, layout, setTabs, setLayout, setFocusedLeafId]);

  // Keep the focused leaf pointing at a pane that still exists
  useEffect(() => {
    if (leaves.length === 0) return;
    if (!leaves.some((l) => l.id === focusedLeafId)) setFocusedLeafId(leaves[0].id);
  }, [leaves, focusedLeafId, setFocusedLeafId]);

  // Carry the open session over from the single-split state older builds kept
  useEffect(() => {
    if (layout || !legacyPrimaryId || !hostedById.has(legacyPrimaryId)) return;
    const leaf = makeLeaf({ kind: 'session', id: legacyPrimaryId });
    setLayout(leaf);
    setFocusedLeafId(leaf.id);
    setLegacyPrimaryId(null);
  }, [layout, legacyPrimaryId, hostedById, setLayout, setFocusedLeafId, setLegacyPrimaryId]);

  // Auto-open the first running session on the plugin's first mount only, never after a hot swap
  const [autoOpened, setAutoOpened] = usePluginState(PLUGIN_ID, 'autoOpened', false);
  useEffect(() => {
    if (autoOpened || hosted.length === 0) return;
    setAutoOpened(true);
    const first = hosted.find((h) => !h.exit) ?? hosted[0];
    if (first) {
      setTabs((prev) => (prev.includes(first.id) ? prev : [...prev, first.id]));
      const leaf = makeLeaf({ kind: 'session', id: first.id });
      setLayout((prev) => prev ?? leaf);
      setFocusedLeafId((prev) => prev || leaf.id);
    }
  }, [hosted, autoOpened, setAutoOpened, setTabs, setLayout, setFocusedLeafId]);

  const focusedSessionLeaf = focusedLeaf && focusedLeaf.content.kind === 'session' ? focusedLeaf : null;
  const fallbackSessionLeaf = focusedSessionLeaf ?? leaves.find((l) => l.content.kind === 'session') ?? null;
  const focusedSessionId = fallbackSessionLeaf?.content.kind === 'session' ? fallbackSessionLeaf.content.id : null;
  const focusedSession = focusedSessionId ? hostedById.get(focusedSessionId) ?? null : null;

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

  // Flat priority-sorted list of active live sessions (waiting -> working -> idle -> shell), Supervisor first
  const flatSessions = useMemo(() => {
    const flat = flattenActiveSessions(hosted, pinned);
    const supervisor = (f: (typeof flat)[number]) => f.session.meta.role === 'supervisor';
    // Supervisors stay on top; the rest keep their order
    return [...flat.filter(supervisor), ...flat.filter((f) => !supervisor(f))];
  }, [hosted, pinned]);

  const placeSessionInLeaf = useCallback(
    (sessionId: string, leafId?: string | null) => {
      const target = leafId ?? focusedLeafId;
      if (target && collectLeaves(layout).some((l) => l.id === target)) {
        setLayout((prev) => (prev ? updateLeafContent(prev, target, { kind: 'session', id: sessionId }) : prev));
        setFocusedLeafId(target);
        return;
      }
      const current = collectLeaves(layout);
      if (current.length > 0) {
        const first = current[0].id;
        setLayout((prev) => (prev ? updateLeafContent(prev, first, { kind: 'session', id: sessionId }) : prev));
        setFocusedLeafId(first);
        return;
      }
      const leaf = makeLeaf({ kind: 'session', id: sessionId });
      setLayout(leaf);
      setFocusedLeafId(leaf.id);
    },
    [focusedLeafId, layout, setLayout, setFocusedLeafId],
  );

  const openSession = useCallback(
    (id: string, leafId?: string | null) => {
      setTabs((prev) => (prev.includes(id) ? prev : [...prev, id]));
      placeSessionInLeaf(id, leafId);
      const h = hostedById.get(id);
      if (h && needsYou(h)) {
        void harnessApi.ack(h.id, h.harness?.attention?.since).catch(() => {});
      }
    },
    [hostedById, placeSessionInLeaf, setTabs],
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
    async (profile: string, cwd: string, options?: { resume?: string; leafId?: string | null }) => {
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
        setTabs((prev) => (prev.includes(created.id) ? prev : [...prev, created.id]));
        placeSessionInLeaf(created.id, options?.leafId);
      } catch (e) {
        if (mounted.current) setError(errText(e));
      } finally {
        if (mounted.current) setStarting(false);
      }
    },
    [defaultCwd, pickAndAddFolder, placeSessionInLeaf],
  );

  const openSupervisor = useCallback(
    async (leafId?: string | null) => {
      setStarting(true);
      setError('');
      try {
        const sup = await harnessApi.supervisor(120, 32);
        if (!mounted.current) return;
        setHosted((prev) => (prev.some((x) => x.id === sup.id) ? prev : [sup, ...prev]));
        setTabs((prev) => (prev.includes(sup.id) ? prev : [...prev, sup.id]));
        placeSessionInLeaf(sup.id, leafId);
      } catch (e) {
        if (mounted.current) setError(errText(e));
      } finally {
        if (mounted.current) setStarting(false);
      }
    },
    [placeSessionInLeaf],
  );

  const closeTab = useCallback(
    (id: string) => {
      const nextTabs = tabs.filter((x) => x !== id);
      setTabs(nextTabs);
      if (!layout) return;
      let nextLayout: PaneNode | null = layout;
      for (const leaf of collectLeaves(layout)) {
        if (leaf.content.kind === 'session' && leaf.content.id === id) {
          nextLayout = nextLayout ? removeLeafAt(nextLayout, leaf.id) : null;
        }
      }
      if (!nextLayout && nextTabs.length > 0) {
        const leaf = makeLeaf({ kind: 'session', id: nextTabs[0] });
        setLayout(leaf);
        setFocusedLeafId(leaf.id);
      } else {
        setLayout(nextLayout);
      }
    },
    [tabs, layout, setTabs, setLayout, setFocusedLeafId],
  );

  const stopOrForgetSession = useCallback(
    async (h: Hosted) => {
      try {
        if (!h.exit) {
          await harnessApi.signal(h.id, 'HUP');
        } else {
          await harnessApi.forget(h.id, true);
          closeTab(h.id);
        }
        void refresh();
      } catch (e) {
        setError(errText(e));
      }
    },
    [closeTab, refresh],
  );

  // Split one pane: the new pane beside/below it starts blank with the picker (right = row, down = col)
  const splitPane = useCallback(
    (leafId: string, dir: 'row' | 'col') => {
      const newLeaf = makeLeaf({ kind: 'picker' });
      setLayout((prev) => (prev && collectLeaves(prev).some((l) => l.id === leafId) ? splitLeafAt(prev, leafId, dir, newLeaf) : prev));
      setFocusedLeafId(newLeaf.id);
      setSplitQuery('');
    },
    [setLayout, setFocusedLeafId],
  );

  const triggerSplit = useCallback(
    (dir: 'row' | 'col') => {
      // Top bar/keyboard split acts on the focused pane (or the first real pane while a blank picker is focused)
      const target =
        (focusedLeaf && focusedLeaf.content.kind !== 'picker' ? focusedLeaf : null) ??
        leaves.find((l) => l.content.kind !== 'picker') ??
        focusedLeaf ??
        leaves[0] ??
        null;
      if (target) splitPane(target.id, dir);
    },
    [focusedLeaf, leaves, splitPane],
  );

  const openSplitView = useCallback(
    (view: Exclude<SplitView, ''>, leafId?: string | null) => {
      const target = leafId ?? focusedLeafId;
      if (!layout || !collectLeaves(layout).some((l) => l.id === target)) return;
      setLayout((prev) => (prev ? updateLeafContent(prev, target, { kind: 'view', view }) : prev));
      setFocusedLeafId(target);
    },
    [focusedLeafId, layout, setLayout, setFocusedLeafId],
  );

  const closePane = useCallback(
    (leafId: string) => {
      setLayout((prev) => (prev ? removeLeafAt(prev, leafId) : prev));
    },
    [setLayout],
  );

  const resizeSplit = useCallback(
    (splitId: string, sizes: number[]) => {
      setLayout((prev) =>
        prev
          ? updateSplitChildren(prev, splitId, (split) => ({
              ...split,
              children: split.children.map((child, index) => ({ ...child, size: sizes[index] ?? child.size })),
            }))
          : prev,
      );
    },
    [setLayout],
  );

  const allowBackground = useCallback(async () => {
    try {
      const ok = await harnessApi.allowBackground();
      if (ok) void refresh();
    } catch (e) {
      setError(errText(e));
    }
  }, [refresh]);

  const toggleDrawer = useCallback((next: Exclude<SideDrawer, ''>) => {
    setDrawer((cur) => (cur === next ? '' : next));
  }, []);

  // Journal wired so resuming a past session opens directly in a Simple Mode tab
  const journalWithResume = useMemo<Journal>(
    () => ({
      store: journal.store,
      host: {
        ...journal.host,
        resume: async (s) => {
          const resumed = await harnessApi.spawn('', s.cwd, 120, 32, s.id);
          if (!mounted.current) return;
          setHosted((prev) => (prev.some((x) => x.id === resumed.id) ? prev : [resumed, ...prev]));
          setTabs((prev) => (prev.includes(resumed.id) ? prev : [...prev, resumed.id]));
          placeSessionInLeaf(resumed.id);
          setOverlay('');
        },
      },
    }),
    [placeSessionInLeaf],
  );

  // Control Panel: everything from Full mode except the sidebar
  const allControlItems = useMemo<ControlItem[]>(() => {
    const items: ControlItem[] = [];
    const home = status?.home ?? '';

    // 1. Live sessions
    for (const h of hosted) {
      if (h.meta.install) continue;
      items.push({
        id: `session:${h.id}`,
        group: 'Sessions',
        label: liveSessionLabel(h, sessionTitles),
        meta: shortPath(tildePath(h.cwd, home)),
        icon: <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={13} />,
        run: () => openSession(h.id),
        runInPane: (leafId) => openSession(h.id, leafId),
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
        runInPane: (leafId) => void startSession(p.id, defaultCwd, { leafId }),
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
        runInPane: (leafId) => void startSession(ap.id, defaultCwd, { leafId }),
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
        runInPane: (leafId) => void startSession('', r.cwd, { resume: r.id, leafId }),
      });
    }

    // 4. Session side panels (Changes, Memory/Documents, Profile & Usage)
    if (focusedSession) {
      items.push(
        {
          id: 'panel:changes',
          group: 'Session Panels',
          label: drawer === 'changes' ? 'Hide Changes (Git diff)' : 'Changes (Git diff)',
          meta: `${modSymbol}⇧G`,
          icon: <GitCompare size={13} />,
          run: () => toggleDrawer('changes'),
          runInPane: (leafId) => openSplitView('changes', leafId),
        },
        {
          id: 'panel:documents',
          group: 'Session Panels',
          label: drawer === 'documents' ? 'Hide Memory & Agent Documents' : 'Memory & Agent Documents',
          meta: 'CLAUDE.md, AGENTS.md, plans',
          icon: <Brain size={13} />,
          run: () => toggleDrawer('documents'),
          runInPane: (leafId) => openSplitView('documents', leafId),
        },
        {
          id: 'panel:profile',
          group: 'Session Panels',
          label: drawer === 'profile' ? 'Hide Profile & Usage' : 'Profile & Usage',
          meta: 'Tokens, context, tools',
          icon: <IdCard size={13} />,
          run: () => toggleDrawer('profile'),
          runInPane: (leafId) => openSplitView('profile', leafId),
        },
      );
    }

    // 5. Full-mode workspace views (Past, Integrations/Slack, Reports, Notes, Work, Stats, Supervisor)
    items.push(
      {
        id: 'view:history',
        group: 'Workspace Views',
        label: 'Past Sessions (Session Inspector)',
        meta: 'Search transcripts & resume',
        icon: <History size={13} />,
        run: () => setOverlay('history'),
        runInPane: (leafId) => openSplitView('history', leafId),
      },
      {
        id: 'view:slack',
        group: 'Workspace Views',
        label: 'Integrations (Slack)',
        meta: 'Approvals & channels',
        icon: <Plug size={13} />,
        run: () => setOverlay('slack'),
        runInPane: (leafId) => openSplitView('slack', leafId),
      },
      {
        id: 'view:reports',
        group: 'Workspace Views',
        label: 'Reports',
        meta: 'Board reports',
        icon: <ClipboardList size={13} />,
        run: () => setOverlay('board-reports'),
        runInPane: (leafId) => openSplitView('board-reports', leafId),
      },
      {
        id: 'view:notes',
        group: 'Workspace Views',
        label: 'Bulletin Board (Notes)',
        meta: 'Shared live notes',
        icon: <StickyNote size={13} />,
        run: () => setOverlay('board-notes'),
        runInPane: (leafId) => openSplitView('board-notes', leafId),
      },
      {
        id: 'view:work',
        group: 'Workspace Views',
        label: 'Work',
        meta: 'Work-graph projects',
        icon: <ListTodo size={13} />,
        run: () => setOverlay('board-work'),
        runInPane: (leafId) => openSplitView('board-work', leafId),
      },
      {
        id: 'view:stats',
        group: 'Workspace Views',
        label: 'All Session Stats',
        meta: 'App-wide counters',
        icon: <BarChart3 size={13} />,
        run: () => setOverlay('stats'),
        runInPane: (leafId) => openSplitView('stats', leafId),
      },
      {
        id: 'view:supervisor',
        group: 'Workspace Views',
        label: 'Open Supervisor',
        meta: 'Supervise other sessions',
        icon: <Radar size={13} />,
        run: () => void openSupervisor(),
        runInPane: (leafId) => void openSupervisor(leafId),
      },
    );

    // 6. Application & Layout (no sidebar item)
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
        id: 'app:split-right',
        group: 'Application',
        label: 'Split Pane Right',
        meta: `${modSymbol}D`,
        icon: <Columns2 size={13} />,
        run: () => triggerSplit('row'),
      },
      {
        id: 'app:split-down',
        group: 'Application',
        label: 'Split Pane Down',
        meta: `${modSymbol}⇧D`,
        icon: <Rows2 size={13} />,
        run: () => triggerSplit('col'),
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
    sessionTitles,
    status,
    startable,
    defaultCwd,
    resumable,
    focusedSession,
    drawer,
    theme,
    openSession,
    startSession,
    pickAndAddFolder,
    toggleDrawer,
    openSupervisor,
    openSplitView,
    setSettingsOpen,
    triggerSplit,
    refresh,
    setTheme,
  ]);

  const controlItems = useMemo(
    () => filterControlItems(allControlItems, paletteQuery),
    [allControlItems, paletteQuery],
  );

  // Blank split pane: same choices as the control panel, without the Application group
  const splitPickerItems = useMemo(
    () => filterControlItems(allControlItems.filter((item) => item.group !== 'Application'), splitQuery),
    [allControlItems, splitQuery],
  );

  useEffect(() => {
    setPaletteIndex(0);
  }, [paletteQuery, paletteOpen]);

  useEffect(() => {
    if (paletteOpen) {
      requestAnimationFrame(() => paletteInputRef.current?.focus());
    }
  }, [paletteOpen]);

  useEffect(() => {
    setSplitIndex(0);
  }, [splitQuery]);

  useEffect(() => {
    if (focusedLeaf?.content.kind === 'picker') {
      const id = focusedLeaf.id;
      requestAnimationFrame(() => paneInputs.current.get(id)?.focus());
    }
  }, [focusedLeaf, leaves]);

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
          return;
        }
        if (overlay) {
          e.preventDefault();
          e.stopPropagation();
          setOverlay('');
          return;
        }
      }
      if (!mod || e.altKey) return;

      const claim = () => {
        e.preventDefault();
        e.stopPropagation();
      };

      if ((!e.shiftKey && key === 'k') || (e.shiftKey && key === 'p')) {
        claim();
        setPaletteQuery('');
        setPaletteOpen((v) => !v);
      } else if (!e.shiftKey && key === ',') {
        claim();
        setSettingsOpen(true);
      } else if (!e.shiftKey && key === 'b') {
        claim();
        setSidebarOpen((v) => !v);
      } else if (!e.shiftKey && key === 't') {
        claim();
        const firstProfile = startable[0]?.id ?? 'shell';
        void startSession(firstProfile, defaultCwd);
      } else if (!e.shiftKey && key === 'd') {
        claim();
        triggerSplit('row');
      } else if (e.shiftKey && key === 'd') {
        claim();
        triggerSplit('col');
      } else if (e.shiftKey && key === 'g') {
        claim();
        toggleDrawer('changes');
      } else if (!e.shiftKey && key === 'w' && focusedSessionId) {
        claim();
        closeTab(focusedSessionId);
      } else if (!e.shiftKey && key >= '1' && key <= '9') {
        const idx = Number(key) - 1;
        if (tabs[idx]) {
          claim();
          openSession(tabs[idx]);
        }
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [
    paletteOpen,
    overlay,
    setSettingsOpen,
    startable,
    startSession,
    defaultCwd,
    triggerSplit,
    toggleDrawer,
    focusedSessionId,
    closeTab,
    tabs,
    openSession,
  ]);

  const openSpawnMenu = (cwd: string, e: React.MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    const rect = e.currentTarget.getBoundingClientRect();
    setSpawnMenu({ cwd, top: rect.bottom + 4, left: Math.min(rect.left, window.innerWidth - 200) });
  };

  const paneStripActions = (leaf: PaneLeaf, closeLabel: string) => (
    <span className="rex-pane-strip-actions">
      <button
        type="button"
        className="rex-tab-close"
        aria-label="Split right"
        title={`Split right (${modSymbol}D)`}
        onClick={(e) => {
          e.stopPropagation();
          splitPane(leaf.id, 'row');
        }}
      >
        <Columns2 size={12} />
      </button>
      <button
        type="button"
        className="rex-tab-close"
        aria-label="Split down"
        title={`Split down (${modSymbol}⇧D)`}
        onClick={(e) => {
          e.stopPropagation();
          splitPane(leaf.id, 'col');
        }}
      >
        <Rows2 size={12} />
      </button>
      {leaves.length > 1 && (
        <button
          type="button"
          className="rex-tab-close"
          aria-label={closeLabel}
          title="Close pane"
          onClick={(e) => {
            e.stopPropagation();
            closePane(leaf.id);
          }}
        >
          <X size={12} />
        </button>
      )}
    </span>
  );

  const renderLeafPane = (leaf: PaneLeaf) => {
    const isFocused = focusedLeaf?.id === leaf.id;
    const focus = () => {
      if (focusedLeafId !== leaf.id) setFocusedLeafId(leaf.id);
    };

    if (leaf.content.kind === 'session') {
      const h = hostedById.get(leaf.content.id);
      if (!h) return null;
      const label = liveSessionLabel(h, sessionTitles);
      return (
        <div key={leaf.id} className={`rex-pane${isFocused ? ' focused' : ''}`} onMouseDown={focus}>
          {leaves.length > 1 && (
            <div className="rex-pane-strip">
              <span className="rex-pane-strip-title">
                <span className={`rex-dot ${hostedState(h)}`} aria-label={STATE_LABEL[hostedState(h)]} />
                <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={12} />
                <span>{label}</span>
              </span>
              {paneStripActions(leaf, `Close ${label} split pane`)}
            </div>
          )}
          <div className="rex-pane-terminal">
            <TerminalPane
              id={h.id}
              name={label}
              active={true}
              focusOnMount={isFocused}
              newLineOnShiftEnter={isAgentProfile(h)}
            />
          </div>
        </div>
      );
    }

    if (leaf.content.kind === 'picker') {
      const choose = (item: ControlItem) => {
        setSplitIndex(0);
        if (item.runInPane) item.runInPane(leaf.id);
        else item.run();
      };
      return (
        <div
          key={leaf.id}
          className={`rex-pane rex-split-picker-pane${isFocused ? ' focused' : ''}`}
          onMouseDown={focus}
        >
          <div className="rex-pane-strip">
            <span className="rex-pane-strip-title">
              <Plus size={12} />
              <span>New split</span>
            </span>
            {paneStripActions(leaf, 'Close split pane')}
          </div>
          <div className="rex-pane-picker">
            <div className="rex-palette rex-split-palette" role="dialog" aria-label="New split">
              <div className="rex-palette-input-wrap">
                <Search size={15} />
                <input
                  ref={(el) => {
                    if (el) paneInputs.current.set(leaf.id, el);
                    else paneInputs.current.delete(leaf.id);
                  }}
                  type="text"
                  className="rex-palette-input"
                  placeholder="Search sessions, agents, or actions…"
                  aria-label="Search options for the new split"
                  value={splitQuery}
                  onChange={(e) => setSplitQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'ArrowDown') {
                      e.preventDefault();
                      setSplitIndex((i) => Math.min(i + 1, Math.max(0, splitPickerItems.length - 1)));
                    } else if (e.key === 'ArrowUp') {
                      e.preventDefault();
                      setSplitIndex((i) => Math.max(i - 1, 0));
                    } else if (e.key === 'Enter' && splitPickerItems[splitIndex]) {
                      e.preventDefault();
                      choose(splitPickerItems[splitIndex]);
                    } else if (e.key === 'Escape') {
                      e.preventDefault();
                      e.stopPropagation();
                      setSplitQuery('');
                      closePane(leaf.id);
                    }
                  }}
                />
              </div>
              <div className="rex-palette-list" role="listbox">
                {splitPickerItems.map((item, idx) => {
                  const showGroup = idx === 0 || splitPickerItems[idx - 1].group !== item.group;
                  return (
                    <React.Fragment key={item.id}>
                      {showGroup && <div className="rex-palette-group">{item.group}</div>}
                      <button
                        type="button"
                        role="option"
                        aria-selected={idx === splitIndex}
                        className={`rex-palette-item${idx === splitIndex ? ' active' : ''}`}
                        onMouseEnter={() => setSplitIndex(idx)}
                        onClick={() => choose(item)}
                      >
                        <span className="rex-palette-item-left">
                          {item.icon}
                          <span className="rex-palette-item-title">{item.label}</span>
                        </span>
                        {item.meta && <span className="rex-palette-item-meta">{item.meta}</span>}
                      </button>
                    </React.Fragment>
                  );
                })}
                {splitPickerItems.length === 0 && (
                  <div className="rex-palette-empty">No matching sessions, agents, or actions.</div>
                )}
              </div>
            </div>
          </div>
        </div>
      );
    }

    // Panel or full-mode view hosted in this pane
    const view = leaf.content.view;
    const title = viewTitle(view);
    const session = focusedSession;
    return (
      <div
        key={leaf.id}
        className={`rex-pane rex-split-view-pane${isFocused ? ' focused' : ''}`}
        onMouseDown={focus}
      >
        <div className="rex-pane-strip">
          <span className="rex-pane-strip-title">
            <span>{title}</span>
          </span>
          {paneStripActions(leaf, `Close ${title} split pane`)}
        </div>
        <div className="rex-split-view-body">
          {view === 'changes' && session && <ChangesPane session={session} active={true} />}
          {view === 'documents' && session && <DocumentsPane folder={session.cwd} active={true} />}
          {view === 'profile' && session && <SessionProfile session={session} active={true} />}
          {(view === 'history' ||
            view === 'slack' ||
            view === 'stats' ||
            view === 'board-reports' ||
            view === 'board-notes' ||
            view === 'board-work') &&
            renderOverlayBody(view)}
        </div>
      </div>
    );
  };

  const renderOverlayBody = (view: OverlayView = overlay) => {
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
          {boardPane.render({ leaf: null, pane: { type: boardPane.type, key: view }, visible: true, setState: () => {}, actions: {} } as unknown as Parameters<typeof boardPane.render>[0])}
        </div>
      );
    }
    return null;
  };

  const renderNode = (node: PaneNode): React.ReactNode => {
    if (node.kind === 'split') {
      return <RexSplitGroup key={node.id} node={node} renderChild={renderNode} onSizes={resizeSplit} />;
    }
    return renderLeafPane(node);
  };

  const home = status?.home ?? '';

  return (
    <div className="rex-shell" data-ui-mode="simple">
      {/* Top Bar (Titlebar = Tabs, Rex-style) */}
      <header className="rex-topbar" {...topRowProps(titleBar)}>
        <button
          type="button"
          className="rex-icon-btn rex-sidebar-toggle"
          aria-label="Toggle sidebar"
          title={`Toggle sidebar (${modSymbol}B)`}
          {...NO_DRAG}
          onClick={() => setSidebarOpen((v) => !v)}
        >
          <PanelLeft size={14} />
        </button>

        <div className="rex-tabs" role="tablist" aria-label="Open sessions" {...NO_DRAG} />

        <div className="rex-topbar-tools" {...NO_DRAG}>
          <button
            type="button"
            className="rex-icon-btn"
            aria-label="Split right"
            title={`Split right (${modSymbol}D)`}
            disabled={leaves.length === 0}
            onClick={() => triggerSplit('row')}
          >
            <Columns2 size={14} />
          </button>
          <button
            type="button"
            className="rex-icon-btn"
            aria-label="Split down"
            title={`Split down (${modSymbol}⇧D)`}
            disabled={leaves.length === 0}
            onClick={() => triggerSplit('col')}
          >
            <Rows2 size={14} />
          </button>
          <button
            type="button"
            className="rex-icon-btn"
            aria-label="Control panel"
            title={`Control panel (${modSymbol}K)`}
            onClick={() => {
              setPaletteQuery('');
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

      {/* Workspace Body */}
      <div className="rex-body">
        {sidebarOpen && (
          <aside ref={sidebarRef} className="rex-sidebar" aria-label="Sessions" style={{ width: sidebarWidth }}>
            <div className="rex-sidebar-head">
              <span>Agents</span>
              <div className="rex-sidebar-head-tools">
                <button
                  type="button"
                  className="rex-icon-btn"
                  aria-label="New session in sidebar"
                  title={`New session (${modSymbol}T)`}
                  disabled={starting}
                  onClick={(e) => openSpawnMenu(defaultCwd, e)}
                >
                  <Plus size={14} />
                </button>
                <button
                  type="button"
                  className="rex-icon-btn"
                  aria-label="Add folder"
                  title="Add project folder"
                  onClick={() => void pickAndAddFolder()}
                >
                  <FolderPlus size={14} />
                </button>
              </div>
            </div>

            <div className="rex-sidebar-list hs-list">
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

              {flatSessions.length > 0 && (() => {
                const now = clock;
                return (
                  <ul className="rex-flat-list" aria-label="Active sessions">
                    {flatSessions.map(({ session: h, projectRoot, branchTag }) => {
                      const state = hostedState(h);
                      const label = liveSessionLabel(h, sessionTitles);
                      const projectName = shortPath(tildePath(projectRoot, home));
                      const active = h.id === focusedSessionId;
                      const agent = isAgentProfile(h);
                      const subs = (h.subagents ?? []).filter((a) => !a.finished);
                      const shells = h.exit ? [] : h.shells ?? [];
                      const profile = h.harness?.profile || h.meta.profile || '';
                      const indexed =
                        h.harness?.agentSession ? indexedByKey.get(`${profile}:${h.harness.agentSession}`) : undefined;
                      const executors = executorCounts.get(h.id) ?? 0;
                      const supervisorId = h.harness?.supervisor || '';
                      const supervisorSession = supervisorId ? hostedById.get(supervisorId) : undefined;
                      const supervisorName = supervisorSession
                        ? liveSessionLabel(supervisorSession, sessionTitles)
                        : 'a session';
                      const rowClass = [
                        'rex-session-row',
                        'hs-row',
                        active ? 'selected' : '',
                        needsYou(h) ? 'needs-you' : '',
                        rowIdle(h) ? 'idle' : '',
                        cacheClass(h, indexed, now),
                        executors > 0 ? 'is-supervisor' : '',
                        supervisorId ? 'is-executor' : '',
                        !agent ? 'is-shell' : '',
                      ]
                        .filter(Boolean)
                        .join(' ');

                      return (
                        <li key={h.id} className={rowClass}>
                          <button
                            type="button"
                            className="hs-item rex-session-btn"
                            title={`${STATE_LABEL[state]} · pid ${h.pid ?? '?'}\n${h.argv.join(' ')}\n${h.cwd}`}
                            onClick={() => openSession(h.id)}
                          >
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
                                  <span className="hs-rel subdir" title={projectRoot}>{projectName}</span>
                                </small>
                              }
                            />
                            {branchTag && (
                              <span className="rex-branch-row">
                                <span className="hs-rel subdir rex-branch-tag" title={`Worktree / branch: ${branchTag}`}>
                                  <GitBranch size={9} aria-hidden="true" />
                                  <span>{branchTag}</span>
                                </span>
                              </span>
                            )}
                          </button>
                          <span className="hs-actions">
                            <button
                              type="button"
                              className="rex-session-close"
                              aria-label={`Stop ${label}`}
                              title="Stop session"
                              onClick={(e) => {
                                e.stopPropagation();
                                void stopOrForgetSession(h);
                              }}
                            >
                              <X size={12} />
                            </button>
                          </span>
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
                                    <span className={`hs-dot ${liveSub ? 'working' : ''}`} aria-label={liveSub ? 'active' : 'quiet'} />
                                    <span className="hs-item-text">
                                      <strong>{a.description || `Subagent ${a.id.slice(0, 8)}`}</strong>
                                    </span>
                                  </li>
                                );
                              })}
                            </ul>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                );
              })()}

              {flatSessions.length === 0 && !consentNeeded && (
                <div className="rex-sidebar-empty">
                  No active sessions. Press <strong>{modSymbol}T</strong> or click <strong>+</strong> to start an agent
                  or terminal.
                </div>
              )}
            </div>
          </aside>
        )}
        {sidebarOpen && (
          <div
            className={`rex-sidebar-resizer${sidebarResizing ? ' active' : ''}`}
            role="separator"
            aria-orientation="vertical"
            aria-label="Resize sidebar"
            aria-valuemin={SIDEBAR_MIN}
            aria-valuemax={SIDEBAR_MAX}
            aria-valuenow={sidebarWidth}
            title="Drag to resize the sidebar; double-click to reset"
            onMouseDown={(e) => {
              e.preventDefault();
              const startX = e.clientX;
              const startW = sidebarWidth;
              setSidebarResizing(true);
              const onMove = (ev: MouseEvent) => {
                setSidebarWidth(clampSidebarWidth(startW + ev.clientX - startX));
              };
              const onUp = () => {
                setSidebarResizing(false);
                window.removeEventListener('mousemove', onMove);
                window.removeEventListener('mouseup', onUp);
              };
              window.addEventListener('mousemove', onMove);
              window.addEventListener('mouseup', onUp);
            }}
            onDoubleClick={() => setSidebarWidth(SIDEBAR_DEFAULT)}
          />
        )}

        {/* Main Terminal Stage */}
        <main className="rex-stage">
          {layout && leaves.length > 0 ? (
            <div className="rex-panes">{renderNode(layout)}</div>
          ) : (
            <div className="rex-empty">
              <div className="rex-empty-card">
                <div className="rex-empty-head">
                  <h2>Simple Mode</h2>
                  <p>
                    {defaultCwd
                      ? `Start an agent or terminal in ${shortPath(tildePath(defaultCwd, home))}`
                      : 'Choose a project folder to start an agent or terminal session.'}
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

                <div className="rex-shortcuts">
                  <span>
                    <kbd>{modSymbol}K</kbd>Control panel
                  </span>
                  <span>
                    <kbd>{modSymbol}T</kbd>New tab
                  </span>
                  <span>
                    <kbd>{modSymbol}D</kbd>Split
                  </span>
                  <span>
                    <kbd>{modSymbol}B</kbd>Sidebar
                  </span>
                  <span>
                    <kbd>{modSymbol},</kbd>Settings
                  </span>
                </div>
              </div>
            </div>
          )}

          {/* On-demand Session Drawer (Changes / Memory / Profile) */}
          {drawer && focusedSession && (
            <aside className="rex-drawer" aria-label={DRAWER_TITLE[drawer]}>
              <div className="rex-drawer-head">
                <span>{DRAWER_TITLE[drawer]}</span>
                <button
                  type="button"
                  className="rex-icon-btn"
                  aria-label={`Close ${DRAWER_TITLE[drawer]}`}
                  onClick={() => setDrawer('')}
                >
                  <X size={14} />
                </button>
              </div>
              <div className="rex-drawer-body">
                {drawer === 'changes' && <ChangesPane session={focusedSession} active={true} />}
                {drawer === 'documents' && <DocumentsPane folder={focusedSession.cwd} active={true} />}
                {drawer === 'profile' && (
                  <SessionProfile session={focusedSession} active={true} />
                )}
              </div>
            </aside>
          )}
        </main>
      </div>

      {/* Spawn Menu */}
      {spawnMenu && (
        <Menu
          label="Start session"
          at={{ top: spawnMenu.top, left: spawnMenu.left }}
          onClose={() => setSpawnMenu(null)}
          items={[
            ...startable.map((p) => ({
              label: p.id === 'shell' ? 'Terminal' : p.label,
              icon: p.id === 'shell' ? <Terminal size={13} /> : <AgentMark profile={p.id} size={13} />,
              onSelect: () => void startSession(p.id, spawnMenu.cwd),
            })),
            ...(resumable.length > 0
              ? [
                  {
                    label: 'Resume recent…',
                    icon: <History size={13} />,
                    onSelect: () => {
                      setPaletteQuery('Resume:');
                      setPaletteOpen(true);
                    },
                  },
                ]
              : []),
          ]}
        />
      )}

      {/* Full-mode Workspace View Overlay (Past, Integrations, Board, Stats) */}
      {overlay && (
        <div
          className="rex-sheet-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={OVERLAY_TITLE[overlay]}
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) setOverlay('');
          }}
        >
          <div className="rex-sheet">
            <div className="rex-sheet-head">
              <span>{OVERLAY_TITLE[overlay]}</span>
              <button
                type="button"
                className="rex-icon-btn"
                aria-label={`Close ${OVERLAY_TITLE[overlay]}`}
                onClick={() => setOverlay('')}
              >
                <X size={15} />
              </button>
            </div>
            <div className="rex-sheet-body">{renderOverlayBody()}</div>
          </div>
        </div>
      )}

      {/* Control Panel (Cmd+K / Cmd+Shift+P) */}
      {paletteOpen && (
        <div
          className="rex-palette-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Control panel"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) setPaletteOpen(false);
          }}
        >
          <div className="rex-palette">
            <div className="rex-palette-input-wrap">
              <Search size={15} />
              <input
                ref={paletteInputRef}
                type="text"
                className="rex-palette-input"
                placeholder="Search sessions, views, panels, or commands…"
                aria-label="Search control panel"
                value={paletteQuery}
                onChange={(e) => setPaletteQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'ArrowDown') {
                    e.preventDefault();
                    setPaletteIndex((i) => Math.min(i + 1, Math.max(0, controlItems.length - 1)));
                  } else if (e.key === 'ArrowUp') {
                    e.preventDefault();
                    setPaletteIndex((i) => Math.max(i - 1, 0));
                  } else if (e.key === 'Enter' && controlItems[paletteIndex]) {
                    e.preventDefault();
                    const chosen = controlItems[paletteIndex];
                    setPaletteOpen(false);
                    chosen.run();
                  } else if (e.key === 'Escape') {
                    e.preventDefault();
                    setPaletteOpen(false);
                  }
                }}
              />
            </div>
            <div className="rex-palette-list" role="listbox">
              {controlItems.map((item, idx) => {
                const showGroup = idx === 0 || controlItems[idx - 1].group !== item.group;
                return (
                  <React.Fragment key={item.id}>
                    {showGroup && <div className="rex-palette-group">{item.group}</div>}
                    <button
                      type="button"
                      role="option"
                      aria-selected={idx === paletteIndex}
                      className={`rex-palette-item${idx === paletteIndex ? ' active' : ''}`}
                      onMouseEnter={() => setPaletteIndex(idx)}
                      onClick={() => {
                        setPaletteOpen(false);
                        item.run();
                      }}
                    >
                      <span className="rex-palette-item-left">
                        {item.icon}
                        <span className="rex-palette-item-title">{item.label}</span>
                      </span>
                      {item.meta && <span className="rex-palette-item-meta">{item.meta}</span>}
                    </button>
                  </React.Fragment>
                );
              })}
              {controlItems.length === 0 && (
                <div className="rex-palette-empty">No matching sessions, views, or commands.</div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
