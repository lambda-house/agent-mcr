import { useEffect, useState } from 'react';
import { Button } from '@lambda-house/ui';
import { harnessApi } from '../utils/harness';
import { useIncidentState } from '../utils/incidents';
import { filterWords, type DeliveryRecord, type WorkAway } from '../utils/work';

export const workViews = [
  ['Board', ''], ['Changes', 'pull_request'], ['Environments', 'environment'],
  ['Pipelines', 'pipeline'], ['Releases', 'release'],
] as const;

const category = (id: string) => id.split(':', 1)[0];
export const activeView = (scope: string) => category(scope) === 'work_item' ? 'Board'
  : category(scope) === 'commit' ? 'Changes'
  : workViews.find(([, target]) => target === category(scope))?.[0];

const labels: Record<string, string> = {
  work_item: 'Work item', pull_request: 'Pull request', commit: 'Commit', pipeline: 'Pipeline', release: 'Release', environment: 'Environment',
  ci_run: 'CI run', merge_commit: 'Merge commit', running: 'Running commit', sha: 'SHA', at: 'Time', run: 'Run',
};
const label = (name: string) => labels[name] ?? name.charAt(0).toUpperCase() + name.slice(1);
const keyOf = (id: string) => id.slice(id.indexOf(':') + 1);
const pageSize = 8;

interface Props {
  project: string;
  signIn: string;
  scope: string;
  select: (scope: string) => void;
  openItem: (id: string) => void;
  changed: () => void;
  away: Record<WorkAway['state'], string>;
}

function RecordCard({ id, record, select, openItem }: Pick<Props, 'select' | 'openItem'> & { id: string; record: DeliveryRecord }) {
  const { fields, last, related, items } = record;
  const kind = category(id);
  const title = fields.title || fields.subject || fields.name || fields.version || keyOf(id);
  const status = fields.status;
  return <li>
    <div className="hs-work-summary">
      <small>{label(kind)}{title !== keyOf(id) && ' · ' + keyOf(id)}</small>
      {status && <strong className="hs-work-status">{status}</strong>}
    </div>
    <h3>{title}</h3>
    <dl>{Object.entries(fields).filter(([key, value]) => key !== 'status' && value !== title).map(([key, value]) =>
      <div key={key}><dt>{label(key)}</dt><dd>{value}</dd></div>)}</dl>
    <small>{last == null ? 'No entry date recorded' : 'Latest entry · ' + new Date(last).toLocaleString()}</small>
    {kind === 'work_item' && !related.length && <p>No related delivery records found.</p>}
    {(related.length > 0 || items.length > 0) && <div className="hs-work-related">
      {related.map(link => <button key={link} onClick={() => select(link)}>{label(category(link))} · {keyOf(link)}</button>)}
      {items.map(item => <button key={item} onClick={() => openItem(item)}>Board · {item}</button>)}
    </div>}
  </li>;
}

// Indexes contain IDs only. Fetch one page of projections serially and stop
// on navigation. Neither polling the board nor filtering makes another call.
export function Delivery({ project, signIn, scope, select, openItem, changed, away }: Props) {
  const kind = category(scope);
  const single = kind !== scope;
  const [ids, setIds] = useState<string[]>();
  const [records, setRecords] = useState<Map<string, DeliveryRecord>>(new Map());
  const [error, setError] = useIncidentState('work.read.failed', '');
  const [query, setQuery] = useState('');
  const [refresh, setRefresh] = useState(0);
  const [start, setStart] = useState(0);
  useEffect(() => {
    let live = true;
    setError('');
    setIds(undefined);
    setRecords(new Map());
    const read = async (target: string) => {
      const result = await harnessApi.workMemory(project, signIn, target);
      if (!live) return;
      if (result.state === 'changed' || (result.state === 'ok' && (result.signIn !== signIn || result.project !== project))) {
        changed();
        return;
      }
      if (result.state !== 'ok') throw new Error(away[result.state]);
      if (result.scope !== target) throw new Error('Memory returned another record.');
      return result;
    };
    const load = async () => {
      let list = [scope];
      if (!single) {
        const index = await read(scope);
        if (!index || !live) return;
        if (!('ids' in index)) throw new Error('Missing delivery list.');
        list = index.ids;
      }
      setIds(list);
      for (const id of list.slice(start, start + pageSize)) {
        const result = await read(id);
        if (!result || !live) return;
        if (!('record' in result)) throw new Error('Missing delivery record.');
        setRecords(prev => new Map(prev).set(id, result.record));
      }
    };
    void load().catch(e => {
      if (live) { setRecords(new Map()); setError(e instanceof Error ? e.message : String(e)); }
    });
    return () => { live = false; };
  }, [scope, project, signIn, refresh, start, single, changed, away, setError]);

  const words = filterWords(query);
  const matches = [...records].filter(([id, r]) => {
    const text = [id, ...Object.values(r.fields), ...r.related, ...r.items].join(' ').toLowerCase();
    return words.every(w => text.includes(w));
  });
  const total = ids?.length ?? 0;
  const end = Math.min(start + pageSize, total);
  const loading = !ids || records.size < end - start;
  return <>
    <p className="hs-board-help">{kind === 'work_item' ? 'Related records' : 'Across projects in connected memory'}. Dates refer to the latest recorded entry. State may have changed since then.</p>
    <div className="hs-work-actions">
      {activeView(scope) === 'Changes' && ['pull_request', 'commit'].map(c =>
        <Button key={c} size="xs" aria-pressed={c === kind} variant={c === kind ? 'secondary' : 'ghost'} onClick={() => select(c)}>{label(c)}s</Button>)}
      {kind === 'work_item' && <Button size="xs" onClick={() => select('')}>Back to board</Button>}
      {single && kind !== 'work_item' && <Button size="xs" onClick={() => select(kind)}>All {label(kind).toLowerCase()}s</Button>}
      <Button size="xs" onClick={() => { setStart(0); setRefresh(n => n + 1); }}>Refresh</Button>
    </div>
    {!single && total > 0 && <div className="hs-work-filter">
      <input type="search" aria-label="Filter records" placeholder="Filter this page" maxLength={200} value={query} onChange={e => setQuery(e.target.value)}/>
      <small role="status">{start + 1}–{end} of {total}{total === 500 && '+'}</small>
    </div>}
    {error ? <div className="hs-error" role="alert">{error}</div> : <>
      {loading && <p className="hs-board-help" role="status">Reading {label(kind).toLowerCase()} records…</p>}
      {!loading && !matches.length && <p className="hs-empty">{total ? 'No matching records on this page.'
        : kind === 'pipeline' ? 'Memory has no pipeline records. Changes and releases may list run IDs without pipeline status.'
        : 'No ' + label(kind).toLowerCase() + ' records in memory.'}</p>}
      <ul className={'hs-work-records hs-work-' + kind}>{matches.map(([id, record]) =>
        <RecordCard key={id} id={id} record={record} select={select} openItem={openItem}/>)}</ul>
    </>}
    {total > pageSize && <div className="hs-work-actions">
      <Button size="xs" disabled={!start} onClick={() => setStart(start - pageSize)}>Previous</Button>
      <Button size="xs" disabled={end >= total} onClick={() => setStart(end)}>Next</Button>
    </div>}
  </>;
}
