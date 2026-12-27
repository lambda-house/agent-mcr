import { useIncidentState } from '../utils/incidents';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ListTree, RotateCw } from 'lucide-react';
import { keepSame } from '@lambda-house/ui';
import { duration, flagName, line, newest, runFigures, stateName, timelineApi, withOlder, type Tally, type Timeline, type TrackStats } from '../utils/timeline';
import type { Hosted } from '../utils/harness';

const err = (e: unknown) => e instanceof Error ? e.message : String(e);
const sum = (counts: Record<string, number>) => Object.values(counts).reduce((a, n) => a + n, 0);
const when = (ms: number) => {
  const at = new Date(ms);
  const time = at.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
  return at.toDateString() === new Date().toDateString() ? time : `${at.toLocaleDateString(undefined, { day: 'numeric', month: 'short' })} ${time}`;
};

/**
 * What the focused session and those it works with did, asked and waited for
 * (MCR-727): their track in numbers, then its events, newest first. From the
 * tracker's journal, never from a transcript, so it is a record of the past:
 * the session's own row says what holds now.
 *
 * Nothing polls (MCR-139): it reads when it is shown for a session, when the
 * window comes back to the front and when Refresh is pressed. What sessions
 * wrote is drawn as text only.
 */
export default function TimelinePane({ session, hosted, active }: { session: Hosted; hosted: Hosted[]; active: boolean }) {
  const [data, setData] = useState<Timeline | null>(null);
  const [error, setError] = useIncidentState('timeline.read.failed', '', session.id);
  const [busy, setBusy] = useState(false);
  const request = useRef(0);
  const id = session.id;

  const read = useCallback((older?: { track: string; before: number }) => {
    const mine = ++request.current;
    const current = () => request.current === mine;
    setBusy(true);
    const asked = !older
      ? timelineApi.read(id).then(page => { if (current()) setData(held => keepSame(held, { ...newest(held, page), stats: page.stats ?? (held?.track === page.track ? held.stats : undefined), statsNote: page.statsNote })); })
      : timelineApi.older(id, older.track, older.before).then(page => { if (current()) setData(held => held && { ...withOlder(held, page), stats: held.stats, statsNote: held.statsNote }); });
    asked
      .then(() => { if (current()) setError(''); })
      .catch(e => { if (current()) setError(err(e)); })
      .finally(() => { if (current()) setBusy(false); });
  }, [id, setError]);

  useEffect(() => {
    setData(null); setError(''); setBusy(false);
    if (!active) return;
    read();
    const again = () => { if (!document.hidden) read(); };
    window.addEventListener('focus', again);
    return () => { window.removeEventListener('focus', again); request.current++; };
  }, [active, read, setError]);

  const [names, sessions] = useMemo(() => {
    const live = new Map(hosted.map(h => [h.id, h.harness?.name || `${h.meta.profile} ${h.id.slice(0, 6)}`]));
    const members = (data?.stats?.members ?? []).map(m => ({ ...m, name: live.get(m.session ?? '') ?? `${m.profile} ${(m.session ?? m.member).slice(0, 6)}` }));
    // A member's earlier ids are its own: a restart gives a session a new one
    return [new Map(members.map(m => [m.member, m.name])), new Map([...live, ...members.flatMap(m => m.sessions.map(id => [id, m.name] as const))])];
  }, [data, hosted]);
  const name = (member: string) => names.get(member) ?? sessions.get(member) ?? (!member ? 'All' : member === 'supervisor' ? 'Supervisor' : member.slice(0, 6));
  const lines = useMemo(() => {
    const root = data?.stats?.root ?? '';
    return (data?.events ?? []).flatMap(e => { const l = line(e, root); return l ? [{ ...l, seq: e.seq, at: e.at, swept: e.swept }] : []; }).reverse();
  }, [data]);

  return <aside className="hs-stats hs-changes hs-timeline" aria-label="Session timeline">
    <header className="hs-changes-head">
      <ListTree size={13} aria-hidden/><strong>Timeline</strong>
      <button type="button" className="hs-changes-refresh" onClick={() => read()} disabled={busy} title="Read the timeline again" aria-label="Refresh timeline"><RotateCw size={12}/></button>
    </header>
    {error && <p className="hs-stats-note hs-changes-error">{error}</p>}
    {!data && !error && <p className="hs-stats-note">Reading the timeline…</p>}
    {data && <>
      {/* The numbers of an earlier read still give the names, and are not shown as those of now */}
      {data.stats && !data.statsNote ? <Numbers stats={data.stats} name={name}/> : <p className="hs-stats-note">No numbers now: {data.statsNote}</p>}
      <section>
        <h4>Events · {data.head}</h4>
        <ol className="hs-timeline-events">
          {lines.map(l => <li key={l.seq} className={l.tone && `is-${l.tone}`}>
            <time dateTime={new Date(l.at).toISOString()} title={`${new Date(l.at).toLocaleString()}${l.swept ? '\nFound when the service started: it may have happened earlier' : ''}`}>{when(l.at)}</time>
            <div><strong>{name(l.who)}</strong> {l.what}{l.from && ` ${sessions.get(l.from) ?? `session ${l.from.slice(0, 6)}`}`}{l.text && <p title={l.text}>{l.text}</p>}</div>
          </li>)}
        </ol>
        {data.prev !== null && <button type="button" className="hs-stats-toggle" disabled={busy} onClick={() => read({ track: data.track, before: data.prev! })}>Show earlier events</button>}
      </section>
    </>}
  </aside>;
}

function Numbers({ stats, name }: { stats: TrackStats; name: (member: string) => string }) {
  const states = (time: Record<string, number>) => Object.entries(time).filter(([, ms]) => ms >= 1000).sort((a, b) => b[1] - a[1]).map(([state, ms]) => `${stateName(state)} ${duration(ms)}`).join(' · ');
  const flags = Object.entries(stats.counts.flags);
  return <>
    <section>
      <h4>In numbers</h4>
      <dl>{figures(stats.counts).map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>
      {flags.length > 0 && <p className="hs-stats-note">Flagged: {flags.map(([rule, n]) => `${flagName(rule)} (${n})`).join('; ')}</p>}
      {stats.countedFrom !== null && <p className="hs-stats-note">Counted since {new Date(stats.countedFrom).toLocaleString()}: an earlier version recorded the events before that and did not count them.</p>}
      {stats.lost > 0 && <p className="hs-stats-note">{stats.lost === 1 ? 'One event was' : `${stats.lost} events were`} lost on the way to the journal.</p>}
    </section>
    {(stats.runs ?? []).map(run => <section key={run.run} className="hs-timeline-run">
      <h4>Unit run{run.issue && ` · ${run.issue}`}{run.pr !== null && ` · pull request ${run.pr}`}</h4>
      <dl>{runFigures(run, name).map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>
    </section>)}
    <section>
      <h4>Time by state</h4>
      <ul className="hs-timeline-members">
        {stats.members.map(m => <li key={m.member}><strong>{name(m.member)}</strong> {states(m.time) || 'none yet'}{m.state === null && ' · left'}</li>)}
      </ul>
    </section>
  </>;
}

const figures = (c: Tally): [string, string][] => [
  ['Turns', `${c.turns}`],
  // Two that waited at once count twice
  ['Waited for you, all sessions', duration(c.asking)],
  ['Prompts', `${c.prompts}`],
  ['Questions to you', `${c.reports.needs_human ?? 0}`],
  ['Done reports', `${c.reports.done ?? 0}`],
  ['Messages received', `${c.messages}`],
  ['Tasks', c.failed ? `${c.tasks}, ${c.failed} not completed` : `${c.tasks}`],
  ['Waits', `${c.waits}`],
  ['Watchdog flags', `${sum(c.flags)}`],
];
