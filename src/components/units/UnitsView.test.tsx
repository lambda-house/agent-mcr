// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { useFeatures } from '../../utils/features';
import UnitsView from './UnitsView';
import { definition, shipped } from './fixture';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('../../utils/tauri', () => ({ pickDirectory: async () => '/repo' }));
let root: Root;
let host: HTMLDivElement;
const toggle = (on: boolean) => useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [
  { id: 'work-units', label: 'Agent Units', summary: '', channel: 'alpha', on, own: on, inUse: false },
] } });
const button = (label: string) => [...host.querySelectorAll('button')].find(b => b.textContent === label);
const click = (label: string) => act(async () => button(label)!.click());
const type = (label: string, value: string) => act(async () => {
  const field = [...host.querySelectorAll('label')].find(l => l.textContent === label)!.querySelector('input')!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field, value);
  field.dispatchEvent(new Event('input', { bubbles: true }));
});
const status = { revision: 'r', digest: 'abc', charter: 'stable', optedIn: false, approved: false, blockers: [] as string[], limitations: ['Local only'], runs: [] as { confirmed: boolean; runId: string; digest: string; issue: string; member: string; session: string; head: string | null }[] };
let runtime: boolean;
let result: typeof status;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  runtime = false; result = status;
  vi.mocked(invoke).mockReset().mockImplementation(async command => {
    switch (command) {
      case 'features_status': return useFeatures.getState().status;
      case 'units_load': return { shipped, yaml: shipped, revision: 'r', runtime };
      case 'units_preview': return { definition, gaps: [], digest: 'draft-id', skills: 'snapshot', blockers: ['Not opted in'] };
      case 'units_export': return true;
      case 'unit_runtime': return result;
      default: throw new Error(command);
    }
  });
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); useFeatures.setState({ status: null }); });

it('sends no Units commands while disabled and exports the checked text through Rust', async () => {
  toggle(false);
  await act(async () => root.render(<UnitsView/>));
  expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd.startsWith('units_'))).toEqual([]);
  await act(async () => toggle(true));
  expect(invoke).toHaveBeenCalledWith('units_preview', { text: shipped });
  expect(host.textContent).toContain('draft-id');
  expect(host.textContent).toContain('snapshot');
  expect(button('Check project')).toBeUndefined();
  await click('Export…');
  expect(invoke).toHaveBeenCalledWith('units_export', { text: shipped });
  await act(async () => toggle(false));
  expect(host.textContent).toBe('');
});

it('requires runtime opt-in, approval and no blockers, and drops stale project answers', async () => {
  runtime = true; toggle(true);
  await act(async () => root.render(<UnitsView/>));
  await click('Choose repository…');
  await click('Work project');
  await type('Work project', 'demo'); await type('Base branch', 'main');
  await type('Local build', 'build'); await type('CI environment', 'test');
  await click('Check project');
  expect(button('Review and approve charter…')).toBeUndefined();
  result = { ...status, optedIn: true };
  await click('Opt in…');
  expect(button('Start supervisor…')).toBeUndefined();
  result = { ...result, approved: true, blockers: ['Missing role'] };
  await click('Review and approve charter…');
  expect(button('Start supervisor…')).toBeUndefined();
  result = { ...result, blockers: [] };
  await click('Check project');
  const lead = { confirmed: true, runId: 'old', digest: 'before', issue: 'w-2', member: 'supervisor', session: 'previous', head: null };
  result = { ...result, runs: [lead] };
  await click('Check project');
  expect(host.textContent).toContain('Earlier charter');
  expect(button('Start engineer…')).toBeUndefined();
  await click('Replace ended lead…');
  expect(invoke).toHaveBeenLastCalledWith('unit_runtime', { request: expect.objectContaining({
    action: 'replaceLead', runId: 'old', target: 'previous', digest: 'abc',
  }) });
  const validator = { ...lead, member: 'validator', session: 'review', head: 'a'.repeat(40) };
  result = { ...result, runs: [lead, { ...lead, session: 'new', digest: status.charter }, validator] };
  await click('Check project');
  await click('Replace ended validator without verdict…');
  expect(invoke).toHaveBeenLastCalledWith('unit_runtime', { request: expect.objectContaining({
    action: 'replaceValidator', runId: 'old', target: 'review', head: validator.head,
  }) });
  result = { ...result, runs: [{ ...lead, confirmed: false, digest: status.charter }] };
  await click('Check project');
  expect(button('Start engineer…')).toBeUndefined();
  await click('Close missing launch…');
  expect(invoke).toHaveBeenLastCalledWith('unit_runtime', { request: expect.objectContaining({
    action: 'closeMissing', runId: 'old', target: 'previous',
  }) });
  await click('Check unconfirmed launch…');
  expect(invoke).toHaveBeenLastCalledWith('unit_runtime', { request: expect.objectContaining({
    action: 'reconcile', runId: 'old', target: 'previous',
  }) });
  result = { ...result, runs: [{ ...lead, digest: status.charter }] };
  await click('Check project');
  expect(button('Start engineer…')).toBeDefined();
  await type('Backlog issue', 'w-1');
  await click('Start supervisor…');
  expect(invoke).toHaveBeenLastCalledWith('unit_runtime', { request: expect.objectContaining({
    action: 'start', issue: 'w-1', revision: 'r', digest: 'abc', repository: '/repo',
  }) });
  await type('Base branch', 'other');
  expect(button('Start supervisor…')).toBeUndefined();
  result = { ...result, revision: 'newer' };
  await click('Check project');
  expect(host.textContent).toContain('saved preset changed');
  result = status;
  await click('Revoke opt-in…');
  expect(invoke).toHaveBeenLastCalledWith('unit_runtime', { request: expect.objectContaining({
    action: 'revoke', digest: undefined,
  }) });
  expect(host.textContent).toContain('Project opt-in revoked.');
  expect(button('Start supervisor…')).toBeUndefined();
});

it('shows what a run recorded: the pull request, each verdict with its findings, and the merge', async () => {
  runtime = true; toggle(true);
  await act(async () => root.render(<UnitsView/>));
  await click('Choose repository…');
  await click('Work project');
  await type('Work project', 'demo'); await type('Base branch', 'main');
  await type('Local build', 'build'); await type('CI environment', 'test');
  const lead = { confirmed: true, runId: 'abcdef0123456789', digest: status.charter, issue: 'w-2', member: 'supervisor', session: 'lead', head: null };
  const delivery = { runId: lead.runId, pullRequest: 7, head: 'b'.repeat(40), ready: [], checked: null as string | null, merged: null as string | null,
    rounds: [{ round: 1, validator: 'v1', head: 'a'.repeat(40), verdict: 'request-changes', resolved: [],
      findings: [{ id: '1.1', severity: 'P1', title: '<b>Loses data</b>', where: 'src/a.rs:3' }, { id: '1.2', severity: 'P3', title: 'Slow list', where: 'src/b.rs' }] },
    { round: 2, validator: 'v2', head: 'b'.repeat(40), verdict: 'approve', resolved: ['1.1'], findings: [] }],
    open: { '1.2': 'P3' }, followUps: { '1.2': 'jira:MCR-2' } };
  Object.assign(result = { ...status, optedIn: true, approved: true, runs: [lead] }, { delivery: [{ ...delivery, runId: 'other', pullRequest: null, rounds: [] }, delivery] });
  await click('Check project');
  const shown = host.querySelectorAll('.units-delivery');
  expect(shown).toHaveLength(1);
  const text = shown[0].textContent!;
  expect(text).toContain('Run abcdef01 · Pull request #7 · as the members recorded it');
  expect(text).toContain('Round 1 · request-changes · aaaaaaaaaaaa · validator v1');
  // A validator's words are text, never markup
  expect(text).toContain('1.1 · P1 · <b>Loses data</b> · src/a.rs:3');
  expect(shown[0].querySelector('b')).toBeNull();
  expect(text).toContain('Round 2 · approve');
  expect(text).toContain('Resolved: 1.1');
  expect(text).toContain('Open: 1.2 (P3, filed as jira:MCR-2)');
  Object.assign(result = { ...result }, { delivery: [{ ...delivery, checked: 'b'.repeat(40) }] });
  await click('Check project');
  expect(host.textContent).toContain('Merge allowed for bbbbbbbbbbbb');
  Object.assign(result = { ...result }, { delivery: [{ ...delivery, checked: 'b'.repeat(40), merged: 'c'.repeat(40) }] });
  await click('Check project');
  expect(host.textContent).toContain('Merged as cccccccccccc');
});

it('keeps launches unavailable across revocation, failed recovery and verified restore', async () => {
  runtime = true; toggle(true);
  await act(async () => root.render(<UnitsView/>));
  await click('Choose repository…');
  await click('Work project');
  await type('Work project', 'demo'); await type('Base branch', 'main');
  await type('Local build', 'build'); await type('CI environment', 'test');
  vi.mocked(invoke).mockRejectedValueOnce('Units history damaged');
  await click('Check project');
  vi.mocked(invoke).mockResolvedValueOnce({ revision: 'r', recovery: { digest: 'receipt', backup: 'unit-test.backup' } });
  await click('Revoke opt-in…');
  expect(host.textContent).toContain('unit-test.backup');
  expect(button('Opt in…')).toBeUndefined();
  vi.mocked(invoke).mockRejectedValueOnce('Wrong backup');
  await click('Restore verified history…');
  expect(host.textContent).toContain('Wrong backup');
  expect(button('Start supervisor…')).toBeUndefined();
  vi.mocked(invoke).mockResolvedValueOnce({ revision: 'r', restored: true });
  await click('Restore verified history…');
  expect(invoke).toHaveBeenLastCalledWith('unit_runtime', { request: expect.objectContaining({
    action: 'recover', digest: 'receipt', project: 'demo',
  }) });
  expect(host.textContent).toContain('History restored');
  expect(button('Review and approve charter…')).toBeUndefined();
  await click('Check project');
  expect(button('Opt in…')).toBeDefined();
});

it('defaults to a local repository and discards approval when changing mode', async () => {
  runtime = true; toggle(true);
  await act(async () => root.render(<UnitsView/>));
  expect(host.querySelector('[aria-pressed=true]')?.textContent).toBe('Local');
  expect(host.querySelector('.units-project')?.textContent).not.toContain('CI environment');
  await click('Choose repository…');
  result = { ...status, optedIn: true, approved: true };
  await click('Check project');
  await type('Local task', 'Fix addition');
  result = { ...result, ...{ delivery: [{
    runId: 'local-run', pullRequest: null, rounds: [], open: {},
    ready: [{ branch: 'unit-engineer', head: 'a'.repeat(40) }],
  }] } };
  await click('Start supervisor…');
  expect(invoke).toHaveBeenLastCalledWith('unit_runtime', { request: expect.objectContaining({
    action: 'start', local: true, issue: 'Fix addition', project: '', repository: '/repo', base: 'main',
  }) });
  expect(host.querySelector('.units-delivery')?.textContent).toContain('unit-engineer');
  await click('Work project');
  expect(button('Start supervisor…')).toBeUndefined();
  expect(host.querySelector('.units-project')?.textContent).toContain('CI environment');
});
