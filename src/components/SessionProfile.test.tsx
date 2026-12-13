// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import SessionProfile from './SessionProfile';
import { harnessApi, type Hosted, type PinnedProfile } from '../utils/harness';

// Usage itself is SessionStats.test's: here, only whether it is shown
vi.mock('./SessionStats', () => ({ default: ({ session }: { session: { id: string } }) => <div data-usage={session.id}/> }));
vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { launchProfile: vi.fn() } }));

type Saved = NonNullable<Hosted['harness']>['agentProfile'];
const hosted = (agentProfile: Saved, agentSession: string | null = null): Hosted => ({
  id: 'h1', pid: 1, argv: [], cwd: '/work/repo', started: 1, cols: 80, rows: 24, title: '', lastOutput: 1, exit: null, meta: { profile: 'codex' },
  harness: { name: '', profile: 'codex', state: 'idle', since: 1, precise: true, agentSession, attention: null, lastMessage: null, agentProfile },
});
const reviewer = { id: 'reviewer@codex', version: 1, role: 'reviewer', digest: 'a'.repeat(64) };
const pinned: PinnedProfile = { id: 'reviewer@codex', version: 1, label: 'Reviewer', adapter: 'codex', model: 'gpt-5.5', effort: 'high' };

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
beforeEach(() => {
  vi.resetAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

const pane = () => host.querySelector('[aria-label="Session profile"]')!;
const name = () => pane().querySelector('.hs-profile-name')?.textContent;
const fields = () => Object.fromEntries([...pane().querySelectorAll('dt')].map(dt => [dt.textContent, dt.nextElementSibling?.textContent]));

describe('the Profile pane (MCR-495)', () => {
  it('shows the profile pinned at launch by name with its model and effort before the first reply, then Usage unfolded', async () => {
    let answer: (p: PinnedProfile) => void = () => {};
    vi.mocked(harnessApi.launchProfile).mockReturnValue(new Promise(resolve => { answer = resolve; }));
    const onUsageOpen = vi.fn();
    await act(async () => root.render(<SessionProfile session={hosted(reviewer)} active usageOpen onUsageOpen={onUsageOpen}/>));
    // While the pin is read: the saved id, nothing more
    expect(name()).toBe('Codex · reviewer@codex');
    expect(pane().querySelector('dl')).toBeNull();
    expect(pane().textContent).not.toContain('may have changed');
    await act(async () => answer(pinned)); await flush();
    // Asked by session id: the service finds the saved pin, the page sends no digest
    expect(harnessApi.launchProfile).toHaveBeenCalledWith('h1');
    expect(name()).toBe('Codex · Reviewer');
    expect(pane().textContent).toContain('reviewer@codex');
    expect(fields()).toEqual({ Model: 'gpt-5.5', Effort: 'high' });
    const usage = pane().querySelector<HTMLButtonElement>('button[aria-expanded]')!;
    expect(usage.textContent).toBe('Usage');
    expect(usage.getAttribute('aria-expanded')).toBe('true');
    expect(pane().querySelector('[data-usage="h1"]')).not.toBeNull();
    // Profile first, Usage below it
    expect(pane().firstElementChild?.querySelector('h4')?.textContent).toBe('Profile');
    await act(async () => usage.click());
    expect(onUsageOpen).toHaveBeenCalledWith(false);
  });

  it('says the profile may have changed when the launched copy cannot be read, and invents no model or effort (review P1)', async () => {
    vi.mocked(harnessApi.launchProfile).mockRejectedValue(new Error('The pinned copy of reviewer@codex v1 was changed'));
    await act(async () => root.render(<SessionProfile session={hosted(reviewer)} active usageOpen={false} onUsageOpen={() => {}}/>));
    await flush();
    expect(name()).toBe('Codex · reviewer@codex');
    expect(pane().querySelector('dl')).toBeNull();
    expect(pane().textContent).toContain('This profile may have changed since the session started');
    expect(pane().querySelector('[data-usage]')).toBeNull();
    expect(pane().querySelector('button[aria-expanded]')?.getAttribute('aria-expanded')).toBe('false');
  });

  it('shows a Supervisor and a lowered launch as pinned, and reads the pin again when a restart takes a new one', async () => {
    const supervisor = { id: 'supervisor@claude', version: 1, role: 'supervisor', digest: 'b'.repeat(64), lowered: true };
    vi.mocked(harnessApi.launchProfile).mockResolvedValue({ id: 'supervisor@claude', version: 1, label: 'Supervisor', adapter: 'claude', model: 'opus', effort: 'high' });
    const session = { ...hosted(supervisor), meta: { profile: 'claude' } };
    session.harness = { ...session.harness!, profile: 'claude' };
    await act(async () => root.render(<SessionProfile session={session} active usageOpen={false} onUsageOpen={() => {}}/>));
    await flush();
    expect(name()).toBe('Claude Code · Supervisor');
    expect(fields()).toEqual({ Model: 'opus', Effort: 'high' });
    expect(pane().textContent).toContain('Lowered to the limits of the session that started it.');
    expect(harnessApi.launchProfile).toHaveBeenCalledTimes(1);
    // The same launch: not read again
    await act(async () => root.render(<SessionProfile session={{ ...session, title: 'x' }} active usageOpen={false} onUsageOpen={() => {}}/>));
    await flush();
    expect(harnessApi.launchProfile).toHaveBeenCalledTimes(1);
    // A restart pinned other text: read again, the new copy shown
    vi.mocked(harnessApi.launchProfile).mockResolvedValue({ id: 'supervisor@claude', version: 1, label: 'Supervisor', adapter: 'claude', model: 'sonnet', effort: null });
    const restarted = { ...session, harness: { ...session.harness!, agentProfile: { ...supervisor, digest: 'c'.repeat(64) } } };
    await act(async () => root.render(<SessionProfile session={restarted} active usageOpen={false} onUsageOpen={() => {}}/>));
    await flush();
    expect(harnessApi.launchProfile).toHaveBeenCalledTimes(2);
    expect(fields()).toEqual({ Model: 'sonnet' });
  });

  it('names the agent of a session started without a profile, and asks for no pin', async () => {
    await act(async () => root.render(<SessionProfile session={hosted(null)} active usageOpen onUsageOpen={() => {}}/>));
    await flush();
    expect(name()).toBe('Codex');
    expect(pane().textContent).toContain('Started without an agent profile.');
    expect(harnessApi.launchProfile).not.toHaveBeenCalled();
  });
});
