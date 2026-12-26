// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import HarnessSettingsSection, { turnWaitDescription } from './HarnessSettingsSection';
import { harnessApi, type Hosted, type Profile } from '../utils/harness';
import { useFeatures } from '../utils/features';

vi.mock('../utils/harness', async importOriginal => ({
  ...await importOriginal<object>(),
  harnessApi: { status: vi.fn(), list: vi.fn(), forget: vi.fn(), outsideSupervisors: vi.fn(), codexHooks: vi.fn(), programQuery: vi.fn(), turnWait: vi.fn(), silent: vi.fn(), background: vi.fn(), stopBackground: vi.fn() },
}));
const prefs: { profiles: Profile[] } = {
  profiles: ['claude', 'codex', 'antigravity', 'pi', 'opencode', 'shell'].map(id => ({ id, label: id === 'shell' ? 'Terminal' : id, command: id === 'shell' ? '' : id, canSupervise: id === 'claude', taskTracking: ['claude', 'codex'].includes(id) })),
};
let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
beforeEach(() => {
  // Every feature on, as with the Experimental preset: the experimental rows are offered (features.rs)
  useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [] } });
  vi.resetAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  vi.mocked(harnessApi.status).mockResolvedValue({ runner: { protocol: 1, pid: 7, version: '0.1.0', exe: '/x' }, profiles: prefs.profiles, home: '/Users/me' });
  vi.mocked(harnessApi.list).mockResolvedValue([]);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

// Every agent is on (MCR-406): no switch per agent, and the Supervisor's agent is its role's
it('has no agent switches and no Supervisor choice', async () => {
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  expect(host.querySelector('input[aria-label^="Enable "]')).toBeNull();
  expect(host.querySelector('select[aria-label="Supervisor harness"]')).toBeNull();
  expect(host.textContent).toContain('Every installed agent is offered in the new-session menus');
  expect(host.textContent).toContain('Settings → Roles');
});

it('turns Codex hooks on only when the native question was answered yes, and says where the trust step stands', async () => {
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  const box = () => host.querySelector('input[aria-label="Use Codex hooks"]') as HTMLInputElement;
  expect(box().checked).toBe(false);
  expect(host.textContent).toContain('Off: Agent MCR reads a Codex prompt from its terminal instead, as a guess.');
  // The person cancelled the native dialog: the command says the setting is still off
  vi.mocked(harnessApi.codexHooks).mockResolvedValue(false);
  await act(async () => box().click()); await flush();
  expect(harnessApi.codexHooks).toHaveBeenLastCalledWith(true);
  expect(box().checked).toBe(false);
  // Allowed: on, and the trust step in Codex is still to do
  vi.mocked(harnessApi.codexHooks).mockResolvedValue(true);
  await act(async () => box().click()); await flush();
  expect(box().checked).toBe(true);
  expect(host.textContent).toContain('choose "Trust all and continue"');
  // Off again needs no question
  vi.mocked(harnessApi.codexHooks).mockResolvedValue(false);
  await act(async () => box().click()); await flush();
  expect(harnessApi.codexHooks).toHaveBeenLastCalledWith(false);
  expect(box().checked).toBe(false);
});

it('answers program status queries only after the native question, and is off by default (MCR-115)', async () => {
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  const box = () => host.querySelector('input[aria-label="Answer program status queries"]') as HTMLInputElement;
  expect(box().checked).toBe(false);
  expect(host.textContent).toContain('Off: nothing is answered; reports are shown all the same.');
  // Cancelled in the native dialog: still off
  vi.mocked(harnessApi.programQuery).mockResolvedValue(false);
  await act(async () => box().click()); await flush();
  expect(harnessApi.programQuery).toHaveBeenLastCalledWith(true);
  expect(box().checked).toBe(false);
  vi.mocked(harnessApi.programQuery).mockResolvedValue(true);
  await act(async () => box().click()); await flush();
  expect(box().checked).toBe(true);
  expect(host.textContent).toContain('never into a line you have not sent');
  vi.mocked(harnessApi.programQuery).mockResolvedValue(false);
  await act(async () => box().click()); await flush();
  expect(harnessApi.programQuery).toHaveBeenLastCalledWith(false);
  expect(box().checked).toBe(false);
});

it('sets how long a typed notice or task waits to be taken, and hides the row for an older service (MCR-292)', async () => {
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  const choice = () => host.querySelector('select[aria-label="Wait for a notice or task to be taken"]') as HTMLSelectElement | null;
  expect(choice()).toBeNull();
  await act(async () => root.unmount());
  root = createRoot(host);
  vi.mocked(harnessApi.status).mockResolvedValue({ runner: { protocol: 1, pid: 7, version: '0.1.0', exe: '/x' }, profiles: prefs.profiles, home: '/Users/me', turnWaitSeconds: 300 });
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  expect(choice()!.value).toBe('300');
  expect(host.textContent).toContain('waits 5 min for the session to start a turn or read its inbox');
  vi.mocked(harnessApi.turnWait).mockResolvedValue(900);
  await act(async () => { choice()!.value = '900'; choice()!.dispatchEvent(new Event('change', { bubbles: true })); }); await flush();
  expect(harnessApi.turnWait).toHaveBeenLastCalledWith(900);
  expect(choice()!.value).toBe('900');
  expect(host.textContent).toContain('waits 15 min');
});

it('sets how long a session may work with no sign of it, and hides the row for an older service (MCR-726)', async () => {
  const choice = () => host.querySelector('select[aria-label="Say that a session may be stuck"]') as HTMLSelectElement | null;
  for (const silentSeconds of [null, 1800]) {
    await act(async () => root.unmount());
    root = createRoot(host);
    vi.mocked(harnessApi.status).mockResolvedValue({ runner: { protocol: 1, pid: 7, version: '0.1.0', exe: '/x' }, profiles: prefs.profiles, home: '/Users/me', silentSeconds });
    await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
    expect(choice()?.value).toBe(silentSeconds ? '1800' : undefined);
  }
  expect(host.textContent).toContain('Nothing is stopped or typed in the session');
  vi.mocked(harnessApi.silent).mockResolvedValue(3600);
  await act(async () => { choice()!.value = '3600'; choice()!.dispatchEvent(new Event('change', { bubbles: true })); }); await flush();
  expect(harnessApi.silent).toHaveBeenLastCalledWith(3600);
  expect(host.textContent).toContain('has worked for 60 min');
});

it('says the mark only informs: nothing is typed again and nothing changes (MCR-292)', () => {
  const text = turnWaitDescription(300);
  expect(text).toContain('Nothing is typed again, and its state, tasks and messages stay as they are');
  expect(text).toContain('where another mark stands, it stays, and this one follows when it goes');
  expect(text).toContain('A task counts as taken only when a turn starts');
  expect(text).not.toMatch(/announced again|counts as idle/i);
});

it('hides the wait row when an older service gives null for it, never a 0 min choice (MCR-292)', async () => {
  vi.mocked(harnessApi.status).mockResolvedValue({ runner: { protocol: 1, pid: 7, version: '0.1.0', exe: '/x' }, profiles: prefs.profiles, home: '/Users/me', turnWaitSeconds: null });
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  expect(host.querySelector('select[aria-label="Wait for a notice or task to be taken"]')).toBeNull();
  expect(host.textContent).not.toContain('0 min');
});

it('says that Codex hooks report once a session has used them', async () => {
  vi.mocked(harnessApi.status).mockResolvedValue({ runner: { protocol: 1, pid: 7, version: '0.1.0', exe: '/x' }, profiles: prefs.profiles, home: '/Users/me', codexHooks: true, codexHooksReporting: true });
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  expect((host.querySelector('input[aria-label="Use Codex hooks"]') as HTMLInputElement).checked).toBe(true);
  expect(host.textContent).toContain('On, and Codex runs them: a session has reported through them.');
  expect(host.textContent).not.toContain('Trust all and continue');
});

it('shows a status load failure', async () => {
  vi.mocked(harnessApi.status).mockRejectedValue('Cannot reach the service');
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  expect(host.querySelector('[role="alert"]')?.textContent).toBe('Cannot reach the service');
  expect(host.querySelector('input[aria-label="Use Codex hooks"]')).toBeNull();
});

it('forgets already-ended sessions without open reports and leaves failures available to retry', async () => {
  const hidden: Hosted = { id: 'hidden', pid: 10, argv: [], cwd: '/work/old', started: 1, cols: 80, rows: 24,
    title: '', lastOutput: 2, exit: { code: 0, signal: null, at: 3 }, meta: {} };
  const retry = { ...hidden, id: 'retry' };
  const running = { ...hidden, id: 'running', exit: null };
  const reported = (report: 'done' | 'needs_human'): Hosted => ({ ...hidden, id: report, harness: {
    name: report, profile: 'claude', state: 'exited', since: 3, precise: true, agentSession: null, lastMessage: null,
    attention: { report, kind: report === 'done' ? 'notification' : 'assessment', text: 'Open report', since: 2 },
  } });
  const retained = [running, reported('done'), reported('needs_human')];
  vi.mocked(harnessApi.list).mockResolvedValue([hidden, retry, ...retained]);
  vi.mocked(harnessApi.forget).mockImplementation(async id => {
    if (id === 'retry') throw new Error('Runner busy');
    vi.mocked(harnessApi.list).mockResolvedValue([retry, ...retained]);
  });
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  const cleanup = () => [...host.querySelectorAll('button')].find(b => b.textContent?.startsWith('Forget ended sessions'));
  expect(cleanup()?.textContent).toBe('Forget ended sessions · 2');
  await act(async () => cleanup()!.click()); await flush();
  expect(vi.mocked(harnessApi.forget).mock.calls).toEqual([['hidden'], ['retry']]);
  expect(host.querySelector('[role="alert"]')?.textContent).toContain('Runner busy');
  expect(cleanup()?.textContent).toBe('Forget ended sessions · 1');

  vi.mocked(harnessApi.forget).mockImplementation(async () => {
    vi.mocked(harnessApi.list).mockResolvedValue(retained);
  });
  await act(async () => cleanup()!.click()); await flush();
  expect(harnessApi.forget).toHaveBeenLastCalledWith('retry');
  expect(cleanup()).toBeUndefined();
});

// MCR-233: Settings never closes a session. One that holds a managed worktree is left, counted and explained
it('leaves an ended session that holds a checkout, and says how many and why', async () => {
  const plain: Hosted = { id: 'plain', pid: 10, argv: [], cwd: '/work/old', started: 1, cols: 80, rows: 24,
    title: '', lastOutput: 2, exit: { code: 0, signal: null, at: 3 }, meta: {} };
  const holding = { ...plain, id: 'holding', cwd: '/work/wt/lane' };
  vi.mocked(harnessApi.list).mockResolvedValue([plain, holding]);
  vi.mocked(harnessApi.forget).mockImplementation(async id => {
    if (id === 'holding') return { checkout: '/work/wt/lane' };
    vi.mocked(harnessApi.list).mockResolvedValue([holding]);
  });
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  const cleanup = () => [...host.querySelectorAll('button')].find(b => b.textContent?.startsWith('Forget ended sessions'));
  const note = '1 ended session was not forgotten, because it holds a checkout: close it in Live. An executor may stand under Ended executors there.';
  expect(cleanup()?.textContent).toBe('Forget ended sessions · 2');
  expect(host.textContent).not.toContain(note);
  await act(async () => cleanup()!.click()); await flush();
  // The forget carries the id alone: no close goes out from Settings
  expect(vi.mocked(harnessApi.forget).mock.calls).toEqual([['plain'], ['holding']]);
  expect(host.textContent).toContain(note);
  expect(host.querySelector('[role="alert"]')).toBeNull();
  // Nothing is left to forget here, and the session is not asked again
  expect(cleanup()?.textContent).toBe('Forget ended sessions · 0');
  expect(cleanup()?.disabled).toBe(true);
  await act(async () => cleanup()!.click()); await flush();
  expect(harnessApi.forget).toHaveBeenCalledTimes(2);
});

it('shows background processes and stops all of them from Settings', async () => {
  vi.mocked(harnessApi.background).mockResolvedValue({
    consent: 'allowed',
    sessions: 1,
    units: [
      { name: 'runner', label: 'x.runner', plist: '/Users/me/Library/LaunchAgents/x.runner.plist', installed: true, running: true, pid: 7, since: 'Sun Nov 15 14:51:17 2026', version: '0.1.1', exe: '/x' },
      { name: 'harness service', label: 'x.harness', plist: '/Users/me/Library/LaunchAgents/x.harness.plist', installed: true, running: false, pid: null, since: null, version: null, exe: null },
    ],
  });
  vi.mocked(harnessApi.stopBackground).mockResolvedValue(true);
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  const manage = [...host.querySelectorAll('button')].find(b => b.textContent === 'Manage…') as HTMLButtonElement;
  await act(async () => manage.click()); await flush();
  const panel = host.querySelector('.hs-background') as HTMLElement;
  expect([...panel.querySelectorAll('dd')].map(d => d.textContent)).toEqual([
    'pid 7 · 0.1.1 · since Sun Nov 15 14:51:17 2026', '~/Library/LaunchAgents/x.runner.plist', 'not running', '~/Library/LaunchAgents/x.harness.plist',
  ]);
  const stop = [...panel.querySelectorAll('button')].find(b => b.textContent === 'Stop everything…') as HTMLButtonElement;
  await act(async () => stop.click()); await flush();
  expect(harnessApi.stopBackground).toHaveBeenCalledWith(false);
  expect(host.querySelector('.hs-background')).toBeNull();
  // The card stays, Manage with it, though the status is gone (MCR-406 review r1)
  expect(host.textContent).not.toContain('Loading harnesses…');
  expect([...host.querySelectorAll('button')].some(b => b.textContent === 'Manage…')).toBe(true);
});

it('keeps an experimental row while its setting is on, though the feature is off', async () => {
  useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [
    { id: 'codex-hooks', channel: 'alpha', label: 'Codex hooks', summary: '', on: false, inUse: false, own: null },
    { id: 'program-status', channel: 'alpha', label: 'Program status queries', summary: '', on: false, inUse: false, own: null },
    { id: 'outside-agents', channel: 'alpha', label: 'Outside supervisors', summary: '', on: false, inUse: false, own: null },
  ] } });
  vi.mocked(harnessApi.status).mockResolvedValue({ runner: { protocol: 1, pid: 7, version: '0.1.0', exe: '/x' }, profiles: prefs.profiles, home: '/Users/me', codexHooks: true, programQuery: false, outsideSupervisors: false });
  await act(async () => root.render(<HarnessSettingsSection/>)); await flush();
  expect(host.querySelector('input[aria-label="Use Codex hooks"]')).not.toBeNull();
  expect(host.querySelector('input[aria-label="Answer program status queries"]')).toBeNull();
  expect(host.querySelector('input[aria-label="Allow outside agents"]')).toBeNull();
});
