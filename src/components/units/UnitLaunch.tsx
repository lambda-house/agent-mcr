import { useEffect, useId, useRef, useState } from 'react';
import { Button } from '@lambda-house/ui';
import { incident, useIncidentState } from '../../utils/incidents';
import { pickDirectory } from '../../utils/tauri';
import { tildePath } from '../../utils/paths';
import { WORK_FIELDS, bound, cancelled, lineUp, loadSavedUnit, localBinding, repositoryContexts, roleGaps, unitRuntime, type Binding, type Recovery, type SavedUnit, type Status, type Unavailable } from './runtime';
import UnitRuns from './UnitRuns';
import './units.css';

export interface UnitLaunchProps {
  /** The folder the + was used on. A suggestion: the app checks it at every request, and only the picker grants one. */
  folder: string;
  home?: string;
  /** Why no unit can start on this installation now. Runs already recorded stay reachable. */
  unavailable?: Unavailable;
  /** The lead a start confirmed. `current` is false when the form was closed before the answer came: change no focus then. */
  onStarted: (session: string, current: boolean) => void;
  /** A start that failed after the form was closed: it may have left a launch to check, and no form is there to say so */
  onUnconfirmed?: (message: string) => void;
  /** For the runs of this binding, shown in place of the form: see `UnitRuns` */
  isLive: (session: string) => boolean;
  onOpenSession: (session: string) => void;
  onLaunched: () => void;
}

type Step = 'status' | 'optIn' | 'approve' | 'start';
const STEP: Record<Step, string> = { status: 'Check project', optIn: 'Opt in…', approve: 'Review charter…', start: 'Start unit…' };

/**
 * The one form both + of Live open (MCR-670): a task for the saved unit in one repository. One
 * step at a time, each asked again in the app's own dialog; an answer never starts the next
 * step. What is typed here lives in this component only: it is sent once, with Start unit…,
 * and is kept nowhere else.
 */
export default function UnitLaunch({ folder, home = '', unavailable: why, onStarted, onUnconfirmed, isLive, onOpenSession, onLaunched }: UnitLaunchProps) {
  const id = useId();
  const [binding, setBinding] = useState<Binding>(() => localBinding(folder));
  const [task, setTask] = useState('');
  const [saved, setSaved] = useState<SavedUnit>();
  const unavailable = why?.(saved?.agent) ?? '';
  const [status, setStatus] = useState<Status>();
  const [recovery, setRecovery] = useState<Recovery>();
  const [pending, setPending] = useState<Step | 'choose' | null>(null);
  const [notice, setNotice] = useState('');
  // The runs of the binding as it was when asked for. The form stays mounted below them: the task is kept.
  const [runs, setRuns] = useState<Binding | null>(null);
  const [error, setError] = useIncidentState('units.project.failed', '');
  // Why the saved unit could not be read. A new binding forgets what was checked, never this: Retry stays until a read succeeds (MCR-671)
  const [unread, setUnread] = useIncidentState('units.read.failed', '');
  // A member's launch that failed after its runs were left. Neither a new binding nor the way back to the task forgets it
  const [lost, setLost] = useState<string[]>([]);
  // A start confirmed for what this form no longer shows: said until the next request, whatever is bound meanwhile
  const [left, setLeft] = useState('');
  // An answer counts only for the question it was given: a change of the binding, of the saved
  // preset or of what may start, and the form's close, each make every earlier answer stale
  const epoch = useRef(0);
  // Read at the click, not at the render: two clicks in one frame send one request
  const sending = useRef(false);
  const baseTouched = useRef(false);
  const callbacks = useRef({ onStarted, onUnconfirmed, onLaunched });
  callbacks.current = { onStarted, onUnconfirmed, onLaunched };
  const open = useRef(true);
  const taskField = useRef<HTMLInputElement>(null);
  const shown = useRef(binding);
  shown.current = binding;

  const forget = () => { epoch.current++; setStatus(undefined); setRecovery(undefined); setNotice(''); setError(''); };
  const rebind = (patch: Partial<Binding>) => { forget(); setBinding(b => ({ ...b, ...patch })); };
  // The saved unit is the same whatever the binding: only a later read, or the close, makes a read stale
  const reads = useRef(0);
  const load = () => {
    const at = ++reads.current;
    setUnread('');
    loadSavedUnit().then(
      unit => { if (at === reads.current) setSaved(unit); },
      reason => { if (at === reads.current) { setSaved(undefined); setUnread(String(reason)); } },
    );
  };
  // The saved revision, read when the form opens: never what an editor holds unsaved
  useEffect(() => {
    open.current = true;
    load();
    // A dialog that opens with this form gives its first control the focus in its own effect, after this one: the task takes it back
    queueMicrotask(() => { if (open.current) taskField.current?.focus(); });
    return () => { open.current = false; epoch.current++; reads.current++; };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  // Another folder from the host, or a change in what may start, asks for a new check. The task stays.
  const first = useRef(true);
  useEffect(() => {
    if (first.current) { first.current = false; return; }
    baseTouched.current = false;
    rebind(binding.local ? { repository: folder, base: 'main' } : { repository: folder });
  }, [folder]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (unavailable) forget(); }, [unavailable]); // eslint-disable-line react-hooks/exhaustive-deps
  // The base this repository's earlier local runs used, where the service has one and nobody typed another
  useEffect(() => {
    if (unavailable || !binding.local || !binding.repository) return;
    let current = true;
    repositoryContexts(binding.repository).then(
      ([known]) => {
        const b = shown.current;
        // As a typed base would: whatever was checked under the other base is asked again. Never under a request in flight
        if (current && known && !sending.current && !baseTouched.current && b.local && b.repository === known.repository && b.base !== known.base) rebind({ base: known.base });
      },
      () => { /* No history, or a folder the app has not been given: the check says which */ },
    );
    return () => { current = false; };
  }, [binding.repository, binding.local, unavailable]);

  const blocked = !!status?.blockers.length;
  const step: Step = !status || blocked ? 'status' : !status.optedIn ? 'optIn' : !status.approved ? 'approve' : 'start';
  // A run this project already holds for the task as typed: a start whose answer was lost shows up here at the next check.
  // The service refuses the same task twice; the form says where it runs and asks for no second start
  const held = task.trim() ? status?.runs.filter(r => r.member === 'supervisor' && r.issue === task.trim()).pop() : undefined;
  const perform = async (action: Step) => {
    if (sending.current || !saved) return;
    sending.current = true;
    const at = epoch.current;
    const here = () => at === epoch.current;
    setPending(action); setNotice(''); setError(''); setLeft('');
    try {
      const next = await unitRuntime({ action, binding, revision: saved.revision, digest: status?.digest, issue: task });
      // A confirmed start is a fact whoever still looks: the list shows it, and only this form's own request moves the focus
      if (action === 'start') {
        const started = 'started' in next ? next.started : undefined;
        if (started) callbacks.current.onStarted(started.session, here());
        else if (!here()) callbacks.current.onLaunched();
        // The form forgot what it had checked under the request and is still open (MCR-671): it says what started, and does not offer the sent task again
        if (!here() && open.current) {
          setTask(typed => typed === task ? '' : typed);
          setLeft(`The unit started in ${tildePath(binding.repository, home)}: its lead is in Live's list. Check the project again before another start.`);
        }
      }
      if (!here()) return;
      if (next.revision !== saved.revision) {
        // The preset was saved again meanwhile: nothing of the old answer is acted on
        forget(); load();
        setNotice('The saved unit changed. Check the project again: a changed charter needs a new approval.');
        return;
      }
      setStatus(undefined); setRecovery(undefined);
      if ('recovery' in next) setRecovery(next.recovery);
      else if ('restored' in next) setNotice('History restored. Check the project and opt in again.');
      else {
        setStatus(next);
        if (action === 'start') {
          setTask('');
          if (!next.started) setNotice('The unit started. This service did not name the lead\'s session: open Unit runs to find it.');
        }
      }
    } catch (reason) {
      // A no in the app's dialog changes nothing: the checked status and the task stay
      if (cancelled(reason)) { if (here()) setNotice('Cancelled. Nothing was changed.'); return; }
      const said = action === 'start' ? `${String(reason)} Nothing is started twice: check the project, and open Unit runs if a launch is unconfirmed.` : String(reason);
      // A start that failed may have left a launch to check: that is said whatever changed meanwhile, to the host once the form is closed
      if (action === 'start' && !open.current) { callbacks.current.onUnconfirmed?.(said); return; }
      if (action !== 'start' && !here()) return;
      // Anything else needs a fresh check before the next step, and a start is never sent again by itself
      setStatus(undefined); setRecovery(undefined);
      setError(said);
      load();
    } finally {
      sending.current = false;
      setPending(null);
    }
  };
  const choose = async () => {
    if (sending.current) return;
    sending.current = true; setPending('choose');
    try {
      const repository = await pickDirectory();
      if (repository) { baseTouched.current = false; rebind({ repository }); }
    } catch (reason) { setError(String(reason)); }
    finally { sending.current = false; setPending(null); }
  };

  // A member's launch from the runs that failed after that view was left: said above the form and the runs
  // while either is shown, until the person dismisses it; else by the host
  const runsUnconfirmed = (said: string) => {
    if (!open.current) { callbacks.current.onUnconfirmed?.(said); return; }
    incident('units.project.failed', said);
    setLost(all => all.includes(said) ? all : [...all, said]);
    callbacks.current.onLaunched();
  };
  const busy = pending !== null;
  const gaps = saved ? roleGaps(saved) : [];
  const able = !unavailable && !!saved && bound(binding) && !busy && (step !== 'start' || (!!task.trim() && !held));
  return <>
    {lost.map(said => <p key={said} role="alert" className="units-error">{said} <Button variant="ghost" size="xs" onClick={() => setLost(all => all.filter(one => one !== said))}>Dismiss</Button></p>)}
    {runs && <div className="units-launch-runs">
      {/* What was done there may have changed the project: the form checks it again */}
      <Button size="xs" onClick={() => { setRuns(null); forget(); }}>Back to the task</Button>
      <UnitRuns binding={runs} home={home} unavailable={why} isLive={isLive} onOpenSession={onOpenSession} onLaunched={onLaunched} onUnconfirmed={runsUnconfirmed}/>
    </div>}
    <form className="units-launch" aria-label="Start a unit" hidden={!!runs} onSubmit={e => { e.preventDefault(); if (able) void perform(step); }}>
    <div className="units-launch-head">
      <strong>{saved?.label ?? 'Unit'}</strong>
      <div role="group" aria-label="Run mode" className="units-launch-mode">
        {[true, false].map(mode => <Button key={String(mode)} size="xs" variant={binding.local === mode ? 'primary' : undefined} aria-pressed={binding.local === mode} disabled={busy}
          title={mode ? 'A local branch and an independent review. No memory account, remote or publishing rights' : 'A Work project with its own approval: the lead may push, open a pull request and merge'}
          onClick={() => { if (mode !== binding.local) { setTask(''); baseTouched.current = false; rebind({ local: mode }); } }}>{mode ? 'Local' : 'Work project'}</Button>)}
      </div>
    </div>
    <div className="units-launch-grid">
      <span>Repository</span>
      <span className="units-launch-value"><code title={binding.repository}>{binding.repository ? tildePath(binding.repository, home) : 'None chosen'}</code>
        <Button size="xs" disabled={busy} onClick={() => void choose()}>{binding.repository ? 'Change…' : 'Choose…'}</Button></span>
      {(Object.keys(WORK_FIELDS) as (keyof typeof WORK_FIELDS)[]).filter(field => !binding.local || field === 'base').map(field => [
        <label key={`${field}-label`} htmlFor={`${id}-${field}`}>{field === 'base' && binding.local ? 'Base' : WORK_FIELDS[field]}</label>,
        <input key={field} id={`${id}-${field}`} value={binding[field]} disabled={busy} spellCheck={false}
          onChange={e => { if (field === 'base') baseTouched.current = true; rebind({ [field]: e.target.value }); }}/>,
      ])}
      <label htmlFor={`${id}-task`}>{binding.local ? 'Task' : 'Backlog issue'}</label>
      {/* Editable at every step: a check, a no or a refusal never takes the text away */}
      <input id={`${id}-task`} ref={taskField} value={task} maxLength={1024} autoFocus
        placeholder={binding.local ? 'Describe the change and how to test it' : 'Jira key or Work item'} onChange={e => setTask(e.target.value)}/>
    </div>
    {saved && <p className="units-launch-line" title={saved.members.map(m => `${m.id}: ${m.role}`).join(' · ')}>{lineUp(saved)}</p>}
    <p className="units-hint">{binding.local
      ? 'Local branch only. No delegated push or merge.'
      : 'Connect Work memory first. Approving this charter lets the lead push, open a pull request and merge without another prompt.'}
      {saved && ` Saved unit ${saved.revision.slice(0, 8)}; unsaved edits in Units are not started.`}</p>
    {unavailable && <p className="units-gap" role="status">{unavailable}</p>}
    {gaps.length > 0 && <p className="units-gap">This installation lacks roles the unit needs: {gaps.join('; ')}</p>}
    {status && <>
      <p className="units-launch-state">{status.optedIn ? 'Project opted in' : 'Opt-in required'} · {status.approved ? 'Charter approved' : 'Approval required'} · charter <code>{status.digest.slice(0, 12)}</code></p>
      {status.blockers.map(line => <p key={line} className="units-gap">{line}</p>)}
      {status.limitations.map(line => <p key={line} className="units-hint">{line}</p>)}
    </>}
    {held && <p className="units-gap" role="status">Run {held.runId.slice(0, 8)} already holds this task{held.confirmed ? '' : held.closed ? ', though its launch was closed as missing' : ', and its launch is unconfirmed'}. Describe a new task, or open Unit runs {held.closed && !held.confirmed ? 'and replace its ended lead' : 'for this one'}.
      {held.confirmed && isLive(held.session) && <> <Button size="xs" onClick={() => onOpenSession(held.session)}>Show its lead</Button></>}</p>}
    {recovery && <p className="units-gap">This project's opt-in is revoked and its history waits for a verified restore. Open Unit runs to restore it.</p>}
    {notice && <p role="status">{notice}</p>}
    {left && <p role="status">{left}</p>}
    {busy && pending !== 'choose' && <p role="status">Waiting for the runtime…</p>}
    {unread && <p role="alert" className="units-error">{unread} {!busy && <Button size="xs" onClick={load}>Retry</Button>}</p>}
    {error && <p role="alert" className="units-error">{error}</p>}
    <div className="units-launch-actions">
      <Button size="sm" disabled={!bound(binding) || busy || (!saved && !unread)} title="Runs, recovery and this project's opt-in" onClick={() => setRuns(binding)}>Unit runs…</Button>
      <Button type="submit" variant="primary" size="sm" disabled={!able}
        title={step === 'start' && !task.trim() ? 'Enter the task first' : step === 'start' && held ? 'This task already has a run' : step === 'status' && blocked ? 'Check again once the blockers are cleared' : undefined}>{STEP[step]}</Button>
    </div>
  </form>
  </>;
}
