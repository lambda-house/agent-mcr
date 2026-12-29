import { attentionLevel } from '../utils/needs';
import { explicitWork } from '../utils/work';
import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { BellRing, Check, Hourglass, SquareKanban } from 'lucide-react';
import LaunchPermissions from './LaunchPermissions';
import AgentMark from './AgentMark';
import { SessionFigures } from './SessionMetrics';
import { formatAge } from '../utils/agent';
import { agentInfo } from '../utils/agents';
import { formatUntil, harnessApi, heldNote, hostedState, hungUp, liveSessionLabel, programHint, sessionSummary, STATE_LABEL, stateMark, type Hosted, type ReportedMode, type SessionWait } from '../utils/harness';
import { sessionKey, sessionTooltip, type Session } from '../utils/sessions';
import type { BoardCount } from '../utils/cockpit';
import type { SessionRowProps } from '@lambda-house/journal';
import { keepSame } from '@lambda-house/ui';

/**
 * The two rows of the Live list. The list itself, the Journal's results and
 * the command panel all draw a session with them, so a found session looks as
 * it does in the list: a search is the list filtered, not a second layout.
 */

/** Attention on a running session, or an unread report left by an ended one. */
export const needsYou = (h: Hosted) => attentionLevel(h) !== null;

export const waitTooltip = (w: SessionWait) => `Registered by the session ${formatAge(w.since)}: ${w.kind}${w.ref ? ` · ${w.ref}` : ''}\n${w.overdue ? `Expected to be over ${formatAge(w.expectBy)}${w.escalated ? `; ${w.escalated === 'operator' ? 'you were' : 'its supervisor was'} told` : ''}` : `Expected to be over ${formatUntil(w.expectBy)}`}`;

/** Rows that are dimmed: idle or ended, unless something asks for the person. */
export const rowIdle = (h: Hosted) => !needsYou(h) && (hostedState(h) === 'idle' || !!h.exit) && !(!h.exit && h.shells?.length);

/** The second line of a hosted row: how it ended, or its open tasks and unread messages. */
export function hostedDetail(h: Hosted, extra = ''): string {
  if (h.exit) {
    const how = hungUp(h.exit) ? 'ended' : h.exit.signal ? `exited by ${h.exit.signal}` : `exited with ${h.exit.code}`;
    return `${how} · ${formatAge(h.exit.at)}`;
  }
  return [h.openTasks ? `${h.openTasks} task${h.openTasks > 1 ? 's' : ''}` : '', h.unread ? `${h.unread} unread` : '', heldNote(h), extra].filter(Boolean).join(' · ');
}

/**
 * What the program in the terminal said of itself (MCR-115), drawn as its
 * word and never as a state: no dot, the program's name first, "reports",
 * and the tooltip saying that nothing checked it. `compact` is for the
 * terminal pane's title.
 */
export function ProgramLine({ hosted, compact = false }: { hosted: Hosted; compact?: boolean }) {
  const hint = programHint(hosted);
  if (!hint) return null;
  const Tag = compact ? 'span' : 'small';
  return <Tag className={`hs-program${compact ? ' compact' : ''}${hint.disagrees ? ' disagrees' : ''}`} title={hint.full}>
    <span className="hs-program-lead">{hint.lead}</span>
    <span className="hs-program-says">reports</span>
    {hint.progress !== undefined && <span className="hs-program-bar" role="progressbar" aria-label={`${hint.lead} reports ${hint.progress}%`} aria-valuenow={hint.progress} aria-valuemin={0} aria-valuemax={100}><span style={{ width: `${hint.progress}%` }}/></span>}
    <span className="hs-program-text">{hint.text}</span>
  </Tag>;
}

/**
 * A hosted session in two columns. On the left its words: the agent mark and
 * its name, then a line only for what is there (tasks, a prompt, waits, the
 * agent's status). On the right its meters, in one fixed column so they line
 * up down the list: the state mark (working filled, done outlined with a
 * check), the context bar, cache, compactions and cost, and a mark when the
 * session's cockpit holds anything (`board`, from `boardCounts`).
 */
export function HostedRow({ hosted: h, label, tooltip = label, session, detail = hostedDetail(h), before, after, under, board, workOutside }: {
  hosted: Hosted; label: string;
  /** Shown over the name: the full name unless the row has more to say there */
  tooltip?: string;
  /** The indexed conversation, for the figures; nothing is shown without it */
  session?: Session;
  detail?: string;
  /** Marks inside the name, before the agent mark and after the name */
  before?: ReactNode; after?: ReactNode;
  /** A line right under the name */
  under?: ReactNode;
  /** What its cockpit holds; no mark without it or when it is empty */
  board?: BoardCount;
  /** Live renders both clickable and plain refs together outside the selection button. */
  workOutside?: boolean;
}) {
  const now = Date.now();
  const state = hostedState(h);
  const mark = stateMark(h, now);
  const attention = h.harness?.attention;
  const summary = sessionSummary(h, now);
  const mode = !h.exit && h.harness?.effectiveMode && agentInfo(h.harness.profile)?.guard === 'sandbox'
    ? h.harness.effectiveMode : undefined;
  return <>
    <span className="hs-item-text">
      <strong title={tooltip}>{before}<AgentMark profile={h.harness?.profile || h.meta.profile || ''}/> {label}{after}</strong>
      {under}
      {mode && <small className="hs-permission-detail" aria-hidden="true">Permissions at launch · {mode}</small>}
      {detail && <small>{detail}</small>}
      {needsYou(h) && <small className="hs-needs">{h.meta.unitRun && attention?.report ? attention.text.slice(0, 160) : attention?.text}</small>}
      {h.harness?.attention?.waitingWork && <small className="hs-needs">{h.harness.attention.waitingWork}</small>}
      {!h.exit && (h.flags ?? []).map(f => <small key={f} className="hs-needs">{f}</small>)}
      {!h.exit && (h.waits ?? []).map(w => <small key={w.id} className={`hs-wait${w.overdue ? ' overdue' : ''}`}
        title={waitTooltip(w)}>
        <Hourglass size={10}/> waits for {w.on}{w.overdue ? ' · late' : ''}</small>)}
      {!h.exit && h.harness?.modeNow?.unrestricted && <small className="hs-unrestricted" title={unrestrictedTitle(h.harness.modeNow)}>
        {h.harness.modeNow.stale ? 'Unrestricted when last reported' : 'Unrestricted'}</small>}
      {!h.exit && h.harness?.modeNow?.unrestricted === null && <small className="hs-mode-unknown" title={MODE_UNKNOWN}>Mode unknown</small>}
      {!h.exit && h.canBeEnded && <small className="hs-can-end" title={CAN_BE_ENDED}>Can be ended</small>}
      {!h.exit && h.keptByShell && <small className="hs-can-end" title={KEPT_BY_SHELL}>Kept open by a shell</small>}
      {!h.exit && !workOutside && <WorkRefs hosted={h}/>}
      {summary?.text && <small className="hs-status" title={summary.full || undefined}>{summary.text}</small>}
      <ProgramLine hosted={h}/>
    </span>
    <span className="hs-meters">
      <span className={`hs-state ${mark.kind}`}>
        {mark.kind === 'done' ? <Check size={10} strokeWidth={3} aria-label={STATE_LABEL[state]}/> : <span className={`hs-dot ${state}`} aria-label={STATE_LABEL[state]}/>}
        <span className="hs-state-text">{mark.label}</span>
      </span>
      {session && <SessionFigures session={session} cache={!h.exit}/>}
      {mode && <LaunchPermissions mode={mode}/>}
      {!!board?.entries && <span className={`hs-board-mark${board.needs ? ' needs' : ''}`}
        title={`Its cockpit holds ${board.entries} ${board.entries > 1 ? 'entries' : 'entry'}${board.needs ? `, ${board.needs} for you to act on` : ''}: over its terminal`}>
        <SquareKanban size={11} aria-hidden="true"/>Cockpit {board.entries}
        {board.needs > 0 && <span className="hs-board-needs" aria-label={`${board.needs} for you`}><BellRing size={10} aria-hidden="true"/>{board.needs}</span>}
      </span>}
    </span>
  </>;
}

/** The agent's word with its time, never a check of the harness (MCR-702) */
function unrestrictedTitle(m: ReportedMode): string {
  return `Its agent reported ${formatAge(m.reportedAt)} that nothing limits its commands (${m.mode}). Agent MCR did not check this${m.stale ? ', and the session may be in another mode by now' : ''}.`;
}

const MODE_UNKNOWN = 'Its agent reported a mode that Agent MCR does not know. It may be working without limits.';

const KEPT_BY_SHELL = 'It handed in its work, and Agent MCR closes it by itself once no shell runs below it. If that shell is not needed, close the session here.';
const CAN_BE_ENDED = 'Its supervisor read its last result over 30 minutes ago, and it has been idle since. Nothing ends it automatically.';

/** Plain text inside the row button. Observed calls stay in Work. */
export function WorkRefs({ hosted: h }: { hosted: Hosted }) {
  const refs = explicitWork(h).map(r => r.key);
  if (!refs.length) return null;
  return <small className="hs-work-refs" title={`Work items of this session: ${refs.join(', ')}`}>on {refs.join(', ')}</small>;
}

/** A conversation that is not running: the agent mark, its title and its age. */
export function EarlierRow({ agent, title, modified, note = '' }: { agent: string; title: string; modified: number; note?: string }) {
  return <>
    <span className="hs-item-text"><strong><AgentMark profile={agent}/> {title}</strong></span>
    <small>{modified ? formatAge(modified) : ''}{note}</small>
  </>;
}

/** The key of the indexed conversation a hosted session runs, as `sessionKey` gives it. */
const conversation = (h: Hosted) => `${h.harness?.profile || h.meta.profile}:${h.harness?.agentSession}`;

/**
 * The hosted sessions that run a conversation now, by the conversation's key.
 * Asked for when `active` turns on and, with `every`, again at that interval.
 */
export function useHostedByConversation(active: boolean, every = 0): Map<string, Hosted> {
  const [hosted, setHosted] = useState<Hosted[]>([]);
  useEffect(() => {
    if (!active) return;
    let live = true;
    let pending = false;
    let stamp = '';
    const load = async () => {
      if (pending) return;
      pending = true;
      try {
        const { sessions, stamp: next } = await harnessApi.listSince(stamp);
        if (live && sessions) {
          stamp = next;
          setHosted(held => keepSame(held, sessions));
        }
      } catch {
        if (live) {
          stamp = '';
          setHosted(held => held.length ? [] : held);
        }
      } finally {
        pending = false;
      }
    };
    void load();
    const timer = every ? setInterval(() => { if (!document.hidden) void load(); }, every) : undefined;
    return () => { live = false; if (timer) clearInterval(timer); };
  }, [active, every]);
  return useMemo(() => new Map(hosted.filter(h => !h.exit && h.harness?.agentSession).map(h => [conversation(h), h])), [hosted]);
}

/** The hosted sessions by conversation key, for the journal's rows (SessionWorkspace provides it). */
export const HostedByConversation = createContext<Map<string, Hosted>>(new Map());

/**
 * A session in the journal's lists, drawn as the Live list draws it: the live
 * row for a conversation that runs now, the earlier one otherwise. Tokens,
 * origin and the guessed state are in the tooltip, as the list keeps its detail.
 */
export function JournalRow({ session: s, node, title: own, selected, onOpen, onMenu }: SessionRowProps) {
  const hosted = useContext(HostedByConversation).get(sessionKey(s));
  const title = hosted ? liveSessionLabel(hosted, { [s.id]: own }) : own;
  const tooltip = sessionTooltip(node, title);
  return <button className={`sc-session hs-item ${hosted ? (rowIdle(hosted) ? 'idle' : '') : 'hs-resume'} ${selected ? 'selected' : ''}`} title={tooltip} onClick={onOpen} onContextMenu={onMenu}>
    {hosted ? <HostedRow hosted={hosted} label={title} tooltip={tooltip} session={s}/> : <EarlierRow agent={s.provider} title={title} modified={s.modified}/>}
  </button>;
}
