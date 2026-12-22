import { useLayoutEffect, useRef, type default as React } from 'react';
import { BookOpen, Check, Copy, CornerDownRight, Plus, ExternalLink, Folder, GitBranch, Maximize2, Minimize2, Network, SquareArrowOutUpRight, X } from 'lucide-react';
import { Markdown } from './markdown';
import { AgentMark, STATE_LABEL, hostedState, sessionSummary, type Hosted } from '@agent-mcr/host';
import type { Session } from '@lambda-house/journal';
import { CardMetrics, RexHostedRow, RunningCounts, RunningLists, ShortFigures, asksOperator, rowIdle, runningOf, sessionMetrics, stateMark } from './liveRow';
import { samplePolyline, type Point, type PxRect, type RoutedEdge } from './gridGeometry';
import { MIN_FULL_ROWS, type LinkKind, type MessageKind } from './gridModel';

/** A session as the grid shows it: its live record and how the rest of rex-mode names it. */
export interface GridSession {
  hosted: Hosted;
  /** The project root it works in */
  project: string;
  projectName: string;
  branch?: string;
  label: string;
  indexed?: Session;
}

/** A message on its way: drawn along its link for `TRAVEL_MS`, its label kept until `SHOWN_MS`. */
export const TRAVEL_MS = 1150;
export const SHOWN_MS = 5200;

export interface FlyingMessage {
  id: string;
  from: string | null;
  to: string;
  kind: MessageKind;
  text: string;
  at: number;
}

const MESSAGE_TAG: Record<MessageKind, string> = {
  task: 'task',
  message: 'message',
  done: 'done',
  needs: 'needs you',
  status: 'status',
};

const stop = (e: React.SyntheticEvent) => e.stopPropagation();

export function ProjectFrame({
  name,
  rect,
  selected,
  flash,
  dragging,
  onLabelPointerDown,
  onCollapse,
  onAdd,
}: {
  name: string;
  rect: PxRect;
  selected: boolean;
  flash: boolean;
  dragging: boolean;
  onLabelPointerDown: (e: React.PointerEvent) => void;
  onCollapse: () => void;
  /** Starts a new agent in this project (its profile chosen in the Control Panel) */
  onAdd?: () => void;
}) {
  return (
    <div
      className={`rex-grid-frame${selected ? ' selected' : ''}${flash ? ' flash' : ''}${dragging ? ' dragging' : ''}`}
      style={{ width: rect.width + 16, height: rect.height + 16, transform: `translate(${rect.left - 8}px, ${rect.top - 8}px)` }}
      // The whole group moves by its frame (the space round its cards) as well as by its name
      onPointerDown={onLabelPointerDown}
      title={`${name}: drag to move the group`}
    >
      <div className="rex-grid-frame-label" title={name}>
        <Folder size={12} aria-hidden="true" />
        <span className="rex-grid-frame-name">{name}</span>
        {onAdd && <AddAgentButton name={name} onAdd={onAdd} />}
        <button
          type="button"
          className="rex-window-btn"
          aria-label={`Collapse ${name}`}
          title="Collapse project"
          onPointerDown={stop}
          onClick={onCollapse}
        >
          <Minimize2 size={11} />
        </button>
      </div>
    </div>
  );
}

/** + Agent on a group: a new agent in that project */
function AddAgentButton({ name, onAdd }: { name: string; onAdd: () => void }) {
  return (
    <button
      type="button"
      className="rex-grid-add"
      aria-label={`New agent in ${name}`}
      title="New agent in this project"
      onPointerDown={stop}
      onDoubleClick={stop}
      onClick={(e) => {
        e.stopPropagation();
        onAdd();
      }}
    >
      <Plus size={10} aria-hidden="true" />
      Agent
    </button>
  );
}

export function ProjectTile({
  name,
  rect,
  members,
  selected,
  dimmed,
  dragging,
  onPointerDown,
  onExpand,
  onAdd,
}: {
  name: string;
  rect: PxRect;
  members: GridSession[];
  onAdd?: () => void;
  selected: boolean;
  dimmed: boolean;
  dragging: boolean;
  onPointerDown: (e: React.PointerEvent) => void;
  onExpand: () => void;
}) {
  const waiting = members.filter((m) => asksOperator(m.hosted)).length;
  const working = members.filter((m) => hostedState(m.hosted) === 'working').length;
  const now = Date.now();
  const costs = members.map((m) => sessionMetrics(m.hosted, m.indexed, now).cost);
  const cost = costs.some((c) => c !== null) ? costs.reduce<number>((sum, c) => sum + (c ?? 0), 0) : null;
  return (
    <div
      className={`rex-grid-tile${selected ? ' selected' : ''}${dimmed ? ' dimmed' : ''}${dragging ? ' dragging' : ''}${waiting ? ' needs-you' : ''}`}
      style={{ width: rect.width, height: rect.height, transform: `translate(${rect.left}px, ${rect.top}px)` }}
      title={name}
      onPointerDown={onPointerDown}
      onDoubleClick={onExpand}
    >
      <span className="rex-grid-tile-head">
        <Folder size={12} aria-hidden="true" />
        <span className="rex-grid-tile-name">{name}</span>
        {onAdd && <AddAgentButton name={name} onAdd={onAdd} />}
        <button
          type="button"
          className="rex-window-btn"
          aria-label={`Expand ${name}`}
          title="Expand project"
          onPointerDown={stop}
          onClick={onExpand}
        >
          <Maximize2 size={11} />
        </button>
      </span>
      <span className="rex-grid-tile-facts">
        <span className="rex-grid-tile-marks" aria-hidden="true">
          {members.slice(0, 6).map((m) => (
            <AgentMark key={m.hosted.id} profile={m.hosted.harness?.profile || m.hosted.meta.profile || ''} size={11} />
          ))}
        </span>
        <span>
          {members.length} agent{members.length === 1 ? '' : 's'}
        </span>
        {working > 0 && (
          <span className="rex-grid-tile-working">
            <span className="hs-dot working" aria-hidden="true" />
            {working} working
          </span>
        )}
        <span className="rex-grid-tile-spacer" />
        {waiting > 0 ? (
          <span className="rex-grid-tile-needs">
            <span className="hs-dot waiting" aria-hidden="true" />
            {waiting} need you
          </span>
        ) : (
          cost !== null && <span className="rex-grid-tile-cost">${cost.toFixed(2)}</span>
        )}
      </span>
    </div>
  );
}

export function LinksLayer({
  links,
  routes,
  highlighted,
}: {
  links: Array<{ id: string; kind: LinkKind }>;
  routes: Record<string, RoutedEdge>;
  highlighted: ReadonlySet<string> | null;
}) {
  return (
    <svg className="rex-grid-links" width="1" height="1" aria-hidden="true">
      {links.map((link) => {
        const r = routes[link.id];
        if (!r) return null;
        const state = highlighted ? (highlighted.has(link.id) ? ' hi' : ' dim') : '';
        return (
          <g key={link.id} className={`rex-grid-link ${link.kind}${state}`}>
            <path d={r.d} />
            <circle cx={r.start.x} cy={r.start.y} r="2.5" />
            <circle cx={r.end.x} cy={r.end.y} r="2.5" />
          </g>
        );
      })}
    </svg>
  );
}

export function MessagesLayer({
  messages,
  clock,
  reducedMotion,
}: {
  messages: Array<FlyingMessage & { route: RoutedEdge | null; pill: Point | null }>;
  clock: number;
  reducedMotion: boolean;
}) {
  return (
    <>
      <svg className="rex-grid-links rex-grid-messages" width="1" height="1" aria-hidden="true">
        {messages.map((m) => {
          if (!m.route) return null;
          const t = reducedMotion ? 1 : Math.min(1, Math.max(0, (clock - m.at) / TRAVEL_MS));
          const p: Point = samplePolyline(m.route.points, t, m.route.metrics);
          return (
            <g key={m.id} className={`rex-grid-msg ${m.kind}`}>
              <path d={m.route.d} className="trail" />
              <path d={m.route.d} className="flow" />
              <polygon points="-6,-3 0,0 -6,3" transform={`translate(${m.route.end.x}, ${m.route.end.y}) rotate(${m.route.angle})`} />
              {!reducedMotion && (
                <g transform={`translate(${p.x}, ${p.y})`}>
                  <circle r="7" className="halo" />
                  <circle r="3.2" />
                </g>
              )}
            </g>
          );
        })}
      </svg>
      {messages.map((m) =>
        m.pill ? (
          <div
            key={`pill-${m.id}`}
            className={`rex-grid-pill ${m.kind}`}
            style={{ transform: `translate(${m.pill.x}px, ${m.pill.y}px) translate(-50%, -50%)` }}
          >
            <span className="rex-grid-pill-dot" />
            <span className="rex-grid-pill-tag">{MESSAGE_TAG[m.kind]}</span>
            {m.text !== m.kind && <span className="rex-grid-pill-text">{m.text}</span>}
          </div>
        ) : null,
      )}
    </>
  );
}

export interface GridCardProps {
  s: GridSession;
  rect: PxRect;
  compact: boolean;
  executors: number;
  supervisorName: string | null;
  className: string;
  onPointerDown: (e: React.PointerEvent, id: string) => void;
  onResizePointerDown: (e: React.PointerEvent, id: string) => void;
  onHover: (id: string | null) => void;
  onOpen: (id: string) => void;
  /** The natural height of a full card's content, so the grid can size the card to it */
  onMeasure: (id: string, height: number) => void;
  /** Its latest tool calls from its transcript, newest first, while it works */
  actions?: string[];
  /** The tallest the person let this card be, when they did */
  maxRows?: number;
  /** Opens (or closes) the card with its result in full (see `peekText`) */
  onPeek?: (id: string) => void;
  /** Its result card is open */
  peeking?: boolean;
}

/** What the result card on hover shows: the last turn's words, or a long status; nothing while it asks or works. */
export function peekText(h: Hosted, now: number): string {
  if (asksOperator(h) || hostedState(h) === 'working') return '';
  const result = h.harness?.lastMessage?.trim();
  if (result) return result;
  const full = sessionSummary(h, now)?.full ?? '';
  return full.length > 140 ? full : '';
}

/** A card's border and padding around its content (rex-mode.css) */
export const CARD_CHROME_PX = 11;
/** How tall the fade at the bottom of the current-work area is (rex-mode.css) */
const LEAD_FADE_PX = 10;

export function GridCard({
  s,
  rect,
  compact,
  executors,
  supervisorName,
  className,
  onPointerDown,
  onResizePointerDown,
  onHover,
  onOpen,
  onMeasure,
  actions,
  maxRows,
  onPeek,
  peeking,
}: GridCardProps) {
  const innerRef = useRef<HTMLDivElement>(null);
  const growRef = useRef<HTMLSpanElement>(null);
  const leadRef = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = innerRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const id = s.hosted.id;
    // The card fills its rows, the lead area taking the room left: its natural height is the content's
    // with the lead area at the height of the current-work text. offsetHeight is in the grid's own
    // pixels, at any zoom.
    const report = () => {
      const grow = growRef.current;
      const lead = leadRef.current;
      // Plus the fade's height, so text that fits is never under the fade
      onMeasure(id, grow && lead ? el.offsetHeight - grow.offsetHeight + lead.offsetHeight + LEAD_FADE_PX : el.offsetHeight);
    };
    const observer = new ResizeObserver(report);
    observer.observe(el);
    if (leadRef.current) observer.observe(leadRef.current);
    // A shell or subagent line that comes or goes takes its room from the lead area, not from the card
    if (growRef.current) observer.observe(growRef.current);
    return () => observer.disconnect();
  }, [compact, s.hosted.id, onMeasure]);
  const h = s.hosted;
  const now = Date.now();
  const state = hostedState(h);
  const mark = stateMark(h, now);
  const asks = asksOperator(h);
  const last = h.harness?.lastMessage?.trim();
  // An ended session has no summary: its last words still lead its card, as while it was idle
  const summary = sessionSummary(h.exit && last ? { ...h, exit: null, harness: { ...h.harness!, state: 'idle' } } : h, now);
  // What it is doing now leads the card: its question when it needs you; while it works, its own status
  // as in the Live list, or its latest action when it set none; once a turn ended with words, that result
  const working = !asks && state === 'working';
  const result = !asks && !working && !!last;
  const said = asks ? h.harness?.attention?.text ?? '' : summary?.text ?? '';
  const latest = working ? actions ?? [] : [];
  // Under a status one action is enough: it shows the agent moves on, and the status may be old
  const doing = said ? latest.slice(0, 1) : latest;
  const lead = said || (working && !doing.length ? 'No status yet' : '');
  const peekable = !!onPeek && !!peekText(h, now);
  const running = runningOf(h, now);
  const limit = running.shells.length && running.subs.length ? 2 : 3;
  // A card the person holds at its lowest has no room for the lists: their counts stand by the branch
  const low = !compact && maxRows === MIN_FULL_ROWS;
  const counted = low && running.shells.length + running.subs.length > 0;
  const classes = [
    'rex-agent-card',
    'rex-grid-card',
    'hs-list',
    'hs-row',
    compact ? 'compact' : '',
    low ? 'low' : '',
    asks ? 'needs-you' : '',
    state === 'waiting' ? 'is-waiting' : '',
    rowIdle(h) ? 'idle' : '',
    className,
  ]
    .filter(Boolean)
    .join(' ');
  const before = supervisorName ? (
    <span className="hs-rel executor" title={`Executor of ${supervisorName}`} aria-label="Executor">
      <CornerDownRight size={11} />
    </span>
  ) : undefined;
  const after =
    executors > 0 ? (
      <span
        className="hs-rel supervisor"
        title={`Supervises ${executors} executor${executors > 1 ? 's' : ''}`}
        aria-label={`Supervisor of ${executors}`}
      >
        <Network size={11} />
        {executors}
      </span>
    ) : undefined;

  return (
    <div
      className={classes}
      data-session-id={h.id}
      style={{ width: rect.width, height: rect.height, transform: `translate(${rect.left}px, ${rect.top}px)` }}
      role="button"
      tabIndex={0}
      aria-label={`${s.label}, ${mark.label}`}
      title={`${s.label} · ${STATE_LABEL[state]}\n${h.cwd}\nDouble-click to open it · S for a short or full card`}
      onPointerDown={(e) => onPointerDown(e, h.id)}
      onDoubleClick={() => onOpen(h.id)}
      onKeyDown={(e) => {
        // Not an Enter on a button inside the card: that is the button's
        if (e.key === 'Enter' && e.target === e.currentTarget) onOpen(h.id);
      }}
      onPointerEnter={() => onHover(h.id)}
      onPointerLeave={() => onHover(null)}
    >
      {compact ? (
        <div className="rex-grid-compact">
          <span className="rex-grid-compact-top">
            {before}
            <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={12} />
            <strong className="rex-grid-name">{s.label}</strong>
            {after}
            <span className={`hs-state ${mark.kind}`}>
              {mark.kind === 'done' ? (
                <Check size={10} strokeWidth={3} aria-label={STATE_LABEL[state]} />
              ) : (
                <span className={`hs-dot ${state}`} aria-label={STATE_LABEL[state]} />
              )}
              <span className="hs-state-text">{mark.label}</span>
            </span>
          </span>
          <span className="rex-grid-compact-row">
            <span
              className={`rex-grid-compact-line${lead ? '' : ' mono'}${asks ? ' asks' : working && said ? ' status' : ''}`}
              title={result ? undefined : lead || doing[0]}
            >
              {lead || doing[0]}
            </span>
            <RunningCounts hosted={h} now={now} />
            {peekable && <PeekButton label={s.label} open={!!peeking} onClick={() => onPeek?.(h.id)} />}
          </span>
          <ShortFigures m={sessionMetrics(h, s.indexed, now)} branch={s.branch} />
        </div>
      ) : (
        <div ref={innerRef} className="rex-grid-card-inner">
          <div className="rex-agent-card-item">
            <RexHostedRow
              hosted={h}
              label={s.label}
              session={undefined}
              summary={null}
              before={before}
              after={after}
              under={
                <>
                {/* A result has its button for the whole; anything else cut here has it in the tooltip */}
                <span ref={growRef} className="rex-grid-lead" title={(!result && said) || undefined}>
                  <span ref={leadRef} className="rex-grid-lead-text">
                    {result && <span className="rex-grid-result-tag">Result</span>}
                    {working && lead ? (
                      <span className={`rex-grid-status${said ? '' : ' none'}`}>{lead}</span>
                    ) : (
                      lead
                    )}
                    {doing.length > 0 && (
                      <ul className="rex-grid-actions" aria-label="Latest actions">
                        {doing.map((a, i) => (
                          <li key={`${i}:${a}`} className={!said && i === 0 ? 'now' : undefined} title={a}>
                            {a}
                          </li>
                        ))}
                      </ul>
                    )}
                  </span>
                </span>
                {/* At the end of the result, outside its fade */}
                {peekable && <PeekButton label={s.label} open={!!peeking} onClick={() => onPeek?.(h.id)} />}
                </>
              }
            />
          </div>
          {!low && <RunningLists hosted={h} label={s.label} limit={limit} now={now} />}
          {(s.branch || counted) && (
            <span className="rex-branch-row" title={s.branch && `Worktree / branch: ${s.branch}`}>
              {s.branch && (
                <>
                  <GitBranch size={10} aria-hidden="true" />
                  <span className="rex-branch-tag">{s.branch}</span>
                </>
              )}
              {counted && <RunningCounts hosted={h} now={now} />}
            </span>
          )}
          {asks && (
            <span className="rex-grid-hitl" onPointerDown={stop}>
              <button type="button" className="rex-grid-hitl-btn primary" onClick={() => onOpen(h.id)}>
                <ExternalLink size={11} aria-hidden="true" />
                Open to answer
              </button>
            </span>
          )}
          <CardMetrics m={sessionMetrics(h, s.indexed, now)} />
        </div>
      )}
      <span
        className="rex-grid-resize"
        aria-hidden="true"
        title="Drag to resize: width, and a full card's height from two rows to four"
        onPointerDown={(e) => onResizePointerDown(e, h.id)}
      />
    </div>
  );
}

export function SelectionBar({
  rect,
  count,
  onPointerDown,
  onPack,
  onClear,
}: {
  rect: PxRect;
  count: number;
  onPointerDown: (e: React.PointerEvent) => void;
  onPack: (mode: 'compact' | 'expand' | 'arrange') => void;
  onClear: () => void;
}) {
  return (
    <>
      <div
        className="rex-grid-selection"
        style={{ width: rect.width, height: rect.height, transform: `translate(${rect.left}px, ${rect.top}px)` }}
        onPointerDown={onPointerDown}
      />
      <div
        className="rex-grid-selbar"
        style={{ transform: `translate(${rect.left + rect.width / 2}px, ${rect.top - 8}px) translate(-50%, -100%)` }}
        onPointerDown={stop}
      >
        <span className="rex-grid-selbar-count">{count} selected</span>
        <button type="button" title="Short cards (S)" onClick={() => onPack('compact')}>
          Short
        </button>
        <button type="button" title="Full cards (S)" onClick={() => onPack('expand')}>
          Full
        </button>
        <button type="button" onClick={() => onPack('arrange')}>
          Arrange
        </button>
        <button type="button" aria-label="Clear selection" title="Clear selection (Esc)" onClick={onClear}>
          <X size={11} />
        </button>
      </div>
    </>
  );
}

/** The button at the end of a card's result that opens it in full beside the card. */
function PeekButton({ label, open, onClick }: { label: string; open: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      className={`rex-peek-btn${open ? ' open' : ''}`}
      aria-label={`${open ? 'Close' : 'Read'} the full result of ${label}`}
      aria-expanded={open}
      onPointerDown={stop}
      onDoubleClick={stop}
      onClick={(e) => {
        e.stopPropagation();
        onClick();
      }}
    >
      <BookOpen size={11} aria-hidden="true" />
      Full result
    </button>
  );
}

/** An agent's result in full: rendered as markdown beside its card, with Copy, Open agent and Close. */
export function ResultPeek({
  s,
  rect,
  side,
  onClose,
  onOpen,
}: {
  s: GridSession;
  rect: PxRect;
  side: 'right' | 'left';
  onClose: () => void;
  onOpen: (id: string) => void;
}) {
  const h = s.hosted;
  const now = Date.now();
  const text = peekText(h, now);
  const result = !!h.harness?.lastMessage?.trim();
  const x = side === 'right' ? rect.left + rect.width + 12 : rect.left - 12 - PEEK_WIDTH;
  return (
    <div
      className={`rex-peek ${side}`}
      role="dialog"
      aria-label={`${s.label}: ${result ? 'result' : 'status'}`}
      // Placed by left/top, not a transform: its grow-in scale then works round its own corner
      style={{ width: PEEK_WIDTH, left: x, top: rect.top }}
      onPointerDown={stop}
      onWheel={stop}
    >
      <div className="rex-peek-head">
        <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={13} />
        <strong>{s.label}</strong>
        <span className="rex-peek-tag">{result ? 'Result' : 'Status'}</span>
        <span className="rex-peek-when">{stateMark(h, now).label}</span>
        <span className="rex-peek-spacer" />
        <button type="button" onClick={() => void navigator.clipboard?.writeText(text).catch(() => {})}>
          <Copy size={11} aria-hidden="true" />
          Copy
        </button>
        <button type="button" onClick={() => onOpen(h.id)}>
          <SquareArrowOutUpRight size={11} aria-hidden="true" />
          Open agent
        </button>
        <button type="button" className="rex-peek-close" aria-label="Close (Esc)" title="Close (Esc)" onClick={onClose}>
          <X size={12} aria-hidden="true" />
        </button>
      </div>
      <div className="rex-peek-body">
        <Markdown text={text} />
      </div>
    </div>
  );
}

export const PEEK_WIDTH = 440;
