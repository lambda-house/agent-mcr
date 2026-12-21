// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { harnessApi, type Hosted } from '@agent-mcr/host';
import SpatialGrid, { type GridSession } from './SpatialGrid';

vi.mock('@agent-mcr/host', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  harnessApi: { board: vi.fn(), ack: vi.fn() },
}));

const session = (
  id: string,
  project: string,
  label: string,
  extra: { state?: string; supervisor?: string; attention?: string; branch?: string } = {},
): GridSession => ({
  hosted: {
    id,
    cwd: project,
    argv: ['claude'],
    started: 1_700_000_000_000,
    meta: { profile: 'claude' },
    harness: {
      profile: 'claude',
      name: label,
      state: extra.state ?? 'working',
      supervisor: extra.supervisor ?? null,
      attention: extra.attention ? { kind: 'permission', text: extra.attention, since: 1 } : null,
    },
  } as unknown as Hosted,
  project,
  projectName: project.split('/').pop() ?? project,
  branch: extra.branch,
  label,
});

let root: Root;
let host: HTMLDivElement;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  // No frame loop in the test: a flying message is drawn at its start
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 0);
  vi.mocked(harnessApi.board).mockResolvedValue({ reports: [], notes: [] });
  vi.mocked(harnessApi.ack).mockResolvedValue(undefined);
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

describe('SpatialGrid', () => {
  it('draws live sessions as cards in project frames, with links and the needs-you actions', async () => {
    const onOpen = vi.fn();
    const sessions = [
      session('sup', '/w/agent-mcr', 'Supervisor'),
      session('ex', '/w/agent-mcr', 'Implementer of a very long ticket name that will not fit', {
        supervisor: 'sup',
        branch: 'mcr-596-runtime-plugins-with-a-long-branch',
      }),
      session('wait', '/w/other', 'Reviewer', { state: 'waiting', attention: 'Allow Bash(npm test)?' }),
    ];
    await act(async () => root.render(<SpatialGrid sessions={sessions} onOpen={onOpen} />));

    expect(host.querySelectorAll('.rex-grid-card')).toHaveLength(3);
    expect([...host.querySelectorAll('.rex-grid-frame-name')].map((e) => e.textContent)).toEqual(['agent-mcr', 'other']);
    expect(host.querySelectorAll('.rex-grid-link.executor path')).toHaveLength(1);
    // The grid keeps no summary or search of its own: the title bar has both
    expect(host.querySelector('.rex-grid-toolbar')).toBeNull();

    const waiting = host.querySelector<HTMLElement>('[data-session-id="wait"]')!;
    expect(waiting.classList.contains('needs-you')).toBe(true);
    // What it is doing now leads the card, right under its name: here, its question
    expect(waiting.querySelector('.rex-grid-lead')?.textContent).toBe('Allow Bash(npm test)?');
    // A live prompt is answered in its terminal: no "Mark seen" (the service would not clear it), and
    // "Open to answer" opens it the card's way without taking the mark as seen
    expect([...waiting.querySelectorAll('button')].some((b) => b.textContent?.includes('Mark seen'))).toBe(false);
    await act(async () => [...waiting.querySelectorAll('button')].find((b) => b.textContent?.includes('Open to answer'))!.click());
    expect(onOpen).toHaveBeenCalledWith('wait');
    expect(harnessApi.ack).not.toHaveBeenCalled();

    // Collapsing a project leaves one tile in place of its cards, and the link ends at the tile
    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Collapse agent-mcr"]')!.click());
    expect(host.querySelectorAll('.rex-grid-card')).toHaveLength(1);
    expect(host.querySelector('.rex-grid-tile')?.textContent).toContain('agent-mcr');
    expect(host.querySelectorAll('.rex-grid-link path')).toHaveLength(0);
    await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="Expand agent-mcr"]')!.click());
    expect(host.querySelectorAll('.rex-grid-card')).toHaveLength(3);
  });

  it('flies a task from a supervisor to its executor when the executor gets one', async () => {
    const sup = session('sup', '/w/a', 'Supervisor');
    const ex = session('ex', '/w/a', 'Executor', { supervisor: 'sup' });
    await act(async () => root.render(<SpatialGrid sessions={[sup, ex]} onOpen={() => {}} />));
    expect(host.querySelector('.rex-grid-pill')).toBeNull();
    const busy = { ...ex, hosted: { ...ex.hosted, openTasks: 1 } as Hosted };
    await act(async () => root.render(<SpatialGrid sessions={[sup, busy]} onOpen={() => {}} />));
    expect(host.querySelector('.rex-grid-pill.task')?.textContent).toContain('task');
  });
});
