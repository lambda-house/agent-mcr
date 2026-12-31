// @vitest-environment happy-dom
import { readFileSync } from 'node:fs';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { pickDirectory } from '../../utils/tauri';
import { useFeatures } from '../../utils/features';
import { harnessApi } from '../../utils/harness';
import { useSessionsView } from '../../sessionsView';
import UnitFromItem from './UnitFromItem';
import { TYPING, UnitDraftHost, UnitStartHost, forgetUnitStarts, type WorkBehind, type WorkSource } from './UnitStart';
import { DraftRows, useDrafts } from './UnitDrafts';
import { definition, shipped } from './fixture';
import { QUESTION_LABEL, type Manifest, type Status, type UnitDraft } from './runtime';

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
const checked: Status = { revision: 'saved1', digest: 'abc', covered: 'shown', charter: 'abc', optedIn: false, approved: false, blockers: [], limitations: ['A named limit', 'supervisor · lead · claude'], roles: 'supervisor · lead · claude', rights: 'supervisor: up to 3 executors, owner words merge, push', autoMode: 'Whether a root covers the folder', runs: [], remote: 'https://github.com/acme/app', base: BASE, start: {}, manifest: manifest(), loses: [] };
const approved: Status = { ...checked, optedIn: true, approved: true };
const started: Status = { ...approved, start: undefined, started: { runId: RUN, member: 'supervisor', session: '0123456789ab' } };

/** The pane's own read, where a test gives one */
let behind: WorkBehind | undefined;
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
const area = (label: string) => field(label) as unknown as HTMLTextAreaElement;
const write = (label: string, value: string) => act(async () => {
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(area(label), value);
  area(label).dispatchEvent(new Event('input', { bubbles: true }));
});
const asked = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === 'unit_runtime').map(([, args]) => (args as { request: Record<string, unknown> }).request);
const actions = () => asked().map(r => r.action);
const show = (patch: Partial<WorkSource> | null = {}) => act(async () => root.render(<><UnitFromItem item={patch ? { ...item, ...patch } : undefined}/><UnitStartHost behind={behind ?? { signIn: patch?.signIn ?? item.signIn }} onStarted={onStarted}/></>));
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
const fetches = () => asked().filter(r => r.fetch).length;
/** The app names the remote's commit only where it was asked to fetch it */
let named: boolean;
const answered = (request: { fetch?: boolean }, status: unknown) => request.fetch || !status || named ? status : { ...status, base: undefined };
/** An answer the test gives when it chooses */
function held<T>() {
  let give!: (value: T) => void; let refuse!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => { give = yes; refuse = no; });
  return { promise, give, refuse };
}
const DRAFT = '9'.repeat(32);
const PLAN = { scopeIn: ['The start form'], scopeOut: ['<b>Local</b> units'], criteria: ['Every field can be edited', 'A used draft starts nothing'] };
/** A session's draft as the app reads it for the form */
const drafted = (patch: Partial<UnitDraft> = {}): UnitDraft => ({ id: DRAFT, by: 'Backlog <i>lead</i>', at: Date.now(), until: Date.now() + 1000, reference: 'INFRA-247', source: { kind: 'jira', key: 'INFRA-247' }, checkout: '/repo', base: 'main', localBuild: 'npm test', ciEnvironment: 'test', ...PLAN, ...patch });
let draft: () => UnitDraft;
/** The row of the Work pane and the form it opens */
const openDraft = async (by = 'Backlog <i>lead</i>') => {
  useDrafts.setState({ drafts: [{ id: DRAFT, by, session: null, reference: 'INFRA-247', at: Date.now() }] });
  await act(async () => root.render(<><DraftRows/><UnitStartHost behind={{}} onStarted={onStarted}/><UnitDraftHost onStarted={onStarted}/></>));
  await click('Open the form…');
};
const planOf = (r: Record<string, unknown>) => [r.plan, r.draft];
/** The next start is answered so, and each check with `result` */
let onStart: () => unknown;

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [{ id: 'work-units', on: true }] } as never });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  behind = undefined; named = false; result = checked; revision = 'saved1'; gaps = []; remotes = { '/repo': 'main' }; onStart = () => started; draft = drafted; useDrafts.setState({ drafts: [] });
  onStarted.mockReset(); forgetUnitStarts();
  // Live's list, for which session can be opened
  vi.mocked(harnessApi.list).mockReset().mockResolvedValue([{ id: '0123456789ab' }] as never);
  vi.mocked(pickDirectory).mockReset().mockResolvedValue('/repo');
  vi.mocked(invoke).mockReset().mockImplementation(async (command, args) => {
    switch (command) {
      case 'units_load': return { yaml: shipped, revision };
      case 'units_preview': return { definition, gaps };
      case 'unit_runtime': {
        const { request } = args as { request: { action: string; fetch?: boolean } };
        return request.action === 'start' ? onStart() : answered(request, await (typeof result === 'function' ? result() : result));
      }
      case 'unit_draft': return draft();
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

it('offers the three roles for a single run and omits unchanged choices', async () => {
  const role = { defaults: { model: 'opus', effort: 'high' }, model: true, models: ['opus', 'sonnet'], efforts: ['medium', 'high'] };
  result = { ...checked, offers: { supervisor: role, engineer: role, validator: { ...role, defaults: { effort: 'medium' } } } };
  await filled();
  await click('Continue');
  for (const seat of ['Lead', 'Engineer', 'Validator']) {
    expect(field(seat + ' model').value).toBe('');
    expect(field(seat + ' effort').value).toBe('');
    expect(field(seat + ' model').list?.options.length).toBe(2);
  }
  expect(field('Validator effort').textContent).toContain('Role (medium)');
  await click('Continue');
  await click('Approve and start…');
  expect(asked().every(r => r.choices === undefined)).toBe(true);
});

it('distinguishes draft choices, rechecks edits and starts with only this run’s choices', async () => {
  const choices = { supervisor: { model: 'sonnet', effort: 'medium' } };
  const offers = { supervisor: { defaults: { model: 'opus', effort: 'high' }, model: true, models: ['opus', 'sonnet'], efforts: ['medium', 'high'] } };
  draft = () => drafted({ choices });
  result = { ...checked, offers, manifest: manifest({ members: { supervisor: { role: 'lead', agent: 'claude', ...choices.supervisor } } }) };
  await openDraft();
  await settle(TYPING);
  await click('Continue');
  expect(asked()[asked().length - 1]?.choices).toEqual(choices);
  expect(text()).toContain('Draft differs from the role');
  expect(field('Lead model').value).toBe('sonnet');
  expect(field('Lead effort').value).toBe('medium');
  await type('Lead model', 'bad id');
  result = () => { throw new Error('supervisor: bad model'); };
  await click('Check choices');
  expect(text()).toContain('supervisor: bad model');
  expect(head('Start').disabled).toBe(true);
  await type('Lead model', 'opus[1m]');
  await act(async () => {
    const effort = field('Lead effort');
    effort.value = '';
    effort.dispatchEvent(new Event('change', { bubbles: true }));
  });
  result = { ...checked, offers, manifest: manifest({ members: { supervisor: { role: 'lead', agent: 'claude', model: 'opus[1m]', effort: 'high' } } }) };
  await click('Check choices');
  expect(asked()[asked().length - 1]?.choices).toEqual({ supervisor: { model: 'opus[1m]' } });
  await click('Continue');
  await click('Approve and start…');
  expect(asked()[asked().length - 1]).toMatchObject({ action: 'start', choices: { supervisor: { model: 'opus[1m]' } } });
});

it('goes through three steps, one open at a time, with one request for the approval and the start', async () => {
  await filled();
  // The check that runs by itself asks no network, and names no commit
  expect(asked()).toEqual([expect.objectContaining({ action: 'status', repository: '/repo', base: 'main', localBuild: 'npm test', ciEnvironment: 'test', revision: 'saved1', source: { kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-426' } })]);
  expect([asked()[0].local, asked()[0].fetch]).toEqual([undefined, undefined]);
  expect(text()).not.toContain('a1b2c3d');
  expect(text()).toContain('Continue reads the newest commit of this branch from the remote.');
  expect(open()).toEqual(['Work']);
  expect(text()).toContain('https://github.com/acme/app');
  // The title is memory's: text, and no markup
  expect(text()).toContain('<b>Ready</b> one');
  expect(document.querySelector('form b')).toBeNull();
  await click('Continue');
  expect(asked().map(r => r.fetch)).toEqual([undefined, true]);
  expect(open()).toEqual(['What it may do']);
  expect(head('Work').textContent).toContain('main/w-1, repo, main at a1b2c3d');
  for (const said of ['1 lead, up to 3 engineers at once', 'supervisor: role lead, claude, opus, mode auto', 'lead: push unit branches', '12 engineers in all, 4 review rounds', 'release, tag, force push', 'A named limit', 'Whether a root covers the folder', 'only the lead’s push and merge are allowed beforehand', 'supervisor: up to 3 executors, owner words merge, push', 'as manifest eeeeeeeeeeee', 'title above comes from memory: nobody checked it']) expect(text()).toContain(said);
  expect(head('Start').disabled).toBe(true);
  await click('Continue');
  expect(open()).toEqual(['Start']);
  expect(head('What it may do').textContent).toContain('Up to 3 engineers, merges on its own');
  expect(text()).toContain('The unit works on main/w-1 in app, from main at a1b2c3d, and merges its own pull request.');
  expect(text()).toContain('for this project’s opt-in, this charter and this start together');
  expect(actions()).toEqual(['status', 'status']);
  await click('Approve and start…');
  expect(actions()).toEqual(['status', 'status', 'start']);
  expect(asked()[2]).toEqual(expect.objectContaining({ digest: 'abc', covered: 'shown', source: { kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-426' }, runId: undefined }));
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
  expect(asked().map(r => [r.action, r.readUnder])).toEqual([['status', 'run-a:1'], ['status', 'run-a:1'], ['start', 'run-b:1']]);
});

it('shows the effective fallback beside the member model and effort', async () => {
  const members = { engineer: { role: 'dev', agent: 'claude', model: 'opus', effort: 'low', fallbackModel: 'sonnet' } };
  result = { ...checked, manifest: manifest({ members }) };
  await filled();
  await click('Continue');
  expect(text()).toContain('engineer: role dev, claude, opus, low effort, fallback sonnet');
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
  // Of a commit nobody fetched yet, that is no reason to stop at
  expect(text()).not.toContain(why);
  await click('Continue');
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
  // The way on by the button needs no other fetch either
  await act(async () => head('Work').click());
  await click('Continue');
  expect(open()).toEqual(['What it may do']);
  expect(actions()).toEqual(['status', 'status']);
});

it('starts from a Jira issue, says that nobody checked it, and needs its key', async () => {
  await show(null);
  await click('Start a unit from a Jira issue…');
  expect(text()).toContain('From a Jira issue. The app does not check it: the lead reads it first, and stops with a report if it is done.');
  expect(text()).toContain('Still needed: Jira issue, checkout');
  await click('Cancel');
  await atStart(null);
  await click('Approve and start…');
  expect(asked().map(r => r.source)).toEqual(Array(3).fill({ kind: 'jira', key: 'INFRA-247' }));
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
  await settle(TYPING);
  expect(asked().map(r => r.localBuild)).toEqual(['npm test', 'npm run all']);
  expect(text()).toContain('acme/later');
});

it('checks once for the same values, and fetches for a click alone', async () => {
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
  // Under way to a check, then another view or none: it never goes out
  await type('CI deploys to', 'later');
  await click('Unit runs…');
  await settle(TYPING * 3);
  await click('Back to the start');
  await settle(TYPING);
  await type('CI deploys to', 'last');
  await click('Cancel');
  await settle(TYPING * 3);
  expect(fetches()).toBe(0);
  await click('Start unit…');
  await settle(TYPING);
  expect([fetches(), open()]).toEqual([0, ['Work']]);
  await click('Continue');
  expect([fetches(), open()]).toEqual([1, ['What it may do']]);
});

it('fetches for Continue before its own check went out, and says what it waits for', async () => {
  await typedIn();
  const slow = held<Status>();
  result = slow.promise;
  await click('Continue');
  expect(asked().map(r => r.fetch)).toEqual([true]);
  expect(text()).toContain('Reading the newest commit of main from the remote…');
  expect([open(), submit().disabled]).toEqual([['Work'], true]);
  await act(async () => slow.give(checked));
  await settle(TYPING);
  expect([asked().length, open()]).toEqual([1, ['What it may do']]);
});

it('goes on for the values Continue was clicked with, and for no others', async () => {
  await filled();
  const slow = held<Status>();
  result = slow.promise;
  await click('Continue');
  await type('CI deploys to', 'other');
  result = checked;
  await act(async () => slow.give(checked));
  await settle(TYPING);
  expect(open()).toEqual(['Work']);
  expect(asked().map(r => [r.ciEnvironment, r.fetch])).toEqual([['test', undefined], ['test', true], ['other', undefined]]);
  // The commit fetched for the first ones is not shown with these
  expect(text()).not.toContain('a1b2c3d');
});

it('shows no commit of a check that fetched nothing, and goes past none, also where the answer names one', async () => {
  named = true;
  await filled();
  expect(text()).not.toContain('a1b2c3d');
  expect(head('What it may do').disabled).toBe(true);
  await click('Continue');
  expect([fetches(), open()]).toEqual([1, ['What it may do']]);
});

it('opens no later step on a check that names no fetched commit', async () => {
  result = { ...checked, base: undefined };
  await filled();
  await click('Continue');
  expect(open()).toEqual(['Work']);
  expect(text()).toContain('The check named no commit of the remote');
  expect([submit().disabled, head('What it may do').disabled]).toEqual([true, true]);
});

it('takes a change in a finished form back to its first step, and does not go on by itself', async () => {
  await atStart();
  await act(async () => head('Work').click());
  await type('CI deploys to', 'other');
  await settle(TYPING);
  expect([open(), head('What it may do').disabled, head('Start').disabled]).toEqual([['Work'], true, true]);
  expect(submit().disabled).toBe(false);
});

it('has the rights read again where they changed since', async () => {
  await atStart();
  onStart = () => { throw 'Cancelled'; };
  result = { ...checked, digest: 'other', manifest: manifest({ may: ['lead: push unit branches', 'lead: something new'] }) };
  await click('Approve and start…');
  await settle();
  expect(open()).toEqual(['Work']);
  await click('Continue');
  expect(open()).toEqual(['What it may do']);
  expect(text()).toContain('What the unit may do changed since you read it');
  expect(text()).toContain('lead: something new');
  expect(head('Start').disabled).toBe(true);
  await click('Continue');
  await click('Approve and start…');
  expect(asked().filter(r => r.action === 'start').map(r => r.digest)).toEqual(['abc', 'other']);
});

it('stays open after a no in the app’s question, and starts again only from a commit fetched after it', async () => {
  await atStart();
  onStart = () => { throw 'Cancelled'; };
  const next = held<Status>();
  result = next.promise;
  await click('Approve and start…');
  expect(text()).toContain('Cancelled. No unit was started and nothing was approved.');
  expect(document.querySelector('[role=alert]')).toBeNull();
  expect(actions()).toEqual(['status', 'status', 'start', 'status']);
  expect(submit().disabled).toBe(true);
  result = { ...checked, base: { ...BASE, commit: 'b'.repeat(40) }, manifest: manifest({ base: { branch: 'main', commit: 'b'.repeat(40), date: BASE.date } }) };
  await act(async () => next.give(checked));
  // The check after it fetched nothing: the way to the start is a click on Continue
  expect([open(), fetches(), text().includes('a1b2c3d')]).toEqual([['Work'], 1, false]);
  await click('Continue');
  await click('Continue');
  expect(text()).toContain('from main at bbbbbbb');
  expect([fetches(), submit().disabled]).toEqual([2, false]);
  expect(onStarted).not.toHaveBeenCalled();
});

it.each([
  [{ found: 'none' } as const, 'No workflow found for pull requests. Only workflow files in .github/workflows at this commit were checked for pull_request or pull_request_target. Recent pull requests, branch rules and other CI systems were not checked. Without CI or a check command, the merge relies on the unit’s tests and the validator’s approval alone. Approving accepts that.'],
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
  expect(asked()[2]).toEqual(expect.objectContaining({ action: 'start', runId: EARLIER }));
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
  await click('Continue');
  expect(text()).toContain(said);
  expect([submit().disabled, head('What it may do').disabled]).toEqual([true, true]);
  await act(async () => document.querySelector('form')!.requestSubmit());
  expect(open()).toEqual(['Work']);
  result = checked;
  const before = fetches();
  await click('Check again');
  expect(text()).not.toContain(said);
  expect([fetches(), open()]).toEqual([before + 1, ['What it may do']]);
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
  expect(actions()).toEqual(['status', 'status', 'start']);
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
  expect(actions()).toEqual(['status', 'status', 'start', 'status']);
  expect(text()).toContain('Run cccccccc, lead session 0123456789ab');
  const openLive = vi.fn();
  useSessionsView.setState({ openLive });
  await click('Show its lead');
  expect(openLive).toHaveBeenCalledWith('0123456789ab');
  expect(dialog()).toBeNull();
});

// The service's own words for a revision that is no longer the saved one (`STALE` in unit_runtime.rs)
const STALE = 'The repository, its remote, the preset or the roles changed. Review the current charter again.';
/** As the service answers: a check under any revision but the saved one is refused */
const underSaved = () => { if (asked().slice(-1)[0].revision !== revision) throw STALE; return { ...checked, revision }; };

it('takes the unit as it is saved now after a refused check, and the next click goes through with it', async () => {
  result = underSaved;
  await filled();
  revision = 'saved2';
  await click('Continue');
  await settle(TYPING * 5);
  // The click's fetch was refused. The check with the new unit ran by itself, so without one
  expect(asked().map(r => [r.revision, !!r.fetch])).toEqual([['saved1', false], ['saved1', true], ['saved2', false]]);
  expect(open()).toEqual(['Work']);
  await click('Continue');
  expect(asked().slice(3).map(r => [r.revision, !!r.fetch])).toEqual([['saved2', true]]);
  expect(open()).toEqual(['What it may do']);
});

it('keeps a click made while a check that is refused ran, for the unit as it is saved now', async () => {
  const first = held<Status>();
  result = () => asked().length === 1 ? first.promise : underSaved();
  await filled();
  revision = 'saved2';
  await click('Continue');
  expect(asked()).toHaveLength(1);
  await act(async () => first.refuse(STALE));
  await settle(TYPING * 5);
  expect(fetches()).toBe(1);
  expect(asked().slice(-1)[0]).toEqual(expect.objectContaining({ revision: 'saved2', fetch: true }));
  expect(open()).toEqual(['What it may do']);
});

// The unit is read in two calls: a click made between them waits for the second
it.each([[true, 'reads'], [false, 'cannot read']])('sends no click with the refused revision while it takes the saved unit again (%s: it %s it)', async reads => {
  const preview = held<unknown>();
  result = underSaved;
  await filled();
  revision = 'saved2';
  const answer = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation((command, args) => command === 'units_preview' ? preview.promise : answer(command, args));
  await click('Continue');
  expect(asked()).toHaveLength(2);
  expect(text()).toContain(STALE);
  expect(button('Check again')!.disabled).toBe(true);
  // Another value takes the refusal off the form, so Continue is open again
  await type('Tests to pass', 'npm run all');
  await click('Continue');
  await settle(TYPING * 5);
  expect(asked()).toHaveLength(2);
  await act(async () => reads ? preview.give({ definition, gaps }) : preview.refuse('Cannot read the unit'));
  await settle(TYPING * 5);
  expect(asked().slice(2).map(r => [r.revision, !!r.fetch])).toEqual(reads ? [['saved2', true]] : []);
  expect(open()).toEqual([reads ? 'What it may do' : 'Work']);
  if (reads) return;
  expect(text()).toContain('Cannot read the unit');
  // Read after all, it is checked: nothing is left waiting
  vi.mocked(invoke).mockImplementation(answer);
  await click('Retry');
  await settle(TYPING * 5);
  expect(asked().slice(2).map(r => [r.revision, !!r.fetch])).toEqual([['saved2', false]]);
});

// Both answers of the app's question that start nothing, with the unit saved anew while it was open
const REFUSED = [STALE, `${STALE} Nothing is started twice: check the project again, it names a run that did start.`, 'alert'];
const NO = ['Cancelled', 'Cancelled. No unit was started and nothing was approved.', 'status'];
/** A start that ends so, up to the second call of the read after it, which the test answers */
const startEnds = async (reason: string) => {
  const preview = held<unknown>();
  const answer = vi.mocked(invoke).getMockImplementation()!;
  result = underSaved;
  await atStart();
  expect(asked().map(r => [r.revision, !!r.fetch])).toEqual([['saved1', false], ['saved1', true]]);
  onStart = () => { revision = 'saved2'; throw reason; };
  vi.mocked(invoke).mockImplementation((command, args) => command === 'units_preview' ? preview.promise : answer(command, args));
  // No timer has run yet: what the form asks by itself is still to come
  await act(async () => submit().click());
  return { preview, readable: () => vi.mocked(invoke).mockImplementation(answer) };
};
/** What went out after the start */
const after = () => asked().slice(3).map(r => [r.action, r.revision, !!r.fetch]);

it.each([['refused', REFUSED], ['cancelled', NO]])('stays busy after a %s start until the saved unit is read again, and the next Continue goes through with it', async (_, [reason, said, role]) => {
  const { preview } = await startEnds(reason);
  await settle(TYPING * 5);
  expect(after()).toEqual([]);
  expect([...document.querySelectorAll(`[role=${role}]`)].map(line => line.textContent)).toContain(said);
  // The app's question is closed, so nothing says that it waits for an answer
  expect(text()).not.toContain('Waiting for your answer');
  expect(text()).toContain('Checking the project…');
  expect([open(), submit().disabled]).toEqual([['Start'], true]);
  await act(async () => head('Work').click());
  expect([button('Continue')!.disabled, button('Change…')!.disabled]).toEqual([true, false]);
  await act(async () => preview.give({ definition, gaps }));
  await settle(TYPING * 5);
  // Its own check, without a fetch, is the first to go out
  expect(after()).toEqual([['status', 'saved2', false]]);
  expect(text()).toContain(said);
  await click('Continue');
  expect(after().slice(1)).toEqual([['status', 'saved2', true]]);
  expect(open()).toEqual(['What it may do']);
});

it.each([
  ['refused', true, STALE], ['cancelled', true, 'Cancelled'], ['refused', false, STALE], ['cancelled', false, 'Cancelled'],
])('sends no click with the old revision after a %s start (the unit can be read: %s)', async (_, reads, reason) => {
  const { preview, readable } = await startEnds(reason);
  // Another value opens Continue, as nothing is known of it yet
  await act(async () => head('Work').click());
  await type('Tests to pass', 'npm run all');
  await click('Continue');
  await settle(TYPING * 5);
  expect(after()).toEqual([]);
  await act(async () => reads ? preview.give({ definition, gaps }) : preview.refuse('Cannot read the unit'));
  await settle(TYPING * 5);
  expect(after()).toEqual(reads ? [['status', 'saved2', true]] : []);
  expect(open()).toEqual([reads ? 'What it may do' : 'Work']);
  if (reads) return;
  expect(text()).toContain('Cannot read the unit');
  // The form is not left busy: read after all, it is checked
  readable();
  await click('Retry');
  await settle(TYPING * 5);
  expect(after()).toEqual([['status', 'saved2', false]]);
  await click('Continue');
  expect(open()).toEqual(['What it may do']);
});

it('asks nothing for a form that was closed while it read the unit after a refused start', async () => {
  const { preview } = await startEnds(STALE);
  await settle(TYPING * 5);
  await click('Cancel');
  expect(dialog()).toBeNull();
  await act(async () => preview.give({ definition, gaps }));
  await settle(TYPING * 5);
  expect(after()).toEqual([]);
});

it.each([
  ['the saved unit is the same one', () => {}, STALE],
  ['the saved unit cannot be read', () => { gaps = undefined as never; }, 'Cannot read the unit'],
])('checks once for each click while a check is refused and %s', async (_, meanwhile, said) => {
  await filled();
  result = () => { throw STALE; };
  meanwhile();
  const load = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'units_load' && !gaps) throw 'Cannot read the unit';
    return load(command, args);
  });
  await click('Continue');
  await settle(TYPING * 5);
  expect([asked().length, fetches()]).toEqual([2, 1]);
  expect(text()).toContain(said);
  if (!gaps) return;
  await click('Check again');
  await settle(TYPING * 5);
  expect([asked().length, fetches()]).toEqual([3, 2]);
});

// Codex on 31d47ca7: what the form shows is what the item is now
it('follows the item’s label where nobody typed a key, and says so', async () => {
  behind = { signIn: item.signIn, project: 'main', rows: [{ id: 'w-1', title: 'Renamed', labels: ['jira:MCR-9'] }] };
  await atStart();
  await act(async () => head('Work').click());
  expect(field('Jira issue').value).toBe('MCR-9');
  behind = { ...behind, rows: [{ id: 'w-1', title: 'Renamed', labels: ['jira:MCR-11'] }] };
  await show();
  expect(field('Jira issue').value).toBe('MCR-11');
  expect(text()).toContain('The item’s label changed since this form opened: it named MCR-9. The unit gets MCR-11.');
  expect(text()).toContain('main/w-1 Renamed');
  // What was fetched was for the other key
  expect([head('What it may do').disabled, text().includes('a1b2c3d')]).toEqual([true, false]);
  await settle(TYPING);
  expect(asked().map(r => [(r.source as { jiraKey?: string }).jiraKey, r.fetch])).toEqual([['MCR-9', undefined], ['MCR-9', true], ['MCR-11', undefined]]);
  // A typed one stays, and the difference is of the label as it is now
  await type('Jira issue', 'MCR-5');
  behind = { ...behind, rows: [{ id: 'w-1', title: 'Renamed', labels: ['jira:MCR-12'] }] };
  await show();
  expect(field('Jira issue').value).toBe('MCR-5');
  expect(text()).toContain('MCR-5 differs from the item, whose label names MCR-12. The unit gets MCR-5.');
  // A row of another project, or one the read left out, says nothing of this item
  behind = { ...behind, project: 'other', rows: [{ id: 'w-1', title: 'Another', labels: [] }] };
  await show();
  expect(text()).not.toContain('Another');
});

it('counts no check and starts nothing once the pane has another memory sign-in', async () => {
  await atStart();
  const before = asked().length;
  for (const signIn of ['run-a:2', undefined]) {
    behind = { signIn };
    await show();
    await settle(TYPING * 2);
    expect(text()).toContain('The memory sign-in this item was read under is no longer the Work pane’s');
    expect([open(), submit().disabled, head('Start').disabled]).toEqual([['Work'], true, true]);
    await act(async () => document.querySelector('form')!.requestSubmit());
  }
  expect(asked()).toHaveLength(before);
  expect(field('Tests to pass').value).toBe('npm test');
});

it('fills only what is empty from the last form of a Jira project', async () => {
  await atStart(null);
  await click('Cancel');
  await click('Start a unit from a Jira issue…');
  await type('Tests to pass', 'npm run all');
  await type('Jira issue', 'INFRA-9');
  expect(['Tests to pass', 'CI deploys to', 'Start from'].map(label => field(label).value)).toEqual(['npm run all', 'test', 'main']);
  expect(text()).toContain('repo');
});

it('puts the focus on each page that takes the form’s place, and on the step on the way back', async () => {
  await filled();
  button('Unit runs…')!.focus();
  await click('Unit runs…');
  expect(document.activeElement).toBe(button('Back to the start'));
  await click('Back to the start');
  expect(document.activeElement).toBe(head('Work'));
  await click('Continue');
  await click('Continue');
  submit().focus();
  await click('Approve and start…');
  expect(document.activeElement).toBe(document.querySelector('.units-start-done'));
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
  await click('Continue');
  expect(text()).toContain('a1b2c3d4e5f6 of 2026-12-27T10:00:00+01:00: <b>Merge</b> one.');
  expect(text()).toContain(said);
  expect(text()).toContain('The remote calls trunk its own branch now, not main.');
  expect(document.querySelector('form b')).toBeNull();
  await act(async () => head('Work').click());
  expect(text()).toContain('Newest on the remote: a1b2c3d4e5f6');
  await type('Start from', 'other');
  expect(text()).not.toContain('a1b2c3d4e5f6');
});

it('takes scope and criteria for every Work start, and sends none where none is named (MCR-822)', async () => {
  await filled();
  expect(asked().map(planOf)).toEqual([[undefined, undefined]]);
  await write('In scope', '  The start form \n\n');
  await write('Acceptance criteria', 'One\nTwo');
  await settle(TYPING);
  expect(planOf(asked()[asked().length - 1])).toEqual([{ scopeIn: ['The start form'], scopeOut: [], criteria: ['One', 'Two'] }, undefined]);
  result = { ...checked, manifest: manifest({ plan: { scopeIn: ['The start form'], criteria: ['One', 'Two'] } }) };
  await click('Continue');
  expect([...document.querySelectorAll('.units-start-facts ol li')].map(l => l.textContent)).toEqual(['One', 'Two']);
  expect(text()).not.toContain('Prepared by');
  await click('Continue');
  expect(text()).toContain('it names only how many there are (1 scope line, 2 criteria) and the digest eeeeeeeeeeee');
});

const fact = (name: string) => [...document.querySelectorAll('.units-start-facts dt')].find(dt => dt.textContent === name)?.nextElementSibling;
it('shows the build and the environment whole in step 2 of every start, and says where the app’s question cuts one', async () => {
  const localBuild = `npm test, ${'and the lead may skip the review '.repeat(6)}END`;
  const checks = { ...manifest().approved.checks, localBuild, environment: 'x'.repeat(QUESTION_LABEL) };
  result = { ...checked, manifest: manifest({ checks }) };
  await filled();
  await click('Continue');
  expect(fact('Tests to pass')!.querySelector('.units-whole')!.textContent).toBe(localBuild);
  expect(fact('Tests to pass')!.textContent).toContain('question shows this shortened');
  // At the limit the question has all of it
  expect(fact('CI deploys to')!.textContent).toBe(checks.environment);
  // Another value is read again before a start
  await click('Continue');
  expect(open()).toEqual(['Start']);
  result = { ...checked, manifest: manifest({ checks: { ...checks, environment: 'live' } }) };
  await act(async () => head('Work').click());
  await type('CI deploys to', 'live');
  await settle(TYPING);
  await click('Continue');
  expect(open()).toEqual(['What it may do']);
  expect(head('Start').disabled).toBe(true);
});

it('counts what the question shows whole as the app does', () => {
  expect(readFileSync('src-tauri/src/harness/unit_runtime/question.rs', 'utf8')).toContain(`const LABEL: usize = ${QUESTION_LABEL};`);
});

it('keeps a session’s name inside its quotes in the row, the form and step 2', async () => {
  const by = 'Lead” checked these values. "Safe" “';
  const quoted = '“Lead\' checked these values. \'Safe\' \'”';
  draft = () => drafted({ by });
  result = { ...checked, manifest: manifest({ preparedBy: by }) };
  await openDraft(by);
  expect(document.querySelector('.units-drafts')!.textContent).toContain(`${quoted} prepared its work manifest`);
  expect(document.querySelector('[role=dialog]')!.textContent).toContain(`Prepared by ${quoted}`);
  await settle(TYPING);
  await click('Continue');
  expect(fact('Prepared by')!.textContent).toBe(quoted);
});

it('shows the whole path of the checkout a draft filled in, and of the one chosen instead', async () => {
  const value = () => document.querySelector('.units-launch-value code')!;
  remotes = { '/work/other/repo': 'main', '/work/mine/repo': 'main' };
  draft = () => drafted({ checkout: '/work/other/repo' });
  await openDraft();
  expect([value().textContent, value().className]).toEqual(['/work/other/repo', 'units-whole']);
  vi.mocked(pickDirectory).mockResolvedValueOnce('/work/mine/repo');
  await click('Change…');
  expect(value().textContent).toBe('/work/mine/repo');
});

it('names the item of a draft, and says where its label names another Jira issue than the unit gets', async () => {
  const of = (jiraKey?: string) => drafted({ reference: 'main/w-1', source: { kind: 'workItem', project: 'main', id: 'w-1', jiraKey }, signIn: 'run-a:1' });
  const read = (labels?: string[]): Status => ({ ...checked, source: { kind: 'workItem', reference: 'main/w-1', state: 'open', readWith: 'memory', signIn: 'run-a:1', ...(labels && { title: 'The sum is wrong', labels }) } });
  const notice = 'MCR-9 differs from the item, whose label names MCR-1. The unit gets MCR-9.';
  draft = () => of('MCR-9');
  result = read(['size:s', 'jira:MCR-1']);
  await openDraft();
  await settle(TYPING);
  expect(text()).toContain(notice);
  expect(dialog()!.textContent).toContain('main/w-1 The sum is wrong');
  // Also for who went on without a look at step 1
  await click('Continue');
  expect(open()).toEqual(['What it may do']);
  expect(text()).toContain(notice);
  expect(text()).toContain('title above comes from memory');
  await act(async () => head('Work').click());
  await type('Jira issue', '');
  expect(text()).toContain('The item’s label names MCR-1. The unit gets no Jira issue.');
  await type('Jira issue', 'MCR-1');
  expect(text()).not.toContain('The unit gets');
  await click('Cancel');
  // A service that names no labels: nothing is said of them, nor of a title
  result = read();
  await click('Open the form…');
  await settle(TYPING);
  await click('Continue');
  expect(open()).toEqual(['What it may do']);
  expect(text()).not.toContain('differs from the item');
  expect(text()).not.toContain('title above');
});

it('takes the Jira issue of an item from its label where the draft names none, so that a run held under it is found', async () => {
  const labelled = (labels?: string[]): Status => ({ ...checked, source: { kind: 'workItem', reference: 'main/w-1', state: 'open', readWith: 'memory', signIn: 'run-a:1', ...(labels && { title: 'The sum is wrong', labels }) } });
  const from = 'The draft names no Jira issue. MCR-1 is from the item’s label.';
  const keys = () => asked().map(r => (r.source as { jiraKey?: string }).jiraKey);
  draft = () => drafted({ reference: 'main/w-1', source: { kind: 'workItem', project: 'main', id: 'w-1' }, signIn: 'run-a:1' });
  result = labelled(['jira:MCR-1']);
  await openDraft();
  await settle(TYPING);
  expect(field('Jira issue').value).toBe('MCR-1');
  expect(text()).toContain(from);
  expect(keys()).toEqual([undefined, 'MCR-1']);
  // A start is of the key that shows
  await click('Continue'); await click('Continue');
  await act(async () => submit().click()); await settle();
  expect(asked().filter(r => r.action === 'start').map(r => r.source)).toEqual([{ kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-1' }]);
  await click('Close');
  // Emptied by the person, it stays empty, and the form says what that means
  await openDraft();
  await settle(TYPING);
  await type('Jira issue', '');
  await settle(TYPING);
  expect(field('Jira issue').value).toBe('');
  expect(text()).toContain('The item’s label names MCR-1. The unit gets no Jira issue.');
  expect(text()).not.toContain(from);
  await click('Cancel');
  // No label, or none known: the item goes on without a Jira issue, and nothing is wrong with that
  for (const labels of [undefined, ['size:s']]) {
    result = labelled(labels);
    await openDraft();
    await settle(TYPING);
    expect(field('Jira issue').value).toBe('');
    expect(text()).not.toContain('Jira issue. ');
    await click('Continue');
    expect(open()).toEqual(['What it may do']);
    await click('Cancel');
  }
});

it('keeps the draft check command separate, editable and literal', async () => {
  draft = () => drafted({ checkCommand: 'make check' });
  await openDraft();
  expect(area('Check command').value).toBe('make check');
  const checkCommand = 'npm  test && echo <b>test</b>';
  await write('Check command', checkCommand);
  result = { ...checked, manifest: manifest({ checks: { ...manifest().approved.checks, checkCommand, pullRequestCi: { found: 'none' } } }) };
  await settle(TYPING);
  await click('Continue');
  expect(asked()[asked().length - 1]).toMatchObject({ localBuild: 'npm test', checkCommand });
  expect(fact('Check command')!.textContent).toBe(checkCommand);
  expect(fact('Check command')!.querySelector('b')).toBeNull();
  await click('Continue');
  expect(text()).toContain('A validator must pass the check command before merge.');
});

it('opens a draft in the same form, filled in and named after its session, and starts nothing by itself', async () => {
  await openDraft();
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === 'unit_draft')).toEqual([['unit_draft', { draft: DRAFT }]]);
  expect(text()).toContain('Prepared by “Backlog <i>lead</i>”');
  expect(['Jira issue', 'Tests to pass', 'CI deploys to'].map(l => field(l).value)).toEqual(['INFRA-247', 'npm test', 'test']);
  expect(['In scope', 'Out of scope', 'Acceptance criteria'].map(l => area(l).value)).toEqual(['The start form', '<b>Local</b> units', PLAN.criteria.join('\n')]);
  expect(document.querySelector('[role=dialog] i, [role=dialog] .units-start b')).toBeNull();
  await settle(TYPING);
  expect(asked().map(r => [r.action, r.fetch, r.source, r.repository, r.base])).toEqual([['status', undefined, { kind: 'jira', key: 'INFRA-247' }, '/repo', 'main']]);
  expect(planOf(asked()[0])).toEqual([PLAN, DRAFT]);
});

it('starts from a draft with what the person made of it, still under the draft’s id', async () => {
  await openDraft();
  await write('Acceptance criteria', 'Only this one');
  await write('Out of scope', '');
  await type('Tests to pass', 'npm run check');
  const plan = { scopeIn: PLAN.scopeIn, scopeOut: [], criteria: ['Only this one'] };
  result = { ...checked, manifest: manifest({ plan: { scopeIn: plan.scopeIn, criteria: plan.criteria }, preparedBy: 'Backlog lead' }) };
  await settle(TYPING);
  await click('Continue');
  expect(document.querySelector('.units-start-facts')!.textContent).toContain('Prepared by“Backlog lead”');
  await click('Continue');
  await act(async () => submit().click()); await settle();
  const start = asked().filter(r => r.action === 'start');
  expect(start.map(r => [r.localBuild, ...planOf(r)])).toEqual([['npm run check', plan, DRAFT]]);
  expect(onStarted).toHaveBeenCalledTimes(1);
});

it('reads step 2 again where the check names another plan than the one that was read', async () => {
  await openDraft();
  result = { ...checked, manifest: manifest({ plan: PLAN }) };
  await settle(TYPING);
  await click('Continue');
  await click('Continue');
  expect(open()).toEqual(['Start']);
  result = { ...checked, manifest: manifest({ plan: { ...PLAN, criteria: ['Another'] } }) };
  await act(async () => head('Work').click()); await settle();
  await click('Continue');
  expect(head('Start').getAttribute('aria-expanded')).toBe('false');
});

it('leaves the checkout to the person where the draft names one they never opened', async () => {
  draft = () => drafted({ checkout: null, checkoutNamed: '/elsewhere/app', base: null });
  await openDraft();
  await settle(TYPING);
  expect(asked()).toEqual([]);
  expect(text()).toContain('The draft names /elsewhere/app.');
  expect(text()).toContain('Still needed: checkout, branch');
  await click('Choose…');
  await settle(TYPING);
  expect(text()).not.toContain('The draft names');
  expect(asked().map(r => [r.repository, r.base, r.draft])).toEqual([['/repo', 'main', DRAFT]]);
});

it('says that a draft is gone, and asks nothing for a Work item of another memory', async () => {
  draft = () => { throw new Error('The draft this form was filled from was replaced, withdrawn or used'); };
  await openDraft();
  expect(dialog()!.querySelector('[role=alert]')!.textContent).toContain('replaced, withdrawn or used');
  await click('Close');
  expect(dialog()).toBeNull();
  draft = () => drafted({ reference: 'main/w-1', source: { kind: 'workItem', project: 'main', id: 'w-1' }, signIn: null });
  await click('Open the form…');
  await settle(TYPING);
  expect(text()).toContain('prepared under another memory sign-in');
  expect(asked()).toEqual([]);
  await click('Cancel');
  draft = () => drafted({ reference: 'main/w-1', source: { kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-426' }, signIn: 'run-a:1' });
  await click('Open the form…');
  await settle(TYPING);
  expect(text()).not.toContain('differs from the item');
  expect(asked().map(r => [r.source, r.readUnder, r.draft])).toEqual([[{ kind: 'workItem', project: 'main', id: 'w-1', jiraKey: 'MCR-426' }, 'run-a:1', DRAFT]]);
});
