import type { ReactNode } from 'react';
import { attentionLevel } from '../../utils/needs';
import { waitTooltip } from '../SessionRow';
import { ChevronDown, ChevronRight, CircleAlert } from 'lucide-react';
import { compact, type Session } from '../../utils/sessions';
import { hostedState, sessionTree, STATE_LABEL, type Hosted, type LiveRound, type RelationRow } from '../../utils/harness';

export const unitSeat = (member?: string) => !member ? 'member' : member === 'supervisor' ? 'lead' : member;

/** Keep a run together even when one member has a pinned scratch checkout.
 * An older service or a missing run leaves ordinary session rows intact. */
export function unitFolders(hosted: Hosted[], folders: Map<string, string>, pinned: string[]) {
  const runs = new Map<string, string>();
  for (const h of hosted) {
    const run = h.meta.unitRun;
    if (!run || !h.unit) continue;
    const repo = h.unit.repository;
    const path = runs.get(run) ?? (repo && pinned.includes(repo) ? repo : sessionTree(h)?.repo ?? repo ?? folders.get(h.id)!);
    runs.set(run, path);
    folders.set(h.id, path);
  }
  return folders;
}

/** One slot at the first member, independent of attention, phase and selection. */
export function unitGroups(rows: RelationRow[]) {
  const groups = new Map<string, RelationRow[]>();
  const result: (RelationRow | RelationRow[])[] = [];
  for (const r of rows) {
    const run = r.session.meta.unitRun;
    if (!run || !r.session.unit) { result.push(r); continue; }
    let members = groups.get(run);
    if (!members) { members = []; groups.set(run, members); result.push(members); }
    members.push(r);
  }
  return result;
}

const cut = (text: string) => Array.from(text.slice(0, 320)).slice(0, 160).join('').replace(/\s+/g, ' ').trim();

// A plain notice or a done report is still readable on the full row.
const asks = (h: Hosted) => attentionLevel(h) === 'act';

export function memberNotes(h: Hosted) {
  const waiting = h.harness?.attention?.waitingWork;
  const late = h.exit ? [] : (h.waits ?? []).filter(w => w.overdue);
  return [
    ...(!h.exit ? h.flags ?? [] : []),
    ...(waiting ? [waiting] : []),
    ...late.map(w => `Overdue wait for ${w.on}\n${waitTooltip(w)}`),
  ].join('\n');
}

function summary(r: LiveRound) {
  const verdict = { approve: 'approved', 'request-changes': 'changes requested', reject: 'rejected' }[r.verdict];
  const counts = r.counts.map((n, i) => n ? `${n} P${i + 1}` : '').filter(Boolean);
  return [`Round ${r.round}: ${verdict}${r.head ? ' ' + r.head.slice(0, 7) : ''}`, ...counts].join(', ');
}

export function MemberLine({ h, session, line, notes }: { notes: string; h: Hosted; session?: Session; line: string }) {
  const n = session?.context?.now;
  return <>
    <span className={`hs-dot ${asks(h) ? 'waiting' : hostedState(h)}`}/>
    <span className="hs-unit-text">{line}</span>
    {notes && <CircleAlert className="hs-unit-note" size={13} role="img" aria-label={notes}/>}
    {!!n && <span className="hs-unit-context" title="Context in tokens">{compact(n)}</span>}
  </>;
}

export function LiveUnitTile({ members, expanded, toggle, select, menu, row }: {
  members: RelationRow[]; expanded: boolean; toggle: () => void; select: (id: string) => void;
  menu: ReactNode; row: (r: RelationRow, line?: string) => ReactNode;
}) {
  const first = members[0].session;
  const unit = first.unit!;
  const sessions = members.map(r => r.session);
  const title = sessions.find(h => h.harness?.unitTitle)?.harness?.unitTitle;
  const name = [unit.local ? cut(unit.issue) || 'Local unit' : cut(unit.issue).replace(/^jira:/, ''), title && cut(title)].filter(Boolean).join(' · ');
  const need = sessions.find(asks);
  const review = sessions.some(h => h.id === unit.reviewing && !h.exit);
  const seat = (h: Hosted) => {
    const same = sessions.filter(other => other.meta.unitMember === h.meta.unitMember);
    const label = unitSeat(h.meta.unitMember);
    return same.length > 1 ? `${label} ${same.indexOf(h) + 1}` : label;
  };
  const phase = need ? `Needs you · ${seat(need)}`
    : review ? `In review (round ${unit.rounds.length + 1}${unit.max ? ' of ' + unit.max : ''})` : unit.phase;
  const target = need ?? sessions.find(h => h.meta.unitMember === 'supervisor' && !h.exit) ?? sessions.find(h => !h.exit) ?? first;
  const status = [phase, !unit.local && unit.pr ? `PR #${unit.pr}` : ''].filter(Boolean).join(' · ');
  const lines: ReactNode[] = [];
  // A validator can leave Live before the next review. Keep its verdict in round order.
  const missing = unit.rounds.filter(r => !sessions.some(h => h.id === r.validator));
  const history = (before: number) => {
    while (missing.length && missing[0].round < before) {
      const r = missing.shift()!;
      lines.push(<li key={`round-${r.round}`} className="hs-unit-history"><span className="hs-unit-text">{summary(r)}</span></li>);
    }
  };
  for (const r of members) {
    const h = r.session;
    if (expanded) { lines.push(row(r)); continue; }
    const round = unit.rounds.find(v => v.validator === h.id);
    if (round || h.id === unit.reviewing) history(round?.round ?? Infinity);
    const mark = h.harness?.attention;
    const state = asks(h) ? mark?.kind === 'permission' ? 'permission' : 'needs you'
      : !h.exit && h.harness?.unitWaiting ? 'waiting for first task'
      : mark?.report === 'done' ? 'done' : STATE_LABEL[hostedState(h)];
    const line = round && !asks(h) ? summary(round) : `${seat(h)} · ${state}`;
    lines.push(row(r, line));
  }
  if (!expanded) history(Infinity);
  return <li className={`hs-group hs-unit${need ? ' needs-you' : ''}`} aria-label={`Unit run ${first.meta.unitRun.slice(0, 8)}`}>
    <button type="button" className="hs-unit-fold" aria-expanded={expanded} aria-label={expanded ? 'Collapse unit sessions' : 'Expand unit sessions'} onClick={toggle}>
      {expanded ? <ChevronDown size={14}/> : <ChevronRight size={14}/>}
    </button>
    <button type="button" className="hs-item hs-unit-head" onClick={() => select(target.id)} title={`${name}\n${status}`}>
      <span className="hs-item-text"><strong>{name}</strong><small>{status}</small></span>
    </button>
    {menu}
    <ul>{lines}</ul>
  </li>;
}
