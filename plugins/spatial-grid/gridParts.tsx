import { useContext, useLayoutEffect, useRef, type default as React } from 'react';
import { BookOpen, Check, Copy, CornerDownRight, Plus, ExternalLink, Square, Folder, GitBranch, Maximize2, Minimize2, Network, PowerOff, SquareArrowOutUpRight, X } from 'lucide-react';
import { Markdown } from './markdown';
import { AgentMark, STATE_LABEL, hostedState, sessionSummary, type Hosted } from '@agent-mcr/host';
import type { Session } from '@lambda-house/journal';
import { CardMetrics, GridHostedRow, RunningCounts, RunningLists, ShortFigures, asksOperator, runningOf, sessionMetrics, stateMark } from './liveRow';
import { samplePolyline, type Point, type PxRect, type RoutedEdge } from './gridGeometry';
import { MIN_FULL_ROWS, type LinkKind, type MessageKind } from './gridModel';
import { stakes, type Closing } from './closing';
import { Results, resultLines, type Result } from './result';

/** A session as the grid shows it: its live record and how the rest of spatial-grid names it. */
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
      className={`sg-grid-frame${selected ? ' selected' : ''}${flash ? ' flash' : ''}${dragging ? ' dragging' : ''}`}
      style={{ width: rect.width + 16, height: rect.height + 16, transform: `translate(${rect.left - 8}px, ${rect.top - 8}px)` }}
      // The whole group moves by its frame (the space round its cards) as well as by its name
      onPointerDown={onLabelPointerDown}
      title={`${name}: drag to move the group`}
    >
      <div className="sg-grid-frame-label" title={name}>
        <Folder size={12} aria-hidden="true" />
        <span className="sg-grid-frame-name">{name}</span>
        {onAdd && <AddAgentButton name={name} onAdd={onAdd} />}
      </div>
      {/* At the group's top right, on the label's line */}
      <button
        type="button"
        className="sg-window-btn sg-grid-frame-collapse"
        aria-label={`Collapse ${name}`}
        title="Collapse project"
        onPointerDown={stop}
        onClick={onCollapse}
      >
        <Minimize2 size={11} />
      </button>
    </div>
  );
}

export const isTerminal = (h: Hosted) => (h.harness?.profile || h.meta.profile || 'shell') === 'shell';

/** A turn that ended is "Done" only when the agent handed in a done report; else it may only be pausing. */
function outcomeMark(mark: { kind: string; label: string }, result?: Result) {
  if (result?.outcome === 'done') return { kind: 'done', label: mark.label.replace(/^Stopped/, 'Done').replace(/^Idle (.*)$/, 'Done $1 ago') };
  return mark.kind === 'done' ? { kind: 'stopped', label: mark.label } : mark;
}

/** A card's or a window's state. A terminal has no agent state: it says what it is, not working or idle. */
export function StateBadge({ h, now, className }: { h: Hosted; now: number; className?: string }) {
  const state = hostedState(h);
  const result = useContext(Results)[h.id];
  // A running terminal has no state to say: its prompt icon tells what it is
  if (isTerminal(h) && !h.exit) return null;
  const mark = outcomeMark(stateMark(h, now), result);
  return (
    <span className={`hs-state ${mark.kind}${className ? ` ${className}` : ''}`}>
      {mark.kind === 'done' ? (
        <Check size={10} strokeWidth={3} aria-label={STATE_LABEL[state]} />
      ) : mark.kind === 'stopped' ? (
        <Square size={8} fill="currentColor" aria-label={STATE_LABEL[state]} />
      ) : (
        <span className={`hs-dot ${state}`} aria-label={STATE_LABEL[state]} />
      )}
      <span className="hs-state-text">{mark.label}</span>
    </span>
  );
}

/** + Agent on a group: a new agent in that project */
function AddAgentButton({ name, onAdd }: { name: string; onAdd: () => void }) {
  return (
    <button
      type="button"
      className="sg-grid-add"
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
  const results = useContext(Results);
  const unread = members.filter((m) => results[m.hosted.id]?.fresh).length;
  const terminals = members.filter((m) => isTerminal(m.hosted)).length;
  const agents = members.length - terminals;
  const working = members.filter((m) => hostedState(m.hosted) === 'working').length;
  const now = Date.now();
  const costs = members.map((m) => sessionMetrics(m.hosted, m.indexed, now).cost);
  const cost = costs.some((c) => c !== null) ? costs.reduce<number>((sum, c) => sum + (c ?? 0), 0) : null;
  return (
    <div
      className={`sg-grid-tile${selected ? ' selected' : ''}${dimmed ? ' dimmed' : ''}${dragging ? ' dragging' : ''}`}
      style={{ width: rect.width, height: rect.height, transform: `translate(${rect.left}px, ${rect.top}px)` }}
      title={name}
      onPointerDown={onPointerDown}
      onDoubleClick={onExpand}
    >
      <span className="sg-grid-tile-head">
        <Folder size={12} aria-hidden="true" />
        <span className="sg-grid-tile-name">{name}</span>
        {onAdd && <AddAgentButton name={name} onAdd={onAdd} />}
        <button
          type="button"
          className="sg-window-btn"
          aria-label={`Expand ${name}`}
          title="Expand project"
          onPointerDown={stop}
          onClick={onExpand}
        >
          <Maximize2 size={11} />
        </button>
      </span>
      <span className="sg-grid-tile-facts">
        <span className="sg-grid-tile-marks" aria-hidden="true">
          {members.slice(0, 6).map((m) => (
            <AgentMark key={m.hosted.id} profile={m.hosted.harness?.profile || m.hosted.meta.profile || ''} size={11} />
          ))}
          {members.length > 6 && <span>+{members.length - 6}</span>}
        </span>
        <span>
          {[agents && `${agents} agent${agents === 1 ? '' : 's'}`, terminals && `${terminals} terminal${terminals === 1 ? '' : 's'}`]
            .filter(Boolean)
            .join(' · ')}
        </span>
        {working > 0 && (
          <span className="hs-state working sg-tile-state sg-grid-tile-working">
            <span className="hs-dot working" aria-hidden="true" />
            {working} working
          </span>
        )}
        {unread > 0 && <span className="hs-state done sg-tile-state sg-grid-tile-new">{unread} new</span>}
        <span className="sg-grid-tile-spacer" />
        {waiting > 0 ? (
          <span className="hs-state waiting sg-tile-state sg-grid-tile-needs">
            <span className="hs-dot waiting" aria-hidden="true" />
            {waiting} {waiting === 1 ? 'needs' : 'need'} you
          </span>
        ) : (
          cost !== null && <span className="sg-grid-tile-cost">${cost.toFixed(2)}</span>
        )}
      </span>
    </div>
  );
}

export function LinksLayer({
  links,
  routes,
  highlighted,
  leaving,
}: {
  /** Cards on their way out: their links go with them */
  leaving?: ReadonlySet<string>;
  links: Array<{ id: string; kind: LinkKind; from: string; to: string }>;
  routes: Record<string, RoutedEdge>;
  highlighted: ReadonlySet<string> | null;
}) {
  return (
    <svg className="sg-grid-links" width="1" height="1" aria-hidden="true">
      {links.map((link) => {
        const r = routes[link.id];
        if (!r) return null;
        const state = leaving?.has(link.from) || leaving?.has(link.to) ? ' leaving' : highlighted ? (highlighted.has(link.id) ? ' hi' : ' dim') : '';
        return (
          <g key={link.id} className={`sg-grid-link ${link.kind}${state}`}>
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
      <svg className="sg-grid-links sg-grid-messages" width="1" height="1" aria-hidden="true">
        {messages.map((m) => {
          if (!m.route) return null;
          const t = reducedMotion ? 1 : Math.min(1, Math.max(0, (clock - m.at) / TRAVEL_MS));
          const p: Point = samplePolyline(m.route.points, t, m.route.metrics);
          return (
            <g key={m.id} className={`sg-grid-msg ${m.kind}`}>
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
            className={`sg-grid-pill ${m.kind}`}
            style={{ transform: `translate(${m.pill.x}px, ${m.pill.y}px) translate(-50%, -50%)` }}
          >
            <span className="sg-grid-pill-dot" />
            <span className="sg-grid-pill-tag">{MESSAGE_TAG[m.kind]}</span>
            {m.text !== m.kind && <span className="sg-grid-pill-text">{m.text}</span>}
          </div>
        ) : null,
      )}
    </>
  );
}

/**
 * The badge's place on a card. While the card is pointed at, or one of the two has the keyboard, the
 * card's buttons stand there instead: same place and size, so nothing on the card moves.
 */
function BadgeSlot({
  s,
  compact,
  now,
  onResize,
  close,
}: {
  s: GridSession;
  compact: boolean;
  now: number;
  onResize?: (id: string) => void;
  close?: CloseActions;
}) {
  const id = s.hosted.id;
  const button = (className: string, label: string, title: string, icon: React.ReactNode, run: () => void) => (
    <button
      type="button"
      className={className}
      aria-label={label}
      title={title}
      onPointerDown={stop}
      onDoubleClick={stop}
      onKeyDown={stop}
      onClick={(e) => {
        e.stopPropagation();
        run();
      }}
    >
      {icon}
    </button>
  );
  const size = compact ? 'Expand card' : 'Minimize card';
  return (
    <span className={`sg-badge-slot${isTerminal(s.hosted) && !s.hosted.exit ? ' bare' : ''}`}>
      <StateBadge h={s.hosted} now={now} />
      <span className="sg-badge-actions">
        {onResize &&
          button(
            'sg-window-btn sg-card-size',
            `${size} ${s.label}`,
            size,
            compact ? <Maximize2 size={12} aria-hidden="true" /> : <Minimize2 size={12} aria-hidden="true" />,
            () => onResize(id),
          )}
        {close &&
          button(
            'sg-window-btn sg-card-close',
            `Close session ${s.label}`,
            'Close session: ends it and removes the card',
            <PowerOff size={12} aria-hidden="true" />,
            () => close.close(id),
          )}
      </span>
    </span>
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
  /** Where its close stands, while it is being closed */
  closing?: Closing;
  close?: CloseActions;
  /** Makes this card short, or full again */
  onResize?: (id: string) => void;
}

/** What a card can do about closing its session */
export interface CloseActions {
  close: (id: string) => void;
  confirm: (id: string, force?: boolean) => void;
  seenAndClose: (id: string) => void;
  cancel: (id: string) => void;
}

/** The question, the wait or the refusal of a close, over the card it is about. */
function CloseSheet({ s, executors, closing, actions }: { s: GridSession; executors: number; closing: Closing; actions: CloseActions }) {
  const id = s.hosted.id;
  const { step, why, unseen } = closing;
  const ended = !!closing.h.exit || !!s.hosted.exit;
  const terminal = isTerminal(s.hosted);
  const said =
    step === 'ask'
      ? terminal
        ? 'Close this terminal? What runs in it stops.'
        : // Read from the session as it is now: what is at stake may have changed since the press
          (stakes(s.hosted, executors)[0]?.concat(' End it now?') ?? 'Close this session?')
      : step === 'stuck'
        ? 'Still running: it did not end when asked.'
        : step === 'refused'
          ? unseen
            ? 'Not closed: it left a report you have not seen.'
            : `Not closed: ${why}`
          : 'Closing…';
  const button = (label: string, run: () => void, kind = '', focus = false) => (
    <button type="button" className={`sg-close-btn${kind}`} autoFocus={focus} onClick={run}>
      {label}
    </button>
  );
  return (
    <span
      className={`sg-close-sheet ${step}`}
      role={step === 'ask' ? 'alertdialog' : step === 'closing' || step === 'leaving' ? 'status' : 'alert'}
      aria-label={step === 'ask' ? `Close ${s.label}?` : undefined}
      onPointerDown={stop}
      onDoubleClick={stop}
      onClick={stop}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === 'Escape' && step !== 'closing') actions.cancel(id);
      }}
    >
      <span className="sg-close-said" title={why}>
        {said}
      </span>
      <span className="sg-close-actions">
        {step === 'ask' && (
          <>
            {button(terminal ? 'Close terminal' : 'End session', () => actions.confirm(id), ' danger')}
            {button('Keep', () => actions.cancel(id), '', true)}
          </>
        )}
        {step === 'stuck' && (
          <>
            {button('Force close', () => actions.confirm(id, true), ' danger')}
            {button('Keep', () => actions.cancel(id))}
          </>
        )}
        {step === 'refused' && (
          <>
            {unseen ? button('Mark seen and close', () => actions.seenAndClose(id), ' danger') : button('Try again', () => actions.confirm(id))}
            {/* An ended session has no card without this: it stays listed in Live */}
            {button(ended ? 'Hide' : 'Keep', () => actions.cancel(id))}
          </>
        )}
      </span>
    </span>
  );
}

/** What the result card on hover shows: the last turn's words, or a long status; nothing while it asks or works. */
export function peekText(h: Hosted, now: number): string {
  if (asksOperator(h) || hostedState(h) === 'working') return '';
  const result = h.harness?.lastMessage?.trim();
  if (result) return result;
  const full = sessionSummary(h, now)?.full ?? '';
  return full.length > 140 ? full : '';
}

/** A card's border and padding around its content (spatial-grid.css) */
export const CARD_CHROME_PX = 11;
/** How tall the fade at the bottom of the current-work area is (spatial-grid.css) */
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
  closing,
  close,
  onResize,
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
      // The "Full result" button stands under the text, inside the same area
      const button = grow?.querySelector<HTMLElement>('.sg-peek-btn')?.offsetHeight ?? 0;
      onMeasure(id, grow && lead ? el.offsetHeight - grow.offsetHeight + lead.offsetHeight + LEAD_FADE_PX + button : el.offsetHeight);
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
  const terminal = isTerminal(h);
  const finished = useContext(Results)[h.id];
  const mark = terminal && !h.exit ? { kind: 'terminal', label: 'Terminal' } : outcomeMark(stateMark(h, now), finished);
  const fresh = !!finished?.fresh;
  const asks = asksOperator(h);
  const last = h.harness?.lastMessage?.trim();
  // An ended session has no summary: its last words still lead its card, as while it was idle
  const summary = sessionSummary(h.exit && last ? { ...h, exit: null, harness: { ...h.harness!, state: 'idle' } } : h, now);
  // What it is doing now leads the card: its question when it needs you; while it works, its own status
  // as in the Live list, or its latest action when it set none; once a turn ended with words, that result
  const working = !asks && state === 'working';
  const result = !asks && !working && (!!last || !!finished);
  const said = asks ? h.harness?.attention?.text ?? '' : finished?.short ?? (result && last ? resultLines(last) : summary?.text ?? '');
  const freshTag = fresh && <span className="sg-new">New</span>;
  const latest = working ? actions ?? [] : [];
  // Under a status one action is enough: it shows the agent moves on, and the status may be old
  const doing = said ? latest.slice(0, 1) : latest;
  const lead = said || (working && !doing.length ? 'No status yet' : '');
  const peekable = !!onPeek && !!(finished?.full || peekText(h, now));
  const running = runningOf(h, now);
  const limit = running.shells.length && running.subs.length ? 2 : 3;
  // A card the person holds at its lowest has no room for the lists: their counts stand by the branch
  const low = !compact && maxRows === MIN_FULL_ROWS;
  const counted = low && running.shells.length + running.subs.length > 0;
  const badge = <BadgeSlot s={s} compact={compact} now={now} onResize={onResize} close={close} />;
  const classes = [
    'sg-agent-card',
    'sg-grid-card',
    'hs-list',
    'hs-row',
    compact ? 'compact' : '',
    terminal ? 'terminal' : '',
    finished?.outcome === 'done' ? 'reported' : '',
    closing ? `closing-${closing.step}` : '',
    low ? 'low' : '',
    asks ? 'needs-you' : '',
    state === 'waiting' ? 'is-waiting' : '',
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
      aria-label={`${s.label}, ${mark.label}${fresh ? ', new result' : ''}`}
      title={`${s.label} · ${terminal && !h.exit ? 'terminal' : STATE_LABEL[state]}\n${h.cwd}\nDouble-click to open it · S for a short or full card`}
      onPointerDown={(e) => onPointerDown(e, h.id)}
      onDoubleClick={() => onOpen(h.id)}
      onKeyDown={(e) => {
        if (e.key === 'Enter') onOpen(h.id);
      }}
      onPointerEnter={() => onHover(h.id)}
      onPointerLeave={() => onHover(null)}
    >
      {terminal && !compact ? (
        <div ref={innerRef} className="sg-grid-card-inner sg-term">
          <span className="sg-term-top">
            <AgentMark profile="shell" size={12} />
            <strong className="sg-grid-name">{s.label}</strong>
            {badge}
          </span>
          <span ref={growRef} className="sg-grid-lead">
            <span ref={leadRef} className="sg-grid-lead-text sg-term-screen">
              <span aria-hidden="true">$ </span>
              {h.cwd}
            </span>
          </span>
          {s.branch && (
            <span className="sg-branch-row" title={`Worktree / branch: ${s.branch}`}>
              <GitBranch size={10} aria-hidden="true" />
              <span className="sg-branch-tag">{s.branch}</span>
            </span>
          )}
        </div>
      ) : compact ? (
        <div className="sg-grid-compact">
          <span className="sg-grid-compact-top">
            {before}
            <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={12} />
            <strong className="sg-grid-name">{s.label}</strong>
            {after}
            {badge}
          </span>
          <span className="sg-grid-compact-row">
            <span
              className={`sg-grid-compact-line${lead && !terminal ? '' : ' mono'}${asks ? ' asks' : working && said ? ' status' : ''}`}
              title={result ? undefined : terminal ? h.cwd : lead || doing[0]}
            >
              {freshTag}
              {terminal ? `$ ${h.cwd}` : lead || doing[0]}
            </span>
            <RunningCounts hosted={h} now={now} />
          </span>
          {/* Under the text, on the figures' line: a short card has no line to spare for it */}
          <span className="sg-grid-compact-foot">
            {peekable && <PeekButton label={s.label} open={!!peeking} onClick={() => onPeek?.(h.id)} />}
            <ShortFigures m={sessionMetrics(h, s.indexed, now)} branch={s.branch} />
          </span>
        </div>
      ) : (
        <div ref={innerRef} className="sg-grid-card-inner">
          <div className="sg-agent-card-item">
            <GridHostedRow
              hosted={h}
              label={s.label}
              session={undefined}
              summary={null}
              before={before}
              after={after}
              badge={badge}
              under={
                <>
                {/* A result has its button for the whole; anything else cut here has it in the tooltip */}
                <span ref={growRef} className="sg-grid-lead" title={(!result && said) || undefined}>
                  <span className="sg-grid-lead-clip">
                  <span ref={leadRef} className={`sg-grid-lead-text${result ? ' result' : ''}`}>
                    {freshTag}
                    {working && lead ? (
                      <span className={`sg-grid-status${said ? '' : ' none'}`}>{lead}</span>
                    ) : (
                      lead
                    )}
                    {doing.length > 0 && (
                      <ul className="sg-grid-actions" aria-label="Latest actions">
                        {doing.map((a, i) => (
                          <li key={`${i}:${a}`} className={!said && i === 0 ? 'now' : undefined} title={a}>
                            {a}
                          </li>
                        ))}
                      </ul>
                    )}
                  </span>
                  </span>
                  {/* Right under the result's text, outside its fade */}
                  {peekable && <PeekButton label={s.label} open={!!peeking} onClick={() => onPeek?.(h.id)} />}
                </span>
                </>
              }
            />
          </div>
          {!low && <RunningLists hosted={h} label={s.label} limit={limit} now={now} />}
          {(s.branch || counted) && (
            <span className="sg-branch-row" title={s.branch && `Worktree / branch: ${s.branch}`}>
              {s.branch && (
                <>
                  <GitBranch size={10} aria-hidden="true" />
                  <span className="sg-branch-tag">{s.branch}</span>
                </>
              )}
              {counted && <RunningCounts hosted={h} now={now} />}
            </span>
          )}
          {asks && (
            <span className="sg-grid-hitl" onPointerDown={stop}>
              <button type="button" className="sg-grid-hitl-btn primary" onClick={() => onOpen(h.id)}>
                <ExternalLink size={11} aria-hidden="true" />
                Open to answer
              </button>
            </span>
          )}
          <CardMetrics m={sessionMetrics(h, s.indexed, now)} />
        </div>
      )}
      {close && closing && <CloseSheet s={s} executors={executors} closing={closing} actions={close} />}
      <span
        className="sg-grid-resize"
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
        className="sg-grid-selection"
        style={{ width: rect.width, height: rect.height, transform: `translate(${rect.left}px, ${rect.top}px)` }}
        onPointerDown={onPointerDown}
      />
      <div
        className="sg-grid-selbar"
        style={{ transform: `translate(${rect.left + rect.width / 2}px, ${rect.top - 8}px) translate(-50%, -100%)` }}
        onPointerDown={stop}
      >
        <span className="sg-grid-selbar-count">{count} selected</span>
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
      className={`sg-peek-btn${open ? ' open' : ''}`}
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
  const finished = useContext(Results)[h.id];
  const text = finished?.full || peekText(h, now);
  const result = !!finished || !!h.harness?.lastMessage?.trim();
  const x = side === 'right' ? rect.left + rect.width + 12 : rect.left - 12 - PEEK_WIDTH;
  return (
    <div
      className={`sg-peek ${side}`}
      role="dialog"
      aria-label={`${s.label}: ${result ? 'result' : 'status'}`}
      // Placed by left/top, not a transform: its grow-in scale then works round its own corner
      style={{ width: PEEK_WIDTH, left: x, top: rect.top }}
      onPointerDown={stop}
      onWheel={stop}
    >
      <div className="sg-peek-head">
        <AgentMark profile={h.harness?.profile || h.meta.profile || ''} size={13} />
        <strong>{s.label}</strong>
        <span className="sg-peek-tag">{result ? 'Result' : 'Status'}</span>
        <span className="sg-peek-when">{outcomeMark(stateMark(h, now), finished).label}</span>
        <span className="sg-peek-spacer" />
        <button type="button" onClick={() => void navigator.clipboard?.writeText(text).catch(() => {})}>
          <Copy size={11} aria-hidden="true" />
          Copy
        </button>
        <button type="button" onClick={() => onOpen(h.id)}>
          <SquareArrowOutUpRight size={11} aria-hidden="true" />
          Open agent
        </button>
        <button type="button" className="sg-peek-close" aria-label="Close (Esc)" title="Close (Esc)" onClick={onClose}>
          <X size={12} aria-hidden="true" />
        </button>
      </div>
      <div className="sg-peek-body">
        <Markdown text={text} />
      </div>
    </div>
  );
}

export const PEEK_WIDTH = 440;
