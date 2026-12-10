import { useEffect, useMemo, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { create } from 'zustand';
import { Pane, usePane, useSurfaceShown } from '@lambda-house/workbench';
import { Button, keepSame } from '@lambda-house/ui';
import { formatUntil, harnessApi } from '../utils/harness';
import { isTauri, openExternal } from '../utils/tauri';
import { formatAge } from '../utils/agent';
import { sharedPoll } from '../utils/sharedPoll';
import { FEATURE, useFeature } from '../utils/features';
import { WORK_GROUPS, jiraKey, jiraLabel, jiraUrl, keepProject, keptProject, projectNameOk, waitsFor, workGroups, type WorkAway, type WorkItem, type WorkLine, type WorkProject } from '../utils/work';
import { FeatureGate } from './FeaturesSettings';
import '../styles/harness.css';
import '../styles/work.css';

// Work (MCR-426): one work-graph project of teob memory, read only, in Live
// beside Reports and Bulletin. The service reads it with its own sign-in and
// keeps each answer 30 s (`work.rs`); the pane reads it every 30 s while it is
// on screen. What memory returns is data: plain text, no action on it. The one
// link is a row's Jira issue: `jiraUrl` builds it from the fixed site and a key
// that passes `JIRA_KEY` (owner's decision on the review of PR #95: "keep both"),
// and the click opens it with `openExternal` (http, https and mailto only).

const err = (e: unknown) => e instanceof Error ? e.message : String(e);
const READ_EVERY_MS = 30_000;

interface WorkFeed {
  project: string;
  answer: WorkProject | WorkAway | null;
  error: string;
}

export const useWork = create<WorkFeed>(() => ({ project: keptProject(), answer: null, error: '' }));

/** Read the project the pane shows; only the newest read changes what is shown */
let asked = 0;
export async function refreshWork(): Promise<void> {
  const project = useWork.getState().project;
  const mine = ++asked;
  try {
    const answer = await harnessApi.work(project);
    if (mine !== asked) return;
    useWork.setState(held => ({ answer: keepSame(held.answer, answer), error: '' }));
  } catch (e) {
    // What was shown is not shown under a failed read: it may be another sign-in's
    if (mine === asked) useWork.setState({ answer: null, error: err(e) });
  }
}

const useWorkPoll = sharedPoll(refreshWork, READ_EVERY_MS);

/** Show another project: kept for this viewer, read at once */
export function showProject(name: string): void {
  keepProject(name);
  useWork.setState({ project: name, answer: null, error: '' });
  void refreshWork();
}

const AWAY: Record<WorkAway['state'], string> = {
  off: 'Memory is turned off. Turn it on in Settings, Memory for agents, to see its work graph here.',
  not_connected: 'Memory is not connected. Connect it in Settings, Memory, to see its work graph here.',
  signed_out: 'Memory’s sign-in is no longer valid. Sign in again in Settings, Memory.',
};

/** The row's Jira issue: a link only for a strict key on the fixed site; another `jira:` label as text */
function JiraLink({ labels }: { labels: string[] }) {
  const key = jiraKey(labels);
  const href = jiraUrl(labels);
  if (!key || !href) {
    const label = jiraLabel(labels);
    return label ? <span className="hs-work-jira-text" title="Not a Jira key this pane links">{label}</span> : null;
  }
  return <a className="hs-work-jira" href={href} title={`Open ${key} in Jira`} onClick={e => { e.preventDefault(); void openExternal(href).catch(() => {}); }}>{key}</a>;
}

/** What an opened row shows: memory's `work_show`, as text */
function Opened({ project, id, signIn }: { project: string; id: string; signIn?: string }) {
  const [shown, setShown] = useState<WorkItem | WorkAway | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    let live = true;
    harnessApi.workItem(project, id, signIn ?? '').then(r => {
      if (!live) return;
      // Read, or asked, under another sign-in than the rows around it: none of it is
      // shown, the rows (and this opened row with them) go, and they are read again
      if (r.state === 'changed' || (r.state === 'ok' && r.signIn !== signIn)) {
        useWork.setState({ answer: null, error: '' });
        void refreshWork();
        return;
      }
      setShown(r);
    }).catch(e => { if (live) setError(err(e)); });
    return () => { live = false; };
  }, [project, id, signIn]);
  if (error) return <div className="hs-error" role="alert">{error}</div>;
  if (!shown) return <p className="hs-empty">Reading {id}…</p>;
  if (shown.state !== 'ok') return <p className="hs-empty">{AWAY[shown.state]}</p>;
  const { item, claim, waitingFor, links, comments, commentsEarlier } = shown;
  return <div className="hs-work-opened" aria-label={`${id} as memory holds it`}>
    {claim?.holder && <p className="hs-work-meta">Held by {claim.holder}{claim.until ? `, claim ends ${formatUntil(claim.until)}` : ''}</p>}
    {!!waitingFor.length && <p className="hs-work-meta">Waits for {waitingFor.join(', ')}</p>}
    {item.body && <p className="hs-board-text">{item.body}</p>}
    {!!links.length && <p className="hs-work-meta">{links.map(l => `${l.from} ${l.kind} ${l.to}`).join(' · ')}</p>}
    {!!comments.length && <ul className="hs-work-comments" aria-label="Comments">
      {commentsEarlier > 0 && <li className="hs-work-meta">{commentsEarlier} earlier comments not shown</li>}
      {comments.map((c, n) => <li key={n}>
        <small>{c.by ?? 'someone'}{c.at ? ` · ${formatAge(c.at)}` : ''}</small>
        <p className="hs-board-text">{c.text}</p>
      </li>)}
    </ul>}
  </div>;
}

function Row({ line, group, project, signIn, open, onToggle }: { line: WorkLine; group: string; project: string; signIn?: string; open: boolean; onToggle: () => void }) {
  const { row, why } = line;
  const age = group === 'closed' ? (row.closed ? `closed ${formatAge(row.closed)}` : 'closed') : (row.created ? `created ${formatAge(row.created)}` : '');
  const detail = group === 'inWork' && why?.claim
    ? `held by ${why.claim.holder}${why.claim.until ? `, claim ends ${formatUntil(why.claim.until)}` : ''}${why.waitingFor.length || why.gates.length ? ` · ${waitsFor(why)}` : ''}`
    : group === 'held' && why ? waitsFor(why)
    : group === 'closed' && row.outcome ? row.outcome : '';
  return <li className={open ? 'open' : undefined}>
    <div className="hs-work-row">
      <button type="button" className="hs-work-toggle" aria-expanded={open} title={open ? 'Close' : 'Show its text, comments and links'} onClick={onToggle}>
        {open ? <ChevronDown size={12}/> : <ChevronRight size={12}/>}
        <span className="hs-item-text">
          <strong><span className="hs-work-id">{row.id}</span> {row.title}</strong>
          {detail && <span className="hs-work-why">{detail}</span>}
          <small>{[row.kind, row.priority != null ? `P${row.priority}` : '', age].filter(Boolean).join(' · ')}</small>
        </span>
      </button>
      <JiraLink labels={row.labels}/>
    </div>
    {open && <Opened project={project} id={row.id} signIn={signIn}/>}
  </li>;
}

function Project({ answer }: { answer: WorkProject }) {
  const groups = useMemo(() => workGroups(answer), [answer]);
  const [open, setOpen] = useState<Set<string>>(new Set());
  const toggle = (id: string) => setOpen(o => { const next = new Set(o); if (!next.delete(id)) next.add(id); return next; });
  const shown = WORK_GROUPS.filter(g => groups[g.key].length);
  return <>
    {!shown.length && <p className="hs-empty">{answer.closedEarlier
      ? `Project ${answer.project} has no open items and none closed in the last 7 days.`
      : `Project ${answer.project} of ${answer.memory} has no items. Memory has no list of its projects yet, so check the name.`}</p>}
    {shown.map(g => <div key={g.key} className="hs-board-group" role="group" aria-label={g.title}>
      <h3 className="hs-board-group-head"><strong>{g.title}</strong><small>{groups[g.key].length}</small></h3>
      <ul>{groups[g.key].map(line => <Row key={line.row.id} line={line} group={g.key} project={answer.project} signIn={answer.signIn} open={open.has(line.row.id)} onToggle={() => toggle(line.row.id)}/>)}</ul>
    </div>)}
    {(answer.omitted > 0 || answer.closedEarlier > 0) && <p className="hs-board-help">
      {answer.omitted > 0 ? `${answer.omitted} more items matched than were read. ` : ''}
      {answer.closedEarlier > 0 ? `${answer.closedEarlier} items closed earlier are not shown.` : ''}
    </p>}
  </>;
}

/** The Work pane: the project, typed and kept; its items by group */
export function WorkPanel() {
  const memoryOn = useFeature(FEATURE.memory);
  const pane = usePane();
  const shown = useSurfaceShown() && (pane?.visible ?? true);
  useEffect(() => { if (!isTauri()) useWork.setState({ error: 'Open the desktop app to see the work graph.' }); }, []);
  useWorkPoll(memoryOn && shown && isTauri());
  const { project, answer, error } = useWork();
  const [draft, setDraft] = useState(project);
  const [typo, setTypo] = useState('');
  useEffect(() => setDraft(project), [project]);
  const show = () => {
    const name = draft.trim();
    if (!projectNameOk(name)) { setTypo('A project’s name has lower-case letters, digits and . _ - only, at most 40'); return; }
    setTypo('');
    if (name === project) void refreshWork(); else showProject(name);
  };

  return <Pane as="section" className="hs-board hs-work" aria-label="Work" title="Work">
    <div className="hs-panel-body">
      {!memoryOn ? <FeatureGate id={FEATURE.memory}>{null}</FeatureGate> : <>
        <header className="hs-board-head">
          <small>A work-graph project of memory {answer?.memory ?? 'mcr-agents'}, read only{answer?.state === 'ok' ? `, read ${formatAge(answer.readAt)}` : ''}</small>
        </header>
        <form className="hs-work-project" aria-label="Project" onSubmit={e => { e.preventDefault(); show(); }}>
          <input value={draft} maxLength={64} spellCheck={false} aria-label="Project name" placeholder="main" onChange={e => setDraft(e.target.value)}/>
          <Button type="submit" size="xs" variant="primary" disabled={!draft.trim()}>Show</Button>
        </form>
        {typo && <div className="hs-error" role="alert">{typo}</div>}
        {error && <div className="hs-error" role="alert">{error}</div>}
        {/* Keyed by its sign-in: rows opened under another sign-in close */}
        {answer?.state === 'ok' ? <Project key={answer.signIn ?? ''} answer={answer}/>
          : answer ? <p className="hs-empty">{AWAY[answer.state]}</p>
          : !error && <p className="hs-empty">Reading {project}…</p>}
      </>}
    </div>
  </Pane>;
}
