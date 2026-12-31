import { Fragment, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { create } from 'zustand';
import { Button, Dialog } from '@lambda-house/ui';
import { incident, useIncidentState } from '../../utils/incidents';
import { pickDirectory } from '../../utils/tauri';
import { harnessApi } from '../../utils/harness';
import { FEATURE, useFeature } from '../../utils/features';
import { formatAge } from '../../utils/agent';
import { JIRA_KEY, jiraKey } from '../../utils/work';
import { useSessionsView } from '../../sessionsView';
import { bound, cancelled, cutInQuestion, loadSavedUnit, openRuns, quotedText, readDraft, roleGaps, trustNotice, unitRuntime, type Binding, type Choices, type Manifest, type PlanLines, type Recovery, type RunSource, type SavedUnit, type Started, type Status, type UnitDraft } from './runtime';
import UnitRuns from './UnitRuns';
import { BaseCommit, Charter, useRemoteBase } from './WorkBase';
import './units.css';

/** A Work item as the pane read it from memory: all of it is text to show, and nothing here is proof to the service */
export interface WorkSource { memory: string; project: string; id: string; title?: string; labels: string[]; status?: string | null; signIn?: string }

/** The last start of each item, and of a Jira issue, kept outside the form: an answer that comes after it closed is still said, and no second start is offered meanwhile */
type LastStart = { issue: string } & ({ state: 'starting' } | { state: 'started'; run: Started } | { state: 'failed'; said: string });
const useStarts = create<Record<string, LastStart | undefined>>(() => ({}));
const slot = (item?: WorkSource) => item ? `${item.signIn ?? ''}\n${item.project}/${item.id}` : 'jira';
export const useLastStart = (item?: WorkSource) => useStarts(all => all[slot(item)]);

/**
 * What was typed last for a memory project, or for a Jira project, until the window closes. A suggestion: the app and
 * the service check it each time. Not kept longer: a folder is granted by the person's own choice, in this window
 */
const typed = new Map<string, Binding>();
const EMPTY: Binding = { local: false, repository: '', base: '', localBuild: '', ciEnvironment: '' };
const jiraProject = (key: string) => `jira:${key.split('-')[0]}`;

/** The one form that is open: for an item, for a Jira issue, or for a session's draft by its id (MCR-822). Kept outside the rows, which a poll draws again */
const useForm = create<{ open?: { item?: WorkSource; draft?: string } }>(() => ({}));
/** The check the form makes at once says what a failed start came to */
const settled = (item?: WorkSource) => { if (useStarts.getState()[slot(item)]?.state === 'failed') useStarts.setState({ [slot(item)]: undefined }); };
export function openUnitStart(item?: WorkSource) {
  settled(item);
  useForm.setState({ open: { item } });
}
/** Reads the draft and opens the form filled in with it. It starts nothing */
export const openUnitDraft = (draft: string) => useForm.setState({ open: { draft } });
const close = () => useForm.setState({ open: undefined });
export function forgetUnitStarts() { useStarts.setState({}, true); typed.clear(); close(); }

/** The sessions Live lists now, asked again whenever `about` changes: a link goes only to one it can show */
function useListed(about: unknown): (session: string) => boolean {
  const [listed, setListed] = useState<Set<string>>(new Set());
  useEffect(() => {
    if (!about) return;
    let current = true;
    harnessApi.list().then(all => { if (current) setListed(new Set(all.map(h => h.id))); }, () => { /* No link is offered */ });
    return () => { current = false; };
  }, [about]);
  return session => listed.has(session);
}
const openLead = (session: string) => useSessionsView.getState().openLive(session);

/** What the last start of an item, or of a Jira issue, came to. Its failure is counted where it is kept, below */
export function LastStartSaid({ item }: { item?: WorkSource }) {
  const last = useLastStart(item);
  const isLive = useListed(last?.state === 'started' ? last : undefined);
  if (last?.state === 'started') return <p role="status">Run {last.run.runId.slice(0, 8)} works on {last.issue}. Its lead is session {last.run.session}. {trustNotice(last.run)}
    {isLive(last.run.session) && <> <Button size="xs" onClick={() => openLead(last.run.session)}>Show its lead</Button></>}</p>;
  if (last?.state === 'failed') return <p role="alert" className="units-error">{last.said}</p>;
  if (last?.state === 'starting') return <p role="status">A start for {last.issue} is on its way: answer the app’s question, or wait for the service.</p>;
  return null;
}

/** What the Work pane shows behind the form: the sign-in it is bound to, and its rows once they are read */
export interface WorkBehind { signIn?: string; project?: string; rows?: { id: string; title?: string; labels: string[] }[] }

/**
 * Where the form shows, once for the Work pane. `onStarted`: a start was confirmed, so the rows are read again. The
 * item keeps up with its row while the form is open: a label changed meanwhile is the one shown and sent
 */
export function UnitStartHost({ behind, onStarted }: { behind: WorkBehind; onStarted: () => void }) {
  const on = useFeature(FEATURE.workUnits);
  const open = useForm(form => form.open);
  useEffect(() => () => { if (!useForm.getState().open?.draft) close(); }, []);
  if (!on || !open || open.draft) return null;
  const { item } = open;
  const away = !!item && item.signIn !== behind.signIn;
  const row = item && !away && item.project === behind.project ? behind.rows?.find(one => one.id === item.id) : undefined;
  return <StartForm key={slot(item)} item={item && row ? { ...item, title: row.title, labels: row.labels } : item} away={away} onStarted={onStarted}/>;
}

/** What a draft names, as the item of the form. Nobody read the item itself, so it has no title and no labels here: the form's check names them */
const itemOf = ({ source, signIn }: UnitDraft): WorkSource | undefined =>
  source.kind === 'workItem' ? { memory: '', project: source.project, id: source.id, labels: [], signIn: signIn ?? undefined } : undefined;

/** Where the form of a draft shows, once for Live: Needs you opens it as well, with no Work pane there */
export function UnitDraftHost({ onStarted }: { onStarted: () => void }) {
  const on = useFeature(FEATURE.workUnits);
  const id = useForm(form => form.open?.draft);
  const [read, setRead] = useState<{ id: string; draft?: UnitDraft; error?: string }>();
  useEffect(() => () => { if (useForm.getState().open?.draft) close(); }, []);
  useEffect(() => {
    // Read again at each opening: the one before may be replaced or used
    setRead(undefined);
    if (!on || !id) return;
    let current = true;
    readDraft(id).then(draft => {
      if (!current) return;
      settled(itemOf(draft));
      setRead({ id, draft });
    }, reason => { if (current) setRead({ id, error: incident('units.read.failed', reason instanceof Error ? reason.message : String(reason)) }); });
    return () => { current = false; };
  }, [on, id]);
  if (!on || !id) return null;
  if (read?.id !== id || !read.draft) return <Dialog open size="lg" title="Start a unit" onClose={close} footer={<Button onClick={close}>Close</Button>}>
    {read?.id === id && read.error ? <p role="alert" className="units-error">{read.error}</p> : <p role="status">Reading the draft…</p>}
  </Dialog>;
  const item = itemOf(read.draft);
  return <StartForm key={id} item={item} draft={read.draft} away={!!item && !item.signIn} onStarted={onStarted}/>;
}

type StepNumber = 1 | 2 | 3;
/** The three lists as they are typed: one line of text each */
type PlanText = Record<keyof PlanLines, string>;
const LISTS: [keyof PlanLines, string, string][] = [
  ['scopeIn', 'In scope', 'One line each'],
  ['scopeOut', 'Out of scope', 'One line each'],
  ['criteria', 'Acceptance criteria', 'One line each, which a validator can check before the merge'],
];
const linesOf = (text: string) => text.split('\n').map(line => line.trim()).filter(Boolean);
/** What a draft leaves open comes from the last form of its project, but for a checkout only where the draft names none or that one */
function bindingOf(draft: UnitDraft): Binding {
  const { source } = draft;
  const last = typed.get(source.kind === 'workItem' ? source.project : jiraProject(source.key));
  const named = draft.checkout ?? draft.checkoutNamed;
  const before = last && (!named || named === last.repository) ? last : EMPTY;
  return { local: false, repository: draft.checkout ?? before.repository, base: draft.base ?? before.base, localBuild: draft.localBuild ?? before.localBuild, ciEnvironment: draft.ciEnvironment ?? before.ciEnvironment };
}
const NO_MANIFEST = 'The check named no manifest, and no unit starts without one. The background service may be of an earlier build: it names one after it restarts. Then check again.';
const NO_BASE = 'The check named no commit of the remote, and no unit starts without one. Check again.';
const STEPS: [StepNumber, string][] = [[1, 'Work'], [2, 'What it may do'], [3, 'Start']];
const count = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;
/** How long the typing rests before a check goes out */
export const TYPING = 700;

/** An item may have no Jira issue; a start from Jira is one */
const keyFits = (item: WorkSource | undefined, key: string) => key.trim() ? JIRA_KEY.test(key.trim()) : !!item;
const missingOf = (item: WorkSource | undefined, b: Binding, key: string) => [
  !keyFits(item, key) && 'Jira issue', !b.repository && 'checkout', !b.base.trim() && 'branch',
  !b.localBuild.trim() && 'tests', !b.ciEnvironment.trim() && 'where CI deploys',
].filter((part): part is string => !!part);

/** What a check said, and of what: it holds for these values and no others. `fetched`: a click asked for it, so the app read the base from its remote */
interface Told { want: string; values: string; fetched: boolean; status?: Status; recovery?: Recovery; error?: string }

/**
 * A Work unit's start (MCR-795): what it works on, what it may do, and the start, one step open at a time. A check
 * runs by itself and asks no network: only Continue, Check again and Check choices fetch the base, and
 * no later step opens on a commit nobody fetched. The one approval is the app's own question after the form: a click here proves nothing, as plugins
 * run in this page. The service and the app take each fact again, whatever is shown here.
 */
function StartForm({ item, draft, away, onStarted }: { item?: WorkSource; draft?: UnitDraft; away: boolean; onStarted: () => void }) {
  const id = useId();
  const at = slot(item);
  const own = item && jiraKey(item.labels);
  const [binding, setBinding] = useState<Binding>(() => draft ? bindingOf(draft) : (item && typed.get(item.project)) ?? EMPTY);
  const [choices, setChoices] = useState<Choices>(draft?.choices ?? {});
  const [edits, setEdits] = useState<Choices>();
  const [checkCommand, setCheckCommand] = useState(draft?.checkCommand ?? '');
  const [planned, setPlanned] = useState<PlanText>(() => ({ scopeIn: draft?.scopeIn.join('\n') ?? '', scopeOut: draft?.scopeOut.join('\n') ?? '', criteria: draft?.criteria.join('\n') ?? '' }));
  const { offer, gap: baseGap } = useRemoteBase(binding, setBinding);
  /** The last answer for each set of values: values typed again fetch nothing again */
  const [told, setTold] = useState<Told[]>([]);
  // The item of a draft as the last check read it: until then nobody knows what its label says
  const seen = draft && item ? told.find(one => one.status?.source?.labels)?.status?.source : undefined;
  const itemKey = draft ? jiraKey(seen?.labels ?? []) : own;
  /** A field nobody typed in, nor a draft filled in, follows the item's label: a run can be held under that key alone */
  const [typedKey, setTypedKey] = useState<string | undefined>(() => draft && (draft.source.kind === 'jira' ? draft.source.key : draft.source.jiraKey ?? undefined));
  const key = typedKey ?? itemKey ?? '';
  const [opened] = useState(own);
  const [saved, setSaved] = useState<SavedUnit>();
  const [busy, setBusy] = useState<'' | 'check' | 'start'>('');
  const [again, setAgain] = useState(0);
  /** The values Continue or Check again was clicked for: their check fetches, and a good one opens the next step */
  const [clicked, setClicked] = useState('');
  const [step, setStep] = useState<StepNumber>(1);
  /** The furthest step that was gone on to: a finished one opens again */
  const [reached, setReached] = useState<StepNumber>(1);
  const [done, setDone] = useState<Started>();
  /** What the person read in step 2: another charter or other rights are read again before a start */
  const [read, setRead] = useState('');
  const [charter, setCharter] = useState(false);
  const [notice, setNotice] = useState('');
  const [runs, setRuns] = useState(false);
  const [error, setError] = useIncidentState('units.project.failed', '');
  const [unread, setUnread] = useIncidentState('units.read.failed', '');
  const last = useStarts(all => all[at]);
  // Set at the click, not at the render: two clicks in one frame send one request
  const sending = useRef(false);
  const mounted = useRef(true);
  const quick = useRef(!missingOf(item, binding, key).length);
  const heads = useRef<Partial<Record<StepNumber, HTMLButtonElement | null>>>({});
  const body = useRef<HTMLFormElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const works = useRef<HTMLHeadingElement>(null);

  // The saved revision: never what an editor holds unsaved. It settles when the unit is read, also when it cannot be
  const load = () => {
    setUnread('');
    return loadSavedUnit().then(unit => { if (mounted.current) setSaved(unit); }, reason => { if (mounted.current) { setSaved(undefined); setClicked(''); setUnread(String(reason)); } });
  };
  useEffect(() => {
    mounted.current = true;
    load();
    if (draft && binding.repository && !binding.base) void offer(binding.repository);
    // Modal: the app's shortcuts listen on the window, the dialog's own keys on the document
    const stop = (e: KeyboardEvent) => e.stopPropagation();
    document.addEventListener('keydown', stop);
    return () => { mounted.current = false; document.removeEventListener('keydown', stop); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  // Not what an agent wrote in a draft, before the person went on with it
  useEffect(() => { if (item && !draft) typed.set(item.project, binding); }, [item, draft, binding]);

  const issueKey = key.trim();
  const keyOk = keyFits(item, key);
  const source: RunSource = item ? { kind: 'workItem', project: item.project, id: item.id, jiraKey: issueKey || undefined } : { kind: 'jira', key: issueKey };
  const issue = item ? `${item.project}/${item.id}` : issueKey;
  const gaps = saved ? roleGaps(saved) : [];
  const missing = missingOf(item, binding, key);

  const plan: PlanLines = { scopeIn: linesOf(planned.scopeIn), scopeOut: linesOf(planned.scopeOut), criteria: linesOf(planned.criteria) };
  const valuesOf = (members: Choices) => JSON.stringify([binding, issueKey, plan, members, checkCommand]);
  const values = valuesOf(choices);
  const want = saved && !away && !gaps.length && !missing.length && bound(binding) ? JSON.stringify([saved.revision, values, again]) : '';
  // An answer for other values says nothing of these. While the same ones are checked again it stays on show
  const answer = away ? undefined : told.find(one => one.values === values);
  const asking = clicked === values;
  const fresh = !!want && answer?.want === want;
  const status = answer?.status;
  const itemTitle = item?.title ?? seen?.title;
  const differs = !item || (draft && !seen) || !keyOk || issueKey === (itemKey ?? '') ? ''
    : issueKey ? `${issueKey} differs from the item, ${itemKey ? `whose label names ${itemKey}` : 'which has no Jira label'}. The unit gets ${issueKey}.`
    : `The item’s label names ${itemKey}. The unit gets no Jira issue.`;
  const manifest: Manifest | undefined = status?.manifest && 'approved' in status.manifest && status.manifest.digest ? status.manifest : undefined;
  const start = status?.start;
  const stopped = !!status?.blockers.length || !!start?.refused;
  // Nothing starts without a manifest (MCR-796). Where the check gives no reason for that, another one on show is enough
  // What a check without a fetch says of the commit is of the one the checkout knows: a fetch may cure it
  const refused = !status || !answer?.fetched ? '' : manifest ? status.base || stopped ? '' : NO_BASE : status.manifest && 'refused' in status.manifest ? status.manifest.refused : stopped ? '' : NO_MANIFEST;
  // The same sentence is not said twice. The service joins several blockers into one reason
  const said = !!status && [start?.refused, status.blockers.join('. '), ...status.blockers].includes(refused);
  const ready = !!answer?.fetched && !!status?.base && !!manifest && !status.blockers.length && !start?.refused;
  const rights = manifest && status ? JSON.stringify([status.digest, status.autoMode, choices, manifest.approved.members, manifest.approved.autoMode.applies, manifest.approved.limits, manifest.approved.may, manifest.approved.operatorOnly, manifest.approved.checks.checkCommand, manifest.approved.checks.localBuild, manifest.approved.checks.environment, manifest.approved.plan, manifest.approved.preparedBy, draft ? differs : '']) : '';
  const now: StepNumber = !ready ? 1 : step === 3 && read !== rights ? 2 : step;
  const isLive = useListed(runs || start?.held || done);

  useEffect(() => {
    // Unit runs is in the form's place: the way back checks again
    if (!want || busy || runs || (fresh && (!asking || answer?.fetched))) return;
    const check = async () => {
      setBusy('check');
      const said = (patch: Partial<Told>) => { if (mounted.current) setTold(all => [{ want, values, fetched: asking, ...patch }, ...all.filter(one => one.values !== values)]); };
      try {
        const next = await unitRuntime({ action: 'status', binding, checkCommand, revision: saved!.revision, source, readUnder: item?.signIn, plan, choices, draft: draft?.id, fetch: asking });
        if ('recovery' in next) said({ recovery: next.recovery });
        else if ('digest' in next) said({ status: next });
        else said({ error: 'The service did not answer the check.' });
      } catch (reason) {
        const why = reason instanceof Error ? reason.message : String(reason);
        said({ error: incident('units.project.failed', why) });
        if (!mounted.current) return;
        // The unit may have been saved anew, which the service refuses. Its click ends here: another revision is checked without a fetch
        if (asking) setClicked(now => now === values ? '' : now);
        // Busy until it is read: a click made meanwhile would go out with the refused revision and be spent
        await load();
      } finally { if (mounted.current) setBusy(''); }
    };
    // At once for a click and for what was there or chosen, after a rest for what is typed
    const wait = setTimeout(() => void check(), asking || quick.current ? 0 : TYPING);
    quick.current = false;
    return () => clearTimeout(wait);
  }, [want, fresh, busy, runs, asking]); // eslint-disable-line react-hooks/exhaustive-deps
  // The click on Continue ends with its answer: a good one opens the next step
  useEffect(() => {
    if (!asking || !fresh || !answer?.fetched) return;
    setClicked('');
    if (ready) onward();
  }); // eslint-disable-line react-hooks/exhaustive-deps

  // A step that closed by itself is gone on to again by the person: it never opens under their typing
  useEffect(() => { if (now < step) setStep(now); }, [now, step]);
  // The focus follows the open step. Where the page has it, as after a button that was disabled, Tab would leave the dialog
  const shown = useRef<StepNumber | 0 | 'runs' | 'done'>(0);
  useEffect(() => {
    // Another page in the form's place took the focused control away
    const page = done ? 'done' : runs && 'runs';
    if (page) {
      if (shown.current !== page) (done ? works : back).current?.focus();
      shown.current = page;
      return;
    }
    if (!shown.current) [...body.current?.querySelectorAll('input') ?? []].find(input => !input.value)?.focus();
    else if (shown.current !== now || document.activeElement === document.body) heads.current[now]?.focus();
    shown.current = now;
  });

  // By itself, as after a start that was refused: it asks no network
  const recheck = () => { quick.current = true; setAgain(n => n + 1); };
  /** Continue and Check again fetch the base in step 1 */
  const fetch = () => { setNotice(''); setClicked(values); if (answer?.fetched) recheck(); };
  const change = () => { setNotice(''); setError(''); setClicked(''); };
  const rebind = (patch: Partial<Binding>) => { change(); quick.current = false; setBinding(b => ({ ...b, ...patch })); };
  const replan = (patch: Partial<PlanText>) => { change(); quick.current = false; setPlanned(p => ({ ...p, ...patch })); };
  const rekey = (next: string) => {
    change(); quick.current = false; setTypedKey(next);
    // What a Jira project's last form had, never over a checkout chosen or a value typed here
    const before = !item && JIRA_KEY.test(next.trim()) && !binding.repository && typed.get(jiraProject(next.trim()));
    if (before) setBinding(b => ({ ...before, base: b.base || before.base, localBuild: b.localBuild || before.localBuild, ciEnvironment: b.ciEnvironment || before.ciEnvironment }));
  };
  const choose = async () => {
    if (sending.current) return;
    sending.current = true;
    try {
      const repository = await pickDirectory();
      if (repository && mounted.current) {
        // A base named for another checkout is not this one's
        const base = !binding.repository || binding.repository === repository ? binding.base : '';
        rebind({ repository, base });
        quick.current = true;
        if (!base) void offer(repository);
      }
    } catch (reason) { if (mounted.current) setError(String(reason)); }
    finally { sending.current = false; }
  };

  const edit = (name: string, field: 'model' | 'effort', value: string) => {
    change();
    const next = { ...(edits ?? choices) };
    const member = { ...next[name], [field]: value || undefined };
    if (member.model || member.effort) next[name] = member;
    else delete next[name];
    setEdits(next);
    setRead('');
  };

  // Keep the editable fields in place on refusal. Only a fresh manifest can advance to Start.
  const checkMembers = async (next: Choices) => {
    if (sending.current || busy || !saved) return;
    sending.current = true;
    change();
    setBusy('check');
    try {
      const result = await unitRuntime({ action: 'status', binding, checkCommand, revision: saved.revision, source, readUnder: item?.signIn, plan, choices: next, draft: draft?.id, fetch: true });
      if (!mounted.current) return;
      if (!('digest' in result)) throw new Error('Check the project again in step 1.');
      if (result.manifest && 'refused' in result.manifest) throw new Error(result.manifest.refused);
      const key = valuesOf(next);
      setTold([{ values: key, want: JSON.stringify([saved.revision, key, again]), status: result, fetched: true }]);
      setChoices(next);
      setEdits(undefined);
    } catch (reason) {
      if (mounted.current) setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      sending.current = false;
      if (mounted.current) setBusy('');
    }
  };

  const launch = async () => {
    if (edits || sending.current || busy || !fresh || !ready || !saved || !status || useStarts.getState()[at]?.state === 'starting') return;
    sending.current = true;
    const note = (value?: LastStart) => useStarts.setState({ [at]: value });
    note({ issue, state: 'starting' });
    setBusy('start'); change();
    try {
      const next = await unitRuntime({ action: 'start', binding, checkCommand, revision: saved.revision, digest: status.digest, covered: status.covered, source, readUnder: status.source?.signIn, earlier: start?.earlier, plan, choices, draft: draft?.id })
        .finally(() => { sending.current = false; });
      if (!('started' in next) || !next.started) throw new Error('The service did not name the run it started.');
      // Said whatever became of the form meanwhile
      note({ issue, state: 'started', run: next.started });
      onStarted();
      if (mounted.current) setDone(next.started);
    } catch (reason) {
      const no = cancelled(reason);
      const why = reason instanceof Error ? reason.message : String(reason);
      note(no ? undefined : { issue, state: 'failed', said: incident('units.project.failed', `${why} Nothing is started twice: check the project again, it names a run that did start.`) });
      if (!mounted.current) return;
      if (no) setNotice('Cancelled. No unit was started and nothing was approved.');
      // The app's question is answered: from here the form waits for a check
      setBusy('check');
      // The question came after a fetch, which may have brought another commit or other rights than the check named
      recheck();
      // Busy until the unit is read, as after a refused check: that check and a click go out with the revision saved now
      await load();
    } finally {
      if (mounted.current) setBusy('');
    }
  };
  const onward = () => {
    if (!item || draft) typed.set(item?.project ?? jiraProject(issueKey), binding);
    setStep(2);
    if (reached < 2) setReached(2);
  };
  // Another reason on show than an old commit is not gone past: Check again stands beside it
  const halted = stopped || !!answer?.recovery || !!answer?.error || (!!answer?.fetched && !ready);
  const canGo = !!want && !asking && busy !== 'start' && !halted && (!ready || fresh);
  const go = () => {
    if (now === 3) void launch();
    else if (now === 2 && edits) void checkMembers(edits);
    else if (now === 2) { setRead(rights); setStep(3); setReached(3); }
    else if (!canGo) return;
    else if (ready) onward();
    else fetch();
  };

  const title = 'Start a unit';
  if (done) return <Dialog open size="lg" title={title} onClose={close} footer={<>
    {isLive(done.session) && <Button onClick={() => { close(); openLead(done.session); }}>Show its lead</Button>}
    <Button variant="primary" onClick={close}>Close</Button>
  </>}>
    <div className="units-start" role="status">
      <h2 ref={works} tabIndex={-1} className="units-start-done">The unit works on {issue}</h2>
      <p>{trustNotice(done) || 'Nothing more is asked.'} Live shows its lead, session {done.session}, in run {done.runId.slice(0, 8)}.</p>
    </div>
  </Dialog>;
  if (runs) return <Dialog open size="lg" title="Unit runs" onClose={close} footer={
    /* What was done there may have changed the project: it is checked again */
    <Button ref={back} onClick={() => { setRuns(false); recheck(); }}>Back to the start</Button>}>
    <UnitRuns binding={binding} isLive={isLive} onOpenSession={session => { close(); openLead(session); }} onLaunched={onStarted}
      onUnconfirmed={said => useStarts.setState({ [at]: { issue, state: 'failed', said: incident('units.project.failed', said) } })}/>
  </Dialog>;

  const { approved } = manifest ?? {};
  const sha = approved?.base.commit.slice(0, 7);
  const folder = binding.repository.split(/[\\/]/).filter(Boolean).pop() ?? '';
  const ci = approved?.checks.pullRequestCi;
  const pending = busy === 'start' || (!!edits && busy === 'check');
  const checking = !!want && !fresh;
  const summary: Record<StepNumber, string> = {
    1: ready ? `${issue}, ${folder}, ${binding.base} at ${sha}` : '',
    2: ready && reached > 1 && approved ? `Up to ${count(approved.limits.engineersAtOnce, 'engineer')}, merges on its own` : '',
    3: '',
  };
  const locked = (n: StepNumber) => pending || (n > 1 && (!ready || n > reached)) || (n === 3 && read !== rights);
  const row = (field: 'base' | 'localBuild' | 'ciEnvironment', label: string, placeholder: string | undefined, below?: ReactNode) => <>
    <label htmlFor={`${id}-${field}`}>{label}</label>
    <span className="units-start-field">
      <input id={`${id}-${field}`} value={binding[field]} disabled={pending} spellCheck={false} placeholder={placeholder} onChange={e => rebind({ [field]: e.target.value })}/>
      {below}
    </span>
  </>;

  const work = <>
    <div className="units-launch-grid units-start-grid">
      <label htmlFor={`${id}-key`}>Jira issue</label>
      <span className="units-start-field">
        <input id={`${id}-key`} value={key} disabled={pending} spellCheck={false} placeholder={item ? 'None' : 'For example MCR-1'} onChange={e => rekey(e.target.value)}/>
        {issueKey && !keyOk && <span className="units-gap" role="status">A Jira key looks like MCR-1.{item ? ' Leave the field empty for none.' : ''}</span>}
        {item && typedKey === undefined && own !== opened && <span className="units-gap" role="status">The item’s label changed since this form opened: it named {opened ?? 'no Jira issue'}. The unit gets {own ?? 'none'}.</span>}
        {draft && item && typedKey === undefined && itemKey && <span className="units-hint" role="status">The draft names no Jira issue. {itemKey} is from the item’s label.</span>}
        {differs && <span className="units-gap" role="status">{differs}</span>}
        {start?.refused && <span className="units-gap" role="status">{start.refused}{start.held && <>{' '}(Run {start.held.runId.slice(0, 8)}, lead session {start.held.session}.)
          {isLive(start.held.session) && <> <Button size="xs" onClick={() => { close(); openLead(start.held!.session); }}>Show its lead</Button></>}</>}</span>}
      </span>
      <span>Checkout</span>
      <span className="units-start-field">
        <span className="units-launch-value">{binding.repository ? draft ? <code className="units-whole">{binding.repository}</code> : <code title={binding.repository}>{folder}</code> : <span className="units-gap">None chosen for this project yet</span>}
          <Button size="xs" disabled={pending} onClick={() => void choose()}>{binding.repository ? 'Change…' : 'Choose…'}</Button></span>
        {draft?.checkoutNamed && !binding.repository && <span className="units-gap units-wrap" role="status">The draft names <code>{draft.checkoutNamed}</code>. You have not opened that folder in the app, or it is gone, or the path leads through a link, so choose the checkout yourself.</span>}
        {!binding.repository && <span className="units-hint">The top folder of a checkout with a remote named origin.</span>}
        {status?.remote && <span className="units-hint units-wrap">The unit pushes to {status.remote}</span>}
      </span>
      {row('base', 'Start from', undefined, !binding.repository ? <span className="units-hint">The branch’s newest commit on the remote shows once a checkout is chosen.</span>
        : baseGap ? <span className="units-gap" role="status">{baseGap}</span>
        : answer?.fetched && status?.base ? <span className="units-hint">Newest on the remote: <BaseCommit base={status.base} name={binding.base}/></span>
        : <span className="units-hint">Continue reads the newest commit of this branch from the remote.</span>)}
      {row('localBuild', 'Tests to pass', 'What must pass before a push')}
      <label htmlFor={`${id}-checkCommand`}>Check command</label>
      <span className="units-start-field">
        <textarea id={`${id}-checkCommand`} rows={1} value={checkCommand} disabled={pending} spellCheck={false} placeholder="Optional, for example npm test"
          onChange={e => { change(); quick.current = false; setCheckCommand(e.target.value); }}/>
        <span className="units-hint">A validator must run this on the exact pull request head before merge, even if CI runs. Up to 160 printable ASCII characters without outer spaces or secrets.</span>
      </span>
      {row('ciEnvironment', 'CI deploys to', 'An environment, or none')}
      {LISTS.map(([list, label, placeholder]) => <Fragment key={list}>
        <label htmlFor={`${id}-${list}`}>{label}</label>
        <textarea id={`${id}-${list}`} rows={Math.min(8, Math.max(2, planned[list].split('\n').length))} value={planned[list]} disabled={pending} placeholder={placeholder} onChange={e => replan({ [list]: e.target.value })}/>
      </Fragment>)}
    </div>
    <p className="units-hint">Scope and criteria are optional. The criteria named here are version 1 of the run’s own: the lead works to them, and can correct one only with a reason, which Unit runs shows. With none, the lead records its own before the first engineer.</p>
    {away && <p className="units-gap" role="status">{draft
      ? 'This draft was prepared under another memory sign-in than the one the app has now, so its item is not checked and nothing can start from it. Sign in to that memory again, or have the session prepare it anew.'
      : 'The memory sign-in this item was read under is no longer the Work pane’s. Nothing more is asked for it: close the form and open the item again.'}</p>}
    {gaps.length > 0 && <p className="units-gap">This installation lacks roles the unit needs: {gaps.join('; ')}</p>}
    {status?.blockers.map(line => <p key={line} className="units-gap" role="status">{line}</p>)}
    {refused && !said && <p className="units-gap" role="status">{refused}</p>}
    {answer?.recovery && <p className="units-gap" role="status">This project’s opt-in is revoked and its history waits for a restore. Open Unit runs to restore it.</p>}
    {answer?.error && <p role="alert" className="units-error">{answer.error}</p>}
    <div className="units-start-go">
      <Button type="submit" variant="primary" disabled={!canGo}>Continue</Button>
      {fresh && halted && <Button disabled={!!busy || asking} onClick={fetch}>Check again</Button>}
    </div>
  </>;

  const lines = approved?.plan;
  const agreed = (list: keyof PlanLines) => lines?.[list]?.map((line, n) => <li key={n}>{line}</li>);
  // The lead reads each as the operator's own word: whole here, as step 1 clips it and the app's question can cut it
  const label = (name: string, text: string) => <><dt>{name}</dt>
    <dd><span className="units-whole">{text}</span>{cutInQuestion(text) && <span className="units-gap">The app’s own question shows this shortened, with its middle left out. Read it here.</span>}</dd></>;
  const fields = Object.entries(status?.offers ?? {}).map(([name, offer]) => {
    const member = (edits ?? choices)[name];
    const proposed = draft?.choices?.[name];
    const changed = (proposed?.model && proposed.model !== offer.defaults.model) || (proposed?.effort && proposed.effort !== offer.defaults.effort);
    const seat = name === 'supervisor' ? 'Lead' : name === 'engineer' ? 'Engineer' : 'Validator';
    const prefix = `${id}-${name}`;
    return <div key={name} className="units-member">
      {offer.model && <div className="units-start-field">
        <label htmlFor={prefix}>{seat} model</label>
        <input id={prefix} list={prefix + '-models'} spellCheck={false} disabled={pending} placeholder={offer.defaults.model ?? 'Agent default'}
          value={member?.model ?? ''} onChange={e => edit(name, 'model', e.target.value.trim())}/>
        <datalist id={prefix + '-models'}>{offer.models.map(m => <option key={m} value={m}/>)}</datalist>
      </div>}
      {!!offer.efforts.length && <div className="units-start-field">
        <label htmlFor={prefix + '-effort'}>{seat} effort</label>
        <select id={prefix + '-effort'} disabled={pending} value={member?.effort ?? ''} onChange={e => edit(name, 'effort', e.target.value)}>
          <option value="">Role ({offer.defaults.effort ?? 'agent default'})</option>
          {offer.efforts.map(e => <option key={e}>{e}</option>)}
        </select>
      </div>}
      {changed && <span className="units-gap units-wrap">Draft differs from the role. Proposed {proposed.model ?? offer.defaults.model ?? 'default model'}, {proposed.effort ?? offer.defaults.effort ?? 'default'} effort. Role defaults are {offer.defaults.model ?? 'agent default'}, {offer.defaults.effort ?? 'default'} effort.</span>}
    </div>;
  });
  const rows = approved && status && <>
    {/* Continue can go on before the first check says it in step 1 */}
    {draft && differs && <p className="units-gap units-wrap" role="status">{differs}</p>}
    <dl className="units-start-facts">
      {approved.preparedBy && <><dt>Prepared by</dt><dd>{quotedText(approved.preparedBy)}</dd></>}
      {!!lines?.scopeIn?.length && <><dt>In scope</dt><dd><ul>{agreed('scopeIn')}</ul></dd></>}
      {!!lines?.scopeOut?.length && <><dt>Out of scope</dt><dd><ul>{agreed('scopeOut')}</ul></dd></>}
      <dt>Criteria</dt>
      <dd>{lines?.criteria?.length ? <ol>{agreed('criteria')}</ol> : 'None named: the lead records them before the first engineer.'}</dd>
      <dt>Starts from</dt>
      <dd><BaseCommit base={status.base!} name={binding.base}/></dd>
      {label('Tests to pass', approved.checks.localBuild)}
      {approved.checks.checkCommand && <><dt>Check command</dt><dd><code className="units-whole">{approved.checks.checkCommand}</code></dd></>}
      {label('CI deploys to', approved.checks.environment)}
      <dt>Members</dt>
      <dd>1 lead, up to {count(approved.limits.engineersAtOnce, 'engineer')} at once, a new validator for each commit
        <span className="units-hint">{Object.entries(approved.members).map(([name, m]) => `${name}: ${[`role ${m.role}`, m.agent, ...(edits ? [] : [m.model ?? 'its default model', m.effort && m.effort + ' effort', m.fallbackModel && 'fallback ' + m.fallbackModel]), approved.autoMode.applies ? 'mode auto' : m.mode && `mode ${m.mode}`].filter(Boolean).join(', ')}`).join(' · ')}</span>
        {!!fields.length && <>{fields}<span className="units-hint">Leave fields empty for the role’s settings. A chosen model has no fallback. Only Claude Code can check your account’s access.</span></>}
      </dd>
      <dt>On its own</dt>
      <dd><ul>{approved.may.map(line => <li key={line}>{line}</li>)}</ul></dd>
      <dt>Limits</dt>
      <dd>{count(approved.limits.engineers, 'engineer')} in all, {count(approved.limits.reviewRounds, 'review round')}, {count(approved.limits.validatorsWithoutVerdict, 'validator')} without a verdict</dd>
      <dt>Stays with you</dt>
      <dd>{approved.operatorOnly.join(', ')}</dd>
      {status.rights && <><dt>By their roles</dt>
        <dd><ul>{status.rights.split('\n').map(line => <li key={line}>{line}</li>)}</ul></dd></>}
    </dl>
    {edits ? <p role="status">Check the new choices against the latest base before continuing.</p> : <p className="units-hint">The run is held to all of this, as manifest <code>{manifest!.digest.slice(0, 12)}</code>. If any of it changes before the start, nothing starts.{itemTitle && ' The item’s title above comes from memory: nobody checked it.'}</p>}
    {status.autoMode && <p className="units-hint">{status.autoMode}</p>}
    <p className="units-hint">Claude Code’s own prompts are apart from this: outside your auto-mode roots only the lead’s push and merge are allowed beforehand, so opening the pull request and other steps can still ask you in its session. Under a root its auto mode decides, and can still stop a command.</p>
    {status.limitations.filter(line => !status.roles?.includes(line)).map(line => <p key={line} className="units-hint">{line}</p>)}
    <div><Button size="sm" variant="ghost" aria-expanded={charter} onClick={() => setCharter(c => !c)}>{charter ? 'Hide the full charter' : 'Read the full charter'}</Button></div>
    {charter && <Charter status={status} unit={saved}/>}
    <div className="units-start-go"><Button type="submit" variant="primary" disabled={pending}>{edits ? 'Check choices' : 'Continue'}</Button></div>
  </>;

  const last3 = approved && status && <>
    <p>The unit works on {issue} in {approved.repository.name}, from {approved.base.branch} at <code title={approved.base.commit}>{sha}</code>, and merges its own pull request.</p>
    {ci?.found === 'none' && <p className="units-start-warn"><strong>No workflow found for pull requests.</strong> Only workflow files in .github/workflows at this commit were checked for pull_request or pull_request_target. Recent pull requests, branch rules and other CI systems were not checked. {approved?.checks.checkCommand ? 'A validator must pass the check command before merge.' : 'Without CI or a check command, the merge relies on the unit’s tests and the validator’s approval alone.'} {status.approved ? 'Starting' : 'Approving'} accepts that.</p>}
    {ci?.found === 'unread' && <p className="units-start-warn"><strong>Not every workflow at this commit could be read.</strong> Those that were name no pull request as a trigger. Whether one runs on a pull request is not known.</p>}
    {ci?.found === 'named' && <p className="units-hint">Pull request checks named in {ci.files.join(', ')}. Whether one runs for this base, is required or passes was not checked.{!ci.complete && ' Other workflows there were not read or could not be, so there may be more.'}</p>}
    {start?.earlier && <p className="units-gap">This will be a further attempt: run {start.earlier.slice(0, 8)} for this issue ended with no merge recorded. If it opened a pull request, look at that first.</p>}
    {lines && <p>The app’s own question can’t show the scope and the criteria: it names only how many there are ({count((lines.scopeIn?.length ?? 0) + (lines.scopeOut?.length ?? 0), 'scope line')}, {lines.criteria?.length ?? 0} {lines.criteria?.length === 1 ? 'criterion' : 'criteria'}) and the digest <code title={manifest!.digest}>{manifest!.digest.slice(0, 12)}</code> that binds them. Read them in step 2 before you answer it.</p>}
    {!status.approved && !!status.loses?.length && <p className="units-gap">Still open here under another base, setting or charter: {openRuns(status.loses)}. Their members cannot use the unit tool after this start.</p>}
    {!status.approved && !!status.regains?.length && <p className="units-gap">Still open here under this charter: {openRuns(status.regains)}. This start gives their members the unit tool back: their leads can start members and get a merge allowed again.</p>}
    <p className="units-hint">{status.approved
      ? 'The app asks once more, in its own window, for this start only: the opt-in and the charter are approved already.'
      : 'The app asks once more, in its own window: for this project’s opt-in, this charter and this start together.'} Cancel there changes nothing.</p>
    <div className="units-start-go"><Button type="submit" variant="primary" disabled={!fresh || !!busy}>{status.approved ? 'Start…' : 'Approve and start…'}</Button></div>
  </>;

  const line = (asking || (edits && busy === 'check')) && !unread ? `Reading the newest commit of ${binding.base} from the remote…` : pending ? 'Waiting for your answer in the app’s own window, then for the service…'
    : missing.length ? `Still needed: ${missing.join(', ')}` : checking && !unread && !gaps.length ? 'Checking the project…' : '';
  return <Dialog open size="lg" title={title} onClose={close} footerLayout="spread" footer={<>
    <span role="status" className={missing.length && !pending ? 'units-gap' : 'units-hint'}>{line}</span>
    <span className="units-start-end">
      <Button disabled={!bound(binding) || pending} title="Runs, recovery and this project’s opt-in" onClick={() => { setClicked(''); setRuns(true); }}>Unit runs…</Button>
      <Button onClick={close}>Cancel</Button>
    </span>
  </>}>
    <form ref={body} className="units-start" aria-label={`Start a unit${item ? ` for ${issue}` : ' from a Jira issue'}`} onSubmit={e => { e.preventDefault(); go(); }}>
      {item ? <p className="units-wrap"><code title={!draft ? `From memory ${item.memory}, not checked` : seen ? 'Named in the draft. The title is from memory, not checked' : 'Named in the draft, not read'}>{issue}</code> {itemTitle}</p>
        : <p>From a Jira issue. The app does not check it: the lead reads it first, and stops with a report if it is done.</p>}
      {draft && <p className="units-wrap">Prepared by {quotedText(draft.by)} {formatAge(draft.at)}. An agent wrote these values and nobody checked them: change what you like. Nothing starts before you approve it.</p>}
      {notice && <p role="status">{notice}</p>}
      {last?.state === 'failed' && <p role="alert" className="units-error">{last.said}</p>}
      {error && <p role="alert" className="units-error">{error}</p>}
      {unread && <p role="alert" className="units-error">{unread} <Button size="xs" onClick={load}>Retry</Button></p>}
      {now === 2 && !edits && reached === 3 && read !== rights && <p role="status" className="units-gap">What the unit may do changed since you read it. Read it again before the start.</p>}
      {STEPS.map(([n, name]) => <section key={n} className="units-start-step">
        <h2><button ref={el => { heads.current[n] = el; }} type="button" aria-expanded={now === n} aria-controls={now === n ? `${id}-step-${n}` : undefined} disabled={locked(n) && now !== n} onClick={() => setStep(n)}>
          <span className="units-start-number">{n}</span><span className="units-start-name">{name}</span><span className="units-start-summary">{now === n ? '' : summary[n]}</span>
        </button></h2>
        {now === n && <div id={`${id}-step-${n}`} className="units-start-body">{n === 1 ? work : n === 2 ? rows : last3}</div>}
      </section>)}
    </form>
  </Dialog>;
}
