// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { pickDirectory } from '../../utils/tauri';
import { useFeatures } from '../../utils/features';
import { harnessApi } from '../../utils/harness';
import { useSessionsView } from '../../sessionsView';
import UnitFromItem from './UnitFromItem';
import { TYPING, UnitStartHost, forgetUnitStarts, type WorkSource } from './UnitStart';
import { definition, shipped } from './fixture';
import type { Manifest, Status } from './runtime';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('../../utils/tauri', () => ({ isTauri: () => true, pickDirectory: vi.fn() }));
vi.mock('../../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { list: vi.fn() } }));

const RUN = 'c'.repeat(32);
const EARLIER = 'd'.repeat(32);
const item: WorkSource = { memory: 'mcr-agents', project: 'main', id: 'w-1', title: '<b>Ready</b> one', labels: ['jira:MCR-426'], status: 'open', signIn: 'run-a:1' };
const BASE = { commit: 'a1b2c3d4e5f6'.padEnd(40, '0'), date: '2026-12-27T10:00:00+01:00', subject: '<b>Merge</b> one', behind: 3 };
const manifest = (patch: Partial<Manifest['approved']> = {}): Manifest => ({ digest: 'e'.repeat(64), approved: {
  repository: { name: 'app', remote: 'https://github.com/acme/app' },
  base: { branch: 'main', commit: BASE.commit, date: BASE.date },
  checks: { localBuild: 'npm test', environment: 'test', pullRequestCi: { found: 'named', files: ['.github/workflows/ci.yml'], complete: true } },
  members: { supervisor: { role: 'lead', agent: 'claude', model: 'opus', mode: 'auto' } },
  limits: { engineersAtOnce: 3, engineers: 12, reviewRounds: 4, validatorsWithoutVerdict: 4 },
  may: ['lead: push unit branches', 'lead: open one pull request against the base'],
  operatorOnly: ['release', 'tag', 'force push'],
  autoMode: { applies: false },
  ...patch,
} });
const checked: Status = { revision: 'saved1', digest: 'abc', covered: 'shown', charter: 'abc', optedIn: false, approved: false, blockers: [], limitations: ['A named limit', 'supervisor · lead · claude'], roles: 'supervisor · lead · claude', autoMode: 'Whether a root covers the folder', runs: [], remote: 'https://github.com/acme/app', base: BASE, start: {}, manifest: manifest(), loses: [] };
const approved: Status = { ...checked, optedIn: true, approved: true };
const started: Status = { ...approved, start: undefined, started: { runId: RUN, member: 'supervisor', session: '0123456789ab' } };

let root: Root; let host: HTMLDivElement;
let result: unknown; let revision: string; let gaps: string[]; let remotes: Record<string, string | null>;
const onStarted = vi.fn();
const dialog = () => document.querySelector<HTMLElement>('[role=dialog]');
const buttons = () => [...document.querySelectorAll('button')];
const button = (label: string) => buttons().find(b => b.textContent === label);
const settle = (ms = 0) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const click = async (label: string) => { await act(async () => button(label)!.click()); await settle(); };
const head = (name: string) => buttons().find(b => b.hasAttribute('aria-expanded') && b.querySelector('.units-start-name')?.textContent === name)!;
const open = () => ['Work', 'What it may do', 'Start'].filter(name => head(name).getAttribute('aria-expanded') === 'true');
const submit = () => document.querySelector<HTMLButtonElement>('button[type=submit]')!;
const field = (label: string) => document.getElementById([...document.querySelectorAll('label')].find(l => l.textContent === label)!.htmlFor) as HTMLInputElement;
const type = (label: string, value: string) => act(async () => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field(label), value);
  field(label).dispatchEvent(new Event('input', { bubbles: true }));
});
const asked = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === 'unit_runtime').map(([, args]) => (args as { request: Record<string, unknown> }).request);
const actions = () => asked().map(r => r.action);
const show = (patch: Partial<WorkSource> | null = {}) => act(async () => root.render(<><UnitFromItem item={patch ? { ...item, ...patch } : undefined}/><UnitStartHost onStarted={onStarted}/></>));
const again = async (patch: Partial<WorkSource> = {}) => { await act(async () => root.unmount()); root = createRoot(host); await show(patch); };
const text = () => document.body.textContent!;
/** The form with all it needs, typed and not yet checked */
const typedIn = async (patch: Partial<WorkSource> | null = {}) => {
  await show(patch);
  await click(patch ? 'Start unit…' : 'Start a unit from a Jira issue…');
  if (!patch) await type('Jira issue', 'INFRA-247');
  await click('Choose…');
  await type('Tests to pass', 'npm test');
  await type('CI deploys to', 'test');
};
const filled = async (patch: Partial<WorkSource> | null = {}) => { await typedIn(patch); await settle(TYPING); };
/** Up to the last step, with nothing asked for it */
const atStart = async (patch: Partial<WorkSource> | null = {}) => { await filled(patch); await click('Continue'); await click('Continue'); };
/** An answer the test gives when it chooses */
function held<T>() {
  let give!: (value: T) => void; let refuse!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => { give = yes; refuse = no; });
  return { promise, give, refuse };
}
/** The next start is answered so, and each check with `result` */
let onStart: () => unknown;

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [{ id: 'work-units', on: true }] } as never });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  result = checked; revision = 'saved1'; gaps = []; remotes = { '/repo': 'main' }; onStart = () => started;
  onStarted.mockReset(); forgetUnitStarts();
  // Live's list, for which session can be opened
  vi.mocked(harnessApi.list).mockReset().mockResolvedValue([{ id: '0123456789ab' }] as never);
  vi.mocked(pickDirectory).mockReset().mockResolvedValue('/repo');
  vi.mocked(invoke).mockReset().mockImplementation(async (command, args) => {
    switch (command) {
      case 'units_load': return { yaml: shipped, revision };
      case 'units_preview': return { definition, gaps };
      case 'unit_runtime': return (args as { request: { action: string } }).request.action === 'start' ? onStart() : typeof result === 'function' ? result() : result;
      case 'unit_default_base': return remotes[(args as { repository: string }).repository];
      default: throw new Error(command);
    }
  });
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); useFeatures.setState({ status: null }); vi.useRealTimers(); });

it('is offered with the experiment only, and asks nothing before it has all it needs', async () => {
  useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'work-units', on: false }] } as never });
  await show();
  expect(host.textContent).toBe('');
  await act(async () => useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [{ id: 'work-units', on: true }] } as never }));
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command.startsWith('unit'))).toEqual([]);
  await click('Start unit…');
  await settle(TYPING);
  expect(asked()).toEqual([]);
  expect(text()).toContain('Still needed: checkout, branch, tests, where CI deploys');
  expect(open()).toEqual(['Work']);
  expect([head('What it may do').disabled, head('Start').disabled, submit().disabled]).toEqual([true, true, true]);
  await click('Cancel');
  expect(dialog()).toBeNull();
});

it('offers no form for an item that is done', async () => {
  await show({ status: 'closed' });
  expect(text()).toContain('main/w-1 is closed. Reopen it to start a unit on it.');
  expect(button('Start unit…')).toBeUndefined();
});

it('goes through three steps, one open at a time, with one request for the approval and the start', async () => {
  await filled();
  expect(asked()).toEqual([expect.objectContaining({ action: 'status', fetch: true, repository: '/repo', base: 'main', localBuild: 'npm test', ciEnvironment: 'test', revision: 'saved1', source: { kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-426' } })]);
  expect(asked()[0].local).toBeUndefined();
  expect(open()).toEqual(['Work']);
  expect(text()).toContain('https://github.com/acme/app');
  // The title is memory's: text, and no markup
  expect(text()).toContain('<b>Ready</b> one');
  expect(document.querySelector('form b')).toBeNull();
  await click('Continue');
  expect(open()).toEqual(['What it may do']);
  expect(head('Work').textContent).toContain('main/w-1, repo, main at a1b2c3d');
  for (const said of ['1 lead, up to 3 engineers at once', 'supervisor: role lead, claude, opus, mode auto', 'lead: push unit branches', '12 engineers in all, 4 review rounds', 'release, tag, force push', 'A named limit', 'Whether a root covers the folder', 'only the lead’s push and merge are allowed beforehand']) expect(text()).toContain(said);
  expect(head('Start').disabled).toBe(true);
  await click('Continue');
  expect(open()).toEqual(['Start']);
  expect(head('What it may do').textContent).toContain('Up to 3 engineers, merges on its own');
  expect(text()).toContain('The unit works on main/w-1 in app, from main at a1b2c3d, and merges its own pull request.');
  expect(text()).toContain('for this project’s opt-in, this charter and this start together');
  expect(actions()).toEqual(['status']);
  await click('Approve and start…');
  expect(actions()).toEqual(['status', 'start']);
  expect(asked()[1]).toEqual(expect.objectContaining({ digest: 'abc', covered: 'shown', source: { kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-426' }, runId: undefined }));
  expect(text()).toContain('The unit works on main/w-1');
  expect(text()).toContain('Nothing more is asked. Live shows its lead');
});

it('sends no standing, commit or manifest from the page: the app reads them at its question', async () => {
  result = { ...checked, standing: 'f'.repeat(64) };
  await atStart();
  await click('Approve and start…');
  for (const request of asked()) {
    expect(Object.keys(request).filter(part => ['standing', 'consent', 'manifest', 'baseCommit', 'approved', 'optedIn'].includes(part))).toEqual([]);
    expect(JSON.stringify(request)).not.toMatch(/a1b2c3d4e5f6|eeeeeeee|ffffffff/);
  }
});

it('sends the sign-in the row was read under with a check, and the check’s own with the start', async () => {
  result = { ...checked, source: { kind: 'workItem', reference: 'main/w-1', state: 'open', readWith: 'memory', signIn: 'run-b:1' } };
  await atStart();
  await click('Approve and start…');
  expect(asked().map(r => [r.action, r.readUnder])).toEqual([['status', 'run-a:1'], ['start', 'run-b:1']]);
});

it('shows auto as the members’ mode under an auto-mode root, and the role’s own without one', async () => {
  const members = { engineer: { role: 'dev', agent: 'claude', mode: 'acceptEdits' } };
  result = { ...checked, manifest: manifest({ members, autoMode: { applies: true } }) };
  await filled();
  await click('Continue');
  expect(text()).toContain('engineer: role dev, claude, its default model, mode auto');
  result = { ...checked, manifest: manifest({ members }) };
  await again();
  await click('Start unit…');
  await settle(TYPING);
  await click('Continue');
  expect(text()).toContain('engineer: role dev, claude, its default model, mode acceptEdits');
});

it('says once why no manifest can be made, also where the auto-mode line has the same reason', async () => {
  const why = 'Git gave no answer on the workflows at the base commit. Check again.';
  result = { ...checked, autoMode: why, manifest: { refused: why } };
  await filled();
  expect(text().split(why)).toHaveLength(2);
  expect(submit().disabled).toBe(true);
  // Beside another reason it is said too, and not again where that is the same one
  for (const patch of [{ blockers: ['Another reason'] }, { start: { refused: 'Another reason' } }, { blockers: [why] }, { start: { refused: why } }]) {
    result = { ...checked, ...patch, manifest: { refused: why } };
    await click('Check again');
    expect(text().split(why)).toHaveLength(2);
  }
  // The service makes one reason of several blockers
  result = { ...checked, blockers: ['No remote', 'No build'], manifest: { refused: 'No remote. No build' } };
  await click('Check again');
  expect(text()).toContain('No build');
  expect(text()).not.toContain('No remote. No build');
  // With no reason given, another one is enough
  result = { ...checked, blockers: ['No remote'], manifest: undefined };
  await click('Check again');
  expect(text()).not.toContain('The check named no manifest');
  expect(submit().disabled).toBe(true);
});

it('asks for the start only where the opt-in and the charter are approved', async () => {
  result = approved;
  await atStart();
  expect(text()).toContain('for this start only: the opt-in and the charter are approved already');
  expect(submit().textContent).toBe('Start…');
});

it('opens a finished step again, and goes back to where it was', async () => {
  await atStart();
  await act(async () => head('Work').click());
  expect(open()).toEqual(['Work']);
  expect(field('Tests to pass').value).toBe('npm test');
  await act(async () => head('Start').click());
  expect(open()).toEqual(['Start']);
  expect(actions()).toEqual(['status']);
});

it('starts from a Jira issue, says that nobody checked it, and needs its key', async () => {
  await show(null);
  await click('Start a unit from a Jira issue…');
  expect(text()).toContain('From a Jira issue. The app does not check it: the lead reads it first, and stops with a report if it is done.');
  expect(text()).toContain('Still needed: Jira issue, checkout');
  await click('Cancel');
  await atStart(null);
  await click('Approve and start…');
  expect(asked().map(r => r.source)).toEqual([{ kind: 'jira', key: 'INFRA-247' }, { kind: 'jira', key: 'INFRA-247' }]);
  await click('Close');
  expect(text()).toContain('Run cccccccc works on INFRA-247. Its lead is session 0123456789ab.');
  // The same Jira project has its fields again, and a new form is a new start
  await click('Start a unit from a Jira issue…');
  expect(text()).not.toContain('Nothing more is asked');
  expect(field('Tests to pass').value).toBe('');
  await type('Jira issue', 'MCR-1');
  expect(field('Tests to pass').value).toBe('');
  await type('Jira issue', 'INFRA-9');
  expect(field('Tests to pass').value).toBe('npm test');
});

it('says when the key is not the one of the item, and asks again with the one shown', async () => {
  await filled();
  await type('Jira issue', 'MCR-9');
  expect(text()).toContain('MCR-9 differs from the item, whose label names MCR-426. The unit gets MCR-9.');
  // What was checked was another question
  expect(submit().disabled).toBe(true);
  expect(text()).not.toContain('https://github.com/acme/app');
  await settle(TYPING);
  expect(asked()[1].source).toEqual({ kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-9' });
  await type('Jira issue', '');
  expect(text()).toContain('The item’s label names MCR-426. The unit gets no Jira issue.');
  await type('Jira issue', 'mcr-9');
  expect(text()).toContain('A Jira key looks like MCR-1');
  await settle(TYPING);
  expect(asked()).toHaveLength(2);
});

it('checks once the typing rests, and drops an answer for what was there before', async () => {
  await typedIn();
  await settle(TYPING - 1);
  expect(asked()).toEqual([]);
  const slow = held<Status>();
  result = slow.promise;
  await settle(1);
  expect(asked()).toHaveLength(1);
  await type('Tests to pass', 'npm run all');
  await settle(TYPING);
  // One at a time
  expect(asked()).toHaveLength(1);
  result = { ...checked, remote: 'https://github.com/acme/later' };
  await act(async () => slow.give(checked));
  expect(text()).not.toContain('acme/app');
  expect(submit().disabled).toBe(true);
  await settle(TYPING);
  expect(asked().map(r => r.localBuild)).toEqual(['npm test', 'npm run all']);
  expect(text()).toContain('acme/later');
});

it('fetches once for the same values, and nothing while the form is closed or Unit runs is in its place', async () => {
  await filled();
  await type('CI deploys to', 'tes');
  await type('CI deploys to', 'test');
  await settle(TYPING * 3);
  expect(asked()).toHaveLength(1);
  // Other values were checked between: the answer for the first ones still holds
  await type('CI deploys to', 'live');
  await settle(TYPING);
  await type('CI deploys to', 'test');
  await settle(TYPING * 3);
  expect(asked().map(r => r.ciEnvironment)).toEqual(['test', 'live']);
  expect(submit().disabled).toBe(false);
  // Under way to a check, then another view or none: its fetch never goes out
  const fetches = () => asked().filter(r => r.fetch).length;
  await type('CI deploys to', 'later');
  await click('Unit runs…');
  await settle(TYPING * 3);
  expect(fetches()).toBe(2);
  await click('Back to the start');
  await settle(TYPING);
  expect(fetches()).toBe(3);
  await type('CI deploys to', 'last');
  await click('Cancel');
  await settle(TYPING * 3);
  expect(fetches()).toBe(3);
});

it('takes a change in a finished form back to its first step, and does not go on by itself', async () => {
  await atStart();
  await act(async () => head('Work').click());
  await type('CI deploys to', 'other');
  await settle(TYPING);
  expect(open()).toEqual(['Work']);
  expect(submit().disabled).toBe(false);
});

it('has the rights read again where they changed since', async () => {
  await atStart();
  onStart = () => { throw 'Cancelled'; };
  result = { ...checked, digest: 'other', manifest: manifest({ may: ['lead: push unit branches', 'lead: something new'] }) };
  await click('Approve and start…');
  await settle();
  expect(open()).toEqual(['What it may do']);
  expect(text()).toContain('What the unit may do changed since you read it');
  expect(text()).toContain('lead: something new');
  expect(head('Start').disabled).toBe(true);
  await click('Continue');
  await click('Approve and start…');
  expect(asked().filter(r => r.action === 'start').map(r => r.digest)).toEqual(['abc', 'other']);
});

it('stays open after a no in the app’s question, with a fresh check before another start', async () => {
  await atStart();
  onStart = () => { throw 'Cancelled'; };
  const next = held<Status>();
  result = next.promise;
  await click('Approve and start…');
  expect(text()).toContain('Cancelled. No unit was started and nothing was approved.');
  expect(document.querySelector('[role=alert]')).toBeNull();
  expect(open()).toEqual(['Start']);
  expect(actions()).toEqual(['status', 'start', 'status']);
  expect(submit().disabled).toBe(true);
  await act(async () => next.give({ ...checked, manifest: manifest({ base: { branch: 'main', commit: 'b'.repeat(40), date: BASE.date } }) }));
  expect(text()).toContain('from main at bbbbbbb');
  expect(submit().disabled).toBe(false);
  expect(onStarted).not.toHaveBeenCalled();
});

it.each([
  [{ found: 'none' } as const, 'No workflow found for pull requests. None in .github/workflows at this commit names pull_request or pull_request_target as a trigger. A workflow that runs on a push, or another CI system, may still check a pull request: nobody looked. If none does, there is no CI: the merge stands on the unit’s own tests and the validator’s approval alone. Approving accepts that.'],
  [{ found: 'unread' } as const, 'Not every workflow at this commit could be read. Those that were name no pull request as a trigger. Whether one runs on a pull request is not known.'],
  [{ found: 'named', files: ['.github/workflows/ci.yml'], complete: true } as const, 'Pull request checks named in .github/workflows/ci.yml. Whether one runs for this base, is required or passes was not checked.'],
  [{ found: 'named', files: ['.github/workflows/ci.yml'], complete: false } as const, 'was not checked. Other workflows there were not read or could not be, so there may be more.'],
])('says of the pull request checks what the commit shows: %o', async (pullRequestCi, said) => {
  result = { ...checked, manifest: manifest({ checks: { localBuild: 'npm test', environment: 'test', pullRequestCi: pullRequestCi as never } }) };
  await atStart();
  expect(text()).toContain(said);
});

it('shows the full charter with its digest, and hides it again', async () => {
  await filled();
  await click('Continue');
  expect(document.querySelector('.units-charter')).toBeNull();
  await click('Read the full charter');
  const charter = document.querySelector('.units-charter')!.textContent!;
  expect(charter).toContain('Charter abc');
  expect(charter).toContain('supervisor · lead · claude');
  expect(charter).toContain(shipped.trim().split('\n')[0]);
  expect(charter).toContain('saved in revision saved1');
  await click('Hide the full charter');
  expect(document.querySelector('.units-charter')).toBeNull();
});

it('names the runs that lose the tool with this approval', async () => {
  result = { ...checked, loses: [{ runId: EARLIER, issue: 'jira:MCR-7' }] };
  await atStart();
  expect(text()).toContain('run dddddddd for jira:MCR-7. Their members cannot use the unit tool after this start.');
  expect(text()).not.toContain('the unit tool back');
});

it('names the open runs that get the tool back with this approval, as after a revoke', async () => {
  result = { ...checked, loses: [], regains: [{ runId: EARLIER, issue: 'jira:MCR-7' }] };
  await atStart();
  expect(text()).toContain('Still open here under this charter: run dddddddd for jira:MCR-7. This start gives their members the unit tool back');
  expect(text()).not.toContain('under another base');
});

it('says that a start is a further attempt, and names the ended run in it', async () => {
  result = { ...checked, start: { earlier: EARLIER } };
  await atStart();
  expect(text()).toContain('This will be a further attempt: run dddddddd for this issue ended with no merge recorded');
  await click('Approve and start…');
  expect(asked()[1]).toEqual(expect.objectContaining({ action: 'start', runId: EARLIER }));
});

it.each([
  ['a blocker', { blockers: ['/repo has no remote named origin'] }, '/repo has no remote named origin'],
  ['a source that cannot start', { start: { refused: 'main/w-1 is closed in Work.' } }, 'main/w-1 is closed in Work.'],
  ['a manifest that was refused', { manifest: { refused: 'The item is too long' } }, 'The item is too long'],
  ['no manifest', { manifest: undefined }, 'The check named no manifest'],
  ['a manifest that says nothing', { manifest: {} as never }, 'The check named no manifest'],
  ['a manifest with no digest', { manifest: { ...manifest(), digest: '' } }, 'The check named no manifest'],
])('keeps the next step closed for %s, says it, and checks again on a click', async (_, patch, said) => {
  result = { ...checked, ...patch };
  await filled();
  expect(text()).toContain(said);
  expect([submit().disabled, head('What it may do').disabled]).toEqual([true, true]);
  await act(async () => document.querySelector('form')!.requestSubmit());
  expect(open()).toEqual(['Work']);
  result = checked;
  await click('Check again');
  expect(text()).not.toContain(said);
  expect(submit().disabled).toBe(false);
});

it('says why a check failed, once, and tries again only when asked', async () => {
  result = () => { throw 'Memory is not connected, so nobody can read main/w-1'; };
  await filled();
  expect(document.querySelector('[role=alert]')!.textContent).toContain('Memory is not connected');
  await settle(TYPING * 10);
  expect(asked()).toHaveLength(1);
});

it('sends one start for two clicks in one frame, and none beside one on its way', async () => {
  await atStart();
  const answer = held<Status>();
  onStart = () => answer.promise;
  await act(async () => { submit().click(); submit().click(); });
  expect(text()).toContain('Waiting for your answer in the app’s own window');
  // The pane went and came back while the app's question is open: the form is not offered again
  await again();
  expect(dialog()).toBeNull();
  expect(text()).toContain('A start for main/w-1 is on its way');
  expect(button('Start unit…')!.disabled).toBe(true);
  await act(async () => answer.give(started));
  expect(text()).toContain('Run cccccccc works on main/w-1');
  expect(actions()).toEqual(['status', 'start']);
  expect(onStarted).toHaveBeenCalledTimes(1);
  // Not for an item of the same name under another sign-in
  await show({ signIn: 'run-a:2' });
  expect(text()).not.toContain('cccccccc');
});

it('checks again after a start whose answer was lost, and names the run that did start', async () => {
  await atStart();
  const answer = held<Status>();
  onStart = () => answer.promise;
  await act(async () => submit().click());
  await again();
  await act(async () => answer.refuse('The service went away.'));
  expect(document.querySelector('[role=alert]')!.textContent).toContain('The service went away. Nothing is started twice: check the project again');
  result = { ...checked, start: { refused: 'There is already a run for this item in this project: run x is open.', held: { runId: RUN, session: '0123456789ab' } } };
  await click('Start unit…');
  await settle();
  // What was typed is still there, so the check needed no click
  expect(field('Tests to pass').value).toBe('npm test');
  expect(actions()).toEqual(['status', 'start', 'status']);
  expect(text()).toContain('Run cccccccc, lead session 0123456789ab');
  const openLive = vi.fn();
  useSessionsView.setState({ openLive });
  await click('Show its lead');
  expect(openLive).toHaveBeenCalledWith('0123456789ab');
  expect(dialog()).toBeNull();
});

it('checks again with the new unit when it was saved meanwhile', async () => {
  await typedIn();
  result = { ...checked, revision: 'saved2' }; revision = 'saved2';
  await settle(TYPING);
  await settle(TYPING);
  expect(asked().map(r => r.revision)).toEqual(['saved1', 'saved2']);
  expect(submit().disabled).toBe(false);
});

it('names the roles this installation lacks, and checks nothing then', async () => {
  gaps = ['members.engineer.role: no such role'];
  await filled();
  expect(text()).toContain('This installation lacks roles the unit needs: members.engineer.role: no such role');
  expect(submit().disabled).toBe(true);
  expect(asked()).toEqual([]);
});

it('reaches the project’s runs, and checks the project again after them', async () => {
  result = { revision: 'saved1', recovery: { digest: 'x', backup: 'y' } };
  await filled();
  expect(text()).toContain('history waits for a restore');
  result = checked;
  await click('Unit runs…');
  expect(document.querySelector('.units-runs')).toBeTruthy();
  expect(asked()[1]).toEqual(expect.objectContaining({ action: 'status', repository: '/repo', source: undefined }));
  await click('Back to the start');
  await settle();
  expect(document.querySelector('.units-runs')).toBeNull();
  expect(field('Tests to pass').value).toBe('npm test');
  expect(asked()).toHaveLength(3);
  expect(submit().disabled).toBe(false);
});

it('closes on Escape, moves the focus with the steps and keeps its keys from the app’s shortcuts', async () => {
  const shortcut = vi.fn();
  window.addEventListener('keydown', shortcut);
  await show();
  button('Start unit…')!.focus();
  await click('Start unit…');
  // The first field with nothing in it
  expect(document.activeElement).toBe(field('Start from'));
  await click('Choose…');
  await type('Tests to pass', 'npm test');
  await type('CI deploys to', 'test');
  await settle(TYPING);
  await click('Continue');
  expect(document.activeElement).toBe(head('What it may do'));
  const press = (key: string) => act(async () => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })); });
  await press('k');
  await press('Escape');
  expect(dialog()).toBeNull();
  expect(shortcut).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(button('Start unit…'));
  await press('k');
  expect(shortcut).toHaveBeenCalledTimes(1);
  window.removeEventListener('keydown', shortcut);
});

// MCR-794: a unit starts from the remote's branch, whatever the checkout has of it
it('offers the branch the remote calls its own, and another checkout’s with that one', async () => {
  remotes = { '/repo': 'develop', '/other': 'trunk' };
  await typedIn();
  expect(field('Start from').value).toBe('develop');
  await type('Start from', 'release/2');
  // The same folder again keeps it; another folder has its own
  await click('Change…');
  expect(field('Start from').value).toBe('release/2');
  vi.mocked(pickDirectory).mockResolvedValueOnce('/other');
  await click('Change…');
  expect(field('Start from').value).toBe('trunk');
  // A picker closed with no choice changes nothing
  vi.mocked(pickDirectory).mockResolvedValueOnce(null);
  await click('Change…');
  expect(field('Start from').value).toBe('trunk');
});

it('says so where the checkout does not name the remote’s own branch', async () => {
  remotes = { '/repo': null };
  await filled();
  expect(text()).toContain('This checkout does not say which branch its remote calls its own. Write the base branch as the remote names it, such as main.');
  expect(text()).toContain('Still needed: branch');
  expect(asked()).toEqual([]);
});

it.each([
  [3, 'This checkout’s own main is 3 commits behind it. The unit does not start from that one.'],
  [1, 'This checkout’s own main is 1 commit behind it.'],
  [0, 'This checkout’s own main has it.'],
  [null, 'This checkout has no branch main of its own.'],
])('shows the commit the members start from, with a local branch %s behind', async (behind, said) => {
  result = { ...checked, base: { ...BASE, behind, own: 'trunk' } };
  await filled();
  expect(text()).toContain('a1b2c3d4e5f6 of 2026-12-27T10:00:00+01:00: <b>Merge</b> one.');
  expect(text()).toContain(said);
  expect(text()).toContain('The remote calls trunk its own branch now, not main.');
  expect(document.querySelector('form b')).toBeNull();
  await type('Start from', 'other');
  expect(text()).not.toContain('a1b2c3d4e5f6');
});
