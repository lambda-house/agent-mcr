// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import MemoryConnection from './MemoryConnection';
import { memoryApi, memoryStateLine, vaultApi, type MemoryStatus } from '../utils/harness';
import { resetMemoryConnection } from '../memoryConnection';

vi.mock('../utils/harness', async importOriginal => ({
  ...await importOriginal<object>(),
  memoryApi: { status: vi.fn(), connect: vi.fn(), disconnect: vi.fn(), switch: vi.fn() },
  vaultApi: { unlock: vi.fn() },
}));
// The keyring the app can unlock is Linux's
vi.mock('../utils/platform', async importOriginal => ({ ...await importOriginal<object>(), PLATFORM: 'linux' }));
// Memory turned on, at an address entered before (MCR-246)
const ADDRESS = 'https://memory.example.com/mcp';
const base: MemoryStatus = { state: 'disconnected', on: true, address: ADDRESS, endpoint: ADDRESS, since: 0, defaultMemory: 'mcr-agents', problem: null };
let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
/** A Connect that the service answers with `status`, and says from then on */
const connectsTo = (status: MemoryStatus) => vi.mocked(memoryApi.connect).mockImplementation(async () => { vi.mocked(memoryApi.status).mockResolvedValue(status); return status; });
const button = () => host.querySelector('button') as HTMLButtonElement;
beforeEach(() => {
  vi.resetAllMocks();
  resetMemoryConnection();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); vi.useRealTimers(); });

it('offers to connect, then follows the sign-in until it is over', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue(base);
  connectsTo({ ...base, state: 'connecting' });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain('Not connected');
  expect(button().textContent).toBe('Connect…');
  vi.useFakeTimers();
  await act(async () => button().click());
  await act(async () => { await Promise.resolve(); });
  expect(button().textContent).toBe('Cancel sign-in');
  expect(host.textContent).toContain('Waiting for the sign-in in your browser');
  // The browser finished: the next look at the service shows it
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 5 });
  await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
  expect(button().textContent).toBe('Disconnect…');
  expect(host.textContent).toContain('a call that names no memory goes to mcr-agents');
  // Connected: nothing is asked again and again
  const asked = vi.mocked(memoryApi.status).mock.calls.length;
  await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
  expect(vi.mocked(memoryApi.status).mock.calls.length).toBe(asked);
});

it('shows what went wrong and lets the person sign in again', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'signed_out', problem: { kind: 'signed_out', text: 'The sign-in is no longer valid.', at: 1 } });
  vi.mocked(memoryApi.connect).mockRejectedValue('The browser could not be opened');
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(button().textContent).toBe('Sign in again…');
  expect(host.textContent).toContain('Last problem');
  await act(async () => button().click()); await flush();
  expect(host.querySelector('[role="alert"]')?.textContent).toBe('The browser could not be opened');
  expect(button().disabled).toBe(false);
});

it('offers to unlock the keyring that holds the sign-in back, and says why an unlock failed', async () => {
  const locked = { kind: 'vault_unavailable', text: "Memory's sign-in could not be read from the secret store: the keyring is locked.", at: 7 };
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 5, problem: locked });
  vi.mocked(vaultApi.unlock).mockRejectedValueOnce('The keyring could not be unlocked: the unlock was cancelled').mockResolvedValueOnce(undefined);
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain('the sign-in stays in your desktop keyring and Agent MCR gives it to no agent');
  const unlock = () => [...host.querySelectorAll('button')].find(b => b.textContent === 'Unlock keyring…');
  await act(async () => unlock()!.click()); await flush();
  expect(host.querySelector('[role="alert"]')?.textContent).toBe('The keyring could not be unlocked: the unlock was cancelled');
  await act(async () => unlock()!.click()); await flush();
  expect(vaultApi.unlock).toHaveBeenCalledTimes(2);
  expect(unlock()).toBeUndefined();
  // The headline says it, once: no longer locked, and what sessions started meanwhile need
  const line = host.querySelector('[role="status"]')?.textContent ?? '';
  expect(line).toContain('The keyring is unlocked: memory is used again at its next call.');
  expect(line).toContain('Sessions started while it was locked have no memory tools until they are restarted or reconnected');
  expect(host.textContent).not.toContain('Memory cannot be used now');
  expect(host.textContent!.split('The keyring is unlocked').length).toBe(2);
  // The Last problem row stays as it was
  expect(host.textContent).toContain("Last problem");
  expect(host.textContent).toContain("could not be read from the secret store: the keyring is locked.");
});

it('says in the headline that a locked keyring leaves memory unusable while still signed in', async () => {
  const locked = { kind: 'vault_unavailable', text: "Memory's sign-in could not be read from the secret store: the keyring is locked.", at: 7 };
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 5, problem: locked });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain('Signed in to https://memory.example.com/mcp; no new sign-in is needed. Memory cannot be used now: the sign-in cannot be read from the secret store.');
  expect(host.textContent).not.toContain('New and restarted sessions have the memory tools');
  expect(host.querySelector('[role="status"]')).toBeNull();
});

it('says that memory works while a renewed token could not be saved, and offers no unlock for it', async () => {
  const unsaved = { kind: 'vault_unsaved', text: 'Memory works and its calls go through, but the secret store could not save a renewed token (the keyring asked for a confirmation that was not given). Each call renews the sign-in until a save succeeds.', at: 7 };
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 5, problem: unsaved });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain('Memory works and new and restarted sessions have the memory tools, but the secret store could not save a renewed token');
  expect(host.textContent).not.toContain('Memory cannot be used now');
  expect(host.textContent).not.toContain('cannot be read from the secret store');
  expect(host.textContent).toContain('Each call renews the sign-in until a save succeeds.');
  expect(host.textContent).not.toContain('Unlock keyring');
});

it('offers no unlock for a problem that is not the keyring', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 5, problem: { kind: 'unreachable', text: 'The memory service could not be reached: timed out', at: 3 } });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain('Last problem');
  expect(host.textContent).not.toContain('Unlock keyring');
});

it('says in one line where the connection stands', () => {
  expect(memoryStateLine({ ...base, state: 'connected' })).toBe('Connected to https://memory.example.com/mcp. New and restarted sessions have the memory tools; a call that names no memory goes to mcr-agents.');
  expect(memoryStateLine(base)).toBe('Not connected. New and restarted sessions have a memory server that says so.');
});

it('does not claim the memory tools while a problem leaves memory unusable', () => {
  const connected = { ...base, state: 'connected' as const, since: 5 };
  const why = { vault_unavailable: 'the sign-in cannot be read from the secret store', unreachable: 'the memory service cannot be reached', refused: 'the memory service refuses its calls' };
  for (const [kind, reason] of Object.entries(why)) {
    const line = memoryStateLine({ ...connected, problem: { kind, text: 'in the service words', at: 3 } });
    expect(line).toBe(`Signed in to https://memory.example.com/mcp; no new sign-in is needed. Memory cannot be used now: ${reason}. Sessions started meanwhile have no memory tools until they are restarted or reconnected (in Claude Code, /mcp and then reconnect mcr-memory).`);
    expect(line).not.toContain('have the memory tools;');
  }
  // An unlock is about the keyring only
  expect(memoryStateLine({ ...connected, problem: { kind: 'unreachable', text: '', at: 3 } }, true)).toContain('Memory cannot be used now: the memory service cannot be reached.');
  expect(memoryStateLine({ ...connected, problem: { kind: 'vault_unavailable', text: '', at: 3 } }, true)).toBe('Signed in to https://memory.example.com/mcp. The keyring is unlocked: memory is used again at its next call. Sessions started while it was locked have no memory tools until they are restarted or reconnected (in Claude Code, /mcp and then reconnect mcr-memory).');
  // No model key: the tools are listed and calls without a model work, so the headline stays; the Last problem row says the rest
  expect(memoryStateLine({ ...connected, problem: { kind: 'no_model_key', text: '', at: 3 } })).toContain('New and restarted sessions have the memory tools');
  // A token the store did not save leaves memory usable
  expect(memoryStateLine({ ...connected, problem: { kind: 'vault_unsaved', text: '', at: 3 } })).not.toContain('cannot be used now');
  // A sign-in the vault holds but cannot be used asks for a new Connect, not for patience
  const unusable = memoryStateLine({ ...connected, problem: { kind: 'sign_in_unusable', text: '', at: 3 } });
  expect(unusable).toContain('Disconnect and connect again');
  expect(unusable).not.toContain('no new sign-in is needed');
  // A problem left over from before a sign-out or disconnect does not change those lines
  expect(memoryStateLine({ ...base, state: 'signed_out', problem: { kind: 'unreachable', text: '', at: 3 } })).toContain('Sign in again');
});

it('says that macOS is asking, and offers neither a reconnect nor an unlock for it (MCR-257)', async () => {
  const connected = { ...base, state: 'connected' as const, since: 5 };
  const asking = { kind: 'keychain_question', text: 'macOS is asking whether Agent MCR may use its stored sign-in. Answer the question on screen; memory works again once you allow it. After an update of a preview build it may ask again, once for each Keychain item it reads.', at: 3 };
  const line = 'Signed in to https://memory.example.com/mcp; no new sign-in is needed. Memory cannot be used now: macOS is asking whether Agent MCR may use its stored sign-in. Answer the question on screen; memory works again once you allow it. Sessions started meanwhile have no memory tools until they are restarted or reconnected (in Claude Code, /mcp and then reconnect mcr-memory).';
  expect(memoryStateLine({ ...connected, problem: asking })).toBe(line);
  // An unlock was for the keyring, never for this question
  expect(memoryStateLine({ ...connected, problem: asking }, true)).toBe(line);
  vi.mocked(memoryApi.status).mockResolvedValue({ ...connected, on: true, problem: asking });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain(asking.text);
  expect(host.textContent).not.toContain('Unlock keyring');
  expect(host.textContent).not.toContain('Connect…');
});

it('says who and where the sign-in is, as far as the service says it', () => {
  const connected = { ...base, state: 'connected' as const, since: 5 };
  const rest = ' New and restarted sessions have the memory tools; a call that names no memory goes to mcr-agents.';
  expect(memoryStateLine({ ...connected, organisation: 'Acme', person: 'Ada' })).toBe(`Connected to Acme as Ada at https://memory.example.com/mcp.${rest}`);
  expect(memoryStateLine({ ...connected, organisation: 'Acme', person: null })).toBe(`Connected to Acme at https://memory.example.com/mcp.${rest}`);
  expect(memoryStateLine({ ...connected, person: 'Ada' })).toBe(`Connected to https://memory.example.com/mcp as Ada.${rest}`);
  expect(memoryStateLine({ ...connected, organisation: '', person: null })).toBe(`Connected to https://memory.example.com/mcp.${rest}`);
  // Without the default memory, a call that names none goes nowhere
  expect(memoryStateLine({ ...connected, organisation: 'Acme', defaultMemoryMissing: true })).toBe('Connected to Acme at https://memory.example.com/mcp. New and restarted sessions have the memory tools.');
  expect(memoryStateLine({ ...connected, organisation: 'Acme', problem: { kind: 'vault_unsaved', text: '', at: 3 } })).toContain('Connected to Acme at https://memory.example.com/mcp. Memory works');
});

it('asks for the name to register under, and sends the one typed', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, suggestedName: 'tim' });
  connectsTo({ ...base, state: 'connecting', suggestedName: 'tim' });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  const field = host.querySelector('input[aria-label="Your name on the memory service"]') as HTMLInputElement;
  expect(field.value).toBe('tim');
  expect(host.textContent).toContain('a label you choose, not a proof of who you are');
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
  await act(async () => { setter.call(field, 'Tim E'); field.dispatchEvent(new Event('input', { bubbles: true })); });
  await act(async () => button().click()); await flush();
  expect(memoryApi.connect).toHaveBeenCalledWith('Tim E', ADDRESS);
  // While the sign-in is under way the name is not asked
  expect(host.querySelector('input[aria-label="Your name on the memory service"]')).toBeNull();
});

it('takes no name from a service that suggests none', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue(base);
  vi.mocked(memoryApi.connect).mockResolvedValue({ ...base, state: 'connecting' });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.querySelector('input[aria-label="Your name on the memory service"]')).toBeNull();
  await act(async () => button().click()); await flush();
  expect(memoryApi.connect).toHaveBeenCalledWith(undefined, ADDRESS);
});

it('names the registered client, and how a connection made before names gets one', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 5, clientName: 'Agent MCR (tim)', organisation: 'Acme', person: 'Ada' });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain('Connected to Acme as Ada at');
  expect(host.textContent).toContain('Name on the memory service');
  expect(host.textContent).toContain('Agent MCR (tim): the author of what your agents write there');
  await act(async () => root.unmount());
  resetMemoryConnection();
  root = createRoot(host);
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 5, clientName: 'Agent MCR' });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain('Disconnect and connect again to register under a name of your own.');
});

it('looks for the default memory when a connection is first seen, and says what its absence means', async () => {
  vi.mocked(memoryApi.status).mockImplementation(async check => ({ ...base, state: 'connected', since: 5, defaultMemoryMissing: !!check }));
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(vi.mocked(memoryApi.status).mock.calls.map(c => c[0])).toEqual([false, true]);
  const notice = host.querySelector('.ui-notice');
  expect(notice?.textContent).toContain('No default memory');
  expect(notice?.textContent).toContain('Someone who manages the memory service can create mcr-agents there. Agent MCR looks again when this page is opened.');
  expect(notice?.textContent).not.toContain('memory console');
  expect(host.textContent).not.toContain('a call that names no memory goes to mcr-agents');
  // Focus looks again; the service keeps it to once a minute
  await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
  expect(vi.mocked(memoryApi.status).mock.lastCall?.[0]).toBe(true);
});

it('says nothing of the default memory while the service has not said it is missing', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 5 });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.querySelector('.ui-notice')).toBeNull();
});

const toggle = () => host.querySelector('input[aria-label="Use memory"]') as HTMLInputElement;
const addressField = () => host.querySelector('input[aria-label="Memory service address"]') as HTMLInputElement | null;
const typeInto = async (input: HTMLInputElement, text: string) => {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
  await act(async () => { setter.call(input, text); input.dispatchEvent(new Event('input', { bubbles: true })); });
};

it('shows only the switch on a fresh install, where memory is a preview that is off (MCR-246)', async () => {
  const fresh = { ...base, on: false, address: null, endpoint: '' };
  vi.mocked(memoryApi.status).mockResolvedValue(fresh);
  vi.mocked(memoryApi.switch).mockResolvedValue({ ...fresh, on: true });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain('One shared memory for every agent session Agent MCR starts, kept by a memory service you choose. While this is off, sessions get no memory server and Agent MCR connects to nothing.');
  // What happens to the agents' own notes (MCR-783)
  expect(host.textContent).toContain('sessions that get the memory server use the shared memory, and the notes Claude Code, Codex and Qwen Code keep for themselves are paused in them. If you set Qwen Code’s own memory settings yourself, yours win.');
  expect(host.querySelector('.hs-preview')?.textContent).toBe('Experimental');
  expect(toggle().checked).toBe(false);
  expect(addressField()).toBeNull();
  expect(host.querySelectorAll('button')).toHaveLength(0);
  expect(host.textContent).not.toContain('memory.teob.cc');
  // On: asks nothing more here, and shows the empty address field
  await act(async () => toggle().click()); await flush();
  expect(memoryApi.switch).toHaveBeenCalledWith(true);
  expect(toggle().checked).toBe(true);
  expect(addressField()!.value).toBe('');
  expect(addressField()!.placeholder).toBe(ADDRESS);
  expect(button().textContent).toBe('Connect…');
  expect(button().disabled).toBe(true);
});

it('takes the address the person enters, says what it cannot take, and signs in there', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, address: null, endpoint: '' });
  connectsTo({ ...base, state: 'connecting' });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.textContent).toContain('The MCP address your memory service gives you. Agent MCR signs in there in your browser.');
  for (const wrong of ['memory.example.com/mcp', 'http://memory.example.com/mcp', 'https://me@memory.example.com/mcp', 'https://memory.example.com/mcp#x',
    // Nothing the Connect dialog would show otherwise than it is used (review 17767 P3-5)
    'https://memory.example.com/mcp\u202E', 'https://memory\u200B.example.com/mcp', 'https://memory.ex\u00E4mple.com/mcp', 'https://memory.examp\u0435.com/mcp']) {
    await typeInto(addressField()!, wrong);
    expect(host.textContent).toContain(`Enter an https address, such as ${ADDRESS}.`);
    expect(button().disabled).toBe(true);
  }
  await typeInto(addressField()!, `${ADDRESS} `);
  expect(host.textContent).not.toContain('Enter an https address');
  await act(async () => button().click()); await flush();
  expect(memoryApi.connect).toHaveBeenCalledWith(undefined, ADDRESS);
  // While the sign-in is under way, and once connected, the address is the sign-in's
  expect(addressField()!.readOnly).toBe(true);
  expect(host.textContent).toContain(`${ADDRESS}. To use another address, disconnect first.`);
});

it('turns memory off from the switch while connected; the app asks first', async () => {
  vi.mocked(memoryApi.status).mockResolvedValue({ ...base, state: 'connected', since: 5 });
  vi.mocked(memoryApi.switch).mockResolvedValue({ ...base, on: false });
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(toggle().checked).toBe(true);
  expect(addressField()!.value).toBe(ADDRESS);
  expect(addressField()!.readOnly).toBe(true);
  await act(async () => toggle().click()); await flush();
  expect(memoryApi.switch).toHaveBeenCalledWith(false);
  expect(toggle().checked).toBe(false);
  expect(addressField()).toBeNull();
});

it('says that a service of an earlier build takes no address, and offers neither the switch nor a Connect', async () => {
  const { on: _, address: __, ...earlier } = base;
  vi.mocked(memoryApi.status).mockResolvedValue(earlier);
  await act(async () => root.render(<MemoryConnection/>)); await flush();
  expect(host.querySelector('.ui-notice')?.textContent).toContain('The background service is of an earlier build and does not take a memory address. It takes one after it restarts.');
  expect(toggle().disabled).toBe(true);
  expect(button().textContent).toBe('Connect…');
  expect(button().disabled).toBe(true);
});
