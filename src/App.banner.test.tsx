// @vitest-environment happy-dom
// A click on a macOS banner (MCR-180), through the real window: App → Workbench
// → SessionWorkspace → LiveWorkspace → TerminalPane on xterm's headless parser.
// The app's side is a fake backend behind Tauri's `invoke` whose banner hold is
// test/bannerGate.ts, the same table of cases as banner.rs. Each reproduction
// of the six reviews of the old design (17338 to 17378) is a test here: what
// the page attempts, what the hold lets through, what is shown and focused.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Terminal as Headless } from '@xterm/headless';
import { clearMocks, mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import { emit } from '@tauri-apps/api/event';
import { CLICK_FIRST, FakeHold, HELD, inputOf, type Snapshot } from './test/bannerGate';
import type { Hosted } from './utils/harness';

const made = vi.hoisted(() => ({ terms: [] as unknown[] }));
vi.mock('@xterm/xterm', async () => {
  const { Terminal: Real } = await import('@xterm/headless');
  class Terminal extends Real {
    element?: HTMLElement;
    textarea?: HTMLTextAreaElement;
    constructor(options: ConstructorParameters<typeof Real>[0]) {
      super({ ...options, allowProposedApi: true });
      made.terms.push(this);
      // xterm's browser terminal reports the focus the moment it parses DECSET 1004 (CoreBrowserTerminal._reportFocus),
      // ESC [ I with the keyboard, else ESC [ O: the path of 17349 #1
      this.parser.registerCsiHandler({ prefix: '?', final: 'h' }, params => {
        if (params.includes(1004)) queueMicrotask(() => this.input(this.textarea && this.textarea === document.activeElement ? '\x1b[I' : '\x1b[O', false));
        return false;
      });
    }
    keyHeard: ((e: { key: string }) => void)[] = [];
    wheelHandler?: (e: WheelEvent) => boolean;
    // A textarea that takes the keyboard and, with DECSET 1004 on, reports focus as xterm's browser terminal does
    open(parent: HTMLElement) {
      this.element = document.createElement('div');
      // A wheel as CoreBrowserTerminal takes it: past the pane's handler, a mouse report while the
      // program tracks the mouse, Up or Down on the alternate screen, else a scroll that sends nothing
      this.element.addEventListener('wheel', e => {
        if (this.wheelHandler?.(e) === false || e.deltaY === 0) return;
        if (this.modes.mouseTrackingMode !== 'none') this.input(`\x1b[<${e.deltaY < 0 ? 64 : 65};1;1M`, false);
        else if (this.buffer.active.type === 'alternate') this.input(`\x1b${this.modes.applicationCursorKeysMode ? 'O' : '['}${e.deltaY < 0 ? 'A' : 'B'}`, true);
      });
      const textarea = document.createElement('textarea');
      this.textarea = textarea;
      textarea.addEventListener('focus', () => { if (this.modes.sendFocusMode) this.input('\x1b[I', false); });
      textarea.addEventListener('blur', () => { if (this.modes.sendFocusMode) this.input('\x1b[O', false); });
      this.element.appendChild(textarea);
      parent.appendChild(this.element);
    }
    // A key press: xterm tells onKey, then hands the key on as data
    onKey(heard: (e: { key: string }) => void) { this.keyHeard.push(heard); return { dispose: () => { this.keyHeard = this.keyHeard.filter(h => h !== heard); } }; }
    key(data: string) { for (const heard of this.keyHeard) heard({ key: data }); this.input(data, true); }
    registerLinkProvider() { return { dispose() {} }; }
    registerDecoration() { return undefined; }
    onRender() { return { dispose() {} }; }
    attachCustomKeyEventHandler() {}
    attachCustomWheelEventHandler(handler: (e: WheelEvent) => boolean) { this.wheelHandler = handler; }
    focus() { this.textarea?.focus(); }
    refresh() {}
    hasSelection() { return false; }
    getSelection() { return ''; }
  }
  return { Terminal };
});
vi.mock('@xterm/addon-fit', () => ({ FitAddon: class { activate() {} fit() {} dispose() {} } }));
vi.mock('@xterm/xterm/css/xterm.css', () => ({}));

type Term = Headless & { textarea?: HTMLTextAreaElement; element?: HTMLElement; focus(): void; key(data: string): void };
type Channel = { onmessage: (data: ArrayBuffer) => void };

const STATUS = { runner: { protocol: 1, pid: 7, version: '0.1.0', exe: '/x' }, profiles: [{ id: 'claude', label: 'Claude Code', command: 'claude', canSupervise: true, taskTracking: true }], supervisorAgent: 'claude', home: '/Users/me' };
const session = (id: string, name: string, extra: Partial<Hosted> = {}): Hosted => ({
  id, pid: 42, argv: ['/bin/zsh', '-l', '-i', '-c', 'exec claude'], cwd: '/work/repo', started: id === 'r1' ? 1 : 2, cols: 120, rows: 32, title: '', lastOutput: 1, exit: null,
  meta: { label: 'Claude Code', profile: 'claude', name },
  harness: { name, profile: 'claude', state: 'idle', since: 1, precise: true, agentSession: null, lastMessage: null, attention: null },
  ...extra,
});
const marked = (h: Hosted, since: number): Hosted => ({ ...h, harness: { ...h.harness!, attention: { report: 'done', kind: 'notification', text: 'Finished', since } } });
const ended = (h: Hosted): Hosted => ({ ...h, exit: { code: 0, signal: null, at: 3 }, harness: { ...h.harness!, state: 'exited' } });

/** A promise the test lets go of when it wants */
const later = () => { let release!: () => void; const promise = new Promise<void>(resolve => { release = resolve; }); return { promise, release }; };

/** The app's side: the hold, the sessions, and what reached it */
let slackEnabled = true;
const slackStatus = () => ({ preset: 'stable', chosen: true, features: [{ id: 'slack', channel: 'alpha', label: 'Slack', summary: '', on: slackEnabled, inUse: false, own: slackEnabled }] });
const app = {
  hold: new FakeHold(),
  clock: 1000,
  rows: [] as Hosted[],
  acks: [] as { id: string; since?: number; refused: string | null }[],
  writes: [] as { id: string; data: string; refused: string | null }[],
  views: [] as { id: string; handle: number; output: Channel }[],
  /** Each list read waits on the next of these, if any */
  listHolds: [] as Promise<void>[],
  /** Writes wait on this while it is set */
  writeHold: null as null | Promise<void>,
  /** The next write that passes the hold finds its view gone, as the runner's ends */
  detachNext: false,
};

const startFrame = (from: number) => { const b = new ArrayBuffer(1024); const v = new DataView(b); v.setUint32(0, 0xffffffff, true); v.setBigUint64(4, BigInt(from), true); return b; };
const dataFrame = (text: string) => { const bytes = new TextEncoder().encode(text); const b = new ArrayBuffer(Math.max(1024, 4 + bytes.length)); new DataView(b).setUint32(0, bytes.length, true); new Uint8Array(b, 4).set(bytes); return b; };

function backend(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'harness_status': return STATUS;
    case 'harness_banner': return app.hold.snapshot();
    case 'harness_list_since': {
      // As the app does: the hold before the rows and after them
      const before = app.hold.snapshot();
      const rows = app.rows;
      const answer = () => ({ stamp: `s${Math.random()}`, sessions: rows, banner: { ...app.hold.snapshot(), rowsAfter: before.at } });
      const wait = app.listHolds.shift();
      return wait ? wait.then(answer) : answer();
    }
    case 'harness_ack': {
      const refused = app.hold.check({ ack: true });
      app.acks.push({ id: args.id as string, since: args.since as number | undefined, refused });
      if (refused) return Promise.reject(refused);
      app.rows = app.rows.map(h => h.id === args.id ? { ...h, harness: { ...h.harness!, attention: null } } : h);
      return null;
    }
    case 'terminal_attach': {
      const handle = app.views.length + 1;
      const output = args.output as Channel;
      app.views.push({ id: args.id as string, handle, output });
      queueMicrotask(() => output.onmessage(startFrame(0)));
      return handle;
    }
    case 'terminal_input': {
      const id = app.views.find(v => v.handle === args.view)?.id ?? '?';
      const data = args.data as string;
      const decide = () => {
        const refused = app.hold.check({ write: data });
        // The app asks the hold before it looks for the view
        if (!refused && app.detachNext) { app.detachNext = false; throw 'The terminal is detached'; }
        app.writes.push({ id, data, refused });
        if (refused) throw refused;
        return null;
      };
      return app.writeHold ? app.writeHold.then(decide) : decide();
    }
    case 'harness_resumable': return { sessions: [] };
    case 'agent_workspace': return { enabled: false, entries: [], folders: [], watching: false };
    case 'features_set': slackEnabled = false; return slackStatus();
    case 'features_status': return slackStatus();
    case 'session_access': return false;
    case 'memory_status': return { state: 'disconnected', endpoint: '', since: 0, defaultMemory: '', problem: null };
    default: return null;
  }
}

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { for (let i = 0; i < 5; i++) await new Promise(resolve => setTimeout(resolve, 0)); }); };
const frame = async () => { await act(async () => { await new Promise(resolve => requestAnimationFrame(() => resolve(null))); }); await flush(); };
const terms = () => made.terms as Term[];
const NAMES: Record<string, string> = { r1: 'one', r2: 'two', r3: 'three' };
/** The terminal shown in the pane of session `id` */
const termOf = (id: string) => {
  const pane = [...host.querySelectorAll('.hs-pane')].find(p => p.querySelector('.hs-pane-title')?.textContent?.trim().startsWith(NAMES[id]));
  return terms().find(t => t.element?.isConnected && !!pane?.contains(t.element));
};
const output = async (id: string, text: string) => { await act(async () => { for (const v of app.views.filter(v => v.id === id)) v.output.onmessage(dataFrame(text)); }); await flush(); };
/** Show a view of Sessions, the main window's one surface: Live, Past (`history`) or Integrations (`slack`) */
const showView = async (name: 'live' | 'history' | 'slack') => { const { useSessionsView } = await import('./sessionsView'); await act(async () => useSessionsView.getState().show(name)); await flush(); };
const shownView = async () => (await import('./sessionsView')).useSessionsView.getState().view;
const shownSurface = async () => (await import('./store')).useStore.getState().surface;
/** The views a banner's click can come in while Live is not shown; every test that leaves Live runs in both */
const AWAY = [['Past', 'history'], ['Integrations', 'slack']] as const;
const row = (name: string) => [...host.querySelectorAll<HTMLButtonElement>('button.hs-item')].find(b => b.textContent?.includes(name))!;
/** The sessions the panes show, by the name each pane's title starts with */
const paneTitles = () => [...host.querySelectorAll('.hs-pane-title')].map(t => ['one', 'two', 'three', 'gone'].find(n => t.textContent?.trim().startsWith(n)) ?? t.textContent?.trim());
const activeTerminal = () => terms().find(t => t.textarea && t.textarea === document.activeElement);
const trusted = <E extends Event>(e: E): E => { Object.defineProperty(e, 'isTrusted', { value: true }); return e; };

/** macOS hands the app a click on a banner: the token, the page's word, then the window comes forward */
const nativeClick = (session: string | null): Snapshot | null => app.hold.click(session, ++app.clock);
const tell = (snapshot: Snapshot | null) => snapshot ? emit('harness-banner', snapshot) : Promise.resolve();
const comeForward = () => { window.dispatchEvent(new Event('focus')); };
const bannerClick = async (session: string | null) => {
  const snapshot = nativeClick(session);
  await act(async () => { await tell(snapshot); if (snapshot?.session) comeForward(); });
  await flush();
};
/** An NSEvent the app's monitor sees, by its type, before the page sees anything of it */
const KEY_DOWN = 10, LEFT_MOUSE_DOWN = 1, SCROLL_WHEEL = 22;
const native = async (eventType: number) => {
  const input = inputOf(eventType);
  const snapshot = input && app.hold.input(input, ++app.clock);
  if (snapshot) await act(async () => { await tell(snapshot); });
};
const operatorClick = async (target: Element) => {
  await native(LEFT_MOUSE_DOWN);
  await act(async () => {
    target.dispatchEvent(trusted(new PointerEvent('pointerdown', { bubbles: true })));
    const term = terms().find(t => t.element?.contains(target));
    if (term) term.focus();
    (target as HTMLElement).click?.();
  });
  await flush();
};
/** A key: into the terminal that has the keyboard, if any, as xterm would send it */
const operatorKey = async (key: string, data: string) => {
  await native(KEY_DOWN);
  await act(async () => {
    (document.activeElement ?? document.body).dispatchEvent(trusted(new KeyboardEvent('keydown', { key, bubbles: true })));
    activeTerminal()?.key(data);
  });
  await flush();
};

const mount = async () => {
  const { default: App } = await import('./App');
  await act(async () => root.render(<App/>));
  await flush();
};
/** r1 is selected in Live, with its terminal, and nothing is marked yet */
const startOnR1 = async () => {
  await showView('live');
  await mount();
  await operatorClick(row('one'));
  await frame();
};

beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.stubGlobal('ResizeObserver', class { constructor(private cb: (e: Partial<ResizeObserverEntry>[]) => void) {} observe() { this.cb([{ contentRect: new DOMRect(0, 0, 600, 400) }]); } disconnect() {} });
  vi.stubGlobal('IntersectionObserver', class {
    constructor(private cb: (e: Partial<IntersectionObserverEntry>[]) => void) {}
    observe() { this.cb([{ isIntersecting: true, intersectionRect: new DOMRect(0, 0, 600, 400) }]); }
    unobserve() {} disconnect() {} takeRecords() { return []; }
  });
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  made.terms = [];
  Object.assign(app, { hold: new FakeHold(), clock: 1000, rows: [session('r1', 'one'), session('r2', 'two')], acks: [], writes: [], views: [], listHolds: [], writeHold: null, detachNext: false });
  const { useSessionsLayout } = await import('./sessionsLayout');
  useSessionsLayout.getState().reset('live');
  const { useSessionsView } = await import('./sessionsView');
  useSessionsView.getState().show('live');
  const { useBannerHold } = await import('./utils/bannerHold');
  useBannerHold.setState({ at: 0, held: false, session: null });
  const { keep } = await import('./components/TerminalPane');
  keep.protect(new Set()); keep.retain(new Set());
  mockWindows('main');
  mockIPC((cmd, args) => backend(cmd, (args ?? {}) as Record<string, unknown>), { shouldMockEvents: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const leftWrites = () => app.writes.filter(w => !w.refused);
const acked = () => app.acks.filter(a => !a.refused);

describe('Slack disabled while viewing Integrations', () => {
  afterEach(() => { slackEnabled = true; });

  it.each(['settings', 'window focus'])('keeps the keyboard out of the terminal on %s', async via => {
    await startOnR1();
    await showView('slack'); await frame();
    const pane = host.querySelector('[data-view="slack"]:not([hidden])')!;
    app.writes = [];
    if (via === 'settings') {
      const { useStore } = await import('./store');
      await act(async () => useStore.getState().setSettingsOpen(true)); await flush();
      const nav = [...document.querySelectorAll<HTMLElement>('[role="dialog"] button, [role="dialog"] [role="tab"]')].find(b => b.textContent?.trim() === 'Features')!;
      await act(async () => nav.click()); await flush();
      const box = document.querySelector<HTMLInputElement>('input[aria-label="Slack"]')!;
      box.focus();
      await act(async () => box.click()); await flush(); await frame();
      expect(document.activeElement).toBe(box);
    } else {
      const field = document.createElement('input');
      pane.appendChild(field); field.focus();
      slackEnabled = false;
      await act(async () => comeForward()); await flush(); await frame();
    }
    await frame();
    expect(await shownView()).toBe('live');
    expect(activeTerminal()).toBeUndefined();
    await operatorKey('Escape', '\x1b');
    expect(leftWrites()).toEqual([]);
  });
});

for (const [awayName, awayView] of AWAY) describe(`a click on a banner, Live left for ${awayName}`, () => {
  /** Leave Live for the other view: the main window has no other surface */
  const away = () => showView(awayView);

  it(`opens its session in Live from ${awayName}, and sends nothing for the operator until they act`, async () => {
    await startOnR1();
    await away();
    app.rows = [session('r1', 'one'), marked(session('r2', 'two'), 6)];
    await bannerClick('r2');
    await frame();
    expect(await shownView()).toBe('live');
    expect(await shownSurface()).toBe('sessions');
    expect(paneTitles()).toContain('two');
    // r2 is selected and marked: its ack is refused, and nothing else left either
    expect(app.acks.length).toBeGreaterThan(0);
    expect(acked()).toEqual([]);
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(activeTerminal()).toBeUndefined();
    // The operator clicks into its terminal: the ack goes, once
    await operatorClick(host.querySelector('.hs-terminal')!);
    await flush();
    expect(acked().map(a => a.id)).toEqual(['r2']);
  });

  it('17378 #1: a cancellation that comes before Live commits keeps the old selection unacknowledged and its terminal without the keyboard', async () => {
    await startOnR1();
    // r1 has an unread mark and the window lost the focus, so it was not acknowledged
    vi.mocked(document.hasFocus).mockReturnValue(false);
    app.rows = [marked(session('r1', 'one'), 5), session('r2', 'two')];
    await away();
    vi.mocked(document.hasFocus).mockReturnValue(true);
    // r1's agent asks for focus reports (its report at that moment goes: nothing is held yet)
    await output('r1', '\x1b[?1004h');
    app.writes = [];
    // Two clicks, about r2 and then about none, both told in the same task, outside act()
    const first = nativeClick('r2');
    const second = nativeClick(null);
    void tell(first); void tell(second); comeForward();
    await flush(); await frame(); await flush();
    expect(acked()).toEqual([]);
    expect(leftWrites().filter(w => w.data === '\x1b[I' || w.data === '\x1b[O')).toEqual([]);
    expect(activeTerminal()).toBeUndefined();
    expect(paneTitles()).not.toContain('two');
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });

  it('17378 #2: a focus between the click and the page hearing of it sends neither ack nor focus report, and the terminal gives up the keyboard', async () => {
    await startOnR1();
    await output('r1', '\x1b[?1004h');
    // The terminal has the keyboard as the window loses the focus
    await act(async () => { termOf('r1')!.focus(); });
    app.rows = [marked(session('r1', 'one'), 5), session('r2', 'two')];
    vi.mocked(document.hasFocus).mockReturnValue(false);
    await act(async () => { termOf('r1')!.textarea!.blur(); });
    vi.mocked(document.hasFocus).mockReturnValue(true);
    app.writes = [];
    // The token is issued; before the page hears of it the window comes forward and WebKit gives the keyboard back
    const snapshot = nativeClick('r2');
    await act(async () => { comeForward(); termOf('r1')!.focus(); });
    await flush();
    expect(acked()).toEqual([]);
    expect(app.acks.some(a => a.id === 'r1' && a.refused === HELD)).toBe(true);
    expect(app.writes.filter(w => w.data === '\x1b[I').map(w => w.refused)).toEqual([HELD]);
    // Then the page hears of it: the terminal is blurred
    await act(async () => { await tell(snapshot); });
    await flush();
    expect(activeTerminal()).toBeUndefined();
    expect(leftWrites()).toEqual([]);
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });

  it('addition A: a key that ends the hold reaches no session, and neither does the Enter after it', async () => {
    await startOnR1();
    await away();
    await bannerClick('r2');
    await frame();
    expect(paneTitles()).toContain('two');
    await operatorKey('2', '2');
    await operatorKey('Enter', '\r');
    expect(app.writes).toEqual([]);
    expect(activeTerminal()).toBeUndefined();
    // and even a terminal that took the keyboard without a click sends no key until one
    await act(async () => { termOf('r2')!.focus(); });
    await act(async () => { activeTerminal()!.input('2', true); activeTerminal()!.input('\r', true); });
    await flush();
    expect(leftWrites().filter(w => w.data === '2' || w.data === '\r')).toEqual([]);
    // After a click into it, keys go
    await operatorClick(termOf('r2')!.textarea!);
    await operatorKey('x', 'x');
    expect(leftWrites().map(w => w.data)).toContain('x');
  });

  it('17375 #1 and addition C: Mark report as seen goes as the operator\'s act after a click, and shows its refusal without one', async () => {
    app.rows = [session('r1', 'one'), session('r2', 'two'), marked(ended(session('e1', 'gone')), 6)];
    app.rows[2].harness!.attention!.report = 'done';
    await startOnR1();
    await bannerClick('r2');
    await frame();
    const menu = () => host.querySelector<HTMLButtonElement>('button[aria-label="Actions for gone"]');
    const item = () => [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.includes('Mark report as seen'));
    // Through an accessibility action: no click the app's monitor sees. The refusal is shown
    await act(async () => { menu()!.click(); });
    await flush();
    await act(async () => { item()!.click(); });
    await flush();
    expect(app.acks.filter(a => a.id === 'e1').map(a => a.refused)).toEqual([HELD]);
    expect(host.querySelector('[role="alert"]')?.textContent).toContain('Held:');
    // With the operator's click it goes
    await operatorClick(menu()!);
    await act(async () => { item()!.click(); });
    await flush();
    expect(acked().map(a => a.id)).toContain('e1');
  });

  it('17375 #2: Escape that closes a dialog is the operator\'s key, and the terminal it gives the keyboard back to still sends no key until a click', async () => {
    await startOnR1();
    await act(async () => { termOf('r1')!.focus(); });
    await away();
    await bannerClick(null);
    // The operator's Escape: the hold ends, a dialog may give the keyboard back to the terminal
    await operatorKey('Escape', '\x1b');
    await showView('live');
    await frame();
    await act(async () => { termOf('r1')!.focus(); });
    expect(activeTerminal()).toBe(termOf('r1'));
    await act(async () => { activeTerminal()!.input('y', true); });
    await flush();
    expect(leftWrites().map(w => w.data)).not.toContain('y');
    // While the hold stands, a focus that no input led to is turned away
    await bannerClick(null);
    await act(async () => { termOf('r1')!.focus(); });
    expect(activeTerminal()).toBeUndefined();
  });

  it('the operator\'s own click gives a terminal the keyboard at once, before the app\'s word that the hold ended arrives', async () => {
    await startOnR1();
    await bannerClick('r2');
    await frame();
    // The app's monitor ended the hold; its word to the page is still on the way
    app.hold.input('click', ++app.clock);
    const textarea = termOf('r2')!.textarea!;
    await act(async () => { textarea.dispatchEvent(trusted(new PointerEvent('pointerdown', { bubbles: true }))); termOf('r2')!.focus(); });
    expect(activeTerminal()).toBe(termOf('r2'));
  });

  it('17375 #3: the reply to the first read, when it comes after a newer click, is not taken', async () => {
    const { applyBanner, useBannerHold } = await import('./utils/bannerHold');
    const older = nativeClick('r1')!;
    const newer = nativeClick('r2')!;
    await act(async () => { applyBanner(newer); applyBanner(older); });
    expect(useBannerHold.getState()).toMatchObject({ at: newer.at, session: 'r2' });
  });

  it('17375 #4 and 17378 #3: keys typed before the click go out in order, with no notice, and no partial line is sent', async () => {
    await startOnR1();
    await act(async () => { termOf('r1')!.focus(); });
    const write = later();
    app.writeHold = write.promise;
    // "a" in flight, "b" queued
    await act(async () => { activeTerminal()!.input('a', true); activeTerminal()!.input('b', true); });
    await bannerClick(null);
    app.writeHold = null;
    await act(async () => { write.release(); });
    await flush();
    expect(leftWrites().map(w => w.data)).toEqual(['a', 'b']);
    expect(host.querySelector('.hs-terminal-notice')).toBeNull();
    // An Enter is the operator's, after their click
    await operatorClick(termOf('r1')!.textarea!);
    await operatorKey('Enter', '\r');
    expect(leftWrites().map(w => w.data).filter(d => d !== '\x1b[I')).toEqual(['a', 'b', '\r']);
  });

  it('17369 #1: a banner for a session that ended keeps the old selection unacknowledged until the operator acts, and says so', async () => {
    await startOnR1();
    app.rows = [marked(session('r1', 'one'), 5), ended(session('r2', 'two'))];
    vi.mocked(document.hasFocus).mockReturnValue(false);
    await away();
    vi.mocked(document.hasFocus).mockReturnValue(true);
    await bannerClick('r2');
    await frame();
    expect(acked()).toEqual([]);
    expect(paneTitles()).not.toContain('two');
    expect(host.textContent).toContain('no longer running');
    await operatorClick(host.querySelector('.hs-terminal')!);
    await flush();
    expect(acked().map(a => [a.id, a.since])).toEqual([['r1', 5]]);
  });

  it('17369 #2: a terminal replaced after a refused write while the hold stands takes no keyboard and sends no focus report', async () => {
    await startOnR1();
    await operatorClick(termOf('r1')!.textarea!);
    await output('r1', '\x1b[?1004h');
    const before = termOf('r1')!;
    expect(activeTerminal()).toBe(before);
    // A key typed before the click is under way
    const write = later();
    app.writeHold = write.promise;
    await act(async () => { before.input('k', true); });
    app.writes = [];
    // The click: the token is issued, and the page has not heard of it yet
    const snapshot = nativeClick(null);
    // The key's write finds the view gone: the pane lets the terminal go and mounts a new one, which would take the keyboard
    app.writeHold = null;
    app.detachNext = true;
    await act(async () => { write.release(); });
    await flush();
    await act(async () => { await tell(snapshot); });
    await frame(); await frame();
    expect(app.views.filter(v => v.id === 'r1')).toHaveLength(2);
    const replacement = termOf('r1')!;
    expect(replacement).not.toBe(before);
    expect(activeTerminal()).toBeUndefined();
    // Its agent asks for focus reports again on the new view: the report is refused, quietly
    await output('r1', '\x1b[?1004h');
    expect(leftWrites()).toEqual([]);
    expect(app.writes.filter(w => w.data === '\x1b[I' || w.data === '\x1b[O').every(w => w.refused === HELD)).toBe(true);
    expect(app.writes.some(w => w.data === '\x1b[O')).toBe(true);
  });

  it('17349 #1: an agent that turns focus reporting on while the hold stands gets no report', async () => {
    await startOnR1();
    await away();
    await bannerClick('r2');
    await frame();
    expect(paneTitles()).toContain('two');
    app.writes = [];
    await output('r2', '\x1b[?1004h');
    expect(app.writes.map(w => [w.id, w.data, w.refused])).toEqual([['r2', '\x1b[O', HELD]]);
    expect(host.querySelector('.hs-terminal-notice')).toBeNull();
  });

  it('17665 P2: a scroll after the click, momentum or fingers resting on a trackpad, acknowledges nothing and gives no keyboard', async () => {
    await startOnR1();
    await away();
    app.rows = [session('r1', 'one'), marked(session('r2', 'two'), 6)];
    await bannerClick('r2');
    await frame();
    const { useBannerHold } = await import('./utils/bannerHold');
    await native(SCROLL_WHEEL);
    await act(async () => { host.querySelector('.hs-terminal')!.dispatchEvent(trusted(new WheelEvent('wheel', { bubbles: true, deltaY: 0 }))); comeForward(); });
    await flush();
    expect(acked()).toEqual([]);
    expect(useBannerHold.getState().held).toBe(true);
    await act(async () => { termOf('r2')!.focus(); });
    expect(activeTerminal()).toBeUndefined();
    // A wheel report to an agent with mouse tracking stays refused too
    await act(async () => { termOf('r2')!.input('\x1b[<65;10;5M', false); });
    await flush();
    expect(leftWrites()).toEqual([]);
    // The operator's click: the ack goes
    await operatorClick(host.querySelector('.hs-terminal')!);
    expect(acked().map(a => a.id)).toEqual(['r2']);
  });

  it('17665 P3.4: keys that look like the terminal\'s answers reach no session after a key and before a click, and the refusal is shown', async () => {
    await startOnR1();
    await operatorClick(termOf('r1')!.textarea!);
    await bannerClick(null);
    // The operator's key ends the hold; a dialog closing gives the keyboard back to r1
    await operatorKey('Escape', '\x1b');
    await act(async () => { termOf('r1')!.focus(); });
    expect(activeTerminal()).toBe(termOf('r1'));
    app.writes = [];
    // Option+], Option+Shift+P, Shift+F3, Ctrl+F3, as xterm sends them
    const keys = ['\x1b]', '\x1bP', '\x1b[1;2R', '\x1b[1;5R'];
    for (const data of keys) await act(async () => { activeTerminal()!.key(data); });
    await flush();
    expect(leftWrites()).toEqual([]);
    expect(app.writes.map(w => [w.data, w.refused])).toEqual(keys.map(k => [k, CLICK_FIRST]));
    expect(host.querySelector('.hs-terminal-notice')?.textContent).toContain('Click into the terminal');
    // After a click they are keys like any other
    await operatorClick(termOf('r1')!.textarea!);
    await act(async () => { activeTerminal()!.key('\x1b[1;2R'); });
    await flush();
    expect(leftWrites().map(w => w.data)).toContain('\x1b[1;2R');
  });

  /** A wheel over r2's terminal, as the operator's trackpad gives it: the app's monitor sees it first */
  const wheel = async (deltaY: number) => {
    await native(SCROLL_WHEEL);
    await act(async () => { termOf('r2')!.element!.dispatchEvent(trusted(new WheelEvent('wheel', { bubbles: true, deltaY }))); });
    await flush();
  };

  it('17684 P2: a scroll over a full-screen program after the click sends it no key, and the app refuses them quietly even if one were made', async () => {
    await startOnR1();
    await operatorClick(row('two'));
    await frame();
    // less, man: the alternate screen, no mouse tracking
    await output('r2', '\x1b[?1049h');
    expect(termOf('r2')!.buffer.active.type).toBe('alternate');
    await bannerClick('r2');
    await frame();
    expect(termOf('r2')!.buffer.active.type).toBe('alternate');
    app.writes = [];
    for (let i = 0; i < 3; i++) await wheel(1);
    expect(app.writes).toEqual([]);
    // Without the pane's handler xterm would make Down of it: the app refuses that key, and quietly
    await act(async () => { termOf('r2')!.input('\x1b[B', true); termOf('r2')!.input('\x1bOB', true); });
    await flush();
    expect(app.writes.map(w => [w.data, w.refused])).toEqual([['\x1b[B', HELD], ['\x1bOB', HELD]]);
    // And a key typed before the click that arrives after the scroll goes nowhere either, quietly
    await act(async () => { termOf('r2')!.key('2'); });
    await flush();
    expect(leftWrites()).toEqual([]);
    expect(host.querySelector('.hs-terminal-notice')).toBeNull();
    // The operator's click: the wheel moves the program again, and the first Enter is not dropped
    await operatorClick(termOf('r2')!.textarea!);
    app.writes = [];
    await wheel(1);
    await operatorKey('Enter', '\r');
    expect(leftWrites().map(w => w.data)).toEqual(['\x1b[B', '\r']);
  });

  it('17684 P2: scrolling the scrollback after the click still works and sends nothing; a program that tracks the mouse gets no wheel report', async () => {
    await startOnR1();
    await operatorClick(row('two'));
    await frame();
    await bannerClick('r2');
    await frame();
    app.writes = [];
    // The normal screen: the pane lets xterm scroll its scrollback
    const handler = (termOf('r2') as unknown as { wheelHandler: (e: WheelEvent) => boolean }).wheelHandler;
    expect(handler(new WheelEvent('wheel', { deltaY: 1 }))).toBe(true);
    await wheel(1);
    expect(app.writes).toEqual([]);
    // Mouse tracking on: no report is made
    await output('r2', '\x1b[?1000h\x1b[?1006h');
    expect(handler(new WheelEvent('wheel', { deltaY: 1 }))).toBe(false);
    await wheel(-1);
    expect(app.writes).toEqual([]);
  });

  it('17684 P3.3: a cursor reply refused after a key and before a click is no lost input: no notice, and the first Enter after the click goes', async () => {
    await startOnR1();
    await operatorClick(termOf('r1')!.textarea!);
    await bannerClick(null);
    await operatorKey('Escape', '\x1b');
    await act(async () => { termOf('r1')!.focus(); });
    app.writes = [];
    // The agent asks where the cursor is, at row 1, column 2: the reply has the shape of Shift+F3
    await output('r1', '\x1b[2J\x1b[1;2H\x1b[6n');
    expect(app.writes.map(w => [w.data, w.refused])).toEqual([['\x1b[1;2R', CLICK_FIRST]]);
    expect(host.querySelector('.hs-terminal-notice')).toBeNull();
    await operatorClick(termOf('r1')!.textarea!);
    await operatorKey('Enter', '\r');
    expect(leftWrites().map(w => w.data)).toEqual(['\r']);
    // The same bytes from a key, Shift+F3, are the operator's: refused before a click, and said so
    await bannerClick(null);
    await operatorKey('Escape', '\x1b');
    await act(async () => { termOf('r1')!.focus(); termOf('r1')!.key('\x1b[1;2R'); });
    await flush();
    expect(app.writes[app.writes.length - 1]).toEqual({ id: 'r1', data: '\x1b[1;2R', refused: CLICK_FIRST });
    expect(host.querySelector('.hs-terminal-notice')?.textContent).toContain('Click into the terminal');
  });

  it('17369 #3 and 17359 #4: an answer stamped with a later click about no session opens nothing', async () => {
    await startOnR1();
    await away();
    const list = later();
    // Every read Live makes on its way back waits
    app.listHolds = Array(8).fill(list.promise);
    await bannerClick('r2');
    // The sessionless click comes before the read is answered; the answer names it
    nativeClick(null);
    await act(async () => { list.release(); });
    await frame();
    expect(paneTitles()).not.toContain('two');
    // and its word reaching the page late changes nothing either
    await act(async () => { await tell(app.hold.snapshot()); });
    await flush();
    expect(paneTitles()).not.toContain('two');
  });

  it('17349 #3: a session started while Live was hidden opens, read fresh after the click', async () => {
    await startOnR1();
    await away();
    app.rows = [session('r1', 'one'), session('r2', 'two'), session('r3', 'three')];
    await bannerClick('r3');
    await frame();
    expect(paneTitles()).toContain('three');
  });

  it('a click while a read is under way is not decided on the rows read before it', async () => {
    await startOnR1();
    const first = later(); const second = later();
    // The read under way at the click waits on the first; every read after it on the second
    app.listHolds = [first.promise, ...Array(8).fill(second.promise)];
    // A read begins (the window comes forward), and r3 starts and raises a banner while it is under way
    await act(async () => { comeForward(); });
    app.rows = [session('r1', 'one'), session('r2', 'two'), session('r3', 'three')];
    await bannerClick('r3');
    await act(async () => { first.release(); });
    await flush();
    expect(paneTitles()).not.toContain('three');
    expect(host.textContent).not.toContain('no longer running');
    // The read that began after the click decides
    await act(async () => { second.release(); });
    await frame();
    expect(paneTitles()).toContain('three');
  });

  it('17349 #3: a session that ended while Live was hidden does not open from the rows Live held', async () => {
    await startOnR1();
    await away();
    app.rows = [session('r1', 'one'), ended(session('r2', 'two'))];
    await bannerClick('r2');
    await frame();
    expect(paneTitles()).not.toContain('two');
    expect(host.textContent).toContain('no longer running');
  });

  it('17338 #4: a session the harness forgot changes no pane', async () => {
    await startOnR1();
    const before = paneTitles();
    await bannerClick('zz');
    await frame();
    expect(paneTitles()).toEqual(before);
    expect(host.textContent).toContain('no longer running');
  });

  it('17338 #2: a click that launched the app opens its session once the page listens', async () => {
    nativeClick('r2');
    await away();
    await mount();
    await frame(); await frame();
    expect(await shownView()).toBe('live');
    expect(await shownSurface()).toBe('sessions');
    expect(paneTitles()).toContain('two');
    expect(acked()).toEqual([]);
  });

  it('addition B: without the input monitor a click issues no token and opens nothing', async () => {
    app.hold.armed = false;
    await startOnR1();
    await away();
    await bannerClick('r2');
    await frame();
    expect(await shownView()).toBe(awayView);
  });
});
