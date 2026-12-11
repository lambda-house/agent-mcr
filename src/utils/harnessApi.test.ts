import { beforeEach, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }));

import { harnessApi } from './harness';

beforeEach(() => { invoke.mockReset(); invoke.mockResolvedValue({}); });

// MCR-318: what the New agent dialog chose reaches the command, and a start that chose nothing sends nothing
it('passes the plan choice of a start to harness_spawn, and leaves it out when none was made', async () => {
  await harnessApi.spawn('claude', '/w', 120, 32, undefined, undefined, true);
  expect(invoke).toHaveBeenLastCalledWith('harness_spawn', { profile: 'claude', cwd: '/w', cols: 120, rows: 32, resume: undefined, supervisor: null, plan: true });
  await harnessApi.spawn('claude', '/w', 120, 32, undefined, undefined, false);
  expect(invoke).toHaveBeenLastCalledWith('harness_spawn', { profile: 'claude', cwd: '/w', cols: 120, rows: 32, resume: undefined, supervisor: null, plan: false });
  await harnessApi.spawn('claude', '/w', 120, 32);
  const last = invoke.mock.calls[invoke.mock.calls.length - 1];
  expect(last).toEqual(['harness_spawn', { profile: 'claude', cwd: '/w', cols: 120, rows: 32, resume: undefined, supervisor: null }]);
  expect('plan' in last[1]).toBe(false);
});

// MCR-233: a start on a branch sends the branch and the base as typed, and no repository: the backend takes that from the folder it checks
it('passes the branch of a start to harness_spawn, the base only when one is given, and nothing for a plain start', async () => {
  await harnessApi.spawn('claude', '/w', 120, 32, undefined, undefined, true, undefined, { branch: 'feature/new' });
  expect(invoke).toHaveBeenLastCalledWith('harness_spawn', { profile: 'claude', cwd: '/w', cols: 120, rows: 32, resume: undefined, supervisor: null, plan: true, branch: 'feature/new' });
  await harnessApi.spawn('codex', '/w', 120, 32, undefined, undefined, undefined, undefined, { branch: 'lane', base: 'origin/main' });
  expect(invoke).toHaveBeenLastCalledWith('harness_spawn', { profile: 'codex', cwd: '/w', cols: 120, rows: 32, resume: undefined, supervisor: null, branch: 'lane', base: 'origin/main' });
  await harnessApi.spawn('claude', '/w', 120, 32, undefined, undefined, undefined, undefined, undefined);
  const last = invoke.mock.calls[invoke.mock.calls.length - 1];
  expect(Object.keys(last[1]).sort()).toEqual(['cols', 'cwd', 'profile', 'resume', 'rows', 'supervisor']);
});

it('returns what the forget says of a closed session\'s worktree', async () => {
  invoke.mockResolvedValue({ worktree: { status: 'kept', path: '/w/wt/lane', bytesFreed: 0, reason: 'the worktree has uncommitted or untracked changes' } });
  expect(await harnessApi.forget('s1')).toEqual({ worktree: { status: 'kept', path: '/w/wt/lane', bytesFreed: 0, reason: 'the worktree has uncommitted or untracked changes' } });
  expect(invoke).toHaveBeenLastCalledWith('harness_forget', { id: 's1' });
});

it('sends close only for Close session: any other forget carries the id alone', async () => {
  invoke.mockResolvedValue({ checkout: '/w/wt/lane' });
  expect(await harnessApi.forget('s1')).toEqual({ checkout: '/w/wt/lane' });
  expect(invoke).toHaveBeenLastCalledWith('harness_forget', { id: 's1' });
  await harnessApi.forget('s1', false);
  expect(invoke).toHaveBeenLastCalledWith('harness_forget', { id: 's1' });
  await harnessApi.forget('s1', true);
  expect(invoke).toHaveBeenLastCalledWith('harness_forget', { id: 's1', close: true });
});
