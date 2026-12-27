import { Button } from '@lambda-house/ui';
import { FEATURE, useFeature } from '../../utils/features';
import { LastStartSaid, openUnitStart, useLastStart, type WorkSource } from './UnitStart';
import './units.css';

/** The way from an opened Work item, or without one from a Jira issue, to the form that starts a unit (MCR-677, MCR-795), with what its last start came to */
export default function UnitFromItem({ item }: { item?: WorkSource }) {
  const on = useFeature(FEATURE.workUnits);
  const last = useLastStart(item);
  if (!on) return null;
  const closed = item?.status && item.status !== 'open';
  return <div className="units-from-item">
    <LastStartSaid item={item}/>
    {closed ? <p className="units-hint">{item.project}/{item.id} is {item.status}. Reopen it to start a unit on it.</p>
      : <div><Button size="xs" disabled={last?.state === 'starting'} title="A lead, engineers and independent review work on it" onClick={() => openUnitStart(item)}>{item ? 'Start unit…' : 'Start a unit from a Jira issue…'}</Button></div>}
  </div>;
}
