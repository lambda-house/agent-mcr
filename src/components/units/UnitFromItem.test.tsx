// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { pickDirectory } from '../../utils/tauri';
import { useFeatures } from '../../utils/features';
import { harnessApi } from '../../utils/harness';
import { useSessionsView } from '../../sessionsView';
import UnitFromItem, { forgetItemStarts, type WorkSource } from './UnitFromItem';
import { definition, shipped } from './fixture';
import type { Status } from './runtime';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('../../utils/tauri', () => ({ isTauri: () => true, pickDirectory: vi.fn() }));
vi.mock('../../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { list: vi.fn() } }));

const RUN = 'c'.repeat(32);
const EARLIER = 'd'.repeat(32);
const item: WorkSource = { memory: 'mcr-agents', project: 'main', id: 'w-1', title: '<b>Ready</b> one', labels: ['jira:MCR-426'], status: 'open', signIn: 'run-a:1' };
const checked: Status = { revision: 'saved1', digest: 'abc', covered: 'shown', charter: 'abc', optedIn: false, approved: false, blockers: [], limitations: ['A named limit'], autoMode: 'Whether a root covers the folder', runs: [], remote: 'https://github.com/acme/app', start: {}, manifest: { digest: 'f'.repeat(64) } };
const BASE = { commit: 'a1b2c3d4e5f6'.padEnd(40, '0'), date: '2026-12-27T10:00:00+01:00', subject: '<b>Merge</b> one', behind: 3 };
const ready: Status = { ...checked, optedIn: true, approved: true };
const started: Status = { ...ready, start: undefined, started: { runId: RUN, member: 'supervisor', session: '0123456789ab' } };

let root: Root; let host: HTMLDivElement;
let result: unknown; let revision: string; let gaps: string[]; let remotes: Record<string, string | null>;
const onStarted = vi.fn();
const button = (label: string) => [...host.querySelectorAll('button')].find(b => b.textContent === label);
const click = (label: string) => act(async () => button(label)!.click());
const primary = () => host.querySelector<HTMLButtonElement>('button[type=submit]')!;
const field = (label: string) => document.getElementById([...host.querySelectorAll('label')].find(l => l.textContent === label)!.htmlFor) as HTMLInputElement;
const type = (label: string, value: string) => act(async () => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field(label), value);
  field(label).dispatchEvent(new Event('input', { bubbles: true }));
});
const asked = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === 'unit_runtime').map(([, args]) => (args as { request: Record<string, unknown> }).request);
const show = (patch: Partial<WorkSource> = {}) => act(async () => root.render(<UnitFromItem item={{ ...item, ...patch }} onStarted={onStarted}/>));
const text = () => host.textContent!;
/** The form with all it needs, up to its first step */
const filled = async (patch: Partial<WorkSource> = {}) => {
  await show(patch);
  await click('Start unit…');
  await click('Choose…');
  await type('Local build', 'npm test');
  await type('CI environment', 'test');
};
/** An answer the test gives when it chooses */
function held<T>() {
  let give!: (value: T) => void; let refuse!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => { give = yes; refuse = no; });
  return { promise, give, refuse };
}

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [{ id: 'work-units', on: true }] } as never });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  result = checked; revision = 'saved1'; gaps = []; remotes = { '/repo': 'main' };
  onStarted.mockReset(); forgetItemStarts();
  // Live's list, for which session can be opened
  vi.mocked(harnessApi.list).mockReset().mockResolvedValue([{ id: '0123456789ab' }] as never);
  vi.mocked(pickDirectory).mockReset().mockResolvedValue('/repo');
  vi.mocked(invoke).mockReset().mockImplementation(async (command, args) => {
    switch (command) {
      case 'units_load': return { yaml: shipped, revision };
      case 'units_preview': return { definition, gaps };
      case 'unit_runtime': return result;
      case 'unit_default_base': return remotes[(args as { repository: string }).repository];
      default: throw new Error(command);
    }
  });
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); useFeatures.setState({ status: null }); });

it('is offered with the experiment only, and asks nothing until the form is used', async () => {
  useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'work-units', on: false }] } as never });
  await show();
  expect(host.textContent).toBe('');
  await act(async () => useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [{ id: 'work-units', on: true }] } as never }));
  expect(button('Start unit…')).toBeTruthy();
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command.startsWith('unit'))).toEqual([]);
  await click('Start unit…');
  expect(asked()).toEqual([]);
  await click('Close');
  expect(host.querySelector('form')).toBeNull();
});

it('names the item, where its title comes from, the saved unit and the key of its label', async () => {
  await show();
  await click('Start unit…');
  expect(text()).toContain('main/w-1 in memory mcr-agents');
  expect(text()).toContain('<b>Ready</b> one');
  expect(host.querySelector('form b')).toBeNull();
  expect(text()).toContain('The title comes from memory');
  // What the lead may do, apart from which prompts can still come (MCR-669)
  expect(text()).toContain('asks you before the opt-in, the charter approval and the start. After that the lead may push unit branches, open one pull request and merge it, and the app asks nothing more.');
  expect(text()).toContain('outside your auto-mode roots only the lead’s push and merge are allowed beforehand, so opening the pull request and other steps can still ask you in its session.');
  expect(text()).not.toContain('without asking');
  expect(text()).toContain('Feature delivery, saved revision saved1');
  expect(field('Jira issue').value).toBe('MCR-426');
  expect(text()).not.toContain('differs');
});

it('says when the key is not the one of the item, and sends the one shown', async () => {
  await filled();
  await type('Jira issue', 'MCR-9');
  expect(text()).toContain('MCR-9 differs from the item, whose label names MCR-426. The unit gets MCR-9.');
  await click('Check project');
  expect(asked()[0].source).toEqual({ kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-9' });
  // Another key is another question: what was checked is forgotten
  expect(text()).toContain('Opt-in required');
  await type('Jira issue', '');
  expect(text()).not.toContain('Opt-in required');
  expect(text()).toContain('The item’s label names MCR-426. The unit gets no Jira issue.');
  await type('Jira issue', 'mcr-9');
  expect(text()).toContain('A Jira key looks like MCR-1');
  expect(primary().disabled).toBe(true);
});

it('has an empty key for an item with no strict key, and says that a typed one is not the item’s', async () => {
  await filled({ labels: ['jira:mcr-2'] });
  expect(field('Jira issue').value).toBe('');
  await click('Check project');
  expect(asked()[0].source).toEqual({ kind: 'workItem', project: 'main', id: 'w-1' });
  await type('Jira issue', 'MCR-2');
  expect(text()).toContain('MCR-2 differs from the item, which has no Jira label. The unit gets MCR-2.');
});

it('goes one step at a click: check, opt in, charter, start', async () => {
  await filled();
  expect(primary().textContent).toBe('Check project');
  await click('Check project');
  expect(asked()[0]).toEqual(expect.objectContaining({ action: 'status', repository: '/repo', base: 'main', localBuild: 'npm test', ciEnvironment: 'test', revision: 'saved1', source: { kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-426' } }));
  expect(asked()[0].local).toBeUndefined();
  expect(text()).toContain('https://github.com/acme/app');
  expect(text()).toContain('Opt-in required · Approval required');
  expect(text()).toContain('A named limit');
  expect(text()).toContain('Whether a root covers the folder');
  // Neither later answer repeats what the check said of the item and the remote
  result = { ...checked, optedIn: true, start: undefined, remote: undefined };
  await click('Opt in…');
  result = { ...ready, start: undefined, remote: undefined };
  await click('Review charter…');
  expect(asked().map(r => r.action)).toEqual(['status', 'optIn', 'approve']);
  expect(asked().slice(1).map(r => [r.digest, r.source, r.covered])).toEqual([['abc', undefined, undefined], ['abc', undefined, undefined]]);
  expect(text()).toContain('https://github.com/acme/app');
  expect(onStarted).not.toHaveBeenCalled();
  result = started;
  await act(async () => primary().click());
  expect(asked()[3]).toEqual(expect.objectContaining({ action: 'start', digest: 'abc', covered: 'shown', source: { kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-426' }, runId: undefined }));
});

it('sends the sign-in the row was read under with a check, and the check’s own with the start', async () => {
  result = { ...checked, source: { kind: 'workItem', reference: 'main/w-1', state: 'open', readWith: 'memory', signIn: 'run-b:1' } } as never;
  await filled();
  await click('Check project');
  // The steps between ask nothing of memory, and their answers name no source
  result = { ...ready, start: undefined };
  await click('Opt in…');
  result = started;
  await act(async () => primary().click());
  expect(asked().map(r => [r.action, r.readUnder])).toEqual([['status', 'run-a:1'], ['optIn', undefined], ['start', 'run-b:1']]);
});

it('shows the run and its lead after the start, opens the lead, and has the pane read again', async () => {
  const openLive = vi.fn();
  useSessionsView.setState({ openLive });
  result = ready;
  await filled();
  await click('Check project');
  result = started;
  await act(async () => primary().click());
  expect(host.querySelector('form')).toBeNull();
  expect(text()).toContain('Run cccccccc works on this item. Its lead is session 0123456789ab.');
  expect(onStarted).toHaveBeenCalledTimes(1);
  await click('Show its lead');
  expect(openLive).toHaveBeenCalledWith('0123456789ab');
  // The row is drawn again in another group once the lead claims the item
  await act(async () => root.unmount()); root = createRoot(host);
  await show();
  expect(text()).toContain('Run cccccccc works on this item');
  // Not for an item of the same name under another sign-in
  await show({ signIn: 'run-a:2' });
  expect(text()).not.toContain('cccccccc');
});

it('sends one start for two clicks in one frame, and none beside one on its way', async () => {
  result = ready;
  await filled();
  await click('Check project');
  const answer = held<Status>();
  result = answer.promise;
  await act(async () => { primary().click(); primary().click(); });
  expect(asked().filter(r => r.action === 'start')).toHaveLength(1);
  // The row went and came back while the dialog is open: the form is not offered again
  await act(async () => root.unmount()); root = createRoot(host);
  await show();
  expect(text()).toContain('A start for this item is on its way');
  expect(button('Start unit…')!.disabled).toBe(true);
  await act(async () => answer.give(started));
  expect(text()).toContain('Run cccccccc works on this item');
  expect(onStarted).toHaveBeenCalledTimes(1);
});

it('asks for a check after a start whose answer was lost, also when the row went meanwhile', async () => {
  result = ready;
  await filled();
  await click('Check project');
  const answer = held<Status>();
  result = answer.promise;
  await act(async () => primary().click());
  await act(async () => root.unmount()); root = createRoot(host);
  await show();
  await act(async () => answer.refuse('The service went away.'));
  expect(host.querySelector('[role=alert]')!.textContent).toContain('The service went away. Nothing is started twice: check the project again');
  // The way back is a check, which names the run that did start. What was typed is still there
  await click('Start unit…');
  expect(primary().textContent).toBe('Check project');
  expect(field('Local build').value).toBe('npm test');
  result = { ...ready, start: { refused: 'There is already a run for this item in this project: run x is open.', held: { runId: RUN, session: '0123456789ab' } } };
  await click('Check project');
  expect(asked().filter(r => r.action === 'start')).toHaveLength(1);
  expect(text()).toContain('There is already a run for this item in this project');
  expect(text()).toContain('Run cccccccc, lead session 0123456789ab');
  expect(primary().textContent).toBe('Check project');
  expect(button('Show its lead')).toBeTruthy();
});

it('keeps what was checked after a no in the app’s dialog', async () => {
  result = { ...ready, base: BASE };
  await filled();
  await click('Check project');
  expect(text()).toContain('Starts from');
  expect(text()).toContain(ready.autoMode);
  vi.mocked(invoke).mockImplementationOnce(async () => { throw 'Cancelled'; });
  await act(async () => primary().click());
  expect(text()).toContain('Cancelled. No unit was started. origin/main in the checkout is as the app fetched it for the question.');
  // The question named the commit of its own fetch, and the folder and rights as they were then
  expect(text()).not.toContain('Starts from');
  expect(text()).not.toContain(ready.autoMode);
  expect(host.querySelector('[role=alert]')).toBeNull();
  expect(primary().textContent).toBe('Start unit…');
  expect(primary().disabled).toBe(false);
});

it('says that a start is a further attempt, and names the ended run in it', async () => {
  result = { ...ready, start: { earlier: EARLIER } };
  await filled();
  await click('Check project');
  expect(text()).toContain('This will be a further attempt: run dddddddd for this item ended with no merge recorded');
  result = started;
  await act(async () => primary().click());
  expect(asked()[1]).toEqual(expect.objectContaining({ action: 'start', runId: EARLIER }));
});

it('leads through no step while something stands in the way, and says what', async () => {
  result = { ...checked, blockers: ['/repo has no remote named origin, where the lead pushes. Add one with git remote add origin, then check again'], remote: undefined };
  await filled();
  await click('Check project');
  expect(text()).toContain('has no remote named origin');
  expect(primary().textContent).toBe('Check project');
  result = { ...checked, start: { refused: 'main/w-1 is closed in Work. Reopen it, or start from an open item' } };
  await click('Check project');
  expect(text()).toContain('Reopen it, or start from an open item');
  expect(primary().textContent).toBe('Check project');
  vi.mocked(invoke).mockImplementationOnce(async () => { throw 'Memory is not connected, so nobody can read sample/w-3'; });
  await click('Check project');
  expect(host.querySelector('[role=alert]')!.textContent).toContain('Memory is not connected');
});

it('leads through no step while no manifest can be made, and says why once', async () => {
  const why = 'Git gave no answer on the workflows at the base commit. Check again.';
  result = { ...ready, manifest: { refused: why } };
  await filled();
  await click('Check project');
  expect(text()).toContain(why);
  expect(primary().textContent).toBe('Check project');
  // The form has the reason already: from the settings, which it shows for every check
  result = { ...ready, autoMode: why, manifest: { refused: why } };
  await click('Check project');
  expect(text().split(why)).toHaveLength(2);
  // Nor twice when the start or a blocker says it. The service makes one reason of several blockers
  result = { ...ready, start: { refused: why }, manifest: { refused: why } };
  await click('Check project');
  expect(text().split(why)).toHaveLength(2);
  result = { ...ready, blockers: ['No remote', 'No build'], manifest: { refused: 'No remote. No build' } };
  await click('Check project');
  expect(text()).not.toContain('No remote. No build');
  // Another reason stands beside what else is in the way
  for (const other of [{ start: { refused: 'main/w-1 is closed' } }, { blockers: ['No remote'] }]) {
    result = { ...ready, ...other, manifest: { refused: why } };
    await click('Check project');
    expect(text()).toContain(why);
    expect(text()).toContain(other.blockers?.[0] ?? 'main/w-1 is closed');
  }
  result = ready;
  await click('Check project');
  expect(text()).not.toContain(why);
  expect(primary().textContent).not.toBe('Check project');
});

it('stops at a check that names no manifest, also after one that did', async () => {
  await filled();
  await click('Check project');
  expect(primary().textContent).toBe('Opt in…');
  // The answer to a step has none, and the check before it still holds
  result = { ...checked, optedIn: true, manifest: undefined };
  await click('Opt in…');
  expect(primary().textContent).toBe('Review charter…');
  await type('Local build', 'npm run build');
  // From here nothing is edited, as an edit forgets the check before it
  for (const manifest of [undefined, {}]) {
    result = { ...ready, blockers: ['No remote'] };
    await click('Check project');
    expect(primary().textContent).toBe('Check project');
    expect(text()).not.toContain('The check named no manifest');
    result = { ...ready, manifest };
    await click('Check project');
    expect(primary().textContent).toBe('Check project');
    expect(text()).toContain('The check named no manifest');
  }
});

it('says what to do for a closed item, and for no checkout, before anything is asked', async () => {
  await show({ status: 'closed' });
  await click('Start unit…');
  expect(text()).toContain('main/w-1 is closed. Reopen it, or start from an open item.');
  expect(host.querySelector('form')).toBeNull();
  await show();
  expect(text()).toContain('Choose the top folder of the checkout');
  expect(primary().disabled).toBe(true);
  // A picker closed with no choice changes nothing
  vi.mocked(pickDirectory).mockResolvedValueOnce(null);
  await click('Choose…');
  expect(text()).toContain('None chosen');
  expect(asked()).toEqual([]);
});

it('starts over when the unit was saved again meanwhile', async () => {
  await filled();
  result = { ...ready, revision: 'saved2' }; revision = 'saved2';
  await click('Check project');
  expect(text()).toContain('The saved unit changed. Check the project again');
  expect(text()).toContain('saved revision saved2');
  expect(primary().textContent).toBe('Check project');
});

it('names the roles this installation lacks, and offers no step then', async () => {
  gaps = ['members.engineer.role: no such role'];
  await filled();
  expect(text()).toContain('This installation lacks roles the unit needs: members.engineer.role: no such role');
  expect(primary().disabled).toBe(true);
});

it('says how a history in recovery is restored', async () => {
  result = { revision: 'saved1', recovery: { digest: 'x', backup: 'y' } };
  await filled();
  await click('Check project');
  expect(text()).toContain('history waits for a restore');
  expect(primary().textContent).toBe('Check project');
});

it('reaches the project’s runs from the form, and asks for a fresh check after them', async () => {
  // A launch nobody confirmed has no row in Live: its run is resolved here only
  result = { ...ready, start: { refused: 'There is already a run for this item in this project: resolve the uncertain launch of 0123456789ab in run x first', held: { runId: RUN, session: '0123456789ab' } } };
  vi.mocked(harnessApi.list).mockResolvedValue([]);
  await filled();
  await click('Check project');
  expect(text()).toContain('resolve the uncertain launch');
  // A session Live does not hold is named and has no link
  expect(text()).toContain('lead session 0123456789ab');
  expect(button('Show its lead')).toBeUndefined();
  await click('Unit runs…');
  expect(host.querySelector('.units-runs')).toBeTruthy();
  expect(asked()[asked().length - 1]).toEqual(expect.objectContaining({ action: 'status', repository: '/repo', source: undefined }));
  await click('Back to the item');
  expect(host.querySelector('.units-runs')).toBeNull();
  expect(field('Local build').value).toBe('npm test');
  expect(primary().textContent).toBe('Check project');
  expect(text()).not.toContain('resolve the uncertain launch');
});

// MCR-794: a unit starts from the remote's branch, whatever the checkout has of it
it('offers the branch the remote calls its own, sends the one written, and names no commit to the app', async () => {
  remotes = { '/repo': 'develop', '/other': 'trunk' };
  await show();
  await click('Start unit…');
  expect(field('Base branch').value).toBe('');
  await click('Choose…');
  expect(field('Base branch').value).toBe('develop');
  await type('Local build', 'npm test');
  await type('CI environment', 'test');
  await type('Base branch', 'release/2');
  // The same folder again keeps it; another folder has its own
  await click('Change…');
  expect(field('Base branch').value).toBe('release/2');
  result = { ...ready, base: BASE };
  await click('Check project');
  await act(async () => primary().click());
  expect(asked().map(r => [r.action, r.base])).toEqual([['status', 'release/2'], ['start', 'release/2']]);
  for (const request of asked()) expect(JSON.stringify(request)).not.toContain('a1b2c3d4e5f6');
});

it('takes another checkout’s own base with it', async () => {
  remotes = { '/repo': 'develop', '/other': 'trunk' };
  await filled();
  vi.mocked(pickDirectory).mockResolvedValueOnce('/other');
  await click('Change…');
  expect(field('Base branch').value).toBe('trunk');
});

it('leaves the base empty and says so where the checkout does not name the remote’s own branch', async () => {
  remotes = { '/repo': null };
  await filled();
  expect(field('Base branch').value).toBe('');
  expect(text()).toContain('This checkout does not say which branch its remote calls its own. Write the base branch as the remote names it, such as main.');
  expect(primary().disabled).toBe(true);
  await type('Base branch', 'main');
  expect(text()).not.toContain('Write the base branch');
  expect(primary().disabled).toBe(false);
});

it('says why the base could not be read, and never writes over a name typed meanwhile', async () => {
  const answer = held<string>();
  vi.mocked(invoke).mockImplementationOnce(async () => ({ yaml: shipped, revision })).mockImplementationOnce(async () => ({ definition, gaps })).mockImplementationOnce(() => answer.promise);
  await show(); await click('Start unit…'); await click('Choose…');
  await type('Base branch', 'release');
  await act(async () => answer.give('main'));
  expect(field('Base branch').value).toBe('release');
  vi.mocked(pickDirectory).mockResolvedValueOnce('/other');
  vi.mocked(invoke).mockRejectedValueOnce('Git did not answer for /other: timed out');
  await click('Change…');
  expect(field('Base branch').value).toBe('');
  expect(text()).toContain('Git did not answer for /other: timed out. Write the base branch');
});

it.each([
  [3, 'This checkout’s own main is 3 commits behind it. The unit does not start from that one.'],
  [1, 'This checkout’s own main is 1 commit behind it.'],
  [0, 'This checkout’s own main has it.'],
  [null, 'This checkout has no branch main of its own.'],
])('shows the commit the members start from, with a local branch %s behind, through the steps after the check', async (behind, said) => {
  result = { ...checked, base: { ...BASE, behind } };
  await filled();
  await click('Check project');
  const shown = () => {
    expect(text()).toContain('a1b2c3d4e5f6 of 2026-12-27T10:00:00+01:00: <b>Merge</b> one.');
    expect(text()).toContain(said);
  };
  shown();
  expect(host.querySelector('form b')).toBeNull();
  // Only the check fetched: the next answers do not repeat it
  result = { ...checked, optedIn: true };
  await click('Opt in…');
  shown();
  await type('Base branch', 'other');
  expect(text()).not.toContain('Starts from');
});

it('fetches for its check alone, and a later check that could not fetch names no earlier commit', async () => {
  result = { ...checked, base: { ...BASE, own: 'trunk' } };
  await filled();
  expect(asked()).toEqual([]);
  await click('Check project');
  expect(text()).toContain('The remote calls trunk its own branch now, not main.');
  result = { ...checked, optedIn: true };
  await click('Opt in…');
  expect(asked().map(r => [r.action, r.fetch])).toEqual([['status', true], ['optIn', undefined]]);
  expect(text()).toContain('Starts from');
  // Something else blocks, with the commit on show: the next check is another one
  await type('CI environment', 'other');
  result = { ...ready, base: BASE, blockers: ['The item is taken'] };
  await click('Check project');
  expect(text()).toContain('Starts from');
  result = { ...ready, blockers: ['The remote did not answer'] };
  await click('Check project');
  expect(text()).toContain('The remote did not answer');
  expect(text()).not.toContain('Starts from');
});

it('starts nothing where the base could not be fetched', async () => {
  const why = 'The remote did not answer within the time limit';
  result = { ...ready, blockers: [why] };
  await filled();
  await click('Check project');
  expect(text()).toContain(why);
  expect(primary().textContent).toBe('Check project');
});
