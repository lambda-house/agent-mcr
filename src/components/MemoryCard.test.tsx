// @vitest-environment happy-dom
import { act, Profiler } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { MemoryCard, memoryCardShown } from './MemoryCard';
import MemoryConnection from './MemoryConnection';
import { DEFAULT_LIVE_LIST, memoryApi, type MemoryStatus } from '../utils/harness';
import { MEMORY_POLL_MS, resetMemoryConnection } from '../memoryConnection';
import { useStore } from '../store';

vi.mock('../utils/harness', async importOriginal => ({
  ...await importOriginal<object>(),
  memoryApi: { status: vi.fn(), connect: vi.fn(), disconnect: vi.fn(), switch: vi.fn() },
  vaultApi: { unlock: vi.fn() },
}));
// Memory turned on, with no address entered yet (MCR-246)
const base: MemoryStatus = { state: 'disconnected', on: true, address: null, endpoint: '', since: 0, defaultMemory: 'mcr-agents', problem: null, suggestedName: 'tim' };
const ADDRESS = 'https://memory.example.com/mcp';
let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const card = () => host.querySelector('[aria-label="Memory"]') as HTMLElement | null;
const button = (label: string) => [...host.querySelectorAll('button')].find(b => b.textContent === label) as HTMLButtonElement | undefined;
const field = () => card()?.querySelector('input.hs-memory-name') as HTMLInputElement | null;
const addressField = () => card()?.querySelector('input.hs-memory-address') as HTMLInputElement | null;
const type = async (input: HTMLInputElement, text: string) => {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
  await act(async () => { setter.call(input, text); input.dispatchEvent(new Event('input', { bubbles: true })); });
};
/** A Connect that the service answers with `status`, and says from then on */
const connectsTo = (status: MemoryStatus) => vi.mocked(memoryApi.connect).mockImplementation(async () => { vi.mocked(memoryApi.status).mockResolvedValue(status); return status; });

beforeEach(() => {
  vi.resetAllMocks();
  resetMemoryConnection();
  useStore.setState({ liveList: DEFAULT_LIVE_LIST });
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); vi.useRealTimers(); });

it('offers to connect at an address the person enters, with the suggested name, while memory is turned on and not connected', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue(base);
  await act(async () => root.render(<MemoryCard/>)); await flush();
  expect(card()!.querySelector('strong')?.textContent).toBe('Connect memory Experimental');
  expect(card()!.querySelector('strong .hs-preview')?.textContent).toBe('Experimental');
  expect(card()!.textContent).toContain('Your agent sessions can share one memory kept by a memory service: what they learn, decide and claim. Enter the address it gave you and sign in in your browser.');
  expect(card()!.textContent).not.toContain('GitHub');
  // No address is offered: the person enters the one their memory service gave them
  expect(addressField()!.value).toBe('');
  expect(addressField()!.placeholder).toBe(ADDRESS);
  expect(card()!.textContent).toContain('The MCP address your memory service gives you. Agent MCR signs in there in your browser.');
  expect(button('Sign in…')!.disabled).toBe(true);
  expect(field()!.value).toBe('tim');
  expect(field()!.maxLength).toBe(40);
  expect(card()!.textContent).toContain('Registered as “Agent MCR (your name)”');
  expect(card()!.textContent).toContain('not a proof of who you are');
  expect(button('Not now')).toBeDefined();
});

it('signs in with the name as edited, follows the sign-in and goes once connected', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue(base);
  connectsTo({ ...base, state: 'connecting' });
  await act(async () => root.render(<MemoryCard/>)); await flush();
  await type(field()!, 'Tim E');
  // An address the service would not take is said at once, and nothing is asked
  await type(addressField()!, 'http://memory.example.com/mcp');
  expect(card()!.textContent).toContain(`Enter an https address, such as ${ADDRESS}.`);
  expect(button('Sign in…')!.disabled).toBe(true);
  await type(addressField()!, ` ${ADDRESS} `);
  expect(card()!.textContent).not.toContain('Enter an https address');
  vi.useFakeTimers();
  await act(async () => button('Sign in…')!.click());
  await act(async () => { await Promise.resolve(); });
  expect(memoryApi.connect).toHaveBeenCalledWith('Tim E', ADDRESS);
  expect(card()!.textContent).toContain('Waiting for the sign-in in your browser');
  expect(button('Cancel sign-in')).toBeDefined();
  expect(field()).toBeNull();
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 9, clientName: 'Agent MCR (Tim E)' });
  await act(async () => { await vi.advanceTimersByTimeAsync(MEMORY_POLL_MS + 100); });
  expect(card()).toBeNull();
});

it('stays away once dismissed, until memory has been connected', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue(base);
  await act(async () => root.render(<MemoryCard/>)); await flush();
  await act(async () => button('Not now')!.click());
  expect(card()).toBeNull();
  expect(useStore.getState().liveList.memoryCardDismissed).toBe(true);
  await act(async () => root.unmount());
  root = createRoot(host);
  await act(async () => root.render(<MemoryCard/>)); await flush();
  expect(card()).toBeNull();
  // A read that shows memory connected answers the card: after a sign-out it comes back
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 3 });
  await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
  expect(useStore.getState().liveList.memoryCardDismissed).toBe(false);
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'signed_out' });
  await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
  expect(card()!.querySelector('strong')?.textContent).toBe('Sign in to memory again Experimental');
});

it('offers no sign-in on a fresh install, where memory is a preview not turned on (MCR-246)', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, on: false });
  await act(async () => root.render(<MemoryCard/>)); await flush();
  expect(host.innerHTML).toBe('');
  // Nor with a service of an earlier build, which says nothing of a switch
  const { on: _, ...earlier } = base;
  vi.mocked(memoryApi.status).mockResolvedValue(earlier);
  await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
  expect(host.innerHTML).toBe('');
  expect(memoryCardShown('disconnected', false)).toBe(false);
  expect(memoryCardShown('disconnected', true)).toBe(true);
  expect(memoryCardShown('connected', true)).toBe(false);
  // A sign-in the person started in Settings, or one that lapsed, still speaks here
  expect(memoryCardShown('connecting', false) && memoryCardShown('signed_out', false)).toBe(true);
});

it('shows nothing when the service cannot be asked', async () => {
  vi.mocked(memoryApi.status).mockRejectedValue('The harness service is not running');
  await act(async () => root.render(<MemoryCard/>)); await flush();
  expect(host.innerHTML).toBe('');
});

it('offers to sign in again after a sign-out, at the address entered before', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'signed_out', address: ADDRESS, endpoint: ADDRESS });
  connectsTo({ ...base, state: 'connecting', address: ADDRESS, endpoint: ADDRESS });
  await act(async () => root.render(<MemoryCard/>)); await flush();
  expect(card()!.textContent).toContain('no longer valid');
  expect(addressField()!.value).toBe(ADDRESS);
  await act(async () => button('Sign in again…')!.click()); await flush();
  expect(memoryApi.connect).toHaveBeenCalledWith('tim', ADDRESS);
});

it('asks for no name when the service suggests none', async () => {
  const { suggestedName: _, ...older } = { ...base, address: ADDRESS };
  vi.mocked(memoryApi.status).mockResolvedValue(older);
  connectsTo({ ...older, state: 'connecting' });
  await act(async () => root.render(<MemoryCard/>)); await flush();
  expect(field()).toBeNull();
  expect(card()!.textContent).not.toContain('Agent MCR (your name)');
  await act(async () => button('Sign in…')!.click()); await flush();
  expect(memoryApi.connect).toHaveBeenCalledWith(undefined, ADDRESS);
});

it('shares one status and one poll with Settings', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connecting' });
  vi.useFakeTimers();
  await act(async () => root.render(<><MemoryCard/><MemoryConnection/></>));
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  expect(card()!.textContent).toContain('Waiting for the sign-in');
  expect(host.textContent).toContain('Cancel sign-in');
  const before = vi.mocked(memoryApi.status).mock.calls.length;
  await act(async () => { await vi.advanceTimersByTimeAsync(MEMORY_POLL_MS * 3 + 100); });
  expect(vi.mocked(memoryApi.status).mock.calls.length - before).toBe(3);
});

it('leaves the card and Settings alone when a read says the same as the one before (MCR-223)', async () => {
  // A fresh object each time, as the service's answers are
  vi.mocked(memoryApi.status).mockImplementation(async () => ({ ...base }));
  const commits = vi.fn();
  await act(async () => root.render(<><Profiler id="card" onRender={commits}><MemoryCard/></Profiler><Profiler id="settings" onRender={commits}><MemoryConnection/></Profiler></>)); await flush();
  const focus = async () => { commits.mockClear(); await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush(); return new Set(commits.mock.calls.map(c => c[0])); };
  const asked = vi.mocked(memoryApi.status).mock.calls.length;
  expect(await focus()).toEqual(new Set());
  expect(vi.mocked(memoryApi.status).mock.calls.length).toBe(asked + 1);
  // Nor when the service cannot be asked, for the same reason as before
  vi.mocked(memoryApi.status).mockRejectedValue('The harness service is not running');
  expect(await focus()).toEqual(new Set(['card', 'settings']));
  expect(card()!.querySelector('[role="alert"]')?.textContent).toBe('The harness service is not running');
  expect(await focus()).toEqual(new Set());
  // The same status after a failed read takes the error away, and another status is shown
  vi.mocked(memoryApi.status).mockImplementation(async () => ({ ...base }));
  expect(await focus()).toEqual(new Set(['card', 'settings']));
  expect(card()!.querySelector('[role="alert"]')).toBeNull();
  vi.mocked(memoryApi.status).mockImplementation(async () => ({ ...base, state: 'signed_out' }));
  expect(await focus()).toEqual(new Set(['card', 'settings']));
  expect(card()!.textContent).toContain('Sign in to memory again');
});

it('has a form\'s buttons: primary for the sign-in, secondary for "Not now" (MCR-223)', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue(base);
  await act(async () => root.render(<MemoryCard/>)); await flush();
  expect(button('Sign in…')!.classList.contains('ui-btn--primary')).toBe(true);
  expect(button('Not now')!.classList.contains('ui-btn--secondary')).toBe(true);
});

it('has the memory service asked for its classes only while Settings shows the answer (MCR-223)', async () => {
  vi.mocked(memoryApi.status).mockImplementation(async () => ({ ...base, state: 'connected', since: 5 }));
  const focus = async () => { await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush(); };
  const checks = () => vi.mocked(memoryApi.status).mock.calls.map(c => c[0]);
  // Live alone: the status is read, the memory service is not asked
  await act(async () => root.render(<MemoryCard/>)); await flush();
  await focus();
  expect(checks()).toEqual([false, false]);
  // Settings opens over it: asked at once and at each focus
  vi.mocked(memoryApi.status).mockClear();
  await act(async () => root.render(<><MemoryCard/><MemoryConnection/></>)); await flush();
  await focus();
  expect(checks()).toEqual([true, true]);
  // And closes: a focus only reads again
  vi.mocked(memoryApi.status).mockClear();
  await act(async () => root.render(<MemoryCard/>)); await flush();
  await focus();
  expect(checks()).toEqual([false]);
});
