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
const status = { revision: 'r', digest: 'abc', optedIn: false, approved: false, blockers: [] as string[], limitations: ['Local only'], runs: [] as { runId: string; digest: string; issue: string; member: string; session: string; head: null }[] };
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
  const lead = { runId: 'old', digest: 'before', issue: 'w-2', member: 'supervisor', session: 'previous', head: null };
  result = { ...result, runs: [lead] };
  await click('Check project');
  expect(host.textContent).toContain('Earlier charter');
  expect(button('Start engineer…')).toBeUndefined();
  result = { ...result, runs: [{ ...lead, digest: status.digest }] };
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
  expect(button('Start supervisor…')).toBeUndefined();
});
