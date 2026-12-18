// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { incident, startIncidentLog, useIncidentState } from './incidents';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
let stop: () => void;
beforeEach(() => {
  vi.mocked(invoke).mockReset().mockResolvedValue(undefined);
  stop = startIncidentLog();
});
afterEach(() => stop());

it('shows a service failure unchanged and counts repeats without sending free text', async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement('div');
  const root = createRoot(host);
  const failure = 'service unavailable: curl --token=secret /private/command';
  function Example() {
    const [error, show] = useIncidentState('live.list.service', '', 'c0ffee123456');
    return <button onClick={() => { for (let i=0; i<100; i++) show(failure); }}>{error}</button>;
  }
  await act(async () => root.render(<Example/>));
  await act(async () => host.querySelector('button')!.click());
  expect(host.textContent).toBe(failure);
  expect(vi.mocked(invoke).mock.calls).toEqual([['record_incidents', {
    events: [{ site: 'live.list.service', session: 'c0ffee123456', count: 100 }],
  }]]);
  act(() => root.unmount());
});

it('catches page errors and rejections, even if logging fails', async () => {
  vi.mocked(invoke).mockRejectedValue(new Error('disk full'));
  window.dispatchEvent(new ErrorEvent('error', { message: 'secret' }));
  window.dispatchEvent(new Event('unhandledrejection'));
  incident('secret', true);
  incident('terminal.input.failed', 'secret', '/Users/private');
  await new Promise(resolve => setTimeout(resolve, 0));
  expect(vi.mocked(invoke).mock.calls).toEqual([['record_incidents', { events: [
    { site: 'page.window.uncaught', count: 1 },
    { site: 'page.promise.rejected', count: 1 },
    { site: 'terminal.input.failed', count: 1 },
  ] }]]);
});

it('passes History failures to the UI unchanged and records only the category', async () => {
  const { journalHost } = await import('../journal');
  const error = new Error('index unreadable at /private/transcript');
  vi.mocked(invoke).mockRejectedValueOnce(error);
  await expect(journalHost.journalSince!('')).rejects.toBe(error);
  expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === 'record_incidents')).toEqual([
    ['record_incidents', { events: [{ site: 'history.request.failed', count: 1 }] }],
  ]);
});

it('records each failed History host operation exactly once', async () => {
  const { journalHost } = await import('../journal');
  // Exercise the IPC boundary with a rejecting mock, including optional analysis.
  for (const [name, call] of Object.entries({ ...journalHost, ...journalHost.analysis })) {
    if (typeof call !== 'function') continue;
    const failure = new Error(name);
    vi.mocked(invoke).mockClear().mockRejectedValueOnce(failure);
    await expect(Reflect.apply(call, undefined, [])).rejects.toBe(failure);
    expect(vi.mocked(invoke).mock.calls.filter(([op]) => op === 'record_incidents'), name).toEqual([
      ['record_incidents', { events: [{ site: 'history.request.failed', count: 1 }] }],
    ]);
  }
});
