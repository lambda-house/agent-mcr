// @vitest-environment happy-dom
import { act, StrictMode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import FeaturesSettings, { FeatureGate } from './FeaturesSettings';
import { featureOn, featuresApi, holdStableUntilAsked, keepEarlierInstall, useFeatures, type FeaturesStatus } from '../utils/features';
import { withoutMedia } from './UpdateHistory';

vi.mock('@tauri-apps/api/core', async importOriginal => ({ ...await importOriginal<object>(), invoke: vi.fn() }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const status = (over: Partial<FeaturesStatus> = {}): FeaturesStatus => ({
  preset: 'stable', chosen: true,
  features: [
    { id: 'supervision', channel: 'beta', label: 'Roles and supervision', summary: 'Roles.', on: false, inUse: false, own: null },
    { id: 'slack', channel: 'alpha', label: 'Slack', summary: 'Slack.', on: true, inUse: true, own: null },
    { id: 'memory', channel: 'alpha', label: 'Memory for agents', summary: 'Memory.', on: true, inUse: false, own: true },
  ],
  ...over,
});

let host: HTMLDivElement; let root: Root;
beforeEach(() => {
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  vi.mocked(invoke).mockReset();
});
afterEach(() => { act(() => root.unmount()); host.remove(); useFeatures.setState({ status: null }); });

const show = async (node: React.ReactNode) => { await act(async () => root.render(node)); await act(async () => {}); };
const toggle = (label: string) => host.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;

it('shows the preset and each feature with its switch; one in use cannot be switched off here', async () => {
  vi.mocked(invoke).mockResolvedValue(status());
  await show(<FeaturesSettings/>);
  expect(host.querySelector<HTMLInputElement>('input[value="stable"]')!.checked).toBe(true);
  expect(toggle('Roles and supervision').checked).toBe(false);
  expect(toggle('Slack').disabled).toBe(true);
  expect(host.textContent).toContain('In use: turn it off in its own settings first.');
  expect(host.textContent).toContain('On by your choice.');
  expect(host.textContent).toContain('Follow the preset');
});

it('sends a preset and a switch to the backend, and keeps its answer', async () => {
  vi.mocked(invoke).mockResolvedValue(status());
  await show(<FeaturesSettings/>);
  vi.mocked(invoke).mockResolvedValue(status({ preset: 'beta' }));
  await act(async () => host.querySelector<HTMLInputElement>('input[value="beta"]')!.click());
  expect(invoke).toHaveBeenCalledWith('features_set', { change: { preset: 'beta' } });
  expect(useFeatures.getState().status!.preset).toBe('beta');
  await act(async () => toggle('Roles and supervision').click());
  expect(invoke).toHaveBeenCalledWith('features_set', { change: { id: 'supervision', on: true } });
});

it('shows a surface whose feature is off as a note with Turn it on, and nothing before the answer', async () => {
  vi.mocked(invoke).mockReturnValue(new Promise(() => {}));
  await show(<FeatureGate id="memory"><p>memory settings</p></FeatureGate>);
  expect(host.textContent).toBe('');
  act(() => useFeatures.setState({ status: status({ features: [{ id: 'memory', channel: 'alpha', label: 'Memory for agents', summary: 'Memory.', on: false, inUse: false, own: null }] }) }));
  expect(host.textContent).toContain('Memory for agents');
  expect(host.textContent).toContain('is off');
  expect(host.textContent).not.toContain('memory settings');
  act(() => useFeatures.setState({ status: status() }));
  expect(host.textContent).toBe('memory settings');
});

it('counts a stable or unknown feature as on, and before an answer what an earlier install had', () => {
  expect(featureOn(status(), 'plan-first')).toBe(true);
  expect(featureOn(null, 'supervision')).toBe(true);
  expect(featureOn(null, 'memory')).toBe(false);
});

it('writes down an earlier install once, in one write: Beta, with delivering leads', async () => {
  vi.mocked(invoke).mockResolvedValue(status({ preset: 'beta' }));
  expect(await keepEarlierInstall(status({ chosen: false }), 'shown')).toBeNull();
  expect(await keepEarlierInstall(status(), 'done')).toBeNull();
  // A new install of this build that left its card unanswered is no earlier install
  expect(await keepEarlierInstall(status({ chosen: false, pending: true }), 'done')).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
  await keepEarlierInstall(status({ chosen: false }), 'done');
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith('features_set', { change: { preset: 'beta', id: 'delivering-lead', on: true, onlyIfUnset: true } });
});

it('holds Stable for a new install from its background answer until the card asks', async () => {
  vi.mocked(invoke).mockResolvedValue(status({ chosen: false, pending: true }));
  await holdStableUntilAsked(status({ chosen: false }));
  expect(invoke).toHaveBeenCalledWith('features_set', { change: { preset: 'stable', pending: true, onlyIfUnset: true } });
  vi.mocked(invoke).mockClear();
  await holdStableUntilAsked(status());
  await holdStableUntilAsked(status({ chosen: false, pending: true }));
  expect(invoke).not.toHaveBeenCalled();
});

it('says previews.json turns supervision off instead of offering a switch that does nothing', async () => {
  vi.mocked(invoke).mockResolvedValue(status({ previewsSupervisionOff: true }));
  await show(<FeatureGate id="supervision"><p>roles</p></FeatureGate>);
  expect(host.textContent).toContain('previews.json');
  expect(host.querySelector('button')).toBeNull();
  await show(<FeaturesSettings/>);
  expect(toggle('Roles and supervision').disabled).toBe(true);
});

it('keeps pictures out of the update history', () => {
  const html = withoutMedia('<p>a <img src="//example.com/x.png"> b</p><picture><source srcset="//e/x"></picture>');
  expect(html).toBe('<p>a  b</p>');
});

it('drops a read that started before a newer write answered', async () => {
  let answer!: (s: FeaturesStatus) => void;
  vi.mocked(invoke).mockImplementationOnce(() => new Promise(res => { answer = res as (s: FeaturesStatus) => void; }));
  const reading = useFeatures.getState().refresh();
  vi.mocked(invoke).mockResolvedValueOnce(status({ preset: 'beta' }));
  await featuresApi.set({ preset: 'beta' });
  answer(status({ preset: 'stable', chosen: false }));
  await reading;
  expect(useFeatures.getState().status!.preset).toBe('beta');
});

it('sends writes one at a time and keeps the answer of the last', async () => {
  const answers: ((s: FeaturesStatus) => void)[] = [];
  vi.mocked(invoke).mockImplementation(() => new Promise(res => { answers.push(res as (s: FeaturesStatus) => void); }));
  const first = featuresApi.set({ preset: 'stable' });
  const second = featuresApi.set({ preset: 'alpha' });
  await Promise.resolve(); await Promise.resolve();
  expect(answers.length).toBe(1);
  answers[0](status({ preset: 'stable' }));
  await first;
  await vi.waitFor(() => expect(answers.length).toBe(2));
  answers[1](status({ preset: 'alpha' }));
  await second;
  expect(useFeatures.getState().status!.preset).toBe('alpha');
});

const reads = () => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'features_status').length;

it('reads once more on each later showing of the tab, also under StrictMode', async () => {
  vi.mocked(invoke).mockResolvedValue(status());
  await act(async () => root.render(<FeaturesSettings/>));
  vi.mocked(invoke).mockClear();
  await act(async () => root.render(<></>));
  await act(async () => root.render(<StrictMode><FeaturesSettings/></StrictMode>));
  expect(reads()).toBe(1);
});

it('reads the features again when its window is looked at, opened straight to Features', async () => {
  vi.mocked(invoke).mockResolvedValue(status());
  await act(async () => root.render(<FeaturesSettings/>));
  vi.mocked(invoke).mockClear();
  vi.mocked(invoke).mockResolvedValue(status({ preset: 'beta' }));
  await act(async () => { window.dispatchEvent(new Event('focus')); await Promise.resolve(); });
  // One read per focus: one watch in the window
  expect(reads()).toBe(1);
  expect(useFeatures.getState().status!.preset).toBe('beta');
});

it('requires backend support for Agent Units and lets the operator switch it on separately', async () => {
  expect(featureOn(null, 'work-units')).toBe(false);
  expect(featureOn(status(), 'work-units')).toBe(false);
  vi.mocked(invoke).mockResolvedValue(status({ features: [
    { id: 'work-units', channel: 'alpha', label: 'Agent Units', summary: 'Preview.', on: false, inUse: false, own: null },
  ] }));
  await show(<FeaturesSettings/>);
  expect(toggle('Agent Units').checked).toBe(false);
  await act(async () => toggle('Agent Units').click());
  expect(invoke).toHaveBeenCalledWith('features_set', { change: { id: 'work-units', on: true } });
});

it('takes runtime plugins for off until the backend says they are on', () => {
  expect(featureOn(null, 'runtime-plugins')).toBe(false);
  expect(featureOn(status(), 'runtime-plugins')).toBe(false);
});
