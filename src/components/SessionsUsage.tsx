import { useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { compact, type Session } from '../utils/sessions';
import type { Hosted } from '../utils/harness';
import { estimatedCost } from '../utils/sessionCost';
import { usageRows, usageTotals } from '../utils/contextParts';
import { indexedSession } from './SessionMetrics';

const KEY = 'hs-usage-all';

/** What the Profile pane needs to list every running session: the Live list's own read, nothing asked again */
export interface AllSessions {
  hosted: Hosted[];
  data: Record<string, Session>;
  label: (h: Hosted) => string;
  onSession?: (id: string) => void;
}

/**
 * Every running session the index has figures for, dearest first, in the
 * Profile pane (MCR-47): where each started, where it stands, what an average
 * response read. From the read the Live list makes for its rows
 * (`useSessionMetrics`), so nothing is asked for here. The figures are each
 * conversation's whole life, not a day's: the index keeps no days.
 */
export default function SessionsUsage({ all, current }: { all: AllSessions; current: string }) {
  const [open, setOpen] = useState(() => { try { return localStorage.getItem(KEY) === '1'; } catch { return false; } });
  const toggle = () => setOpen(was => { try { localStorage.setItem(KEY, was ? '0' : '1'); } catch { /* shown for this window only */ } return !was; });
  const rows = usageRows(all.hosted.filter(h => !h.exit).flatMap(h => {
    const session = indexedSession(h, all.data);
    return session ? [{ id: h.id, name: all.label(h), session, cost: estimatedCost(session) }] : [];
  }));
  if (rows.length < 2) return null;
  const t = usageTotals(rows);
  const cost = (n: number | null) => n === null ? '' : `≈ $${n.toFixed(2)}`;
  return <section className="hs-usage-all">
    <h4 title="Every running session the index has figures for, dearest first. Each figure is of the conversation's whole life, not of today. Cost is an estimate at standard API rates, not a subscription bill; a session without one (another agent, an unknown model) is listed after the others.">
      <button type="button" className="hs-stats-toggle" aria-expanded={open} onClick={toggle}>
        {open ? <ChevronDown size={12} aria-hidden/> : <ChevronRight size={12} aria-hidden/>}<span>All sessions · {t.sessions}</span>{t.priced > 0 && <span>{cost(t.cost)}</span>}
      </button>
    </h4>
    {open && <>
      <ul>{rows.map(r => <li key={r.id} aria-current={r.id === current || undefined}
        title={`${r.name}\nAt start ${compact(r.first)} · now ${compact(r.now)} · average ${compact(r.average)} · peak ${compact(r.peak)}\n${r.compactions} compactions · ${r.coldWakeups} cold wakeups${r.coldTokens ? ` (${compact(r.coldTokens)} read uncached)` : ''}\nInput read by all responses: ${compact(r.read)}`}>
        {all.onSession && r.id !== current
          ? <button type="button" className="hs-stats-toggle hs-stats-name" onClick={() => all.onSession?.(r.id)}>{r.name}</button>
          : <span className="hs-stats-name">{r.name}</span>}
        <span>{cost(r.cost)}</span>
        <small>start {compact(r.first)} · now {compact(r.now)}{r.average ? ` · avg ${compact(r.average)}` : ''} · peak {compact(r.peak)}{r.compactions ? ` · ${r.compactions} comp.` : ''}{r.coldWakeups ? ` · ${r.coldWakeups} cold` : ''}</small>
      </li>)}</ul>
      <p className="hs-stats-note">Held now: {compact(t.now)} · at start: {compact(t.first)} · compactions: {t.compactions} · cold wakeups: {t.coldWakeups}{t.coldTokens ? ` (${compact(t.coldTokens)} read uncached)` : ''}</p>
    </>}
  </section>;
}
