// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { useFeatures } from '../../utils/features';
import UnitsView from './UnitsView';
import { definition, shipped } from './fixture';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
let root: Root;
let host: HTMLDivElement;
const toggle = (on: boolean) => useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [
  { id: 'work-units', label: 'Agent Units', summary: '', channel: 'alpha', on, own: on, inUse: false },
] } });
const button = (label: string) => [...host.querySelectorAll('button')].find(b => b.textContent === label);
const click = (label: string) => act(async () => button(label)!.click());

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  vi.mocked(invoke).mockReset().mockImplementation(async command => {
    switch (command) {
      case 'features_status': return useFeatures.getState().status;
      case 'units_load': return { shipped, yaml: shipped, revision: 'r', runtime: true };
      case 'units_preview': return { definition, gaps: [], digest: 'draft-id', skills: 'snapshot', blockers: ['Not opted in'] };
      case 'units_export': return true;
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

it('configures the saved unit and never asks the runtime: Live starts it and holds its runs', async () => {
  toggle(true);
  await act(async () => root.render(<UnitsView/>));
  expect(host.textContent).toContain('Start a saved unit from Live → +. Saved revision r.');
  // No repository, task, approval, run history or session control stands in the editor
  for (const label of ['Choose repository…', 'Check project', 'Opt in…', 'Review charter…', 'Start unit…', 'Unit runs…', 'Revoke opt-in…', 'Local', 'Work project']) expect(button(label)).toBeUndefined();
  expect(host.querySelector('.units-launch, .units-runs, .units-delivery, .units-recovery')).toBeNull();
  expect(host.querySelector('input')).toBeNull();
  // Every tab and every button of the editor that changes nothing outside it
  for (const tab of host.querySelectorAll<HTMLElement>('[role=tab]')) await act(async () => tab.click());
  await click('Export…');
  const sent = vi.mocked(invoke).mock.calls.map(([command]) => command);
  expect(sent.filter(command => command === 'unit_runtime' || command === 'unit_context')).toEqual([]);
  expect(new Set(sent.filter(command => command.startsWith('unit')))).toEqual(new Set(['units_load', 'units_preview', 'units_export']));
});
