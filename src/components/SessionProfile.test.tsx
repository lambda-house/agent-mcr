// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import SessionProfile from './SessionProfile';
import type { AgentProfileChoice, Hosted } from '../utils/harness';

// Usage itself is SessionStats.test's: here, only whether it is shown
vi.mock('./SessionStats', () => ({ default: ({ session }: { session: { id: string } }) => <div data-usage={session.id}/> }));

const hosted = (agentProfile: NonNullable<Hosted['harness']>['agentProfile'], agentSession: string | null = null): Hosted => ({
  id: 'h1', pid: 1, argv: [], cwd: '/work/repo', started: 1, cols: 80, rows: 24, title: '', lastOutput: 1, exit: null, meta: { profile: 'codex' },
  harness: { name: '', profile: 'codex', state: 'idle', since: 1, precise: true, agentSession, attention: null, lastMessage: null, agentProfile },
});
const reviewer: AgentProfileChoice = { id: 'reviewer@codex', version: 3, role: 'reviewer', adapter: 'codex', summary: 'Reviews', label: 'Reviewer', model: 'gpt-5.5', effort: 'high' };

let root: Root; let host: HTMLDivElement;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

const pane = () => host.querySelector('[aria-label="Session profile"]')!;
const fields = () => Object.fromEntries([...pane().querySelectorAll('dt')].map(dt => [dt.textContent, dt.nextElementSibling?.textContent]));

describe('the Profile pane (MCR-495)', () => {
  it('shows the launch profile by name with its model and effort before the first reply, then Usage unfolded', async () => {
    const onUsageOpen = vi.fn();
    await act(async () => root.render(<SessionProfile session={hosted({ id: 'reviewer@codex', version: 3 })} active profiles={[reviewer]} usageOpen onUsageOpen={onUsageOpen}/>));
    expect(pane().querySelector('.hs-profile-name')?.textContent).toBe('Codex · Reviewer');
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

  it('falls back to the saved profile id, and shows no model or effort it does not know', async () => {
    await act(async () => root.render(<SessionProfile session={hosted({ id: 'gone@codex', version: 1 })} active profiles={[reviewer]} usageOpen={false} onUsageOpen={() => {}}/>));
    expect(pane().querySelector('.hs-profile-name')?.textContent).toBe('Codex · gone@codex');
    expect(pane().querySelector('dl')).toBeNull();
    expect(pane().querySelector('[data-usage]')).toBeNull();
    expect(pane().querySelector('button[aria-expanded]')?.getAttribute('aria-expanded')).toBe('false');
    // Changed since the launch: the name, not today's model
    await act(async () => root.render(<SessionProfile session={hosted({ id: 'reviewer@codex', version: 2 })} active profiles={[reviewer]} usageOpen={false} onUsageOpen={() => {}}/>));
    expect(pane().querySelector('.hs-profile-name')?.textContent).toBe('Codex · Reviewer');
    expect(pane().querySelector('dl')).toBeNull();
    expect(pane().textContent).toContain('The profile has changed since this session started');
  });

  it('names the agent of a session started without a profile', async () => {
    await act(async () => root.render(<SessionProfile session={hosted(null)} active profiles={[reviewer]} usageOpen onUsageOpen={() => {}}/>));
    expect(pane().querySelector('.hs-profile-name')?.textContent).toBe('Codex');
    expect(pane().textContent).toContain('Started without an agent profile.');
  });
});
