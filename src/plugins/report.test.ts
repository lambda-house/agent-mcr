// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { reportPluginStatus, type ReportedPlugin } from './report';
import type { RuntimePluginState } from './runtime';

const manifest = (id: string, version: string) => ({ id, name: id, version, hostApi: '0', dev: true });

describe('reportPluginStatus', () => {
  afterEach(() => vi.useRealTimers());

  it('sends each plugin once per change, with an error dated from when it began', async () => {
    vi.useFakeTimers();
    let state: RuntimePluginState = {
      dir: '/p',
      known: new Map([['demo', { manifest: manifest('demo', '1.1.0'), digest: 'd' }], ['broken', { manifest: manifest('broken', '0.1.0'), digest: 'e' }]]),
      loaded: new Map([['demo', { manifest: manifest('demo', '1.1.0'), digest: 'd' }]]),
      errors: new Map([['broken', 'plugin setup failed: boom']]),
      shippedErrors: new Map(),
    };
    const listeners: (() => void)[] = [];
    const sent: ReportedPlugin[][] = [];
    let clock = 1000;
    const stop = reportPluginStatus({
      send: async (rows) => { sent.push(rows); },
      registry: { subscribe: (fn) => { listeners.push(fn); return () => {}; }, listPlugins: () => [{ id: 'layouts', name: 'Layouts', enabled: true }, { id: 'demo', name: 'Demo', version: '1.1.0', enabled: true }] },
      runtime: { subscribe: (fn) => { listeners.push(fn); return () => {}; }, getSnapshot: () => state },
      now: () => clock,
      delayMs: 10,
    });

    await vi.advanceTimersByTimeAsync(10);
    expect(sent).toEqual([[
      { id: 'layouts', version: undefined, source: 'built-in', enabled: true, loaded: true },
      { id: 'demo', version: '1.1.0', source: 'external', enabled: true, loaded: true },
      { id: 'broken', version: '0.1.0', source: 'external', enabled: false, loaded: false, error: 'plugin setup failed: boom', errorAt: 1000 },
    ]]);

    // Nothing changed: nothing is sent, and the error keeps its start
    clock = 5000;
    listeners.forEach((fn) => fn());
    await vi.advanceTimersByTimeAsync(10);
    expect(sent).toHaveLength(1);

    // The error goes: one more report without it
    state = { ...state, errors: new Map() };
    listeners.forEach((fn) => fn());
    await vi.advanceTimersByTimeAsync(10);
    expect(sent).toHaveLength(2);
    expect(sent[1].some((r) => r.error)).toBe(false);
    stop();
  });

  it('keeps a built-in apart from a folder plugin of its id, and tries again after a failed send', async () => {
    vi.useFakeTimers();
    const state: RuntimePluginState = {
      dir: '/p',
      known: new Map([['layouts', { manifest: manifest('layouts', '9'), digest: 'x' }]]),
      loaded: new Map(),
      errors: new Map([['layouts', 'id is taken by a built-in plugin']]),
      shippedErrors: new Map(),
    };
    const sent: ReportedPlugin[][] = [];
    let fail = true;
    const stop = reportPluginStatus({
      send: async (rows) => { if (fail) { fail = false; throw new Error('service away'); } sent.push(rows); },
      registry: { subscribe: () => () => {}, listPlugins: () => [{ id: 'layouts', name: 'Layouts', enabled: true }] },
      runtime: { subscribe: () => () => {}, getSnapshot: () => state },
      now: () => 7,
      delayMs: 10,
    });
    vi.spyOn(console, 'error').mockImplementation(() => {});

    await vi.advanceTimersByTimeAsync(10);
    expect(sent).toEqual([]);
    await vi.advanceTimersByTimeAsync(5000 + 10);
    expect(sent).toEqual([[
      { id: 'layouts', version: undefined, source: 'built-in', enabled: true, loaded: true },
      { id: 'layouts', version: '9', source: 'external', enabled: false, loaded: false, error: 'id is taken by a built-in plugin', errorAt: 7 },
    ]]);
    stop();
  });
});
