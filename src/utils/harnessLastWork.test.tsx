// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }));

import { HostedRow } from '../components/SessionRow';
import { harnessApi, type Hosted } from './harness';

// MCR-427: a session row shows its last work call only under the memory sign-in
// the app knows, which is the one the list was read with (`workSignIn`)

let root: Root; let host: HTMLDivElement;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  invoke.mockReset();
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

const now = Date.now();
const row = (signIn: string): Hosted => ({
  id: 'a', pid: 1, argv: ['claude'], cwd: '/w', started: now, cols: 80, rows: 24, title: '', lastOutput: now, exit: null, meta: { profile: 'claude' },
  harness: { name: 'build', profile: 'claude', state: 'working', since: now, precise: true, hooked: true, agentSession: null, attention: null, lastMessage: null, refs: ['demo/w-4'] },
  lastWork: { ref: 'demo/w-5', verb: 'claim', at: now - 60_000, signIn },
});
/** The row as the list command's answer gives it, drawn */
async function shown(answer: object): Promise<string> {
  invoke.mockResolvedValueOnce(answer);
  const { sessions } = await harnessApi.listSince('');
  await act(async () => root.render(<HostedRow hosted={sessions![0]} label="build"/>));
  return host.querySelector('.hs-work-refs')?.textContent ?? '';
}

it('draws a last call made under another sign-in than the list was read with as nothing, and one under it', async () => {
  // Built under A, the app knows B: no "last worked on"; the declared refs stay as text
  expect(await shown({ stamp: 's1', sessions: [row('run:1')], workSignIn: 'run:2' })).toBe('on demo/w-4');
  // A list under B: the line shows
  expect(await shown({ stamp: 's2', sessions: [row('run:2')], workSignIn: 'run:2' })).toMatch(/^last worked on demo\/w-5 \(claim, .+\) · on demo\/w-4$/);
});

it('draws no last call when the app knows no sign-in (memory off, not connected, the read failed or was late)', async () => {
  expect(await shown({ stamp: 's1', sessions: [row('run:1')] })).toBe('on demo/w-4');
  // The list without a stamp knows no sign-in either
  invoke.mockResolvedValueOnce({ sessions: [row('run:1')] });
  const [listed] = await harnessApi.list();
  expect(listed.lastWork).toBeUndefined();
});
