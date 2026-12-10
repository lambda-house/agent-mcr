// @vitest-environment happy-dom
// A file of its own: a window in which nothing has read the features yet, so the watch starts here (MCR-415)
import { act, StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import FeaturesSettings from './FeaturesSettings';
import { useFeatures } from '../utils/features';

vi.mock('@tauri-apps/api/core', async importOriginal => ({ ...await importOriginal<object>(), invoke: vi.fn() }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

it('reads the features once in a window that has not read them yet, also under StrictMode, and once per focus', async () => {
  vi.mocked(invoke).mockResolvedValue({ preset: 'stable', chosen: true, features: [] });
  const reads = () => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'features_status').length;
  const host = document.createElement('div'); document.body.append(host);
  const root = createRoot(host);
  await act(async () => root.render(<StrictMode><FeaturesSettings/></StrictMode>));
  expect(reads()).toBe(1);
  vi.mocked(invoke).mockClear();
  vi.mocked(invoke).mockResolvedValue({ preset: 'beta', chosen: true, features: [] });
  await act(async () => { window.dispatchEvent(new Event('focus')); await Promise.resolve(); });
  expect(reads()).toBe(1);
  expect(useFeatures.getState().status!.preset).toBe('beta');
  await act(async () => root.unmount()); host.remove();
});
