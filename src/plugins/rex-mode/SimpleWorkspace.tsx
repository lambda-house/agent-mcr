import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Columns2,
  Folder,
  FolderPlus,
  GitCompare,
  History,
  LayoutGrid,
  Moon,
  PanelLeft,
  Plus,
  Rows2,
  Search,
  Sun,
  Terminal,
  X,
} from 'lucide-react';
import { Button, Menu, keepSame } from '@lambda-house/ui';
import TerminalPane from '../../components/TerminalPane';
import ChangesPane from '../../components/ChangesPane';
import AgentMark from '../../components/AgentMark';
import { needsYou } from '../../components/SessionRow';
import {
  harnessApi,
  hostedState,
  liveSessionLabel,
  notAllowed,
  shortPath,
  STATE_LABEL,
  tildePath,
  type HarnessStatus,
  type Hosted,
  type Resumable,
} from '../../utils/harness';
import { NO_DRAG, topRowProps, type TitleBar } from '../../utils/windowChrome';
import { pickDirectory } from '../../utils/tauri';
import { PLATFORM } from '../../utils/platform';
import { useStore } from '../../store';
import { useRexMode } from './store';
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

interface PaletteItem {
  id: string;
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
 * - Top bar = tabs for open sessions + 1-click switch back to Full UI
 * - Clean terminal stage with single pane or 2-pane split (right / down)
 * - On-demand Changes drawer (Cmd+Shift+G) and Quick Palette (Cmd+K)
 */
export default function SimpleWorkspace({ titleBar }: SimpleWorkspaceProps) {
  const setRexEnabled = useRexMode((s) => s.setEnabled);
  const theme = useStore((s) => s.theme);
  const setTheme = useStore((s) => s.setTheme);

  const [status, setStatus] = useState<HarnessStatus | null>(null);
  const [hosted, setHosted] = useState<Hosted[]>([]);
  const [resumable, setResumable] = useState<Resumable[]>([]);
  const [pinned, setPinned] = useState<string[]>(readPinned);
  const [consentNeeded, setConsentNeeded] = useState(false);
  const [error, setError] = useState('');
  const [starting, setStarting] = useState(false);

  // Rex layout state: sidebar, open tabs, primary & optional split pane, Changes drawer, Quick Palette
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [tabs, setTabs] = useState<string[]>([]);
  const [primaryId, setPrimaryId] = useState<string | null>(null);
  const [splitDir, setSplitDir] = useState<'row' | 'col' | null>(null);
  const [splitId, setSplitId] = useState<string | null>(null);
  const [focusedSlot, setFocusedSlot] = useState<'primary' | 'split'>('primary');
  const [changesOpen, setChangesOpen] = useState(false);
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

  // Load recent resumable sessions when palette opens or on empty state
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

  // Group live sessions by folder (simple, flat — no hidden/noise/hierarchy machinery)
  const folders = useMemo(() => {
    const map = new Map<string, Hosted[]>();
    for (const dir of pinned) map.set(dir, []);
    for (const h of hosted) {
      if (h.meta.install) continue;
      const list = map.get(h.cwd) ?? [];
      list.push(h);
      map.set(h.cwd, list);
    }
    return [...map.entries()].map(([path, sessions]) => ({
      path,
      sessions: [...sessions].sort((a, b) => Number(!!a.exit) - Number(!!b.exit) || b.started - a.started),
    }));
  }, [hosted, pinned]);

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

  // Quick Palette items
  const paletteItems = useMemo<PaletteItem[]>(() => {
    const items: PaletteItem[] = [];
    for (const h of hosted) {
      if (h.meta.install) continue;
      items.push({
        id: `session:${h.id}`,
        label: liveSessionLabel(h),
        meta: shortPath(tildePath(h.cwd, status?.home ?? '')),
        icon: <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={13} />,
        run: () => openSession(h.id),
      });
    }
    for (const p of startable) {
      items.push({
        id: `new:${p.id}`,
        label: `New ${p.id === 'shell' ? 'Terminal' : p.label}`,
        meta: defaultCwd ? shortPath(tildePath(defaultCwd, status?.home ?? '')) : 'Choose folder',
        icon: <AgentMark profile={p.id} size={13} />,
        run: () => void startSession(p.id, defaultCwd),
      });
    }
    for (const r of resumable.slice(0, 8)) {
      items.push({
        id: `resume:${r.id}`,
        label: `Resume: ${r.title || r.agent}`,
        meta: shortPath(tildePath(r.cwd, status?.home ?? '')),
        icon: <History size={13} />,
        run: () => void startSession('', r.cwd, { resume: r.id }),
      });
    }
    items.push(
      {
        id: 'action:sidebar',
        label: sidebarOpen ? 'Hide Sidebar' : 'Show Sidebar',
        meta: `${modSymbol}B`,
        icon: <PanelLeft size={13} />,
        run: () => setSidebarOpen((v) => !v),
      },
      {
        id: 'action:split-right',
        label: 'Split Pane Right',
        meta: `${modSymbol}D`,
        icon: <Columns2 size={13} />,
        run: () => triggerSplit('row'),
      },
      {
        id: 'action:split-down',
        label: 'Split Pane Down',
        meta: `${modSymbol}⇧D`,
        icon: <Rows2 size={13} />,
        run: () => triggerSplit('col'),
      },
      {
        id: 'action:changes',
        label: changesOpen ? 'Hide Git Changes' : 'Show Git Changes',
        meta: `${modSymbol}⇧G`,
        icon: <GitCompare size={13} />,
        run: () => setChangesOpen((v) => !v),
      },
      {
        id: 'action:theme',
        label: theme === 'dark' ? 'Switch to Light Theme' : 'Switch to Dark Theme',
        icon: theme === 'dark' ? <Sun size={13} /> : <Moon size={13} />,
        run: () => setTheme(theme === 'dark' ? 'light' : 'dark'),
      },
      {
        id: 'action:full-ui',
        label: 'Switch to Full Agent MCR UI',
        meta: `${modSymbol}⇧M`,
        icon: <LayoutGrid size={13} />,
        run: () => setRexEnabled(false),
      },
    );

    const q = paletteQuery.trim().toLowerCase();
    if (!q) return items;
    return items.filter(
      (item) => item.label.toLowerCase().includes(q) || (item.meta && item.meta.toLowerCase().includes(q)),
    );
  }, [
    hosted,
    status?.home,
    startable,
    defaultCwd,
    resumable,
    sidebarOpen,
    changesOpen,
    theme,
    paletteQuery,
    openSession,
    startSession,
    triggerSplit,
    setTheme,
    setRexEnabled,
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

      if (e.key === 'Escape' && paletteOpen) {
        e.preventDefault();
        e.stopPropagation();
        setPaletteOpen(false);
        return;
      }
      if (!mod || e.altKey) return;

      const claim = () => {
        e.preventDefault();
        e.stopPropagation();
      };

      if (e.shiftKey && key === 'm') {
        claim();
        setRexEnabled(false);
      } else if ((!e.shiftKey && key === 'k') || (e.shiftKey && key === 'p')) {
        claim();
        setPaletteQuery('');
        setPaletteOpen((v) => !v);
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
        setChangesOpen((v) => !v);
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
  }, [paletteOpen, setRexEnabled, startable, startSession, defaultCwd, triggerSplit, focusedSessionId, closeTab, tabs, openSession]);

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
            className={`rex-icon-btn${changesOpen ? ' active' : ''}`}
            aria-label="Toggle git changes"
            title={`Git changes (${modSymbol}⇧G)`}
            disabled={!focusedSession}
            onClick={() => setChangesOpen((v) => !v)}
          >
            <GitCompare size={14} />
          </button>
          <button
            type="button"
            className="rex-icon-btn"
            aria-label="Command palette"
            title={`Command palette (${modSymbol}K)`}
            onClick={() => {
              setPaletteQuery('');
              setPaletteOpen(true);
            }}
          >
            <Search size={14} />
          </button>
          <button
            type="button"
            className="rex-mode-btn"
            aria-label="Switch to Full UI"
            title={`Switch to Full Agent MCR UI (${modSymbol}⇧M)`}
            onClick={() => setRexEnabled(false)}
          >
            <LayoutGrid size={12} />
            <span>Full UI</span>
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

              {folders.map((folder) => {
                const name = shortPath(tildePath(folder.path, home));
                return (
                  <section key={folder.path} className="rex-folder" aria-label={`Folder ${folder.path}`}>
                    <div className="rex-folder-head">
                      <span className="rex-folder-name" title={folder.path}>
                        <Folder size={12} />
                        <span>{name}</span>
                      </span>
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
                    {folder.sessions.length > 0 && (
                      <ul className="rex-folder-items">
                        {folder.sessions.map((h) => {
                          const state = hostedState(h);
                          const label = liveSessionLabel(h);
                          const active = h.id === focusedSessionId;
                          return (
                            <li
                              key={h.id}
                              className={`rex-session-row${active ? ' active' : ''}${h.exit ? ' exited' : ''}`}
                            >
                              <button
                                type="button"
                                className="rex-session-btn"
                                title={`${label} (${STATE_LABEL[state]})`}
                                onClick={() => openSession(h.id)}
                              >
                                <span className={`rex-dot ${state}`} aria-label={STATE_LABEL[state]} />
                                <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={13} />
                                <span className="rex-session-name">{label}</span>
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
                    <kbd>{modSymbol}K</kbd>Palette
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
                    <kbd>{modSymbol}⇧M</kbd>Full UI
                  </span>
                </div>
              </div>
            </div>
          )}

          {/* On-demand Changes Drawer */}
          {changesOpen && focusedSession && (
            <aside className="rex-drawer" aria-label="Git changes">
              <div className="rex-drawer-head">
                <span>Changes</span>
                <button
                  type="button"
                  className="rex-icon-btn"
                  aria-label="Close changes"
                  onClick={() => setChangesOpen(false)}
                >
                  <X size={14} />
                </button>
              </div>
              <div className="rex-drawer-body">
                <ChangesPane session={focusedSession} active={true} />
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

      {/* Quick Palette (Cmd+K) */}
      {paletteOpen && (
        <div
          className="rex-palette-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Command palette"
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
                placeholder="Jump to session, start agent, resume, or run action…"
                aria-label="Search commands and sessions"
                value={paletteQuery}
                onChange={(e) => setPaletteQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'ArrowDown') {
                    e.preventDefault();
                    setPaletteIndex((i) => Math.min(i + 1, Math.max(0, paletteItems.length - 1)));
                  } else if (e.key === 'ArrowUp') {
                    e.preventDefault();
                    setPaletteIndex((i) => Math.max(i - 1, 0));
                  } else if (e.key === 'Enter' && paletteItems[paletteIndex]) {
                    e.preventDefault();
                    const chosen = paletteItems[paletteIndex];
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
              {paletteItems.map((item, idx) => (
                <button
                  key={item.id}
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
              ))}
              {paletteItems.length === 0 && <div className="rex-palette-empty">No matching sessions or commands.</div>}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
