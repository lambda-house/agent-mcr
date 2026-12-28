import { useEffect, useId, useRef, useState } from 'react';
import { create } from 'zustand';
import { Button } from '@lambda-house/ui';
import { incident, useIncidentState } from '../../utils/incidents';
import { pickDirectory } from '../../utils/tauri';
import { harnessApi } from '../../utils/harness';
import { FEATURE, useFeature } from '../../utils/features';
import { JIRA_KEY, jiraKey } from '../../utils/work';
import { useSessionsView } from '../../sessionsView';
import { WORK_FIELDS, bound, cancelled, loadSavedUnit, roleGaps, unitRuntime, type Binding, type Recovery, type SavedUnit, type Started, type Status } from './runtime';
import UnitRuns from './UnitRuns';
import { BaseCommit, useRemoteBase } from './WorkBase';
import './units.css';

/** A Work item as the pane read it from memory: all of it is text to show, and nothing here is proof to the service */
export interface WorkSource { memory: string; project: string; id: string; title?: string; labels: string[]; status?: string | null; signIn?: string }
export interface UnitFromItemProps { item: WorkSource; /** A start was confirmed: the rows are read again */ onStarted: () => void }

type Step = 'status' | 'optIn' | 'approve' | 'start';
const STEP: Record<Step, string> = { status: 'Check project', optIn: 'Opt in…', approve: 'Review charter…', start: 'Start unit…' };
const FIELDS = ['base', 'localBuild', 'ciEnvironment'] as const;
const NO_MANIFEST = 'The check named no manifest, and no unit starts without one. The background service may be of an earlier build: it names one after it restarts. Then check again.';

/**
 * The last start of each item, kept outside the row: the pane draws a row again in another group once its item is
 * claimed, and an answer that comes then is still said, and no second start is offered meanwhile
 */
type ItemStart = { state: 'starting' } | { state: 'started'; run: Started } | { state: 'failed'; said: string };
const useItemStarts = create<Record<string, ItemStart | undefined>>(() => ({}));
/** What was typed for a project last, until the window closes. A suggestion: the app and the service check it each time */
const typed = new Map<string, Binding>();
export function forgetItemStarts() { useItemStarts.setState({}, true); typed.clear(); }

/** The sessions Live lists now, asked again whenever `about` changes: a link goes only to one it can show */
function useListed(about: unknown): (session: string) => boolean {
  const [listed, setListed] = useState<Set<string>>(new Set());
  useEffect(() => {
    if (!about) return;
    let current = true;
    harnessApi.list().then(all => { if (current) setListed(new Set(all.map(h => h.id))); }, () => { /* No link is offered */ });
    return () => { current = false; };
  }, [about]);
  return session => listed.has(session);
}
const openLead = (session: string) => useSessionsView.getState().openLive(session);

/** The way from an opened Work item to a unit that works on it (MCR-677), with what its last start came to */
export default function UnitFromItem({ item, onStarted }: UnitFromItemProps) {
  const on = useFeature(FEATURE.workUnits);
  const [open, setOpen] = useState(false);
  const at = `${item.signIn ?? ''}\n${item.project}/${item.id}`;
  const last = useItemStarts(all => all[at]);
  const isLive = useListed(last?.state === 'started' ? last : undefined);
  if (!on) return null;
  const starting = last?.state === 'starting';
  return <div className="units-from-item">
    {last?.state === 'started' && <p role="status">Run {last.run.runId.slice(0, 8)} works on this item. Its lead is session {last.run.session}.
      {isLive(last.run.session) && <> <Button size="xs" onClick={() => openLead(last.run.session)}>Show its lead</Button></>}</p>}
    {last?.state === 'failed' && <p role="alert" className="units-error">{last.said}</p>}
    {starting && !open && <p role="status">A start for this item is on its way: answer the app’s question, or wait for the service.</p>}
    <div><Button size="xs" aria-expanded={open} disabled={starting && !open} title="A lead, engineers and independent review work on this item" onClick={() => setOpen(o => !o)}>{open ? 'Close' : 'Start unit…'}</Button></div>
    {open && (item.status && item.status !== 'open'
      ? <p className="units-gap" role="status">{item.project}/{item.id} is {item.status}. Reopen it, or start from an open item.</p>
      : <Form key={at} at={at} item={item} onDone={() => setOpen(false)} onStarted={onStarted}/>)}
  </div>;
}

/**
 * One step at a click, each asked again in the app's own dialog; no answer starts the next step. The service checks
 * the item, the checkout, the charter and the opt-in at each of them, whatever is shown here.
 */
function Form({ at, item, onDone, onStarted }: { at: string; item: WorkSource; onDone: () => void; onStarted: () => void }) {
  const id = useId();
  const own = jiraKey(item.labels);
  const [binding, setBinding] = useState<Binding>(() => typed.get(item.project) ?? { local: false, repository: '', base: '', localBuild: '', ciEnvironment: '' });
  const { offer, gap: baseGap } = useRemoteBase(binding, setBinding);
  const [key, setKey] = useState(own ?? '');
  const [saved, setSaved] = useState<SavedUnit>();
  const [status, setStatus] = useState<Status>();
  const [recovery, setRecovery] = useState<Recovery>();
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState('');
  const [runs, setRuns] = useState(false);
  const [error, setError] = useIncidentState('units.project.failed', '');
  const [unread, setUnread] = useIncidentState('units.read.failed', '');
  // Read at the click, not at the render: two clicks in one frame send one request
  const sending = useRef(false);
  const mounted = useRef(true);
  const isLive = useListed(runs || status?.start?.held);

  const forget = () => { setStatus(undefined); setRecovery(undefined); setNotice(''); setError(''); };
  const rebind = (patch: Partial<Binding>) => { forget(); setBinding(b => ({ ...b, ...patch })); };
  // The saved revision: never what an editor holds unsaved
  const load = () => {
    setUnread('');
    loadSavedUnit().then(unit => { if (mounted.current) setSaved(unit); }, reason => { if (mounted.current) { setSaved(undefined); setUnread(String(reason)); } });
  };
  useEffect(() => {
    mounted.current = true;
    load();
    return () => { mounted.current = false; };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // At each change, not at a step: a poll that moves the row to another group, or fails, takes the form away
  useEffect(() => { typed.set(item.project, binding); }, [item.project, binding]);

  const start = status?.start;
  // No start without a manifest (MCR-796), so no opt-in or approval on the way to one either
  const unheld = status && !status.manifest?.digest ? status.manifest?.refused ?? NO_MANIFEST : undefined;
  // The same sentence is not said twice. The service joins several blockers into one reason
  const said = !!status && [start?.refused, status.blockers.join('. '), ...status.blockers].includes(unheld);
  const blocked = !!status && (!!status.blockers.length || !!start?.refused || !!unheld);
  const step: Step = !status || blocked ? 'status' : !status.optedIn ? 'optIn' : !status.approved ? 'approve' : 'start';
  const issueKey = key.trim();
  const keyOk = !issueKey || JIRA_KEY.test(issueKey);

  const perform = async (action: Step) => {
    if (sending.current || !saved || useItemStarts.getState()[at]?.state === 'starting') return;
    sending.current = true;
    const note = (value?: ItemStart) => useItemStarts.setState({ [at]: value });
    const names = action === 'status' || action === 'start';
    // A check answers what an earlier start came to
    if (names) note(action === 'start' ? { state: 'starting' } : undefined);
    setPending(true); setNotice(''); setError('');
    try {
      const next = await unitRuntime({
        action, binding, revision: saved.revision, digest: status?.digest, covered: status?.covered,
        ...(names ? { source: { kind: 'workItem', project: item.project, id: item.id, jiraKey: issueKey || undefined } } : {}),
        readUnder: action === 'start' ? status?.source?.signIn : item.signIn,
        earlier: action === 'start' ? start?.earlier : undefined,
        fetch: action === 'status',
      });
      if (action === 'start') {
        // Said whatever became of the row meanwhile
        if (!('started' in next) || !next.started) throw new Error('The service did not name the run it started.');
        note({ state: 'started', run: next.started });
        onStarted();
        if (mounted.current) onDone();
        return;
      }
      if (!mounted.current) return;
      forget();
      if (next.revision !== saved.revision) {
        load();
        setNotice('The saved unit changed. Check the project again: a changed charter needs a new approval.');
      } else if ('recovery' in next) setRecovery(next.recovery);
      // Only a check says whether a run can start for the item, and from which commit: the steps after it keep its answer
      else if ('digest' in next) setStatus({ ...next, start: next.start ?? start, manifest: action === 'status' ? next.manifest : next.manifest ?? status?.manifest, source: next.source ?? status?.source, remote: next.remote ?? status?.remote, base: action === 'status' ? next.base : next.base ?? status?.base });
    } catch (reason) {
      if (cancelled(reason)) {
        // A no in the app's dialog starts nothing: what was checked stays. The start's question came after a fetch,
        // which may have brought another commit than the check named, and may have named other rights
        if (action === 'start') note();
        if (!mounted.current) return;
        if (action === 'start') setStatus(checked => checked && { ...checked, base: undefined, autoMode: undefined, covered: undefined });
        setNotice(action === 'start' ? `Cancelled. No unit was started. origin/${binding.base} in the checkout is as the app fetched it for the question.` : 'Cancelled. Nothing was changed.');
        return;
      }
      const why = reason instanceof Error ? reason.message : String(reason);
      if (action === 'start') note({ state: 'failed', said: incident('units.project.failed', `${why} Nothing is started twice: check the project again, it names a run that did start.`) });
      if (!mounted.current) return;
      // A fresh check comes before anything else is tried
      forget(); load();
      if (action !== 'start') setError(why);
    } finally {
      sending.current = false;
      if (mounted.current) setPending(false);
    }
  };
  const choose = async () => {
    if (sending.current) return;
    sending.current = true;
    try {
      const repository = await pickDirectory();
      if (repository && mounted.current) {
        // A base named for another checkout is not this one's
        const base = !binding.repository || binding.repository === repository ? binding.base : '';
        rebind({ repository, base });
        if (!base) void offer(repository);
      }
    } catch (reason) { if (mounted.current) setError(String(reason)); }
    finally { sending.current = false; }
  };

  if (runs) return <div className="units-from-item">
    {/* What was done there may have changed the project: it is checked again */}
    <div><Button size="xs" onClick={() => { setRuns(false); forget(); }}>Back to the item</Button></div>
    <UnitRuns binding={binding} isLive={isLive} onOpenSession={openLead} onLaunched={onStarted} onUnconfirmed={said => useItemStarts.setState({ [at]: { state: 'failed', said: incident('units.project.failed', said) } })}/>
  </div>;

  const gaps = saved ? roleGaps(saved) : [];
  const able = !!saved && !gaps.length && bound(binding) && keyOk && !pending;
  return <form className="units-from-item" aria-label={`Start a unit for ${item.project}/${item.id}`} onSubmit={e => { e.preventDefault(); if (able) void perform(step); }}>
    <div className="units-launch-grid">
      <span>Item</span><span className="units-wrap">{item.project}/{item.id} in memory {item.memory}</span>
      {item.title && <><span>Title</span><span className="units-wrap">{item.title}</span></>}
      <span>Unit</span><span className="units-wrap">{saved ? `${saved.label}, saved revision ${saved.revision}` : 'Not read yet'}</span>
      <span>Checkout</span>
      <span className="units-launch-value"><code title={binding.repository}>{binding.repository || 'None chosen'}</code>
        <Button size="xs" disabled={pending} onClick={() => void choose()}>{binding.repository ? 'Change…' : 'Choose…'}</Button></span>
      {status?.remote && <><span>Remote</span><span className="units-wrap">{status.remote}</span></>}
      {status?.base && <><span>Starts from</span><BaseCommit base={status.base} name={binding.base}/></>}
      {FIELDS.map(field => [
        <label key={`${field}-label`} htmlFor={`${id}-${field}`}>{WORK_FIELDS[field]}</label>,
        <input key={field} id={`${id}-${field}`} value={binding[field]} disabled={pending} spellCheck={false} onChange={e => rebind({ [field]: e.target.value })}/>,
      ])}
      <label htmlFor={`${id}-key`}>Jira issue</label>
      <input id={`${id}-key`} value={key} disabled={pending} spellCheck={false} placeholder="None" onChange={e => { forget(); setKey(e.target.value); }}/>
    </div>
    {!keyOk && <p className="units-gap" role="status">A Jira key looks like MCR-1. Leave the field empty for none.</p>}
    {keyOk && issueKey !== (own ?? '') && <p className="units-gap" role="status">{issueKey
      ? `${issueKey} differs from the item, ${own ? `whose label names ${own}` : 'which has no Jira label'}. The unit gets ${issueKey}.`
      : `The item’s label names ${own}. The unit gets no Jira issue.`}</p>}
    <p className="units-hint">The title comes from memory and is not checked. The app asks you before the opt-in, the charter approval and the start. After that the lead may push unit branches, open one pull request and merge it, and the app asks nothing more. Claude Code’s own prompts are apart from that: outside your auto-mode roots only the lead’s push and merge are allowed beforehand, so opening the pull request and other steps can still ask you in its session. Under a root its auto mode decides, and can still stop a command.</p>
    {!binding.repository && <p className="units-gap" role="status">Choose the top folder of the checkout the unit works in. It needs a remote named origin.</p>}
    {baseGap && <p className="units-gap" role="status">{baseGap}</p>}
    {gaps.length > 0 && <p className="units-gap">This installation lacks roles the unit needs: {gaps.join('; ')}</p>}
    {status && <>
      <p className="units-launch-state">{status.optedIn ? 'Project opted in' : 'Opt-in required'} · {status.approved ? 'Charter approved' : 'Approval required'} · charter <code>{status.digest.slice(0, 12)}</code></p>
      {start?.refused && <p className="units-gap" role="status">{start.refused}{start.held && <>{' '}(Run {start.held.runId.slice(0, 8)}, lead session {start.held.session}.)
        {isLive(start.held.session) && <> <Button size="xs" onClick={() => openLead(start.held!.session)}>Show its lead</Button></>}</>}</p>}
      {status.blockers.map(line => <p key={line} className="units-gap">{line}</p>)}
      {unheld && !said && <p className="units-gap" role="status">{unheld}</p>}
      {!start?.refused && start?.earlier && <p className="units-gap" role="status">This will be a further attempt: run {start.earlier.slice(0, 8)} for this item ended with no merge recorded. If it opened a pull request, look at that first.</p>}
      {status.autoMode && status.autoMode !== unheld && <p className="units-hint">{status.autoMode}</p>}
      {status.limitations.map(line => <p key={line} className="units-hint">{line}</p>)}
    </>}
    {recovery && <p className="units-gap">This project’s opt-in is revoked and its history waits for a restore. Open Unit runs to restore it.</p>}
    {notice && <p role="status">{notice}</p>}
    {pending && <p role="status">Waiting for the runtime…</p>}
    {unread && <p role="alert" className="units-error">{unread} {!pending && <Button size="xs" onClick={load}>Retry</Button>}</p>}
    {error && <p role="alert" className="units-error">{error}</p>}
    <div className="units-launch-actions">
      <Button size="sm" disabled={!bound(binding) || pending} title="Runs, recovery and this project’s opt-in" onClick={() => setRuns(true)}>Unit runs…</Button>
      <Button type="submit" variant="primary" size="sm" disabled={!able}>{STEP[step]}</Button>
    </div>
  </form>;
}
