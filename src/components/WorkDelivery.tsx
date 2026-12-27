import { useCallback, useEffect, useRef, useState } from 'react';
import { Button } from '@lambda-house/ui';
import { harnessApi } from '../utils/harness';
import { incident, useIncidentState } from '../utils/incidents';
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
const text = (e: unknown) => e instanceof Error ? e.message : String(e);

interface Props {
  project: string;
  signIn: string;
  scope: string;
  select: (scope: string) => void;
  openItem: (id: string) => void;
  changed: () => void;
  away: Record<WorkAway['state'], string>;
}

/** What a read of one record came to: nothing recorded is an answer, not a failure */
type Read = { record: DeliveryRecord | null } | { error: string };

// An end is a day in UTC as memory writes it: another time zone would show the day before
const day = (at: number) => new Date(at).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' });
/** The status as recorded and, beside it, the end memory recorded. Neither changes the other */
function stateText({ fields, ended, endedPartly }: DeliveryRecord): string {
  if (ended == null) return fields.status ?? '';
  const end = (ended > Date.now() ? 'ends ' : 'ended ') + day(ended);
  if (endedPartly) return (fields.status ? fields.status + ', ' : '') + 'one entry ' + end;
  return fields.status ? fields.status + ', ' + end : 'State ' + end;
}

/** A record without its fields: one memory does not have, or could not give */
function BareCard({ id, read }: { id: string; read: Read }) {
  return <li>
    <div className="hs-work-summary"><small>{label(category(id))}</small></div>
    <h3>{keyOf(id)}</h3>
    {'error' in read ? <div className="hs-error" role="alert">{read.error}</div>
      : <p>{category(id) === 'work_item' ? 'No related delivery records found.' : 'Not recorded in memory.'}</p>}
  </li>;
}

function RecordCard({ id, record, select, openItem }: Pick<Props, 'select' | 'openItem'> & { id: string; record: DeliveryRecord }) {
  const { fields, last, related, items, more } = record;
  const kind = category(id);
  const title = fields.title || fields.subject || fields.name || fields.version || keyOf(id);
  const status = stateText(record);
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
    {more && <p className="hs-work-meta">Memory has more entries or links for this record than are shown here.</p>}
  </li>;
}

// Indexes contain IDs only. Fetch one page of projections serially and stop
// on navigation. Neither polling the board nor filtering makes another call.
// The index is read once and again on Refresh: paging keeps it, and with it
// the filter, the pager and the focus on them.
export function Delivery({ project, signIn, scope, select, openItem, changed, away }: Props) {
  const kind = category(scope);
  const single = kind !== scope;
  const [ids, setIds] = useState<string[]>();
  const [records, setRecords] = useState<Map<string, Read>>(new Map());
  const [error, setError] = useIncidentState('work.read.failed', '');
  const [query, setQuery] = useState('');
  const [refresh, setRefresh] = useState(0);
  const [start, setStart] = useState(0);
  const read = useCallback(async (target: string, live: () => boolean) => {
    const result = await harnessApi.workMemory(project, signIn, target);
    if (!live()) return;
    if (result.state === 'changed' || (result.state === 'ok' && (result.signIn !== signIn || result.project !== project))) {
      changed();
      return;
    }
    // Memory went away: nothing it said before stays on screen
    if (result.state !== 'ok') { setIds(undefined); setRecords(new Map()); setError(away[result.state]); return; }
    if (result.scope !== target) throw new Error('Memory returned another record.');
    return result;
  }, [project, signIn, changed, away, setError]);

  const stopPage = useRef(() => {});
  useEffect(() => {
    let live = true;
    // The service answers one read at a time: the page's own would hold up the index
    stopPage.current();
    setError('');
    const load = async () => {
      let list = [scope];
      if (!single) {
        const index = await read(scope, () => live);
        if (!index) return;
        if (!('ids' in index)) throw new Error('Missing delivery list.');
        list = index.ids;
      }
      setIds(list);
      // The list may be shorter than when this page was opened
      setStart(at => Math.min(at, Math.floor(Math.max(0, list.length - 1) / pageSize) * pageSize));
    };
    void load().catch(e => { if (live) { setIds(undefined); setRecords(new Map()); setError(text(e)); } });
    return () => { live = false; };
  }, [scope, single, refresh, read, setError]);

  useEffect(() => {
    let live = true;
    stopPage.current = () => { live = false; };
    setRecords(new Map());
    const load = async () => {
      let failed = 0;
      for (const id of ids?.slice(start, start + pageSize) ?? []) {
        let got: Read;
        try {
          const result = await read(id, () => live);
          if (!result) return;
          if (!('record' in result)) throw new Error('Missing delivery record.');
          got = { record: result.record };
          failed = 0;
        } catch (e) {
          if (!live) return;
          got = { error: incident('work.read.failed', text(e)) };
          failed++;
        }
        setRecords(prev => new Map(prev).set(id, got));
        // One record memory can't give says so in its place. Two in a row: memory itself fails, don't wait for each
        if (failed === 2) { setError('Two records in a row could not be read. The rest of this page was not read.'); return; }
      }
    };
    void load();
    return () => { live = false; };
  }, [ids, start, read, setError]);

  // The button that turned the page keeps the focus; at either end it is off, and the other one takes it
  const pager = useRef<HTMLDivElement>(null);
  const pressed = useRef<HTMLButtonElement | null>(null);
  const turn = (button: HTMLButtonElement, to: number) => { pressed.current = button; setError(''); setStart(to); };
  useEffect(() => {
    const button = pressed.current;
    pressed.current = null;
    if (button) (button.disabled ? pager.current?.querySelector<HTMLButtonElement>('button:not(:disabled)') : button)?.focus();
  }, [start]);

  const words = filterWords(query);
  const matches = [...records].filter(([id, r]) => {
    // One that could not be read may be the one looked for: it stays
    if ('error' in r) return true;
    const shown = [id, ...r.record ? [...Object.values(r.record.fields), ...r.record.related, ...r.record.items] : []].join(' ').toLowerCase();
    return words.every(w => shown.includes(w));
  });
  const total = ids?.length ?? 0;
  const end = Math.min(start + pageSize, total);
  const loading = !error && (!ids || records.size < end - start);
  return <>
    <p className="hs-board-help">{kind === 'work_item' ? 'Related records' : 'Across projects in connected memory'}. Dates refer to the latest recorded entry. State may have changed since then.</p>
    <div className="hs-work-actions">
      {activeView(scope) === 'Changes' && ['pull_request', 'commit'].map(c =>
        <Button key={c} size="xs" aria-pressed={c === kind} variant={c === kind ? 'secondary' : 'ghost'} onClick={() => select(c)}>{label(c)}s</Button>)}
      {kind === 'work_item' && <Button size="xs" onClick={() => select('')}>Back to board</Button>}
      {single && kind !== 'work_item' && <Button size="xs" onClick={() => select(kind)}>All {label(kind).toLowerCase()}s</Button>}
      <Button size="xs" onClick={() => setRefresh(n => n + 1)}>Refresh</Button>
    </div>
    {!single && total > 0 && <div className="hs-work-filter">
      <input type="search" aria-label="Filter records" placeholder="Filter this page" maxLength={200} value={query} onChange={e => setQuery(e.target.value)}/>
      <small role="status">{start + 1}–{end} of {total}{total === 500 && '+'}</small>
    </div>}
    {error && <div className="hs-error" role="alert">{error}</div>}
    {ids || !error ? <>
      {loading && <p className="hs-board-help" role="status">Reading {label(kind).toLowerCase()} records…</p>}
      {!loading && !error && !matches.length && <p className="hs-empty">{total ? 'No matching records on this page.'
        : kind === 'pipeline' ? 'Memory has no pipeline records. Changes and releases may list run IDs without pipeline status.'
        : 'No ' + label(kind).toLowerCase() + ' records in memory.'}</p>}
      <ul className={'hs-work-records hs-work-' + kind}>{matches.map(([id, r]) => 'record' in r && r.record
        ? <RecordCard key={id} id={id} record={r.record} select={select} openItem={openItem}/>
        : <BareCard key={id} id={id} read={r}/>)}</ul>
    </> : null}
    {total > pageSize && <div className="hs-work-actions" ref={pager}>
      <Button size="xs" disabled={!start} onClick={e => turn(e.currentTarget, start - pageSize)}>Previous</Button>
      <Button size="xs" disabled={end >= total} onClick={e => turn(e.currentTarget, end)}>Next</Button>
    </div>}
  </>;
}
