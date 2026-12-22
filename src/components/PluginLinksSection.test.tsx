// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PluginLinksSection, POLL_INTERVAL_MS } from './PluginLinksSection';
import { HARNESS_PREFERENCES_CHANGED } from '../utils/harness';
import type { PluginLinksApi, PluginLinksSnapshot } from '../utils/pluginLinks';

function makeApi(initial: PluginLinksSnapshot): PluginLinksApi & {
  current: PluginLinksSnapshot;
  readSpy: ReturnType<typeof vi.fn>;
  saveSpy: ReturnType<typeof vi.fn>;
  rebuildSpy: ReturnType<typeof vi.fn>;
  pickSpy: ReturnType<typeof vi.fn>;
} {
  const api = {
    current: initial,
    readSpy: vi.fn(),
    saveSpy: vi.fn(),
    rebuildSpy: vi.fn(),
    pickSpy: vi.fn(),
    async read() {
      api.readSpy();
      return api.current;
    },
    async save(links: Parameters<PluginLinksApi['save']>[0], rebuildId?: string) {
      api.saveSpy(links, rebuildId);
      api.current = {
        links: links.map((link) => ({
          ...link,
          status: {
            state: rebuildId === link.id ? 'building' : 'idle',
            output: '',
          },
        })),
      };
      return api.current;
    },
    async rebuild(id: string) {
      api.rebuildSpy(id);
      api.current = {
        links: api.current.links.map((item) =>
          item.id === id ? { ...item, status: { ...item.status, state: 'building' } } : item,
        ),
      };
      return api.current;
    },
    async pickSource() {
      return api.pickSpy();
    },
  };
  return api;
}

let root: Root;
let host: HTMLDivElement;

const flush = async () => {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
};

const setInputValue = (input: HTMLInputElement, value: string) => {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
  setter?.call(input, value);
  input.dispatchEvent(new Event('input', { bubbles: true }));
};

const buttonByText = (text: string): HTMLButtonElement => {
  const btn = [...host.querySelectorAll('button')].find((b) => b.textContent?.trim() === text);
  if (!btn) throw new Error(`Button not found: ${text}`);
  return btn;
};

describe('PluginLinksSection', () => {
  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    host = document.createElement('div');
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.useRealTimers();
  });

  it('renders link statuses, error output tail, and build timestamp', async () => {
    const api = makeApi({
      links: [
        {
          id: 'rex-mode',
          sourceDir: '/repo/plugins/rex-mode',
          buildCommand: 'npm run plugin:build rex-mode',
          buildCwd: '/repo',
          status: {
            state: 'ok',
            lastBuildAt: Date.UTC(2026, 11, 17, 12, 0, 0),
            durationMs: 420,
            output: 'built ok',
          },
        },
        {
          id: 'broken-plugin',
          sourceDir: '/repo/plugins/broken-plugin',
          buildCommand: 'npm run plugin:build broken-plugin',
          buildCwd: '/repo',
          status: {
            state: 'error',
            lastBuildAt: Date.UTC(2026, 11, 17, 12, 1, 0),
            error: 'Build failed (exit code 1)',
            output: 'line 1\nsyntax error in index.tsx',
          },
        },
      ],
    });

    await act(async () => root.render(<PluginLinksSection api={api} />));
    await flush();

    const text = host.textContent ?? '';
    expect(text).toContain('rex-mode');
    expect(text).toContain('OK');
    expect(text).toContain('420 ms');
    expect(text).toContain('broken-plugin');
    expect(text).toContain('Error');
    expect(text).toContain('Build failed (exit code 1)');
    expect(text).toContain('syntax error in index.tsx');
  });

  it('picks a folder, lets the operator edit command, saves and triggers build', async () => {
    const api = makeApi({ links: [] });
    api.pickSpy.mockResolvedValue({
      sourceDir: '/repo/plugins/rex-mode',
      id: 'rex-mode',
      buildCommand: 'npm run plugin:build rex-mode',
      buildCwd: '/repo',
    });

    await act(async () => root.render(<PluginLinksSection api={api} />));
    await flush();
    expect(host.textContent).toContain('No linked plugin sources.');

    await act(async () => buttonByText('Link plugin source…').click());
    await flush();

    const cmdInput = host.querySelector('input[aria-label="New build command"]') as HTMLInputElement;
    expect(cmdInput.value).toBe('npm run plugin:build rex-mode');

    await act(async () => setInputValue(cmdInput, 'npm run plugin:build rex-mode -- --prod'));
    await act(async () => buttonByText('Link & build').click());
    await flush();

    expect(api.saveSpy).toHaveBeenCalledWith(
      [
        {
          id: 'rex-mode',
          sourceDir: '/repo/plugins/rex-mode',
          buildCommand: 'npm run plugin:build rex-mode -- --prod',
          buildCwd: '/repo',
        },
      ],
      'rex-mode',
    );
    expect(host.textContent).toContain('Building…');
  });

  it('says that edits are not watched yet, not as an error, until they are', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    const link = (status: PluginLinksSnapshot['links'][number]['status']): PluginLinksSnapshot => ({
      links: [{ id: 'rex-mode', sourceDir: '/repo/rex', buildCommand: 'npm run build', buildCwd: '/repo', status }],
    });
    const api = makeApi(link({ state: 'idle', output: '', watchPending: true }));
    const poll = () => act(async () => {
      await vi.advanceTimersByTimeAsync(POLL_INTERVAL_MS);
    });

    await act(async () => root.render(<PluginLinksSection api={api} />));
    await flush();
    expect(host.textContent).toContain('Starting…');
    expect(host.textContent).toContain('Edits are not watched yet');
    expect(host.textContent).not.toContain('Watching');
    expect(host.querySelector('[role="alert"]')).toBeNull();

    // Beside the result of a build that ended meanwhile
    api.current = link({ state: 'ok', output: '', watchPending: true });
    await poll();
    expect(host.textContent).toContain('OK');
    expect(host.textContent).toContain('Edits are not watched yet');

    api.current = link({ state: 'idle', output: '' });
    await poll();
    expect(host.textContent).toContain('Watching');
    expect(host.textContent).not.toContain('Edits are not watched yet');
  });

  it('says that a change waits to be built, and lets it be built now', async () => {
    const api = makeApi({
      links: [
        {
          id: 'rex-mode',
          sourceDir: '/repo/rex',
          buildCommand: 'npm run build',
          buildCwd: '/repo',
          status: { state: 'idle', output: '', lastBuildAt: 1000, durationMs: 5, nextBuildAt: 61_000 },
        },
      ],
    });
    await act(async () => root.render(<PluginLinksSection api={api} />));
    await flush();
    expect(host.textContent).toContain('Waiting to build');
    expect(host.textContent).toContain('Source changed during the build, next build at');
    expect(host.textContent).not.toContain('Watching');
    expect(host.querySelector('[role="alert"]')).toBeNull();
    await act(async () => buttonByText('Rebuild now').click());
    expect(api.rebuildSpy).toHaveBeenCalledWith('rex-mode');
  });

  it('supports inline editing, Rebuild now, Unlink, and polling without wiping edit draft', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    const api = makeApi({
      links: [
        {
          id: 'rex-mode',
          sourceDir: '/repo/plugins/rex-mode',
          buildCommand: 'npm run plugin:build rex-mode',
          buildCwd: '/repo',
          status: { state: 'idle', output: '' },
        },
      ],
    });

    await act(async () => root.render(<PluginLinksSection api={api} />));
    await flush();
    expect(host.textContent).toContain('Watching');

    // Open inline edit and change command
    await act(async () => buttonByText('Edit').click());
    const editCmd = host.querySelector('input[aria-label="Build command for rex-mode"]') as HTMLInputElement;
    await act(async () => setInputValue(editCmd, 'npm run custom-build'));

    // Background poll updates status to OK while edit stays open
    api.current = {
      links: [
        {
          id: 'rex-mode',
          sourceDir: '/repo/plugins/rex-mode',
          buildCommand: 'npm run plugin:build rex-mode',
          buildCwd: '/repo',
          status: { state: 'ok', lastBuildAt: 1000, durationMs: 55, output: 'done' },
        },
      ],
    };
    await act(async () => {
      await vi.advanceTimersByTimeAsync(POLL_INTERVAL_MS);
    });
    expect(host.textContent).toContain('OK');
    expect((host.querySelector('input[aria-label="Build command for rex-mode"]') as HTMLInputElement).value).toBe(
      'npm run custom-build',
    );

    // Save edit
    await act(async () => buttonByText('Save').click());
    await flush();
    expect(api.saveSpy).toHaveBeenCalledWith(
      [
        {
          id: 'rex-mode',
          sourceDir: '/repo/plugins/rex-mode',
          buildCommand: 'npm run custom-build',
          buildCwd: '/repo',
        },
      ],
      undefined,
    );

    // Rebuild now
    await act(async () => buttonByText('Rebuild now').click());
    await flush();
    expect(api.rebuildSpy).toHaveBeenCalledWith('rex-mode');

    // Unlink
    await act(async () => buttonByText('Unlink').click());
    await flush();
    expect(api.saveSpy).toHaveBeenLastCalledWith([], undefined);
    expect(host.textContent).toContain('No linked plugin sources.');
  });

  it('shows clear message and stops polling when background processes are not allowed', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    let failNotAllowed = true;
    const api = makeApi({ links: [] });
    const origRead = api.read.bind(api);
    const readMock = vi.spyOn(api, 'read').mockImplementation(async () => {
      if (failNotAllowed) {
        throw new Error('Background processes are not allowed');
      }
      return origRead();
    });

    await act(async () => root.render(<PluginLinksSection api={api} />));
    await flush();

    const text = host.textContent ?? '';
    expect(text).toContain('Background processes are stopped or not allowed');
    expect(text).not.toContain('could not be read, so nothing can be saved over them');
    expect(buttonByText('Link plugin source…').disabled).toBe(true);
    expect(readMock).toHaveBeenCalledTimes(1);

    // Polling must stay paused while stopped
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5 * POLL_INTERVAL_MS);
    });
    expect(readMock).toHaveBeenCalledTimes(1);

    // Allowing background processes dispatches HARNESS_PREFERENCES_CHANGED -> recovers and resumes polling
    failNotAllowed = false;
    api.current = {
      links: [
        {
          id: 'rex-mode',
          sourceDir: '/repo/plugins/rex-mode',
          buildCommand: 'npm run plugin:build rex-mode',
          buildCwd: '/repo',
          status: { state: 'ok', output: '' },
        },
      ],
    };
    await act(async () => {
      window.dispatchEvent(new Event(HARNESS_PREFERENCES_CHANGED));
    });
    await flush();
    expect(host.textContent).toContain('rex-mode');
    expect(buttonByText('Link plugin source…').disabled).toBe(false);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(POLL_INTERVAL_MS);
    });
    expect(readMock).toHaveBeenCalledTimes(3);
  });

  it('rejects duplicate plugin ID when linking without overwriting existing link', async () => {
    const api = makeApi({
      links: [
        {
          id: 'rex-mode',
          sourceDir: '/repo/plugins/rex-mode',
          buildCommand: 'npm run plugin:build rex-mode',
          buildCwd: '/repo',
          status: { state: 'ok', output: '' },
        },
      ],
    });
    api.pickSpy.mockResolvedValue({
      sourceDir: '/other/rex-mode',
      id: 'rex-mode',
      buildCommand: 'npm run plugin:build rex-mode',
      buildCwd: '/other',
    });

    await act(async () => root.render(<PluginLinksSection api={api} />));
    await flush();

    await act(async () => buttonByText('Link plugin source…').click());
    await flush();
    await act(async () => buttonByText('Link & build').click());
    await flush();

    expect(api.saveSpy).not.toHaveBeenCalled();
    expect(host.textContent).toContain('Plugin "rex-mode" is already linked');
  });
});
