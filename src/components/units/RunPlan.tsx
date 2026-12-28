// What a run has to meet, how its validators answered and whether its item still says the same (MCR-796). All of it is
// what the members, or the operator at the start, wrote: shown as text, and never as checked by Agent MCR.
import type { CriteriaVersion, Delivery, Round, RunItem, RunPlan } from './runtime';

const RESULTS = { met: 'met', 'not-met': 'not met', 'not-checked': 'not checked' } as const;
const whose = (v: CriteriaVersion) => v.by ? `recorded by lead ${v.by}` : 'approved by you with the start';

function Lines({ version }: { version: CriteriaVersion }) {
  return <ol className="units-criteria">{version.criteria.map((text, n) => <li key={n}>{text}</li>)}</ol>;
}

export function Criteria({ plan }: { plan?: RunPlan | null }) {
  const now = plan?.versions[plan.versions.length - 1];
  if (!plan) return null;
  const earlier = plan.versions.slice(0, -1).reverse();
  // The operator approved these, and the lead may correct them: they see that it did, and why
  const corrected = now?.by && !plan.versions[0].by;
  return <>
    {plan.scopeIn.length > 0 && <p>In scope: {plan.scopeIn.join(' · ')}</p>}
    {plan.scopeOut.length > 0 && <p>Out of scope: {plan.scopeOut.join(' · ')}</p>}
    {corrected && <p className="units-gap">The lead corrected the criteria you approved. Reason: {now.reason}</p>}
    {now ? <>
      <p>Criteria, version {now.version}, {whose(now)}{now.reason && !corrected ? `. Reason: ${now.reason}` : ''}</p>
      <Lines version={now}/>
    </> : <p>No criteria yet: the lead records them first.</p>}
    {earlier.map(v => <details key={v.version} className="units-full-charter">
      <summary>Version {v.version}, {whose(v)}</summary>
      {v.reason && <p>Reason: {v.reason}</p>}
      <Lines version={v}/>
    </details>)}
  </>;
}

export function ItemState({ item, checked, merged }: { item?: RunItem | null; checked: boolean; merged: boolean }) {
  if (!item) return null;
  if (!item.read) return <p className="units-hint">Agent MCR does not read Jira: a change to the issue after the start is not noticed.</p>;
  return <>
    {item.unread && <p className="units-gap">The work item changed, and the lead has not recorded that it read the new text.{merged ? '' : ' The merge check refuses until it does.'}{item.unread.elsewhere && ' Memory is signed in differently than at the start of this run, so it can be another item.'}</p>}
    {!item.unread && item.changes > 0 && <p>The work item changed during the run. Its text as last seen is one the lead has read.</p>}
    {checked && item.unchecked && <p className="units-gap">Work item not checked at the merge check: {item.unchecked}.</p>}
    {item.notLooked && !merged && <p className="units-gap">Work item not looked at now, so a change since the last look is not shown: {item.notLooked}.</p>}
  </>;
}

export function Judged({ round }: { round: Round }) {
  const { plan, results = [], omits = [] } = round;
  return <>
    {!!plan && <p>Criteria, version {plan}: {results.map(r => `${r.n} ${RESULTS[r.result] ?? r.result}`).join(', ')}</p>}
    {omits.length > 0 && <p>Left out by the criteria: {omits.join(' · ')}</p>}
  </>;
}

/** Said outright, so that nobody has to compare times */
export function AfterApproval({ after }: { after?: Delivery['afterApproval'] }) {
  return <>
    {after?.item && <p className="units-gap">The work item changed after the latest approval.</p>}
    {after?.criteria && <p className="units-gap">The criteria were corrected after the latest approval: it does not cover them.</p>}
  </>;
}
