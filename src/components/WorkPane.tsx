import { incident, useIncidentState } from '../utils/incidents';
import { createContext, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { create } from 'zustand';
import { Pane, usePane, useSurfaceShown } from '@lambda-house/workbench';
import { Button, keepSame } from '@lambda-house/ui';
import { formatUntil, harnessApi } from '../utils/harness';
import { useReferenceRules } from '../utils/referenceLinks';
import { isTauri } from '../utils/tauri';
import { formatAge } from '../utils/agent';
import { sharedPoll } from '../utils/sharedPoll';
import { FEATURE, featureOn, useFeature, useFeatures } from '../utils/features';
import { IN_PROGRESS_LABEL, WORK_GROUPS, boundText, filterWords, forgetDropped, inProgressInJira, jiraKey, jiraLabel, jiraUrl, keepChoice, keepDropped, keptChoice, matchesFilter, offeredProject, projectNameOk, waitsFor, workGroups, type WorkAway, type WorkBound, type WorkItem, type WorkLine, type WorkProject, type WorkRow } from '../utils/work';
import { Delivery, workViews, activeView } from './WorkDelivery';
import { FeatureGate } from './FeaturesSettings';
import { ReferenceLink } from './RowReferences';
import UnitFromItem from './units/UnitFromItem';
import { UnitStartHost } from './units/UnitStart';
import { DraftRows } from './units/UnitDrafts';
import '../styles/harness.css';
import '../styles/work.css';

// Work (MCR-426): one work-graph project of teob memory, read only, in Live
// beside Reports and Bulletin. The service reads it with its own sign-in and
// keeps each answer 30 s (`work.rs`); the pane reads it every 30 s while it is
// on screen. What memory returns is data: plain text. An opened item can start
// a unit that works on it, and so can a Jira issue, also with memory off
// (`UnitFromItem`, MCR-677, MCR-795). An opened item can also ask for its related
// delivery records (`WorkDelivery.tsx`, MCR-798: four more views, read when the
// person selects one, and their links inside the pane). The one link out of the
// pane is a row's Jira issue (owner's decision on the review of PR #95: "keep
// both"): `jiraUrl` builds it from a key that passes `JIRA_KEY` and the site
// Settings → Links names for it (MCR-25). It is the Board's `ReferenceLink`: the
// click goes through `webTarget` and `openExternal` (http, https, mailto only).
//
// One sign-in for everything the pane shows (review 19220 P2, rounds 8 and
// 9). The pane holds a sign-in (`chosenUnder`): the one its project was bound
// to, kept across failed and pending reads, or, with none held, the one the
// service names (`workSignIn`, which asks memory nothing), looked up before a
// typed name can be submitted. A typed name is bound to the sign-in held at
// the submit, never to one looked up after it; one that changed since is the
// service's to refuse. Every read names it, and the service refuses a read
// under another sign-in, or under none, as `changed`, asking memory nothing.
// At a change, seen by a read or by an opened row, the choice, the rows and
// the opened row go, the pane looks up the sign-in there is now, and no
// project is read until one is chosen again. The service keeps answers per
// sign-in (`work.rs`). After a restart of the service the name of the dropped
// project is offered in the box (`offeredProject`, MCR-777): text the person
// may submit, not a choice, so nothing reads it before Show.
//
// MCR-427: `bound` names this app's sessions behind an item (the last work
// call one of them made, the sessions whose refs name it). This answer is the
// one door what the service observed leaves by: it joins only records of the
// sign-in the rows were read under, and a read across a change of sign-in is
// `changed` with no rows, which drops the project as above. Shown as text,
// never as a link.

const err = (e: unknown) => e instanceof Error ? e.message : String(e);
const READ_EVERY_MS = 30_000;

interface WorkFeed {
  /** None: dropped at a change of sign-in, until one is chosen */
  project: string | null;
  /** The sign-in the project is bound to, or with none chosen the one a next choice is bound to; unset until it is looked up */
  chosenUnder?: string;
  /** The project was dropped: read under another sign-in, which a restart of the service makes too (MCR-466) */
  dropped: boolean;
  /** The dropped project's name, offered in the box after a restart of the service (MCR-777) */
  offered?: string;
  answer: WorkProject | WorkAway | null;
  error: string;
}

/** What the pane starts with: the choice kept for this viewer */
export function initialWork(): WorkFeed {
  const { project, signIn } = keptChoice();
  return { project, chosenUnder: signIn, dropped: project === null, answer: null, error: '' };
}

export const useWork = create<WorkFeed>(initialWork);

/**
 * The sign-in the service names now, held for `project` (kept with it) or,
 * with none chosen, for the next choice; none when memory cannot be asked
 * (its state is shown) or a newer read came. Only when the pane holds none
 */
async function lookUp(project: string | null, mine: number): Promise<string | undefined> {
  const now = await harnessApi.workSignIn();
  if (mine !== asked) return undefined;
  if (now.state !== 'ok') { useWork.setState({ answer: now, error: '' }); return undefined; }
  if (project) keepChoice({ project, signIn: now.signIn });
  useWork.setState(held => ({ chosenUnder: now.signIn, offered: project ? undefined : offeredProject(now.signIn), answer: held.answer?.state === 'ok' ? held.answer : null, error: '' }));
  return now.signIn;
}

/** Read the project the pane shows, under the sign-in it is bound to; only the newest read changes what is shown */
let asked = 0;
export async function refreshWork(): Promise<void> {
  const { project, chosenUnder } = useWork.getState();
  // None chosen, and the sign-in for the next choice held: nothing is asked
  if (!project && chosenUnder) return;
  const mine = ++asked;
  try {
    // Unbound with a project is only the default before its first look (`keptChoice`): no one's choice
    const under = chosenUnder ?? await lookUp(project, mine);
    if (!under || !project) return;
    // A flag went off during the look-up, also with the pane closed: memory is not read
    const { status } = useFeatures.getState();
    if (!featureOn(status, FEATURE.memory) || !featureOn(status, FEATURE.work)) return;
    const answer = await harnessApi.work(project, under);
    if (mine !== asked) return;
    if (answer.state === 'changed' || (answer.state === 'ok' && answer.signIn !== under)) { dropProject(); return; }
    useWork.setState(held => ({ answer: keepSame(held.answer, answer), error: '' }));
  } catch (e) {
    // What was shown is not shown under a failed read: it may be another sign-in's. The sign-in the pane holds stays
    if (mine === asked) useWork.setState({ answer: null, error: incident('work.refresh.failed', err(e)) });
  }
}

const useWorkPoll = sharedPoll(refreshWork, READ_EVERY_MS);

/** A feature the pane needs went off: a read on its way asks memory nothing more, and its answer is not taken. The choice stays */
const stopReading = () => { asked++; };

/**
 * Show another project, bound to `under`: the sign-in the pane held when the
 * person submitted it (`WorkPanel`), never one looked up after; then kept and read
 */
export async function showProject(name: string, under: string): Promise<void> {
  keepChoice({ project: name, signIn: under });
  forgetDropped();
  useWork.setState({ project: name, chosenUnder: under, dropped: false, offered: undefined, answer: null, error: '' });
  await refreshWork();
}

/** Memory's sign-in changed: the choice, the rows and the opened row go, no read is answered or asked until a project is chosen, and the sign-in there is now is looked up for the next choice */
export function dropProject(): void {
  asked++;
  const { project, chosenUnder } = useWork.getState();
  if (project && chosenUnder) keepDropped(project, chosenUnder);
  keepChoice({ project: null });
  useWork.setState({ project: null, chosenUnder: undefined, dropped: true, offered: undefined, answer: null, error: '' });
  void refreshWork();
}

const AWAY: Record<WorkAway['state'], string> = {
  off: 'Memory is turned off. Turn it on in Settings, Memory for agents, to see its work graph here.',
  not_connected: 'Memory is not connected. Connect it in Settings, Memory, to see its work graph here.',
  signed_out: 'Memory’s sign-in is no longer valid. Sign in again in Settings, Memory.',
};

/** The row's Jira issue: a link only for a strict key whose project Settings → Links names; any other key or `jira:` label as text */
function JiraLink({ labels }: { labels: string[] }) {
  // The pane has no session's folder, and a Jira site needs none: it holds for every folder
  const rules = useReferenceRules('');
  const key = jiraKey(labels);
  const url = jiraUrl(labels, rules);
  if (key && url) return <span className="hs-work-jira"><ReferenceLink text={key} url={url}/></span>;
  if (key) return <span className="hs-work-jira-text" title="Settings → Links names no Jira site for this key">{key}</span>;
  const label = jiraLabel(labels);
  return label ? <span className="hs-work-jira-text" title="Not a Jira key this pane links">{label}</span> : null;
}

const SelectRecord = createContext<(scope: string) => void>(() => {});

/** What an opened row shows: memory's `work_show`, as text */
function Opened({ memory, project, row, signIn }: { memory: string; project: string; row: WorkRow; signIn?: string }) {
  const select = useContext(SelectRecord);
  const { id } = row;
  const [shown, setShown] = useState<WorkItem | WorkAway | null>(null);
  const [error, setError] = useIncidentState('work.read.failed', '');
  useEffect(() => {
    let live = true;
    harnessApi.workItem(project, id, signIn ?? '').then(r => {
      if (!live) return;
      // Read, or asked, under another sign-in than the rows around it: none of it is
      // shown, and the project chosen under the rows' sign-in goes with them
      if (r.state === 'changed' || (r.state === 'ok' && r.signIn !== signIn)) {
        dropProject();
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
    <Button size="xs" variant="ghost" onClick={() => select('work_item:project=' + project + '|id=' + id)}>Related records</Button>
    {/* The one way from here to a run (MCR-677). Its status is this read's, newer than the row's */}
    <UnitFromItem item={{ memory, project, id, title: row.title, labels: row.labels, status: item.status ?? row.status, signIn }}/>
  </div>;
}

function Row({ line, group, memory, project, signIn, bound, open, hidden, onToggle }: { line: WorkLine; group: string; memory: string; project: string; signIn?: string; bound?: WorkBound; open: boolean; hidden: boolean; onToggle: () => void }) {
  const { row, why } = line;
  const age = group === 'closed' ? (row.closed ? `closed ${formatAge(row.closed)}` : 'closed') : (row.created ? `created ${formatAge(row.created)}` : '');
  const detail = group === 'inWork' && why?.claim
    ? `held by ${why.claim.holder}${why.claim.until ? `, claim ends ${formatUntil(why.claim.until)}` : ''}${why.waitingFor.length || why.gates.length || why.failed.length ? ` · ${waitsFor(why)}` : ''}`
    : group === 'held' && why ? waitsFor(why)
    : group === 'closed' && row.outcome ? row.outcome : '';
  // This app's sessions behind it, recorded under the sign-in these rows were read with: text only
  const sessions = boundText(bound, formatAge);
  return <li className={open ? 'open' : undefined} hidden={hidden}>
    <div className="hs-work-row">
      <button type="button" className="hs-work-toggle" aria-expanded={open} title={open ? 'Close' : 'Show its text, comments and links'} onClick={onToggle}>
        {open ? <ChevronDown size={12}/> : <ChevronRight size={12}/>}
        <span className="hs-item-text">
          <strong><span className="hs-work-id">{row.id}</span> {row.title}</strong>
          {detail && <span className="hs-work-why">{detail}</span>}
          {sessions && <span className="hs-work-bound" title="This app's sessions, as the service saw their work calls and refs">{sessions}</span>}
          {inProgressInJira(row.labels) && <span className="hs-work-jira-state" title={`From the label ${IN_PROGRESS_LABEL}, as it was when the item was imported or last updated. It does not say that anyone holds the item in memory.`}>In progress in Jira</span>}
          <small>{[row.kind, row.priority != null ? `P${row.priority}` : '', age].filter(Boolean).join(' · ')}</small>
        </span>
      </button>
      <JiraLink labels={row.labels}/>
    </div>
    {open && <Opened memory={memory} project={project} row={row} signIn={signIn}/>}
  </li>;
}

function Project({ answer, filter, exact, onFilter }: { answer: WorkProject; filter: string; exact: boolean; onFilter: (text: string) => void }) {
  const groups = useMemo(() => workGroups(answer), [answer]);
  // Over the rows already read only (MCR-777): a filter asks memory nothing
  const words = useMemo(() => filterWords(filter), [filter]);
  const found = useMemo(() => new Set(answer.items.filter(row => exact ? row.id === filter : matchesFilter(row, words)).map(row => row.id)), [answer, words, exact, filter]);
  const matching = (lines: WorkLine[]) => lines.filter(l => found.has(l.row.id)).length;
  const total = WORK_GROUPS.reduce((n, g) => n + groups[g.key].length, 0);
  const matched = WORK_GROUPS.reduce((n, g) => n + matching(groups[g.key]), 0);
  const [open, setOpen] = useState<Set<string>>(new Set());
  const toggle = (id: string) => setOpen(o => { const next = new Set(o); if (!next.delete(id)) next.add(id); return next; });
  return <>
    {!total && <p className="hs-empty">{answer.closedEarlier
      ? `Project ${answer.project} has no open items and none closed in the last 7 days.`
      : `Project ${answer.project} of ${answer.memory} has no work items. Check the name, or select another view to see delivery records.`}</p>}
    {total > 0 && <div className="hs-work-filter">
      <input value={filter} maxLength={200} spellCheck={false} aria-label="Filter items" placeholder="Filter by id, Jira key, title or label" onChange={e => onFilter(e.target.value)}/>
      <small className="hs-work-count" role="status">{words.length ? `${matched} of ${total} items` : `${total} items`}</small>
    </div>}
    {exact && !matched && <p className="hs-empty">This item is outside the current board.</p>}
    {total > 0 && <div className="hs-work-board" role="region" aria-label="Work items by state" tabIndex={0}>
    {WORK_GROUPS.map(g => {
      const lines = groups[g.key];
      const n = matching(lines);
      return <div key={g.key} className="hs-board-group" role="group" aria-label={g.title} hidden={words.length > 0 && !n}>
        <h3 className="hs-board-group-head"><strong>{g.title}</strong><small>{words.length ? `${n} of ${lines.length}` : lines.length}</small></h3>
        {/* An opened row the filter leaves out is hidden, not taken away: shown again, it would be read again */}
        <ul>{lines.filter(l => found.has(l.row.id) || open.has(l.row.id)).map(line => <Row key={line.row.id} line={line} group={g.key} memory={answer.memory} project={answer.project} signIn={answer.signIn} bound={answer.bound?.[line.row.id]} open={open.has(line.row.id)} hidden={!found.has(line.row.id)} onToggle={() => toggle(line.row.id)}/>)}</ul>
      </div>;
    })}
    </div>}
    {(answer.omitted > 0 || answer.closedEarlier > 0) && <p className="hs-board-help">
      {answer.omitted > 0 ? `${answer.omitted} more items matched than were read. ` : ''}
      {answer.closedEarlier > 0 ? `${answer.closedEarlier} items closed earlier are not shown.` : ''}
      {words.length > 0 && ' The filter looks only at the items read.'}
    </p>}
  </>;
}

/** The Work pane: the project, typed and kept; its items by group */
export function WorkPanel() {
  // Its own flag (MCR-431) and memory's, which it reads: its body and its reads need both
  const memoryOn = useFeature(FEATURE.memory);
  const workOn = useFeature(FEATURE.work);
  const on = memoryOn && workOn;
  const pane = usePane();
  const shown = useSurfaceShown() && (pane?.visible ?? true);
  useEffect(() => { if (!isTauri()) useWork.setState({ error: 'Open the desktop app to see the work graph.' }); }, []);
  useWorkPoll(on && shown && isTauri());
  useEffect(() => { if (!on) stopReading(); }, [on]);
  const { project, chosenUnder, dropped, offered, answer, error } = useWork();
  // A delivery ID must never be resubmitted under another account or project.
  const [selection, setSelection] = useState<{ project: string; signIn: string; scope: string }>();
  const scope = selection && selection.project === project && selection.signIn === chosenUnder ? selection.scope : '';
  const setScope = (next: string) => setSelection(project && chosenUnder && next ? { project, signIn: chosenUnder, scope: next } : undefined);
  const view = activeView(scope);
  // A link inside a view goes away with the view it opens: the new view takes the focus
  const viewRef = useRef<HTMLDivElement>(null);
  const [followed, setFollowed] = useState(0);
  const follow = (next: string) => { setScope(next); setFollowed(n => n + 1); };
  useEffect(() => { if (followed) viewRef.current?.focus(); }, [followed]);
  const [draft, setDraft] = useState(project ?? '');
  const [typo, setTypo] = useState('');
  // Held here: a failed read takes the rows away, not what the person typed
  const [filter, setFilter] = useState('');
  const [exact, setExact] = useState(false);
  useEffect(() => { setDraft(project ?? ''); setFilter(''); setExact(false); setSelection(undefined); }, [project]);
  // Into an empty box only: the sign-in may come after the person began to type
  useEffect(() => { if (offered) setDraft(typed => typed.trim() ? typed : offered); }, [offered]);
  const show = () => {
    const name = draft.trim();
    if (!projectNameOk(name)) { setTypo(incident('work.project.invalid', 'A project’s name has lower-case letters, digits and . _ - only, at most 40')); return; }
    setTypo('');
    // The sign-in held now, at the submit: none held yet, nothing is taken (Show is off until one is)
    const under = useWork.getState().chosenUnder;
    if (!under) return;
    if (name === project) void refreshWork(); else void showProject(name, under);
  };

  return <Pane as="section" className="hs-board hs-work" aria-label="Work" title="Work">
    <div className="hs-panel-body">
      {/* Outside the gates: a start from a Jira issue asks memory nothing (MCR-795) */}
      {isTauri() && <><DraftRows/><UnitFromItem/><UnitStartHost behind={{ signIn: chosenUnder, ...(answer?.state === 'ok' ? { project: answer.project, rows: answer.items } : {}) }} onStarted={() => void refreshWork()}/></>}
      {/* A gate for each that is off, memory's first: the pane is of no use without it */}
      {!on ? <>
        <FeatureGate id={FEATURE.memory}>{null}</FeatureGate>
        <FeatureGate id={FEATURE.work}>{null}</FeatureGate>
      </> : <>
        <header className="hs-board-head">
          <small>Project in {answer?.memory ?? 'mcr-agents'}, read only{!scope && answer?.state === 'ok' ? `, board read ${formatAge(answer.readAt)}` : ''}</small>
        </header>
        <form className="hs-work-project" aria-label="Project" onSubmit={e => { e.preventDefault(); show(); }}>
          <input value={draft} maxLength={64} spellCheck={false} aria-label="Project name" placeholder="main" onChange={e => setDraft(e.target.value)}/>
          <Button type="submit" size="xs" variant="primary" disabled={!draft.trim() || !chosenUnder}>Show</Button>
        </form>
        {typo && <div className="hs-error" role="alert">{typo}</div>}
        {project && chosenUnder && <nav className="hs-work-actions" aria-label="Work views">
          {workViews.map(([name, target]) => <Button key={name} size="xs" aria-pressed={name === view}
            variant={name === view ? 'primary' : 'ghost'} onClick={() => setScope(target)}>{name}</Button>)}
        </nav>}
        <div ref={viewRef} tabIndex={-1} role="region" aria-label={view ? view + ' view' : 'View'}>
        {scope && project && chosenUnder && (!answer || answer.state === 'ok')
          ? shown && isTauri() && <Delivery key={JSON.stringify([project, chosenUnder, scope])} project={project}
              signIn={chosenUnder} scope={scope} select={follow} away={AWAY} changed={dropProject}
              openItem={id => { setFilter(id); setExact(true); follow(''); }}/>
          : <>
        {error && <div className="hs-error" role="alert">{error}</div>}
        {/* Keyed by its sign-in: rows opened under another sign-in close */}
        {answer?.state === 'ok' ? <SelectRecord.Provider value={follow}>
            <Project key={answer.signIn ?? ''} answer={answer} filter={filter} exact={exact} onFilter={value => { setFilter(value); setExact(false); }}/>
          </SelectRecord.Provider>
          : answer ? <p className="hs-empty">{AWAY[answer.state]}</p>
          : !project ? <p className="hs-empty">{dropped ? `The harness service was started again, or memory was connected again, since the project was chosen. The account may be another one, so the project is no longer read. ${offered && draft.trim() === offered ? 'Its name is still in the box: press Show to read it.' : 'Type it again to read it.'}` : 'Type a project to read.'}</p>
          : !error && <p className="hs-empty">Reading {project}…</p>}
        </>}
        </div>
      </>}
    </div>
  </Pane>;
}
