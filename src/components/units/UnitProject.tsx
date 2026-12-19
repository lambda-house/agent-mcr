import { useIncidentState } from '../../utils/incidents';
import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from '@lambda-house/ui';
import { pickDirectory } from '../../utils/tauri';
import { useSessionsView } from '../../sessionsView';

interface Run { confirmed: boolean; closed?: boolean; replaces?: string; runId: string; digest: string; issue: string; member: string; session: string; head: string | null }
interface Finding { id: string; severity: string; title: string; where: string }
interface Round { round: number; validator: string; head: string; verdict: string; findings: Finding[]; resolved: string[] }
/** What a run's members recorded with the `unit` tool: their word, not checked against git or GitHub. */
interface Delivery { ready?: { branch: string; head: string }[]; runId: string; pullRequest: number | null; head: string | null; rounds: Round[]; open: Record<string, string>; followUps: Record<string, string>; checked: string | null; merged: string | null }
interface Status {
  revision: string;
  digest: string;
  charter: string;
  optedIn: boolean;
  approved: boolean;
  blockers: string[];
  limitations: string[];
  runs: Run[];
  delivery?: Delivery[];
}
interface Recovery { digest: string; backup: string }
type Action = 'recover' | 'status' | 'optIn' | 'revoke' | 'approve' | 'start' | 'engineer' | 'validate' | 'replaceLead' | 'replaceValidator' | 'reconcile' | 'closeMissing';

const fields = { project: 'Work project', base: 'Base branch', localBuild: 'Local build', ciEnvironment: 'CI environment' };

/** A saved revision only. The runtime checks the binding again and obtains
 * native confirmation. No optimistic changes to approvals or sessions. */
export default function UnitProject({ revision, busy }: { revision: string; busy: boolean }) {
  const [local, setLocal] = useState(true);
  const [binding, setBinding] = useState({ project: '', repository: '', base: 'main', localBuild: '', ciEnvironment: '' });
  const [issue, setIssue] = useState('');
  const [head, setHead] = useState('');
  const [status, setStatus] = useState<Status>();
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState('');
  const [recovery, setRecovery] = useState<Recovery>();
  const [error, setError] = useIncidentState('units.project.failed', '');
  const ready = status?.optedIn && status.approved && !status.blockers.length;
  const latest = new Map<string, Run>();
  const uncertain = new Set<string>();
  for (const run of status?.runs ?? []) {
    latest.set(run.runId + '/' + run.member, run);
    if (!run.confirmed && !run.closed) uncertain.add(run.runId);
  }
  const update = (patch: Partial<typeof binding>) => {
    setStatus(undefined); setRecovery(undefined); setNotice(''); setError(''); setBinding({ ...binding, ...patch });
  };
  const perform = async (action: Action | 'choose', run?: Run) => {
    if (busy || pending) return;
    setNotice(''); setPending(true); setError('');
    try {
      if (action === 'choose') {
        const repository = await pickDirectory();
        if (repository) update({ repository });
        return;
      }
      const request = { ...binding,
        ...(local ? { local: true, project: '', localBuild: 'local', ciEnvironment: 'none' } : {}),
        revision, action, runId: run?.runId,
        target: ['replaceLead', 'replaceValidator', 'reconcile', 'closeMissing'].includes(action) ? run?.session : undefined,
        digest: action === 'recover' ? recovery?.digest : action === 'status' ? undefined : status?.digest,
        issue: action === 'start' ? issue.trim() : undefined,
        head: action === 'validate' ? head : action === 'replaceValidator' ? run?.head : undefined };
      const next = await invoke<Status | { revision: string; recovery: Recovery } | { revision: string; restored: true }>('unit_runtime', { request });
      if (next.revision !== revision) throw new Error('The saved preset changed. Reopen Units.');
      setStatus(undefined);
      setRecovery(undefined);
      if ('recovery' in next) setRecovery(next.recovery);
      else if ('restored' in next) setNotice('History restored. Check the project and opt in again before approving the charter.');
      else if (action === 'revoke') setNotice('Project opt-in revoked.');
      else setStatus(next);
    } catch (reason) { setStatus(undefined); setError(String(reason)); }
    finally { setPending(false); }
  };
  return <details className="units-skill" open>
    <summary>Project charter and sessions</summary>
    <fieldset className="units-project" disabled={busy || pending}>
      <div role="group" aria-label="Run mode" className="units-actions">
        {[true, false].map(mode => <Button key={String(mode)} variant={local === mode ? 'primary' : undefined}
          aria-pressed={mode === local} onClick={() => {
            if (mode === local) return;
            setLocal(mode); setIssue(''); setHead(''); update({});
          }}>{mode ? 'Local' : 'Work project'}</Button>)}
      </div>
      <p className="units-hint">{local
        ? 'Choose a Git repository and enter your task after approval. Claude works on a local branch and an independent validator reviews the commit. No memory account, remote or publishing rights required.'
        : 'Connect Work memory first. Approving this charter lets the lead push, open a pull request and merge without another prompt.'}</p>
      <Button onClick={() => void perform('choose')}>Choose repository…</Button>
      <code>{binding.repository}</code>
      {Object.entries(fields).filter(([field]) => !local || field === 'base').map(([field, label]) => <label key={field}>{label}
        <input value={binding[field as keyof typeof fields]} onChange={e => update({ [field]: e.target.value })}/>
      </label>)}
      <Button disabled={!binding.repository || !binding.base.trim() || (!local && Object.values(binding).some(v => !v.trim()))} onClick={() => void perform('status')}>Check project</Button>
      {!recovery && (status?.optedIn || error) && <Button onClick={() => void perform('revoke')}>Revoke opt-in…</Button>}
      {notice && <p role="status">{notice}</p>}
      {recovery && <div>
        <p>Project opt-in revoked. Restore the verified backup to keep all runs and review counts. You must opt in and approve again.</p>
        <p>If the local backup is unavailable, place an exact copy of the last saved history in the Agent MCR config folder as <code style={{ overflowWrap: 'anywhere' }}>{recovery.backup}</code>. Keep the original file.</p>
        <Button onClick={() => void perform('recover')}>Restore verified history…</Button>
      </div>}
      {status && <>
        <p>Project charter <code>{status.digest}</code></p>
        <p>{status.optedIn ? 'Project opted in' : 'Opt-in required'} · {status.approved ? 'Charter approved' : 'Approval required'}</p>
        {status.blockers.map(line => <p key={line} className="units-gap">{line}</p>)}
        {status.limitations.map(line => <p key={line}>{line}</p>)}
        {!status.optedIn && <Button onClick={() => void perform('optIn')}>Opt in…</Button>}
        {status.optedIn && !status.approved && <Button disabled={status.blockers.length > 0} onClick={() => void perform('approve')}>Review and approve charter…</Button>}
        {ready && <>
          <label>{local ? 'Local task' : 'Backlog issue'}<input placeholder={local ? 'Describe the change and how to test it' : 'Jira key or Work item'} value={issue} onChange={e => setIssue(e.target.value)}/></label>
          <Button disabled={!issue.trim()} onClick={() => void perform('start')}>Start supervisor…</Button>
          <p className="units-hint">The lead starts its engineers and each review itself. Start engineer and Start validator are for recovery.</p>
          <label>Commit for validation<input value={head} onChange={e => setHead(e.target.value)}/></label>
        </>}
        {(status.delivery ?? []).filter(d => d.pullRequest !== null || d.rounds.length > 0 || (local && d.ready?.length)).map(d => {
          const open = Object.entries(d.open);
          return <div key={d.runId} className="units-delivery">
            <p>Run {d.runId.slice(0, 8)} · {local ? 'Local review' : d.pullRequest === null ? 'No pull request recorded' : `Pull request #${d.pullRequest}`}
              {d.merged ? ` · Merged as ${d.merged.slice(0, 12)}` : d.checked ? ` · Merge allowed for ${d.checked.slice(0, 12)}` : ''} · as the members recorded it</p>
            {local && d.ready?.map(({ branch, head }) => <p key={branch + head}>Tested <code>{branch}</code> · <code>{head}</code></p>)}
            {d.rounds.map(round => <div key={round.round}>
              <p>Round {round.round} · {round.verdict} · {round.head.slice(0, 12)} · validator {round.validator}</p>
              {round.findings.map(f => <p key={f.id}>{f.id} · {f.severity} · {f.title} · {f.where}</p>)}
              {round.resolved.length > 0 && <p>Resolved: {round.resolved.join(', ')}</p>}
            </div>)}
            {open.length > 0 && <p className="units-gap">Open: {open.map(([id, severity]) => `${id} (${severity}${d.followUps[id] ? ', filed as ' + d.followUps[id] : ''})`).join(', ')}</p>}
          </div>;
        })}
        {status.runs.map(run => {
          const available = ready && latest.get(run.runId + '/' + run.member) === run && !uncertain.has(run.runId);
          const current = run.digest === status.charter;
          return <div key={run.session}>
            <Button disabled={!run.confirmed} onClick={() => useSessionsView.getState().openLive(run.session)}>{run.issue} · {run.member} · {run.session}</Button> {run.head}
            {run.replaces && <span> · Replaces {run.replaces}</span>}
            {!current && <span> · Earlier charter</span>}
            {run.closed && <span> · Missing launch closed</span>}
            {!run.confirmed && !run.closed && <>
              <Button onClick={() => void perform('reconcile', run)}>Check unconfirmed launch…</Button>
              <Button onClick={() => void perform('closeMissing', run)}>Close missing launch…</Button>
            </>}
            {available && run.member === 'supervisor' && <>
              <Button onClick={() => void perform('replaceLead', run)}>Replace ended lead…</Button>
              {current && <>
                <Button onClick={() => void perform('engineer', run)}>Start engineer…</Button>
                <Button disabled={!/^[a-f0-9]{40}([a-f0-9]{24})?$/.test(head)} onClick={() => void perform('validate', run)}>Start validator…</Button>
              </>}
            </>}
            {available && run.member === 'validator' &&
              <Button onClick={() => void perform('replaceValidator', run)}>Replace ended validator without verdict…</Button>}
          </div>;
        })}
      </>}
    </fieldset>
    {pending && <p role="status">Waiting for the runtime…</p>}
    {error && <p role="alert" className="units-error">{error}</p>}
  </details>;
}
