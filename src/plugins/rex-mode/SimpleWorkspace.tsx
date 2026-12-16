import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  BarChart3,
  Brain,
  ChevronDown,
  ChevronRight,
  ClipboardList,
  Columns2,
  FolderPlus,
  GitBranch,
  GitCompare,
  History,
  IdCard,
  ListTodo,
  Moon,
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
import { Button, Menu, keepSame } from '@lambda-house/ui';
import { JournalProvider, JournalView, refreshJournal, type Journal } from '@lambda-house/journal';
import '@lambda-house/journal/journal.css';
import TerminalPane from '../../components/TerminalPane';
import ChangesPane from '../../components/ChangesPane';
import { DocumentsPane } from '../../components/SessionDocuments';
import SessionProfile from '../../components/SessionProfile';
import { AppCountersList } from '../../components/AllSessionStats';
import { boardPanes } from '../../components/BoardView';
import PanesView from '../../components/PanesView';
import { FeatureGate } from '../../components/FeaturesSettings';
import AgentMark from '../../components/AgentMark';
import { needsYou } from '../../components/SessionRow';
import {
  agentProfileLabel,
  harnessApi,
  hostedState,
  liveSessionLabel,
  notAllowed,
  runningFor,
  sessionSummary,
  shortPath,
  STATE_LABEL,
  subagentActive,
  tildePath,
  type HarnessStatus,
  type Hosted,
  type Resumable,
} from '../../utils/harness';
import { groupSessionsByProject } from './projects';
import { NO_DRAG, topRowProps, type TitleBar } from '../../utils/windowChrome';
import { pickDirectory } from '../../utils/tauri';
import { PLATFORM } from '../../utils/platform';
import { FEATURE } from '../../utils/features';
import { journal } from '../../journal';
import { useStore } from '../../store';
import { pluginRegistry } from '../sdk';
import '../../styles/harness.css';
import './rex-mode.css';

const PINNED_KEY = 'agent-mcr-simple-folders';
const POLL_MS = 2000;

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

type SideDrawer = '' | 'changes' | 'documents' | 'profile';
type OverlayView = '' | 'history' | 'slack' | 'board-reports' | 'board-notes' | 'board-work' | 'stats';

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
  const [hosted, setHosted] = useState<Hosted[]>([]);
  const [resumable, setResumable] = useState<Resumable[]>([]);
  const [pinned, setPinned] = useState<string[]>(readPinned);
  const [consentNeeded, setConsentNeeded] = useState(false);
  const [error, setError] = useState('');
  const [starting, setStarting] = useState(false);

  // Rex layout state
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [collapsedFolders, setCollapsedFolders] = useState<Set<string>>(() => new Set());
  const [tabs, setTabs] = useState<string[]>([]);
  const [primaryId, setPrimaryId] = useState<string | null>(null);
  const [splitDir, setSplitDir] = useState<'row' | 'col' | null>(null);
  const [splitId, setSplitId] = useState<string | null>(null);
  const [focusedSlot, setFocusedSlot] = useState<'primary' | 'split'>('primary');

  // On-demand session drawer & full-mode overlay views (all driven from Control Panel)
  const [drawer, setDrawer] = useState<SideDrawer>('');
  const [usageOpen, setUsageOpen] = useState(true);
  const [overlay, setOverlay] = useState<OverlayView>('');

  // Control Panel (Cmd+K / Cmd+Shift+P)
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState('');
  const [paletteIndex, setPaletteIndex] = useState(0);

  // Popup menu for "+" buttons (top bar or folder)
  const [spawnMenu, setSpawnMenu] = useState<{ cwd: string; top: number; left: number } | null>(null);

  const mounted = useRef(true);
  const stamp = useRef('');
  const paletteInputRef = useRef<HTMLInputElement>(null);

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
      const { sessions, stamp: next } = await harnessApi.listSince('');
      if (!mounted.current) return;
      stamp.current = next;
      if (sessions) setHosted((prev) => keepSame(prev, sessions));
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

  // Poll live sessions
  useEffect(() => {
    if (consentNeeded) return;
    let busy = false;
    const poll = async () => {
      if (busy || document.hidden) return;
      busy = true;
      try {
        const { sessions, stamp: next } = await harnessApi.listSince(stamp.current);
        if (mounted.current && sessions) {
          stamp.current = next;
          setHosted((prev) => keepSame(prev, sessions));
        }
      } catch {
        /* keep current list on transient poll error */
      } finally {
        busy = false;
      }
    };
    const timer = setInterval(() => void poll(), POLL_MS);
    return () => clearInterval(timer);
  }, [consentNeeded]);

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

  // Drop stale tab / pane references if a session was forgotten
  useEffect(() => {
    setTabs((prev) => {
      const next = prev.filter((id) => hostedById.has(id));
      return next.length === prev.length ? prev : next;
    });
    if (primaryId && !hostedById.has(primaryId)) {
      const fallback = hosted.find((h) => !h.exit)?.id ?? hosted[0]?.id ?? null;
      setPrimaryId(fallback);
    }
    if (splitId && !hostedById.has(splitId)) {
      setSplitId(null);
      setSplitDir(null);
      setFocusedSlot('primary');
    }
  }, [hosted, hostedById, primaryId, splitId]);

  // Auto-open the first running session on initial load if no tab is open yet
  const autoOpened = useRef(false);
  useEffect(() => {
    if (autoOpened.current || hosted.length === 0) return;
    autoOpened.current = true;
    const first = hosted.find((h) => !h.exit) ?? hosted[0];
    if (first) {
      setTabs((prev) => (prev.includes(first.id) ? prev : [...prev, first.id]));
      setPrimaryId((prev) => prev ?? first.id);
    }
  }, [hosted]);

  const focusedSessionId = focusedSlot === 'split' && splitId ? splitId : primaryId;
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

  // Group live sessions by project root (merging worktrees & subfolders into one project)
  const folders = useMemo(() => groupSessionsByProject(hosted, pinned), [hosted, pinned]);

  // Sessions waiting for the user's attention (shown in the top "Needs you" block when non-empty)
  const waitingSessions = useMemo(
    () => hosted.filter((h) => !h.meta.install && (needsYou(h) || (!h.exit && h.harness?.state === 'waiting'))),
    [hosted],
  );

  const toggleFolder = useCallback((path: string) => {
    setCollapsedFolders((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  }, []);

  const openSession = useCallback(
    (id: string, target: 'focused' | 'split' = 'focused') => {
      setTabs((prev) => (prev.includes(id) ? prev : [...prev, id]));
      if (target === 'split') {
        setSplitId(id);
        setSplitDir((d) => d ?? 'row');
        setFocusedSlot('split');
      } else if (focusedSlot === 'split' && splitDir) {
        setSplitId(id);
      } else {
        setPrimaryId(id);
        setFocusedSlot('primary');
      }
      const h = hostedById.get(id);
      if (h && needsYou(h)) {
        void harnessApi.ack(h.id, h.harness?.attention?.since).catch(() => {});
      }
    },
    [focusedSlot, splitDir, hostedById],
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
    async (profile: string, cwd: string, options?: { resume?: string; inSplit?: 'row' | 'col' }) => {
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
        if (options?.inSplit) {
          setSplitDir(options.inSplit);
          setSplitId(created.id);
          setFocusedSlot('split');
        } else {
          setPrimaryId(created.id);
          setFocusedSlot('primary');
        }
      } catch (e) {
        if (mounted.current) setError(errText(e));
      } finally {
        if (mounted.current) setStarting(false);
      }
    },
    [defaultCwd, pickAndAddFolder],
  );

  const openSupervisor = useCallback(async () => {
    setStarting(true);
    setError('');
    try {
      const sup = await harnessApi.supervisor(120, 32);
      if (!mounted.current) return;
      setHosted((prev) => (prev.some((x) => x.id === sup.id) ? prev : [sup, ...prev]));
      setTabs((prev) => (prev.includes(sup.id) ? prev : [...prev, sup.id]));
      setPrimaryId(sup.id);
      setFocusedSlot('primary');
    } catch (e) {
      if (mounted.current) setError(errText(e));
    } finally {
      if (mounted.current) setStarting(false);
    }
  }, []);

  const closeTab = useCallback(
    (id: string) => {
      setTabs((prev) => {
        const next = prev.filter((x) => x !== id);
        if (primaryId === id) {
          setPrimaryId(next[0] ?? null);
        }
        if (splitId === id) {
          setSplitId(null);
          setSplitDir(null);
          setFocusedSlot('primary');
        }
        return next;
      });
    },
    [primaryId, splitId],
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

  const triggerSplit = useCallback(
    (dir: 'row' | 'col') => {
      if (splitDir === dir && splitId) {
        setSplitDir(null);
        setSplitId(null);
        setFocusedSlot('primary');
        return;
      }
      if (splitId) {
        setSplitDir(dir);
        return;
      }
      const other = tabs.find((id) => id !== primaryId) ?? hosted.find((h) => !h.exit && h.id !== primaryId)?.id;
      if (other) {
        setSplitDir(dir);
        setSplitId(other);
        setTabs((prev) => (prev.includes(other) ? prev : [...prev, other]));
        setFocusedSlot('split');
      } else {
        void startSession('shell', defaultCwd, { inSplit: dir });
      }
    },
    [splitDir, splitId, tabs, primaryId, hosted, startSession, defaultCwd],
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
          setPrimaryId(resumed.id);
          setFocusedSlot('primary');
          setOverlay('');
        },
      },
    }),
    [],
  );

  // Control Panel: everything from Full mode except the sidebar
  const controlItems = useMemo<ControlItem[]>(() => {
    const items: ControlItem[] = [];
    const home = status?.home ?? '';

    // 1. Live sessions
    for (const h of hosted) {
      if (h.meta.install) continue;
      items.push({
        id: `session:${h.id}`,
        group: 'Sessions',
        label: liveSessionLabel(h),
        meta: shortPath(tildePath(h.cwd, home)),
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
          label: drawer === 'changes' ? 'Hide Changes (Git diff)' : 'Changes (Git diff)',
          meta: `${modSymbol}⇧G`,
          icon: <GitCompare size={13} />,
          run: () => toggleDrawer('changes'),
        },
        {
          id: 'panel:documents',
          group: 'Session Panels',
          label: drawer === 'documents' ? 'Hide Memory & Agent Documents' : 'Memory & Agent Documents',
          meta: 'CLAUDE.md, AGENTS.md, plans',
          icon: <Brain size={13} />,
          run: () => toggleDrawer('documents'),
        },
        {
          id: 'panel:profile',
          group: 'Session Panels',
          label: drawer === 'profile' ? 'Hide Profile & Usage' : 'Profile & Usage',
          meta: 'Tokens, context, tools',
          icon: <IdCard size={13} />,
          run: () => toggleDrawer('profile'),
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
      },
      {
        id: 'view:slack',
        group: 'Workspace Views',
        label: 'Integrations (Slack)',
        meta: 'Approvals & channels',
        icon: <Plug size={13} />,
        run: () => setOverlay('slack'),
      },
      {
        id: 'view:reports',
        group: 'Workspace Views',
        label: 'Reports',
        meta: 'Board reports',
        icon: <ClipboardList size={13} />,
        run: () => setOverlay('board-reports'),
      },
      {
        id: 'view:notes',
        group: 'Workspace Views',
        label: 'Bulletin Board (Notes)',
        meta: 'Shared live notes',
        icon: <StickyNote size={13} />,
        run: () => setOverlay('board-notes'),
      },
      {
        id: 'view:work',
        group: 'Workspace Views',
        label: 'Work',
        meta: 'Work-graph projects',
        icon: <ListTodo size={13} />,
        run: () => setOverlay('board-work'),
      },
      {
        id: 'view:stats',
        group: 'Workspace Views',
        label: 'All Session Stats',
        meta: 'App-wide counters',
        icon: <BarChart3 size={13} />,
        run: () => setOverlay('stats'),
      },
      {
        id: 'view:supervisor',
        group: 'Workspace Views',
        label: 'Open Supervisor',
        meta: 'Supervise other sessions',
        icon: <Radar size={13} />,
        run: () => void openSupervisor(),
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

    const q = paletteQuery.trim().toLowerCase();
    if (!q) return items;
    return items.filter(
      (item) =>
        item.label.toLowerCase().includes(q) ||
        item.group.toLowerCase().includes(q) ||
        (item.meta && item.meta.toLowerCase().includes(q)),
    );
  }, [
    hosted,
    status,
    startable,
    defaultCwd,
    resumable,
    focusedSession,
    drawer,
    theme,
    paletteQuery,
    openSession,
    startSession,
    pickAndAddFolder,
    toggleDrawer,
    openSupervisor,
    setSettingsOpen,
    triggerSplit,
    refresh,
    setTheme,
  ]);

  useEffect(() => {
    setPaletteIndex(0);
  }, [paletteQuery, paletteOpen]);

  useEffect(() => {
    if (paletteOpen) {
      requestAnimationFrame(() => paletteInputRef.current?.focus());
    }
  }, [paletteOpen]);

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

  const renderTerminalSlot = (sessionId: string, slot: 'primary' | 'split') => {
    const h = hostedById.get(sessionId);
    if (!h) return null;
    const isFocused = focusedSlot === slot;
    const label = liveSessionLabel(h);
    return (
      <div
        key={`${slot}:${h.id}`}
        className={`rex-pane${isFocused ? ' focused' : ''}`}
        onMouseDown={() => setFocusedSlot(slot)}
      >
        {splitDir && (
          <div className="rex-pane-strip">
            <span className="rex-pane-strip-title">
              <span className={`rex-dot ${hostedState(h)}`} aria-label={STATE_LABEL[hostedState(h)]} />
              <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={12} />
              <span>{label}</span>
            </span>
            {slot === 'split' && (
              <button
                type="button"
                className="rex-tab-close"
                aria-label="Close split pane"
                title="Close split pane"
                onClick={(e) => {
                  e.stopPropagation();
                  setSplitDir(null);
                  setSplitId(null);
                  setFocusedSlot('primary');
                }}
              >
                <X size={12} />
              </button>
            )}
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
  };

  const renderOverlayBody = () => {
    if (overlay === 'history') {
      return (
        <div className="session-cockpit rex-sheet-fill">
          <JournalProvider journal={journalWithResume}>
            <JournalView active={true} />
          </JournalProvider>
        </div>
      );
    }
    if (overlay === 'slack') {
      return (
        <div className="session-cockpit rex-sheet-fill">
          <FeatureGate id={FEATURE.slack}>
            <PanesView view="slack" />
          </FeatureGate>
        </div>
      );
    }
    if (overlay === 'stats') {
      return (
        <div className="hs-stats rex-sheet-stats">
          <AppCountersList active={true} />
        </div>
      );
    }
    const boardPane = boardPanes.find((p) => p.type === overlay);
    if (boardPane) {
      return (
        <div className="session-cockpit rex-sheet-fill">
          {boardPane.render({ leaf: null, pane: { type: boardPane.type, key: overlay }, visible: true, setState: () => {}, actions: {} } as unknown as Parameters<typeof boardPane.render>[0])}
        </div>
      );
    }
    return null;
  };

  const home = status?.home ?? '';

  return (
    <div className="rex-shell" data-ui-mode="simple">
      {/* Top Bar (Titlebar = Tabs, Rex-style) */}
      <header className="rex-topbar" {...topRowProps(titleBar)}>
        <button
          type="button"
          className={`rex-icon-btn${sidebarOpen ? ' active' : ''}`}
          aria-label="Toggle sidebar"
          title={`Toggle sidebar (${modSymbol}B)`}
          {...NO_DRAG}
          onClick={() => setSidebarOpen((v) => !v)}
        >
          <PanelLeft size={15} />
        </button>

        <div className="rex-tabs" role="tablist" aria-label="Open sessions" {...NO_DRAG}>
          {tabs.map((id) => {
            const h = hostedById.get(id);
            if (!h) return null;
            const active = id === focusedSessionId;
            const label = liveSessionLabel(h);
            return (
              <div
                key={id}
                role="tab"
                aria-selected={active}
                className={`rex-tab${active ? ' active' : ''}`}
                title={`${label} — ${h.cwd}`}
                onClick={() => openSession(id)}
              >
                <span className={`rex-dot ${hostedState(h)}`} aria-label={STATE_LABEL[hostedState(h)]} />
                <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={12} />
                <span className="rex-tab-title">{label}</span>
                <button
                  type="button"
                  className="rex-tab-close"
                  aria-label={`Close tab ${label}`}
                  onClick={(e) => {
                    e.stopPropagation();
                    closeTab(id);
                  }}
                >
                  <X size={11} />
                </button>
              </div>
            );
          })}
          <button
            type="button"
            className="rex-icon-btn"
            aria-label="New session"
            title={`New session (${modSymbol}T)`}
            disabled={starting}
            onClick={(e) => openSpawnMenu(defaultCwd, e)}
          >
            <Plus size={14} />
          </button>
        </div>

        <div className="rex-topbar-tools" {...NO_DRAG}>
          <button
            type="button"
            className={`rex-icon-btn${splitDir === 'row' ? ' active' : ''}`}
            aria-label="Split right"
            title={`Split right (${modSymbol}D)`}
            disabled={!primaryId}
            onClick={() => triggerSplit('row')}
          >
            <Columns2 size={14} />
          </button>
          <button
            type="button"
            className={`rex-icon-btn${splitDir === 'col' ? ' active' : ''}`}
            aria-label="Split down"
            title={`Split down (${modSymbol}⇧D)`}
            disabled={!primaryId}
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
          <aside className="rex-sidebar" aria-label="Sessions">
            <div className="rex-sidebar-head">
              <span>Sessions</span>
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

            <div className="rex-sidebar-list">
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

              {waitingSessions.length > 0 && (
                <section className="rex-needs-section" aria-label="Needs your attention">
                  <div className="rex-needs-head">
                    <span>Needs you</span>
                    <span className="rex-needs-count">{waitingSessions.length}</span>
                  </div>
                  <ul className="rex-folder-items">
                    {waitingSessions.map((h) => {
                      const label = liveSessionLabel(h);
                      const active = h.id === focusedSessionId;
                      const detail = h.harness?.attention?.text || 'Waiting for your input';
                      return (
                        <li key={`wait:${h.id}`} className={`rex-session-row is-waiting${active ? ' active' : ''}`}>
                          <button
                            type="button"
                            className="rex-session-btn"
                            title={`${label} — ${detail}`}
                            onClick={() => openSession(h.id)}
                          >
                            <div className="rex-session-main">
                              <span className="rex-dot waiting" aria-label={STATE_LABEL.waiting} />
                              <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={13} />
                              <span className="rex-session-name">{label}</span>
                            </div>
                            <div className="rex-session-sub is-warning">{detail}</div>
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                </section>
              )}

              {folders.map((folder) => {
                const name = shortPath(tildePath(folder.path, home));
                const collapsed = collapsedFolders.has(folder.path);
                const now = Date.now();
                return (
                  <section key={folder.path} className="rex-folder" aria-label={`Folder ${folder.path}`}>
                    <div className="rex-folder-head">
                      <button
                        type="button"
                        className="rex-folder-toggle"
                        aria-expanded={!collapsed}
                        title={folder.path}
                        onClick={() => toggleFolder(folder.path)}
                      >
                        {collapsed ? <ChevronRight size={12} /> : <ChevronDown size={12} />}
                        <span className="rex-folder-name">{name}</span>
                        {folder.activeCount > 0 && <span className="rex-folder-count">{folder.activeCount}</span>}
                      </button>
                      <button
                        type="button"
                        className="rex-icon-btn"
                        aria-label={`Start session in ${name}`}
                        title={`Start session in ${name}`}
                        disabled={starting}
                        onClick={(e) => openSpawnMenu(folder.path, e)}
                      >
                        <Plus size={12} />
                      </button>
                    </div>
                    {!collapsed && folder.sessions.length > 0 && (
                      <ul className="rex-folder-items">
                        {folder.sessions.map(({ session: h, branchTag }) => {
                          const state = hostedState(h);
                          const label = liveSessionLabel(h);
                          const active = h.id === focusedSessionId;
                          const agent = isAgentProfile(h);
                          const waiting = needsYou(h) || state === 'waiting';
                          const summary = agent && !h.exit && state === 'working' ? sessionSummary(h, now) : null;
                          const activeSubs = (h.subagents ?? []).filter((s) => subagentActive(s, now)).length;
                          const subLine = waiting
                            ? h.harness?.attention?.text || 'Waiting for your input'
                            : summary?.text || summary?.lead || '';
                          const showSecondLine = agent && (!!subLine || !!branchTag);
                          const metaText = h.exit
                            ? state === 'failed'
                              ? 'failed'
                              : 'done'
                            : activeSubs > 0
                              ? `+${activeSubs}`
                              : agent && state === 'working'
                                ? runningFor(h.harness?.since || h.started, now)
                                : '';

                          return (
                            <li
                              key={h.id}
                              className={`rex-session-row${active ? ' active' : ''}${h.exit ? ' exited' : ''}${waiting ? ' is-waiting' : ''}${!agent ? ' is-shell' : ''}`}
                            >
                              <button
                                type="button"
                                className="rex-session-btn"
                                title={`${label} (${STATE_LABEL[state]})${branchTag ? ` · ${branchTag}` : ''}`}
                                onClick={() => openSession(h.id)}
                              >
                                <div className="rex-session-main">
                                  <span className={`rex-dot ${state}`} aria-label={STATE_LABEL[state]} />
                                  <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={agent ? 13 : 12} />
                                  <span className="rex-session-name">{label}</span>
                                  {metaText && <span className="rex-session-meta">{metaText}</span>}
                                </div>
                                {showSecondLine && (
                                  <div className={`rex-session-sub${waiting ? ' is-warning' : ''}`}>
                                    {branchTag && (
                                      <span className="rex-branch-tag" title={`Worktree / branch: ${branchTag}`}>
                                        <GitBranch size={10} />
                                        <span>{branchTag}</span>
                                      </span>
                                    )}
                                    {subLine && <span className="rex-session-sub-text">{subLine}</span>}
                                  </div>
                                )}
                              </button>
                              <button
                                type="button"
                                className="rex-tab-close rex-session-close"
                                aria-label={h.exit ? `Remove ${label}` : `Stop ${label}`}
                                title={h.exit ? 'Remove ended session' : 'Stop session'}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void stopOrForgetSession(h);
                                }}
                              >
                                <X size={11} />
                              </button>
                            </li>
                          );
                        })}
                      </ul>
                    )}
                  </section>
                );
              })}

              {folders.length === 0 && !consentNeeded && (
                <div className="rex-sidebar-empty">
                  No active sessions yet. Add a folder or press <strong>{modSymbol}T</strong> to launch an agent or
                  terminal.
                </div>
              )}
            </div>
          </aside>
        )}

        {/* Main Terminal Stage */}
        <main className="rex-stage">
          {primaryId && hostedById.has(primaryId) ? (
            <div className={`rex-panes ${splitDir ?? 'row'}`}>
              {renderTerminalSlot(primaryId, 'primary')}
              {splitDir && splitId && hostedById.has(splitId) && renderTerminalSlot(splitId, 'split')}
            </div>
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
                  <SessionProfile session={focusedSession} active={true} usageOpen={usageOpen} onUsageOpen={setUsageOpen} />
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
