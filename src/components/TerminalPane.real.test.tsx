// @vitest-environment happy-dom
// The pane on a real terminal (review 17086): xterm's own parser and write
// queue, from @xterm/headless, behind the few DOM methods the pane calls. The
// other pane tests use a synchronous stand-in, which hides what is queued.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Terminal as Headless } from '@xterm/headless';
import LiveWorkspace from './LiveWorkspace';
import * as conversation from '../utils/liveConversation';
import TerminalPane, { keep } from './TerminalPane';
import { harnessApi, type Hosted, type Tracked } from '../utils/harness';
import { useFeatures } from '../utils/features';
import { MAX_KEPT } from '../utils/terminalKeep';
import { useSessionsLayout } from '../sessionsLayout';
import { attachCounts, attachKind, attachLine, attachTitle } from '../utils/attachCount';

const made = vi.hoisted(() => ({ terms: [] as unknown[] }));
vi.mock('@xterm/xterm', async () => {
  const { Terminal: Real } = await import('@xterm/headless');
  class Terminal extends Real {
    element?: HTMLElement;
    textarea?: HTMLTextAreaElement;
    constructor(options: ConstructorParameters<typeof Real>[0]) { super({ ...options, allowProposedApi: true }); made.terms.push(this); }
    // A textarea that takes the keyboard, as xterm's does
    open(parent: HTMLElement) { this.element = document.createElement('div'); this.textarea = document.createElement('textarea'); this.element.appendChild(this.textarea); parent.appendChild(this.element); }
    onKey() { return { dispose() {} }; }
    registerLinkProvider() { return { dispose() {} }; }
    registerDecoration() { return undefined; }
    onRender() { return { dispose() {} }; }
    attachCustomKeyEventHandler() {} attachCustomWheelEventHandler() {}
    focus() { this.textarea?.focus(); }
    refresh() {}
    hasSelection() { return false; }
    getSelection() { return ''; }
  }
  return { Terminal };
});
vi.mock('@xterm/addon-fit', () => ({ FitAddon: class { activate() {} fit() {} dispose() {} } }));
vi.mock('@xterm/xterm/css/xterm.css', () => ({}));
vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: {
  attach: vi.fn(), detach: vi.fn(), resize: vi.fn(() => Promise.resolve()), input: vi.fn(), saveImage: vi.fn(),
  status: vi.fn(), listSince: vi.fn(), resumable: vi.fn(),
} }));
vi.mock('../utils/tauri', async importOriginal => ({ ...await importOriginal<object>(), isTauri: () => true }));

type On = { start: (from: number | null, replay?: number | null) => void; data: (bytes: Uint8Array) => void };
let views: { id: string; since: number | null; on: On }[] = [];
let root: Root; let host: HTMLDivElement;
const bytes = (text: string) => new TextEncoder().encode(text);
const frame = async () => { await act(async () => { await new Promise(resolve => requestAnimationFrame(() => resolve(null))); }); };
/** Every write queued so far parsed, and the pane's callbacks run */
const parsed = async () => { await act(async () => { await Promise.all((made.terms as Headless[]).map(t => new Promise<void>(resolve => t.write('', resolve)))); await new Promise(r => setTimeout(r, 0)); }); };
const show = async (id: string) => { await act(async () => root.render(<TerminalPane id={id} active focusOnMount/>)); await frame(); };
const hide = async () => { await act(async () => root.render(<div/>)); };
const lines = (t: Headless) => { const b = t.buffer.active; const out: string[] = []; for (let y = 0; y < b.length; y++) { const l = b.getLine(y)?.translateToString(true) ?? ''; if (l) out.push(l); } return out; };
const last = () => made.terms[made.terms.length - 1] as Headless;
/** The replacement must accept the first replay without another attach. */
const answer = async (text: string, from: number | null) => {
  const count = views.length;
  const { on } = views[count - 1];
  await act(async () => { on.start(from); on.data(bytes(text)); });
  await frame();
  expect(views).toHaveLength(count);
  await parsed();
};

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  if (!('ResizeObserver' in globalThis)) Object.assign(globalThis, { ResizeObserver: class { observe() {} disconnect() {} } });
  keep.protect(new Set()); keep.retain(new Set()); made.terms = []; views = [];
  // Live's layout is kept per viewer: each test starts from the first one
  useSessionsLayout.getState().reset('live');
  vi.mocked(harnessApi.input).mockReset().mockResolvedValue(undefined);
  let handle = 0;
  vi.mocked(harnessApi.attach).mockImplementation((id, since, on) => { views.push({ id, since, on }); return Promise.resolve(++handle); });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); vi.unstubAllGlobals(); vi.restoreAllMocks(); useFeatures.setState({ status: null }); });

describe('Enter in a visible terminal with no attached input stream', () => {
  it('reaches the session during attach', async () => {
    let attached!: (handle: number) => void;
    vi.mocked(harnessApi.attach).mockImplementationOnce(() => new Promise(resolve => { attached = resolve; }));
    await show('opening');
    await act(async () => { last().input('\r', true); });
    expect(harnessApi.input).not.toHaveBeenCalled();
    await act(async () => { attached(17); });
    expect(harnessApi.input).toHaveBeenCalledExactlyOnceWith(17, '\r');
  });

  it('drops Down Down Enter while attaching and sends the next Enter', async () => {
    let attached!: (handle: number) => void;
    vi.mocked(harnessApi.attach).mockImplementationOnce(() => new Promise(resolve => { attached = resolve; }));
    await show('opening');
    await act(async () => {
      last().input('\x1b[B', true);
      last().input('\x1b[B', true);
      last().input('\r', true);
    });
    await act(async () => { attached(17); });
    expect(harnessApi.input).not.toHaveBeenCalled();
    // The Enter that ended the lost keys says it was not sent (MCR-354)
    expect(host.querySelector('[role="status"]')?.textContent).toBe('Keys were dropped, so that Enter was not sent. Check the prompt, then press Enter again.');
    await act(async () => { last().input('\r', true); });
    expect(harnessApi.input).toHaveBeenCalledExactlyOnceWith(17, '\r');
    expect(host.querySelector('[role="status"]')).toBeNull();
  });

  it('reaches the session when the input stream was detached', async () => {
    await show('detached');
    vi.mocked(harnessApi.input).mockRejectedValueOnce('The terminal is detached');
    await act(async () => { last().input('\r', true); });
    expect(views.map(view => view.id)).toEqual(['detached', 'detached']);
    expect(vi.mocked(harnessApi.input).mock.calls).toEqual([[1, '\r'], [2, '\r']]);
  });

  it('drops Enter after a failed key and sends the retyped sequence', async () => {
    await show('detached');
    let lost!: (error: string) => void;
    vi.mocked(harnessApi.input).mockImplementationOnce(() => new Promise((_, reject) => { lost = reject; }));
    await act(async () => {
      last().input('\x1b[B', true);
      last().input('\r', true);
    });
    await act(async () => { lost('The terminal is detached'); });
    expect(vi.mocked(harnessApi.input).mock.calls).toEqual([[1, '\x1b[B']]);
    await act(async () => {
      last().input('\x1b[B', true);
      last().input('\r', true);
    });
    expect(vi.mocked(harnessApi.input).mock.calls).toEqual([[1, '\x1b[B'], [2, '\x1b[B'], [2, '\r']]);
  });

  it('guards the replacement Enter when reconnect drops a queued key', async () => {
    await show('detached');
    let lost!: (error: string) => void;
    vi.mocked(harnessApi.input).mockImplementationOnce(() => new Promise((_, reject) => { lost = reject; }));
    await act(async () => {
      last().input('\r', true);
      last().input('\x1b[B', true);
    });
    await act(async () => { lost('The terminal is detached'); });
    expect(views.map(view => view.id)).toEqual(['detached', 'detached']);
    await act(async () => { last().input('\r', true); });
    expect(vi.mocked(harnessApi.input).mock.calls).toEqual([[1, '\r']]);
    await act(async () => { last().input('\r', true); });
    expect(vi.mocked(harnessApi.input).mock.calls).toEqual([[1, '\r'], [2, '\r']]);
  });

  it('retries Enter when the preceding key reached the session', async () => {
    await show('detached');
    vi.mocked(harnessApi.input).mockResolvedValueOnce(undefined).mockRejectedValueOnce('The terminal is detached');
    await act(async () => {
      last().input('\x1b[B', true);
      last().input('\r', true);
    });
    expect(vi.mocked(harnessApi.input).mock.calls).toEqual([[1, '\x1b[B'], [1, '\r'], [2, '\r']]);
  });

  it('does not keep retrying Enter if the replacement stream is detached', async () => {
    await show('detached');
    vi.mocked(harnessApi.input).mockRejectedValue('The terminal is detached');
    await act(async () => { last().input('\r', true); });
    expect(vi.mocked(harnessApi.input).mock.calls).toEqual([[1, '\r'], [2, '\r']]);
    expect(host.querySelector('[role="status"]')?.textContent).toBe('The terminal is detached');
  });

  it('drops a pending Enter when the pane is hidden before it attaches', async () => {
    let attached!: (handle: number) => void;
    vi.mocked(harnessApi.attach).mockImplementationOnce(() => new Promise(resolve => { attached = resolve; }));
    await show('opening');
    await act(async () => { last().input('\r', true); });
    await hide();
    await act(async () => { attached(17); });
    expect(harnessApi.detach).toHaveBeenCalledWith(17);
    expect(harnessApi.input).not.toHaveBeenCalled();
  });

  it('cancels writes still queued when the pane detaches on hide', async () => {
    await show('hidden');
    let written!: () => void;
    vi.mocked(harnessApi.input).mockImplementationOnce(() => new Promise(resolve => { written = resolve; }));
    await act(async () => {
      last().input('a', true);
      last().input('b', true);
      last().input('\r', true);
    });
    await hide();
    await act(async () => { written(); });
    expect(harnessApi.input).toHaveBeenCalledExactlyOnceWith(1, 'a');
    expect(harnessApi.detach).toHaveBeenCalledWith(1);
  });
});

it('keeps the selected terminal focused when a different pane mounts', async () => {
  const panes = (second: boolean) => <><TerminalPane id="selected" active focusOnMount/>{second && <TerminalPane id="another" active/>}</>;
  await act(async () => root.render(panes(false)));
  await frame();
  const selected = host.querySelector('textarea');
  expect(document.activeElement).toBe(selected);
  await act(async () => root.render(panes(true)));
  await frame();
  expect(host.querySelectorAll('textarea')).toHaveLength(2);
  expect(document.activeElement).toBe(selected);
});

const offerConversation = (on: boolean) => useFeatures.setState({ status: { preset: 'beta', chosen: true, features: [{ id: 'conversation-view', channel: 'beta', label: '', summary: '', on, inUse: false, own: null }] } });
/** Live with one session that has a conversation, its Conversation view offered */
async function showReading(provider: 'claude' | 'codex', attention: Tracked['attention']) {
  offerConversation(true);
  const session: Hosted = { id: 'reading', pid: 7, argv: [], cwd: '/work/repo', started: 1, cols: 80, rows: 24,
    title: 'Reading', exit: null, meta: { profile: provider },
    harness: { profile: provider, name: '', state: attention ? 'waiting' : 'idle', since: 1, precise: true, agentSession: 'chat',
      attention, lastMessage: null } };
  vi.mocked(harnessApi.status).mockResolvedValue({ runner: { protocol: 1, pid: 8, version: 'test', exe: '/x' }, profiles: [], home: '/work' });
  vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: 'reading', sessions: [session] });
  vi.mocked(harnessApi.resumable).mockResolvedValue([]);
  vi.mocked(harnessApi.detach).mockClear();
  vi.spyOn(conversation, 'readPage').mockResolvedValue({ sessionId: 'reading', provider, id: 'chat', revision: 'r',
    reset: true, events: [], hasNewer: false, hasOlder: false });
  vi.stubGlobal('IntersectionObserver', class {
    constructor(private callback: (entries: Partial<IntersectionObserverEntry>[]) => void) {}
    observe() { this.callback([{ isIntersecting: true, intersectionRect: new DOMRect(0, 0, 640, 400) }]); }
    unobserve() {}
    disconnect() {}
    takeRecords() { return []; }
  });
  await act(async () => root.render(<LiveWorkspace active sessionAccess recentDirectories={[]}/>));
}
const click = async (selector: string) => { await act(async () => host.querySelector<HTMLButtonElement>(selector)!.click()); };

it.each(['claude', 'codex'] as const)('keeps the %s terminal attached and input intact through Conversation and prompt handoff', async provider => {
  await showReading(provider, { kind: 'permission', text: 'Allow?', since: 1 });
  await click('button.hs-item');
  await frame();
  await answer('before\r\n', 0);
  const term = last();
  const textarea = host.querySelector('textarea')!;
  textarea.focus();
  await act(async () => term.input('draft', true));
  await click('.hs-view-switch button:nth-child(2)');
  // A pending permission keeps the attached terminal visible, but opening
  // Conversation must move typing away from its prompt.
  expect(document.activeElement).toBe(host.querySelector('.hs-composer textarea'));
  expect(textarea.closest('[inert]')).toBeNull();
  await act(async () => views[0].on.data(bytes('during\r\n')));
  await parsed();
  await click('.hs-handoff');
  await frame();
  expect(document.activeElement).toBe(textarea);
  expect(lines(term)).toEqual(['before', 'during']);
  expect(views).toHaveLength(1);
  expect(made.terms).toEqual([term]);
  expect(harnessApi.detach).not.toHaveBeenCalled();
  expect(harnessApi.input).toHaveBeenCalledExactlyOnceWith(1, 'draft');
});

it('gives the pane back to the same attached terminal when the Conversation view is switched off while open (MCR-567)', async () => {
  await showReading('claude', null);
  await click('button.hs-item');
  await frame();
  await answer('before\r\n', 0);
  const term = last();
  const textarea = host.querySelector('textarea')!;
  await act(async () => term.input('unsent', true));
  await click('.hs-view-switch button:nth-child(2)');
  const editor = host.querySelector<HTMLTextAreaElement>('.hs-composer textarea')!;
  editor.value = 'a draft';
  act(() => { editor.dispatchEvent(new InputEvent('input', { bubbles: true })); });
  expect(textarea.closest('[inert]')).not.toBeNull();
  await act(async () => offerConversation(false));
  await frame();
  expect(host.querySelector('.hs-view-switch, .hs-composer, .hs-conversation')).toBeNull();
  expect(host.querySelector('.hs-draft-kept')).not.toBeNull();
  expect(textarea.isConnected).toBe(true);
  expect(textarea.closest('[inert]')).toBeNull();
  await act(async () => views[0].on.data(bytes('after\r\n')));
  await parsed();
  expect(lines(term)).toEqual(['before', 'after']);
  expect(views).toHaveLength(1);
  expect(made.terms).toEqual([term]);
  expect(harnessApi.detach).not.toHaveBeenCalled();
  // Only what was typed before: nothing is typed, sent or cleared by the switch
  expect(harnessApi.input).toHaveBeenCalledExactlyOnceWith(1, 'unsent');
});

it('detaches zero-height and clipped panes, drops late frames, and reuses the xterm', async () => {
  const session: Hosted = { id: 'geometry', pid: 7, argv: [], cwd: '/work/repo', started: 1, cols: 80, rows: 24,
    title: 'Geometry test', lastOutput: 1, exit: null, meta: {} };
  vi.mocked(harnessApi.status).mockResolvedValue({ runner: { protocol: 1, pid: 8, version: 'test', exe: '/x' }, profiles: [], home: '/work' });
  vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: 'geometry', sessions: [session] });
  vi.mocked(harnessApi.resumable).mockResolvedValue([]);
  vi.mocked(harnessApi.detach).mockClear();
  const rect = (height: number) => new DOMRect(0, 0, 640, height);
  let resize = (_height: number) => {};
  let intersect = (_height: number) => {};
  vi.stubGlobal('ResizeObserver', class {
    constructor(private callback: (entries: Partial<ResizeObserverEntry>[]) => void) {}
    // The session pane's body is what Live observes (its kept-alive pane holds the terminal)
    observe(el: Element) { if (el.classList.contains('hs-pane-body')) resize = height => this.callback([{ contentRect: rect(height) }]); }
    disconnect() {}
  });
  vi.stubGlobal('IntersectionObserver', class {
    constructor(private callback: (entries: Partial<IntersectionObserverEntry>[]) => void) {}
    observe() { intersect = height => this.callback([{ isIntersecting: true, intersectionRect: rect(height) }]); }
    unobserve() {}
    disconnect() {}
    takeRecords() { return []; }
  });
  await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>));
  await act(async () => host.querySelector<HTMLButtonElement>('button.hs-item')!.click());
  await act(async () => { resize(0); intersect(0); });
  expect(views).toHaveLength(0);
  await act(async () => { resize(400); intersect(400); });
  expect(views).toHaveLength(1);
  const term = last();
  const shown = bytes('shown\r\n');
  const background = bytes('background\r\n');
  await act(async () => { views[0].on.start(0); views[0].on.data(shown); });
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
  await act(async () => { document.dispatchEvent(new Event('visibilitychange')); resize(0); intersect(0); views[0].on.data(background); });
  await parsed();
  expect(lines(term)).toEqual(['shown', 'background']);
  expect(harnessApi.detach).not.toHaveBeenCalled();
  hidden.mockReturnValue(false);
  await act(async () => { document.dispatchEvent(new Event('visibilitychange')); resize(400); intersect(400); });
  expect(views).toHaveLength(1);

  await act(async () => intersect(0));
  expect(vi.mocked(harnessApi.detach).mock.calls).toEqual([[1]]);
  expect(keep.ids).toContain(session.id);
  const write = vi.spyOn(term, 'write');
  act(() => views[0].on.data(bytes('late clipped frame\r\n')));
  expect(write).not.toHaveBeenCalled();

  await act(async () => intersect(400));
  expect(views).toHaveLength(2);
  const offset = shown.length + background.length;
  expect(views[1].since).toBe(offset);
  expect(made.terms).toEqual([term]);
  await act(async () => { views[1].on.start(offset); views[1].on.data(bytes('resumed\r\n')); });
  await parsed();
  expect(lines(term)).toEqual(['shown', 'background', 'resumed']);

  await act(async () => resize(0));
  expect(vi.mocked(harnessApi.detach).mock.calls).toEqual([[1], [2]]);
  write.mockClear();
  act(() => views[1].on.data(bytes('late zero-height frame\r\n')));
  expect(write).not.toHaveBeenCalled();
});

describe('a pane on a real terminal (review 17086)', () => {
  it('brings a terminal pushed out of the keep back from the runner replay, whole, also when its last frame ended inside an escape sequence', async () => {
    await show('a');
    // The last frame stops in the middle of a colour sequence; the rest is still on its way when the pane is let go
    act(() => { views[0].on.start(0); views[0].on.data(bytes('hello \x1b[3')); });
    await hide();
    for (const id of ['b', 'c', 'd', 'e'].slice(0, MAX_KEPT)) { await show(id); await hide(); await parsed(); }
    await parsed();
    // Shown again; the runner answers whatever it is asked, as the real one does: from the offset, or all it holds
    await show('a');
    const asked = views[views.length - 1];
    const all = bytes('hello \x1b[31mred\x1b[0m\r\n');
    act(() => {
      const from = asked.since !== null && asked.since <= all.length ? asked.since : 0;
      asked.on.start(from); asked.on.data(all.slice(from));
    });
    await parsed();
    // Not "hello 1mred": the colour sequence is read whole, and nothing is shown twice
    expect(lines(last())).toEqual(['hello red']);
    expect(asked.since).toBeNull();
  });

  it('leaves none of a pushed-out terminal\'s contents before the replay when the runner cannot go on', async () => {
    await show('a');
    act(() => { views[0].on.start(0); views[0].on.data(bytes('old line\r\n')); });
    await hide(); await parsed();
    for (const id of ['b', 'c', 'd', 'e'].slice(0, MAX_KEPT)) { await show(id); await hide(); await parsed(); }
    await show('a');
    const asked = views[views.length - 1];
    // The runner holds nothing from where 'a' was: it starts its scrollback further on
    act(() => { asked.on.start(5_000_000); asked.on.data(bytes('new line\r\n')); });
    await parsed();
    expect(lines(last())).toEqual(['new line']);
  });

  it('leaves no older byte when the runner cannot go on from where a kept terminal was', async () => {
    await show('a');
    act(() => { views[0].on.start(0); views[0].on.data(bytes('old line\r\n')); });
    await hide();
    await parsed();
    await show('a');
    expect(views[views.length - 1].since).toBe(10);
    // The runner holds nothing from offset 10: it starts its scrollback further on
    await answer('new line\r\n', 5_000_000);
    expect(lines(last())).toEqual(['new line']);
  });

  it('lets Enter through when a key in flight succeeds during replay replacement', async () => {
    await show('a');
    act(() => { views[0].on.start(0); views[0].on.data(bytes('old line\r\n')); });
    await hide();
    await parsed();
    await show('a');
    let written!: () => void;
    vi.mocked(harnessApi.input).mockImplementationOnce(() => new Promise(resolve => { written = resolve; }));
    await act(async () => { last().input('a', true); });
    const kept = last();
    await act(async () => { views[1].on.start(5_000_000); });
    expect(last()).toBe(kept);
    await act(async () => { written(); });
    expect(last()).not.toBe(kept);
    await act(async () => { last().input('\r', true); });
    expect(vi.mocked(harnessApi.input).mock.calls).toEqual([[2, 'a'], [2, '\r']]);
  });

  it('shows a replay whole after a kept terminal stopped inside an escape sequence (review 17088)', async () => {
    await show('a');
    // The last bytes the pane had leave xterm's parser inside a colour sequence
    act(() => { views[0].on.start(0); views[0].on.data(bytes('x\x1b[3')); });
    await hide();
    await parsed();
    await show('a');
    // The runner can no longer go on from there: what it holds starts further on
    await answer('new line\r\n', 5_000_000);
    // Not "ew line": no unfinished sequence of the old terminal eats the replay's first bytes
    expect(lines(last())).toEqual(['new line']);
  });

  it('hands a legacy replay without an offset to a fresh terminal on the same view', async () => {
    await show('a');
    act(() => { views[0].on.start(null); views[0].on.data(bytes('old line\r\n')); });
    await hide(); await parsed();
    await show('a');
    await answer('old line\r\nnew line\r\n', null);
    expect(lines(last())).toEqual(['old line', 'new line']);
  });

  it('detaches a transferred view if the pane closes before using its replay', async () => {
    await show('a');
    act(() => { views[0].on.start(0); views[0].on.data(bytes('old line\r\n')); });
    await hide(); await parsed();
    await show('a');
    vi.mocked(harnessApi.detach).mockClear();
    await act(async () => {
      views[1].on.start(5_000_000);
      root.render(<div/>);
      views[1].on.data(bytes('on its way\r\n'));
    });
    expect(views).toHaveLength(2);
    expect(vi.mocked(harnessApi.detach).mock.calls).toEqual([[2]]);
  });

  it('gives the keyboard to the new terminal when it replaces one that had it (review 17090)', async () => {
    await show('a');
    act(() => { views[0].on.start(0); views[0].on.data(bytes('old line\r\n')); });
    await hide();
    await parsed();
    await show('a');
    // Shown again, the kept terminal has the keyboard
    const kept = last();
    expect(document.activeElement).toBe((kept as unknown as { textarea: HTMLElement }).textarea);
    // The runner cannot go on from its offset: a new terminal replaces it, and the person can type on
    await answer('new line\r\n', 5_000_000);
    await frame();
    const now = last();
    expect(now).not.toBe(kept);
    expect(document.activeElement).toBe((now as unknown as { textarea: HTMLElement }).textarea);
  });

  it('does not keep the terminal of a session that left the list while its last bytes were being parsed (review 17088)', async () => {
    // Its own session id: the keep remembers for good which sessions left the list
    keep.retain(new Set(['left']));
    await show('left');
    // Enough output that xterm is still parsing it, in slices, when the pane is let go
    const lots = bytes('queued line of an agent at work\r\n'.repeat(60_000));
    act(() => { views[0].on.start(0); views[0].on.data(lots); });
    // Hidden with its bytes still queued; the list lets the session go before xterm has parsed them
    await act(async () => { root.render(<div/>); });
    keep.retain(new Set());
    await parsed();
    expect(keep.ids).toEqual([]);
  });

  it('shows every line once when it is shown again before what it had was parsed', async () => {
    await show('a');
    const term = last();
    const queued = bytes('\x1b[?2004hone\r\ntwo\r\n');
    act(() => { views[0].on.start(0); views[0].on.data(queued); });
    // Hidden and shown again at once: the first terminal's bytes are still queued
    await hide();
    await show('a');
    const asked = views[views.length - 1];
    expect(asked.since).toBe(queued.length);
    expect(last()).toBe(term);
    act(() => { asked.on.start(queued.length); asked.on.data(bytes('three\r\n')); });
    await parsed();
    expect(lines(last())).toEqual(['one', 'two', 'three']);
    expect(term.modes.bracketedPasteMode).toBe(true);
    // The first terminal is not kept beside the one shown
    await hide(); await parsed();
    expect(keep.ids).toEqual(['a']);
  });
});

describe('the attach counter of a pane (MCR-155)', () => {
  // The runner as it answers: from `since` when it still holds it, else from where its ring starts,
  // and says how many of the bytes it writes are replay
  const ring = (all: string, start = 0) => (asked: { since: number | null; on: On }) => {
    const ok = asked.since !== null && asked.since >= start && asked.since <= start + all.length;
    const from = ok ? asked.since! : start;
    const replay = all.slice(from - start);
    act(() => { asked.on.start(from, replay.length); asked.on.data(bytes(replay)); });
    return from;
  };
  const counted = (id: string) => { const c = attachCounts.get(id)!; return { kind: attachKind(c), since: c.since, from: c.from, said: c.said, replay: c.replay, done: c.done }; };

  it('counts a fresh attach as the whole ring, and live output after it as no replay', async () => {
    await show('fresh-1');
    ring('one\r\ntwo\r\n')(views[0]);
    // Live output in a later frame
    act(() => { views[0].on.data(bytes('live\r\n')); });
    expect(counted('fresh-1')).toEqual({ kind: 'fresh', since: null, from: 0, said: 10, replay: 10, done: true });
  });

  it('counts a pane switched away and back as a since attach whose replay is the output since it left, not the ring', async () => {
    const before = 'x'.repeat(5000) + '\r\n';
    await show('since-1');
    ring(before)(views[0]);
    await hide(); await parsed();
    // Output while the pane was away
    const all = before + 'missed\r\n';
    await show('since-1');
    const asked = views[views.length - 1];
    expect(asked.since).toBe(before.length);
    ring(all)(asked);
    await parsed();
    expect(counted('since-1')).toEqual({ kind: 'since', since: before.length, from: before.length, said: 8, replay: 8, done: true });
    expect(attachCounts.get('since-1')?.n).toBe(2);
    expect(lines(last()).slice(-1)).toEqual(['missed']);
  });

  it('counts a stale since that falls back to the full ring once, on the view the new terminal takes over', async () => {
    await show('stale-1');
    ring('old line\r\n')(views[0]);
    await hide(); await parsed();
    await show('stale-1');
    const asked = views[views.length - 1];
    expect(asked.since).toBe(10);
    // The runner no longer holds offset 10: its ring starts further on
    ring('new line\r\n', 5_000_000)(asked);
    await frame(); await parsed();
    expect(views).toHaveLength(2);
    expect(counted('stale-1')).toEqual({ kind: 'fell back', since: 10, from: 5_000_000, said: 10, replay: 10, done: true });
    expect(lines(last())).toEqual(['new line']);
  });

  it('keeps the last completed count when a since attach is let go before the runner answered, also against a late answer (review 18311)', async () => {
    await show('gone-1');
    ring('one\r\n')(views[0]);
    await hide(); await parsed();
    await show('gone-1');
    const asked = views[views.length - 1];
    expect(asked.since).toBe(5);
    // Hidden before the reply; the answer comes after the view was let go
    await hide();
    act(() => { asked.on.start(0, 5); asked.on.data(bytes('one\r\n')); });
    expect(counted('gone-1')).toEqual({ kind: 'fresh', since: null, from: 0, said: 5, replay: 5, done: true });
    expect(attachCounts.get('gone-1')?.n).toBe(1);
  });

  it('keeps the last completed count when a since attach is refused, and shows none for a first attach refused (review 18311)', async () => {
    await show('refused-1');
    ring('one\r\n')(views[0]);
    await hide(); await parsed();
    vi.mocked(harnessApi.attach).mockImplementationOnce(() => Promise.reject('Runner unavailable'));
    await show('refused-1');
    await parsed();
    expect(counted('refused-1')).toEqual({ kind: 'fresh', since: null, from: 0, said: 5, replay: 5, done: true });
    vi.mocked(harnessApi.attach).mockImplementationOnce(() => Promise.reject('Runner unavailable'));
    await show('refused-2');
    await parsed();
    expect(attachCounts.get('refused-2')).toBeNull();
  });

  it('keeps the count of a shown pane while 64 other sessions attach (review 18311)', async () => {
    await show('shown-1');
    ring('one\r\n')(views[0]);
    for (let i = 0; i < 64; i++) {
      const other = attachCounts.begin(null);
      other.start(0, 1, 0);
      attachCounts.publish(`other-${i}`, other);
    }
    expect(counted('shown-1')).toMatchObject({ kind: 'fresh', from: 0, replay: 5 });
  });

  it('ends the count when the stream ends: an estimate complete, a said replay short of its length cut off (review 18379)', async () => {
    let now = 0;
    vi.spyOn(performance, 'now').mockImplementation(() => now);
    // A runner before MCR-155 replays an ended session's 12 bytes, then closes the stream
    await show('eof-1');
    act(() => { views[0].on.start(0, null); views[0].on.data(bytes('ended tail\r\n')); });
    now = 100;
    act(() => { views[0].on.data(new Uint8Array(0)); });
    await parsed();
    expect(counted('eof-1')).toEqual({ kind: 'fresh', since: null, from: 0, said: null, replay: 12, done: true });
    expect(attachCounts.get('eof-1')?.cut).toBeNull();
    expect(attachLine(attachCounts.get('eof-1')!)).toBe('fresh · from 0 · replay ~12 B (not said by runner)');
    expect(attachTitle(attachCounts.get('eof-1')!)).not.toContain('still arriving');
    // A stream that ends before the bytes the runner said
    await show('eof-2');
    const asked = views[views.length - 1];
    act(() => { asked.on.start(0, 400); asked.on.data(bytes('abcdef')); asked.on.data(new Uint8Array(0)); });
    await parsed();
    expect(counted('eof-2')).toMatchObject({ said: 400, replay: 6, done: true });
    expect(attachCounts.get('eof-2')?.cut).toBe('ended');
  });

  it('ends the count of a view closed mid-replay as cut off, keeps its bytes against a late frame and a refused next attach (review 18379)', async () => {
    await show('closed-1');
    act(() => { views[0].on.start(0, 400); views[0].on.data(bytes('abcdef')); });
    await hide();
    act(() => { views[0].on.data(bytes('x'.repeat(394))); });
    vi.mocked(harnessApi.attach).mockImplementationOnce(() => Promise.reject('Runner unavailable'));
    await show('closed-1');
    await parsed();
    expect(counted('closed-1')).toEqual({ kind: 'fresh', since: null, from: 0, said: 400, replay: 6, done: true });
    expect(attachCounts.get('closed-1')?.cut).toBe('closed');
    expect(attachTitle(attachCounts.get('closed-1')!)).toBe('since not asked, from 0, replay 6 bytes of 400 the runner said, cut off: the view closed first');
  });

  it('ends the estimate of a quiet view that closes after a whole N-1 replay, not cut off (review 18383)', async () => {
    let now = 0;
    vi.spyOn(performance, 'now').mockImplementation(() => now);
    // A runner before MCR-155 holds 12 bytes, sends them all and says no size; then the session is quiet
    await show('quiet-1');
    act(() => { views[0].on.start(0, null); views[0].on.data(bytes('whole tail\r\n')); });
    await parsed();
    // Still open: an estimate that may grow
    expect(attachLine(attachCounts.get('quiet-1')!)).toBe('fresh · from 0 · replay ~12 B+ (not said by runner)');
    expect(attachTitle(attachCounts.get('quiet-1')!)).toContain('still arriving');
    now = 10_000;
    await hide();
    expect(counted('quiet-1')).toEqual({ kind: 'fresh', since: null, from: 0, said: null, replay: 12, done: true });
    expect(attachCounts.get('quiet-1')?.cut).toBeNull();
    expect(attachLine(attachCounts.get('quiet-1')!)).toBe('fresh · from 0 · replay ~12 B (not said by runner)');
    expect(attachTitle(attachCounts.get('quiet-1')!)).toBe('since not asked, from 0, replay 12 bytes, estimated: the runner did not say');
  });

  it('marks the replay as not said by a runner before MCR-155, and estimates it from the first burst', async () => {
    let now = 0;
    vi.spyOn(performance, 'now').mockImplementation(() => now);
    await show('legacy-1');
    act(() => { views[0].on.start(0, null); views[0].on.data(bytes('ring\r\n')); });
    now = 500;
    act(() => { views[0].on.data(bytes('repaint')); });
    expect(counted('legacy-1')).toEqual({ kind: 'fresh', since: null, from: 0, said: null, replay: 6, done: true });
  });
});
