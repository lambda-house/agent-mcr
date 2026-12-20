// @vitest-environment happy-dom
import { act, useEffect, useRef, type ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { pickDirectory } from '../../utils/tauri';
import UnitLaunch from './UnitLaunch';
import { definition, shipped } from './fixture';
import type { Status } from './runtime';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('../../utils/tauri', () => ({ pickDirectory: vi.fn(async () => '/picked') }));

let root: Root;
let host: HTMLDivElement;
let result: unknown;
let revision: string;
let gaps: string[];
let contexts: unknown[];
const onStarted = vi.fn();
const onOpenSession = vi.fn();
const onLaunched = vi.fn();
const onUnconfirmed = vi.fn();
const status: Status = { revision: 'r', digest: 'abc', charter: 'abc', optedIn: false, approved: false, blockers: [], limitations: ['Local only'], runs: [] };
const ready: Status = { ...status, optedIn: true, approved: true };

const button = (label: string) => [...host.querySelectorAll('button')].find(b => b.textContent === label);
const click = (label: string) => act(async () => button(label)!.click());
const field = (label: string) => document.getElementById([...host.querySelectorAll('label')].find(l => l.textContent === label)!.htmlFor) as HTMLInputElement;
const type = (label: string, value: string) => act(async () => {
  const input = field(label);
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value);
  input.dispatchEvent(new Event('input', { bubbles: true }));
});
const primary = () => host.querySelector<HTMLButtonElement>('button[type=submit]')!;
/** What was asked of the runtime, in order */
const asked = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === 'unit_runtime').map(([, args]) => (args as { request: Record<string, unknown> }).request);
const commands = () => vi.mocked(invoke).mock.calls.map(([command]) => command);
const show = (props: Partial<Parameters<typeof UnitLaunch>[0]> = {}) => act(async () => root.render(
  <UnitLaunch folder="/repo" home="/home/me" isLive={() => true} onStarted={onStarted} onOpenSession={onOpenSession} onLaunched={onLaunched} onUnconfirmed={onUnconfirmed} {...props}/>));
/** An answer the test gives when it chooses */
function held<T>() {
  let give!: (value: T) => void;
  let refuse!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => { give = yes; refuse = no; });
  return { promise, give, refuse };
}

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  result = status; revision = 'r'; gaps = []; contexts = [];
  onStarted.mockReset(); onOpenSession.mockReset(); onLaunched.mockReset(); onUnconfirmed.mockReset();
  vi.mocked(pickDirectory).mockReset().mockResolvedValue('/picked');
  vi.mocked(invoke).mockReset().mockImplementation(async command => {
    switch (command) {
      case 'units_load': return { shipped, yaml: shipped, revision, runtime: true };
      case 'units_preview': return { definition, gaps };
      case 'unit_context': return { contexts };
      case 'unit_runtime': return result;
      default: throw new Error(command);
    }
  });
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it('shows the task at once, before any repository, with the saved unit and who runs', async () => {
  await show({ folder: '' });
  expect(field('Task').placeholder).toBe('Describe the change and how to test it');
  expect(field('Task').disabled).toBe(false);
  expect(host.textContent).toContain('Feature delivery');
  // The member that starts at a run's end is not part of this runtime
  expect(host.querySelector('.units-launch-line')!.textContent).toBe('Claude lead → engineers → independent review');
  expect(host.textContent).toContain('Local branch only. No delegated push or merge.');
  expect(host.textContent).toContain('Saved unit r; unsaved edits in Units are not started.');
  expect(host.querySelector('[aria-pressed=true]')!.textContent).toBe('Local');
  expect(host.textContent).toContain('None chosen');
  expect(primary().textContent).toBe('Check project');
  expect(primary().disabled).toBe(true);
  // Typing needs no repository, and asks the runtime nothing
  await type('Task', 'Fix addition');
  expect(commands()).toEqual(['units_load', 'units_preview']);
  // Only the picker names a folder
  await click('Choose…');
  expect(host.querySelector('.units-launch-value code')!.getAttribute('title')).toBe('/picked');
  expect(field('Task').value).toBe('Fix addition');
  expect(primary().disabled).toBe(false);
  expect(asked()).toEqual([]);
});

it('takes one step at a click and never goes on by itself', async () => {
  await show();
  expect(host.querySelector('.units-launch-value code')!.textContent).toBe('/repo');
  await type('Task', 'Fix addition');
  expect(asked()).toEqual([]);
  await click('Check project');
  expect(asked().map(r => r.action)).toEqual(['status']);
  expect(asked()[0]).toEqual(expect.objectContaining({ local: true, project: '', repository: '/repo', base: 'main', localBuild: 'local', ciEnvironment: 'none', revision: 'r', digest: undefined, issue: undefined }));
  expect(host.textContent).toContain('Opt-in required · Approval required');
  expect(host.textContent).toContain('Local only');
  result = { ...status, optedIn: true };
  await click('Opt in…');
  // The opt-in's answer starts no approval
  expect(asked().map(r => r.action)).toEqual(['status', 'optIn']);
  expect(asked()[1]).toEqual(expect.objectContaining({ digest: 'abc', issue: undefined }));
  result = ready;
  await click('Review charter…');
  // And an approval starts nothing
  expect(asked().map(r => r.action)).toEqual(['status', 'optIn', 'approve']);
  expect(onStarted).not.toHaveBeenCalled();
  result = { ...ready, started: { runId: 'run-1', member: 'supervisor', session: 'lead-1' } };
  await click('Start unit…');
  expect(asked().map(r => r.action)).toEqual(['status', 'optIn', 'approve', 'start']);
  // Only the start carries the task
  expect(asked()[3]).toEqual(expect.objectContaining({ action: 'start', local: true, issue: 'Fix addition', project: '', repository: '/repo', base: 'main', revision: 'r', digest: 'abc' }));
  expect(asked().slice(0, 3).every(r => r.issue === undefined)).toBe(true);
  // The lead is the session the service named for this start
  expect(onStarted).toHaveBeenCalledTimes(1);
  expect(onStarted).toHaveBeenCalledWith('lead-1', true);
  expect(field('Task').value).toBe('');
});

it('skips the steps a fresh status shows done, and stays at the check while something blocks', async () => {
  await show();
  result = { ...ready, blockers: ['Claude is not signed in'] };
  await click('Check project');
  expect(host.textContent).toContain('Claude is not signed in');
  expect(primary().textContent).toBe('Check project');
  expect(button('Start unit…')).toBeUndefined();
  result = ready;
  await click('Check project');
  expect(host.textContent).toContain('Project opted in · Charter approved');
  expect(primary().textContent).toBe('Start unit…');
  // No task, no start
  expect(primary().disabled).toBe(true);
  await type('Task', '  ');
  expect(primary().disabled).toBe(true);
  await type('Task', 'Fix addition');
  expect(primary().disabled).toBe(false);
});

it('keeps the task and the checked status when the person says no', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  vi.mocked(invoke).mockRejectedValueOnce('Cancelled');
  await click('Start unit…');
  expect(host.textContent).toContain('Cancelled. Nothing was changed.');
  expect(host.querySelector('[role=alert]')).toBeNull();
  expect(field('Task').value).toBe('Fix addition');
  expect(primary().textContent).toBe('Start unit…');
  expect(onStarted).not.toHaveBeenCalled();
});

it('keeps the task after a refusal, asks for a new check and never sends the start again by itself', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  vi.mocked(invoke).mockRejectedValueOnce('The runner did not answer');
  await click('Start unit…');
  expect(host.querySelector('[role=alert]')!.textContent).toContain('The runner did not answer Nothing is started twice: check the project, and open Unit runs if a launch is unconfirmed.');
  expect(field('Task').value).toBe('Fix addition');
  expect(primary().textContent).toBe('Check project');
  expect(asked().filter(r => r.action === 'start')).toHaveLength(1);
  expect(onStarted).not.toHaveBeenCalled();
  // The check shows what the service knows of the launch
  result = { ...ready, blockers: ['Check the unconfirmed launch before starting another session'] };
  await click('Check project');
  expect(host.textContent).toContain('Check the unconfirmed launch before starting another session');
  expect(button('Start unit…')).toBeUndefined();
  expect(asked().filter(r => r.action === 'start')).toHaveLength(1);
});

it('sends one request for two clicks', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  const answer = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => answer.promise);
  await act(async () => { primary().click(); primary().click(); });
  expect(primary().disabled).toBe(true);
  await act(async () => { primary().click(); });
  expect(asked().filter(r => r.action === 'start')).toHaveLength(1);
  expect(host.textContent).toContain('Waiting for the runtime…');
  // The task can still be read and changed while the runtime answers
  expect(field('Task').disabled).toBe(false);
  await act(async () => answer.give({ ...ready, started: { runId: 'run-1', member: 'supervisor', session: 'lead-1' } }));
  expect(onStarted).toHaveBeenCalledTimes(1);
});

it('drops an answer for a binding the form no longer shows', async () => {
  await show();
  await type('Task', 'Fix addition');
  const answer = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => answer.promise);
  await act(async () => { primary().click(); });
  // The host points at another folder meanwhile
  await show({ folder: '/other' });
  await act(async () => answer.give(ready));
  expect(host.querySelector('.units-launch-state')).toBeNull();
  expect(primary().textContent).toBe('Check project');
  expect(primary().disabled).toBe(false);
  expect(host.querySelector('.units-launch-value code')!.getAttribute('title')).toBe('/other');
  expect(field('Task').value).toBe('Fix addition');
  // A typed base asks for a new check too
  result = ready;
  await click('Check project');
  expect(primary().textContent).toBe('Start unit…');
  await type('Base', 'release');
  expect(primary().textContent).toBe('Check project');
  expect(host.querySelector('.units-launch-state')).toBeNull();
});

it('reports a start that was confirmed after the form closed without moving the focus', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  const answer = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => answer.promise);
  await act(async () => { primary().click(); });
  await act(async () => root.unmount());
  await act(async () => answer.give({ ...ready, started: { runId: 'run-1', member: 'supervisor', session: 'lead-1' } }));
  expect(onStarted).toHaveBeenCalledWith('lead-1', false);
  root = createRoot(host);
});

// Defensive only: the service refuses a revision saved over with STALE ('reads the saved unit again when the service refuses…') and never answers under another one
it('acts on nothing of a success under another saved revision, which the service does not send', async () => {
  await show();
  await type('Task', 'Fix addition');
  revision = 'newer';
  result = { ...ready, revision: 'newer' };
  await click('Check project');
  expect(host.textContent).toContain('The saved unit changed. Check the project again: a changed charter needs a new approval.');
  expect(host.querySelector('.units-launch-state')).toBeNull();
  expect(primary().textContent).toBe('Check project');
  // The saved unit is read again, and the next check names the new revision
  expect(host.textContent).toContain('Saved unit newer;');
  await click('Check project');
  expect(asked()[1]).toEqual(expect.objectContaining({ action: 'status', revision: 'newer' }));
  expect(primary().textContent).toBe('Start unit…');
  expect(field('Task').value).toBe('Fix addition');
});

it('does not guess a lead the service did not name', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  result = { ...ready, runs: [{ confirmed: true, runId: 'run-1', digest: 'abc', issue: 'Fix addition', member: 'supervisor', session: 'lead-1', head: null }] };
  await click('Start unit…');
  expect(onStarted).not.toHaveBeenCalled();
  expect(host.textContent).toContain("The unit started. This service did not name the lead's session: open Unit runs to find it.");
  expect(field('Task').value).toBe('');
});

it('asks for a Work project explicitly, and a change of mode discards the task and the approval', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  expect(host.textContent).not.toContain('CI environment');
  await click('Work project');
  expect(primary().textContent).toBe('Check project');
  expect(field('Backlog issue').value).toBe('');
  expect(field('Backlog issue').placeholder).toBe('Jira key or Work item');
  expect(host.textContent).toContain('Approving this charter lets the lead push, open a pull request and merge without another prompt.');
  // Nothing of a project is assumed from the folder
  expect(primary().disabled).toBe(true);
  await type('Work project', 'demo'); await type('Local build', 'build'); await type('CI environment', 'test');
  await click('Check project');
  expect(asked()[1]).toEqual(expect.objectContaining({ action: 'status', project: 'demo', repository: '/repo', base: 'main', localBuild: 'build', ciEnvironment: 'test' }));
  expect(asked()[1].local).toBeUndefined();
  await type('Backlog issue', 'w-1');
  result = { ...ready, started: { runId: 'run-2', member: 'supervisor', session: 'lead-2' } };
  await click('Start unit…');
  expect(asked()[2]).toEqual(expect.objectContaining({ action: 'start', issue: 'w-1', project: 'demo', revision: 'r', digest: 'abc' }));
  expect(onStarted).toHaveBeenCalledWith('lead-2', true);
});

it('says why nothing can start, starts nothing, and keeps the runs reachable', async () => {
  const unavailable = vi.fn((agent?: string) => agent === 'claude' ? 'Claude Code is not installed. No other agent is started in its place.' : '');
  await show({ unavailable });
  expect(unavailable).toHaveBeenCalledWith('claude');
  expect(host.querySelector('[role=status]')!.textContent).toBe('Claude Code is not installed. No other agent is started in its place.');
  expect(primary().disabled).toBe(true);
  await type('Task', 'Fix addition');
  expect(primary().disabled).toBe(true);
  await act(async () => { host.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
  expect(asked()).toEqual([]);
  // History and recovery need no agent
  expect(button('Unit runs…')!.disabled).toBe(false);
});

it('shows the roles this installation lacks, but not the inactive member\'s', async () => {
  gaps = ['members.evaluator.role: no role evaluator-claude', 'members.validator.role: no role validator-claude'];
  await show();
  const text = host.textContent!;
  expect(text).toContain('This installation lacks roles the unit needs: members.validator.role: no role validator-claude');
  expect(text).not.toContain('evaluator');
});

it('takes the base of the repository\'s earlier runs until one is typed', async () => {
  contexts = [{ local: true, project: 'local:1', repository: '/repo', base: 'develop', localBuild: 'local', ciEnvironment: 'none' }];
  await show();
  expect(invoke).toHaveBeenCalledWith('unit_context', { repository: '/repo' });
  expect(field('Base').value).toBe('develop');
  // The saved unit is read whatever the binding became meanwhile
  expect(host.textContent).toContain('Feature delivery');
  expect(primary().disabled).toBe(false);
  await type('Base', 'release');
  await click('Check project');
  expect(asked()[0]).toEqual(expect.objectContaining({ base: 'release' }));
});

it('shows the runs in place and keeps the task for the way back', async () => {
  await show();
  await type('Task', 'Fix addition');
  result = { ...ready, runs: [{ confirmed: true, runId: 'abcdef0123', digest: 'abc', issue: 'Earlier task', member: 'supervisor', session: 'lead-0', head: null }] };
  await click('Unit runs…');
  expect(host.querySelector('form')!.hidden).toBe(true);
  expect(host.querySelector('.units-run h4')!.textContent).toBe('Run abcdef01 · Earlier task');
  await click('lead · lead-0');
  expect(onOpenSession).toHaveBeenCalledWith('lead-0');
  await click('Back to the task');
  expect(host.querySelector('form')!.hidden).toBe(false);
  expect(field('Task').value).toBe('Fix addition');
  // What was done among the runs may have changed the project
  expect(primary().textContent).toBe('Check project');
});

it('offers a retry when the saved unit cannot be read, and sends no request without it', async () => {
  vi.mocked(invoke).mockRejectedValueOnce('The preset file is locked');
  await show();
  expect(host.querySelector('[role=alert]')!.textContent).toContain('The preset file is locked');
  expect(primary().disabled).toBe(true);
  expect(field('Task').disabled).toBe(false);
  await click('Retry');
  expect(host.querySelector('[role=alert]')).toBeNull();
  expect(primary().disabled).toBe(false);
  expect(asked()).toEqual([]);
});

it('opens the runs once the saved unit could not be read, so an opt-in can be withdrawn, and starts nothing (MCR-671)', async () => {
  let fail: ((reason: unknown) => void) | undefined;
  let reads = 0;
  vi.mocked(invoke).mockImplementation(async command => {
    switch (command) {
      case 'units_load': if (reads++) throw 'The preset file is locked'; return new Promise((_, no) => { fail = no; });
      case 'unit_context': return { contexts };
      case 'unit_runtime': return result;
      default: throw new Error(command);
    }
  });
  await show();
  // Not while the read is still under way: the runs would read it a second time
  expect(button('Unit runs…')!.disabled).toBe(true);
  await act(async () => fail!('The preset file is locked'));
  expect(primary().disabled).toBe(true);
  expect(button('Unit runs…')!.disabled).toBe(false);
  await click('Unit runs…');
  result = { revision: '', optedIn: false, approved: false, runs: [] };
  await click('Revoke opt-in…');
  expect(asked()).toEqual([expect.objectContaining({ action: 'revoke', repository: '/repo', revision: '', digest: undefined })]);
  expect(host.textContent).toContain('Project opt-in revoked.');
  await click('Back to the task');
  expect(primary().disabled).toBe(true);
  expect(asked()).toHaveLength(1);
});

it('keeps the reason and the retry of a failed read whatever the binding becomes meanwhile (MCR-671)', async () => {
  // The read of the saved unit fails, and the repository's earlier base arrives by itself
  contexts = [{ local: true, project: 'local:1', repository: '/repo', base: 'develop', localBuild: 'local', ciEnvironment: 'none' }];
  vi.mocked(invoke).mockRejectedValueOnce('The preset file is locked');
  await show();
  const alert = () => host.querySelector('[role=alert]');
  expect(field('Base').value).toBe('develop');
  expect(alert()!.textContent).toContain('The preset file is locked');
  expect(primary().disabled).toBe(true);
  // A typed base and another folder leave it too
  await type('Base', 'release');
  await click('Change…');
  expect(alert()!.textContent).toContain('The preset file is locked');
  await click('Retry');
  expect(alert()).toBeNull();
  expect(primary().disabled).toBe(false);
  expect(asked()).toEqual([]);
});

// What the service says to a revision saved over (`unit_runtime.rs`, STALE): a refusal, never an answer under the new one
const STALE = 'The project, preset, sign-in or roles changed. Review the current charter again.';

it('reads the saved unit again when the service refuses the revision it was asked with', async () => {
  await show();
  await type('Task', 'Fix addition');
  revision = 'newer';
  vi.mocked(invoke).mockImplementationOnce(async () => { throw STALE; });
  await click('Check project');
  expect(host.querySelector('[role=alert]')!.textContent).toContain(STALE);
  expect(host.textContent).toContain('Saved unit newer;');
  result = { ...ready, revision: 'newer' };
  await click('Check project');
  expect(asked().map(r => r.revision)).toEqual(['r', 'newer']);
  expect(primary().textContent).toBe('Start unit…');
  expect(field('Task').value).toBe('Fix addition');
});

it('names the run that already holds the task after a lost answer, and asks for no second start', async () => {
  const live = vi.fn(() => true);
  await show({ isLive: live });
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  // The start reached the service; its answer did not reach the form
  vi.mocked(invoke).mockRejectedValueOnce('The service did not answer');
  await click('Start unit…');
  result = { ...ready, runs: [{ confirmed: true, runId: 'run-12345678', digest: 'abc', issue: 'Fix addition', member: 'supervisor', session: 'lead-1', head: null }] };
  await click('Check project');
  expect(host.textContent).toContain('Run run-1234 already holds this task. Describe a new task, or open Unit runs for this one.');
  expect(primary().textContent).toBe('Start unit…');
  expect(primary().disabled).toBe(true);
  expect(primary().title).toBe('This task already has a run');
  await act(async () => primary().form!.requestSubmit());
  expect(asked().filter(r => r.action === 'start')).toHaveLength(1);
  // Its lead is the one the service recorded, and is shown on a click only
  expect(onStarted).not.toHaveBeenCalled();
  await click('Show its lead');
  expect(onOpenSession).toHaveBeenCalledWith('lead-1');
  // Another task is another run
  await type('Task', 'Fix subtraction');
  expect(host.textContent).not.toContain('already holds this task');
  expect(primary().disabled).toBe(false);
});

it('says an unconfirmed launch of the same task is unconfirmed, and links to no session', async () => {
  await show();
  result = { ...ready, runs: [{ confirmed: false, runId: 'run-12345678', digest: 'abc', issue: 'Fix addition', member: 'supervisor', session: 'lead-1', head: null }] };
  await click('Check project');
  await type('Task', '  Fix addition ');
  expect(host.textContent).toContain('Run run-1234 already holds this task, and its launch is unconfirmed. Describe a new task, or open Unit runs for this one.');
  expect(button('Show its lead')).toBeUndefined();
  expect(primary().disabled).toBe(true);
});

it('says a launch closed as missing was closed, not that it is unconfirmed (MCR-671)', async () => {
  await show();
  result = { ...ready, runs: [{ confirmed: false, closed: true, runId: 'run-12345678', digest: 'abc', issue: 'Fix addition', member: 'supervisor', session: 'lead-1', head: null }] };
  await click('Check project');
  await type('Task', 'Fix addition');
  expect(host.textContent).toContain('Run run-1234 already holds this task, though its launch was closed as missing. Describe a new task, or open Unit runs and replace its ended lead.');
  expect(host.textContent).not.toContain('unconfirmed');
  expect(button('Show its lead')).toBeUndefined();
  expect(primary().disabled).toBe(true);
});

it('says in the open form that a start was confirmed after its folder changed, and offers the sent task no more (MCR-671)', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  const answer = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => answer.promise);
  await act(async () => { primary().click(); });
  // The host points at another folder while the confirmation is open
  await show({ folder: '/other' });
  await act(async () => answer.give({ ...ready, started: { runId: 'run-1', member: 'supervisor', session: 'lead-1' } }));
  expect(onStarted).toHaveBeenCalledWith('lead-1', false);
  expect([...host.querySelectorAll('[role=status]')].map(p => p.textContent)).toContain('The unit started in /repo: its lead is in Live\'s list. Check the project again before another start.');
  expect(field('Task').value).toBe('');
  expect(host.querySelector('.units-launch-value code')!.getAttribute('title')).toBe('/other');
  expect(primary().textContent).toBe('Check project');
  // The next request is about the project shown now
  await click('Check project');
  expect(host.textContent).not.toContain('The unit started in /repo');
  expect(asked().filter(r => r.action === 'start')).toHaveLength(1);
});

it('keeps a task typed while the start of another one was confirmed for the earlier folder (MCR-671)', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  const answer = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => answer.promise);
  await act(async () => { primary().click(); });
  await show({ folder: '/other' });
  await type('Task', 'Fix subtraction');
  await act(async () => answer.give({ ...ready, started: { runId: 'run-1', member: 'supervisor', session: 'lead-1' } }));
  expect(host.textContent).toContain('The unit started in /repo: its lead is in Live\'s list.');
  expect(field('Task').value).toBe('Fix subtraction');
});

it('says in the form that a member\'s launch failed after its runs were left, and tells the host once the form is closed (MCR-671)', async () => {
  await show();
  result = { ...ready, runs: [{ confirmed: true, runId: 'abcdef0123', digest: 'abc', issue: 'Earlier task', member: 'supervisor', session: 'lead-0', head: null }] };
  await click('Unit runs…');
  const answer = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => answer.promise);
  await act(async () => { button('Start engineer…')!.click(); });
  await click('Back to the task');
  // The runs are opened again before the answer: it is said above them, and stays on the way back and under a new binding
  await click('Unit runs…');
  await act(async () => answer.refuse('The runner did not answer. Unit launch unconfirmed. Check Live for eng-1 before proceeding.'));
  const said = () => [...host.querySelectorAll('[role=alert]')].find(a => a.textContent?.startsWith('The runner did not answer. Unit launch unconfirmed. Check Live for eng-1 before proceeding. Nothing is started twice: open Unit runs for /repo to check the launch.'));
  expect(said()).toBeDefined();
  expect(said()!.closest('form')).toBeNull();
  expect(onLaunched).toHaveBeenCalledTimes(1);
  expect(onUnconfirmed).not.toHaveBeenCalled();
  await click('Back to the task');
  await type('Base', 'release');
  expect(said()).toBeDefined();
  // Another one is said beside it, and each goes when dismissed
  await click('Unit runs…');
  const other = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => other.promise);
  await act(async () => { button('Start engineer…')!.click(); });
  await click('Back to the task');
  await act(async () => other.refuse('The service did not answer.'));
  const also = () => [...host.querySelectorAll('[role=alert]')].find(a => a.textContent?.startsWith('The service did not answer. Nothing is started twice: open Unit runs for /repo to check the launch.'));
  expect(said()).toBeDefined();
  expect(also()).toBeDefined();
  await act(async () => [...said()!.querySelectorAll('button')].find(b => b.textContent === 'Dismiss')!.click());
  expect(said()).toBeUndefined();
  expect(also()).toBeDefined();
  await act(async () => [...also()!.querySelectorAll('button')].find(b => b.textContent === 'Dismiss')!.click());
  expect(also()).toBeUndefined();
  // The same after the whole form is gone: only the host can say it
  await click('Unit runs…');
  const second = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => second.promise);
  await act(async () => { button('Start engineer…')!.click(); });
  await act(async () => root.unmount());
  await act(async () => second.refuse('The runner did not answer.'));
  expect(onUnconfirmed).toHaveBeenCalledTimes(1);
  expect(onUnconfirmed).toHaveBeenCalledWith('The runner did not answer. Nothing is started twice: open Unit runs for /repo to check the launch.');
  root = createRoot(host);
});

it('tells the host of a start that failed after the form closed', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  const answer = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => answer.promise);
  await act(async () => { primary().click(); });
  await act(async () => root.unmount());
  await act(async () => answer.refuse('The runner did not answer. Unit launch unconfirmed. Check Live for lead-1 before proceeding.'));
  expect(onUnconfirmed).toHaveBeenCalledTimes(1);
  expect(onUnconfirmed.mock.calls[0][0]).toContain('Unit launch unconfirmed. Check Live for lead-1 before proceeding. Nothing is started twice');
  expect(onStarted).not.toHaveBeenCalled();
  root = createRoot(host);
});

it('tells the host nothing of a no or of a failed check after the form closed', async () => {
  for (const [label, reason] of [['Start unit…', 'Cancelled'], ['Check project', 'The service did not answer']] as const) {
    await show();
    result = ready;
    if (label === 'Start unit…') { await click('Check project'); await type('Task', 'Fix addition'); }
    const answer = held<Status>();
    vi.mocked(invoke).mockImplementationOnce(() => answer.promise);
    await act(async () => { button(label)!.click(); });
    await act(async () => root.unmount());
    await act(async () => answer.refuse(reason));
    root = createRoot(host);
  }
  expect(onUnconfirmed).not.toHaveBeenCalled();
});

it('shows a start that failed while the base was being changed: the failure is a fact about the launch', async () => {
  await show();
  result = ready;
  await click('Check project');
  await type('Task', 'Fix addition');
  const answer = held<Status>();
  vi.mocked(invoke).mockImplementationOnce(() => answer.promise);
  await act(async () => { primary().click(); });
  // Another folder from the host while the confirmation is open
  await show({ folder: '/other' });
  await act(async () => answer.refuse('Unit launch unconfirmed. Check Live for lead-1 before proceeding.'));
  expect(host.querySelector('[role=alert]')!.textContent).toContain('Unit launch unconfirmed.');
  expect(onUnconfirmed).not.toHaveBeenCalled();
  expect(field('Task').value).toBe('Fix addition');
  expect(primary().textContent).toBe('Check project');
});

it('gives the task the keyboard when it opens, after the dialog around it took the focus for its first control', async () => {
  // As `Dialog` does: its effect runs after the form's and focuses the first control it holds
  function Around({ children }: { children: ReactNode }) {
    const first = useRef<HTMLButtonElement>(null);
    useEffect(() => { first.current!.focus(); }, []);
    return <><button ref={first}>Close dialog</button>{children}</>;
  }
  await act(async () => root.render(
    <Around><UnitLaunch folder="/repo" isLive={() => true} onStarted={onStarted} onOpenSession={onOpenSession} onLaunched={onLaunched}/></Around>));
  expect(document.activeElement).toBe(field('Task'));
});

it('does not take the base of earlier runs under a request in flight', async () => {
  const known = held<{ contexts: unknown[] }>();
  const answer = held<Status>();
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case 'units_load': return { shipped, yaml: shipped, revision, runtime: true };
      case 'units_preview': return { definition, gaps };
      case 'unit_context': return known.promise;
      case 'unit_runtime': return answer.promise;
      default: throw new Error(command);
    }
  });
  await show();
  await act(async () => { primary().click(); });
  await act(async () => known.give({ contexts: [{ local: true, project: '', repository: '/repo', base: 'develop', localBuild: 'local', ciEnvironment: 'none' }] }));
  await act(async () => answer.give(ready));
  // The check that was asked is the one that is shown: under the base it named
  expect(field('Base').value).toBe('main');
  expect(host.querySelector('.units-launch-state')).not.toBeNull();
});
