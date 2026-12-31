import { incident, useIncidentState, useVisibleIncident } from '../utils/incidents';
import { basename as base, isAbsolutePath } from '../utils/paths';
import { type DragEvent, memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from 'react';
import { ArrowLeft, ArrowRight, Brain, Check, ChevronDown, ChevronRight, Copy, CornerDownRight, Eraser, Eye, EyeOff, Folder, FolderOpen, FolderPlus, GitCompare, History, IdCard, Link2, ListChecks, ListTree, MoreHorizontal, Network, Palette, Play, Plus, Radar, RotateCw, Search, Settings, ShieldQuestion, ShieldCheck, ShieldOff, SquareDashed, Terminal, Unlink, Users, X } from 'lucide-react';
import { Button, Dialog, Menu, keepSame, type MenuItem } from '@lambda-house/ui';
import { LayoutView, Pane, PaneMenu, PaneTitle, ShellTools, closeLeaf, findLeaf, leaves as leavesOf, splitLeaf, usePaneTypes, type Layout, type LayoutNode, type PaneContext, type PaneRef, type PaneType } from '@lambda-house/workbench';
import type { ConversationDrafts } from './ConversationComposer';
import { LiveSession, ViewSwitchPlace, ViewSwitchScope, type ReadingPlaces } from './LiveConversation';
import TerminalPane, { keep } from './TerminalPane';
import type { AskSetup } from './TaskCopyDialog';
import AgentMark from './AgentMark';
import SessionProfile from './SessionProfile';
import { readSidePane, saveSidePane, type SidePane } from '../utils/sidePane';
import ChangesPane from './ChangesPane';
import TimelinePane from './TimelinePane';
import { DocumentsPane } from './SessionDocuments';
import CockpitPanel, { SessionBoard, useCockpit } from './CockpitPanel';
import NeedsList, { NeedsButton } from './NeedsList';
import { boardCounts, ROOT_PART } from '../utils/cockpit';
import { marksKey, needsList } from '../utils/needs';
import { EarlierOffer, Welcome } from './Welcome';
import { AgentInstall, InstallRun, agentToCheck } from './AgentInstall';
import { agentLabel, agentProgram, agents as knownAgents, isCheckedProgram, offered } from '../utils/agents';
import { useSessionsView } from '../sessionsView';
import { MemoryCard } from './MemoryCard';
import { cacheClass, indexedSession, useSessionMetrics } from './SessionMetrics';
import { EarlierRow, HostedRow, hostedDetail, needsYou, ProgramLine } from './SessionRow';
import { RowReferences } from './RowReferences';
import UpdateBar from './UpdateBar';
import { LiveUnitTile, MemberLine, memberNotes, unitFolders, unitGroups, unitSeat } from './units/LiveUnit';
import UnitRuns from './units/UnitRuns';
import { useDrafts } from './units/UnitDrafts';
import { UnitDraftHost } from './units/UnitStart';
import { refreshWork } from './WorkPane';
import { loadSavedUnit, localBinding, repositoryContexts, roleGaps, sessionContext, trustNotice, unitRuntime, whoRuns, type Binding, type SavedUnit } from './units/runtime';
import { UpdateRun } from './UpdateRun';
import { isUpdateInstall, sessionResolver, branchRequest, keptWorktreeNote, heldCheckoutNote, agentProfileLabel, agentProfileTitle, startAsksText, type StartAsks, canRestart, clearableHold, directorySections, ENDED_ROW_GRACE_MS, endedExecutor, FILE_WATCHERS_TITLE, fileWatchersText, folderVisibility, HIDDEN_REASON, type HiddenReason, executorsBelow, HARNESS_PREFERENCES_CHANGED, AGENTS_CHECKED, harnessApi, LEGACY_SERVICE_HINT, SESSIONS_MOVED, hostedState, isSupervisor, liveSessionLabel, type NeedLinks, maybeOpenElsewhere, notAllowed, relationRows, runningFor, sectionFolders, sessionTree, SESSION_DRAG_TYPE, sessionReference, sessionSummary, shellHealth, shortPath, showHostedRow, STATE_LABEL, storeNoticeLines, subagentActive, subfolderTag, supervisorChoices, tildePath, type AgentCheck, type HarnessStatus, type OnBranch, type RelationRow, type Hosted, type Resumable } from '../utils/harness';
import { runningSession } from '../utils/runningSession';
import { useStore } from '../store';
import { adoptColour, colourSession, ownColour, shownColour, TILE_COLOUR_LABEL, TILE_COLOURS, type TileColour } from '../utils/tileColours';
import { EMPTY_HISTORY, renamed, step, visit } from '../utils/liveHistory';
import { liveNav } from '../utils/liveNav';
import { useReferenceMatchers } from '../utils/referenceLinks';
import { PLATFORM } from '../utils/platform';
import { CUSTOM_PANE, SESSION_PANE, addSlot, clearItems, findLeafByItem, isSlot, itemOf, newPaneId, paneOf, presetLayout, moveSessionsInLayout, removeSessionFromLayout, setLeafItem, slotsOf, type LayoutPreset, type PaneItem } from '../utils/paneLayout';
import { EMPTY_PANE, LIST_MIN_WIDTH, LIVE_LIST, useSessionsLayout } from '../sessionsLayout';
import { PanelChoices } from './PanesView';
import { pickDirectory, isTauri } from '../utils/tauri';
import { isHeldRefusal, useBannerHold, type BannerSnapshot } from '../utils/bannerHold';
import { formatAge } from '../utils/agent';
import { pluginRegistry, usePluginVersion, type LiveControllerContext } from '../plugins';
import '../styles/harness.css';
import { CHANNEL_LABEL, FEATURE, featuresApi, useFeature, useFeatures, type Channel } from '../utils/features';
import { ChannelBadge } from './ChannelBadge';
import { formatSessionTitle, sessionApi, type Session } from '../utils/sessions';

/** A plugin's start of an agent that is not installed (MCR-281): the plugin gets the error */
class AgentMissing extends Error {}

/** A start that found its agent missing (MCR-281): what to start once it is installed; `supervisor` for a new executor, `root` for the Supervisor itself */
interface MissingStart { agent: string; profile: string; cwd: string; resume: string; supervisor?: string; root?: boolean; check?: AgentCheck; plan?: boolean; onBranch?: OnBranch }

/** Whether `agent` may start in `folder` (MCR-281); null when the check could not be asked, which never stops a start */
const askAgent = (agent: string, folder: string) => Promise.resolve().then(() => harnessApi.agentReady(agent, folder)).catch(() => null);

const err = (e: unknown) => e instanceof Error ? e.message : String(e);
/** The install panels of stopped starts, counted: each stopped start has its own */
let panelCount = 0;
const panelKeys = new WeakMap<object, number>();
const PINNED_KEY = 'hs-dirs';
/** An earlier conversation's agent, as its rows and buttons name it: its label, Claude Code's short */
const agentShort = (agent: string) => agentLabel(agent).replace(/^Claude Code$/, 'Claude');
/** Folders with only history shown before "more" is asked for. */
const HISTORY_FOLDERS = 6;
const BACK_KEYS = PLATFORM === 'macos' ? '⌘[' : 'Alt+Left';
const FORWARD_KEYS = PLATFORM === 'macos' ? '⌘]' : 'Alt+Right';
/** A running session of an agent that takes tasks: it may have executors and a supervisor (`agents[]`, MCR-406) */
const isAgent = (h: Hosted) => !h.exit && knownAgents().some(a => a.takesTasks && a.id === (h.harness?.profile || h.meta.profile || ''));
/** Shift+Enter types a new line rather than sending (PR #77): the agents whose input box was checked to take it */
const NEW_LINE_ON_SHIFT_ENTER: readonly string[] = ['claude', 'codex', 'qwen'];
const newLineOnShiftEnter = (h: Hosted) => !h.exit && NEW_LINE_ON_SHIFT_ENTER.includes(h.harness?.profile || h.meta.profile || '');
/** A session title this wide or narrower shows Changes, Memory and Profile as icons */
const NARROW_TITLE = 560;
/**
 * A session pane's title. It measures itself rather than be a CSS container: in an engine that gives a
 * container layout containment, the ⋯ menu's `position: fixed` would count from the title.
 */
function SessionTitle({ children }: { children: ReactNode }) {
  const header = useRef<HTMLElement>(null);
  const [narrow, setNarrow] = useState(false);
  useLayoutEffect(() => {
    const el = header.current!;
    // No width: not laid out (a hidden pane), so nothing to decide yet
    const measure = () => { if (el.offsetWidth) setNarrow(el.offsetWidth <= NARROW_TITLE); };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return <header ref={header} className={`hs-pane-title ${narrow ? 'narrow' : ''}`}>{children}</header>;
}
const EMPTY_TITLES: Record<string, string> = {};
/** A failed read of the earlier sessions is tried once more after this long (MCR-251 S4) */
export const EARLIER_RETRY_MS = 3000;
const rowUsesClock = (h: Hosted, session?: Session) => {
  if (h.exit) return true;
  const t = h.harness;
  // The state mark of a working or idle row says since when
  const hasAge = t?.state === 'working' || t?.state === 'idle' || (t?.state === 'waiting' && (t.status?.trim() || t.lastMessage?.trim()));
  return !!(hasAge || h.waits?.length || h.shells?.length || h.subagents?.some(a => !a.finished) || session?.context?.cacheAt);
};

/** The pane beside a terminal */

interface Action { label: string; icon: React.ReactNode; run: () => void; title?: string; disabled?: boolean;
  /** A second line below the label: what the choice is */
  detail?: string;
  /** The first action of a named group: a rule and the group's name stand above it */
  group?: string;
  /** A rule stands above it: it belongs to no group before it */
  apart?: boolean;
  /** About what the person saw when the menu opened: shown only if it was there then, and run as it was then */
  asOpened?: boolean }
/** An agent's name in a menu, with its channel when it is not stable (features.rs: a badge, never a switch) */
const withChannel = (label: string, channel: Channel | undefined) => channel && channel !== 'stable' ? `${label} · ${CHANNEL_LABEL[channel]}` : label;

/** A button whose actions open as a menu: the "…" of a session row, the "+" of a folder. */
function RowMenu({ label, actions, icon, title = 'Actions', className = 'hs-actions', buttonClassName, disabled = false, onOpen }: { onOpen?: () => void; label: string; actions: Action[] | (() => Action[]); icon?: React.ReactNode; title?: string; className?: string; buttonClassName?: string; disabled?: boolean }) {
  const [at, setAt] = useState<{ top: number; right: number } | null>(null);
  const opened = useRef<Action[]>([]);
  const wrap = useRef<HTMLSpanElement>(null);
  const list = () => typeof actions === 'function' ? actions() : actions;
  const toggle = (e: React.MouseEvent<HTMLButtonElement>) => {
    opened.current = list().filter(a => a.asOpened);
    if (!at) onOpen?.();
    // Fixed position: the list scrolls and would clip a menu placed inside it
    const box = e.currentTarget.getBoundingClientRect();
    setAt(at ? null : { top: box.bottom + 2, right: Math.max(4, window.innerWidth - box.right) });
  };
  return <span className={className} ref={wrap}>
    <button type="button" className={buttonClassName} aria-haspopup="menu" aria-expanded={!!at} aria-label={label} title={title} disabled={disabled} onClick={toggle}>{icon ?? <MoreHorizontal size={14}/>}</button>
    {at && <Menu label={label} at={at} anchorRef={wrap} onClose={() => setAt(null)}
      items={list().filter(a => !a.asOpened || opened.current.some(o => o.label === a.label)).flatMap((a): MenuItem[] => [
        // The Menu has no heading of its own: an item nobody can choose names the group
        ...(a.group ? ['separator' as const, { key: `group-${a.group}`, label: <span className="hs-menu-group">{a.group}</span>, disabled: true, onSelect: () => {} }] : a.apart ? ['separator' as const] : []),
        { key: a.label, label: a.detail ? <span className="hs-menu-two"><span>{a.label}</span><small>{a.detail}</small></span> : a.label, title: a.title, icon: a.icon, disabled: a.disabled, onSelect: () => {
          // The latest action of that name: a memoized row's menu still acts on the current Live state
          const current = a.asOpened ? opened.current.find(o => o.label === a.label) : typeof actions === 'function' ? actions().find(next => next.label === a.label) : a;
          current?.run();
        } }])}/>}
  </span>;
}

/** Never fails: a start waits for no answer, and without one nothing is shown */
const readStartAsks = (profiles: string[], folder: string): Promise<Record<string, StartAsks | null> | null> =>
  Promise.resolve().then(() => harnessApi.startAsks(profiles, folder)).then(asks => asks ?? null, () => null);

/** What is known to ask in a new session of `profile` in `folder`; none while there is no folder, or no answer for these two */
function useStartAsks(folder: string, profile: string): StartAsks | null {
  const [told, setTold] = useState<StartAsks | null>(null);
  useEffect(() => {
    setTold(null);
    if (!folder || !profile) return;
    let current = true;
    void readStartAsks([profile], folder).then(asks => { if (current) setTold(asks?.[profile] ?? null); });
    return () => { current = false; };
  }, [folder, profile]);
  return told;
}

/** The 8 choices of a tile's colour, shown under its row by "Colour…"; a pick or Escape closes it. */
function ColourStrip({ label, value, onPick, onClose }: { label: string; value: TileColour | 'none'; onPick: (c: TileColour | 'none') => void; onClose: () => void }) {
  const group = useRef<HTMLDivElement>(null);
  useEffect(() => { group.current?.querySelector<HTMLButtonElement>('[aria-checked="true"]')?.focus(); }, []);
  return <div ref={group} className="hs-tile-colours" role="radiogroup" aria-label={`Colour for ${label}`}
    onKeyDown={e => { if (e.key === 'Escape') { e.stopPropagation(); onClose(); } }}>
    {(['none', ...TILE_COLOURS] as const).map(c => <button key={c} type="button" role="radio" aria-checked={c === value} aria-label={TILE_COLOUR_LABEL[c]} title={TILE_COLOUR_LABEL[c]} onClick={() => onPick(c)}>
      <span className="hs-swatch" data-colour={c}/>
    </button>)}
  </div>;
}

/** A coloured tile's class and `--tile` variable, or nothing. */
const tileStyle = (colour?: TileColour) => colour ? { '--tile': `var(--tag-${colour})` } as React.CSSProperties : undefined;

type RowHandlers = {
  select: (id: string) => void;
  reference: (h: Hosted) => string;
  actions: (h: Hosted) => Action[];
  connect: (id: string, supervisorId: string) => void;
  cancelBinding: () => void;
  colour: (h: Hosted, colour: TileColour | 'none') => void;
  stopColouring: () => void;
};

interface LiveSessionRowProps {
  memberLine?: string;
  h: Hosted;
  depth: number;
  executors: number;
  section: string;
  elsewhereCwd?: string;
  elsewhereLabel: string;
  home: string;
  label: string;
  selected: boolean;
  copied: boolean;
  peerNames: string;
  supervisorName: string;
  session?: Session;
  /** What its board holds, as two numbers: an object would be a new one at every read and redraw every row */
  boardEntries: number;
  boardNeeds: number;
  /** A shared clock tick invalidates only rows with time-dependent indicators. */
  clock: number;
  choices: { here: [string, string][]; elsewhere: [string, string][] } | null;
  /** The tile's colour as shown (its own or inherited), its own colour, and whether its colour strip is open */
  colour?: TileColour;
  ownColour?: TileColour;
  colouring: boolean;
  handlers: RowHandlers;
}

/** How long a confirmed lead may take to reach the list and still be shown in the pane that asked */
const LEAD_WAIT_MS = 10_000;
/** The unit dialog: a project's runs, or the wait for the binding the service holds for them */
type UnitDialog = { view: 'runs'; binding: Binding; run?: string; bases?: string[]; fresh?: number; unread?: string } | { view: 'wait' };
/** What a unit's lead does first, for the menus: a start asks nothing more (MCR-676) */
const UNIT_START = 'Starts the lead for this folder at once. It says how the unit works and asks you for the task. Local only: nothing is pushed or merged.';
/** Row props describe one session so a selection only changes the old and new rows. */
const LiveSessionRow = memo(function LiveSessionRow({
  h, memberLine, depth, executors, section, elsewhereCwd, elsewhereLabel, home, label, selected, copied,
  peerNames, supervisorName, session, boardEntries, boardNeeds, choices, colour, ownColour, colouring, handlers,
}: LiveSessionRowProps) {
  const now = Date.now();
  const choice = ([id, text]: [string, string]) => <option key={id} value={id}>{text}</option>;
  const drag = (e: DragEvent<HTMLButtonElement>) => {
    e.dataTransfer.setData(SESSION_DRAG_TYPE, h.id);
    e.dataTransfer.setData('text/plain', handlers.reference(h));
    e.dataTransfer.effectAllowed = 'copy';
  };
  if (memberLine && !choices && !colouring) {
    const notes = memberNotes(h);
    return <li className={`hs-unit-member${selected ? ' selected' : ''}${colour ? ' tagged' : ''}`} style={tileStyle(colour)}>
      <button type="button" className="hs-item" onClick={() => handlers.select(h.id)} title={[`${label} · ${memberLine}`, notes].filter(Boolean).join('\n')}
        draggable={!h.exit} onDragStart={drag}>
        <MemberLine h={h} session={session} line={memberLine} notes={notes}/>
      </button>
      <RowMenu label={`Actions for ${label}`} actions={() => handlers.actions(h)}/>
    </li>;
  }
  const sub = subfolderTag(section, h.cwd, sessionTree(h));
  const state = hostedState(h);
  const role = executors ? 'is-supervisor' : '';
  const works = h.harness?.supervisor ? 'is-executor' : '';
  const detail = hostedDetail(h, copied ? 'reference copied' : '');
  const subs = (h.subagents ?? []).filter(a => !a.finished);
  const shells = h.exit ? [] : h.shells ?? [];
  const watchers = h.exit ? 0 : h.fileWatchers ?? 0;
  return <li key={h.id} style={depth || colour ? { ...(depth ? { ['--level' as string]: Math.min(depth, 4) } : {}), ...tileStyle(colour) } : undefined} data-depth={depth || undefined}
    className={['hs-row', selected ? 'selected' : '', colour ? 'tagged' : '', needsYou(h) ? 'needs-you' : '', !needsYou(h) && (state === 'idle' || h.exit) && !shells.length ? 'idle' : '', cacheClass(h, session, now), role, works, depth ? 'hs-nested' : ''].filter(Boolean).join(' ')}>
    <button className="hs-item" onClick={() => handlers.select(h.id)}
      draggable={!h.exit} onDragStart={drag}
      title={`${STATE_LABEL[state]} · pid ${h.pid ?? '?'}\n${h.argv.join(' ')}\n${h.cwd}${h.peers?.length ? `\nIn contact with: ${peerNames}` : ''}${h.exit ? '' : '\nDrag into a terminal to point its agent at this session'}`}>
      <HostedRow workOutside hosted={h} label={label} session={session} detail={detail} board={boardEntries ? { entries: boardEntries, needs: boardNeeds } : undefined}
        before={works && <span className="hs-rel executor" title={`Executor of ${supervisorName}${depth > 4 ? ` · level ${depth}` : ''}`} aria-label="Executor"><CornerDownRight size={11}/>{depth > 4 ? depth : ''}</span>}
        after={<>
          {executors > 0 && <span className="hs-rel supervisor" title={`Supervises ${executors} executor${executors > 1 ? 's' : ''}`} aria-label={`Supervisor of ${executors}`}><Network size={11}/>{executors}</span>}
          {/* What the launch wrote on the session: a mark to read, and no right to anything (MCR-670) */}
          {h.meta.unitRun && <span className="hs-rel unit" title={`Unit run ${h.meta.unitRun.slice(0, 8)} · ${unitSeat(h.meta.unitMember)}, as its launch recorded it`} aria-label={`Unit ${unitSeat(h.meta.unitMember)}`}><Users size={11}/>{unitSeat(h.meta.unitMember)}</span>}
        </>}
        // A separate line keeps the name's ellipsis from cutting the tag (MCR-133).
        under={<>
          {elsewhereCwd !== undefined && <small className="hs-under" title={elsewhereCwd}>under {elsewhereLabel} · {shortPath(tildePath(elsewhereCwd, home))}</small>}
          {sub && <small className="hs-under"><span className="hs-rel subdir" title={`Works in ${sub.path}`}>{sub.tag}</span></small>}
        </>}/>
    </button>
    {/* Out of sight until the row is pointed at or the button has the keyboard: the meters stand where it stood */}
    <RowMenu label={`Actions for ${label}`} actions={() => handlers.actions(h)}/>
    <RowReferences hosted={h} label={label}/>
    {choices !== null && <form className="hs-bind" aria-label={`Connect ${label} to a supervisor`} onSubmit={e => e.preventDefault()}>
      <select aria-label="Supervisor" autoFocus defaultValue="" onChange={e => { if (e.target.value) handlers.connect(h.id, e.target.value); }}>
        <option value="" disabled>{choices.here.length + choices.elsewhere.length ? 'Works for…' : 'No other agent session is running'}</option>
        {/* Two groups stand in for a separator, which a native select does not draw in every WebKit; one group alone needs no heading */}
        {choices.here.length > 0 && choices.elsewhere.length > 0
          ? <><optgroup label="This folder">{choices.here.map(choice)}</optgroup><optgroup label="Other folders">{choices.elsewhere.map(choice)}</optgroup></>
          : [...choices.here.map(choice), ...choices.elsewhere.map(choice)]}
      </select>
      <Button variant="secondary" size="xs" onClick={() => handlers.cancelBinding()}>Cancel</Button>
    </form>}
    {colouring && <ColourStrip label={label} value={ownColour ?? 'none'} onPick={c => handlers.colour(h, c)} onClose={() => handlers.stopColouring()}/>}
    {shells.length + watchers > 0 && <ul className="hs-subs hs-shells" aria-label={`Running shells of ${label}`}>
      {shells.map(sh => {
        const health = shellHealth(sh, now);
        const quiet = health === 'quiet' ? runningFor(sh.quietSince ?? now, now) : '';
        const why = health === 'stopped' ? 'Suspended: it is not running until it is continued.'
          : health === 'quiet' ? `No processor use for ${quiet}: it may be waiting (the network, a lock, a sleep) or stuck.`
          : 'Using the processor: alive.';
        return <li key={sh.pid} className={health} title={`${sh.command}\npid ${sh.pid} · running for ${runningFor(sh.started, now)}${sh.cpu !== undefined ? ` · ${sh.cpu < 10 ? sh.cpu.toFixed(1) : Math.round(sh.cpu)}s of processor time` : ''}\n${why}`}>
          <Terminal size={11} aria-label={`${health} shell`}/>
          <span className="hs-item-text"><strong>{sh.command}</strong></span>
          <small>{health === 'stopped' ? 'stopped · ' : quiet ? `quiet ${quiet} · ` : ''}{runningFor(sh.started, now)}</small>
        </li>;
      })}
      {watchers > 0 && <li className="helpers" title={FILE_WATCHERS_TITLE}>{fileWatchersText(watchers)}</li>}
    </ul>}
    {subs.length > 0 && <ul className="hs-subs" aria-label={`Subagents of ${label}`}>
      {subs.map(a => {
        const live = subagentActive(a, now);
        return <li key={a.id} className={live ? 'active' : ''} title={[a.agentType, a.model, live ? 'active' : `quiet, last activity ${formatAge(a.lastActivity)}`, `started ${formatAge(a.started)}`].filter(Boolean).join(' · ')}>
          <span className={`hs-dot ${live ? 'working' : ''}`} aria-label={live ? 'active' : 'quiet'}/>
          <span className="hs-item-text"><strong>{a.description || `Subagent ${a.id.slice(0, 8)}`}</strong></span>
        </li>;
      })}
    </ul>}
  </li>;
});

/**
 * Whether a pane body is on screen with some size: only then does its terminal attach (MCR-140).
 * The Cockpit can push the Supervisor's terminal offscreen or squeeze it to zero height while
 * its pane stays shown. While the window is hidden the last answer stands (background WebKit
 * can report an empty viewport); it is asked again when the window comes back.
 */
function useOnScreen(ref: React.RefObject<HTMLElement | null>, watching: boolean): boolean {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el || !watching) { setShown(false); return; }
    let observing = true;
    let live = true;
    const intersection = new IntersectionObserver(entries => {
      if (!live || document.hidden || !observing) return;
      const entry = entries[entries.length - 1];
      setShown(!!entry?.isIntersecting && entry.intersectionRect.width > 0 && entry.intersectionRect.height > 0);
    }, { threshold: [0, Number.EPSILON] });
    const resize = new ResizeObserver(([entry]) => {
      if (!live || document.hidden || !entry) return;
      const { width, height } = entry.contentRect;
      const sized = width > 0 && height > 0;
      if (sized === observing) return;
      observing = sized;
      if (sized) intersection.observe(el);
      else {
        intersection.unobserve(el);
        setShown(false);
      }
    });
    const stop = () => {
      resize.disconnect();
      intersection.disconnect();
      intersection.takeRecords();
    };
    const watch = () => {
      stop();
      if (document.hidden) return;
      observing = true;
      intersection.observe(el);
      resize.observe(el);
    };
    document.addEventListener('visibilitychange', watch);
    watch();
    return () => {
      live = false;
      document.removeEventListener('visibilitychange', watch);
      stop();
      setShown(false);
    };
  }, [ref, watching]);
  return shown;
}

/**
 * A session pane's body: the terminal attaches only while the body is on screen with some size.
 * The panes beside it are told the same, so they can read nothing while it is clipped (review 18379;
 * the Usage pane's app counters did, until they moved to the top bar in MCR-495).
 */
function PaneBody({ watching, terminal, children }: { watching: boolean; terminal: () => React.ReactNode; children: (onScreen: boolean) => React.ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const onScreen = useOnScreen(ref, watching);
  return <div className="hs-pane-body" ref={ref}>
    {watching && onScreen && terminal()}
    {children(watching && onScreen)}
  </div>;
}

/** Smallest pane in Live, px. */
const PANE_MIN = { w: 240, h: 120 };

/** A pane Live draws: its leaf and what it shows (nothing yet: the empty pane). */
interface LivePane { id: string; item: PaneItem | null }

/**
 * Agent terminals hosted by the runner. They keep running when this view, the
 * Sessions workspace or the whole app closes (docs/AGENT_HARNESS_DESIGN.md, D1).
 */
export default function LiveWorkspace({ passive = false, active, recentDirectories, titles: indexTitles = EMPTY_TITLES, sessionAccess = false, onSearch, focus }: {
  passive?: boolean;
  active: boolean; recentDirectories: string[];
  sessionAccess?: boolean;
  /** A session to show, asked for from another view; `at` makes a repeated ask count */
  focus?: { id: string; at: number; resumed?: string };
  /** Display titles by conversation id, when the Sessions index has them */
  titles?: Record<string, string>;
  /** Open the search view narrowed to a folder */
  onSearch?: (directory: string) => void;
}) {
  const sessionLabel = (h: Hosted) => liveSessionLabel(h, titles);
  const [status, setStatus] = useState<HarnessStatus | null>(null);
  // The background processes are not allowed: never asked ('new'), or stopped by the person
  const [gate, setGate] = useState<'new' | 'stopped' | null>(null);
  const [hosted, setHosted] = useState<Hosted[]>([]);
  const conversationDrafts = useRef<ConversationDrafts>(new Map());
  const readingPlaces = useRef<ReadingPlaces>(new Map());
  useEffect(() => { if (!sessionAccess) readingPlaces.current.clear(); }, [sessionAccess]);
  const metrics = useSessionMetrics(active, hosted, sessionAccess);
  // The hosted conversations' titles come with their figures, every ten seconds; the index's (for earlier
  // sessions) with the Sessions workspace's snapshot, which it reads seldom while Live is shown (MCR-139)
  const titles = useMemo(() => ({ ...indexTitles, ...Object.fromEntries(Object.values(metrics).filter(s => !s.parentId).map(s => [s.id, formatSessionTitle(s)])) }), [indexTitles, metrics]);
  const [error, setError, showRecordedError] = useIncidentState('live.action.failed', '');
  const [selected, setSelected] = useState('');
  const [opened, setOpened] = useState<string[]>([]);
  // Live's layout (the list, the panes sessions open in, any panel) and the pane a session opens in, kept per viewer
  const layout = useSessionsLayout(s => s.layouts.live);
  const focusedPane = useSessionsLayout(s => s.focused.live);
  const setLayout = useCallback((change: (root: LayoutNode) => LayoutNode) => {
    const { layouts, setLayout: set } = useSessionsLayout.getState();
    set('live', change(layouts.live));
  }, []);
  const setFocusedPane = useCallback((leafId: string) => useSessionsLayout.getState().focus('live', leafId), []);
  const leaves = useMemo(() => leavesOf(layout), [layout]);
  // The panes a session can open in: sessions', plugins' and empty ones
  const slots = useMemo(() => leaves.filter(isSlot), [leaves]);
  const assignedSessions = useMemo(() => new Set(leaves.flatMap(({ pane }) => { const item = itemOf(pane); return item?.kind === 'session' && item.id ? [item.id] : []; })), [leaves]);
  useLayoutEffect(() => { keep.protect(assignedSessions); }, [assignedSessions]);
  useLayoutEffect(() => () => keep.protect(new Set()), []);
  const focusedItem = itemOf(leaves.find(leaf => leaf.id === focusedPane)?.pane);
  const [profile, setProfile] = useState('claude');
  /** The agent the person chose in New agent themselves: while offered, the default no longer follows the offers (review r28, r29) */
  const picked = useRef<string | null>(null);
  const [cwd, setCwd] = useState('');
  const [starting, setStarting] = useState(false);
  const [pastSessions, setResumable] = useState<Resumable[]>([]);
  /** The programs the login shell finds (owner, 10 Dec 2026: a start menu offers the installed ones): null until it answers, undefined when it cannot tell */
  const [foundAgents, setFoundAgents] = useState<string[] | null | undefined>(null);
  /** The launch profiles a start menu offers: installed agents and terminal programs, and the shell always (MCR-406) */
  const startable = useMemo(() => {
    if (!status) return [];
    if (!status.agents) return status.profiles;
    const ids = new Set(offered(status.agents, foundAgents).map(a => a.id));
    return status.profiles.filter(p => ids.has(p.id));
  }, [status, foundAgents]);
  /** Still asking the login shell which agents are installed */
  const lookingForAgents = !!status?.agents && foundAgents === null;
  // A new Supervisor's agent, where the install check says for sure it is missing (review r11): a running one stays reachable
  const supervisorMissing = !!status?.supervisorAgent && Array.isArray(foundAgents) && !foundAgents.includes(status.supervisorAgent);
  // Which agents are installed, for the start menus: kept for minutes, so a focus asks no shell
  // again; asked again when an install here ended well, which checked afresh (MCR-406 review r1)
  // Each ask is numbered: a reply, or a failure, of an ask a later one overtook changes nothing (review r22, 3)
  const lookups = useRef(0);
  const lookForAgents = useCallback(() => {
    const mine = ++lookups.current;
    Promise.resolve().then(() => harnessApi.installedAgents())
      .then(ids => { if (mounted.current && mine === lookups.current) setFoundAgents(held => ids && held && ids.join() === held.join() ? held : ids ?? undefined); })
      .catch(() => { if (mounted.current && mine === lookups.current) setFoundAgents(undefined); });
  }, []);
  // A check that Settings → Agents completed is this page's too: an agent found there is offered at once (review r19, 3)
  useEffect(() => {
    window.addEventListener(AGENTS_CHECKED, lookForAgents);
    return () => window.removeEventListener(AGENTS_CHECKED, lookForAgents);
  }, [lookForAgents]);
  // New agent starts on an agent it offers, never on one that is not installed (MCR-406 review r1)
  // Not while it looks: Terminal, offered alone then, would stay chosen once agents are found (review r2)
  useEffect(() => {
    // An agent first, then a terminal app (Pi), then the shell: Pi is no agent (review r27, 2). Until the person
    // picks one, the default follows the offers: an agent installed later replaces a Pi or Terminal default (review r28)
    const kind = (id: string) => knownAgents().find(a => a.id === id)?.kind;
    if (lookingForAgents || !startable.length) return;
    const best = (startable.find(p => kind(p.id) === 'agent') ?? startable.find(p => p.id !== 'shell') ?? startable[0]).id;
    // The person's pick wins while it is offered, and comes back when it is again (review r29)
    const want = picked.current && startable.some(p => p.id === picked.current) ? picked.current : best;
    if (profile !== want) setProfile(want);
  }, [startable, profile, lookingForAgents]);
  const resumable = useMemo(() => pastSessions.filter(r => status?.profiles.some(p => p.id === r.agent)), [pastSessions, status]);
  const [resume, setResume] = useState('');
  /** New agent dialog: start in plan mode, where the harness can (MCR-318). On unless the person turns it off */
  const [planFirst, setPlanFirst] = useState(true);
  // Feature channels (features.rs): what is offered, never what the service allows
  const supervisionOn = useFeature(FEATURE.supervision);
  /** Plan first is the default only while its feature is on; the dialog's box still decides for one session */
  const planFirstOn = useFeature(FEATURE.planFirst);
  /** Ask in a sub-session (MCR-125 S1): offered only while its feature is on */
  const askOn = useFeature(FEATURE.askInSession);
  // Stable can opt in from a session title. An explicit off still hides the switch.
  const offerBeta = useFeatures(({ status }) => status?.preset === 'stable' && status.chosen &&
    status.features.some(f => f.id === FEATURE.conversationView && !f.on && f.own === null));
  const conversationOn = useFeature(FEATURE.conversationView);
  /** The plan answer for a start without the dialog: none (the agent's own default) while plan first is on, else not in plan */
  const quickPlan = (profile: string) => !planFirstOn && status?.profiles.find(p => p.id === profile)?.planFirst ? false : undefined;
  const [copied, setCopied] = useState(false);
  const [referenced, setReferenced] = useState('');
  const [newAgentOpen, setNewAgentOpen] = useState(false);
  // Units (MCR-670, MCR-676): Live starts a saved unit's lead as it starts a session, and shows its runs. Off, no choice is drawn and no Units command is sent
  const unitsOn = useFeature(FEATURE.workUnits);
  const timelineOn = useFeature(FEATURE.track);
  /** A unit asked from a folder's + or a member's row, in a dialog of its own: whatever a plugin draws for New agent */
  const [unit, setUnit] = useState<UnitDialog | null>(null);
  // An answer the service owes opens only the dialog that waits for it: whatever is opened, closed or turned off meanwhile makes it stale
  const unitAsk = useRef(0);
  const showUnit = (next: UnitDialog | null) => { unitAsk.current++; setUnit(next); };
  /** New agent dialog: the saved unit, not a session. Off in every new dialog */
  const [asUnit, setAsUnit] = useState(false);
  /** The pane the New agent dialog was asked from */
  const unitPane = useRef('');
  useEffect(() => { if (newAgentOpen) { setAsUnit(false); unitPane.current = focusedPane; } }, [newAgentOpen]); // eslint-disable-line react-hooks/exhaustive-deps
  /** The saved unit as the menus name it; a start reads it again */
  const [savedUnit, setSavedUnit] = useState<SavedUnit>();
  useEffect(() => {
    if (!unitsOn || !active) return;
    let current = true;
    loadSavedUnit().then(read => { if (current) setSavedUnit(read); }, () => { if (current) setSavedUnit(undefined); });
    return () => { current = false; };
  }, [unitsOn, active]);
  /** A lead whose start was confirmed, to show in the pane that asked once the list holds it */
  const [lead, setLead] = useState<{ session: string; pane: string } | null>(null);
  /** Why a unit's start or a member's launch failed. Kept apart from `error`, which the next list read clears */
  const [unitFailures, setUnitFailures] = useState<string[]>([]);
  /** Whether an auto-mode root covers the members of the unit last started with one click (MCR-669): it holds nothing back, so it stands with the other notes of the list */
  const [unitAuto, setUnitAuto] = useState('');
  /** The folders a unit's start is on its way for: a second click there sends nothing. Read at the click, not at the render */
  const unitStarts = useRef(new Set<string>());
  const [unitsStarting, setUnitsStarting] = useState<string[]>([]);
  const unitsLive = useRef(unitsOn);
  unitsLive.current = unitsOn;
  // Turned off, nothing of a unit stays behind to come back when it is turned on again
  useEffect(() => { if (!unitsOn) { showUnit(null); setLead(null); setAsUnit(false); setUnitAuto(''); } }, [unitsOn]); // eslint-disable-line react-hooks/exhaustive-deps
  // Each New agent dialog starts with it on: turning it off is for the one session
  useEffect(() => { if (newAgentOpen) setPlanFirst(planFirstOn); }, [newAgentOpen, planFirstOn]);
  /** New agent dialog: the session works on a branch, in a worktree the harness makes (MCR-233). Off in every new dialog */
  const [onBranch, setOnBranch] = useState(false);
  const [branch, setBranch] = useState('');
  const [branchBase, setBranchBase] = useState('');
  /** Why the last start on a branch was refused: kept in the dialog, which stays open, while the list's own error line goes with the next poll */
  const [branchError, setBranchError] = useIncidentState('live.branch.failed', '');
  useEffect(() => { if (newAgentOpen) { setOnBranch(false); setBranch(''); setBranchBase(''); setBranchError(''); } }, [newAgentOpen]);
  /** What became of a session's managed worktree at its forget (MCR-233): kept by Close session and why, held by a session that ended on its own, or why a close was refused. Until another session is chosen */
  const [worktreeNote, setWorktreeNote] = useState('');
  const [projectFilter, setProjectFilter] = useState('');
  const [pinned, setPinned] = useState<string[]>(() => { try { return JSON.parse(localStorage.getItem(PINNED_KEY) || '[]') as string[]; } catch { return []; } });
  const pin = (next: string[]) => { setPinned(next); try { localStorage.setItem(PINNED_KEY, JSON.stringify(next)); } catch { /* not kept */ } };
  const [allHistory, setAllHistory] = useState(false);
  const [earlierOpen, setEarlierOpen] = useState(() => new Set<string>());
  // What the person chose to see of the list (MCR-107): kept in the app's settings
  const liveList = useStore(s => s.liveList);
  const setLiveList = useStore(s => s.setLiveList);
  const [hiddenOpen, setHiddenOpen] = useState(false);
  const [endedOpen, setEndedOpen] = useState(false);
  // The session being connected to a supervisor: its row shows the chooser
  const [binding, setBinding] = useState('');
  // The session whose colour strip is open
  const [colouring, setColouring] = useState('');
  const pickColour = (h: Hosted, colour: TileColour | 'none') => {
    setColouring('');
    setLiveList(p => { const colours = colourSession(p.colours, h, colour); return colours === p.colours ? p : { ...p, colours }; });
  };
  // The pane beside the terminal, profile (with usage, MCR-495), changes (MCR-176) or documents, or none:
  // this viewer's preference. `readSidePane` reads the older values.
  const [side, setSide] = useState<SidePane>(() => { try { return readSidePane(localStorage); } catch { return ''; } });
  const showSide = (next: SidePane) => {
    setSide(next);
    try { saveSidePane(localStorage, next); } catch { /* not kept */ }
  };
  const stats = side === 'profile';
  // A pane's buttons say what that pane shows: the side pane opens beside the focused pane only, so in a split
  // only that one is pressed (review P3). A press moves the focus to its pane before the click lands, so the click
  // goes by what was pressed at the press: on the other pane it opens there, not closes. A key's click has no press.
  // The layout takes the focus in a capture `pointerdown` on the pane's leaf (LayoutView), and a pane's content is a
  // portal inside that leaf, so React sees the press only after the leaf's listener and its re-render (in a browser
  // React renders between the two listeners). The press is read from the DOM in a capture listener on the window,
  // which runs before any listener below it
  const pressedAtDown = useRef<boolean | null>(null);
  useEffect(() => {
    const read = (e: PointerEvent) => {
      const button = e.target instanceof Element ? e.target.closest('[data-side-pane]') : null;
      pressedAtDown.current = button ? button.getAttribute('aria-pressed') === 'true' : null;
    };
    window.addEventListener('pointerdown', read, true);
    return () => window.removeEventListener('pointerdown', read, true);
  }, []);
  const sideButton = (pane: Exclude<SidePane, ''>, open: boolean) => ({
    'aria-pressed': open,
    'data-side-pane': pane,
    onClick: (e: ReactMouseEvent) => {
      const was = e.detail > 0 && pressedAtDown.current !== null ? pressedAtDown.current : open;
      pressedAtDown.current = null;
      showSide(was ? '' : pane);
    },
  });
  // Sessions to forget after exit and any report acknowledgement. The value says whether the pane was cleared.
  const closing = useRef(new Map<string, boolean>());
  // Of those, the ones the person closed with Close session: only their forget checks a managed worktree (MCR-233)
  const closedHere = useRef(new Set<string>());
  // Of those, the ones whose `session:closed` waits for the forget: a Close session of a session holding a worktree may be refused, and the session stays
  const closedOnForget = useRef(new Set<string>());
  // The service's list has been read since this view mounted: before that an empty list says nothing
  const listRead = useRef(false);
  const [listed, setListed] = useState(false);
  // Why the last read of the list failed, until the next good one. Apart from `error`, which any action of the page writes
  useVisibleIncident('live.store.failed', !!status?.storeNotice);
  const [listError, setListError] = useIncidentState('live.list.service', '');
  const listStamp = useRef('');
  const [earlierRevision, setEarlierRevision] = useState(0);
  const listRequest = useRef(0);
  const listShown = useRef(0);
  const [listNow, setListNow] = useState(Date.now);
  const mounted = useRef(true);
  // A clicked banner's session (MCR-180): decided on a list answer stamped with that click, below
  const decideBanner = useRef<(banner: (BannerSnapshot & { rowsAfter: number }) | undefined, rows: Hosted[]) => void>(() => {});
  const hostedNow = useRef<Hosted[]>([]);
  hostedNow.current = hosted;
  const statusNow = useRef(status);
  statusNow.current = status;
  const [bannerNote, setBannerNote] = useState('');

  // Nothing runs and nothing may be started: the list gives way to the question
  const closed = useCallback(() => {
    listStamp.current = '';
    listShown.current = ++listRequest.current;
    setStatus(null); setHosted([]); setOpened([]); setSelected(''); setError(''); setListed(false); setListError('');
    harnessApi.background().then(b => { if (mounted.current) setGate(b.consent === 'stopped' ? 'stopped' : 'new'); }).catch(() => { if (mounted.current) setGate('new'); });
  }, []);
  const connect = useCallback(() => {
    harnessApi.status().then(s => {
      if (!Array.isArray(s.profiles)) throw new Error('An older harness service returned no launch profiles. Update the app and restart the harness service.');
      if (mounted.current) {
        // A focus asks again; the same answer keeps the held one, so nothing below starts over (MCR-139)
        setStatus(held => keepSame(held, s));
        setGate(null);
        setError('');
        setCwd(c => c || s.home);
        setProfile(p => s.profiles.some(next => next.id === p) ? p : s.profiles[0]?.id ?? '');
      }
      lookForAgents();
    }).catch(e => { if (!mounted.current) return; if (notAllowed(e)) closed(); else {
      showRecordedError(err(e));
      // Without a status the list is not even asked for: its first read failed too
      if (!statusNow.current) setListError(err(e)); else incident('live.list.service', true);
    } });
  }, [closed, lookForAgents]);
  // Reads of the list without an answer yet
  const listReads = useRef(0);
  const refresh = useCallback(async function refreshList() {
    const request = ++listRequest.current;
    const stamp = listStamp.current;
    listReads.current++;
    try {
      const answer = await harnessApi.listSince(stamp);
      if (!mounted.current || request <= listShown.current) return;
      listShown.current = request;
      // An overlapping read replaced the base for this unchanged reply.
      if (!answer.sessions && stamp !== listStamp.current) return refreshList();
      setEarlierRevision(answer.earlierRevision ?? 0);
      listRead.current = true;
      setListed(true);
      setListError('');
      if (ENDED_ROW_GRACE_MS > 0) setListNow(Date.now());
      if (answer.sessions) {
        listStamp.current = answer.stamp;
        const next = answer.sessions;
        setHosted(held => {
          const byId = new Map(held.map(h => [h.id, h]));
          const rows = next.map(h => keepSame(byId.get(h.id), h) ?? h);
          return rows.length === held.length && rows.every((h, i) => h === held[i]) ? held : rows;
        });
      }
      setError('');
      decideBanner.current(answer.banner, answer.sessions ?? hostedNow.current);
    } catch (e) {
      if (!mounted.current || request <= listShown.current) return;
      listShown.current = request;
      if (notAllowed(e)) closed(); else { showRecordedError(err(e)); setListError(err(e)); }
    } finally { listReads.current--; }
  }, [closed]);

  useEffect(() => {
    mounted.current = true;
    if (!isTauri()) { setError('Open the desktop app to host agent terminals.'); setListError('Open the desktop app to host agent terminals.'); return; }
    connect();
    window.addEventListener(HARNESS_PREFERENCES_CHANGED, connect);
    window.addEventListener('focus', connect);
    return () => { mounted.current = false; window.removeEventListener(HARNESS_PREFERENCES_CHANGED, connect); window.removeEventListener('focus', connect); };
  }, [connect]);
  useEffect(() => {
    if (!active || !status) return;
    void refresh();
    // A slow service gets no second poll beside the first: each makes it build every row again, and all came late
    const timer = setInterval(() => { if (!document.hidden && !listReads.current) void refresh(); }, 2000);
    return () => clearInterval(timer);
  }, [active, status, refresh]);

  // Earlier sessions to resume. Without the Sessions grant the read is refused, and the list offers the grant
  // instead (MCR-251 S4, `EarlierOffer`); any other failure is said there, never swallowed. A failed read asks
  // the grant itself (`session_access`, what `harness_resumable` checks), never the refusal's wording: off is
  // the row, and the list goes with it, so a revoke hides the titles at once; on, the failure is said and the
  // read is tried once more after `EARLIER_RETRY_MS`. The row and the error line never show together.
  const resumableRequest = useRef(0);
  const [resumableRefused, setResumableRefused] = useState(false);
  const [earlierError, setEarlierError] = useIncidentState('live.earlier.failed', '');
  // Reads without an answer yet, and whether one more is due after them: many sessions that end together, or the
  // window coming back, would each start another read of the same files (`spare`). A read the person's own step or
  // the grant asks for is made at once
  const earlierReads = useRef(0);
  const earlierDue = useRef(false);
  const loadResumable = useCallback((spare = false) => {
    if (spare && earlierReads.current) { earlierDue.current = true; return; }
    const read = (retry: boolean) => {
      const request = ++resumableRequest.current;
      earlierReads.current++;
      const current = () => mounted.current && request === resumableRequest.current;
      harnessApi.resumable()
        .then(rows => {
          if (!current()) return;
          setResumable(held => keepSame(held, rows.map(row => {
            if (!row.folderPending) return row;
            const prior = held.find(r => r.id === row.id && r.agent === row.agent && r.cwd === row.cwd);
            return prior && !prior.folderPending
              ? { ...row, folderPending: false, folderUnknown: prior.folderUnknown, liveTree: prior.liveTree, gone: prior.gone }
              : row;
          })));
          setResumableRefused(false);
          setEarlierError('');
        })
        .catch(async e => {
          const granted = await sessionApi.access().catch(() => true);
          if (!current()) return;
          if (!granted) { setResumable([]); setResumableRefused(true); setEarlierError(''); return; }
          setResumableRefused(false); setEarlierError(err(e));
          if (retry) setTimeout(() => { if (current()) read(false); }, EARLIER_RETRY_MS);
        })
        .finally(() => {
          if (--earlierReads.current || !earlierDue.current) return;
          earlierDue.current = false;
          if (mounted.current) read(true);
        });
    };
    read(true);
  }, []);
  // A read of the earlier sessions that failed while the service was away is made again once the list is back
  const earlierFailed = useRef(false);
  earlierFailed.current = earlierError !== '';
  useEffect(() => { if (!error && earlierFailed.current) loadResumable(); }, [error, loadResumable]);
  // Also when the Sessions grant changes, wherever it was given
  useEffect(() => { if (active && status) loadResumable(); }, [active, status, newAgentOpen, sessionAccess, earlierRevision, loadResumable]);
  const previouslyRunning = useRef(new Set<string>());
  useEffect(() => {
    if (hosted.some(h => h.exit && previouslyRunning.current.has(h.id))) loadResumable(true);
    previouslyRunning.current = new Set(hosted.filter(h => !h.exit).map(h => h.id));
  }, [hosted, loadResumable]);
  // Back in the window: the list and the earlier sessions are read again at once, and render only if they changed
  useEffect(() => {
    if (!active || !status) return;
    const again = () => { void refresh(); loadResumable(true); };
    window.addEventListener('focus', again);
    return () => window.removeEventListener('focus', again);
  }, [active, status, refresh, loadResumable]);

  usePluginVersion();

  const assignPaneItem = useCallback((leafId: string, item: PaneItem) => {
    if (item.kind === 'session' && item.id) {
      const sid = item.id;
      setOpened(o => o.includes(sid) ? o : [...o, sid]);
      setSelected(sid);
      pluginRegistry.emitEvent('session:selected', { id: sid });
    }
    setLayout(prev => {
      const existing = findLeafByItem(prev, item);
      const cleared = existing && existing.id !== leafId ? setLeafItem(prev, existing.id, null) : prev;
      return setLeafItem(cleared, leafId, item);
    });
    setFocusedPane(leafId);
  }, []);

  const openItem = useCallback((item: PaneItem) => {
    if (item.kind === 'session' && item.id) {
      const sid = item.id;
      setOpened(o => o.includes(sid) ? o : [...o, sid]);
      setSelected(sid);
      pluginRegistry.emitEvent('session:selected', { id: sid });
    }
    setLayout(prev => {
      const existing = findLeafByItem(prev, item);
      // The pane chosen last, while it can still take a session (not the list, not a panel)
      const chosen = findLeaf(prev, focusedPane);
      const focused = chosen && isSlot(chosen) ? chosen : undefined;
      if (existing && existing.id !== focused?.id) {
        if (focused && !itemOf(focused.pane)) {
          return setLeafItem(setLeafItem(prev, existing.id, null), focused.id, item);
        }
        setFocusedPane(existing.id);
        return prev;
      }
      if (focused) return setLeafItem(prev, focused.id, item);
      // None chosen: the first pane that can take it, or a new one beside the list
      const first = slotsOf(prev)[0];
      const target = first?.id ?? newPaneId('p');
      setFocusedPane(target);
      return first ? setLeafItem(prev, target, item) : addSlot(prev, target, item);
    });
  }, [focusedPane, setLayout, setFocusedPane]);

  const clearItemFromLayout = useCallback((predicate: (item: PaneItem) => boolean) => {
    setLayout(prev => clearItems(prev, predicate));
  }, [setLayout]);

  const select = (id: string) => {
    openItem({ kind: 'session', id });
  };
  // Back and Forward (MCR-108): every change of the shown session is a place in the history, whatever made it
  const [history, setHistory] = useState(EMPTY_HISTORY);
  // The session Back or Forward is going to: that change is a step, not a new place
  const stepping = useRef('');
  useEffect(() => {
    if (!selected) return;
    if (stepping.current === selected) { stepping.current = ''; return; }
    setHistory(h => visit(h, selected));
  }, [selected]);
  const running = (id: string) => hosted.some(h => h.id === id && !h.exit);
  // The lead a unit's start confirmed goes to the pane that asked for the unit, once the list holds it.
  // Only the session the service named is shown: never the newest row or one that looks like the task
  useEffect(() => {
    if (!lead || !hosted.some(h => h.id === lead.session)) return;
    // No pane can show a session: one is added beside the list, as for any start (MCR-671)
    if (!slots.length) { setLead(null); select(lead.session); return; }
    // The pane that asked was closed, or shows a panel now: the lead stays in the list, and no other pane's session is replaced
    if (!slots.some(l => l.id === lead.pane)) { setLead(null); return; }
    if (lead.pane !== focusedPane) { setFocusedPane(lead.pane); return; }
    setLead(null);
    select(lead.session);
  }, [lead, hosted, focusedPane, slots]); // eslint-disable-line react-hooks/exhaustive-deps
  // A lead the list does not hold soon is found in the list or under Unit runs: no later poll moves the focus
  useEffect(() => {
    if (!lead) return;
    const timer = setTimeout(() => setLead(null), LEAD_WAIT_MS);
    return () => clearTimeout(timer);
  }, [lead]);
  /** Why no unit member can be started here now. The unit's agent is never replaced by another: a missing one starts nothing */
  const unitUnavailable = (agent?: string) =>
    gate ? 'Allow the background process first: a unit\'s members run in it.'
      : !status ? 'The harness service has not answered yet.'
        : status.legacyService ? `The running harness service is from an earlier build and starts no unit with this one. ${LEGACY_SERVICE_HINT}`
          : agent && !lookingForAgents && !startable.some(p => p.id === agent) ? `${agentLabel(agent)} is not installed: the ${agentProgram(agent)} command was not found. Install it, then check the project again. No other agent is started in its place.`
            : '';
  const rereadRuns = () => setUnit(open => open?.view === 'runs' ? { ...open, fresh: (open.fresh ?? 0) + 1 } : open);
  /** A unit's start, confirmed by the service with the lead's session: no plugin is told of it. `current` is false once Units was turned off meanwhile */
  const unitStarted = (session: string, current: boolean, pane: string) => {
    void refresh();
    loadResumable();
    if (!current) return;
    // Unit runs, opened meanwhile, stays open: it was asked for after the click. It reads the runs again, for this one
    rereadRuns();
    setLead({ session, pane });
  };
  /** A start or a launch that failed with nothing left open to say so: said until it is dismissed, and the lists are read for what it left */
  const unitUnconfirmed = (message: string) => { setUnitFailures(all => all.includes(message) ? all : [...all, message]); void refresh(); loadResumable(); rereadRuns(); };
  /**
   * One click starts the saved unit's lead in a folder, as a session starts (owner, 20 Dec 2026, MCR-676): no form,
   * no task, no opt-in and nothing asked, in any folder a session starts in. The lead says how the unit works and asks
   * for the task in its own terminal. What stops a start is said in Live with the folder: nothing else shows that the
   * click was taken.
   */
  const startUnit = async (folder: string, pane: string) => {
    if (!folder || unitStarts.current.has(folder)) return;
    unitStarts.current.add(folder);
    setUnitsStarting([...unitStarts.current]);
    const where = tildePath(folder, home);
    const stopped = (why: string) => unitUnconfirmed(incident('units.project.failed', `No unit started in ${where}. ${why}`));
    try {
      // The revision saved now: never what the menu read earlier, or what an editor holds unsaved
      const saved = await loadSavedUnit();
      if (unitsLive.current) setSavedUnit(saved);
      const why = unitUnavailable(saved.agent);
      if (why) { stopped(why); return; }
      const gaps = roleGaps(saved);
      if (gaps.length) { stopped(`This installation lacks roles the unit needs: ${gaps.join('; ')}`); return; }
      // From the branch the folder is on, where it is a checkout's top folder on one: each member gets a checkout of
      // its own. Anywhere else there is no base, and the members work in the folder itself. The app reads which: none
      // is guessed from an earlier run, and Git that gave no answer starts nothing, in either way of working. Known
      // limit: that holds where Git is not installed too, so no unit starts in any folder there
      const known = await repositoryContexts(folder);
      if (known.unread) { stopped(`${known.unread}. Whether this folder is a Git checkout on a branch decides how the unit works, so nothing was started. A unit needs Git installed and answering, in a folder outside a repository too: start the unit again when it does.`); return; }
      const binding = localBinding(folder, known.branch ?? '');
      const checked = await unitRuntime({ action: 'status', binding, revision: saved.revision });
      if (!('digest' in checked)) { stopped('Its Units history waits for a verified restore: open Unit runs from this folder\'s + to restore it.'); return; }
      if (checked.blockers.length) { stopped(checked.blockers.join(' ')); return; }
      let started;
      try { started = await unitRuntime({ action: 'start', binding, revision: saved.revision, digest: checked.digest, covered: checked.covered }); }
      // A start that failed may have left a launch to check: nothing here sends it again
      catch (reason) { unitUnconfirmed(incident('units.project.failed', `Starting the unit in ${where} failed. ${err(reason)} Nothing is started twice: open Unit runs from this folder's + to check for a launch.`)); return; }
      // Said of a unit that started only: a refused start leaves nobody working under a root (MCR-669)
      const lead = 'started' in started ? started.started : undefined;
      const notice = [lead && trustNotice(lead), checked.autoMode].filter(Boolean).join(' ');
      if (unitsLive.current) setUnitAuto(notice ? `Unit in ${where}: ${notice}` : '');
      if (lead) unitStarted(lead.session, unitsLive.current, pane);
      else unitUnconfirmed(`The unit started in ${where}, and this service did not name the lead's session: open Unit runs from this folder's + to find it.`);
    } catch (reason) { stopped(err(reason)); }
    finally {
      unitStarts.current.delete(folder);
      setUnitsStarting([...unitStarts.current]);
    }
  };
  const listsSession = (session: string) => hosted.some(h => h.id === session);
  const openUnitSession = (session: string) => { showUnit(null); closeNewAgent(); select(session); };
  /**
   * A folder's runs, for the base a start here takes now (its branch, or none: the folder itself), so a launch to
   * check is where the start said. The other bases it has runs from are offered in the dialog.
   */
  const openUnitRuns = async (folder: string) => {
    showUnit({ view: 'wait' });
    const at = unitAsk.current;
    let known: Awaited<ReturnType<typeof repositoryContexts>> | undefined;
    let refused = '';
    try { known = await repositoryContexts(folder); } catch (reason) { refused = err(reason) || 'The service gave no answer for this folder.'; }
    if (at !== unitAsk.current) return;
    // The service refused the folder, as it does for a history it cannot read (PR 197 review): its own words are shown
    // with the folder, where that history is blocked and restored. No base was read, so the binding carries none as
    // the address of the folder's history only: the dialog states no base and asks nothing with one
    if (!known) { showUnit({ view: 'runs', binding: localBinding(folder, ''), unread: refused }); return; }
    // What Git did not say is not taken for "no base": the folder's recorded runs are shown, the latest first
    const now = known.unread ? [] : [known.branch ?? ''];
    const bases = [...new Set([...now, ...(known.contexts ?? []).map(c => c.base)])];
    // Nothing says which runs to show: neither Git nor a recorded run. "No base" is not stated for a folder nobody read
    if (!bases.length) { showUnit(null); setError(`${known.unread}. Open Unit runs again.`); return; }
    showUnit({ view: 'runs', binding: localBinding(folder, bases[0]), bases });
  };
  /** A member's run, asked with the binding the service recorded for it: the row's own mark and folder decide nothing */
  const viewUnitRun = async (h: Hosted) => {
    showUnit({ view: 'wait' });
    const at = unitAsk.current;
    try {
      const context = await sessionContext(h.id);
      if (at !== unitAsk.current) return;
      if (!context?.runId) { showUnit(null); setError('The service holds no unit run for this session.'); return; }
      const { runId, member: _member, ...binding } = context;
      showUnit({ view: 'runs', binding, run: runId });
    } catch (e) { if (at === unitAsk.current) { showUnit(null); setError(err(e)); } }
  };
  const backTo = step(history, -1, running);
  const forwardTo = step(history, 1, running);
  /** Show the session at that place: as a row click does. Nothing is typed, and its terminal does not take the keyboard */
  const goTo = (index: number | null) => {
    if (index === null) return;
    const id = history.entries[index];
    setHistory(h => ({ ...h, index }));
    stepping.current = id;
    select(id);
  };
  const goBack = () => goTo(step(history, -1, running));
  const goForward = () => goTo(step(history, 1, running));
  // The app's Back and Forward commands come here while the Live view is shown
  const nav = useRef({ goBack, goForward, backTo, forwardTo });
  nav.current = { goBack, goForward, backTo, forwardTo };
  useEffect(() => {
    if (!active) return;
    const mine = { canBack: () => nav.current.backTo !== null, canForward: () => nav.current.forwardTo !== null, back: () => nav.current.goBack(), forward: () => nav.current.goForward() };
    liveNav.current = mine;
    return () => { if (liveNav.current === mine) liveNav.current = null; };
  }, [active]);
  // A click on `mcr:<id>` in a terminal: that session is selected like its row, and its terminal takes the keyboard.
  // The request is dropped once its pane served it, or a pane mounted again later would take the keyboard with no click
  const [linked, setLinked] = useState<{ id: string; at: number } | null>(null);
  // The same function while the same sessions run: a terminal looks at its links again when it changes (MCR-106)
  // A former id (MCR-403) leads to the running session that took over: the key changes with them too
  const liveIds = hosted.filter(h => !h.exit).map(h => [h.id, ...(h.harness?.formerIds ?? [])].join(',')).join(' ');
  const resolved = useMemo(() => sessionResolver(hosted), [liveIds]);
  const isSession = useCallback((id: string) => resolved.has(id), [resolved]);
  // A kept terminal goes when the runner forgets its session, independently of the sidebar.
  const listedIds = hosted.map(h => h.id).join(' ');
  useEffect(() => { if (listRead.current) keep.retain(new Set(listedIds.split(' ').filter(Boolean))); }, [listedIds]);
  const follow = (pointer: string) => { const id = resolved.get(pointer); if (!id) return; select(id); setLinked({ id, at: Date.now() }); };
  // A pointer to a session that ended: Past is where it may be found
  const followEnded = () => useSessionsView.getState().show('history');
  const acknowledging = useRef(new Map<string, number>());
  const bannerHeld = useBannerHold(s => s.held);
  // A clicked banner (MCR-180): the session it is about opens from the first list answer whose rows
  // were read after this very click and before any newer one, and only if they list it running. An
  // answer that names a later click, or the hold's end (the operator acted), opens nothing; one whose
  // rows were read before the click decides nothing yet. Nothing else is done: what would leave for
  // the operator meets the app's hold
  const decidedBanner = useRef(0);
  decideBanner.current = (banner, rows) => {
    const ask = useBannerHold.getState();
    if (!ask.held || !ask.session || ask.at <= decidedBanner.current || !banner) return;
    if (banner.at < ask.at || (banner.at === ask.at && banner.rowsAfter < ask.at)) return;
    decidedBanner.current = ask.at;
    if (banner.at !== ask.at || !banner.held || banner.session !== ask.session) return;
    if (rows.some(h => h.id === ask.session && !h.exit)) { setBannerNote(''); setNeedsOpen(null); select(ask.session); }
    else setBannerNote('The session that notification is about is no longer running.');
  };
  const bannerAsk = useBannerHold(s => (s.held && s.session ? s.at : 0));
  useEffect(() => { if (bannerAsk && active && status) void refresh(); }, [bannerAsk]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { setBannerNote(''); }, [selected]);
  // As the banner's note: the next session chosen takes it away
  useEffect(() => { if (selected) setWorktreeNote(''); }, [selected]);
  useEffect(() => {
    const acknowledge = () => {
      if (!active || document.hidden || !document.hasFocus()) return;
      const attention = hosted.find(h => h.id === selected && !h.exit)?.harness?.attention;
      if (attention?.kind !== 'notification' || acknowledging.current.get(selected) === attention.since) return;
      acknowledging.current.set(selected, attention.since);
      // The app refuses it while a banner's hold stands (MCR-180): asked again when the hold ends
      void harnessApi.ack(selected, attention.since).then(refresh).catch(e => { if (!isHeldRefusal(e)) setError(err(e)); }).finally(() => acknowledging.current.delete(selected));
    };
    acknowledge();
    window.addEventListener('focus', acknowledge);
    document.addEventListener('visibilitychange', acknowledge);
    return () => { window.removeEventListener('focus', acknowledge); document.removeEventListener('visibilitychange', acknowledge); };
  }, [active, hosted, selected, refresh, bannerHeld]);
  /** A pane was pointed at: one a session can open in becomes the chosen one, and its session the selected. */
  const focusPane = (leafId: string) => {
    const leaf = findLeaf(useSessionsLayout.getState().layouts.live, leafId);
    if (!leaf || !isSlot(leaf)) return;
    setFocusedPane(leafId);
    const item = itemOf(leaf.pane);
    if (item?.kind === 'session' && item.id) {
      setSelected(item.id);
      pluginRegistry.emitEvent('session:selected', { id: item.id });
    }
  };
  const splitPane = useCallback((leafId: string, dir: 'row' | 'col') => {
    const id = newPaneId('p');
    setLayout(prev => splitLeaf(prev, leafId, dir, 'after', { kind: 'leaf', id, pane: paneOf(null) }, newPaneId('s')));
    setFocusedPane(id);
    pluginRegistry.emitEvent('pane:split', { leafId, dir });
  }, [setLayout, setFocusedPane]);
  // Ask in a sub-session (MCR-125 S1): the new session opens in a pane split off the source's,
  // or where sessions open when the source's pane is gone
  const openBeside = useCallback((source: string, id: string) => {
    setOpened(o => o.includes(id) ? o : [...o, id]);
    setSelected(id);
    const pane = newPaneId('p');
    const item: PaneItem = { kind: 'session', id };
    setLayout(prev => {
      const from = findLeafByItem(prev, { kind: 'session', id: source });
      return from ? splitLeaf(prev, from.id, 'row', 'after', { kind: 'leaf', id: pane, pane: paneOf(item) }, newPaneId('s')) : addSlot(prev, pane, item);
    });
    setFocusedPane(pane);
    pluginRegistry.emitEvent('session:selected', { id });
  }, [setLayout, setFocusedPane]);
  /** Ask in a sub-session, for an agent's session: the installed agents that take a question */
  const askSetup = (h: Hosted): AskSetup | undefined => {
    if (!askOn || !isAgent(h)) return undefined;
    const agents = offered(knownAgents(), foundAgents).filter(a => a.takesTasks && startable.some(p => p.id === a.id)).map(a => ({ id: a.id, label: a.label, fork: !!a.fork }));
    return { agent: h.harness?.profile || h.meta.profile || '', agents, onAsked: id => { void refresh(); openBeside(h.id, id); } };
  };
  const closePane = useCallback((leafId: string) => {
    setLayout(prev => closeLeaf(prev, leafId));
    pluginRegistry.emitEvent('pane:closed', { leafId });
  }, [setLayout]);
  // The chosen pane went (closed, joined, or it shows the list or a panel now): the first one a session can open in
  useEffect(() => {
    const chosen = findLeaf(layout, focusedPane);
    if (chosen && isSlot(chosen)) return;
    const next = slots[0];
    if (!next) return;
    setFocusedPane(next.id);
    const item = itemOf(next.pane);
    setSelected(item?.kind === 'session' && item.id ? item.id : '');
  }, [layout, focusedPane, slots, setFocusedPane]);
  const applyPreset = useCallback((preset: LayoutPreset) => {
    const pool: PaneItem[] = slotsOf(layout).flatMap(l => { const item = itemOf(l.pane); return item ? [item] : []; });
    for (const id of opened) {
      if (!pool.some(x => x.kind === 'session' && x.id === id)) pool.push({ kind: 'session', id });
    }
    const next = presetLayout(layout, preset, pool);
    setLayout(() => next.root);
    setFocusedPane(next.focused);
    const firstItem = itemOf(findLeaf(next.root, next.focused)?.pane);
    if (firstItem?.kind === 'session' && firstItem.id) setSelected(firstItem.id);
  }, [layout, opened, setLayout, setFocusedPane]);

  const controller: LiveControllerContext = useMemo(() => ({
    active,
    hosted,
    opened,
    selected,
    layout,
    focusedPane,
    setFocusedPane,
    openItem,
    assignPaneItem,
    clearItemFromLayout,
    splitPane,
    closePane,
    applyPreset,
    openNewAgent: (targetLeafId?: string) => {
      if (targetLeafId) setFocusedPane(targetLeafId);
      setNewAgentOpen(true);
    },
    reportError: (msg: string) => setError(msg),
  }), [active, hosted, opened, selected, layout, focusedPane, openItem, assignPaneItem, clearItemFromLayout, splitPane, closePane, applyPreset]);
  // Live's layout, drawn by the workbench's LayoutView: its handles and pane menus change it in the store
  const drawn = useMemo<Layout>(() => ({ version: 1, root: layout }), [layout]);
  const applyDrawn = useCallback((next: Layout) => {
    const before = useSessionsLayout.getState().layouts.live;
    useSessionsLayout.getState().setLayout('live', next.root);
    for (const leaf of leavesOf(before)) if (!findLeaf(next.root, leaf.id)) pluginRegistry.emitEvent('pane:closed', { leafId: leaf.id });
  }, []);
  const resetLayout = useCallback(() => useSessionsLayout.getState().reset('live'), []);
  // The panes kept from the last run: a session still listed opens in its pane again (its terminal attaches
  // while the pane is shown), one that is gone leaves its pane empty. Once, at the first read of the list
  const restored = useRef(false);
  useEffect(() => {
    if (!listed || restored.current) return;
    restored.current = true;
    const known = new Set(hosted.map(h => h.id));
    setLayout(prev => clearItems(prev, item => item.kind === 'session' && !known.has(item.id)));
    const kept = [...assignedSessions].filter(id => known.has(id));
    if (kept.length) setOpened(o => [...new Set([...o, ...kept])]);
    if (focusedItem?.kind === 'session' && known.has(focusedItem.id)) setSelected(focusedItem.id);
  }, [listed]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (focus?.id) select(focus.id); }, [focus]); // eslint-disable-line react-hooks/exhaustive-deps
  const suggestions = useMemo(() => [...new Set([status?.home ?? '', ...recentDirectories].filter(Boolean))].slice(0, 40), [status, recentDirectories]);
  const sectionBySession = useMemo(() => {
    const folders = sectionFolders(hosted, pinned);
    return unitsOn ? unitFolders(hosted, folders, pinned) : folders;
  }, [hosted, pinned, unitsOn]);
  const ordered = useMemo(() => hosted.filter(h => h.exit || !isSupervisor(h))
    .sort((a, b) => a.started - b.started || a.id.localeCompare(b.id)), [hosted]);
  const shownHosted = useMemo(() => ordered.filter(h => showHostedRow(h, listNow)), [ordered, listNow]);
  const shownIds = useMemo(() => new Set(shownHosted.map(h => h.id)), [shownHosted]);
  // Executors that are done and only hold a worktree: out of the folders, in an entry of their own at the end (MCR-600)
  const endedExecutors = useMemo(() => ordered.filter(h => endedExecutor(h) && !shownIds.has(h.id)), [ordered, shownIds]);

  /**
   * Whether the running service starts `p` (or resumes `res`) with this build's line, asked when the
   * start is sent (MCR-406 review r4). A current service does; an older one that outlived the update
   * starts only the bare agents it lists, never a role (it reads a role from its own files when it
   * starts it, so what was checked here is not what it would start: review r5). So no path (a retry, a
   * plugin's start, a resume) asks it for Antigravity in `auto`. Before the status, nothing is sent.
   * `agent` is a resume's agent where the caller knows it (the Journal's, older than Live's list)
   */
  const offeredNow = (p: string, res = '', agent?: string) => {
    if (!status) return false;
    if (!status.legacyService) return true;
    const bare = (id: string) => status.profiles.some(x => x.id === id);
    if (res) { const of = agent ?? resumable.find(r => r.id === res)?.agent; return !!of && bare(of); }
    return bare(p);
  };
  const notOffered = (what: string) => `${agentShort(what)} is not started by the running harness service, which is from an earlier build. ${LEGACY_SERVICE_HINT}`;
  /**
   * Starts a session. A Claude Code, Codex or Qwen Code start asks first whether its
   * program is there (MCR-281): if the check found it nowhere, the install
   * panel opens in the focused pane in place of a session that would die
   * with 127. A plugin's start gets an error that names the agent instead.
   * The check runs in the folder the session is for; `check` false (Start
   * anyway) starts without it, and the backstop after the exit stays.
   * A conversation to resume that runs already is shown as it is: nothing is checked or started (MCR-865).
   */
  const start = async (overrideProfile?: string, overrideCwd?: string, overrideResume?: string, from: 'app' | 'plugin' = 'app', check = true, plan?: boolean, resumeAgent?: string, expectAgent?: string, onto?: OnBranch) => {
    const p = overrideProfile ?? profile;
    const dir = overrideCwd ?? cwd;
    const res = overrideResume ?? resume;
    if (!status || (!dir && !res) || starting) return;
    setStarting(true); setError(''); setBranchError('');
    const show = async (h: Hosted) => { setResume(''); setNewAgentOpen(false); setMissing(null); await refresh(); select(h.id); loadResumable(); };
    try {
      const open = res ? await runningSession(res) : undefined;
      if (open) { await show(open); return; }
      if (!offeredNow(p, res, resumeAgent)) throw new (from === 'plugin' ? AgentMissing : Error)(notOffered(resumeAgent ?? agentToCheck(p, res, status.agentProfiles ?? [], resumable) ?? p));
      // A resume's agent as the caller knows it (the Journal's, older than Live's list), so its install is checked (review r6, 3)
      const agent = check ? resumeAgent ?? agentToCheck(p, res, status.agentProfiles ?? [], resumable) : null;
      if (agent) {
        // In the folder the session runs in: a resumed one's own
        const folder = (res && resumable.find(r => r.id === res)?.cwd) || dir || '';
        // A check that cannot be asked never stops a start: the backstop after the exit still shows the panel
        const asked = await askAgent(agent, folder);
        if (asked && !asked.ready) {
          const name = agentLabel(agent);
          if (from === 'plugin') throw new AgentMissing(`${name} is not installed: the ${agentProgram(agent)} command was not found. Install it, then start the session again.`);
          setMissing({ agent, profile: p, cwd: folder, resume: res, check: asked.check, plan, onBranch: onto });
          setNewAgentOpen(false);
          return;
        }
      }
      // A role's start names the agent this page took it for, its install check's or the retry's: the service refuses
      // a role that resolves to another by then, so a roles.yaml changed meanwhile starts nothing unchecked (review r16)
      if (!res && p.includes('@')) expectAgent ??= status.agentProfiles?.find(x => x.id === p)?.adapter;
      // The choice of the New agent dialog only: any other start leaves plan mode to the service (MCR-318)
      // On a branch (MCR-233): the backend takes the repository from the folder, and makes the worktree before the session starts
      let started = true;
      const h = res ? await harnessApi.spawn('', '', 120, 32, res).catch(async e => {
        // It may have started since it was looked for
        const other = await runningSession(res);
        if (!other) throw e;
        started = false;
        return other;
      }) : onto ? await harnessApi.spawn(p, dir, 120, 32, undefined, undefined, plan, expectAgent, onto) : expectAgent ? await harnessApi.spawn(p, dir, 120, 32, undefined, undefined, plan, expectAgent) : plan === undefined ? await harnessApi.spawn(p, dir, 120, 32) : await harnessApi.spawn(p, dir, 120, 32, undefined, undefined, plan);
      await show(h);
      if (started) pluginRegistry.emitEvent('session:started', { id: h.id, profile: p, cwd: h.cwd });
    }
    catch (e) { if (onto) { showRecordedError(err(e)); setBranchError(err(e)); } else setError(err(e)); if (e instanceof AgentMissing) throw e; }
    finally { setStarting(false); }
  };
  // The install panel of a start that found its agent missing (MCR-281), over the focused pane
  const [missing, setMissing] = useState<MissingStart | null>(null);
  // Each stopped start has its own panel: a panel keeps the answer it was opened with, and the
  // next one's may differ (another agent, another folder's PATH; r2, 1)
  const panelKey = missing ? panelKeys.get(missing) ?? (panelKeys.set(missing, ++panelCount), panelCount) : 0;
  // A continue from the Journal whose agent is missing: its panel here, taken once
  const missingAsked = useSessionsView(s => s.missing);
  useEffect(() => {
    if (!missingAsked) return;
    setMissing({ agent: missingAsked.agent, profile: '', cwd: missingAsked.cwd, resume: missingAsked.resume, check: missingAsked.check });
    useSessionsView.setState({ missing: undefined });
  }, [missingAsked]);
  // Past opened a session for this conversation: the panel an earlier try of it left would cover it (MCR-865)
  useEffect(() => {
    const resumed = focus?.resumed;
    if (resumed) setMissing(m => m?.resume === resumed ? null : m);
  }, [focus]);
  // The start each install was for, by the install's session id; none for the welcome card's
  const [installFor, setInstallFor] = useState<Record<string, MissingStart | null>>({});
  const [installing, setInstalling] = useState(false);
  // Why the install asked from a stopped start's panel did not start, for that panel
  const [installProblem, setInstallProblem] = useState<{ target: MissingStart; text: string } | null>(null);
  // Counts installs that ended with the agent found: the welcome card checks again
  const [installed, setInstalled] = useState(0);
  // Every install runs in the home folder, never a project's (review 17904 P3-3): a project could put a
  // `curl`, `npm` or `powershell.exe` on a relative PATH entry, or in the folder cmd.exe looks in first
  const runInstall = async (id: string, target: MissingStart | null) => {
    const dir = status?.home || '';
    if (installing) return;
    const failed = (text: string) => { setError(text); setInstallProblem(target && { target, text }); };
    if (!dir) { failed('Agent MCR does not know your home folder, where an install runs.'); return; }
    setInstalling(true); setError(''); setInstallProblem(null);
    try {
      const h = await harnessApi.install(id, dir, 120, 32);
      setInstallFor(m => ({ ...m, [h.id]: target }));
      setMissing(null);
      await refresh(); select(h.id);
    }
    catch (e) { failed(err(e)); }
    finally { setInstalling(false); }
  };
  /**
   * Whether the running service still starts what a stopped start was for (MCR-406 review r3): the
   * Supervisor while one is offered, another agent while the status lists it. An older service that
   * outlived the update lists only agents it starts with this build's line, so a retry never starts
   * Antigravity in `auto`, as the menus never do
   */
  // A Supervisor's panel starts the Supervisor's current agent only: one that ended on another agent (a bare
  // Codex Supervisor of an earlier build) offers no start there, whose check proves nothing (review r13, 2)
  // A role's start, likewise, only while the role is still on the agent the panel checked: a role moved to another
  // agent since would start that one (review r14, 1). An id the list does not hold (an earlier name such as
  // validator@codex) is the service's to resolve: the retry sends the agent it expects, and the service refuses
  // a role that now resolves to another, also when the file changed after this page looked (review r15)
  const roleMoved = (target: MissingStart) => { const r = target.profile.includes('@') ? status?.agentProfiles?.find(x => x.id === target.profile) : undefined; return !!r && r.adapter !== target.agent; };
  const expected = (target: MissingStart) => target.profile.includes('@') ? target.agent : undefined;
  const launchable = (target: MissingStart) => target.root ? !!status?.supervisorAgent && target.agent === status.supervisorAgent : (status?.profiles ?? []).some(p => p.id === target.agent) && !roleMoved(target) && offeredNow(target.profile, target.resume, target.agent);
  /** The start the panel was for; `check` false is Start anyway */
  const startAgain = (target: MissingStart, check = true) => {
    if (!launchable(target)) { setError(notOffered(target.agent)); return; }
    setMissing(null);
    // The Supervisor starts as the Supervisor, in its own folder and seat, never as a plain session there (r2, 4)
    if (target.root) void openSupervisor(true);
    else if (target.supervisor) void startExecutor(target.cwd, target.supervisor, target.profile, check, expected(target));
    else void start(target.profile, target.cwd, target.resume, 'app', check, target.plan, target.resume ? target.agent : undefined, target.resume ? undefined : expected(target), target.resume ? undefined : target.onBranch);
  };
  const supervisor = hosted.find(h => !h.exit && isSupervisor(h));
  // The "N need you" list (MCR-568): open or not, and the card a need link in a terminal asked for
  const [needsOpen, setNeedsOpen] = useState<{ focus: { key: string; at: number } | null } | null>(null);
  const needsButton = useRef<HTMLButtonElement>(null);
  useEffect(() => { if (!active) setNeedsOpen(null); }, [active]);
  // The one read of the cockpit (MCR-219): its panel over the Supervisor's terminal, the button and its list, and the need links in every terminal
  const supervisorShown = !!supervisor && slotsOf(layout).some(l => { const item = itemOf(l.pane); return item?.kind === 'session' && item.id === supervisor.id; });
  // Read with no Supervisor too: the list, and the rows that mark a session whose board holds anything
  const sessionMarks = useMemo(() => marksKey(hosted), [hosted]);
  const cockpitRead = useCockpit(active, supervisorShown, undefined, undefined, { quick: !!needsOpen, marks: sessionMarks });
  // The number and the rows need both reads: without the session list "0 need you" would be said of sessions nobody has looked at
  const needsRead = { cockpit: listed ? cockpitRead.cockpit : null, error: listError || cockpitRead.error };
  const offersRoots = useFeature(FEATURE.autoModeRoots);
  // One source for the number and the rows, so they cannot disagree
  const needs = useMemo(() => needsList(needsRead.cockpit, hosted, offersRoots), [needsRead.cockpit, hosted, offersRoots]);
  // The Work pane shows the same drafts, with no read of its own (MCR-822)
  useEffect(() => useDrafts.setState({ drafts: needs.drafts }), [needs.drafts]);
  // After a read that failed no row claims a board: the last good read may be out of date
  const boards = useMemo(() => boardCounts(cockpitRead.error ? null : cockpitRead.cockpit, hosted), [cockpitRead.cockpit, cockpitRead.error, hosted]);
  // The open needs, as `<part>/<id>`: the same set keeps the same function, so terminals look at their links again only when it changes
  // After a read that failed nothing is a need link (review 17589): the last good read may name a need that closed since
  const needKeys = !cockpitRead.error ? (cockpitRead.cockpit?.actions ?? []).filter(a => a.need && a.by).map(a => `${a.by}/${a.id}`).sort().join(' ') : '';
  const isNeed = useCallback((part: string, id: string) => needKeys.split(' ').includes(`${part}/${id}`), [needKeys]);
  // The references of each session's folder (MCR-455): what the person's setting makes a link in its terminal and its Conversation view
  const referencesOf = useReferenceMatchers();
  // A need link's own part in a terminal: the root Supervisor publishes under the role's key
  const needsOf = useMemo(() => {
    const made = new Map<string, NeedLinks>();
    return (session: string) => {
      const own = session === supervisor?.id ? ROOT_PART : session;
      let links = made.get(own);
      if (!links) { links = { open: isNeed, own }; made.set(own, links); }
      return needKeys ? links : undefined;
    };
  }, [isNeed, needKeys, supervisor?.id]);
  // A click on a need link: the list opens at the card, with or without a Supervisor. It answers nothing
  const followNeed = (part: string, id: string) => { if (isNeed(part, id)) setNeedsOpen({ focus: { key: `${part}/${id}`, at: Date.now() } }); };
  const openFromList = (id: string) => { setNeedsOpen(null); select(id); };
  // The session in whose box a click in the list placed a line. `held`: the session list has shown that line since (its `draft`),
  // so the note goes when the line does
  const [placedIn, setPlacedIn] = useState<{ id: string; held: boolean } | null>(null);
  const placedFromList = (id: string, shown: boolean) => {
    setPlacedIn({ id, held: false });
    void refresh();
    // The list was closed meanwhile: the keyboard stays where the person went, and the line waits under its note
    if (shown) { setNeedsOpen(null); follow(id); }
  };
  useEffect(() => {
    if (!placedIn) return;
    const held = hosted.some(h => h.id === placedIn.id && !h.exit && h.harness?.draft);
    if (held !== placedIn.held) setPlacedIn(held ? { id: placedIn.id, held } : null);
  }, [placedIn, hosted]);
  // Takes marks off through the app's gate (MCR-180), each only as it was shown: a newer one stays. A refusal is the caller's to show
  const seen = async (marks: { id: string; since: number }[]) => {
    const results = await Promise.allSettled(marks.map(m => harnessApi.ack(m.id, m.since)));
    await refresh();
    const failed = results.find(r => r.status === 'rejected');
    if (failed) throw failed.reason;
  };
  // The tile's line about the Supervisor folder's trust question goes once a Supervisor ran here (MCR-251 S2)
  useEffect(() => { if (supervisor && !liveList.supervisorStarted) setLiveList(prefs => ({ ...prefs, supervisorStarted: true })); }, [supervisor, liveList.supervisorStarted, setLiveList]);
  // One request at a time, whatever asks: the tile, or the retry of a Supervisor that ended with "not found",
  // whose button does not follow `starting` (MCR-320 review r3, 2). A ref: two clicks can come before a render
  const openingSupervisor = useRef(false);
  // `found`: the install panel's own fresh check found the agent, or the operator chose Start anyway there; the
  // page's earlier answer is asked again (review r12, 4)
  const openSupervisor = async (found = false) => {
    if (supervisor) { select(supervisor.id); return; }
    if (openingSupervisor.current) return;
    // Nothing before the status says what the running service starts (review r5)
    if (!status) { setError('The harness service has not answered yet. Try again in a moment.'); return; }
    if (found) lookForAgents();
    // Nor before the install check answered: a missing agent would start and end at once (review r12, 3)
    else if (lookingForAgents) { setError('Still looking for installed agents. Try again in a moment.'); return; }
    else if (supervisorMissing) { setError(`${agentLabel(status.supervisorAgent!)} is not installed, so no Supervisor can start. Install it (Settings → Agents), then open the Supervisor again.`); return; }
    if (status.legacyService && !status.supervisorAgent) { setError(`The running harness service is from an earlier build and starts no Supervisor with this one. ${LEGACY_SERVICE_HINT}`); return; }
    openingSupervisor.current = true;
    setStarting(true); setError('');
    try { const h = await harnessApi.supervisor(120, 32); await refresh(); select(h.id); }
    catch (e) { setError(err(e)); }
    finally { openingSupervisor.current = false; setStarting(false); }
  };
  const act = (fn: () => Promise<void>) => { fn().then(refresh).catch(e => setError(err(e))); };
  const finishClosing = useCallback((h: Hosted) => {
    const { id, exit } = h;
    const paneClosed = closing.current.get(id);
    if (!exit || paneClosed === undefined) return;
    const hasReport = !!h.harness?.attention?.report;
    if (!paneClosed || !hasReport) {
      keep.forget(id);
      setOpened(o => o.filter(x => x !== id));
      setLayout(l => removeSessionFromLayout(l, id));
      setSelected(s => s === id ? '' : s);
      if (!paneClosed) {
        if (closedHere.current.has(id) && h.harness?.worktree) closedOnForget.current.add(id);
        else pluginRegistry.emitEvent('session:closed', { id });
      }
    }
    if (hasReport) closing.current.set(id, true);
    else {
      closing.current.delete(id);
      // Only Close session checks a managed worktree before its session is forgotten (MCR-233): one that stayed is said here, with
      // the reason. A session that ended on its own keeps its worktree and its place in the list, and that is said too
      const byClose = closedHere.current.delete(id);
      const holds = !!h.harness?.worktree;
      void (byClose ? harnessApi.forget(id, true) : harnessApi.forget(id)).then(done => {
        if (closedOnForget.current.delete(id)) pluginRegistry.emitEvent('session:closed', { id });
        const note = keptWorktreeNote(done) || heldCheckoutNote(done, endedExecutor(h));
        if (note && mounted.current) setWorktreeNote(note);
        return refresh();
      // A close that was refused for its worktree stays on screen through the reads of the list: the session is still listed, to close again
      }).catch(e => { closedOnForget.current.delete(id); if (byClose && holds) { if (mounted.current) setWorktreeNote(`${incident('live.worktree.failed', err(e), id)}${endedExecutor(h) ? ' (the session is under Ended executors)' : ''}`); } else setError(err(e)); });
    }
  }, [refresh]);
  const close = (h: Hosted) => {
    if (!closing.current.has(h.id)) closing.current.set(h.id, false);
    closedHere.current.add(h.id);
    // A session that ended and stayed listed for its worktree has nothing to hang up: its close is the forget
    if (h.exit) { finishClosing(h); return; }
    // The process can exit between the list read and HUP: the list then shows it ended, and the poll applies the close. A HUP
    // that failed for a session still running (or a list that cannot be read) is no Close session: its later exit checks no worktree
    harnessApi.signal(h.id, 'HUP').then(refresh).catch(async e => {
      setError(err(e));
      const row = await harnessApi.list().then(rows => rows.find(r => r.id === h.id), () => undefined);
      if (!row?.exit) closedHere.current.delete(h.id);
      await refresh();
    });
  };
  useEffect(() => {
    hosted.forEach(finishClosing);
    const listed = new Set(hosted.map(h => h.id));
    for (const id of closing.current.keys()) if (!listed.has(id)) closing.current.delete(id);
    for (const id of closedHere.current) if (!listed.has(id)) closedHere.current.delete(id);
  }, [hosted, finishClosing]);
  const quit = (h: Hosted) => {
    if (!closing.current.has(h.id)) closing.current.set(h.id, false);
    finishClosing(h);
    void refresh();
  };
  const copyReference = (h: Hosted) => {
    navigator.clipboard.writeText(sessionReference(h, titles)).then(() => { setReferenced(h.id); setTimeout(() => setReferenced(r => r === h.id ? '' : r), 1500); }).catch(e => setError(err(e)));
  };
  /**
   * Restarted sessions continue under new ids (`moved`, old to new): each takes the old one's panes, its
   * place among the opened (a pane that shows it without being the selected one needs its terminal),
   * its places in Back and Forward, and the selection. One for a session's own restart; every resumed
   * one for the runner restart (MCR-271). The list is read first, so the new ids are known.
   */
  const moveSessions = (moved: ReadonlyMap<string, string>) => {
    if (!moved.size) return;
    setOpened(o => [...new Set(o.map(x => moved.get(x) ?? x))]);
    setLayout(l => moveSessionsInLayout(l, moved));
    setHistory(hist => renamed(hist, moved));
    const to = moved.get(selected);
    if (to) select(to);
  };
  /** The agent is ended and continues its conversation in a new process, with today's settings and tools. */
  const restart = (h: Hosted) => {
    setError('');
    harnessApi.restart(h.id).then(async fresh => {
      await refresh();
      moveSessions(new Map([[h.id, fresh.id]]));
      if (fresh.movedAgent) showRecordedError(`${sessionLabel(h)} now runs ${agentLabel(fresh.meta.profile)}, as its role says, so it started a new conversation: the earlier one belongs to ${agentLabel(h.meta.profile)}.`);
      else if (!fresh.resumed) showRecordedError(`${sessionLabel(h)} had no saved conversation to continue: it started fresh in the same folder.`);
    }).catch(e => { setError(err(e)); void refresh(); });
  };
  // The runner restart from Settings (MCR-271): read the list, then move what it resumed, and read the
  // earlier sessions again. A session it did not resume (a shell, no transcript, a failed resume) is not
  // in the map: the new runner does not list it, so its pane shows the empty pane, as before
  const moveAfterRefresh = useRef(moveSessions);
  moveAfterRefresh.current = moveSessions;
  useEffect(() => {
    const moved = (e: Event) => {
      const detail: unknown = (e as CustomEvent).detail;
      const pairs = Object.entries(detail && typeof detail === 'object' ? detail : {}).filter((p): p is [string, string] => typeof p[1] === 'string' && !!p[0] && !!p[1]);
      void refresh().then(() => moveAfterRefresh.current(new Map(pairs)));
      loadResumable();
    };
    window.addEventListener(SESSIONS_MOVED, moved);
    return () => window.removeEventListener(SESSIONS_MOVED, moved);
  }, [refresh, loadResumable]);
  /** A new session that works for `supervisorId`, in `dir`; its agent is checked first as in `start` (MCR-281) */
  const startExecutor = async (dir: string, supervisorId: string, profile: string, check = true, expectAgent?: string) => {
    setStarting(true); setError('');
    try {
      if (!offeredNow(profile)) throw new Error(notOffered(profile));
      const agent = check && isCheckedProgram(profile) ? profile : null;
      const asked = agent ? await askAgent(agent, dir) : null;
      if (agent && asked && !asked.ready) {
        setMissing({ agent, profile, cwd: dir, resume: '', supervisor: supervisorId, check: asked.check });
        return;
      }
      if (profile.includes('@')) expectAgent ??= status?.agentProfiles?.find(x => x.id === profile)?.adapter;
      const x = expectAgent ? await harnessApi.spawn(profile, dir, 120, 32, undefined, supervisorId, undefined, expectAgent) : await harnessApi.spawn(profile, dir, 120, 32, undefined, supervisorId); setMissing(null); await refresh(); select(x.id); loadResumable();
    }
    catch (e) { setError(err(e)); }
    finally { setStarting(false); }
  };
  const connect_to = (id: string, supervisorId: string | null) => { setBinding(''); act(async () => { await harnessApi.bind(id, supervisorId); }); };
  // The service refuses a `since` that is no longer the session's hold, so a later hold stays
  const clearHold = (h: Hosted): Action[] => {
    const since = clearableHold(h);
    return since === undefined ? [] : [{ label: 'Clear hold', icon: <Eraser size={13}/>, title: 'Only after you looked at its input box and found it empty: what waits for this session may then be typed there', asOpened: true, run: () => act(() => harnessApi.clearDraft(h.id, since)) }];
  };
  // One at a time, the native question included: a second click does nothing (MCR-548)
  const granting = useRef(false);
  const reviewGrant = (h: Hosted): Action[] => {
    if (h.exit || !h.reviewGrant) return [];
    const grant = h.reviewGrant === 'open';
    return [{ label: grant ? 'Allow automatic review for its Codex executors…' : 'Withdraw automatic review for its Codex executors…', icon: grant ? <ShieldCheck size={13}/> : <ShieldOff size={13}/>, asOpened: true, run: () => {
      if (granting.current) return;
      granting.current = true;
      setError('');
      act(async () => { try { await harnessApi.reviewGrant(h.id, grant); } finally { granting.current = false; } });
    } }];
  };
  const actions = (h: Hosted): Action[] => [
    // Any agent session can have executors; the Supervisor sees everything already
    ...(isAgent(h) && !isSupervisor(h) && supervisionOn ? offered(knownAgents(), foundAgents).filter(a => a.takesTasks && startable.some(p => p.id === a.id)).map(a => ({ label: `New executor (${a.label}) · Beta`, icon: <CornerDownRight size={13}/>, run: () => void startExecutor(h.cwd, h.id, a.id) })) : []),
    ...(!h.exit && !isSupervisor(h) && !h.harness?.supervisor && supervisionOn ? [{ label: 'Connect to supervisor…', icon: <Link2 size={13}/>, run: () => setBinding(h.id) }] : []),
    ...(!h.exit && h.harness?.supervisor ? [{ label: 'Detach from supervisor', icon: <Unlink size={13}/>, run: () => connect_to(h.id, null) }] : []),
    ...reviewGrant(h),
    ...clearHold(h),
    ...(unitsOn && h.meta.unitRun ? [{ label: 'View unit run', icon: <ListChecks size={13}/>, title: 'The task, branch, tested commit, verdict and findings of this member\'s run', run: () => void viewUnitRun(h) }] : []),
    { label: 'Colour…', icon: <Palette size={13}/>, run: () => setColouring(h.id) },
    { label: 'Copy reference', icon: <Copy size={13}/>, run: () => copyReference(h) },
    ...(canRestart(h, !!status?.legacyService) ? [{ label: 'Restart (reload settings)', icon: <RotateCw size={13}/>, run: () => restart(h) }] : []),
    // An ended session is listed without a report only while it holds a managed worktree (MCR-233): its close checks the checkout
    ...(!h.exit || (h.harness?.worktree && !h.harness.attention?.report) ? [{ label: 'Close session', icon: <X size={13}/>, run: () => close(h) }] : []),
    ...(h.exit && h.harness?.attention?.report ? [{ label: 'Mark report as seen', icon: <Check size={13}/>, run: () => act(() => harnessApi.ack(h.id, h.harness!.attention!.since)) }] : []),
  ];
  const names = new Map(hosted.map(h => [h.id, sessionLabel(h)]));
  const addFolder = (raw: string) => {
    const input = raw.trim();
    const path = /^[A-Za-z]:[\\/]$/.test(input) ? input : input.replace(/[\\/]+$/, '') || '/';
    if (!path) return;
    if (!pinned.includes(path)) pin([...pinned, path]);
    setCwd('');
  };
  const home = status?.home ?? '';
  const allSections = useMemo(() => directorySections(shownHosted, resumable.filter(r => !/[\\/]agent-mcr[\\/]supervisor$/.test(r.cwd)), pinned, sectionBySession), [shownHosted, resumable, pinned, sectionBySession]);
  // Keep hidden leads in the tree so their executors keep their place when a lead exits.
  const rowsInSection = (path: string) => relationRows(ordered.filter(h => sectionBySession.get(h.id) === path), hosted)
    .filter(r => shownIds.has(r.session.id));
  const endedSections = useMemo(() => directorySections(endedExecutors, [], [], sectionBySession), [endedExecutors, sectionBySession]);
  // Hidden folders and past sessions leave the list before anything is counted (MCR-107)
  const { shown: sections, hidden: hiddenFolders } = useMemo(() => folderVisibility(allSections, liveList), [allSections, liveList]);
  const recentHistory = sections.filter(d => !d.sessions.length && !d.pinned).sort((a, b) => b.latest - a.latest).slice(0, HISTORY_FOLDERS);
  const shown = allHistory ? sections : sections.filter(d => d.sessions.length || d.pinned || recentHistory.includes(d));
  const hideFolder = (path: string) => setLiveList(p => ({ ...p, hiddenFolders: [...p.hiddenFolders.filter(x => x !== path), path], shownFolders: p.shownFolders.filter(x => x !== path) }));
  // Shown again by the person: also over the automatic rule, or a folder that is gone or temporary would stay out with that reason
  const showFolder = (path: string, reason: HiddenReason, earlier: string[]) => setLiveList(p => reason === 'hidden' ? { ...p, hiddenFolders: p.hiddenFolders.filter(x => x !== path), shownFolders: [...p.shownFolders.filter(x => x !== path), path] }
    : reason === 'sessions hidden' ? { ...p, hiddenSessions: p.hiddenSessions.filter(id => !earlier.includes(id)) }
    : { ...p, shownFolders: [...p.shownFolders.filter(x => x !== path), path] });
  /** All past sessions of a folder, hidden ones too: what "show them" brings back */
  const sessionsOf = (path: string) => allSections.find(x => x.path === path)?.earlier.map(r => r.id) ?? [];
  const hideSession = (id: string) => setLiveList(p => ({ ...p, hiddenSessions: [...p.hiddenSessions.filter(x => x !== id), id] }));
  // A hidden past session that left the history (resumed, or older than it reaches) needs no place in the
  // settings. Folders are never dropped: whether a folder is still in the list depends on more than the
  // history (the status, a profile turned off), and a lost choice costs more than a few kept bytes
  useEffect(() => {
    if (!pastSessions.length || !liveList.hiddenSessions.length) return;
    const known = new Set(pastSessions.map(r => r.id));
    if (liveList.hiddenSessions.some(id => !known.has(id))) setLiveList(p => ({ ...p, hiddenSessions: p.hiddenSessions.filter(id => known.has(id)) }));
  }, [pastSessions, liveList.hiddenSessions, setLiveList]);
  // A session's colour marks each conversation it holds: the first once the agent reports it, a new one after
  // `/clear`; a coloured chat continued from history colours its session. Colours are never dropped by what
  // the lists show: a closed chat is missing from both until the history is read again, a harness turned off
  // or a chat older than the history leaves it too, and the map stays a few bytes
  useEffect(() => {
    // Asked before any write: `hosted` is a new list at every read, and a write of the same settings is still a write
    if (hosted.reduce(adoptColour, liveList.colours) === liveList.colours) return;
    setLiveList(p => { const colours = hosted.reduce(adoptColour, p.colours); return colours === p.colours ? p : { ...p, colours }; });
  }, [hosted, liveList.colours, setLiveList]);

  // A conversation of an agent that is no longer installed is not offered to resume here (MCR-406 review r1)
  // and none while the check has not answered (review r2): undefined, it could not tell, offers every one
  const projectResumables = useMemo(() => resumable.filter(r => r.cwd === cwd && (foundAgents === undefined || (!!foundAgents && foundAgents.includes(r.agent)))), [resumable, cwd, foundAgents]);
  const selectedResume = useMemo(() => projectResumables.find(r => r.id === resume) ?? null, [projectResumables, resume]);
  const selectProjectCwd = (dir: string) => { setCwd(dir); setResume(''); };

  const formatPastLabel = (r: Resumable) => {
    const harnessName = agentShort(r.agent);
    const raw = (r.title || titles[r.id] || '').trim();
    const openTag = maybeOpenElsewhere(r, Date.now()) ? ' · open?' : '';
    let role = r.role || '';
    let tags = [...(r.tags ?? [])];
    for (const enricher of pluginRegistry.getSessionEnrichers()) {
      const extra = enricher.enrichResumable?.(r);
      if (extra?.role && !role) role = extra.role;
      if (extra?.tags?.length) tags = [...new Set([...tags, ...extra.tags])];
    }
    return {
      title: raw || `${harnessName} session`,
      meta: `${formatAge(r.modified)} · ${harnessName}${openTag}`,
      role,
      chips: tags.slice(0, 3),
    };
  };
  const supervisorSummary = supervisor ? sessionSummary(supervisor, Date.now()) : null;
  const supervisorColour = supervisor ? ownColour(supervisor, liveList.colours) : undefined;
  const hostedById = useMemo(() => new Map(hosted.map(h => [h.id, h])), [hosted]);
  const latestRowHandlers = useRef<RowHandlers | null>(null);
  useLayoutEffect(() => {
    latestRowHandlers.current = {
      select,
      reference: h => sessionReference(h, titles),
      actions,
      connect: connect_to,
      cancelBinding: () => setBinding(''),
      colour: pickColour,
      stopColouring: () => setColouring(''),
    };
  });
  // The row can skip a render while a menu action still sees the latest Live state.
  const rowHandlers = useMemo<RowHandlers>(() => ({
    select: id => latestRowHandlers.current!.select(id),
    reference: h => latestRowHandlers.current!.reference(h),
    actions: h => latestRowHandlers.current?.actions(h) ?? [],
    connect: (id, supervisorId) => latestRowHandlers.current!.connect(id, supervisorId),
    cancelBinding: () => latestRowHandlers.current!.cancelBinding(),
    colour: (h, c) => latestRowHandlers.current!.colour(h, c),
    stopColouring: () => latestRowHandlers.current!.stopColouring(),
  }), []);
  const bindingChoices = useMemo(() => {
    const h = binding && hosted.find(row => row.id === binding);
    if (!h) return null;
    const below = executorsBelow(h.id, hosted);
    const candidates = hosted.filter(x => isAgent(x) && !isSupervisor(x) && x.id !== h.id && !below.has(x.id));
    const choices = supervisorChoices(h, candidates);
    return {
      here: choices.here.map((x): [string, string] => [x.id, liveSessionLabel(x, titles)]),
      elsewhere: choices.elsewhere.map((x): [string, string] => [
        x.id, `${liveSessionLabel(x, titles)} · ${shortPath(tildePath(x.cwd, home))}`,
      ]),
    };
  }, [binding, hosted, titles, home]);
  const [rowClock, setRowClock] = useState(0);
  const hasTimedRows = resumable.length > 0 || hosted.some(h => rowUsesClock(h, indexedSession(h, metrics)));
  useEffect(() => {
    if (!active || !hasTimedRows) return;
    const tick = () => { if (!document.hidden) setRowClock(Date.now()); };
    tick();
    const timer = setInterval(tick, 30_000);
    document.addEventListener('visibilitychange', tick);
    return () => { clearInterval(timer); document.removeEventListener('visibilitychange', tick); };
  }, [active, hasTimedRows]);

  /** The section supplies the relative folder for an executor listed below its supervisor. */
  const row = ({ session: h, depth, executors, elsewhere }: RelationRow, section = h.cwd, memberLine?: string) => {
    const session = indexedSession(h, metrics);
    return <LiveSessionRow memberLine={memberLine} key={h.id} h={h} depth={depth} executors={executors} section={section}
      elsewhereCwd={elsewhere?.cwd} elsewhereLabel={elsewhere ? sessionLabel(elsewhere) : ''} home={home}
      label={sessionLabel(h)} selected={h.id === selected} copied={h.id === referenced}
      peerNames={h.peers?.map(id => names.get(id) ?? id).join(', ') ?? ''}
      supervisorName={names.get(h.harness?.supervisor ?? '') ?? 'a session'}
      session={session} boardEntries={boards.get(h.id)?.entries ?? 0} boardNeeds={boards.get(h.id)?.needs ?? 0} clock={rowUsesClock(h, session) ? rowClock : 0}
      choices={binding === h.id ? bindingChoices : null} colour={shownColour(h, hostedById, liveList.colours)} ownColour={ownColour(h, liveList.colours)} colouring={colouring === h.id} handlers={rowHandlers}/>;
  };

  const sectionRows = (path: string) => {
    const rows = rowsInSection(path);
    if (!unitsOn) return rows.map(r => row(r, path));
    return unitGroups(rows).map(group => {
      if (!Array.isArray(group)) return row(group, path);
      const first = group[0].session;
      const run = first.meta.unitRun;
      const expanded = !!liveList.expandedRuns?.includes(run);
      const toggle = () => setLiveList(p => {
        const others = (p.expandedRuns ?? []).filter(id => id !== run);
        return { ...p, expandedRuns: expanded ? others : [...others.slice(-99), run] };
      });
      return <LiveUnitTile key={run} members={group} expanded={expanded} toggle={toggle} select={select}
        menu={<RowMenu label={`Actions for unit run ${run.slice(0, 8)}`} actions={[{ label: 'Unit runs…', icon: <ListChecks size={13}/>, run: () => void viewUnitRun(first) }]}/>}
        row={(r, line) => row(r, path, line)}/>;
    });
  };

  const sidebarOverride = pluginRegistry.getOverride('live:sidebar');
  const newAgentOverride = pluginRegistry.getOverride('live:new-agent');
  const layoutBarOverride = pluginRegistry.getOverride('live:layout-bar');
  const paneTools = pluginRegistry.getOverride('live:pane-tools');
  const sessionHeaderOverride = pluginRegistry.getOverride('live:session-header');

  const closeNewAgent = () => { setNewAgentOpen(false); setProjectFilter(''); setResume(''); };
  /** The chosen harness can start in plan mode, and a new session is asked for (MCR-318) */
  const plansFirst = !selectedResume && !!status?.profiles.find(p => p.id === profile)?.planFirst;
  /** A branch of its own is offered for a new session of an agent (the service gives a terminal no worktree), with the managed worktrees of roles and supervision (MCR-233) */
  const branchOffered = supervisionOn && !selectedResume && !!knownAgents().find(a => a.id === profile)?.isAgent;
  const branchAsked = branchOffered && onBranch;
  /** The New agent dialog starts the unit in place of a session: the session's controls are not shown */
  const unitChosen = unitsOn && asUnit && !selectedResume;
  /** What is known to ask in the session the dialog would start (MCR-703). Not on a branch: its folder is made at the start */
  const dialogAsks = useStartAsks(newAgentOpen && !selectedResume && !unitChosen && !branchAsked ? cwd : '', profile);
  /** The same for the folder whose "+" menu was opened last, for each choice in it */
  const [menuAsks, setMenuAsks] = useState<{ folder: string; asks: Record<string, StartAsks | null> } | null>(null);
  const menuAsked = useRef(0);
  const askForMenu = (folder: string, profiles: string[]) => {
    const asked = ++menuAsked.current;
    setMenuAsks(null);
    readStartAsks(profiles, folder).then(asks => { if (asks && asked === menuAsked.current) setMenuAsks({ folder, asks }); });
  };
  const askedTitle = (folder: string, id: string, title?: string) => [title, ...startAsksText(menuAsks?.folder === folder ? menuAsks.asks[id] : null)].filter(Boolean).join('\n') || undefined;
  const defaultNewAgent = () => (
    <Dialog open={newAgentOpen} onClose={closeNewAgent} title="New agent" size="lg" footerLayout="spread" footer={<>
      <Button variant="ghost" size="sm" onClick={closeNewAgent}>Cancel</Button>
      {/* The pane is the one the dialog was asked from: the dialog is closed at the click, as the start needs nothing more */}
      {unitChosen && <Button variant="primary" size="sm" icon={<Play size={12}/>} disabled={!cwd || !!unitUnavailable(savedUnit?.agent) || unitsStarting.includes(cwd)} title={UNIT_START}
        onClick={() => { const pane = unitPane.current; closeNewAgent(); void startUnit(cwd, pane); }}>Start {savedUnit?.label ?? 'Feature delivery'}</Button>}
      {!unitChosen && <Button variant="primary" size="sm" icon={<Play size={12}/>} disabled={!status || (!selectedResume && !startable.some(p => p.id === profile)) || (!cwd && !selectedResume) || starting || (branchAsked && !branch.trim())} onClick={() => void start(profile, cwd, selectedResume?.id ?? '', 'app', true, plansFirst ? planFirst : undefined, undefined, undefined, branchAsked ? branchRequest(branch, branchBase) : undefined)}>
        {starting ? 'Starting…' : selectedResume ? `Resume ${agentShort(selectedResume.agent)}` : `Start ${(status?.profiles ?? []).find(p => p.id === profile)?.label ?? profile}`}
      </Button>}
    </>}>
      <div className="hs-modal-body">
        <div className="hs-palette-search">
          <Search size={14} className="hs-search-icon"/>
          <input autoFocus value={projectFilter} onChange={e => setProjectFilter(e.target.value)} onKeyDown={e => {
            if (e.key === 'Enter' && projectFilter.trim()) {
              e.preventDefault();
              const q = projectFilter.trim();
              const first = suggestions.find(d => d.toLowerCase().includes(q.toLowerCase()));
              if (first) selectProjectCwd(first);
              else if (isAbsolutePath(q)) selectProjectCwd(q);
            }
          }} placeholder="Filter projects or paste a folder path…" aria-label="Filter projects"/>
          <Button variant="secondary" size="sm" icon={<FolderOpen size={13}/>} onClick={async () => { try { const dir = await pickDirectory(); if (dir) { selectProjectCwd(dir); setProjectFilter(''); } } catch (e) { setError(err(e)); } }}>Browse…</Button>
        </div>
        <div className="hs-split-picker">
          <div className="hs-split-col">
            <div className="hs-modal-label">Projects</div>
            <div className="hs-folder-list">
              {isAbsolutePath(projectFilter.trim()) && !suggestions.includes(projectFilter.trim()) && (
                <button type="button" className={`hs-folder-opt${cwd === projectFilter.trim() ? ' active' : ''}`} onClick={() => selectProjectCwd(projectFilter.trim())}>
                  <Folder size={14}/>
                  <span className="hs-folder-opt-name">Custom path</span>
                </button>
              )}
              {suggestions.filter(d => !projectFilter.trim() || d.toLowerCase().includes(projectFilter.trim().toLowerCase())).map(dir => {
                const count = resumable.filter(r => r.cwd === dir).length;
                return <button key={dir} type="button" className={`hs-folder-opt${cwd === dir ? ' active' : ''}`} onClick={() => selectProjectCwd(dir)} title={dir}>
                  <Folder size={14}/>
                  <span className="hs-folder-opt-name">{base(dir)}</span>
                  {count > 0 && <span className="hs-folder-badge">{count}</span>}
                </button>;
              })}
            </div>
          </div>
          <div className="hs-split-col">
            <div className="hs-modal-label">Session in {cwd ? base(cwd) : 'project'}</div>
            <div className="hs-session-picks">
              <button type="button" className={`hs-session-pick${!selectedResume && !unitChosen ? ' active' : ''}`} onClick={() => { setResume(''); setAsUnit(false); }}>
                <Plus size={14}/>
                <span className="hs-session-pick-text">
                  <strong>New session</strong>
                  <small>Start fresh</small>
                </span>
              </button>
              {unitsOn && <button type="button" className={`hs-session-pick${unitChosen ? ' active' : ''}`} onClick={() => { setResume(''); setAsUnit(true); }}>
                <Users size={14}/>
                <span className="hs-session-pick-text">
                  <strong>{savedUnit?.label ?? 'Feature delivery'}</strong>
                  <small>{savedUnit ? whoRuns(savedUnit) : 'Claude lead, engineers and independent review'}</small>
                </span>
              </button>}
              {/* Past conversations are continued, not started: a line apart from the two that start */}
              {unitsOn && projectResumables.length > 0 && <div className="hs-session-picks-rule" role="separator" aria-label="Past sessions"/>}
              {projectResumables.map(r => {
                const info = formatPastLabel(r);
                return <button key={r.id} type="button" className={`hs-session-pick${resume === r.id ? ' active' : ''}`} onClick={() => { setResume(r.id); setAsUnit(false); }} title={info.title}>
                  <AgentMark profile={r.agent} size={14}/>
                  <span className="hs-session-pick-text">
                    {info.role && <span className="hs-role-pill" title="Guessed from the tools the session used, not reported by the agent">{info.role}</span>}
                    <strong>{info.title}</strong>
                    <small>{info.meta}</small>
                    {info.chips.length > 0 && <span className="hs-session-chips">{info.chips.map(c => <span key={c}>{c}</span>)}</span>}
                  </span>
                </button>;
              })}
              {projectResumables.length === 0 && !lookingForAgents && <p className="hs-modal-hint">{resumable.some(r => r.cwd === cwd)
                ? 'This folder has past sessions, but not of an installed agent. Install the agent to continue them.'
                : 'No past sessions recorded for this folder yet.'}</p>}
            </div>
          </div>
        </div>
        {unitChosen && <div className="hs-modal-sec">
          <p className="hs-modal-hint">{savedUnit ? whoRuns(savedUnit) : 'Claude lead, engineers and independent review'}. {UNIT_START}</p>
          {unitUnavailable(savedUnit?.agent) && <p className="hs-modal-hint" role="status">{unitUnavailable(savedUnit?.agent)}</p>}
        </div>}
        {!selectedResume && !unitChosen && <div className="hs-modal-sec">
          <div className="hs-modal-label">Harness</div>
          <div className="hs-pills" role="radiogroup" aria-label="Launch profile">
            {lookingForAgents && <p className="hs-modal-hint">Looking for agents…</p>}
            {/* An older service that outlived the update may start none of them with this build's line (review r18) */}
            {/* Restarting the service cannot help when nothing is installed: then it says so (review r19, 1) */}
            {!lookingForAgents && status?.legacyService && !startable.some(p => p.id !== 'shell') && <p className="hs-modal-hint">{Array.isArray(foundAgents) && !foundAgents.some(id => id !== 'shell')
              // A copy off PATH is not on this list either: Settings → Agents shows it and its PATH line (review r20, 3)
              ? 'No agent was found on your PATH. Settings → Agents shows what it found, and the install guides.'
              : `The running harness service is from an earlier build and starts none of your agents with this one. ${LEGACY_SERVICE_HINT}`}</p>}
            {startable.map(p => (
              <button key={p.id} type="button" role="radio" aria-checked={profile === p.id} className={`hs-pill${profile === p.id ? ' active' : ''}`} onClick={() => { picked.current = p.id; setProfile(p.id); }}
                // The line as the start will be: in plan mode while the box below is checked (MCR-318)
                title={p.planFirst && planFirst ? p.command.replace(/(--permission-mode )\S+/, '$1plan') : p.command}>
                <AgentMark profile={p.id} size={13}/>
                <span>{agentShort(p.id)}</span>
                <ChannelBadge channel={status?.agentChannels?.[p.id]}/>
              </button>
            ))}
          </div>
          {plansFirst && <label className="hs-modal-check" title="The session explores and shows you its plan before it changes anything. You answer the plan in its terminal; it is also under Reports">
            <input type="checkbox" checked={planFirst} onChange={e => setPlanFirst(e.target.checked)}/>
            <span>Start in plan mode</span>
          </label>}
          {branchOffered && <label className="hs-modal-check" title="The harness makes a Git worktree for the branch and starts the session in it, so this session's changes stay apart from the folder's own checkout">
            <input type="checkbox" checked={onBranch} onChange={e => { setOnBranch(e.target.checked); setBranchError(''); }}/>
            <span>Work on a branch, in a worktree of its own</span>
            <ChannelBadge channel="beta"/>
          </label>}
          {branchAsked && <div className="hs-branch">
            <input value={branch} onChange={e => { setBranch(e.target.value); setBranchError(''); }} placeholder="Branch: a new name, or one that exists" aria-label="Branch" spellCheck={false} autoCapitalize="off" autoCorrect="off"/>
            <input value={branchBase} onChange={e => { setBranchBase(e.target.value); setBranchError(''); }} placeholder="From: what the folder has checked out" aria-label="Base of a new branch" spellCheck={false} autoCapitalize="off" autoCorrect="off"/>
          </div>}
          {branchAsked && <p className="hs-modal-hint">The session starts in a new folder, wt/{'<branch>'} beside the repository{cwd ? `; ${base(cwd)} must be the top folder of a Git checkout` : ''}. A new branch starts from the base, and a branch that exists is checked out as it is. Closing the session removes the checkout when it is clean and its commits are merged or pushed; otherwise it is kept. Git keeps the branch.</p>}
          {branchAsked && branchError && <div className="hs-error" role="alert">{branchError}</div>}
          <div role="status">{startAsksText(dialogAsks).map(text => <p key={text} className="hs-modal-hint">{text}</p>)}</div>
        </div>}
        <input type="hidden" aria-label="Working folder" value={cwd} readOnly/>
      </div>
    </Dialog>
  );

  const defaultSidebar = () => (
    <Pane as="aside" className="hs-list" aria-label="Hosted sessions" title="Sessions" tools={<>
      <Button variant="ghost" size="xs" icon={<FolderPlus size={14}/>} aria-label="Add project" title="Add a project: choose a folder to work in" onClick={async () => { try { const dir = await pickDirectory(); if (dir) addFolder(dir); } catch (e) { setError(err(e)); } }}/>
      <NeedsButton list={needs} read={needsRead} open={!!needsOpen} anchor={needsButton} onToggle={() => setNeedsOpen(open => (open ? null : { focus: null }))}/>
    </>}>
      <div className="hs-list-body">
      {error && <div className="hs-error" role="alert">{error}</div>}
      {unitFailures.map(said => <div key={said} className="hs-error" role="alert">{said} <Button variant="ghost" size="xs" onClick={() => setUnitFailures(all => all.filter(one => one !== said))}>Dismiss</Button></div>)}
      {unitAuto && <div className="hs-modal-hint hs-unit-auto" role="status"><div className="hs-unit-auto-text" tabIndex={0}>{unitAuto}</div><Button variant="ghost" size="xs" onClick={() => setUnitAuto('')}>Dismiss</Button></div>}
      {bannerNote && <div className="hs-error" role="status">{bannerNote}</div>}
      {worktreeNote && <div className="hs-error" role="status">{worktreeNote}</div>}
      {status?.storeNotice && (() => {
        const notice = status.storeNotice;
        const lines = storeNoticeLines(notice);
        return (
          <div className="hs-error hs-store-notice" role="alert">
            <p>{lines.what}</p>
            <p>{lines.kept}</p>
            {!notice.frozen && <Button variant="ghost" size="xs" onClick={() => { void harnessApi.storeNoticeSeen().then(left => { if (mounted.current) setStatus(s => s && { ...s, storeNotice: left }); }).catch(e => setError(String(e))); }}>Dismiss</Button>}
          </div>
        );
      })()}
      {pluginRegistry.getSidebarSections().map(section => (
        <div key={section.id} className="hs-plugin-sidebar-section">
          {section.render(controller)}
        </div>
      ))}
      {(supervisor || supervisionOn) && <div className={`hs-supervisor${supervisor ? ' running' : ''}${supervisor && supervisor.id === selected ? ' selected' : ''}${supervisor && needsYou(supervisor) ? ' needs-you' : ''}${supervisorColour ? ' tagged' : ''}`} style={tileStyle(supervisorColour)}>
        <button type="button" className="hs-supervisor-open" disabled={!status || starting || (!supervisor && (!status.supervisorAgent || supervisorMissing || lookingForAgents))} onClick={() => void openSupervisor()}
          title={`Supervisor: ${agentLabel(supervisor?.meta.profile ?? status?.supervisorAgent ?? 'none')}${!supervisor && supervisorMissing ? ', not installed' : !supervisor && lookingForAgents ? ' (looking for agents…)' : ''}. It sees and directs the other sessions. Only you can answer their permission prompts. Its agent is the supervisor role's, in Settings → Roles.`}>
          <Radar size={15}/>
          <span className="hs-item-text">
            <strong>{supervisor ? 'Supervisor' : 'Open supervisor'}{supervisor && <span className={`hs-dot ${hostedState(supervisor)}`} aria-label={STATE_LABEL[hostedState(supervisor)]}/>}</strong>
            {!supervisor && status?.supervisorAgent === 'claude' && !liveList.supervisorStarted && <small className="hs-supervisor-note">Claude asks whether you trust Agent MCR's own folder. It holds nothing of yours.</small>}
            {supervisor && referenced === supervisor.id && <small>reference copied</small>}
            {supervisor && needsYou(supervisor) && <small className="hs-needs">{supervisor.harness?.attention?.text}</small>}
            {supervisor?.harness?.attention?.waitingWork && <small className="hs-needs">{supervisor.harness.attention.waitingWork}</small>}
            {supervisorSummary && <small className="hs-status" title={supervisorSummary.full || undefined}>{supervisorSummary.lead && <span className="hs-lead">{supervisorSummary.lead}</span>}{supervisorSummary.text && <span>{supervisorSummary.text}</span>}</small>}
          </span>
        </button>
        {supervisionOn && <span className="hs-actions hs-supervisor-settings">
          <button type="button" aria-label="Customise Supervisor role" title="Customise Supervisor role in Settings → Roles"
            onClick={() => useStore.getState().setSettingsOpen(true, 'supervisor')}><Settings size={15} aria-hidden="true"/></button>
        </span>}
        {supervisor && <RowMenu label="Actions for the supervisor" actions={actions(supervisor)}/>}
        {supervisor && colouring === supervisor.id && <ColourStrip label="the supervisor" value={supervisorColour ?? 'none'} onPick={c => pickColour(supervisor, c)} onClose={() => setColouring('')}/>}
      </div>}
      {/* A newer Agent MCR, and a runner of another build (MCR-401) */}
      <UpdateBar home={status?.home} ready={!!status && !gate} onStarted={id => { void refresh().then(() => select(id)); }}/>
      {/* An install's own terminal is not a first session: the card goes on to step 2 after it (review 17904 P2-2) */}
      <Welcome consent={gate ?? (status ? 'allowed' : null)} sessions={listed ? hosted.some(h => !h.meta.install) : null} status={status} starting={starting} onAllowed={connect} onFolder={addFolder} onStart={(p, dir) => void start(p, dir, undefined, 'app', true, quickPlan(p))} installing={installing} installed={installed} onInstall={id => void runInstall(id, null)} onChecked={lookForAgents} offered={Array.isArray(foundAgents) ? foundAgents : foundAgents === undefined ? 'any' : null}/>
      {status && <EarlierOffer refused={resumableRefused} granted={sessionAccess} error={earlierError}/>}
      {/* Memory is a service's: no card while the background is not allowed or the service cannot be asked */}
      {!gate && status && <MemoryCard/>}
      <ul className="hs-dirs">
        {shown.map(d => {
          const name = tildePath(d.path, home);
          const open = earlierOpen.has(d.path);
          return <li key={d.path} className={`hs-dir${d.sessions.some(h => !h.exit) ? ' live' : ''}`} aria-label={`Folder ${d.path}`}>
            <header className="hs-dir-head">
              <span className="hs-dir-path" title={d.path}>{shortPath(name)}</span>
              <span className="hs-dir-rule"/>
              {(d.pinned || d.sessions.length > 0) && <RowMenu className="hs-dir-tools" label={`Start a session in ${d.path}`} title={`Start a session in ${name}`} icon={<Plus size={13}/>} disabled={(!startable.length && !unitsOn) || starting}
                onOpen={() => askForMenu(d.path, [...startable, ...(status?.agentProfiles ?? []).filter(p => startable.some(s => s.id === p.adapter))].map(p => p.id))}
                actions={[
                  ...startable.map(p => ({ label: withChannel(p.id === 'shell' ? 'Terminal' : p.label, status?.agentChannels?.[p.id]), title: askedTitle(d.path, p.id), icon: <AgentMark profile={p.id} size={13}/>, run: () => void start(p.id, d.path, undefined, 'app', true, quickPlan(p.id)) })),
                  // Agent profiles (MCR-126 P2): the id goes to the service, which starts the session from it
                  // Only while their agent is installed (MCR-406)
                  ...(status?.agentProfiles ?? []).filter(p => startable.some(s => s.id === p.adapter)).map(p => ({ label: agentProfileLabel(p), title: askedTitle(d.path, p.id, agentProfileTitle(p)), icon: <AgentMark profile={p.adapter} size={13}/>, run: () => void start(p.id, d.path) })),
                  ...(lookingForAgents ? [{ label: 'Looking for agents…', icon: <Search size={13}/>, run: () => {}, disabled: true }] : []),
                  // A saved unit (MCR-676): choosing it starts its lead in this folder, as an agent above starts a session. Its runs need no agent installed
                  ...(unitsOn ? [
                    { group: 'Units', label: savedUnit?.label ?? 'Feature delivery', detail: savedUnit ? whoRuns(savedUnit) : 'Claude lead, engineers and independent review', title: UNIT_START, icon: <Users size={13}/>, disabled: unitsStarting.includes(d.path), run: () => void startUnit(d.path, focusedPane) },
                    { label: 'Unit runs…', title: 'This folder\'s runs and their recovery', icon: <ListChecks size={13}/>, run: () => void openUnitRuns(d.path) },
                  ] : []),
                  // Last, so an answer that comes after the menu opened moves nothing under the pointer
                  ...(menuAsks?.folder === d.path && Object.values(menuAsks.asks).some(a => a?.willAsk.includes('no_root'))
                    ? [{ apart: true, label: 'No auto-mode root covers this folder', detail: 'Its sessions ask you more often', title: 'Hold the pointer over an agent to see what it will ask', icon: <ShieldQuestion size={13}/>, run: () => {}, disabled: true }] : []),
                ]}/>}
              {onSearch && <button type="button" className="hs-dir-start" title={`Search the history of ${name}`} aria-label={`Search the history of ${d.path}`} onClick={() => onSearch(d.path)}><Search size={12}/></button>}
              {d.pinned && !d.sessions.length && <button type="button" className="hs-dir-start" title="Remove this folder from the list" aria-label={`Remove folder ${d.path}`} onClick={() => pin(pinned.filter(x => x !== d.path))}><X size={12}/></button>}
              {!d.sessions.some(h => !h.exit || needsYou(h)) && <button type="button" className="hs-dir-start" title={`Hide ${name}: it goes to Hidden folders at the end of the list. Nothing is deleted`} aria-label={`Hide folder ${d.path}`} onClick={() => hideFolder(d.path)}><EyeOff size={12}/></button>}
            </header>
            {d.sessions.length > 0 && <ul aria-label={`Sessions in ${d.path}`}>{sectionRows(d.path)}</ul>}
            {d.earlier.length > 0 && <div className="hs-earlier">
              <button type="button" className="hs-earlier-toggle" aria-expanded={open} onClick={() => setEarlierOpen(old => { const next = new Set(old); if (next.has(d.path)) next.delete(d.path); else next.add(d.path); return next; })}>
                {open ? <ChevronDown size={12}/> : <ChevronRight size={12}/>}<History size={11}/> Earlier · {d.earlier.length} · last {formatAge(d.earlier[0].modified)}
              </button>
              {open && <ul aria-label={`Earlier sessions in ${d.path}`}>
                {d.earlier.slice(0, 12).map(r => { const sub = subfolderTag(d.path, r.cwd, r.liveTree); return <li key={r.id} className={`hs-earlier-row${liveList.colours[r.id] ? ' tagged' : ''}`} style={tileStyle(liveList.colours[r.id])}>
                  <button type="button" className="hs-item hs-resume" disabled={!status || starting || lookingForAgents} title={`${lookingForAgents ? 'Looking for agents…\n' : ''}Continue this ${agentShort(r.agent)} session ${sub ? `in ${r.cwd}` : 'here'}${maybeOpenElsewhere(r, Date.now()) ? '. It changed minutes ago: close it in its other terminal first' : ''}\n${r.id}`} onClick={() => void start(undefined, r.cwd, r.id)}>
                    <EarlierRow agent={r.agent} title={titles[r.id] || r.title || `${agentShort(r.agent)} session`} modified={r.modified} note={maybeOpenElsewhere(r, Date.now()) ? ' · open elsewhere?' : ''}/>
                    {sub && <small className="hs-subdir-line"><span className="hs-rel subdir" title={`In ${sub.path}`}>{sub.tag}</span></small>}
                  </button>
                  <button type="button" className="hs-dir-start hs-earlier-hide" title="Hide this session from the list. Its conversation stays on disk and can still be found by search" aria-label={`Hide session ${titles[r.id] || r.title || r.id}`} onClick={() => hideSession(r.id)}><EyeOff size={11}/></button>
                </li>; })}
                {d.earlier.length > 12 && <li className="hs-earlier-more">{d.earlier.length - 12} older: use search</li>}
                {d.hiddenEarlier > 0 && <li className="hs-earlier-more"><button type="button" className="hs-earlier-unhide" onClick={() => showFolder(d.path, 'sessions hidden', sessionsOf(d.path))}>{d.hiddenEarlier} hidden · show them</button></li>}
              </ul>}
            </div>}
          </li>;
        })}
      </ul>
      {sections.length > shown.length && <button type="button" className="hs-more-folders" onClick={() => setAllHistory(true)}>{sections.length - shown.length} more folders with history</button>}
      {hiddenFolders.length > 0 && <div className="hs-hidden">
        <button type="button" className="hs-earlier-toggle" aria-expanded={hiddenOpen} onClick={() => setHiddenOpen(o => !o)}>
          {hiddenOpen ? <ChevronDown size={12}/> : <ChevronRight size={12}/>}<EyeOff size={11}/> Hidden folders · {hiddenFolders.length}
        </button>
        {hiddenOpen && <ul aria-label="Hidden folders">
          {hiddenFolders.map(({ section: d, reason }) => {
            const name = tildePath(d.path, home);
            return <li key={d.path} className="hs-hidden-row">
              <span className="hs-hidden-path" title={d.path}>{shortPath(name)}</span>
              <small className={`hs-hidden-why ${reason.replace(' ', '-')}`}>{HIDDEN_REASON[reason]}</small>
              <button type="button" className="hs-dir-start" title={`Show ${name} in the list again`} aria-label={`Show folder ${d.path}`} onClick={() => showFolder(d.path, reason, sessionsOf(d.path))}><Eye size={12}/></button>
            </li>;
          })}
          {liveList.hideNoise && <li className="hs-earlier-more">Folders that are gone and agents' temporary folders are left out by themselves; turn that off in Settings → Harnesses.</li>}
        </ul>}
      </div>}
      {endedExecutors.length > 0 && <div className="hs-hidden hs-ended">
        <button type="button" className="hs-earlier-toggle" aria-expanded={endedOpen} onClick={() => setEndedOpen(o => !o)}
          title="Executors that ended without a failure and still hold their worktree. Close session, in a row's menu, checks the worktree and removes it when nothing in it would be lost">
          {endedOpen ? <ChevronDown size={12}/> : <ChevronRight size={12}/>}<CornerDownRight size={11}/> Ended executors · {endedExecutors.length}
        </button>
        {endedOpen && <div className="hs-ended-body">{endedSections.map(d => <section key={d.path} aria-label={`Ended executors in ${d.path}`}>
          <span className="hs-hidden-path" title={d.path}>{shortPath(tildePath(d.path, home))}</span>
          {/* Flat: the session an indent would stand for is not in this list. The row's mark names it */}
          <ul>{d.sessions.map(h => row({ session: h, depth: 0, executors: 0 }, d.path))}</ul>
        </section>)}</div>}
      </div>}
      {!sections.length && status && liveList.welcome !== 'shown' && <p className="hs-empty">
        {resumable.some(r => r.folderPending) ? 'Checking session folders…' : 'No sessions. Add a project with the folder button above, then start an agent from its +. Sessions keep running when you close the window.'}
      </p>}
      </div>
    </Pane>
  );

  const sidebarController: LiveControllerContext = {
    ...controller,
    sidebarState: {
      status,
      resumable,
      titles,
      starting,
      error,
      copied,
      setCopied,
      setError,
      setStatus,
      selectSession: select,
      openSupervisor: () => void openSupervisor(),
      startSession: (p?: string, dir?: string, res?: string) => start(p, dir, res, 'plugin'),
      renderSessionRow: (h: Hosted) => row({ session: h, depth: 0, executors: 0 }),
      openNewAgentInDir: (dir: string) => { setCwd(dir); setNewAgentOpen(true); },
      renderSupervisorMenu: (sup: Hosted) => <RowMenu label="the supervisor" actions={actions(sup)}/>,
    },
  };

  // Board's and Slack's panels in Live (the app plugin's, for every view of Sessions with panes)
  const panels = usePaneTypes(pluginRegistry.workbench, 'live');

  // The view's tools in the window's top bar: Back and Forward (MCR-108), then the Layouts plugin's presets
  const layoutBar = layoutBarOverride?.({ leavesCount: slots.length, controller, defaultRender: () => null });
  const nameAt = (index: number | null) => index === null ? '' : names.get(history.entries[index]) ?? '';
  const tools = (opened.length > 0 || layoutBar) && <ShellTools>
    <div className="wb-tool-group hs-live-tools">
      {opened.length > 0 && <div className="hs-history" role="toolbar" aria-label="Session history">
        <button type="button" className="wb-tool" aria-label="Back" disabled={backTo === null} title={backTo === null ? 'Back' : `Back to ${nameAt(backTo)} (${BACK_KEYS})`} onClick={goBack}><ArrowLeft size={14}/></button>
        <button type="button" className="wb-tool" aria-label="Forward" disabled={forwardTo === null} title={forwardTo === null ? 'Forward' : `Forward to ${nameAt(forwardTo)} (${FORWARD_KEYS})`} onClick={goForward}><ArrowRight size={14}/></button>
      </div>}
      {opened.length > 0 && layoutBar && <span className="wb-tool-separator" aria-hidden="true"/>}
      {layoutBar}
    </div>
  </ShellTools>;

  return <div className="hs-live">
    {newAgentOverride ? newAgentOverride({ open: newAgentOpen, onClose: closeNewAgent, controller, defaultRender: defaultNewAgent }) : defaultNewAgent()}
    {/* A unit's runs from a folder's + or a member's row: this dialog is the app's own, whatever draws New agent */}
    {unitsOn && unit && <Dialog open onClose={() => showUnit(null)} title="Unit runs" size="lg"
      footer={<Button variant="ghost" size="sm" onClick={() => showUnit(null)}>Close</Button>}>
      {unit.view === 'wait' ? <p role="status">Asking the service for these runs…</p>
        : <UnitRuns key={`${unit.binding.local}\n${unit.binding.repository}\n${unit.run ?? ''}`} binding={unit.binding} run={unit.run} bases={unit.bases} fresh={unit.fresh} unread={unit.unread} onReread={() => void openUnitRuns(unit.binding.repository)} home={home} unavailable={unitUnavailable} isLive={listsSession} onOpenSession={openUnitSession} onLaunched={() => void refresh()} onUnconfirmed={unitUnconfirmed}/>}
    </Dialog>}
    {tools}
    <main className="hs-live-layout">
      {(() => {
        const multiPane = slots.length > 1;
        const emptyActions = pluginRegistry.getEmptyActions();
        const emptyPaneOverride = pluginRegistry.getOverride('live:empty-pane');
        // A leaf's pane: a session (header, cockpit, terminal, usage), a plugin's pane, or the empty pane.
        // A session's pane is kept alive by the layout while a leaf shows it. Its terminal is there only
        // while the pane is visible, its body is on screen with some size and the Live view is shown
        // (MCR-139, MCR-140): a hidden one detaches from the runner and goes to the keep (TerminalPane's
        // `keep`; the panes' sessions are protected there), and shown again takes only what it missed.
        // A terminal kept attached for every session ever opened parsed all their output for good, and one
        // mounted hidden told the agent 80×24. (`parked`, a pane no leaf shows, no longer happens.)
        const renderPane = (node: LivePane, parked = false, visible = true): React.ReactNode => {
          const sessItem = node.item?.kind === 'session' ? node.item : null;
          const h = sessItem ? hosted.find(x => x.id === sessItem.id) : undefined;
          const pluginKind = node.item ? (node.item.kind === 'custom' ? node.item.type : node.item.kind) : '';
          const pluginPane = !h && pluginKind ? pluginRegistry.getPaneType(pluginKind) : undefined;
          const isFocused = node.id === focusedPane;
          const pickCandidates = hosted.filter(x => !x.exit && !assignedSessions.has(x.id));
          const defaultEmptyRender = () => (
            <>
              <header className="hs-pane-title hs-pane-title--empty">
                <span className="hs-empty-dot" aria-hidden="true"/>
                <strong><PaneTitle>Empty pane</PaneTitle></strong>
                <div className="hs-pane-tools">
                  {paneTools?.({ leafId: node.id, multiPane, controller })}
                  <PaneMenu/>
                </div>
              </header>
              {/* The only pane a session can open in: the list is the picker */}
              {slots.length === 1 && !node.item ? <div className="hs-placeholder"><p>Select a session, or start one.</p></div> : <div className="hs-pane-empty">
                <div className="hs-empty-card">
                  <div className="hs-empty-head hs-empty-head--split">
                    <div>
                      <h3>Open in this pane</h3>
                      <p>Pick a workspace session, launch a new agent, or show a panel.</p>
                    </div>
                    <button
                      type="button"
                      className="hs-empty-new-btn"
                      onClick={() => {
                        setFocusedPane(node.id);
                        setNewAgentOpen(true);
                      }}
                    >
                      <Plus size={13} />
                      <span>New agent</span>
                    </button>
                  </div>

                  {emptyActions.length > 0 && (
                    <div className="hs-empty-actions">
                      {emptyActions.map((act) => (
                        <button
                          key={act.id}
                          type="button"
                          className="hs-empty-action"
                          onClick={() => act.onClick({ leafId: node.id, controller })}
                        >
                          {act.icon}
                          <span>
                            <strong>{act.title}</strong>
                            <small>{act.subtitle}</small>
                          </span>
                        </button>
                      ))}
                    </div>
                  )}

                  {pickCandidates.length > 0 ? (
                    <div className="hs-empty-groups">
                      {Array.from(
                        pickCandidates.reduce((map, cand) => {
                          const key = cand.cwd || '';
                          const list = map.get(key);
                          if (list) list.push(cand);
                          else map.set(key, [cand]);
                          return map;
                        }, new Map<string, typeof pickCandidates>())
                      ).map(([groupCwd, groupSessions]) => (
                        <div key={groupCwd || 'other'} className="hs-empty-group">
                          <div className="hs-empty-group-head">
                            <span className="hs-empty-group-name" title={groupCwd || 'Workspace'}>
                              {groupCwd ? base(groupCwd) : 'Workspace'}
                            </span>
                            <button
                              type="button"
                              className="hs-empty-group-new"
                              onClick={() => {
                                setFocusedPane(node.id);
                                if (groupCwd) setCwd(groupCwd);
                                setNewAgentOpen(true);
                              }}
                            >
                              <Plus size={11} />
                              <span>New</span>
                            </button>
                          </div>
                          <div className="hs-empty-group-list">
                            {groupSessions.map((cand) => {
                              const state = hostedState(cand);
                              return (
                                <button
                                  key={cand.id}
                                  type="button"
                                  className="hs-pane-pick"
                                  onClick={() =>
                                    assignPaneItem(node.id, { kind: 'session', id: cand.id })
                                  }
                                >
                                  <span className={`hs-dot ${state}`} />
                                  <AgentMark
                                    profile={cand.harness?.profile || cand.meta.profile || ''}
                                    size={13}
                                  />
                                  <strong>{sessionLabel(cand)}</strong>
                                  <small className={`hs-pick-state hs-pick-state--${state}`}>
                                    {STATE_LABEL[state]}
                                  </small>
                                </button>
                              );
                            })}
                          </div>
                        </div>
                      ))}
                    </div>
                  ) : (
                    <p className="hs-empty-none">No running sessions yet. Click New agent to start one.</p>
                  )}

                  <PanelChoices heading="Or show a panel here"/>
                </div>
              </div>}
            </>
          );

          // A start whose agent is missing (MCR-281): its install panel covers the focused pane (else the first) until closed,
          // as it does on main for every agent. Where no pane shows it (the last one closed, the panes collapsed) nothing
          // is shown, for any agent: MCR-344. Each stopped start has its own panel (`panelKey`), and what stops an
          // install is said in it too (`problem`)
          const missingHere = !parked && missing && node.id === (slots.some(l => l.id === focusedPane) ? focusedPane : slots[0]?.id)
            ? <div className="hs-install-over">
              <AgentInstall key={panelKey} agent={missing.agent} why="before" folder={tildePath(missing.cwd, status?.home ?? '')} cwd={missing.cwd} initial={missing.check} installing={installing}
                problem={installProblem?.target === missing ? installProblem.text : ''}
                onInstall={id => void runInstall(id, missing)} onStart={launchable(missing) ? () => startAgain(missing) : undefined} onStartAnyway={launchable(missing) ? () => startAgain(missing, false) : undefined} onClose={() => setMissing(null)}/>
            </div>
            : null;
          return (
            // No key: a kept-alive pane moves between leaves (and in from the parking); a key that changed would remount its terminal
            <div className="hs-pane" hidden={parked} onMouseDown={parked ? undefined : () => focusPane(node.id)}>
              {missingHere}
              {h ? (() => {
                const defaultHeader = () => (
                  <SessionTitle>
                    <span className={`hs-dot ${hostedState(h)}`} aria-label={STATE_LABEL[hostedState(h)]}/>
                    <AgentMark profile={h.harness?.profile || h.meta.profile || ''}/>
                    <strong title={sessionLabel(h)}>{sessionLabel(h)}</strong>
                    <span title={h.cwd}>{h.cwd}</span>
                    <ProgramLine hosted={h} compact/>
                    <div className="hs-pane-tools">
                      <ViewSwitchPlace/>
                      <Button variant="ghost" size="xs" icon={<GitCompare size={13}/>} {...sideButton('changes', side === 'changes' && isFocused)} aria-label="Changes" title="Changes: this session's git work tree, with its branch, commits, uncommitted work and diffs (read only)"><span className="hs-tool-label">Changes</span></Button>
                      <Button variant="ghost" size="xs" icon={<Brain size={13}/>} {...sideButton('documents', side === 'documents' && isFocused)} aria-label="Memory" title="Memory: the notes of this session's folder, then its CLAUDE.md, AGENTS.md, rules, plans and skills"><span className="hs-tool-label">Memory</span></Button>
                      {timelineOn && <Button variant="ghost" size="xs" icon={<ListTree size={13}/>} {...sideButton('timeline', side === 'timeline' && isFocused)} aria-label="Timeline" title="Timeline: what this session and those it works with did, asked and waited for (read only)"><span className="hs-tool-label">Timeline</span></Button>}
                      <Button variant="ghost" size="xs" icon={<IdCard size={13}/>} {...sideButton('profile', stats && isFocused)} aria-label="Profile" title="Profile: what this session was started with, and its usage: tokens, context size, tools and skills"><span className="hs-tool-label">Profile</span></Button>
                      {paneTools?.({ leafId: node.id, multiPane, controller })}
                      <PaneMenu/>
                    </div>
                  </SessionTitle>
                );
                // An install's own terminal (MCR-281): what it does, then the start it was for
                const target = h.meta.install ? installFor[h.id] : undefined;
                const installStrip = !parked && isUpdateInstall(h.meta.install)
                  ? <UpdateRun session={h}/>
                  : !parked && h.meta.install
                  ? <InstallRun session={h} onStart={target && launchable(target) ? () => startAgain(target) : undefined} onInstalled={() => { setInstalled(n => n + 1); lookForAgents(); }}/>
                  : null;
                // The backstop: an agent that ended at once because its program was not found. The start after it is
                // in plan mode or not as that one was (`planning`: it ended before it could report another mode)
                const again: MissingStart | null = h.missingAgent ? { agent: h.missingAgent, profile: h.harness?.agentProfile?.id ?? h.missingAgent, cwd: h.cwd, resume: '', plan: !!h.harness?.planning, root: isSupervisor(h) } : null;
                const ended = !parked && h.exit && again
                  ? <AgentInstall agent={again.agent} why="ended" code={h.exit.code} folder={tildePath(h.cwd, status?.home ?? '')} cwd={h.cwd} installing={installing}
                    onInstall={id => void runInstall(id, again)} onStart={launchable(again) ? () => startAgain(again) : undefined} onStartAnyway={launchable(again) ? () => startAgain(again, false) : undefined}/>
                  : null;
                return (
                  <ViewSwitchScope>
                    {!parked && (sessionHeaderOverride
                      ? sessionHeaderOverride({ session: h, leafId: node.id, multiPane, isFocused, statsOpen: stats && isFocused, toggleStats: () => showSide(stats && isFocused ? '' : 'profile'), changesOpen: side === 'changes' && isFocused, toggleChanges: () => showSide(side === 'changes' && isFocused ? '' : 'changes'), documentsOpen: side === 'documents' && isFocused, toggleDocuments: () => showSide(side === 'documents' && isFocused ? '' : 'documents'), controller, defaultRender: defaultHeader })
                      : defaultHeader())}
                    {/* The cockpit sits over the Supervisor's own terminal; a session's board over its own */}
                    {installStrip}
                    {ended}
                    {!parked && !h.exit && isSupervisor(h) && <CockpitPanel read={cockpitRead} hosted={hosted} label={sessionLabel} onSession={follow}/>}
                    {/* Every other session: its own board, what it and the sessions below it published */}
                    {!parked && !h.exit && isAgent(h) && !isSupervisor(h) && <SessionBoard session={h.id} shown={active && visible} hosted={hosted} label={sessionLabel} onSession={follow}/>}
                    {!parked && !h.exit && placedIn?.id === h.id && <p className="nl-placed" role="status">A line was placed in this session's input box, not sent. Press Enter there to send it, or delete it there. <Button variant="ghost" size="xs" onClick={() => setPlacedIn(null)}>Dismiss</Button></p>}
                    {/* The terminal attaches only while its body is on screen with some size (MCR-140) */}
                    <PaneBody watching={opened.includes(h.id) && active && visible} terminal={() => {
                      // Only the selected, focused pane takes the keyboard on mount, or a link's focus;
                      // never from the "N need you" list, Unit runs or New agent while it is open. Known limit: a plugin that draws
                      // New agent and never calls its onClose leaves it open here, and no pane takes the keyboard on mount (MCR-681)
                      const selectedPane = selected === h.id && focusedItem?.kind === 'session' && focusedItem.id === h.id;
                      return <LiveSession key={h.id} session={h} granted={sessionAccess} offered={conversationOn}
                        enableConversation={offerBeta ? async () => {
                          try { await featuresApi.set({ id: FEATURE.conversationView, on: true }); return true; }
                          catch (e) { setError(err(e)); return false; }
                        } : undefined} places={readingPlaces.current} drafts={conversationDrafts.current} references={referencesOf(h.cwd)}
                        linked={selectedPane && linked?.id === h.id} focusTerminal={() => setLinked({ id: h.id, at: Date.now() })}>
                        {reading => <TerminalPane id={h.id} name={sessionLabel(h)} active={active} newLineOnShiftEnter={newLineOnShiftEnter(h)} focusOnMount={!passive && !reading && selectedPane && !needsOpen && !unit && !newAgentOpen} onQuit={() => quit(h)} isSession={isSession} onSession={follow} onEnded={followEnded} needs={needsOf(h.id)} onNeed={followNeed} references={referencesOf(h.cwd)} focusAt={selectedPane && linked?.id === h.id ? linked.at : undefined} onFocused={() => setLinked(l => l?.id === h.id ? null : l)} ask={askSetup(h)}/>}
                      </LiveSession>;
                    }}>
                      {() => <>
                        {!parked && stats && isFocused && <SessionProfile session={h} active={active} all={{ hosted, data: metrics, label: sessionLabel, onSession: select }}/>}
                        {!parked && timelineOn && side === 'timeline' && isFocused && <TimelinePane session={h} hosted={hosted} active={active}/>}
                        {!parked && side === 'changes' && isFocused && <ChangesPane session={h} active={active} hint={indexedSession(h, metrics)?.cwd}/>}
                        {!parked && side === 'documents' && isFocused && <DocumentsPane folder={h.cwd} active={active}/>}
                      </>}
                    </PaneBody>
                  </ViewSwitchScope>
                );
              })() : pluginPane && node.item ? (
                <>
                  {pluginPane.renderTitle({ leafId: node.id, item: node.item, multiPane, isFocused, controller })}
                  <div className="hs-pane-body">
                    {pluginPane.renderBody({ leafId: node.id, item: node.item, multiPane, isFocused, controller })}
                  </div>
                </>
              ) : emptyPaneOverride ? (
                emptyPaneOverride({ leafId: node.id, controller, defaultRender: defaultEmptyRender })
              ) : (
                defaultEmptyRender()
              )}
            </div>
          );
        };

        /** A split of a pane a session can open in: an empty pane beside it, chosen (as Live's own split does). */
        const splitHere = ({ leaf }: PaneContext, dir: 'row' | 'col') => { if (leaf) splitPane(leaf.id, dir); };
        const sessionTitle = (pane: PaneRef) => {
          const item = itemOf(pane);
          const h = item?.kind === 'session' ? hosted.find(x => x.id === item.id) : undefined;
          return h ? sessionLabel(h) : undefined;
        };
        // Live's panes: the list, Board's and Slack's panels (the app plugin's, for every view of Sessions), the sessions', plugins' and empty panes
        const paneTypes: Record<string, PaneType> = {
          [LIVE_LIST]: {
            type: LIVE_LIST, label: 'session list', title: 'Sessions', icon: <ListTree size={14}/>, switchable: true, singleton: true, collapsible: true, min: { w: LIST_MIN_WIDTH },
            render: () => sidebarOverride ? sidebarOverride({ controller: sidebarController, defaultRender: defaultSidebar }) : defaultSidebar(),
          },
          ...panels,
          [SESSION_PANE]: {
            type: SESSION_PANE, label: 'session pane', title: 'Session', paneTitle: sessionTitle, keepAlive: true, min: PANE_MIN, split: splitHere,
            render: ({ pane, leaf, visible }) => renderPane({ id: leaf?.id ?? `bg:${pane.key}`, item: itemOf(pane) }, !leaf, visible),
          },
          [CUSTOM_PANE]: {
            type: CUSTOM_PANE, label: 'pane', min: PANE_MIN, split: splitHere,
            render: ({ pane, leaf }) => renderPane({ id: leaf?.id ?? '', item: itemOf(pane) }),
          },
          [EMPTY_PANE]: {
            type: EMPTY_PANE, label: 'empty pane', title: 'Empty pane', icon: <SquareDashed size={14}/>, placeholder: true, min: PANE_MIN, split: splitHere,
            render: ({ leaf }) => renderPane({ id: leaf?.id ?? '', item: null }),
          },
        };

        return (
          <LayoutView
            className="hs-panes hs-layout-root"
            layout={drawn}
            onChange={applyDrawn}
            focusedLeaf={focusedPane}
            onFocusLeaf={focusPane}
            onReset={resetLayout}
            paneTypes={paneTypes}
            renderEmpty={(leaf) => renderPane({ id: leaf.id, item: null })}
          />
        );
      })()}
    </main>
    {needsOpen && active && <NeedsList list={needs} read={needsRead} hosted={hosted} label={sessionLabel} anchor={needsButton} focus={needsOpen.focus} onOpen={openFromList} onPlaced={placedFromList} onSeen={seen}
      onRoots={() => { setNeedsOpen(null); useStore.getState().setSettingsOpen(true, 'auto-mode'); }} onOfferSeen={() => harnessApi.autoRoots.offerSeen().then(cockpitRead.reload)} onClose={() => setNeedsOpen(null)}/>}
    {isTauri() && active && <UnitDraftHost onStarted={() => { cockpitRead.reload(); void refresh(); void refreshWork(); }}/>}
  </div>;
}
