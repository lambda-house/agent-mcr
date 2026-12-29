// @vitest-environment happy-dom
import { StrictMode, act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { pickDirectory } from '../../utils/tauri';
import UnitRuns from './UnitRuns';
import { definition, shipped } from './fixture';
import { localBinding, type Binding, type Delivery, type Round, type Run, type Status } from './runtime';
import { startIncidentLog } from '../../utils/incidents';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('../../utils/tauri', () => ({ pickDirectory: vi.fn(async () => '/repo') }));

let root: Root;
let host: HTMLDivElement;
let result: unknown;
let revision: string;
let live: string[];
const onOpenSession = vi.fn();
const onLaunched = vi.fn();
const onUnconfirmed = vi.fn();
const status: Status = { revision: 'r', digest: 'abc', charter: 'stable', optedIn: false, approved: false, blockers: [], limitations: ['Local only'], autoMode: 'Whether a root covers the folder', runs: [] };
let remoteBase: string | null;
const work: Binding = { local: false, repository: '/repo', base: 'main', localBuild: 'build', ciEnvironment: 'test' };
const lead: Run = { confirmed: true, runId: 'old', digest: 'before', issue: 'demo/w-2', member: 'supervisor', session: 'previous', head: null };

const button = (label: string) => [...host.querySelectorAll('button')].find(b => b.textContent === label);
const click = (label: string) => act(async () => button(label)!.click());
const type = (input: HTMLInputElement, value: string) => act(async () => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value);
  input.dispatchEvent(new Event('input', { bubbles: true }));
});
const field = (label: string) => host.querySelector<HTMLInputElement>(`#${CSS.escape([...host.querySelectorAll('label')].find(l => l.textContent === label)!.htmlFor)}`);
const asked = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === 'unit_runtime').map(([, args]) => (args as { request: Record<string, unknown> }).request);
const last = () => asked()[asked().length - 1];
const offered = () => [...host.querySelectorAll<HTMLButtonElement>('.units-runs-bases button')];
const settle = () => act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); });
const show = (props: Partial<Parameters<typeof UnitRuns>[0]> = {}) => act(async () => root.render(
  <UnitRuns binding={work} home="/home/me" isLive={id => live.includes(id)} onOpenSession={onOpenSession} onLaunched={onLaunched} onUnconfirmed={onUnconfirmed} {...props}/>));

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  result = status; revision = 'r'; live = []; remoteBase = 'trunk';
  onOpenSession.mockReset(); onLaunched.mockReset(); onUnconfirmed.mockReset();
  vi.mocked(pickDirectory).mockReset().mockResolvedValue('/repo');
  vi.mocked(invoke).mockReset().mockImplementation(async command => {
    switch (command) {
      case 'units_load': return { shipped, yaml: shipped, revision, runtime: true };
      case 'units_preview': return { definition, gaps: [] };
      case 'unit_runtime': return result;
      case 'unit_default_base': return remoteBase;
      default: throw new Error(command);
    }
  });
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it('shows each launch model and effort and reads older rows', async () => {
  result = { ...status, runs: [lead, { ...lead, session: 'second', member: 'engineer', inference: { model: 'sonnet', effort: 'low' } }] };
  await show();
  expect(host.querySelector('.units-run-members')?.textContent).toContain('second · sonnet · low effort');
  expect(host.textContent).toContain('previous');
});

it('reads a project without a task, and offers each recovery only where the records allow it', async () => {
  await show();
  // Opening is the request to see the runs: one check, which asks the person nothing
  expect(asked()).toEqual([expect.objectContaining({ action: 'status', repository: '/repo', base: 'main', localBuild: 'build', ciEnvironment: 'test', revision: 'r', digest: undefined, source: undefined })]);
  expect(host.textContent).toContain('Opt-in required · Approval required');
  expect(host.textContent).toContain('A start or a recovery launch asks for the opt-in and the charter too, in the app’s own question.');
  expect(host.textContent).toContain('No run is recorded for this project.');
  // Said, and nothing is held back for it (MCR-669)
  expect(host.textContent).toContain('For a new run: Whether a root covers the folder');
  expect(host.querySelector('input[placeholder*="Describe"]')).toBeNull();
  // The approval is given with a launch, and nowhere by itself (MCR-795)
  for (const label of ['Opt in…', 'Review charter…']) expect(button(label)).toBeUndefined();
  result = { ...status, optedIn: true, approved: true, blockers: ['Missing role'], runs: [lead] };
  await click('Check project');
  expect(host.textContent).toContain('Missing role');
  // Nothing is started while something blocks
  expect(button('Replace ended lead…')).toBeUndefined();
  result = { ...status, optedIn: true, approved: true, runs: [lead] };
  await click('Check project');
  expect(host.querySelector('.units-run h4')!.textContent).toBe('Run old · demo/w-2');
  expect(host.textContent).toContain('Earlier charter');
  // A lead of an earlier charter is replaced, and starts no one under it
  expect(button('Start engineer…')).toBeUndefined();
  await click('Replace ended lead…');
  expect(last()).toEqual(expect.objectContaining({ action: 'replaceLead', runId: 'old', target: 'previous', digest: 'abc' }));
  const validator = { ...lead, member: 'validator', session: 'review', head: 'a'.repeat(40) };
  result = { ...status, optedIn: true, approved: true, runs: [lead, { ...lead, session: 'new', digest: status.charter }, validator] };
  await click('Check project');
  expect(host.textContent).toContain('lead · previous');
  expect(host.textContent).toContain('validator · review');
  await click('Replace ended validator without verdict…');
  expect(last()).toEqual(expect.objectContaining({ action: 'replaceValidator', runId: 'old', target: 'review', head: validator.head }));
});

it('checks or closes an unconfirmed launch before anything else starts in its run', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, confirmed: false, digest: status.charter }] };
  await show();
  expect(host.textContent).toContain('Launch unconfirmed');
  // Recovery is open where a launch waits for it, and links to no session nobody confirmed
  expect(host.querySelector<HTMLDetailsElement>('.units-recovery')!.open).toBe(true);
  expect(button('lead · previous')!.disabled).toBe(true);
  expect(button('Start engineer…')).toBeUndefined();
  expect(button('Replace ended lead…')).toBeUndefined();
  await click('Close missing launch…');
  expect(last()).toEqual(expect.objectContaining({ action: 'closeMissing', runId: 'old', target: 'previous' }));
  await click('Check unconfirmed launch…');
  expect(last()).toEqual(expect.objectContaining({ action: 'reconcile', runId: 'old', target: 'previous' }));
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, confirmed: false, closed: true, digest: status.charter }] };
  await click('Check project');
  expect(host.textContent).toContain('Missing launch closed');
  expect(button('Close missing launch…')).toBeUndefined();
});

it('keeps manual validation under Recovery, for a full commit the person chooses', async () => {
  live = ['previous'];
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await show();
  const recovery = host.querySelector<HTMLDetailsElement>('.units-recovery')!;
  // Closed until asked for: the lead does these itself
  expect(recovery.open).toBe(false);
  expect(recovery.querySelector('summary')!.textContent).toBe('Recovery');
  expect(recovery.textContent).toContain('Manual validation is recovery for a commit you choose. The lead asks for each review itself.');
  for (const label of ['Replace ended lead…', 'Start engineer…', 'Start validator…']) expect(recovery.contains(button(label)!)).toBe(true);
  expect(button('Start validator…')!.disabled).toBe(true);
  const commit = host.querySelector<HTMLInputElement>('input[aria-label="Commit to validate in run old"]')!;
  await type(commit, 'abc123');
  expect(button('Start validator…')!.disabled).toBe(true);
  await type(commit, 'c'.repeat(40));
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }], started: { runId: 'old', member: 'validator', session: 'review-2', willAsk: ['trust', 'no_root', 'operator_reviews', 'sandbox_plain'] } };
  await click('Start validator…');
  expect(last()).toEqual(expect.objectContaining({ action: 'validate', runId: 'old', head: 'c'.repeat(40), digest: 'abc' }));
  // The list is read again; the dialog stays and no focus moves
  expect(onLaunched).toHaveBeenCalledTimes(1);
  expect(onOpenSession).not.toHaveBeenCalled();
  expect(host.textContent).toContain('Started the validator as review-2. Folder trust was not recorded.');
  for (const phrase of ['No auto-mode root', 'Codex sends approvals to you', 'plain sandbox']) expect(host.textContent).toContain(phrase);
  await click('Start engineer…');
  expect(last()).toEqual(expect.objectContaining({ action: 'engineer', runId: 'old' }));
  // A member the list holds can be shown
  await click('lead · previous');
  expect(onOpenSession).toHaveBeenCalledWith('previous');
});

it('starts no member while none can start, and still closes, checks and revokes', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }, { ...lead, runId: 'lost', session: 'gone', confirmed: false, digest: status.charter }] };
  await show({ unavailable: agent => agent === 'claude' ? 'Claude Code is not installed.' : '' });
  expect(host.textContent).toContain('Claude Code is not installed.');
  for (const label of ['Replace ended lead…', 'Start engineer…']) expect(button(label)!.disabled).toBe(true);
  for (const label of ['Check unconfirmed launch…', 'Close missing launch…', 'Revoke opt-in…', 'Check project']) expect(button(label)!.disabled).toBe(false);
  // The latest run first
  expect([...host.querySelectorAll('.units-run')].map(run => run.getAttribute('aria-label'))).toEqual(['Run lost', 'Run old']);
});

it.each(['CI', 'Check command', 'Neither CI nor check command'])('shows the merge check recorded by members · %s', async mergeCheck => {
  const head = 'a'.repeat(40);
  const base = 'b'.repeat(40);
  const command = mergeCheck === 'Check command' ? { passed: true, base } : undefined;
  const delivery: Delivery = { runId: lead.runId, pullRequest: 7, head, checked: head, merged: null, mergeCheck,
    checkCommand: command && 'make  test', open: {}, followUps: {},
    rounds: [{ round: 1, validator: 'v1', head, verdict: 'approve', resolved: [], findings: [], command }] };
  result = { ...status, runs: [lead], delivery: [delivery] };
  await show();
  expect(host.textContent).toContain('Merge check · ' + mergeCheck);
  if (command) {
    expect(host.textContent).toContain('make  test');
    expect(host.textContent).toContain(`Check command passed on ${head} · base ${base}`);
  }
});

it('shows what a run recorded: the pull request, each verdict with its findings, and the merge', async () => {
  const mine = { ...lead, runId: 'abcdef0123456789', digest: status.charter, session: 'lead' };
  const delivery = { runId: mine.runId, pullRequest: 7, head: 'b'.repeat(40), ready: [], checked: null as string | null, merged: null as string | null,
    rounds: [{ round: 1, validator: 'v1', head: 'a'.repeat(40), verdict: 'request-changes', resolved: [],
      findings: [{ id: '1.1', severity: 'P1', title: '<b>Loses data</b>', where: 'src/a.rs:3' }, { id: '1.2', severity: 'P3', title: 'Slow list', where: 'src/b.rs' }] },
    { round: 2, validator: 'v2', head: 'b'.repeat(40), verdict: 'approve', resolved: ['1.1'], findings: [] }],
    open: { '1.2': 'P3' }, followUps: { '1.2': 'jira:MCR-2' } };
  result = { ...status, optedIn: true, approved: true, runs: [mine], delivery: [{ ...delivery, runId: 'other', pullRequest: null, rounds: [] }, delivery] };
  await show();
  const shown = host.querySelectorAll('.units-delivery');
  expect(shown).toHaveLength(1);
  const text = shown[0].textContent!;
  expect(text).toContain('Run abcdef01 · Pull request #7 · the members\' own word, not verified');
  expect(text).toContain('Round 1 · request-changes · aaaaaaaaaaaa · validator v1');
  // A validator's words are text, never markup
  expect(text).toContain('1.1 · P1 · <b>Loses data</b> · src/a.rs:3');
  expect(shown[0].querySelector('b')).toBeNull();
  expect(text).toContain('Round 2 · approve');
  expect(text).toContain('Resolved: 1.1');
  expect(text).toContain('Open: 1.2 (P3, filed as jira:MCR-2)');
  result = { ...status, optedIn: true, approved: true, runs: [mine], delivery: [{ ...delivery, checked: 'b'.repeat(40) }] };
  await click('Check project');
  expect(host.textContent).toContain('Merge allowed for bbbbbbbbbbbb');
  result = { ...status, optedIn: true, approved: true, runs: [mine], delivery: [{ ...delivery, checked: 'b'.repeat(40), merged: 'c'.repeat(40) }] };
  await click('Check project');
  expect(host.textContent).toContain('Merged as cccccccccccc');
});

it('shows what a run has to meet, how it was judged, and that its item changed (MCR-796)', async () => {
  const mine = { ...lead, runId: 'abcdef0123456789', digest: status.charter, session: 'lead' };
  const approved = { version: 1, criteria: ['<b>The sum is right</b>', 'It is fast'], reason: null, by: null, at: null };
  const plan = { version: 1, criteria: [{ n: 1, text: '<b>The sum is right</b>' }, { n: 2, text: 'It is fast' }], scopeIn: ['The sum'], scopeOut: ['The page'], versions: [approved] };
  const item = { read: true, changes: 1, unread: { digest: 'd'.repeat(64), at: 1 } as { digest: string; at: number } | null, unchecked: null as string | null };
  const delivery: Delivery = { runId: mine.runId, pullRequest: null, head: null, ready: [], checked: null, merged: null, rounds: [], open: {}, followUps: {}, plan, item, afterApproval: { item: false, criteria: false } };
  const now = async (more: Partial<Delivery>) => {
    result = { ...status, optedIn: true, approved: true, runs: [mine], delivery: [{ ...delivery, ...more }] };
    await (host.querySelector('.units-delivery') ? click('Check project') : show());
    return host.querySelector('.units-delivery')!.textContent!;
  };
  // Before any verdict, and the words as text
  let text = await now({});
  expect(text).toContain('Criteria, version 1, approved by you with the start');
  expect(text).toContain('In scope: The sum');
  expect(text).toContain('Out of scope: The page');
  expect([...host.querySelectorAll('.units-criteria li')].map(li => li.textContent)).toEqual(['<b>The sum is right</b>', 'It is fast']);
  expect(host.querySelector('.units-delivery b')).toBeNull();
  expect(text).toContain('The merge check refuses until it does.');
  expect(text).not.toMatch(/signed in differently|not looked at/);
  text = await now({ item: { ...item, unread: { digest: 'd'.repeat(64), at: 1, elsewhere: true }, notLooked: 'memory was <i>not</i> connected' } });
  expect(text).toContain('Memory is signed in differently than at the start of this run, so it can be another item.');
  expect(text).toContain('Work item not looked at now, so a change since the last look is not shown: memory was <i>not</i> connected.');

  // A scope the operator approved without criteria (MCR-822)
  text = await now({ plan: { version: null, criteria: [], scopeIn: ['The sum'], scopeOut: [], versions: [] } });
  expect(text).toContain('In scope: The sum');
  expect(text).toContain('No criteria yet: the lead records them first.');
  expect(text).not.toContain('Out of scope');

  // The operator's criteria corrected by the lead: the reason, and the first version below it
  const corrected = { ...plan, version: 2, criteria: [{ n: 1, text: 'The sum is right' }], versions: [approved, { version: 2, criteria: ['The sum is right'], reason: 'Speed is <i>later</i>', by: 'lead', at: 2 }] };
  const rounds: Round[] = [{ round: 1, validator: 'v1', head: 'a'.repeat(40), verdict: 'approve', findings: [], resolved: [], plan: 1,
    results: [{ n: 1, result: 'met' }, { n: 2, result: 'not-checked' }], omits: ['<u>The old page</u>'] }];
  text = await now({ plan: corrected, rounds, item: { ...item, unread: null }, afterApproval: { item: true, criteria: true } });
  expect(text).toContain('The lead corrected the criteria you approved. Reason: Speed is <i>later</i>');
  const first = host.querySelector('.units-delivery details')!;
  expect(first.textContent).toContain('Version 1, approved by you with the start');
  expect(first.textContent).toContain('It is fast');
  expect(text).toContain('Criteria, version 1: 1 met, 2 not checked');
  expect(text).toContain('Left out by the criteria: <u>The old page</u>');
  expect(host.querySelector('.units-delivery i, .units-delivery u')).toBeNull();
  expect(text).toContain('The work item changed after the latest approval.');
  expect(text).toContain('The criteria were corrected after the latest approval');
  expect(text).not.toContain('has not recorded that it read');

  text = await now({ checked: 'a'.repeat(40), item: { read: true, changes: 0, unread: null, unchecked: 'memory was not connected' } });
  expect(text).toContain('Work item not checked at the merge check: memory was not connected.');
  text = await now({ item: { read: false, changes: 0, unread: null, unchecked: null } });
  expect(text).toContain('Agent MCR does not read Jira');
  // A run of an earlier build has none of it
  text = await now({ plan: null, item: null, pullRequest: 7, afterApproval: undefined });
  expect(text).not.toMatch(/Criteria|work item|Jira/);
});

it('shows a local run\'s tested branch and commit after its sessions are gone', async () => {
  const done = { ...lead, runId: 'local-run-1', digest: status.charter, issue: 'Fix addition', session: 'ended-lead' };
  result = { ...status, optedIn: true, approved: true, runs: [done], delivery: [{
    runId: done.runId, pullRequest: null, head: null, checked: null, merged: null, open: {}, followUps: {},
    ready: [{ branch: 'unit-engineer', head: 'a'.repeat(40) }],
    rounds: [{ round: 1, validator: 'v1', head: 'a'.repeat(40), verdict: 'approve', resolved: [], findings: [] }],
  }] };
  await show({ binding: localBinding('/repo', 'main') });
  expect(asked()[0]).toEqual(expect.objectContaining({ action: 'status', local: true, repository: '/repo', base: 'main' }));
  const text = host.querySelector('.units-run')!.textContent!;
  expect(text).toContain('Run local-ru · Fix addition');
  expect(text).toContain('Run local-ru · Local review · the members\' own word, not verified');
  expect(text).toContain(`Tested unit-engineer · ${'a'.repeat(40)}`);
  expect(text).toContain('Round 1 · approve · aaaaaaaaaaaa · validator v1');
  // A session that left the list is named and not linked
  expect(button('lead · ended-lead')!.disabled).toBe(true);
  expect(button('lead · ended-lead')!.title).toBe('This session has ended and left the list');
});

it('keeps launches unavailable across revocation, failed recovery and verified restore', async () => {
  vi.mocked(invoke).mockImplementation(async command => {
    switch (command) {
      case 'units_load': return { shipped, yaml: shipped, revision, runtime: true };
      case 'units_preview': return { definition, gaps: [] };
      default: throw 'Units history damaged';
    }
  });
  await show();
  expect(host.querySelector('[role=alert]')!.textContent).toBe('Units history damaged');
  // Damaged history can still be revoked: no approval or status is needed for it
  vi.mocked(invoke).mockResolvedValueOnce({ revision: 'r', recovery: { digest: 'receipt', backup: 'unit-test.backup' } });
  await click('Revoke opt-in…');
  expect(last()).toEqual(expect.objectContaining({ action: 'revoke', digest: undefined }));
  expect(host.textContent).toContain('unit-test.backup');
  expect(button('Revoke opt-in…')).toBeUndefined();
  vi.mocked(invoke).mockRejectedValueOnce('Wrong backup');
  await click('Restore verified history…');
  expect(host.textContent).toContain('Wrong backup');
  expect(button('Replace ended lead…')).toBeUndefined();
  // The receipt stays: the restore is offered again
  vi.mocked(invoke).mockResolvedValueOnce({ revision: 'r', restored: true });
  await click('Restore verified history…');
  expect(last()).toEqual(expect.objectContaining({ action: 'recover', digest: 'receipt', repository: '/repo' }));
  expect(host.textContent).toContain('History restored. Check the project again: the next launch asks for the opt-in and the charter.');
  expect(button('Replace ended lead…')).toBeUndefined();
  vi.mocked(invoke).mockImplementation(async command => command === 'unit_runtime' ? { ...status, runs: [lead] } : { shipped, yaml: shipped, revision, runtime: true });
  await click('Check project');
  expect(button('Replace ended lead…')).toBeDefined();
});

// MCR-795: a run keeps its way on when the approval is gone, and the app's question names what it gives
it('offers a recovery launch without an approval, says that its question asks for it, and names who loses the tool', async () => {
  result = { ...status, runs: [{ ...lead, digest: status.charter }], loses: [{ runId: 'd'.repeat(32), issue: 'jira:MCR-7' }], regains: [{ runId: 'e'.repeat(32), issue: 'jira:MCR-8' }] };
  await show();
  expect(host.textContent).toContain('Still open under this charter: run eeeeeeee for jira:MCR-8. Once a launch gives the approval, also a start for another issue, their members have the unit tool again.');
  expect(host.textContent).toContain('Still open under another base, setting or charter: run dddddddd for jira:MCR-7.');
  await click('Replace ended lead…');
  expect(last()).toEqual(expect.objectContaining({ action: 'replaceLead', runId: 'old', digest: 'abc' }));
  // Nothing in the request claims an approval
  expect(Object.keys(last()).filter(part => ['consent', 'approved', 'optedIn'].includes(part))).toEqual([]);
  result = { ...status, optedIn: true, runs: [] };
  await click('Check project');
  expect(host.textContent).toContain('A start or a recovery launch asks for the charter too');
  expect(host.textContent).not.toContain('Still open under');
});

// MCR-663: the receipt offered belongs to one project's history. Any other project named here has its own
describe('a recovery offer (MCR-663)', () => {
  const offer = { revision: 'r', recovery: { digest: 'receipt', backup: 'unit-test.backup' } };
  const gone = () => {
    expect(button('Restore verified history…')).toBeUndefined();
    expect(host.textContent).not.toContain('unit-test.backup');
    expect(asked().some(request => request.action === 'recover')).toBe(false);
  };
  beforeEach(() => {
    vi.mocked(invoke).mockImplementation(async command => {
      switch (command) {
        case 'units_load': return { shipped, yaml: shipped, revision, runtime: true };
        case 'units_preview': return { definition, gaps: [] };
        default: throw 'Units history damaged';
      }
    });
  });

  it.each([
    ['the base branch', () => type(field('Base branch')!, 'release')],
    ['the local build', () => type(field('Local build')!, 'make')],
    ['the CI environment', () => type(field('CI environment')!, 'staging')],
    ['the mode', () => click('Local')],
    ['the repository', async () => { vi.mocked(pickDirectory).mockResolvedValueOnce('/other'); await click('Change…'); }],
  ])('is taken back once %s changes', async (_, change) => {
    await show();
    vi.mocked(invoke).mockResolvedValueOnce(offer);
    await click('Revoke opt-in…');
    expect(button('Restore verified history…')).toBeDefined();
    await change();
    gone();
  });

  it('is not made for a folder picked while the answer was on its way', async () => {
    await show();
    // The form is closed while a request runs. A picker opened before it is the one way left to change the project
    let pick = (_: string) => {};
    let answer = (_: unknown) => {};
    vi.mocked(pickDirectory).mockImplementationOnce(() => new Promise(resolve => { pick = resolve; }));
    await click('Change…');
    vi.mocked(invoke).mockImplementationOnce(() => new Promise(resolve => { answer = resolve; }));
    await click('Revoke opt-in…');
    expect(last()).toEqual(expect.objectContaining({ action: 'revoke', repository: '/repo' }));
    await act(async () => pick('/other'));
    await act(async () => answer(offer));
    gone();
  });
});

it('offers to revoke a consent that was given for other settings', async () => {
  result = { ...status, consent: true };
  await show();
  expect(host.textContent).toContain('Opt-in required');
  result = status;
  await click('Revoke opt-in…');
  expect(last()).toEqual(expect.objectContaining({ action: 'revoke', repository: '/repo' }));
  // With nothing saved there is nothing to withdraw
  await click('Check project');
  expect(button('Revoke opt-in…')).toBeUndefined();
});

it('revokes a project\'s opt-in with no live member and no task', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await show();
  result = status;
  await click('Revoke opt-in…');
  expect(last()).toEqual(expect.objectContaining({ action: 'revoke', repository: '/repo', digest: undefined }));
  expect(host.textContent).toContain('Project opt-in revoked.');
  expect(host.querySelector('.units-run')).toBeNull();
  // A no changes nothing
  result = { ...status, optedIn: true };
  await click('Check project');
  vi.mocked(invoke).mockRejectedValueOnce('Cancelled');
  await click('Revoke opt-in…');
  expect(host.textContent).toContain('Cancelled. Nothing was changed.');
  expect(host.textContent).toContain('Project opted in');
});

// Defensive only: the service refuses a revision saved over with STALE ('reads the saved unit again after a refusal…') and never answers under another one
it('acts on nothing of a success under another saved revision, which the service does not send', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await show();
  revision = 'newer';
  result = { ...status, revision: 'newer', optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await click('Start engineer…');
  expect(host.textContent).toContain('The saved unit changed. Check the project again: the next launch asks for the approval of the changed charter.');
  expect(host.querySelector('.units-run')).toBeNull();
  expect(onLaunched).not.toHaveBeenCalled();
  await click('Check project');
  expect(last()).toEqual(expect.objectContaining({ action: 'status', revision: 'newer' }));
  expect(host.querySelector('.units-run')).not.toBeNull();
});

it('shows a member\'s run with the binding the service recorded, and takes the picker only for that folder', async () => {
  const other = { ...lead, runId: 'second', session: 'other-lead', digest: status.charter };
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }, other] };
  await show({ run: 'old' });
  // The binding is read, not edited
  expect(host.querySelector('input:not([aria-label^="Commit"])')).toBeNull();
  expect(host.querySelector('[aria-label="Run mode"]')).toBeNull();
  expect(host.textContent).toContain('demo/w-2');
  // Its own run alone, until the rest is asked for
  expect([...host.querySelectorAll('.units-run')].map(run => run.getAttribute('aria-label'))).toEqual(['Run old']);
  await click('All runs of this project (2)');
  expect(host.querySelectorAll('.units-run')).toHaveLength(2);
  vi.mocked(pickDirectory).mockResolvedValueOnce('/elsewhere');
  await click('Change…');
  expect(host.querySelector('[role=alert]')!.textContent).toBe('This run belongs to /repo. Choose that folder.');
  expect(host.querySelector('.units-launch-value code')!.getAttribute('title')).toBe('/repo');
  // Access that lapsed is given again by the picker, for the same folder, and the check is asked again
  const before = asked().length;
  await click('Change…');
  expect(asked().length).toBe(before + 1);
  expect(last()).toEqual(expect.objectContaining({ action: 'status', repository: '/repo' }));
});

it('asks for a Work unit explicitly when a folder alone is known', async () => {
  await show({ binding: localBinding('/repo', 'main') });
  expect(host.querySelector('[aria-pressed=true]')!.textContent).toBe('Local');
  await click('Work unit');
  // Nothing is asked with half a binding
  expect(button('Check project')!.disabled).toBe(true);
  const fields = [...host.querySelectorAll('label')].map(l => l.textContent);
  expect(fields).toEqual(['Base branch', 'Local build', 'CI environment']);
});

// MCR-794
it('offers a Work unit the remote’s own branch, never the one the folder is on, which Local has again', async () => {
  await show({ binding: localBinding('/repo', 'feature/x') });
  await click('Work unit'); await settle();
  expect(field('Base branch')!.value).toBe('trunk');
  await click('Local');
  expect(field('Base')!.value).toBe('feature/x');
});

it('says to write the base where the checkout does not name the remote’s own', async () => {
  remoteBase = null;
  await show({ binding: localBinding('/repo', 'feature/x') });
  await click('Work unit'); await settle();
  expect(field('Base branch')!.value).toBe('');
  expect(host.textContent).toContain('This checkout does not say which branch its remote calls its own.');
});

it('shows the commit a Work unit’s check fetched, and names none in a request', async () => {
  const base = { commit: 'a1b2c3d4e5f6'.padEnd(40, '0'), date: '2026-12-27T10:00:00+01:00', subject: '<b>Merge</b> one', behind: 3 };
  await show();
  result = { ...status, base };
  await click('Check project');
  expect(host.textContent).toContain('A new run starts froma1b2c3d4e5f6 of 2026-12-27T10:00:00+01:00: <b>Merge</b> one. This checkout’s own main is 3 commits behind it.');
  // A step's answer names no commit: the check's stays
  result = { ...status, runs: [{ ...lead, confirmed: false }] };
  await show({ fresh: 1 }); await settle();
  await click('Check unconfirmed launch…');
  expect(host.textContent).toContain('a1b2c3d4e5f6');
  expect(JSON.stringify(asked())).not.toContain('a1b2c3d4e5f6');
});

it('fetches only for the button: not when it opens, and not when it reads the runs again (MCR-794)', async () => {
  const base = { commit: 'a1b2c3d4e5f6'.padEnd(40, '0'), date: '2026-12-27T10:00:00+01:00', subject: 'One', behind: 0 };
  const unchecked = 'A new run starts fromNot checked yet. Check project asks the remote for main.';
  await show(); await settle();
  await show({ fresh: 1 }); await settle();
  expect(asked().map(r => [r.action, r.fetch])).toEqual([['status', undefined], ['status', undefined]]);
  expect(host.textContent).toContain(unchecked);
  result = { ...status, base };
  await click('Check project');
  expect(last()).toEqual(expect.objectContaining({ action: 'status', fetch: true }));
  expect(host.textContent).not.toContain('Not checked yet');
  // The runs read again keep what the check said
  result = status;
  await show({ fresh: 2 }); await settle();
  expect(last().fetch).toBeUndefined();
  expect(host.textContent).toContain('a1b2c3d4e5f6');
  // A check that could not fetch leaves no commit of an earlier one
  result = { ...status, blockers: ['The remote did not answer'] };
  await click('Check project');
  expect(host.textContent).toContain('The remote did not answer');
  expect(host.textContent).not.toContain('starts from');
  expect(asked().filter(r => r.fetch)).toHaveLength(2);
});

it('asks for no fetch in a Local project (MCR-794)', async () => {
  await show({ binding: localBinding('/repo', 'main') });
  await click('Check project');
  expect(asked().map(r => [r.action, 'fetch' in r])).toEqual([['status', false], ['status', false]]);
  expect(host.textContent).not.toContain('starts from');
});

it('names the branch the remote calls its own now only where it is another one (MCR-794)', async () => {
  const base = { commit: 'a1b2c3d4e5f6'.padEnd(40, '0'), date: '2026-12-27T10:00:00+01:00', subject: 'One', behind: 0 };
  await show();
  for (const own of ['main', null]) {
    result = { ...status, base: { ...base, own } };
    await click('Check project');
    expect(host.textContent).not.toContain('its own branch now');
  }
  result = { ...status, base: { ...base, own: 'trunk' } };
  await click('Check project');
  expect(host.textContent).toContain('The remote calls trunk its own branch now, not main.');
  expect(field('Base branch')!.value).toBe('main');
});

it('takes no late answer for the base after Work, Local and Work again (MCR-794)', async () => {
  const answers: ((base: string) => void)[] = [];
  const usual = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation((command, args) => command === 'unit_default_base'
    ? new Promise(give => answers.push(give as (base: string) => void)) : usual(command, args));
  await show({ binding: localBinding('/repo', 'feature/x') });
  await click('Work unit'); await click('Local'); await click('Work unit');
  await act(async () => answers[0]('stale')); await settle();
  expect(field('Base branch')!.value).toBe('');
  await act(async () => answers[1]('trunk')); await settle();
  expect(field('Base branch')!.value).toBe('trunk');
});

it('gives Local no branch of a repository chosen before (MCR-794)', async () => {
  await show({ binding: localBinding('/repo', 'feature/x') });
  await click('Work unit'); await settle();
  vi.mocked(pickDirectory).mockResolvedValueOnce('/other');
  await click('Change…'); await settle();
  await click('Local');
  expect(field('Base')!.value).toBe('');
});

it('lists a run of an earlier build’s base name to read only (MCR-794)', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, past: true }, { ...lead, runId: 'new', session: 'now', digest: status.charter }] };
  await show();
  const [now, past] = [...host.querySelectorAll('.units-run')];
  expect(past.textContent).toContain('It is here to read: nothing starts in it.');
  expect(past.textContent).not.toContain('unconfirmed');
  expect(past.querySelector('details')).toBeNull();
  expect(now.querySelector('details')).not.toBeNull();
  expect(now.textContent).not.toContain('here to read');
});

it('offers only the close of an unconfirmed launch in a run of an earlier build’s base name (MCR-794)', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, past: true, confirmed: false }] };
  await show();
  const run = host.querySelector('.units-run')!;
  expect(run.textContent).toContain('Its unconfirmed launch holds the task until you close it under Recovery.');
  expect(run.textContent).toContain('close it in Live or choose Settings → Harnesses → Forget ended sessions first.');
  expect(run.querySelector('details')!.open).toBe(true);
  expect([...run.querySelectorAll('details button')].map(b => b.textContent)).toEqual(['Close missing launch…']);
  await click('Close missing launch…');
  expect(asked().slice(-1)[0]).toMatchObject({ action: 'closeMissing', runId: lead.runId, target: lead.session });
});

it('reads the saved unit again after a refusal, so the next check names the revision saved now', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await show();
  // Saved again elsewhere: the service refuses the old revision, and never answers under the new one
  revision = 'newer';
  vi.mocked(invoke).mockImplementationOnce(async () => { throw 'The repository, its remote, the preset or the roles changed. Review the current charter again.'; });
  await click('Start engineer…');
  expect(host.querySelector('[role=alert]')!.textContent).toContain('The repository, its remote, the preset or the roles changed.');
  expect(host.querySelector('.units-run')).toBeNull();
  expect(onLaunched).not.toHaveBeenCalled();
  result = { ...status, revision: 'newer', optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await click('Check project');
  expect(last()).toEqual(expect.objectContaining({ action: 'status', revision: 'newer' }));
  expect(host.querySelector('[role=alert]')).toBeNull();
  expect(host.querySelector('.units-run')).not.toBeNull();
  // Revoking stays possible after a refusal, under the revision saved now
  vi.mocked(invoke).mockImplementationOnce(async () => { throw 'History cannot be read'; });
  await click('Check project');
  await click('Revoke opt-in…');
  expect(last()).toEqual(expect.objectContaining({ action: 'revoke', revision: 'newer' }));
});

it('tells the host of a member\'s launch that failed after the view was left, and of nothing else (MCR-671)', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  const late = async (label: string, reason: string) => {
    await show();
    let refuse!: (reason: unknown) => void;
    vi.mocked(invoke).mockImplementationOnce(() => new Promise((_, no) => { refuse = no; }));
    await act(async () => { button(label)!.click(); });
    await act(async () => root.unmount());
    await act(async () => refuse(reason));
    root = createRoot(host);
  };
  await late('Start engineer…', 'The runner did not answer. Unit launch unconfirmed. Check Live for eng-1 before proceeding.');
  expect(onUnconfirmed).toHaveBeenCalledTimes(1);
  expect(onUnconfirmed).toHaveBeenCalledWith('The runner did not answer. Unit launch unconfirmed. Check Live for eng-1 before proceeding. Nothing is started twice: open Unit runs for /repo to check the launch.');
  expect(last()).toEqual(expect.objectContaining({ action: 'engineer' }));
  // A no in the app's dialog started nothing, and a revocation is no launch
  await late('Start engineer…', 'Cancelled');
  await late('Revoke opt-in…', 'The service did not answer');
  expect(onUnconfirmed).toHaveBeenCalledTimes(1);
  // While the view is shown it says so itself
  await show();
  vi.mocked(invoke).mockRejectedValueOnce('The runner did not answer.');
  await click('Start engineer…');
  expect(host.querySelector('[role=alert]')!.textContent).toContain('The runner did not answer.');
  expect(onUnconfirmed).toHaveBeenCalledTimes(1);
});

// A launch asked for while the folder picker is open, which fails after the picker gave another folder
const lateUnder = async (folder: string, reason: string) => {
  let pick!: (folder: string) => void;
  vi.mocked(pickDirectory).mockImplementationOnce(() => new Promise(yes => { pick = yes; }));
  await act(async () => { button('Change…')!.click(); });
  let refuse!: (reason: unknown) => void;
  vi.mocked(invoke).mockImplementationOnce(() => new Promise((_, no) => { refuse = no; }));
  await act(async () => { button('Start engineer…')!.click(); });
  await act(async () => pick(folder));
  await act(async () => refuse(reason));
};
const alerts = () => [...host.querySelectorAll('[role=alert]')].map(a => a.textContent);

it('says in the view that a member\'s launch failed when another folder was picked under it, and for which folder (MCR-671)', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await show();
  await lateUnder('/home/me/other', 'The runner did not answer. Unit launch unconfirmed. Check Live for eng-1 before proceeding.');
  expect(alerts()).toEqual(['The runner did not answer. Unit launch unconfirmed. Check Live for eng-1 before proceeding. Nothing is started twice: check /repo, where the launch was asked for. Dismiss']);
  expect(onUnconfirmed).not.toHaveBeenCalled();
  expect(asked().filter(r => r.action === 'engineer')).toHaveLength(1);
  // It is about the launch's folder, not the one shown now: that one was never checked, and nothing offers to revoke its opt-in
  expect(button('Revoke opt-in…')).toBeUndefined();
  // A second one is said beside the first, and each goes when dismissed
  await click('Check project');
  expect(alerts()).toHaveLength(1);
  await lateUnder('/third', 'The service did not answer.');
  expect(alerts()).toEqual([
    'The runner did not answer. Unit launch unconfirmed. Check Live for eng-1 before proceeding. Nothing is started twice: check /repo, where the launch was asked for. Dismiss',
    'The service did not answer. Nothing is started twice: check ~/other, where the launch was asked for. Dismiss']);
  await act(async () => host.querySelector<HTMLButtonElement>('[role=alert] button')!.click());
  expect(alerts()).toEqual(['The service did not answer. Nothing is started twice: check ~/other, where the launch was asked for. Dismiss']);
});

it('says it in the view under Strict Mode too, where the first mount is taken down and made again (MCR-671)', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await act(async () => root.render(<StrictMode>
    <UnitRuns binding={work} home="/home/me" isLive={id => live.includes(id)} onOpenSession={onOpenSession} onLaunched={onLaunched} onUnconfirmed={onUnconfirmed}/>
  </StrictMode>));
  await lateUnder('/other', 'The runner did not answer.');
  expect(alerts()).toEqual(['The runner did not answer. Nothing is started twice: check /repo, where the launch was asked for. Dismiss']);
  expect(onUnconfirmed).not.toHaveBeenCalled();
});

it.each([
  ['the preset does not parse', () => ({ error: 'members: expected a map' }), 'Error: The saved unit cannot be read: members: expected a map'],
  ['the preset file cannot be loaded', null, 'The preset file is locked'],
])('withdraws an opt-in while the saved unit cannot be read (%s), and offers nothing that starts or approves (MCR-671)', async (_, preview, why) => {
  vi.mocked(invoke).mockImplementation(async command => {
    switch (command) {
      case 'units_load': if (!preview) throw 'The preset file is locked'; return { shipped, yaml: shipped, revision, runtime: true };
      case 'units_preview': return preview!();
      case 'unit_runtime': if (typeof result === 'string') throw result; return result;
      default: throw new Error(command);
    }
  });
  await show();
  expect(alerts()).toEqual([why]);
  // Nothing was asked of the runtime, and nothing that needs the unit is offered
  expect(asked()).toEqual([]);
  expect([...host.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Change…', 'Local', 'Work unit', 'Check project', 'Revoke opt-in…']);
  expect(button('Revoke opt-in…')!.disabled).toBe(false);
  // The service decides whether there is an opt-in to withdraw, and its refusal is said
  result = 'Units state unavailable';
  await click('Revoke opt-in…');
  expect(asked()).toEqual([expect.objectContaining({ action: 'revoke', repository: '/repo', revision: '', digest: undefined })]);
  expect(alerts()).toEqual(['Units state unavailable']);
  // As the service answers a withdrawal: under the revision the request named
  result = { revision: '', optedIn: false, approved: false, runs: [] };
  await click('Revoke opt-in…');
  expect(host.textContent).toContain('Project opt-in revoked.');
  expect(asked().map(r => r.action)).toEqual(['revoke', 'revoke']);
  expect(onLaunched).not.toHaveBeenCalled();
});

it('points to Replace ended lead once a lead\'s missing launch is closed, and to nothing for a run that has a lead (MCR-671)', async () => {
  const approved = { ...status, optedIn: true, approved: true };
  const missing = { ...lead, digest: status.charter, confirmed: false };
  result = { ...approved, blockers: ['Check the unconfirmed launch before starting another session'], runs: [missing] };
  await show();
  const hint = () => host.querySelector('.units-run [role=status]')?.textContent;
  expect(hint()).toBeUndefined();
  result = { ...approved, runs: [{ ...missing, closed: true }] };
  await click('Close missing launch…');
  expect(hint()).toBe('This run has no lead: its launch was closed as missing. To continue its task, use Replace ended lead… under Recovery.');
  // Recovery is shown open, with the way on in it
  const recovery = host.querySelector<HTMLDetailsElement>('.units-recovery')!;
  expect(recovery.open).toBe(true);
  expect(recovery.contains(button('Replace ended lead…')!)).toBe(true);
  expect(button('Replace ended lead…')!.disabled).toBe(false);
  // While something still stands in the way of a launch, it says what the replacement waits for
  result = { ...approved, blockers: ['Missing role'], runs: [{ ...missing, closed: true }] };
  await click('Check project');
  expect(hint()).toBe('This run has no lead: its launch was closed as missing. Replace ended lead… under Recovery continues its task once nothing blocks.');
  expect(button('Replace ended lead…')).toBeUndefined();
  // A replacement is the run's lead: nothing points anywhere, and Recovery is closed again
  const next: Run = { ...lead, digest: status.charter, session: 'next', replaces: 'previous' };
  result = { ...approved, runs: [{ ...missing, closed: true }, next], started: { runId: 'old', member: 'supervisor', session: 'next' } };
  await click('Check project');
  expect(hint()).toBeUndefined();
  expect(host.querySelector<HTMLDetailsElement>('.units-recovery')!.open).toBe(false);
  // A validator's closed launch leaves the run its lead
  result = { ...approved, runs: [{ ...lead, digest: status.charter }, { ...lead, digest: status.charter, member: 'validator', session: 'review-1', head: 'c'.repeat(40), confirmed: false, closed: true }] };
  await click('Check project');
  expect(hint()).toBeUndefined();
});

it('says whether an engineer recorded the commit chosen for manual validation as built and tested (MCR-671)', async () => {
  const run = { ...lead, digest: status.charter };
  const delivery = { runId: 'old', pullRequest: null, head: null, rounds: [], open: {}, followUps: {}, checked: null, merged: null, ready: [{ branch: 'unit-eng-1', head: 'a'.repeat(40) }] };
  result = { ...status, optedIn: true, approved: true, runs: [run], delivery: [delivery] };
  await show();
  const commit = () => host.querySelector<HTMLInputElement>('input[aria-label="Commit to validate in run old"]')!;
  const said = () => host.querySelector('.units-recovery-commit [role=status]');
  // Nothing is said of what is no full commit id yet
  expect(said()).toBeNull();
  await type(commit(), 'a'.repeat(39));
  expect(said()).toBeNull();
  await type(commit(), 'a'.repeat(40));
  expect(said()!.textContent).toBe('An engineer recorded this commit as built and tested on unit-eng-1.');
  expect(said()!.className).toBe('');
  await type(commit(), 'b'.repeat(40));
  expect(said()!.textContent).toBe('No engineer recorded this commit as built and tested. A validator started here reviews it without that record.');
  expect(said()!.className).toBe('units-gap');
  // The choice stays the person's: the service decides the launch
  expect(button('Start validator…')!.disabled).toBe(false);
  // A run with no record at all says the same; an answer that holds no such list says nothing either way
  result = { ...status, optedIn: true, approved: true, runs: [run], delivery: [{ ...delivery, ready: [] }] };
  await click('Check project');
  expect(said()!.className).toBe('units-gap');
  result = { ...status, optedIn: true, approved: true, runs: [run] };
  await click('Check project');
  expect(commit().value).toBe('b'.repeat(40));
  expect(said()).toBeNull();
});

it('shows a Local project without an opt-in or an approval, and a run whose lead has not recorded the task yet (MCR-676)', async () => {
  const here = localBinding('/repo', 'main');
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, issue: '', digest: status.charter }] };
  live = ['previous'];
  await show({ binding: here });
  expect(asked()).toEqual([expect.objectContaining({ action: 'status', local: true, repository: '/repo' })]);
  for (const label of ['Opt in…', 'Review charter…', 'Revoke opt-in…', 'Block and restore history…']) expect(button(label)).toBeUndefined();
  expect(host.querySelector('.units-launch-state')!.textContent).toBe('Local review only · charter abc');
  expect(host.textContent).not.toContain('opted in');
  expect(host.querySelector('.units-run h4')!.textContent).toBe('Run old · No task recorded yet');
  // No member is asked for before the lead has the task: the service would refuse it after its question
  const untold = 'The lead records the task first: it asks you for it in its session';
  expect([button('Start engineer…')!.disabled, button('Start engineer…')!.title]).toEqual([true, untold]);
  const commit = host.querySelector<HTMLInputElement>('.units-recovery-commit input')!;
  await act(async () => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(commit, 'b'.repeat(40)); commit.dispatchEvent(new Event('input', { bubbles: true })); });
  expect([button('Start validator…')!.disabled, button('Start validator…')!.title]).toEqual([true, untold]);
  // A lead that ended is still replaced: the new one asks for the task
  expect(button('Replace ended lead…')!.disabled).toBe(false);
  // With the task recorded, recovery is asked of the service as for any project
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, issue: 'Add the export button', digest: status.charter }] };
  await click('Check project');
  expect([button('Start engineer…')!.disabled, button('Start engineer…')!.title]).toEqual([false, '']);
  expect(button('Start validator…')!.disabled).toBe(false);
  expect(asked().map(r => r.action)).toEqual(['status', 'status']);
});

it('shows a unit in a folder with no branch as it works: no base, no commit to name, and a review of the folder as it is (MCR-676)', async () => {
  const name = 'f'.repeat(64);
  const mine = { ...lead, issue: 'Tidy the notes', digest: status.charter };
  const lost: Run = { ...mine, member: 'validator', session: 'lost', head: name };
  const delivery = { runId: 'old', pullRequest: null, head: null, ready: [{ head: 'e'.repeat(64) }, { head: name }], open: { '1.1': 'P2' }, followUps: {}, checked: null, merged: null,
    rounds: [{ round: 1, validator: 'first', head: 'e'.repeat(64), verdict: 'request-changes', findings: [{ id: '1.1', severity: 'P2', title: 'A note is missing', where: 'notes.md' }], resolved: [] }] };
  result = { ...status, optedIn: true, approved: true, runs: [mine], delivery: [delivery] };
  await show({ binding: localBinding('/notes', ''), bases: ['', 'main'] });
  expect(asked()).toEqual([expect.objectContaining({ action: 'status', local: true, repository: '/notes', base: '' })]);
  expect(host.querySelector('.units-launch-state')!.textContent).toBe('Local review only · no branch to start from: the members work in the folder itself, one engineer at a time · charter abc');
  const base = host.querySelector<HTMLInputElement>('.units-launch-grid input')!;
  expect([base.value, base.placeholder]).toEqual(['', 'None: the members work in this folder itself']);
  expect(button('Check project')!.disabled).toBe(false);
  // The service's name for a review is no commit, and is shown as none
  expect(host.querySelector('.units-delivery')!.textContent).toContain('Recorded as built and tested in the folder: 2 times');
  expect(host.querySelector('.units-delivery')!.textContent).toContain('Round 1 · request-changes · the folder as it was · validator first');
  expect(host.textContent).not.toContain('eeeeeeeeeeee');
  // Recovery asks for no commit there: a validator reviews the folder as it is now
  expect(host.querySelector('.units-recovery-commit input')).toBeNull();
  expect(host.querySelector('.units-recovery-commit')!.textContent).toBe('Manual validation is recovery: the validator reviews the folder as it is now. The lead asks for each review itself.');
  result = { ...status, optedIn: true, approved: true, runs: [mine, lost], delivery: [delivery] };
  await click('Start validator…');
  expect(last()).toEqual(expect.objectContaining({ action: 'validate', runId: 'old', base: '', head: undefined }));
  // A lost validator's name is not sent back as a head: the service refuses any there
  expect(host.textContent).not.toContain('ffffffffffff');
  await click('Replace ended validator without verdict…');
  expect(last()).toEqual(expect.objectContaining({ action: 'replaceValidator', target: 'lost', head: undefined }));
  // Nothing recorded as tested since the last verdict is said, as it is for a commit nobody recorded
  result = { ...status, optedIn: true, approved: true, runs: [mine, lost], delivery: [{ ...delivery, ready: [{ head: 'e'.repeat(64) }] }] };
  await click('Check project');
  expect(host.querySelector('.units-recovery-commit .units-gap')!.textContent).toBe('No engineer recorded the work as built and tested since the last verdict. A validator started here reviews the folder without that record.');
  result = { ...status, optedIn: true, approved: true, runs: [mine, lost], delivery: [delivery] };
  await click('Check project');
  expect(host.querySelector('.units-recovery-commit .units-gap')).toBeNull();
  // The runs this folder has from a branch are another list
  expect(offered().map(b => [b.textContent, b.title])).toEqual([['main', 'Show the runs started from main']]);
  await act(async () => offered()[0].click()); await settle();
  expect(offered().map(b => [b.textContent, b.title])).toEqual([['none (the folder itself)', 'Show the runs started with no base, in the folder itself']]);
  expect(host.querySelector('.units-recovery-commit input')).not.toBeNull();
});

it('shows a member row\'s run in a folder with no branch with its base said, not left empty', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await show({ binding: localBinding('/notes', ''), run: 'old' });
  expect(host.querySelector('.units-launch-grid code:not([title])')!.textContent).toBe('None: the members work in this folder itself');
});


it('offers the other bases a folder has runs from, and asks for the one chosen (MCR-676)', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, issue: 'Only on feature/x', digest: status.charter }] };
  await show({ binding: localBinding('/repo', 'feature/x'), bases: ['feature/x', 'develop', 'main'] });
  expect(host.querySelector('.units-runs-bases')!.textContent).toBe('Runs from another base: developmain');
  expect(host.textContent).toContain('Only on feature/x');
  // The other base's runs are not this list: it goes at the click, before the answer
  let give!: (value: unknown) => void;
  result = new Promise(yes => { give = yes; });
  await act(async () => offered()[1].click());
  expect(asked().map(r => [r.action, r.base])).toEqual([['status', 'feature/x'], ['status', 'main']]);
  expect(host.textContent).not.toContain('Only on feature/x');
  await act(async () => give({ ...status, optedIn: true, approved: true, runs: [] })); await settle();
  expect(host.textContent).toContain('No run is recorded for this project.');
  expect(host.querySelector<HTMLInputElement>('.units-launch-grid input')!.value).toBe('main');
  expect(offered().map(b => b.textContent)).toEqual(['feature/x', 'develop']);
});

it('offers no other base for a run a member row asked for', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await show({ binding: localBinding('/repo', 'main'), run: 'old', bases: ['main', 'develop'] });
  expect(host.querySelector('.units-runs-bases')).toBeNull();
});

it('offers no other base for a Work unit', async () => {
  await show({ bases: ['main', 'develop'] });
  expect(host.querySelector('.units-runs-bases')).toBeNull();
});

it('offers the bases only for the folder they were read for', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [] };
  await show({ binding: localBinding('/repo', 'main'), bases: ['main', 'develop'] });
  expect(offered().map(b => b.textContent)).toEqual(['develop']);
  vi.mocked(pickDirectory).mockResolvedValueOnce('/other');
  await click('Change…'); await settle();
  expect(host.querySelector('.units-runs-bases')).toBeNull();
  vi.mocked(pickDirectory).mockResolvedValueOnce('/repo');
  await click('Change…'); await settle();
  expect(offered().map(b => b.textContent)).toEqual(['develop']);
});

it('reads the saved unit for a chosen base where none is held, and says why where it cannot', async () => {
  let readable = false;
  vi.mocked(invoke).mockImplementation(async command => {
    switch (command) {
      case 'units_load': if (!readable) throw new Error('The saved unit is not readable'); return { shipped, yaml: shipped, revision, runtime: true };
      case 'units_preview': return { definition, gaps: [] };
      case 'unit_runtime': return { ...status, optedIn: true, approved: true, runs: [] };
      default: throw new Error(command);
    }
  });
  await show({ binding: localBinding('/repo', 'main'), bases: ['main', 'develop'] });
  expect(host.textContent).toContain('The saved unit is not readable');
  await act(async () => offered()[0].click()); await settle();
  // Still unreadable: the reason stays said, and nothing is asked of the service
  expect(host.textContent).toContain('The saved unit is not readable');
  expect(asked()).toEqual([]);
  readable = true;
  await act(async () => offered()[0].click()); await settle();
  expect(asked().map(r => [r.action, r.base])).toEqual([['status', 'main']]);
  expect(host.textContent).not.toContain('The saved unit is not readable');
});

it('reads the runs again for each start confirmed elsewhere while it is open', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [] };
  await show({ binding: localBinding('/repo', 'main') });
  expect(host.textContent).toContain('No run is recorded for this project.');
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, issue: '', digest: status.charter }] };
  await show({ binding: localBinding('/repo', 'main'), fresh: 1 }); await settle();
  expect(asked().map(r => r.action)).toEqual(['status', 'status']);
  expect(host.textContent).not.toContain('No run is recorded for this project.');
  await show({ binding: localBinding('/repo', 'main'), fresh: 1 }); await settle();
  expect(asked()).toHaveLength(2);
});

describe('a start elsewhere while this is open (MCR-681)', () => {
  const none = { ...status, optedIn: true, approved: true, runs: [] };
  const some = { ...none, runs: [{ ...lead, issue: '', digest: status.charter }] };
  const here = localBinding('/repo', 'main');
  const base = () => host.querySelector<HTMLInputElement>('input')!;
  /** The runtime answers each request when the test does */
  const hold = () => {
    const waiting: { give: (value: unknown) => void; refuse: (reason: unknown) => void }[] = [];
    vi.mocked(invoke).mockImplementation(command => command === 'units_load' ? Promise.resolve({ shipped, yaml: shipped, revision, runtime: true })
      : command === 'units_preview' ? Promise.resolve({ definition, gaps: [] })
        : new Promise((give, refuse) => { waiting.push({ give, refuse }); }));
    return waiting;
  };

  it('asks nothing for a base half typed, and the next check reads the start', async () => {
    result = none;
    await show({ binding: here });
    await type(base(), 'relea');
    await show({ binding: here, fresh: 1 }); await settle();
    expect(asked().map(r => r.base)).toEqual(['main']);
    await type(base(), 'release');
    result = some;
    await click('Check project'); await settle();
    expect(asked().map(r => r.base)).toEqual(['main', 'release']);
    expect(host.querySelector('.units-run')).not.toBeNull();
  });

  it('leaves a failure on show, and what it offers', async () => {
    vi.mocked(invoke).mockImplementation(async command => {
      if (command === 'unit_runtime') throw 'Units history is damaged';
      return command === 'units_load' ? { shipped, yaml: shipped, revision, runtime: true } : { definition, gaps: [] };
    });
    await show({ binding: here });
    expect(host.querySelector('[role="alert"]')!.textContent).toBe('Units history is damaged');
    vi.mocked(invoke).mockImplementation(async command => command === 'unit_runtime' ? some : command === 'units_load' ? { shipped, yaml: shipped, revision, runtime: true } : { definition, gaps: [] });
    await show({ binding: here, fresh: 1 }); await settle();
    expect(host.querySelector('[role="alert"]')?.textContent).toBe('Units history is damaged');
    expect(button('Block and restore history…')).toBeDefined();
    expect(asked()).toHaveLength(1);
  });

  it('reads the list once an action under way is cancelled, and keeps what that said', async () => {
    result = some;
    await show({ binding: here });
    const waiting = hold();
    await click('Replace ended lead…');
    await show({ binding: here, fresh: 1 }); await settle();
    // Nothing beside the action: it holds the app's own dialog
    expect(asked().map(r => r.action)).toEqual(['status', 'replaceLead']);
    await act(async () => waiting[0].refuse('Cancelled')); await settle();
    expect(asked().map(r => r.action)).toEqual(['status', 'replaceLead', 'status']);
    // Read without taking a button away, or the notice
    expect(button('Check project')!.disabled).toBe(false);
    await act(async () => waiting[1].give({ ...some, runs: [...some.runs, { ...some.runs[0], runId: 'later', session: 'started' }] })); await settle();
    expect(host.textContent).toContain('lead · started');
    expect(host.textContent).toContain('Cancelled. Nothing was changed.');
    expect(asked()).toHaveLength(3);
  });

  it('drops a read an action overtook, and reads again once the action has ended', async () => {
    result = some;
    await show({ binding: here });
    const waiting = hold();
    await show({ binding: here, fresh: 1 }); await settle();
    await click('Replace ended lead…');
    await act(async () => waiting[0].give(none)); await settle();
    expect(host.querySelector('.units-run')).not.toBeNull();
    await act(async () => waiting[1].refuse('Cancelled')); await settle();
    expect(asked().map(r => r.action)).toEqual(['status', 'status', 'replaceLead', 'status']);
    await act(async () => waiting[2].give(none)); await settle();
    expect(host.textContent).toContain('No run is recorded for this project.');
  });

  it('says why the list could not be read again, and shows no list from before', async () => {
    result = some;
    await show({ binding: here });
    result = Promise.reject('The service did not answer');
    await show({ binding: here, fresh: 1 }); await settle();
    expect(host.querySelector('[role="alert"]')!.textContent).toBe('The service did not answer');
    expect(host.querySelector('.units-run')).toBeNull();
  });
});

it('blocks a Local project\'s history only as the way to its restore, and names no opt-in (MCR-676)', async () => {
  const here = localBinding('/repo', 'main');
  vi.mocked(invoke).mockImplementation(async command => {
    switch (command) {
      case 'units_load': return { shipped, yaml: shipped, revision, runtime: true };
      case 'units_preview': return { definition, gaps: [] };
      default: throw 'Units history is missing or damaged. Block it and recover from a verified backup.';
    }
  });
  await show({ binding: here });
  expect(button('Revoke opt-in…')).toBeUndefined();
  vi.mocked(invoke).mockResolvedValueOnce({ revision: 'r', recovery: { digest: 'receipt', backup: 'unit-test.backup' } });
  await click('Block and restore history…');
  expect(last()).toEqual(expect.objectContaining({ action: 'revoke', local: true, digest: undefined }));
  expect(host.textContent).toContain('This repository\'s Units history is blocked. Restore the verified backup to keep all runs and review counts.');
  expect(host.textContent).not.toContain('opt in');
  vi.mocked(invoke).mockResolvedValueOnce({ revision: 'r', restored: true });
  await click('Restore verified history…');
  expect(last()).toEqual(expect.objectContaining({ action: 'recover', digest: 'receipt', local: true }));
  expect(host.textContent).toContain('History restored. Check the project again.');
  expect(host.textContent).not.toContain('opt in');
});

// PR 197 review: Live opens this for a folder the service refused, with what it said and no base read
it('for a folder nobody read a base for shows what the service said, asks nothing with a base, and blocks and restores the folder\'s history', async () => {
  const damaged = 'Units history is missing or damaged. Block it and recover from a verified backup.';
  const onReread = vi.fn();
  const here = localBinding('/repo', '');
  // Mounted twice, as React's strict mode does: the reason is said once and nothing is asked either time
  await act(async () => root.render(<StrictMode>
    <UnitRuns binding={here} unread={damaged} onReread={onReread} fresh={1} home="/home/me" isLive={() => false} onOpenSession={onOpenSession} onLaunched={onLaunched}/>
  </StrictMode>));
  await settle();
  expect([...host.querySelectorAll('[role="alert"]')].map(a => a.textContent)).toEqual([damaged]);
  expect(asked()).toEqual([]);
  expect(onReread).not.toHaveBeenCalled();
  // "None" is what a folder with no branch has. Here nobody knows
  const base = host.querySelector<HTMLInputElement>('input')!;
  expect([base.value, base.placeholder]).toEqual(['', 'Not read: check the project']);
  expect(host.textContent).not.toMatch(/no branch|folder itself/i);
  // The check is the folder asked for again by whoever opened this, never a status with a base made up
  await click('Check project');
  expect([onReread.mock.calls.length, asked()]).toEqual([1, []]);
  result = { revision: 'r', recovery: { digest: 'receipt', backup: 'unit-test.backup' } };
  await click('Block and restore history…');
  expect(asked()).toEqual([expect.objectContaining({ action: 'revoke', local: true, repository: '/repo', base: '', revision: 'r', digest: undefined })]);
  result = { revision: 'r', restored: true };
  await click('Restore verified history…');
  expect(last()).toEqual(expect.objectContaining({ action: 'recover', local: true, repository: '/repo', base: '', digest: 'receipt' }));
  expect(host.textContent).toContain('History restored. Check the project again.');
  await click('Check project');
  expect([onReread.mock.calls.length, asked().length]).toEqual([2, 2]);
  // A base the person types is their own word: the check asks with it, here
  result = status;
  await type(host.querySelector<HTMLInputElement>('input')!, 'main');
  await click('Check project');
  expect(last()).toEqual(expect.objectContaining({ action: 'status', base: 'main' }));
  expect(onReread).toHaveBeenCalledTimes(2);
});

// MCR-674: a preset nobody can read keeps no history from its restore, as it keeps no opt-in from its withdrawal
it.each([
  ['a Work unit', work, 'Revoke opt-in…', 'History restored. Check the project again: the next launch asks for the opt-in and the charter.'],
  ['a Local project', localBinding('/repo', 'main'), 'Block and restore history…', 'History restored. Check the project again.'],
])('restores the history of %s while the saved unit cannot be read, and keeps the way there after a no', async (_, binding, block, restored) => {
  const unreadable = 'The preset file is locked';
  vi.mocked(invoke).mockImplementation(async command => {
    if (command !== 'unit_runtime') throw unreadable;
    if (typeof result === 'string') throw result;
    return result;
  });
  await show({ binding });
  expect(alerts()).toEqual([unreadable]);
  // A no in the app's dialog changes nothing: the reason and the button stay
  result = 'Cancelled';
  await click(block);
  expect(host.textContent).toContain('Cancelled. Nothing was changed.');
  expect(alerts()).toEqual([unreadable]);
  result = { revision: '', recovery: { digest: 'receipt', backup: 'unit-test.backup' } };
  await click(block);
  expect(host.textContent).toContain('unit-test.backup');
  result = { revision: '', restored: true };
  await click('Restore verified history…');
  expect(asked().map(r => [r.action, r.revision, r.digest])).toEqual([['revoke', '', undefined], ['revoke', '', undefined], ['recover', '', 'receipt']]);
  expect(host.textContent).toContain(restored);
  expect(button('Restore verified history…')).toBeUndefined();
});

it('says of no merged run that it has no lead (MCR-674)', async () => {
  const closed: Run = { ...lead, digest: status.charter, confirmed: false, closed: true };
  const delivery = { runId: 'old', pullRequest: 7, head: 'a'.repeat(40), rounds: [], ready: [], open: {}, followUps: {}, checked: null, merged: null as string | null };
  result = { ...status, optedIn: true, approved: true, runs: [closed], delivery: [delivery] };
  await show();
  expect(host.textContent).toContain('This run has no lead');
  result = { ...status, optedIn: true, approved: true, runs: [closed], delivery: [{ ...delivery, merged: 'c'.repeat(40) }] };
  await click('Check project');
  expect(host.textContent).toContain('Merged as cccccccccccc');
  expect(host.textContent).not.toContain('This run has no lead');
  expect(host.querySelector<HTMLDetailsElement>('.units-recovery')!.open).toBe(false);
});

it('takes a commit as built and tested only from the run it is chosen for (MCR-674)', async () => {
  const none = { pullRequest: null, head: null, rounds: [], open: {}, followUps: {}, checked: null, merged: null };
  const theirs = { ...none, runId: 'other', ready: [{ branch: 'unit-eng-2', head: 'a'.repeat(40) }] };
  const runs = [{ ...lead, digest: status.charter }, { ...lead, runId: 'other', session: 'other-lead', digest: status.charter }];
  result = { ...status, optedIn: true, approved: true, runs, delivery: [theirs, { ...none, runId: 'old', ready: [] }] };
  await show();
  const said = async (run: string) => {
    await type(host.querySelector<HTMLInputElement>(`input[aria-label="Commit to validate in run ${run}"]`)!, 'a'.repeat(40));
    return host.querySelector(`[aria-label="Run ${run}"] .units-recovery-commit [role=status]`)!.textContent;
  };
  expect(await said('old')).toBe('No engineer recorded this commit as built and tested. A validator started here reviews it without that record.');
  expect(await said('other')).toBe('An engineer recorded this commit as built and tested on unit-eng-2.');
});

it('counts an incident for a launch that failed after another folder was picked (MCR-674)', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await show();
  const stop = startIncidentLog();
  try {
    await lateUnder('/other', 'The runner did not answer.');
    await settle();
    const counted = vi.mocked(invoke).mock.calls.filter(([command]) => command === 'record_incidents').flatMap(([, args]) => (args as { events: unknown[] }).events);
    // The site alone: neither the reason nor the folder leaves the page
    expect(counted).toEqual([{ site: 'units.project.failed', session: undefined, count: 1 }]);
  } finally { stop(); }
});

it('sends one request for two clicks before the page is drawn again (MCR-674)', async () => {
  result = { ...status, optedIn: true, approved: true, runs: [{ ...lead, digest: status.charter }] };
  await show();
  await act(async () => { const start = button('Start engineer…')!; start.click(); start.click(); });
  expect(asked().map(r => r.action)).toEqual(['status', 'engineer']);
  // And the next click after the answer is taken
  await click('Start engineer…');
  expect(asked().map(r => r.action)).toEqual(['status', 'engineer', 'engineer']);
});
