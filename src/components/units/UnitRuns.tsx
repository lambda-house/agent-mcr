import { useEffect, useId, useRef, useState } from 'react';
import { Button } from '@lambda-house/ui';
import { incident, useIncidentState } from '../../utils/incidents';
import { pickDirectory } from '../../utils/tauri';
import { tildePath } from '../../utils/paths';
import { FULL_COMMIT, WORK_FIELDS, bound, cancelled, loadSavedUnit, openRuns, shared, trustNotice, unitRuntime, type Action, type Binding, type Delivery, type Recovery, type Run, type SavedUnit, type Status, type Unavailable } from './runtime';
import { AfterApproval, Criteria, ItemState, Judged } from './RunPlan';
import { BaseCommit, Charter, useRemoteBase } from './WorkBase';
import './units.css';

export interface UnitRunsProps {
  /** What to ask the runtime with: a member row's, from the service's records, or a folder's */
  binding: Binding;
  /** The run a member row asked for. Its binding is the service's own and is not edited here. */
  run?: string;
  /** The base a start in this folder takes now and the bases it has local runs from, latest first ('' is none: the folder itself). Each has its own runs, and one is shown at a time */
  bases?: string[];
  /** Counts the starts confirmed or failed elsewhere while this is open: each one has a shown list read again */
  fresh?: number;
  /**
   * The service's own words for why it said nothing about this folder, as for a history it cannot read. No base is
   * known then: none is shown or asked with, and only the block and the restore of the folder's history are offered
   */
  unread?: string;
  /** Asks for this folder again, where `unread` left its base unknown: the check does that and no more */
  onReread?: () => void;
  home?: string;
  /** Why no member can be started on this installation now; history, closing and revoking stay */
  unavailable?: Unavailable;
  /** Whether Live lists this session now: a link goes only to one it can show */
  isLive: (session: string) => boolean;
  onOpenSession: (session: string) => void;
  /** A recovery action started a member: the list is read again. No focus moves. */
  onLaunched: () => void;
  /** A member's launch that failed after this view was left: it may have left one to check, and nothing here can say so */
  onUnconfirmed?: (message: string) => void;
}

interface Group { runId: string; runs: Run[]; delivery?: Delivery }
const seat = (member: string) => member === 'supervisor' ? 'lead' : member;
const LAUNCHES: Action[] = ['engineer', 'validate', 'replaceLead', 'replaceValidator'];
const unitChanged = (on: Binding) => on.local ? 'The saved unit changed. Check the project again.' : 'The saved unit changed. Check the project again: the next launch asks for the approval of the changed charter.';
/** A Local unit with no base, as a folder with no branch to start from gives it (MCR-676) */
const NO_BASE = 'None: the members work in this folder itself';
/** A folder the service said nothing about: "none" is not stated for a base nobody read */
const UNREAD_BASE = 'Not read: check the project';

/**
 * A project's unit runs (MCR-670): what its members recorded, links to their sessions, and
 * under Recovery what the lead normally does itself. It needs no task and no live member:
 * a first launch that went missing is closed here and completed work is read here. A Local
 * project has no opt-in and no approval (MCR-676). A Work unit's are revoked here, and
 * given with a launch (MCR-795): the form starts a unit, the launches here are recovery.
 * Every action but the check is asked again in the app's own dialog.
 */
export default function UnitRuns({ binding: given, run: asked, bases = [], fresh = 0, unread = '', onReread, home = '', unavailable: why, isLive, onOpenSession, onLaunched, onUnconfirmed }: UnitRunsProps) {
  const id = useId();
  const [binding, setBinding] = useState(given);
  const { offer, gap: baseGap } = useRemoteBase(binding, setBinding);
  // The folder's own base, kept for that folder while the mode is Work: that one names the remote's branch
  const ownBase = useRef({ repository: given.repository, base: given.base });
  const [saved, setSaved] = useState<SavedUnit>();
  const unavailable = why?.(saved?.agent) ?? '';
  // `asked`: the person asked for the check it came from, so the base was fetched, or a blocker says why not
  const [status, setStatus] = useState<Status & { asked?: boolean }>();
  const [recovery, setRecovery] = useState<Recovery>();
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState('');
  const [heads, setHeads] = useState<Record<string, string>>({});
  const [all, setAll] = useState(!asked);
  const [error, setError, putError] = useIncidentState('units.project.failed', '');
  // Launches that failed after the view showed something else. Kept apart from `error`: that one is about what is
  // shown, is forgotten with it, and offers the opt-in's withdrawal for it
  const [late, setLate] = useState<string[]>([]);
  const epoch = useRef(0);
  const sending = useRef(false);
  const mounted = useRef(true);
  // The start elsewhere the list was last read for, and the read now under way for one
  const seen = useRef(fresh);
  const rereading = useRef<object | undefined>(undefined);
  const fixed = !!asked;
  // Until a repository, a mode or a base is given here, which is the person's own word for what to ask with
  const unknown = !!unread && !fixed && binding.local && binding.repository === given.repository && !binding.base;

  const forget = () => { epoch.current++; setStatus(undefined); setRecovery(undefined); setNotice(''); setError(''); };
  const rebind = (patch: Partial<Binding>) => { forget(); setBinding(b => ({ ...b, ...patch })); };
  const rework = (repository: string) => { rebind({ local: false, repository, base: '' }); if (repository) void offer(repository); };
  const setMode = (local: boolean) => {
    if (local === binding.local) return;
    if (local) rebind({ local, base: ownBase.current.repository === binding.repository ? ownBase.current.base : '' });
    else { ownBase.current = { repository: binding.repository, base: binding.base }; rework(binding.repository); }
  };
  const perform = async (action: Action, run?: Run, unit = saved, on = binding, fetch = false) => {
    // Withdrawal and the restore after it need no saved unit, as in the service: an unreadable preset keeps no project
    // opted in, and no history from its backup
    if (sending.current || (!unit && action !== 'revoke' && action !== 'recover')) return;
    const revision = unit?.revision ?? '';
    sending.current = true;
    // This action's answer is the later one: the read under way is dropped, and asked again once the action has ended
    if (rereading.current) { rereading.current = undefined; seen.current = -1; }
    const at = epoch.current;
    const here = () => at === epoch.current;
    setPending(true); setNotice(''); setError('');
    try {
      const next = await unitRuntime({ action, binding: on, revision, digest: action === 'recover' ? recovery?.digest : status?.digest, covered: status?.covered, run, head: run ? heads[run.runId] : undefined, fetch });
      if ('started' in next && next.started) onLaunched();
      if (!here()) return;
      if (next.revision !== revision) {
        forget(); setSaved(undefined);
        setNotice(unitChanged(on));
        return;
      }
      setStatus(undefined); setRecovery(undefined);
      if ('recovery' in next) setRecovery(next.recovery);
      else if ('restored' in next) setNotice(on.local ? 'History restored. Check the project again.' : 'History restored. Check the project again: the next launch asks for the opt-in and the charter.');
      else if (action === 'revoke') setNotice('Project opt-in revoked.');
      else {
        // A step after a check keeps the commit the check named. Another check says its own or none
        setStatus(action === 'status' ? { ...next, asked: fetch } : { ...next, base: next.base ?? status?.base, asked: status?.asked });
        if (next.started) setNotice([`Started the ${seat(next.started.member)} as ${next.started.session}.`, trustNotice(next.started)].filter(Boolean).join(' '));
      }
    } catch (reason) {
      if (!here()) {
        // A launch that failed may have left one to check (MCR-671): that is said whatever changed meanwhile.
        // Here while the view is shown, for another binding by now; by the host once it is gone
        if (!LAUNCHES.includes(action) || cancelled(reason)) return;
        const where = tildePath(on.repository, home);
        if (mounted.current) {
          const said = incident('units.project.failed', `${String(reason)} Nothing is started twice: check ${where}, where the launch was asked for.`);
          setLate(all => all.includes(said) ? all : [...all, said]);
        } else onUnconfirmed?.(`${String(reason)} Nothing is started twice: open Unit runs for ${where} to check the launch.`);
        return;
      }
      // What was said before stands, and with it the button it offers. It is no new incident
      if (cancelled(reason)) { setNotice('Cancelled. Nothing was changed.'); putError(error); return; }
      // A fresh check comes before anything else is tried: no launch is asked for twice
      setStatus(undefined); setError(String(reason));
      // The refusal may be for a preset saved again meanwhile: the next request names the revision saved now
      loadSavedUnit().then(read => { if (here()) setSaved(read); }, () => { /* The next check reads it and says why */ });
    } finally { sending.current = false; setPending(false); }
  };
  // Opening this is the request to see the runs: the check asks nothing of the person, and no network. Only the button's
  // own fetches a Work unit's base (MCR-794)
  const check = async (on = binding, fetch = false) => {
    // No base was read for this folder: nothing is asked with one that is made up. The folder is asked for again
    if (unknown && on === binding) { onReread?.(); return; }
    let unit = saved;
    if (!unit) {
      const at = epoch.current;
      try { unit = await loadSavedUnit(); } catch (reason) { if (at === epoch.current) setError(String(reason)); return; }
      if (at !== epoch.current) return;
      setSaved(unit);
    }
    if (bound(on)) await perform('status', undefined, unit, on, fetch);
  };
  useEffect(() => {
    mounted.current = true;
    if (unknown) {
      // What the service said stays on show with the way to a restore. A restore names the saved unit; a block needs none
      const at = epoch.current;
      setError(unread);
      loadSavedUnit().then(read => { if (at === epoch.current) setSaved(read); }, () => { /* The block is still asked; the next check says why */ });
    } else void check();
    return () => { mounted.current = false; epoch.current++; };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  // The shown list again, for a start elsewhere. The person did not ask for it: it takes no button or notice away, and
  // no failure they may not have read
  const reread = async (unit: SavedUnit, digest: string) => {
    const me = rereading.current = {};
    const at = epoch.current;
    const here = () => at === epoch.current && rereading.current === me;
    try {
      const next = await unitRuntime({ action: 'status', binding, revision: unit.revision, digest });
      if (!here()) return;
      if (next.revision !== unit.revision) {
        setStatus(undefined); setSaved(undefined);
        setNotice(unitChanged(binding));
      } else if ('runs' in next) setStatus({ ...next, base: status?.base, asked: !!status?.base });
    } catch (reason) {
      if (!here()) return;
      setStatus(undefined);
      if (!error) setError(String(reason));
    } finally { if (rereading.current === me) rereading.current = undefined; }
  };
  // A lead started from Live while this is open is not in the list read before it. An action under way may answer
  // without it, or be cancelled: the list is read once it has ended. With no list shown nothing is asked: the binding
  // may be half typed, or a failure is on show, and the next check reads the start too
  useEffect(() => {
    if (pending || seen.current === fresh) return;
    seen.current = fresh;
    if (status && saved) void reread(saved, status.digest);
  }, [fresh, pending]); // eslint-disable-line react-hooks/exhaustive-deps
  const choose = async () => {
    if (sending.current) return;
    const repository = await pickDirectory().catch(() => null);
    if (!repository) return;
    // A run's repository is the service's record: the picker only gives the app that folder again
    if (fixed && repository !== binding.repository) { setError(`This run belongs to ${binding.repository}. Choose that folder.`); return; }
    if (fixed) { forget(); await check(); }
    else if (!binding.local && repository !== binding.repository) rework(repository);
    else rebind({ repository });
  };

  // A run belongs to the base it started from (MCR-676: the branch its folder was on, or none). Another base's runs,
  // and a launch left to check there, are one click away and never mixed into this list
  // The bases were read for the folder this opened with: another repository chosen here has its own, not asked for
  const elsewhere = fixed || !binding.local || binding.repository !== given.repository ? [] : bases.filter(base => base !== binding.base);
  // Through the check: it reads the saved unit where none is held, and says why where it cannot
  const rebase = (base: string) => { const on = { ...binding, base }; forget(); setBinding(on); void check(on); };

  // A Work unit's launch asks for the approval too, where it is missing (MCR-795)
  const ready = !!status && !status.blockers.length && (!binding.local || (status.optedIn && status.approved));
  // No commit is named where the members share the folder: a head the service gives there is its name for a review
  const inFolder = shared(binding);
  const latest = new Map<string, Run>();
  const uncertain = new Set<string>();
  const groups: Group[] = [];
  const group = (runId: string) => groups.find(g => g.runId === runId) ?? groups[groups.push({ runId, runs: [] }) - 1];
  for (const run of status?.runs ?? []) {
    latest.set(run.runId + '/' + run.member, run);
    if (!run.confirmed && !run.closed) uncertain.add(run.runId);
    group(run.runId).runs.push(run);
  }
  for (const d of status?.delivery ?? []) {
    if (d.pullRequest !== null || d.rounds.length > 0 || d.plan || d.item?.unread || (binding.local && d.ready?.length)) group(d.runId).delivery = d;
  }
  // The latest run first; a member row's own run alone until the rest is asked for
  const shown = groups.filter(g => g.runs.length || g.delivery).reverse().filter(g => all || g.runId === asked);
  const hidden = groups.length - shown.length;

  return <div className="units-runs">
    <fieldset className="units-launch-grid" disabled={pending}>
      <span>Repository</span>
      <span className="units-launch-value"><code title={binding.repository}>{binding.repository ? tildePath(binding.repository, home) : 'None chosen'}</code>
        <Button size="xs" onClick={() => void choose()}>{binding.repository ? 'Change…' : 'Choose…'}</Button></span>
      {!fixed && <>
        <span>Mode</span>
        <span role="group" aria-label="Run mode" className="units-launch-mode">
          {[true, false].map(mode => <Button key={String(mode)} size="xs" variant={binding.local === mode ? 'primary' : undefined} aria-pressed={binding.local === mode}
            onClick={() => setMode(mode)}>{mode ? 'Local' : 'Work unit'}</Button>)}
        </span>
      </>}
      {(Object.keys(WORK_FIELDS) as (keyof typeof WORK_FIELDS)[]).filter(field => !binding.local || field === 'base').map(field => [
        <label key={`${field}-label`} htmlFor={`${id}-${field}`}>{field === 'base' && binding.local ? 'Base' : WORK_FIELDS[field]}</label>,
        fixed ? <code key={field} id={`${id}-${field}`}>{field === 'base' && inFolder ? NO_BASE : binding[field]}</code>
          : <input key={field} id={`${id}-${field}`} value={binding[field]} spellCheck={false} placeholder={field === 'base' && binding.local ? unknown ? UNREAD_BASE : NO_BASE : undefined} onChange={e => rebind({ [field]: e.target.value })}/>,
      ])}
      {!binding.local && status?.base && <><span>A new run starts from</span><BaseCommit base={status.base} name={binding.base}/></>}
      {!binding.local && status && !status.asked && <><span>A new run starts from</span><span className="units-wrap">Not checked yet. Check project asks the remote for {binding.base}.</span></>}
    </fieldset>
    {baseGap && <p className="units-gap" role="status">{baseGap}</p>}
    {elsewhere.length > 0 && <p className="units-hint units-runs-bases">Runs from another base: {elsewhere.map(base =>
      <Button key={base} size="xs" disabled={pending} title={base ? `Show the runs started from ${base}` : 'Show the runs started with no base, in the folder itself'} onClick={() => rebase(base)}>{base || 'none (the folder itself)'}</Button>)}</p>}
    <div className="units-launch-actions units-runs-actions">
      <Button size="sm" disabled={pending || !bound(binding)} onClick={() => void check(binding, true)}>Check project</Button>
      {!binding.local && !recovery && (status?.optedIn || status?.consent || error) && <Button size="sm" disabled={pending || !bound(binding)} onClick={() => void perform('revoke')}>Revoke opt-in…</Button>}
      {/* A Local project has no opt-in to revoke: the same request is only the way to a restore, for a history that cannot be read */}
      {binding.local && !recovery && error && <Button size="sm" disabled={pending || !bound(binding)} title="Only for a history the service says is missing or damaged: one it can read is not blocked" onClick={() => void perform('revoke')}>Block and restore history…</Button>}
    </div>
    {unavailable && <p className="units-gap" role="status">{unavailable}</p>}
    {notice && <p role="status">{notice}</p>}
    {pending && <p role="status">Waiting for the runtime…</p>}
    {error && <p role="alert" className="units-error">{error}</p>}
    {late.map(said => <p key={said} role="alert" className="units-error">{said} <Button variant="ghost" size="xs" onClick={() => setLate(all => all.filter(one => one !== said))}>Dismiss</Button></p>)}
    {recovery && <div>
      <p>{binding.local
        ? 'This repository\'s Units history is blocked. Restore the verified backup to keep all runs and review counts.'
        : 'Project opt-in revoked. Restore the verified backup to keep all runs and review counts. The next launch asks for the opt-in and the charter again.'}</p>
      <p>If the local backup is unavailable, place an exact copy of the last saved history in the Agent MCR config folder as <code className="units-wrap">{recovery.backup}</code>. Keep the original file.</p>
      <Button size="sm" disabled={pending} onClick={() => void perform('recover')}>Restore verified history…</Button>
    </div>}
    {status && <>
      <p className="units-launch-state">{inFolder ? 'Local review only · no branch to start from: the members work in the folder itself, one engineer at a time' : binding.local ? 'Local review only' : `${status.optedIn ? 'Project opted in' : 'Opt-in required'} · ${status.approved ? 'Charter approved' : 'Approval required'}`} · charter <code>{status.digest.slice(0, 12)}</code></p>
      {status.blockers.map(line => <p key={line} className="units-gap">{line}</p>)}
      {status.autoMode && <p className="units-hint">For a new run: {status.autoMode}</p>}
      {!binding.local && !status.approved && <p className="units-hint">A start or a recovery launch asks for the {status.optedIn ? 'charter' : 'opt-in and the charter'} too, in the app’s own question.</p>}
      {!binding.local && !!status.loses?.length && <p className="units-gap">Still open under another base, setting or charter: {openRuns(status.loses)}. Once a launch gives the approval, their members cannot use the unit tool.</p>}
      {!binding.local && !status.approved && !!status.regains?.length && <p className="units-gap">Still open under this charter: {openRuns(status.regains)}. Once a launch gives the approval, also a start for another issue, their members have the unit tool again.</p>}
      {!binding.local && <details className="units-full-charter"><summary>Full charter</summary><Charter status={status} unit={saved}/></details>}
      {!groups.length && <p className="units-hint">No run is recorded for this project.</p>}
      {shown.map(({ runId, runs, delivery: d }) => {
        const lead = runs.find(r => r.member === 'supervisor');
        // A lead's launch closed as missing leaves the run without one: the way on is said, and shown open
        const past = runs.some(r => r.past);
        const leadless = !past && !!latest.get(runId + '/supervisor')?.closed && !d?.merged;
        // What the engineers recorded as built and tested; nothing is said of a commit where the answer holds no such list
        const tested = status.delivery?.find(x => x.runId === runId)?.ready;
        const head = heads[runId] ?? '';
        const open = Object.entries(d?.open ?? {});
        const tools = runs.map(run => {
          const available = !past && ready && latest.get(run.runId + '/' + run.member) === run && !uncertain.has(run.runId);
          const current = run.digest === status.charter;
          const launch = pending || !!unavailable;
          // No member works on a task nobody recorded (MCR-676): the service refuses it, so it is not asked for
          const untold = run.issue ? undefined : 'The lead records the task first: it asks you for it in its session';
          return [
            ...(!run.confirmed && !run.closed ? [
              ...(past ? [] : [<Button key={`check-${run.session}`} size="xs" disabled={pending} onClick={() => void perform('reconcile', run)}>Check unconfirmed launch…</Button>]),
              <Button key={`close-${run.session}`} size="xs" disabled={pending} onClick={() => void perform('closeMissing', run)}>Close missing launch…</Button>] : []),
            ...(available && run.member === 'supervisor' ? [
              <Button key={`lead-${run.session}`} size="xs" disabled={launch} onClick={() => void perform('replaceLead', run)}>Replace ended lead…</Button>,
              ...(current ? [
                <Button key={`engineer-${run.session}`} size="xs" disabled={launch || !!untold} title={untold} onClick={() => void perform('engineer', run)}>Start engineer…</Button>,
                ...(inFolder ? [<span key={`head-${run.session}`} className="units-recovery-commit">Manual validation is recovery: the validator reviews the folder as it is now. The lead asks for each review itself.
                  {tested && !tested.some(t => !d?.rounds.some(r => r.head === t.head)) && <span role="status" className="units-gap">No engineer recorded the work as built and tested{d?.rounds.length ? ' since the last verdict' : ''}. A validator started here reviews the folder without that record.</span>}</span>] : [<label key={`head-${run.session}`} className="units-recovery-commit">Manual validation is recovery for a commit you choose. The lead asks for each review itself.
                  <input aria-label={`Commit to validate in run ${runId.slice(0, 8)}`} placeholder="Full commit id" spellCheck={false} value={head} onChange={e => setHeads({ ...heads, [runId]: e.target.value.trim() })}/>
                  {tested && FULL_COMMIT.test(head) && (tested.some(t => t.head === head)
                    ? <span role="status">An engineer recorded this commit as built and tested on {tested.filter(t => t.head === head).map(t => t.branch).join(', ')}.</span>
                    : <span role="status" className="units-gap">No engineer recorded this commit as built and tested. A validator started here reviews it without that record.</span>)}</label>]),
                <Button key={`validate-${run.session}`} size="xs" disabled={launch || !!untold || (!inFolder && !FULL_COMMIT.test(head))} title={untold} onClick={() => void perform('validate', run)}>Start validator…</Button>] : [])] : []),
            ...(available && run.member === 'validator' ? [
              <Button key={`validator-${run.session}`} size="xs" disabled={launch} onClick={() => void perform('replaceValidator', run)}>Replace ended validator without verdict…</Button>] : []),
          ];
        }).flat();
        return <section key={runId} className="units-run" aria-label={`Run ${runId.slice(0, 8)}`}>
          <h4>Run {runId.slice(0, 8)}{lead ? ` · ${lead.issue || 'No task recorded yet'}` : ''}</h4>
          {d && <div className="units-delivery">
            <p>Run {d.runId.slice(0, 8)} · {binding.local ? 'Local review' : d.pullRequest === null ? 'No pull request recorded' : `Pull request #${d.pullRequest}`}
              {d.merged ? ` · Merged as ${d.merged.slice(0, 12)}` : d.checked ? ` · Merge allowed for ${d.checked.slice(0, 12)}` : ''} · the members' own word, not verified</p>
            {d.checkCommand && <p>Check command <code className="units-whole">{d.checkCommand}</code></p>}
            {d.baseMoved && <p className="units-gap">The base changed. A validator must run the check command again.</p>}
            {d.mergeCheck && <p>Merge check · {d.mergeCheck}</p>}
            <ItemState item={d.item} merged={!!d.merged} checked={!!d.checked || !!d.merged}/>
            <Criteria plan={d.plan}/>
            {inFolder ? !!d.ready?.length && <p>Recorded as built and tested in the folder: {d.ready.length === 1 ? 'once' : `${d.ready.length} times`}</p>
              : binding.local && d.ready?.map(({ branch, head }) => <p key={branch + head}>Tested <code>{branch}</code> · <code>{head}</code></p>)}
            {d.rounds.map(round => <div key={round.round}>
              <p>Round {round.round} · {round.verdict} · {inFolder ? 'the folder as it was' : round.head.slice(0, 12)} · validator {round.validator}</p>
              {round.command && <p>Check command {round.command.passed ? 'passed' : 'failed'} on <code>{round.head}</code> · base <code>{round.command.base}</code></p>}
              <Judged round={round}/>
              {round.findings.map(f => <p key={f.id}>{f.id} · {f.severity} · {f.title} · {f.where}</p>)}
              {round.resolved.length > 0 && <p>Resolved: {round.resolved.join(', ')}</p>}
            </div>)}
            <AfterApproval after={d.afterApproval}/>
            {open.length > 0 && <p className="units-gap">Open: {open.map(([finding, severity]) => `${finding} (${severity}${d.followUps[finding] ? ', filed as ' + d.followUps[finding] : ''})`).join(', ')}</p>}
          </div>}
          <ul className="units-run-members">
            {runs.map(run => <li key={run.session}>
              <Button size="xs" disabled={!run.confirmed || !isLive(run.session)} title={!run.confirmed ? 'This launch was not confirmed' : isLive(run.session) ? 'Show this session in Live' : 'This session has ended and left the list'}
                onClick={() => onOpenSession(run.session)}>{seat(run.member)} · {run.session}</Button>
              {run.inference && <span> · {run.inference.model ?? 'default model'} · {run.inference.effort ?? 'default'} effort</span>}
              {run.head && !inFolder && <code title={run.head}>{run.head.slice(0, 12)}</code>}
              {run.replaces && <span> · Replaces {run.replaces}</span>}
              {run.digest !== status.charter && <span> · Earlier charter</span>}
              {run.closed && <span> · Missing launch closed</span>}
              {!run.confirmed && !run.closed && <span className="units-gap"> · Launch unconfirmed</span>}
            </li>)}
          </ul>
          {past && <p className="units-hint">This run was saved with another base branch, remote, build or CI setting. It is here to read: nothing starts in it.{uncertain.has(runId) && ' Its unconfirmed launch holds the task until you close it under Recovery. While its session is listed, also after it ended, close it in Live or choose Settings → Harnesses → Forget ended sessions first.'}</p>}
          {leadless && <p className="units-gap" role="status">This run has no lead: its launch was closed as missing. {ready
            ? 'To continue its task, use Replace ended lead… under Recovery.'
            : 'Replace ended lead… under Recovery continues its task once nothing blocks.'}</p>}
          {tools.length > 0 && <details className="units-recovery" open={uncertain.has(runId) || leadless}>
            <summary>Recovery</summary>
            <div className="units-recovery-tools">{tools}</div>
          </details>}
        </section>;
      })}
      {hidden > 0 && !all && <Button size="xs" onClick={() => setAll(true)}>All runs of this project ({groups.length})</Button>}
    </>}
  </div>;
}
