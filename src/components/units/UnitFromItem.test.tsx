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
const checked: Status = { revision: 'saved1', digest: 'abc', covered: 'shown', charter: 'abc', optedIn: false, approved: false, blockers: [], limitations: ['A named limit'], autoMode: 'Whether a root covers the folder', runs: [], remote: 'https://github.com/acme/app', start: {} };
const ready: Status = { ...checked, optedIn: true, approved: true };
const started: Status = { ...ready, start: undefined, started: { runId: RUN, member: 'supervisor', session: '0123456789ab' } };

let root: Root; let host: HTMLDivElement;
let result: unknown; let revision: string; let gaps: string[];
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
  result = checked; revision = 'saved1'; gaps = [];
  onStarted.mockReset(); forgetItemStarts();
  // Live's list, for which session can be opened
  vi.mocked(harnessApi.list).mockReset().mockResolvedValue([{ id: '0123456789ab' }] as never);
  vi.mocked(pickDirectory).mockReset().mockResolvedValue('/repo');
  vi.mocked(invoke).mockReset().mockImplementation(async command => {
    switch (command) {
      case 'units_load': return { yaml: shipped, revision };
      case 'units_preview': return { definition, gaps };
      case 'unit_runtime': return result;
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
  expect(asked()[0].issueKey).toBe('MCR-9');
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
  expect(asked()[0].issueKey).toBeUndefined();
  await type('Jira issue', 'MCR-2');
  expect(text()).toContain('MCR-2 differs from the item, which has no Jira label. The unit gets MCR-2.');
});

it('goes one step at a click: check, opt in, charter, start', async () => {
  await filled();
  expect(primary().textContent).toBe('Check project');
  await click('Check project');
  expect(asked()[0]).toEqual(expect.objectContaining({ action: 'status', project: 'main', repository: '/repo', base: 'main', localBuild: 'npm test', ciEnvironment: 'test', revision: 'saved1', issue: 'w-1', issueKey: 'MCR-426' }));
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
  expect(asked().slice(1).map(r => [r.digest, r.issue, r.issueKey, r.covered])).toEqual([['abc', undefined, undefined, undefined], ['abc', undefined, undefined, undefined]]);
  expect(text()).toContain('https://github.com/acme/app');
  expect(onStarted).not.toHaveBeenCalled();
  result = started;
  await act(async () => primary().click());
  expect(asked()[3]).toEqual(expect.objectContaining({ action: 'start', digest: 'abc', covered: 'shown', issue: 'w-1', issueKey: 'MCR-426', runId: undefined }));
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
  result = ready;
  await filled();
  await click('Check project');
  vi.mocked(invoke).mockImplementationOnce(async () => { throw 'Cancelled'; });
  await act(async () => primary().click());
  expect(text()).toContain('Cancelled. Nothing was changed.');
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
  vi.mocked(invoke).mockImplementationOnce(async () => { throw 'Connect Work memory and refresh Units under the current sign-in'; });
  await click('Check project');
  expect(host.querySelector('[role=alert]')!.textContent).toContain('Connect Work memory');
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
  expect(asked()[asked().length - 1]).toEqual(expect.objectContaining({ action: 'status', project: 'main', repository: '/repo', issue: undefined }));
  await click('Back to the item');
  expect(host.querySelector('.units-runs')).toBeNull();
  expect(field('Local build').value).toBe('npm test');
  expect(primary().textContent).toBe('Check project');
  expect(text()).not.toContain('resolve the uncertain launch');
});
