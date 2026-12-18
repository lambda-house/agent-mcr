import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from '@lambda-house/ui';
import { pickDirectory } from '../../utils/tauri';
import { useSessionsView } from '../../sessionsView';

interface Run { runId: string; digest: string; issue: string; member: string; session: string; head: string | null }
interface Status {
  revision: string;
  digest: string;
  optedIn: boolean;
  approved: boolean;
  blockers: string[];
  limitations: string[];
  runs: Run[];
}
type Action = 'status' | 'optIn' | 'revoke' | 'approve' | 'start' | 'engineer' | 'validate';

const fields = { project: 'Work project', base: 'Base branch', localBuild: 'Local build', ciEnvironment: 'CI environment' };

/** A saved revision only. The runtime checks the binding again and obtains
 * native confirmation. No optimistic changes to approvals or sessions. */
export default function UnitProject({ revision, busy }: { revision: string; busy: boolean }) {
  const [binding, setBinding] = useState({ project: '', repository: '', base: '', localBuild: '', ciEnvironment: '' });
  const [issue, setIssue] = useState('');
  const [head, setHead] = useState('');
  const [status, setStatus] = useState<Status>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const ready = status?.optedIn && status.approved && !status.blockers.length;
  const update = (patch: Partial<typeof binding>) => {
    setStatus(undefined); setError(''); setBinding({ ...binding, ...patch });
  };
  const perform = async (action: Action | 'choose', runId?: string) => {
    if (busy || pending) return;
    setPending(true); setError('');
    try {
      if (action === 'choose') {
        const repository = await pickDirectory();
        if (repository) update({ repository });
        return;
      }
      const request = { ...binding, revision, action, runId,
        digest: action === 'status' ? undefined : status?.digest,
        issue: action === 'start' ? issue : undefined,
        head: action === 'validate' ? head : undefined };
      const next = await invoke<Status>('unit_runtime', { request });
      if (next.revision !== revision) throw new Error('The saved preset changed. Reopen Units.');
      setStatus(next);
    } catch (reason) { setStatus(undefined); setError(String(reason)); }
    finally { setPending(false); }
  };
  return <details className="units-skill">
    <summary>Project charter and sessions</summary>
    <p className="units-hint">Check the saved preset for one repository. Starting a session does not delegate delivery.</p>
    <fieldset className="units-project" disabled={busy || pending}>
      <Button onClick={() => void perform('choose')}>Choose repository…</Button>
      <code>{binding.repository}</code>
      {Object.entries(fields).map(([field, label]) => <label key={field}>{label}
        <input value={binding[field as keyof typeof fields]} onChange={e => update({ [field]: e.target.value })}/>
      </label>)}
      <Button disabled={Object.values(binding).some(v => !v.trim())} onClick={() => void perform('status')}>Check project</Button>
      {status && <>
        <p>Project charter <code>{status.digest}</code></p>
        <p>{status.optedIn ? 'Project opted in' : 'Opt-in required'} · {status.approved ? 'Charter approved' : 'Approval required'}</p>
        {status.blockers.map(line => <p key={line} className="units-gap">{line}</p>)}
        {status.limitations.map(line => <p key={line}>{line}</p>)}
        {status.optedIn
          ? <Button onClick={() => void perform('revoke')}>Revoke opt-in…</Button>
          : <Button onClick={() => void perform('optIn')}>Opt in…</Button>}
        {status.optedIn && !status.approved && <Button disabled={status.blockers.length > 0} onClick={() => void perform('approve')}>Review and approve charter…</Button>}
        {ready && <>
          <label>Backlog issue<input value={issue} onChange={e => setIssue(e.target.value)}/></label>
          <Button disabled={!issue.trim()} onClick={() => void perform('start')}>Start supervisor…</Button>
          <label>Commit for validation<input value={head} onChange={e => setHead(e.target.value)}/></label>
        </>}
        {status.runs.map(run => <div key={run.session}>
          <Button onClick={() => useSessionsView.getState().openLive(run.session)}>{run.issue} · {run.member} · {run.session}</Button> {run.head}
          {run.digest !== status.digest && <span> · Earlier charter</span>}
          {ready && run.digest === status.digest && run.member === 'supervisor' && <>
            <Button onClick={() => void perform('engineer', run.runId)}>Start engineer…</Button>
            <Button disabled={!/^[a-f0-9]{40}([a-f0-9]{24})?$/.test(head)} onClick={() => void perform('validate', run.runId)}>Start validator…</Button>
          </>}
        </div>)}
      </>}
    </fieldset>
    {pending && <p role="status">Waiting for the runtime…</p>}
    {error && <p role="alert" className="units-error">{error}</p>}
  </details>;
}
