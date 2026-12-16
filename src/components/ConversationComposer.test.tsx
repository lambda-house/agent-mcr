// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import type { Hosted, Tracked } from '../utils/harness';
import type { ConversationDrafts } from './ConversationComposer';
import { LiveSession, type ReadingPlaces } from './LiveConversation';

vi.mock('@tauri-apps/api/core', async original => ({ ...await original<object>(), invoke: vi.fn() }));
const focus = vi.fn();
const read = vi.mocked(invoke);
const drafts: ConversationDrafts = new Map();
const places: ReadingPlaces = new Map();
let host: HTMLElement;
let root: Root;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  drafts.clear();
  places.clear();
  focus.mockClear();
  read.mockReset().mockImplementation(async (_, args) => ({
    ...args, revision: 'r', reset: true, events: [], hasOlder: false, hasNewer: false,
  }));
});
afterEach(() => {
  act(() => root.unmount());
  vi.useRealTimers();
  host.remove();
  expect(read.mock.calls.every(([command]) => command === 'live_conversation')).toBe(true);
});

function show(changes: Partial<Tracked> = {}, id = 'one', granted = true, linked = false, offered = true) {
  const session = { id, harness: { profile: 'codex', state: 'idle', agentSession: 'a', ...changes } } as Hosted;
  act(() => root.render(<LiveSession key={id} session={session} granted={granted} linked={linked} offered={offered}
    focusTerminal={focus} places={places} drafts={drafts}>
    {() => <textarea className="pty" defaultValue="already typed"/>}
  </LiveSession>));
}
const editor = () => host.querySelector<HTMLTextAreaElement>('.hs-composer textarea')!;
const pty = () => host.querySelector<HTMLTextAreaElement>('.pty')!;
function click(label: string) {
  const button = [...host.querySelectorAll('button')].find(el => (el.getAttribute('aria-label') ?? el.textContent) === label)!;
  act(() => button.click());
}
async function open() {
  await act(async () => click('Conversation'));
}
function type(text: string) {
  editor().value = text;
  act(() => { editor().dispatchEvent(new InputEvent('input', { bubbles: true })); });
}

it.each<Partial<Tracked>>([
  { attention: { kind: 'permission', text: 'Allow?', since: 2 } },
  { attention: { kind: 'assessment', text: 'Choose a plan', since: 2 } },
  { state: 'waiting' },
  { draft: true },
])('reveals Terminal without redirecting typing after validation %o', async changes => {
  show();
  await open();
  const input = editor();
  expect(document.activeElement).toBe(input);
  type('unfinished');
  input.setSelectionRange(2, 4);
  show(changes);
  expect(pty().closest('[inert]')).toBeNull();
  expect(document.activeElement).toBe(input);
  expect([input.selectionStart, input.selectionEnd]).toEqual([2, 4]);
  expect(input.value).toBe('unfinished');
  expect(pty().value).toBe('already typed');
  expect(focus).not.toHaveBeenCalled();
  show();
  expect(pty().closest('[inert]')).toBeNull();
});

it('reveals a new permission even when a question was already visible', async () => {
  show({ state: 'waiting' });
  await open();
  type('draft');
  show({ state: 'waiting', attention: { kind: 'permission', text: 'Allow?', since: 3 } });
  expect(pty().closest('[inert]')).toBeNull();
  expect(document.activeElement).toBe(editor());
  expect(editor().value).toBe('draft');
});

it('keeps multiline paste, Enter and repeated handoff local', async () => {
  show();
  const terminal = pty();
  await open();
  const input = editor();
  input.dispatchEvent(new ClipboardEvent('paste', { bubbles: true }));
  type('/clear\nsecond line\n');
  for (const metaKey of [true, false]) input.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key: 'Enter', metaKey }));
  expect(terminal.closest('[inert]')).toBeTruthy();
  const review = host.querySelector<HTMLButtonElement>('.hs-composer button')!;
  act(() => { review.click(); review.click(); });
  expect(terminal.closest('[inert]')).toBeNull();
  expect(document.activeElement).toBe(input);
  click('Select draft');
  expect(input.selectionEnd).toBe(input.value.length);
  expect(pty()).toBe(terminal);
  expect(terminal.value).toBe('already typed');
  expect(focus).not.toHaveBeenCalled();
  click('Terminal');
  expect(focus).toHaveBeenCalledOnce();
  await open();
  expect(editor().value).toBe('/clear\nsecond line\n');
});

const offer = (offered: boolean) => show({}, 'one', true, false, offered);

it('goes back to the terminal when the view is switched off while open, and keeps its draft with a notice (MCR-567)', async () => {
  const notice = () => host.querySelector('.hs-draft-kept');
  const views = () => host.querySelector('[aria-label="Session view"]');
  offer(false);
  expect([views(), notice()]).toEqual([null, null]);
  const terminal = pty();
  offer(true);
  expect(views()).not.toBeNull();
  // Open, with nothing written: back to the terminal, and nothing to tell
  await open();
  expect(terminal.closest('[inert]')).not.toBeNull();
  offer(false);
  expect([views(), notice(), editor(), host.querySelector('.hs-conversation')]).toEqual([null, null, null, null]);
  expect(terminal.closest('[inert]')).toBeNull();
  // Switched on again: the switch is back, the terminal stays until asked
  offer(true);
  expect(terminal.closest('[inert]')).toBeNull();
  await open();
  type('not sent yet');
  expect(notice()).toBeNull();
  offer(false);
  expect([views(), editor()]).toEqual([null, null]);
  expect(notice()!.textContent).toBe('The Conversation view is off. Your draft is kept while this window is open: switch the view on in Settings → Features to see it.');
  // The same terminal, its line as it was, and no keyboard taken to it
  expect(pty()).toBe(terminal);
  expect(terminal.closest('[inert]')).toBeNull();
  expect(terminal.value).toBe('already typed');
  expect(document.activeElement).not.toBe(terminal);
  expect(focus).not.toHaveBeenCalled();
  // Another session has no draft; without the grant the draft is not spoken of
  show({}, 'two', true, false, false);
  expect(notice()).toBeNull();
  show({}, 'one', false, false, false);
  expect(notice()).toBeNull();
  offer(true);
  expect(notice()).toBeNull();
  await open();
  expect(editor().value).toBe('not sent yet');
});

it('isolates drafts across resume, /clear, switch, provider, foreign, revoke, exit and links', async () => {
  show();
  await open();
  type('original');
  show({ formerIds: ['one'] }, 'resumed');
  await open();
  expect(editor().value).toBe('');
  type('another');
  show();
  await open();
  expect(editor().value).toBe('original');
  show({ agentSession: 'after-clear' });
  expect(editor()).toBeNull();
  await open();
  expect(editor().value).toBe('');
  show({ profile: 'claude' });
  await open();
  expect(editor().value).toBe('');
  for (const hide of [() => show({ foreign: '' }), () => show({}, 'one', false),
    () => show({ state: 'exited' }), () => show({}, 'one', true, true)]) {
    show();
    await open();
    expect(editor().value).toBe('original');
    hide();
    expect(editor()).toBeNull();
    expect(pty().closest('[inert]')).toBeNull();
  }
  show({}, 'resumed');
  await open();
  expect(editor().value).toBe('another');
});

const permission = { kind: 'permission', text: 'Allow?', since: 1 } as const;

it('reveals permission before the first character and keeps focus through typing', async () => {
  show();
  await open();
  const input = editor();
  show({ attention: permission });
  expect(pty().closest('[inert]')).toBeNull();
  expect(host.textContent).toContain('Allow?');
  type('hello');
  expect(document.activeElement).toBe(input);
  expect(pty().closest('[inert]')).toBeNull();
  expect(pty().value).toBe('already typed');
});

it('keeps Terminal visible when restoring a draft under a waiting prompt', async () => {
  show();
  await open();
  type('draft');
  click('Terminal');
  show({ state: 'waiting' });
  await open();
  expect(pty().closest('[inert]')).toBeNull();
  expect(editor().value).toBe('draft');
  expect(document.activeElement).toBe(editor());
});

function pendingRead() {
  let reject!: () => void;
  read.mockReturnValueOnce(new Promise((_, fail) => { reject = () => fail(new Error('denied')); }));
  return async () => { await act(async () => reject()); };
}

it('blocks review during the first read and handles a denial after a prompt reveals Terminal', async () => {
  const deny = pendingRead();
  show();
  click('Conversation');
  expect(editor()).toBeNull();
  expect(host.textContent).not.toContain('Review in Terminal');
  show({ attention: permission });
  expect(pty().closest('[inert]')).toBeNull();
  await deny();
  expect(host.textContent).toContain('Transcript unavailable');
  expect(editor()).toBeNull();
});

it('withholds drafts across repeated denials and wrong identity until the binding is verified', async () => {
  show({}, 'other');
  await open();
  type('unrelated');
  show();
  await open();
  type('private');
  click('Terminal');
  read.mockRejectedValueOnce(new Error('revoked'));
  await open();
  expect(editor()).toBeNull();
  const deny = pendingRead();
  click('Conversation');
  expect(editor()).toBeNull();
  expect(host.textContent).not.toContain('Review in Terminal');
  await deny();
  expect(editor()).toBeNull();
  expect(pty().closest('[inert]')).toBeNull();
  read.mockResolvedValueOnce({ sessionId: 'other', provider: 'codex', id: 'a', revision: 'r', reset: true, events: [] });
  await open();
  expect(editor()).toBeNull();
  await open();
  expect(editor().value).toBe('private');
  show({}, 'other');
  await open();
  expect(editor().value).toBe('unrelated');
});

it.each([true, false])('enforces a denied poll during review, pending before handoff %s', async before => {
  vi.useFakeTimers();
  show();
  await open();
  type('keep');
  editor().setSelectionRange(1, 3);
  const deny = pendingRead();
  const poll = () => act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  if (before) await poll();
  click('Review in Terminal');
  if (!before) await poll();
  expect(read).toHaveBeenCalledTimes(2);
  expect([editor().selectionStart, editor().selectionEnd]).toEqual([1, 3]);
  await deny();
  expect(editor()).toBeNull();
  expect(host.textContent).toContain('Transcript unavailable');
  expect(pty().closest('[inert]')).toBeNull();
  await open();
  expect(editor().value).toBe('keep');
});

it('rechecks after hiding review and leaves focus in another pane on delayed success', async () => {
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  try {
    show();
    await open();
    type('saved');
    click('Review in Terminal');
    hidden.mockReturnValue(true);
    act(() => document.dispatchEvent(new Event('visibilitychange')));
    expect(editor()).toBeNull();
    let resolve!: (page: unknown) => void;
    read.mockReturnValueOnce(new Promise(done => { resolve = done; }));
    hidden.mockReturnValue(false);
    act(() => document.dispatchEvent(new Event('visibilitychange')));
    expect(editor()).toBeNull();
    const other = document.createElement('input');
    host.appendChild(other);
    other.focus();
    await act(async () => resolve({ sessionId: 'one', provider: 'codex', id: 'a', revision: 'r', reset: true, events: [] }));
    expect(editor().value).toBe('saved');
    expect(document.activeElement).toBe(other);
    expect(pty().closest('[inert]')).toBeNull();
  } finally { hidden.mockRestore(); }
});

it.each([false, true])('reveals terminal input during pending validation, restoring a draft %s', async restoring => {
  show();
  if (restoring) {
    await open();
    type('local draft');
    click('Terminal');
  }
  let resolve!: (page: unknown) => void;
  read.mockReturnValueOnce(new Promise(done => { resolve = done; }));
  click('Conversation');
  expect(pty().closest('[inert]')).toBeTruthy();
  show({ draft: true });
  expect(pty().closest('[inert]')).toBeNull();
  expect(editor()).toBeNull();
  await act(async () => resolve({ sessionId: 'one', provider: 'codex', id: 'a', revision: 'r', reset: true, events: [] }));
  expect(pty().closest('[inert]')).toBeNull();
  expect(host.textContent).toContain('unsent input');
  expect(pty().value).toBe('already typed');
  expect(editor().value).toBe(restoring ? 'local draft' : '');
  expect(document.activeElement).toBe(editor());
  expect(focus).toHaveBeenCalledTimes(restoring ? 1 : 0); // Only the explicit Terminal click.
  show();
  expect(pty().closest('[inert]')).toBeNull();
});

it('keeps existing terminal input visible through denial and validated draft restore', async () => {
  show();
  await open();
  type('saved');
  click('Terminal');
  show({ draft: true });
  const deny = pendingRead();
  click('Conversation');
  expect(pty().closest('[inert]')).toBeNull();
  expect(editor()).toBeNull();
  await deny();
  expect(editor()).toBeNull();
  expect(host.textContent).toContain('Transcript unavailable');
  await open();
  expect(pty().closest('[inert]')).toBeNull();
  expect(editor().value).toBe('saved');
  expect(pty().value).toBe('already typed');
});
