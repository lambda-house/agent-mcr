// @vitest-environment happy-dom
import { act } from 'react';
import { startIncidentLog } from '../utils/incidents';
import { flushSync } from 'react-dom';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { agents } from '../utils/agents';
import LiveWorkspace, { EARLIER_RETRY_MS } from './LiveWorkspace';
import { useDrafts } from './units/UnitDrafts';
import { AGENTS_CHECKED, HARNESS_PREFERENCES_CHANGED, SESSIONS_MOVED, harnessApi, memoryApi, type AgentCheck, type Cockpit, type CockpitAction, type Hosted } from '../utils/harness';
import { resetMemoryConnection } from '../memoryConnection';
import { pickDirectory } from '../utils/tauri';
import { createPlugin, pluginRegistry, type LiveControllerContext } from '../plugins';
import { useSessionsView } from '../sessionsView';
import { sessionApi, type Session } from '../utils/sessions';
import { useStore } from '../store';
import { useFeatures } from '../utils/features';
import { DEFAULT_LIVE_LIST } from '../utils/harness';
import { liveNav } from '../utils/liveNav';
import { hostedDetail } from './SessionRow';
import { useSessionsLayout } from '../sessionsLayout';
import { closeLeaf, leaves, setPane } from '@lambda-house/workbench';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { useReferenceLinks } from '../utils/referenceLinks';
import { renderToStaticMarkup } from 'react-dom/server';
import { UpdateHistory } from './UpdateHistory';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { status: vi.fn(), list: vi.fn(), listSince: vi.fn(), spawn: vi.fn(), signal: vi.fn(), forget: vi.fn(), restart: vi.fn(), resumable: vi.fn(), storeNoticeSeen: vi.fn(), ack: vi.fn(), supervisor: vi.fn(), cockpit: vi.fn(), cockpitAct: vi.fn(), background: vi.fn(), allowBackground: vi.fn(), stopBackground: vi.fn(), agentCheck: vi.fn(), agentReady: vi.fn(), startAsks: vi.fn(), installedAgents: vi.fn(), install: vi.fn(), askNotifications: vi.fn(), copyText: vi.fn(), launchProfile: vi.fn(), clearDraft: vi.fn(), reviewGrant: vi.fn(), autoRoots: { offerSeen: vi.fn() } }, memoryApi: { status: vi.fn(), connect: vi.fn(), disconnect: vi.fn() } }));
vi.mock('./SessionRow', async importOriginal => {
  const original = await importOriginal<typeof import('./SessionRow')>();
  return { ...original, hostedDetail: vi.fn(original.hostedDetail) };
});
vi.mock('../utils/tauri', () => ({ isTauri: () => true, pickDirectory: vi.fn(), getAppVersion: vi.fn(async () => null), openExternal: vi.fn() }));
// The Sessions grant as `session_access` says it: asked when a read of the earlier sessions fails (MCR-251 S4)
vi.mock('../utils/sessions', async importOriginal => { const real = await importOriginal<typeof import('../utils/sessions')>(); return { ...real, sessionApi: { ...real.sessionApi, access: vi.fn() } }; });
// The panes beside a terminal: which session each was shown for (MCR-176)
const sidePanes = vi.hoisted(() => [] as string[]);
vi.mock('./ChangesPane', () => ({ default: ({ session, active }: { session: { id: string }; active: boolean }) => { sidePanes.push(`changes:${session.id}:${active}`); return <aside data-changes={session.id}/>; } }));
vi.mock('./TimelinePane', () => ({ default: ({ session }: { session: { id: string } }) => <aside data-timeline={session.id}/> }));
vi.mock('./SessionDocuments', () => ({ DocumentsPane: ({ folder }: { folder: string }) => { sidePanes.push(`documents:${folder}`); return <aside data-documents={folder}/>; } }));
vi.mock('./SessionStats', () => ({ default: ({ session }: { session: { id: string } }) => { sidePanes.push(`usage:${session.id}`); return <aside data-usage={session.id}/>; } }));
// Terminals need a real canvas; the pane itself is exercised in the app
// The link button stands for a click on `mcr:<linkTo>` in that terminal's text
// and the stand-in takes the keyboard as the pane does: once per request, then says so. `mounts` counts its mounts.
let linkTo = '';
// Every isSession a terminal was given: it stays the same function while the same sessions run (MCR-106)
const givenIsSession: unknown[] = [];
const focused: string[] = [];
const mounts: string[] = [];
const unmounts: string[] = [];
// Every render of a terminal stand-in: a list poll that changed nothing renders none (MCR-139)
const renders: string[] = [];
// The keep of hidden terminals (MCR-139): what the view tells it to retain
const kept = vi.hoisted(() => ({ retained: [] as string[][], retain(ids: Set<string>) { this.retained.push([...ids].sort()); }, protect: vi.fn(), forget: vi.fn() }));
vi.mock('./TerminalPane', async () => {
  const { useEffect, useRef } = await import('react');
  return { keep: kept, default: ({ id, focusOnMount, onQuit, isSession, onSession, needs, onNeed, focusAt, onFocused, ask }: { id: string; focusOnMount?: boolean; onQuit?: () => void; isSession?: (id: string) => boolean; onSession?: (id: string) => void; needs?: { open: (part: string, id: string) => boolean; own?: string }; onNeed?: (part: string, id: string) => void; focusAt?: number; onFocused?: () => void; ask?: { onAsked: (id: string) => void } }) => {
    renders.push(id);
    useEffect(() => { mounts.push(id); return () => { unmounts.push(id); }; }, [id]);
    useEffect(() => { givenIsSession.push(isSession); }, [isSession]);
    useEffect(() => { if (focusAt) { focused.push(id); onFocused?.(); } }, [focusAt]); // eslint-disable-line react-hooks/exhaustive-deps
    // As the pane does: a frame after it is shown it takes the keyboard, if it may then (`focusOnMount` as it is at that frame)
    const take = useRef(focusOnMount); take.current = focusOnMount;
    const keys = useRef<HTMLTextAreaElement>(null);
    useEffect(() => { const frame = requestAnimationFrame(() => { if (take.current) keys.current?.focus(); }); return () => cancelAnimationFrame(frame); }, [id]);
    return <div data-terminal={id} data-focus-at={focusAt ?? ''} data-links={['r1', 'e1', 's1', 'nobody'].filter(x => isSession?.(x)).join(' ')} data-needs={needs ? `${needs.own}: ${['supervisor/pr18-q2', 'r1/fix-2', 'supervisor/gone-1'].filter(k => needs.open(k.split('/')[0], k.split('/')[1])).join(' ')}` : ''}><button aria-label={`quit ${id}`} onClick={onQuit}/><button aria-label={`link in ${id}`} onClick={() => onSession?.(linkTo)}/><button aria-label={`need link in ${id}`} onClick={() => onNeed?.('supervisor', 'pr18-q2')}/>{ask && <button aria-label={`ask in ${id}`} onClick={() => ask.onAsked('n1')}/>}<textarea ref={keys} aria-label={`keyboard of ${id}`}/></div>;
  } };
});

const running: Hosted = { id: 'r1', pid: 42, argv: ['/bin/zsh', '-l', '-i', '-c', 'exec claude'], cwd: '/work/repo', started: 2, cols: 120, rows: 32, title: 'Fixing tests', lastOutput: 1, exit: null, meta: { label: 'Claude Code', profile: 'claude' } };
const ended: Hosted = { ...running, id: 'e1', started: 1, title: '', exit: { code: 0, signal: null, at: 3 }, meta: { label: 'Shell', profile: 'shell' } };
const withReport = (h: Hosted, report: 'done' | 'needs_human', text: string, since = 5): Hosted => ({
  ...h, harness: { name: '', profile: 'claude', state: h.exit ? 'exited' : 'idle', since: 1, precise: true, agentSession: null, lastMessage: null,
    attention: { report, kind: report === 'done' ? 'notification' : 'assessment', text, since } },
});

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const button = (label: string) => host.querySelector(`button[aria-label="${label}"]`) as HTMLButtonElement;
/** A button by its text, for the welcome card's labelled buttons */
const byTextIn = (box: ParentNode, text: string) => [...box.querySelectorAll('button')].find(b => b.textContent === text) as HTMLButtonElement;
const byText = (text: string) => [...host.querySelectorAll('button')].find(b => b.textContent === text) as HTMLButtonElement;
/** The "N need you" button, and the list it opens in the page's body (MCR-568) */
const needsButton = () => host.querySelector<HTMLButtonElement>('.nl-button')!;
const needsBox = () => document.querySelector<HTMLElement>('.nl-list');
let slotHeight: number;
let intersectionHeight: number;
const intersections = new Map<Element, () => void>();
const resizes = new Set<() => void>();

beforeEach(() => {
  vi.resetAllMocks();
  slotHeight = intersectionHeight = 400;
  vi.stubGlobal('ResizeObserver', class {
    constructor(private callback: (entries: Partial<ResizeObserverEntry>[]) => void) {}
    private notify = () => this.callback([{ contentRect: new DOMRect(0, 0, 600, slotHeight) }]);
    observe() { resizes.add(this.notify); this.notify(); }
    disconnect() { resizes.delete(this.notify); }
  });
  vi.stubGlobal('IntersectionObserver', class {
    private target?: Element;
    constructor(private callback: (entries: Partial<IntersectionObserverEntry>[]) => void) {}
    observe(target: Element) {
      this.target = target;
      const notify = () => this.callback([{ isIntersecting: true, intersectionRect: new DOMRect(0, 0, 600, Math.min(slotHeight, intersectionHeight)) }]);
      intersections.set(target, notify);
      notify();
    }
    unobserve(target: Element) { intersections.delete(target); }
    disconnect() { if (this.target) this.unobserve(this.target); }
    takeRecords() { return []; }
  });
  localStorage.removeItem('hs-dirs');
  // Live's layout is kept per viewer: each test starts from the first one
  useSessionsLayout.getState().reset('live');
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
  vi.mocked(harnessApi.status).mockResolvedValue({ runner: { protocol: 1, pid: 7, version: '0.1.0', exe: '/x' }, profiles: [{ id: 'claude', label: 'Claude Code', command: 'claude', canSupervise: true, taskTracking: true }, { id: 'codex', label: 'Codex', command: 'codex', canSupervise: true, taskTracking: true }, { id: 'antigravity', label: 'Antigravity', command: 'agy --mode accept-edits', canSupervise: true, taskTracking: false }, { id: 'pi', label: 'Pi', command: 'pi', canSupervise: true, taskTracking: false }, { id: 'opencode', label: 'OpenCode', command: 'opencode', canSupervise: true, taskTracking: false }, { id: 'shell', label: 'Terminal', command: '', canSupervise: false, taskTracking: false }], supervisorAgent: 'claude', home: '/Users/me' });
  vi.mocked(harnessApi.list).mockResolvedValue([ended, running]);
  vi.mocked(harnessApi.listSince).mockImplementation(async held => {
    const sessions = (await harnessApi.list()).map(({ lastOutput: _, ...row }) => row);
    const stamp = JSON.stringify(sessions);
    return { stamp, sessions: stamp === held ? null : sessions };
  });
  vi.mocked(harnessApi.resumable).mockResolvedValue([]);
  vi.mocked(sessionApi.access).mockResolvedValue(true);
  vi.mocked(harnessApi.ack).mockResolvedValue();
  // Memory is connected unless a test says otherwise: no connect card in the list
  resetMemoryConnection();
  vi.mocked(memoryApi.status).mockResolvedValue({ state: 'connected', endpoint: 'https://mcp.memory.teob.cc/mcp', since: 5, defaultMemory: 'mcr-agents', suggestedName: 'me' });
  // The list's choices live in the app's settings, shared by every test here
  useStore.setState({ liveList: DEFAULT_LIVE_LIST });
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); vi.restoreAllMocks(); vi.unstubAllGlobals(); useFeatures.setState({ status: null }); });

const rows = () => [...host.querySelectorAll('.hs-dir > ul > li')];
const folders = () => [...host.querySelectorAll('.hs-dir')];

it('only renders the previous and next session rows when selection changes', async () => {
  const third = { ...running, id: 'r3', title: 'Third session' };
  vi.mocked(harnessApi.list).mockResolvedValue([ended, running, third]);
  await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>));
  const rowButton = (title: string) => rows().find(r => r.textContent?.includes(title))!.querySelector('button')!;
  await act(async () => rowButton('Fixing tests').click());
  vi.mocked(hostedDetail).mockClear();
  await act(async () => rowButton('Third session').click());
  expect(vi.mocked(hostedDetail).mock.calls.map(([session]) => session.id).sort()).toEqual(['r1', 'r3']);
  expect(host.querySelector('.hs-dir li.selected')?.textContent).toContain('Third session');
});

const offerConversation = (on: boolean) => useFeatures.setState({ status: { preset: on ? 'beta' : 'stable', chosen: true, features: [{ id: 'conversation-view', channel: 'beta', label: '', summary: '', on, inUse: false, own: null }] } });

it('shares no class between Back and Forward and the update history, so neither takes the style of the other (MCR-554)', async () => {
  await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
  await act(async () => rows()[0].querySelector('button')!.click()); await flush();
  const classes = (el: Element) => [el, ...el.querySelectorAll('*')].flatMap(e => [...e.classList]);
  const page = document.createElement('div');
  page.innerHTML = renderToStaticMarkup(<><UpdateHistory releases={[{ version: '1.0.0', date: '2026-12-13', body: 'A change' }]}/><UpdateHistory releases={[]}/></>);
  const history = classes(page);
  expect(history).toContain('hs-update-history');
  expect(classes(document.querySelector('[aria-label="Session history"]')!).filter(c => history.includes(c))).toEqual([]);
});

it('offers a Beta opt-in on Stable and respects an explicit off (MCR-567)', async () => {
  const chat: Hosted = { ...running, harness: { ...withReport(running, 'done', '').harness!, agentSession: 'c1', attention: null } };
  vi.mocked(harnessApi.list).mockResolvedValue([chat]);
  await act(async () => root.render(<LiveWorkspace active recentDirectories={[]} sessionAccess/>)); await flush();
  await act(async () => rows()[0].querySelector('button')!.click()); await flush();
  const views = () => host.querySelectorAll('[aria-label="Session view"]').length;
  // Not read yet, or not readable
  expect(views()).toBe(0);
  act(() => offerConversation(true));
  expect(views()).toBe(1);
  act(() => offerConversation(false));
  expect(views()).toBe(1);
  expect(host.querySelector('button[aria-label="Conversation"]')?.getAttribute('title')).toContain('Enable Conversation (Beta)');
  const status = useFeatures.getState().status!;
  act(() => useFeatures.setState({ status: { ...status, features: [{ ...status.features[0], own: false }] } }));
  expect(views()).toBe(0);
});

it("links the short forms of a session's own folder in its Conversation view, and follows a changed setting (MCR-506)", async () => {
  const chat: Hosted = { ...running, harness: { ...withReport(running, 'done', '').harness!, agentSession: 'c1', attention: null } };
  vi.mocked(harnessApi.list).mockResolvedValue([chat]);
  const setting = (url: string) => ({ jira: [], repos: [{ folder: '/work', kind: 'github' as const, url: 'https://github.test/o/all' }, { folder: '/work/repo', kind: 'github' as const, url }] });
  useReferenceLinks.setState({ settings: setting('https://github.test/o/repo') });
  offerConversation(false);
  mockIPC((command, args) => {
    if (command === 'features_set') {
      expect(args).toEqual({ change: { id: 'conversation-view', on: true } });
      const status = useFeatures.getState().status!;
      return { ...status, features: [{ ...status.features[0], on: true, own: true }] };
    }
    if (command !== 'live_conversation') throw new Error(command);
    const { sessionId, provider, id } = args as Record<string, string>;
    return { sessionId, provider, id, revision: 'r', reset: true, hasOlder: false, hasNewer: false, events: [{ seq: 1, at: '', kind: 'assistant', text: 'See #88', tool: null, truncated: false, fact: null }] };
  });
  try {
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]} sessionAccess/>)); await flush();
    await act(async () => rows()[0].querySelector('button')!.click()); await flush();
    // The switch is two icons in the pane's title, not a row above the terminal
    const view = (name: string) => host.querySelector<HTMLButtonElement>(`.hs-pane-title .hs-pane-tools [aria-label="Session view"] button[aria-label="${name}"]`)!;
    expect(host.querySelectorAll('[aria-label="Session view"]')).toHaveLength(1);
    expect([view('Terminal').getAttribute('aria-pressed'), view('Conversation').getAttribute('aria-pressed')]).toEqual(['true', 'false']);
    await act(async () => view('Conversation').click()); await flush();
    expect([view('Terminal').getAttribute('aria-pressed'), view('Conversation').getAttribute('aria-pressed')]).toEqual(['false', 'true']);
    const link = () => host.querySelector<HTMLElement>('.hs-feed a');
    expect([link()?.textContent, link()?.title]).toEqual(['#88', 'https://github.test/o/repo/issues/88']);
    await act(async () => useReferenceLinks.getState().loaded({ settings: setting('https://github.test/o/moved') }));
    expect(link()?.title).toBe('https://github.test/o/moved/issues/88');
  } finally {
    clearMocks();
    useReferenceLinks.setState({ settings: { jira: [], repos: [] } });
  }
});

it('advances hosted row and Supervisor ages while the list stamp stays the same', async () => {
  vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] });
  try {
    const now = Date.now();
    const working: Hosted = { ...running, harness: {
      name: 'Fixing tests', profile: 'claude', state: 'working', since: now - 150_000,
      precise: true, agentSession: null, lastMessage: null, attention: null, status: 'running tests',
    } };
    const supervisor: Hosted = { ...working, id: 'supervisor', meta: { ...working.meta, role: 'supervisor' } };
    const done: Hosted = { ...working, id: 'done', harness: { ...working.harness!, state: 'idle', lastMessage: 'Fixed', lastMessageAt: now - 270_000 } };
    const justEnded = withReport({ ...ended, exit: { ...ended.exit!, at: now - 1000 } }, 'done', 'Run finished');
    vi.mocked(harnessApi.list).mockResolvedValue([working, supervisor, done, justEnded]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>));
    const rowLabels = () => rows().map(row => row.textContent).join('\n');
    const supervisorAge = () => host.querySelector('.hs-supervisor .hs-lead')?.textContent;
    expect(rowLabels()).toContain('Working 2m');
    expect(rowLabels()).toContain('Stopped 4m ago');
    expect(rowLabels()).toContain('exited with 0 · just now');
    expect(supervisorAge()).toBe('Working 2m');
    vi.mocked(hostedDetail).mockClear();
    await act(async () => { await vi.advanceTimersByTimeAsync(2_000); });
    expect(hostedDetail).not.toHaveBeenCalled();
    await act(async () => { await vi.advanceTimersByTimeAsync(28_000); });
    expect(rowLabels()).toContain('Working 3m');
    expect(rowLabels()).toContain('Stopped 5m ago');
    expect(rowLabels()).toContain('exited with 0 · 1 min ago');
    expect(supervisorAge()).toBe('Working 3m');
  } finally { vi.useRealTimers(); }
});

it('detaches a clipped slot in a visible window and keeps it attached when the window hides', async () => {
  slotHeight = 0;
  await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>));
  await act(async () => rows().find(row => row.textContent?.includes('Fixing tests'))?.querySelector('button')?.click());
  const terminal = () => host.querySelector('[data-terminal="r1"]');
  expect(terminal()).toBeNull();

  const resize = async (height: number) => {
    slotHeight = height;
    await act(async () => resizes.forEach(notify => notify()));
  };
  const intersect = async (height: number) => {
    intersectionHeight = height;
    await act(async () => intersections.forEach(notify => notify()));
  };
  intersectionHeight = 0;
  await resize(400);
  expect(terminal()).toBeNull();
  await intersect(400);
  expect(terminal()).not.toBeNull();
  expect(kept.protect).toHaveBeenLastCalledWith(new Set(['r1']));
  await resize(0);
  expect(terminal()).toBeNull();
  expect(unmounts[unmounts.length - 1]).toBe('r1');
  await resize(400);
  expect(terminal()).not.toBeNull();
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
  await act(async () => document.dispatchEvent(new Event('visibilitychange')));
  await resize(0);
  await intersect(0);
  expect(terminal()).not.toBeNull();
  hidden.mockReturnValue(false);
  slotHeight = intersectionHeight = 400;
  await act(async () => document.dispatchEvent(new Event('visibilitychange')));
  expect(terminal()).not.toBeNull();
  await intersect(0);
  expect(terminal()).toBeNull();
});

describe('hiding folders and cleaning up (MCR-107)', () => {
  const label = (path: string) => `[aria-label="Folder ${path}"]`;
  const hiddenRows = () => [...host.querySelectorAll('.hs-hidden-row')].map(r => [r.querySelector('.hs-hidden-path')!.getAttribute('title'), r.querySelector('.hs-hidden-why')!.textContent]);
  const openHidden = async () => { const toggle = host.querySelector('.hs-hidden .hs-earlier-toggle') as HTMLButtonElement; if (toggle.getAttribute('aria-expanded') !== 'true') await act(async () => toggle.click()); };

  it('hides a folder without a running session, keeps it in Hidden folders, and shows it again', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'codex', id: 'old-1', cwd: '/Users/me/legacy', modified: 5 }]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    // A folder with a running session has no Hide; one with history only has
    expect(host.querySelector('button[aria-label="Hide folder /work/repo"]')).toBeNull();
    await act(async () => (host.querySelector('button[aria-label="Hide folder /Users/me/legacy"]') as HTMLButtonElement).click());
    expect(host.querySelector(label('/Users/me/legacy'))).toBeNull();
    expect(host.querySelector('.hs-hidden .hs-earlier-toggle')!.textContent).toContain('Hidden folders · 1');
    await openHidden();
    expect(hiddenRows()).toEqual([['/Users/me/legacy', 'hidden by you']]);
    // Kept in the app's settings, not in the harness
    expect(useStore.getState().liveList.hiddenFolders).toEqual(['/Users/me/legacy']);
    await act(async () => (host.querySelector('button[aria-label="Show folder /Users/me/legacy"]') as HTMLButtonElement).click());
    expect(host.querySelector(label('/Users/me/legacy'))).not.toBeNull();
    expect(host.querySelector('.hs-hidden')).toBeNull();
  });

  it('shows a hidden folder again as soon as a session runs there, and hides it again when it has ended', async () => {
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, hiddenFolders: ['/work/repo'] } });
    vi.mocked(harnessApi.list).mockResolvedValue([ended]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.querySelector(label('/work/repo'))).toBeNull();
    // A new session there, waiting for the person: it must be in sight
    vi.mocked(harnessApi.list).mockResolvedValue([ended, { ...running, harness: { name: 'Asks', named: true, profile: 'claude', state: 'waiting', since: 1, precise: true, attention: { kind: 'permission', text: 'Bash?', since: 1 }, lastMessage: null } as Hosted['harness'] }]);
    await act(async () => { await new Promise(r => setTimeout(r, 2100)); }); await flush();
    expect(host.querySelector(label('/work/repo'))).not.toBeNull();
    expect(host.querySelector('.hs-hidden')).toBeNull();
    vi.mocked(harnessApi.list).mockResolvedValue([ended]);
    await act(async () => { await new Promise(r => setTimeout(r, 2100)); }); await flush();
    expect(host.querySelector(label('/work/repo'))).toBeNull();
  });

  it('leaves out folders that are gone and agents\' temporary folders, says why, and the switch turns it off', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    vi.mocked(harnessApi.resumable).mockResolvedValue([
      { agent: 'claude', id: 'p1', cwd: '/private/tmp/claude-501/x/scratchpad', modified: 9 },
      { agent: 'claude', id: 'p2', cwd: '/Users/me/work/agent-mcr/.claude/live-check/hooks', modified: 8 },
      { agent: 'codex', id: 'p3', cwd: '/Users/me/api', modified: 7 },
      { agent: 'claude', id: 'p4', cwd: '/Users/me/old', modified: 6, gone: true },
      { agent: 'claude', id: 'p5', cwd: '/Users/me/work/agent-mcr/.claude/worktrees/mcr-49-memory', modified: 5, gone: true },
    ]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(folders().map(f => f.getAttribute('aria-label'))).toEqual(['Folder /work/repo', 'Folder /Users/me/api']);
    await openHidden();
    expect(hiddenRows().sort()).toEqual([
      ['/Users/me/old', 'folder gone'],
      ['/Users/me/work/agent-mcr/.claude/live-check/hooks', 'temporary'],
      ['/Users/me/work/agent-mcr/.claude/worktrees/mcr-49-memory', 'folder gone'],
      ['/private/tmp/claude-501/x/scratchpad', 'temporary'],
    ]);
    // Shown again by the person: the rule does not take it back
    await act(async () => (host.querySelector('button[aria-label="Show folder /private/tmp/claude-501/x/scratchpad"]') as HTMLButtonElement).click());
    expect(host.querySelector(label('/private/tmp/claude-501/x/scratchpad'))).not.toBeNull();
    // The switch off: everything is in the list
    await act(async () => useStore.getState().setLiveList(p => ({ ...p, hideNoise: false })));
    expect(host.querySelector('.hs-hidden')).toBeNull();
    expect(folders()).toHaveLength(6);
  });

  it('hides a past session, and shows the folder\'s hidden ones again', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'old-1', cwd: '/work/repo', modified: 5, title: 'First try' }, { agent: 'claude', id: 'old-2', cwd: '/work/repo', modified: 4, title: 'Second try' }, { agent: 'codex', id: 'x-1', cwd: '/Users/me/api', modified: 3, title: 'Elsewhere' }]);
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, hiddenSessions: ['x-1'] } });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const earlier = () => host.querySelector('[aria-label="Folder /work/repo"] .hs-earlier')!;
    expect(earlier().querySelector('.hs-earlier-toggle')!.textContent).toContain('Earlier · 2');
    await act(async () => (earlier().querySelector('.hs-earlier-toggle') as HTMLButtonElement).click());
    await act(async () => (host.querySelector('button[aria-label="Hide session First try"]') as HTMLButtonElement).click());
    expect(earlier().querySelector('.hs-earlier-toggle')!.textContent).toContain('Earlier · 1');
    expect(earlier().textContent).not.toContain('First try');
    // The other folder's only past session is hidden: the folder goes to Hidden folders with that reason
    await openHidden();
    expect(hiddenRows()).toEqual([['/Users/me/api', 'its sessions hidden']]);
    // "show them" brings back this folder's, not the other folder's
    await act(async () => (earlier().querySelector('.hs-earlier-unhide') as HTMLButtonElement).click());
    expect(useStore.getState().liveList.hiddenSessions).toEqual(['x-1']);
    expect(earlier().textContent).toContain('First try');
  });

  it('shows a folder the person hid again also when it is gone or temporary', async () => {
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, hiddenFolders: ['/private/tmp/x/scratchpad'] } });
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'p1', cwd: '/private/tmp/x/scratchpad', modified: 9 }]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await openHidden();
    expect(hiddenRows()).toEqual([['/private/tmp/x/scratchpad', 'hidden by you']]);
    await act(async () => (host.querySelector('button[aria-label="Show folder /private/tmp/x/scratchpad"]') as HTMLButtonElement).click());
    // Not hidden again with the next reason: it is in the list
    expect(host.querySelector(label('/private/tmp/x/scratchpad'))).not.toBeNull();
    expect(host.querySelector('.hs-hidden')).toBeNull();
  });

  it('drops only hidden past sessions that left the history, and keeps every folder choice', async () => {
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, hiddenFolders: ['/Users/me/old', '/Users/me/api'], shownFolders: ['/Users/me/gone-for-good'], hiddenSessions: ['left-history', 'p3'] } });
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'codex', id: 'p3', cwd: '/Users/me/api', modified: 7 }]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    // An install that answered the background question before this build: the welcome card is done (MCR-251 S2)
    expect(useStore.getState().liveList).toEqual({ ...DEFAULT_LIVE_LIST, hiddenFolders: ['/Users/me/old', '/Users/me/api'], shownFolders: ['/Users/me/gone-for-good'], hiddenSessions: ['p3'], welcome: 'done' });
  });

  it('keeps every folder choice when the status arrives last, or without the profile of a folder\'s history', async () => {
    const kept = { ...DEFAULT_LIVE_LIST, hiddenFolders: ['/Users/me/api'], shownFolders: ['/private/tmp/x'] };
    useStore.setState({ liveList: kept });
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'codex', id: 'p3', cwd: '/Users/me/api', modified: 7 }]);
    const status = await vi.mocked(harnessApi.status)();
    let arrive: (s: typeof status) => void = () => {};
    vi.mocked(harnessApi.status).mockReturnValue(new Promise(r => { arrive = r; }));
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => arrive({ ...status, profiles: status.profiles.filter(p => p.id !== 'codex') })); await flush();
    expect(useStore.getState().liveList).toEqual({ ...kept, welcome: 'done' });
  });

  it.each(['done', 'needs_human'] as const)('keeps an ended row with an open %s report until it is marked as seen', async report => {
    const dir = '/tmp/reports';
    const reported = withReport({ ...ended, cwd: dir, title: 'Reporter', cwdGone: true }, report, 'Read this report');
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, hiddenFolders: [dir] } });
    vi.mocked(harnessApi.list).mockResolvedValue([running, reported]);
    vi.mocked(harnessApi.ack).mockImplementation(async () => {
      vi.mocked(harnessApi.list).mockResolvedValue([running, { ...reported, harness: { ...reported.harness!, attention: null } }]);
    });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const row = host.querySelector<HTMLButtonElement>('.hs-dir .needs-you .hs-item')!;
    expect(row.textContent).toContain('Read this report');
    expect(host.querySelector('.hs-cleanup')).toBeNull();
    await act(async () => row.click()); await flush();
    expect(harnessApi.ack).not.toHaveBeenCalled();
    expect(host.querySelector('[data-terminal="e1"]')).not.toBeNull();
    await act(async () => button('Actions for Reporter').click());
    const seen = [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.includes('Mark report as seen'))!;
    await act(async () => seen.click()); await flush();
    expect(harnessApi.ack).toHaveBeenCalledWith('e1', 5);
    expect(rows().map(r => r.textContent).join(' ')).not.toContain('Reporter');
    expect(harnessApi.forget).not.toHaveBeenCalled();
    expect(harnessApi.signal).not.toHaveBeenCalled();
  });
});

describe('executors in a worktree below their lead (MCR-133)', () => {
  const lead: Hosted = { ...running, id: 'lead', cwd: '/work/teob-ai', started: 1, harness: { profile: 'claude', state: 'idle', name: 'Lead' } as Hosted['harness'] };
  const wt = '/work/teob-ai/.claude/worktrees/agent-mcr-129';
  const worker: Hosted = { ...running, id: 'w1', cwd: wt, started: 2, harness: { profile: 'claude', state: 'working', name: 'Worker', supervisor: 'lead' } as Hosted['harness'] };

  it('starts from the repository when the only row is a worktree beside it', async () => {
    const path = '/work/beside';
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...worker, cwd: path, harness: { ...worker.harness!, supervisor: null,
      worktree: { path, repo: '/work/repo', checkout: { Branch: { branch: 'feature/new' } } } } }]);
    vi.mocked(harnessApi.spawn).mockResolvedValue(running);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(rows()[0].querySelector('.hs-rel.subdir')?.textContent).toBe('feature/new');
    await act(async () => button('Start a session in /work/repo').click()); await flush();
    const start = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(item => item.textContent?.startsWith('Claude'));
    await act(async () => start!.click()); await flush();
    expect(vi.mocked(harnessApi.spawn).mock.lastCall?.slice(0, 2)).toEqual(['claude', '/work/repo']);
  });

  it('lists the executor in its lead\'s section with a tag, and its folder\'s earlier conversations there too', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([lead, worker]);
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'old', cwd: '/work/teob-ai/.claude/worktrees/agent-mcr-120', modified: 1, title: 'Earlier worker' }]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(folders().map(f => f.getAttribute('aria-label'))).toEqual(['Folder /work/teob-ai']);
    expect(rows().map(r => [r.getAttribute('data-depth'), r.querySelector('.hs-rel.subdir')?.textContent ?? null])).toEqual([[null, null], ['1', 'agent-mcr-129']]);
    expect(rows()[1].querySelector('.hs-rel.subdir')!.getAttribute('title')).toBe(`Works in ${wt}`);
    await act(async () => (host.querySelector('.hs-earlier-toggle') as HTMLButtonElement).click());
    const earlier = host.querySelector('.hs-earlier-row .hs-resume')!;
    expect(earlier.querySelector('.hs-rel.subdir')?.textContent).toBe('agent-mcr-120');
    expect(earlier.getAttribute('title')).toContain('in /work/teob-ai/.claude/worktrees/agent-mcr-120');
    // A session is still started in the section's own folder
    expect(button('Start a session in /work/teob-ai')).not.toBeNull();
  });

  it('keeps a running executor in the same section and order when its lead exits', async () => {
    const peer = { ...running, id: 'peer', cwd: lead.cwd, started: 1.5, title: 'Other session' };
    vi.mocked(harnessApi.list).mockResolvedValue([peer, worker, lead]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const names = () => rows().map(r => r.querySelector('.hs-actions button')?.getAttribute('aria-label'));
    expect(names()).toEqual(['Actions for Lead', 'Actions for Worker', 'Actions for Other session']);
    vi.mocked(harnessApi.list).mockResolvedValue([peer, worker, { ...lead, exit: ended.exit }]);
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect(folders().map(f => f.getAttribute('aria-label'))).toEqual(['Folder /work/teob-ai']);
    expect(names()).toEqual(['Actions for Worker', 'Actions for Other session']);
    expect(rows()[0].querySelector('.hs-rel.subdir')?.textContent).toBe('agent-mcr-129');
    expect(rows()[0].textContent).not.toContain('under Lead');
  });
});

describe('Live workspace', () => {
  it('gives its terminals the same session check while the same sessions run, and a new one when that changes', async () => {
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => (host.querySelector('.hs-item') as HTMLButtonElement).click()); await flush();
    givenIsSession.length = 0;
    // Two refreshes of an unchanged list
    await act(async () => { await new Promise(r => setTimeout(r, 4200)); }); await flush();
    expect(givenIsSession).toHaveLength(0);
    // A session ends: the check changes, and says so
    vi.mocked(harnessApi.list).mockResolvedValue([ended, { ...running, exit: { code: 0, signal: null, at: 9 } }]);
    await act(async () => { await new Promise(r => setTimeout(r, 2100)); }); await flush();
    expect(givenIsSession).toHaveLength(1);
    expect((givenIsSession[0] as (id: string) => boolean)('r1')).toBe(false);
  }, 10000);

  it('uses indexed names consistently in the sidebar and terminal header', async () => {
    const session: Hosted = { ...running, title: 'Codex', meta: { profile: 'codex', label: 'Codex' }, harness: { name: 'Codex', named: false, profile: 'codex', state: 'idle', since: 1, precise: true, agentSession: 'conversation', attention: null, lastMessage: null } };
    vi.mocked(harnessApi.list).mockResolvedValue([session]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]} titles={{ conversation: 'Fix authentication retries' }}/>)); await flush();
    expect(host.querySelector('.hs-item strong')?.textContent?.trim()).toBe('Fix authentication retries');
    expect(host.querySelector('.hs-item strong')?.getAttribute('title')).toBe('Fix authentication retries');
    await act(async () => (host.querySelector('.hs-item') as HTMLButtonElement).click()); await flush();
    expect(host.querySelector('.hs-pane:not([hidden]) .hs-pane-title strong')?.textContent).toBe('Fix authentication retries');
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]} titles={{ conversation: 'Repair the cache' }}/>)); await flush();
    expect(host.querySelector('.hs-item strong')?.textContent?.trim()).toBe('Repair the cache');
  });

  it('says that the service could not read its state file, where the file is kept, and lets the person put that away', async () => {
    const status = await vi.mocked(harnessApi.status)();
    const notice = { at: 1, kind: 'partial' as const, kept: '/cfg/harness-state.unread-20261119-220000.json', lost: ['tasks: t2', 'notes: all of it'], why: '', frozen: false };
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, storeNotice: notice });
    vi.mocked(harnessApi.storeNoticeSeen).mockResolvedValue(null);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const alert = host.querySelector('.hs-store-notice')!;
    expect(alert.textContent).toContain('tasks: t2; notes: all of it');
    expect(alert.textContent).toContain('/cfg/harness-state.unread-20261119-220000.json');
    expect(alert.textContent).toContain('put it back as harness-state.json');
    await act(async () => (alert.querySelector('button') as HTMLButtonElement).click()); await flush();
    expect(harnessApi.storeNoticeSeen).toHaveBeenCalledTimes(1);
    expect(host.querySelector('.hs-store-notice')).toBeNull();
  });

  it('keeps saying that the service saves nothing while it could not keep the unread file', async () => {
    const status = await vi.mocked(harnessApi.status)();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, storeNotice: { at: 1, kind: 'unread', kept: '', lost: [], why: 'Syntax error at line 1 column 3', frozen: true } });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const alert = host.querySelector('.hs-store-notice')!;
    expect(alert.textContent).toContain('started with an empty store');
    expect(alert.textContent).toContain('saves nothing');
    expect(alert.textContent).toContain('types no tasks');
    expect(alert.querySelector('button')).toBeNull();
  });

  it('keeps the app visible when a legacy service returns no launch profiles', async () => {
    const status = await vi.mocked(harnessApi.status)();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, profiles: null } as unknown as typeof status);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.querySelector('[role="alert"]')?.textContent).toContain('older harness service');
    expect(button('Add project')).not.toBeNull();
  });

  it('refreshes every launch choice after a change and keeps running sessions visible', async () => {
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const status = await vi.mocked(harnessApi.status).mock.results[0].value;
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, profiles: [{ id: 'pi', label: 'Pi', command: 'pi', canSupervise: false, taskTracking: false }], supervisorAgent: 'claude' });
    await act(async () => window.dispatchEvent(new Event(HARNESS_PREFERENCES_CHANGED))); await flush();
    await act(async () => button('Start a session in /work/repo').click());
    expect([...host.querySelectorAll('[role="menuitem"]')].map(b => b.textContent?.trim())).toEqual(['Pi']);
    expect(host.textContent).toContain('Fixing tests');
    // The Supervisor's agent is its role's (MCR-406)
    expect(host.querySelector('.hs-supervisor-open')?.getAttribute('title')).toContain('Supervisor: Claude Code');
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, profiles: [], supervisorAgent: null });
    await act(async () => window.dispatchEvent(new Event(HARNESS_PREFERENCES_CHANGED))); await flush();
    expect(button('Start a session in /work/repo').disabled).toBe(true);
    expect((host.querySelector('.hs-supervisor-open') as HTMLButtonElement).disabled).toBe(true);
    await act(async () => button('Customise Supervisor role').click());
    expect(useStore.getState()).toMatchObject({ settingsOpen: true, settingsTarget: 'supervisor' });
    expect(harnessApi.supervisor).not.toHaveBeenCalled();
    useStore.getState().setSettingsOpen(false);
    expect(useStore.getState().settingsTarget).toBeUndefined();
    expect(host.textContent).toContain('Fixing tests');
  });

  // Review r11: a new Supervisor needs its agent; the install check that found it missing for sure says so
  it('opens no new Supervisor before the install check answered (review r12)', async () => {
    let answer: (ids: string[] | null) => void = () => {};
    vi.mocked(harnessApi.installedAgents).mockReturnValue(new Promise(resolve => { answer = resolve; }));
    const status = await vi.mocked(harnessApi.status)();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, agents: [] });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const open = () => host.querySelector('.hs-supervisor-open') as HTMLButtonElement;
    expect(open().disabled).toBe(true);
    expect(open().getAttribute('title')).toContain('(looking for agents…)');
    await act(async () => answer(['claude'])); await flush();
    expect(open().disabled).toBe(false);
  });

  it('opens no new Supervisor whose agent the install check found missing', async () => {
    vi.mocked(harnessApi.installedAgents).mockResolvedValue(['codex']);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const open = host.querySelector('.hs-supervisor-open') as HTMLButtonElement;
    expect(open.disabled).toBe(true);
    expect(open.getAttribute('title')).toContain('Supervisor: Claude Code, not installed');
    expect(harnessApi.supervisor).not.toHaveBeenCalled();
    // When the check cannot tell (PATH reads the folder), it is offered
    vi.mocked(harnessApi.installedAgents).mockResolvedValue(null);
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect((host.querySelector('.hs-supervisor-open') as HTMLButtonElement).disabled).toBe(false);
  });

  // Owner, 10 Dec 2026 (MCR-406): the "+" menu offers what is installed, and only the terminal when nothing is
  describe('offers only installed agents', () => {
    const plus = async () => {
      await act(async () => button('Start a session in /work/repo').click());
      return [...host.querySelectorAll('[role="menuitem"]')].map(b => ({ text: b.textContent?.trim(), disabled: (b as HTMLButtonElement).disabled }));
    };
    const withAgents = async () => {
      const status = await harnessApi.status();
      vi.mocked(harnessApi.status).mockResolvedValue({ ...status, agents: agents(), agentProfiles: [] });
    };
    it('lists the installed agents and the terminal', async () => {
      await withAgents();
      vi.mocked(harnessApi.installedAgents).mockResolvedValue(['claude', 'pi']);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      expect((await plus()).map(i => i.text)).toEqual(['Claude Code', 'Pi', 'Terminal']);
    });
    it('offers only the terminal when no agent is installed', async () => {
      await withAgents();
      vi.mocked(harnessApi.installedAgents).mockResolvedValue([]);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      expect((await plus()).map(i => i.text)).toEqual(['Terminal']);
    });
    it('says it is looking while the check has not answered', async () => {
      await withAgents();
      vi.mocked(harnessApi.installedAgents).mockReturnValue(new Promise(() => {}));
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      expect(await plus()).toEqual([{ text: 'Terminal', disabled: false }, { text: 'Looking for agents…', disabled: true }]);
    });
    it('New agent starts on an agent before Pi, a terminal app (review r27, 2)', async () => {
      let controller: LiveControllerContext | undefined;
      pluginRegistry.register(createPlugin({ id: 'mcr-406-dialog-pi', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
      try {
        await withAgents();
        vi.mocked(harnessApi.installedAgents).mockResolvedValue(['pi', 'opencode']);
        await act(async () => root.render(<LiveWorkspace active recentDirectories={['/Users/me/new']}/>)); await flush();
        await act(async () => controller!.sidebarState!.openNewAgentInDir('/Users/me/new')); await flush();
        const start = [...document.querySelectorAll('button')].find(b => b.textContent?.trim().startsWith('Start ')) as HTMLButtonElement;
        expect(start.textContent?.trim()).toBe('Start OpenCode');
      } finally {
        pluginRegistry.unregister('mcr-406-dialog-pi');
      }
    });
    it('New agent\'s default follows the offers until the person picks (review r28)', async () => {
      let controller: LiveControllerContext | undefined;
      pluginRegistry.register(createPlugin({ id: 'mcr-406-dialog-follow', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
      try {
        await withAgents();
        vi.mocked(harnessApi.installedAgents).mockResolvedValue(['pi']);
        await act(async () => root.render(<LiveWorkspace active recentDirectories={['/Users/me/new']}/>)); await flush();
        // OpenCode installed meanwhile; Settings' check makes Live ask again
        vi.mocked(harnessApi.installedAgents).mockResolvedValue(['pi', 'opencode']);
        await act(async () => { window.dispatchEvent(new Event(AGENTS_CHECKED)); }); await flush();
        await act(async () => controller!.sidebarState!.openNewAgentInDir('/Users/me/new')); await flush();
        const start = () => ([...document.querySelectorAll('button')].find(b => b.textContent?.trim().startsWith('Start ')) as HTMLButtonElement).textContent?.trim();
        expect(start()).toBe('Start OpenCode');
        // The person picks Pi: a later change of the offers keeps it
        const pill = [...document.querySelectorAll('.hs-pill')].find(b => b.textContent?.includes('Pi')) as HTMLButtonElement;
        await act(async () => pill.click()); await flush();
        vi.mocked(harnessApi.installedAgents).mockResolvedValue(['pi', 'opencode', 'claude']);
        await act(async () => { window.dispatchEvent(new Event(AGENTS_CHECKED)); }); await flush();
        expect(start()).toBe('Start Pi');
        // Pi goes away: the default stands in; Pi comes back: the person's pick does too (review r29)
        vi.mocked(harnessApi.installedAgents).mockResolvedValue(['opencode', 'claude']);
        await act(async () => { window.dispatchEvent(new Event(AGENTS_CHECKED)); }); await flush();
        expect(start()).not.toBe('Start Pi');
        vi.mocked(harnessApi.installedAgents).mockResolvedValue(['pi', 'opencode', 'claude']);
        await act(async () => { window.dispatchEvent(new Event(AGENTS_CHECKED)); }); await flush();
        expect(start()).toBe('Start Pi');
      } finally {
        pluginRegistry.unregister('mcr-406-dialog-follow');
      }
    });
    it('New agent starts on an installed agent and offers no conversation of a missing one (review r1)', async () => {
      let controller: LiveControllerContext | undefined;
      pluginRegistry.register(createPlugin({ id: 'mcr-406-dialog', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
      try {
        await withAgents();
        // The check answers after the dialog is open (review r2): two renders
        let answer: (ids: string[]) => void = () => {};
        vi.mocked(harnessApi.installedAgents).mockReturnValue(new Promise(r => { answer = r; }));
        vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'c-1', cwd: '/Users/me/new', modified: 5, title: 'Claude talk' }, { agent: 'codex', id: 'x-1', cwd: '/Users/me/new', modified: 4, title: 'Codex talk' }]);
        await act(async () => root.render(<LiveWorkspace active recentDirectories={['/Users/me/new']}/>)); await flush();
        await act(async () => controller!.sidebarState!.openNewAgentInDir('/Users/me/new')); await flush();
        // While it looks: no conversation to pick, and Terminal is not taken as the choice
        expect([...document.querySelectorAll('.hs-session-pick')].some(b => b.textContent?.includes('talk'))).toBe(false);
        expect(document.body.textContent).not.toContain('No past sessions recorded');
        const startButton = () => [...document.querySelectorAll('button')].find(b => b.textContent?.trim().startsWith('Start ')) as HTMLButtonElement;
        expect(startButton().textContent?.trim()).not.toBe('Start Terminal');
        await act(async () => answer(['codex'])); await flush();
        const start = startButton();
        expect(start.textContent?.trim()).toBe('Start Codex');
        expect(start.disabled).toBe(false);
        const picks = [...document.querySelectorAll('.hs-session-pick')].map(b => b.textContent ?? '');
        expect(picks.some(t => t.includes('Codex talk'))).toBe(true);
        expect(picks.some(t => t.includes('Claude talk'))).toBe(false);
      } finally {
        pluginRegistry.unregister('mcr-406-dialog');
      }
    });
    // Review r18: an older service that starts none of them with this build's line says what to do in the dialog
    it.each([
      [['antigravity'], 'Background processes says why it was not updated'],
      [[], 'No agent was found on your PATH. Settings → Agents shows what it found, and the install guides.'],
    ])('says what to do when an older service starts none of the agents (installed: %j)', async (installed, says) => {
      let controller: LiveControllerContext | undefined;
      pluginRegistry.register(createPlugin({ id: 'mcr-406-legacy-empty', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
      try {
        const status = await harnessApi.status();
        vi.mocked(harnessApi.status).mockResolvedValue({ ...status, agents: agents(), agentProfiles: [], legacyService: true, profiles: [] });
        vi.mocked(harnessApi.installedAgents).mockResolvedValue(installed);
        await act(async () => root.render(<LiveWorkspace active recentDirectories={['/Users/me/new']}/>)); await flush();
        await act(async () => controller!.sidebarState!.openNewAgentInDir('/Users/me/new')); await flush();
        // It points where the reason is, not at a restart button that is not there; nothing installed is said as such (review r19, 1)
        expect(document.body.textContent).toContain(says);
      } finally {
        pluginRegistry.unregister('mcr-406-legacy-empty');
      }
    });
    // Review r16, 2: a folder whose past sessions are all of agents not installed says so, not that none were recorded
    it('says a folder has past sessions of agents not installed', async () => {
      let controller: LiveControllerContext | undefined;
      pluginRegistry.register(createPlugin({ id: 'mcr-406-missing', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
      try {
        await withAgents();
        vi.mocked(harnessApi.installedAgents).mockResolvedValue(['claude']);
        vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'codex', id: 'x-1', cwd: '/Users/me/new', modified: 4, title: 'Codex talk' }]);
        await act(async () => root.render(<LiveWorkspace active recentDirectories={['/Users/me/new']}/>)); await flush();
        await act(async () => controller!.sidebarState!.openNewAgentInDir('/Users/me/new')); await flush();
        expect(document.body.textContent).toContain('This folder has past sessions, but not of an installed agent.');
        expect(document.body.textContent).not.toContain('No past sessions recorded');
      } finally {
        pluginRegistry.unregister('mcr-406-missing');
      }
    });
    // Review r16, 1: a role's first start names the agent this page checked, so the service refuses it if the
    // role moved meanwhile
    it('a first start of a role sends the agent it checked', async () => {
      let controller: LiveControllerContext | undefined;
      pluginRegistry.register(createPlugin({ id: 'mcr-406-role', name: 'Start', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
      try {
        const status = await harnessApi.status();
        vi.mocked(harnessApi.status).mockResolvedValue({ ...status, agents: agents(), agentProfiles: [{ id: 'dev@dev', label: 'dev', adapter: 'codex', role: 'dev', usable: true } as never] });
        vi.mocked(harnessApi.installedAgents).mockResolvedValue(['codex']);
        vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check: { checked: 'done', shell: 'zsh', posix: true, agents: [{ id: 'codex', path: '/opt/bin/codex', function: false, version: '0.80.0' }] } });
        vi.mocked(harnessApi.spawn).mockResolvedValue(running);
        await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
        await act(async () => { await controller!.sidebarState!.startSession('dev@dev', '/work/repo'); }); await flush();
        expect(harnessApi.agentReady).toHaveBeenCalledWith('codex', '/work/repo');
        expect(harnessApi.spawn).toHaveBeenCalledWith('dev@dev', '/work/repo', 120, 32, undefined, undefined, undefined, 'codex');
      } finally {
        pluginRegistry.unregister('mcr-406-role');
      }
    });
    // Review r19, 3: a check Settings → Agents completed updates this page's menus at once
    it('offers an agent a check in Settings found, without waiting for the next focus', async () => {
      await withAgents();
      vi.mocked(harnessApi.installedAgents).mockResolvedValue(['claude']);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      vi.mocked(harnessApi.installedAgents).mockResolvedValue(['claude', 'codex']);
      await act(async () => { window.dispatchEvent(new Event(AGENTS_CHECKED)); }); await flush();
      expect((await plus()).map(i => i.text)).toEqual(['Claude Code', 'Codex', 'Terminal']);
    });
    // Review r22, 3: an ask that a later one overtook changes nothing when it answers last
    it('keeps the newest ask of the installed list when an older one answers last', async () => {
      await withAgents();
      vi.mocked(harnessApi.installedAgents).mockResolvedValue(['claude']);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      let old: (ids: string[]) => void = () => {};
      vi.mocked(harnessApi.installedAgents).mockReturnValueOnce(new Promise(r => { old = r; })).mockResolvedValueOnce(['claude', 'codex']);
      await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
      await act(async () => { window.dispatchEvent(new Event(AGENTS_CHECKED)); }); await flush();
      await act(async () => old(['claude'])); await flush();
      expect((await plus()).map(i => i.text)).toEqual(['Claude Code', 'Codex', 'Terminal']);
    });
    it('offers every agent when the shell could not tell, and the start checks its own', async () => {
      await withAgents();
      vi.mocked(harnessApi.installedAgents).mockResolvedValue(null);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      expect((await plus()).map(i => i.text)).toEqual(['Claude Code', 'Codex', 'Antigravity', 'Pi', 'OpenCode', 'Terminal']);
    });
  });

  it('says on a delivering profile in the "+" menu that it pushes and merges without asking (MCR-251 17755)', async () => {
    const status = await vi.mocked(harnessApi.status)();
    const lead = { version: 2, role: 'lead', summary: 'Leads one track', effort: 'high' };
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, agentProfiles: [
      { ...lead, id: 'lead@claude-opus', adapter: 'claude', model: 'opus', mode: 'acceptEdits', deliversWithoutAsking: true },
      { ...lead, id: 'lead@codex', adapter: 'codex', mode: 'workspace-write', deliversWithoutAsking: false },
    ] });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => button('Start a session in /work/repo').click());
    const title = (id: string) => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.trim() === id) as HTMLElement).getAttribute('title');
    expect(title('lead@claude-opus')).toBe('Leads one track (lead@claude-opus; model opus, effort high, mode acceptEdits). Pushes branches and merges pull requests without asking.');
    expect(title('lead@codex')).toBe('Leads one track (lead@codex; effort high, mode workspace-write)');
  });

  it('lists sessions under their folder, with the state on the dot', async () => {
    await act(async () => root.render(<LiveWorkspace active recentDirectories={['/work/repo']}/>)); await flush();
    // One section per folder, headed by its path (home as ~)
    expect(folders().map(f => [f.querySelector('.hs-dir-path')?.textContent, f.querySelector('.hs-dir-path')?.getAttribute('title')])).toEqual([['/work/repo', '/work/repo']]);
    expect(folders()[0].className).toContain('live');
    const items = [...host.querySelectorAll('.hs-item strong')].map(e => e.textContent?.trim());
    // An unnamed session goes by the title its agent gave it; the agent kind is a mark; the folder is the section
    expect(items).toEqual(['Fixing tests']);
    expect([...host.querySelectorAll('.hs-item .hs-mark')].map(e => e.getAttribute('aria-label'))).toEqual(['Claude Code']);
    // The dot carries the state; pid and output age are not in the row
    expect(rows().map(li => li.textContent).join(' ')).not.toMatch(/pid|output|running/);
    expect(host.querySelector('.hs-dot.running')?.getAttribute('aria-label')).toBe('running');
    expect(host.querySelector('.hs-dot.exited')).toBeNull();
    expect(host.textContent).not.toContain('Runner pid');
  });

  it('drops a naturally ended row on the next poll and resumes its earlier conversation in one click', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      await act(async () => rows()[0].querySelector('button')!.click()); await flush();
      vi.mocked(harnessApi.list).mockResolvedValue([{ ...running, exit: { code: 0, signal: null, at: Date.now() } }]);
      vi.mocked(harnessApi.resumable).mockResolvedValue([{ id: 'conversation', agent: 'claude', cwd: running.cwd, title: running.title, modified: 5 }]);
      await act(async () => { await vi.advanceTimersByTimeAsync(2_000); }); await flush();
      expect(rows()).toHaveLength(0);
      expect(host.querySelector('[data-terminal="r1"]')).not.toBeNull();
      expect(harnessApi.forget).not.toHaveBeenCalled();
      const fresh: Hosted = { ...running, id: 'r2' };
      vi.mocked(harnessApi.spawn).mockImplementation(async () => {
        vi.mocked(harnessApi.list).mockResolvedValue([fresh]);
        vi.mocked(harnessApi.resumable).mockResolvedValue([]);
        return fresh;
      });
      await act(async () => host.querySelector<HTMLButtonElement>('.hs-earlier-toggle')!.click());
      await act(async () => host.querySelector<HTMLButtonElement>('.hs-earlier .hs-resume')!.click()); await flush();
      expect(harnessApi.spawn).toHaveBeenCalledWith('', '', 120, 32, 'conversation');
      expect(host.querySelector('[data-terminal="r2"]')).not.toBeNull();
    } finally { vi.useRealTimers(); }
  });

  it('an Antigravity session takes executors and restarts, while a terminal like Pi does not (MCR-319 / MCR-320)', async () => {
    const agy: Hosted = { ...running, id: 'a1', started: 3, title: 'Agy work', argv: ['/bin/zsh', '-l', '-i', '-c', 'exec agy --mode accept-edits'], meta: { label: 'Antigravity', profile: 'antigravity' } };
    const pi: Hosted = { ...running, id: 'p1', started: 2, title: 'Pi term', argv: ['/bin/zsh', '-l', '-i', '-c', 'exec pi'], meta: { label: 'Pi', profile: 'pi' } };
    vi.mocked(harnessApi.list).mockResolvedValue([agy, pi, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const items = () => [...host.querySelectorAll('[role="menuitem"]')].map(b => b.textContent?.trim());
    const options = (label: string) => [...host.querySelectorAll(`form[aria-label="Connect ${label} to a supervisor"] option`)].map(o => o.textContent);
    await act(async () => button('Actions for Agy work').click());
    expect(items()).toEqual(['New executor (Claude Code) · Beta', 'New executor (Codex) · Beta', 'New executor (Antigravity) · Beta', 'Connect to supervisor…', 'Colour…', 'Copy reference', 'Restart (reload settings)', 'Close session']);
    await act(async () => button('Actions for Agy work').click());
    // Pi takes no executor and is offered as nobody's supervisor
    await act(async () => button('Actions for Pi term').click());
    expect(items()).toEqual(['Connect to supervisor…', 'Colour…', 'Copy reference', 'Close session']);
    await act(async () => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes('Connect to supervisor')) as HTMLButtonElement).click()); await flush();
    expect(options('Pi term')).toEqual(['Works for…', 'Agy work', 'Fixing tests']);
    await act(async () => byText('Cancel').click()); await flush();
    // Fixing tests may pick Agy work, not Pi
    await act(async () => button('Actions for Fixing tests').click());
    expect(items()).toContain('New executor (Antigravity) · Beta');
    await act(async () => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes('Connect to supervisor')) as HTMLButtonElement).click()); await flush();
    expect(options('Fixing tests')).toEqual(['Works for…', 'Agy work']);
  });

  it('has one action menu per row: copy a reference, restart, or close the session for good', async () => {
    const copy = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: copy }, configurable: true });
    vi.mocked(harnessApi.signal).mockResolvedValue(); vi.mocked(harnessApi.forget).mockResolvedValue();
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.querySelectorAll('.hs-dir .hs-actions button')).toHaveLength(2);
    expect(host.querySelectorAll('.hs-dir-head button')).toHaveLength(1);
    expect(host.querySelector('[role="menu"]')).toBeNull();
    const item = (text: string) => [...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes(text)) as HTMLButtonElement;
    await act(async () => button('Actions for Fixing tests').click());
    expect([...host.querySelectorAll('[role="menuitem"]')].map(b => b.textContent?.trim())).toEqual(['New executor (Claude Code) · Beta', 'New executor (Codex) · Beta', 'New executor (Antigravity) · Beta', 'Connect to supervisor…', 'Colour…', 'Copy reference', 'Restart (reload settings)', 'Close session']);
    await act(async () => item('Copy reference').click()); await flush();
    // A pointer, not a paragraph: the id the mcr tools take, and the name for the reader
    expect(copy.mock.calls[0][0]).toBe("mcr:r1 'Fixing tests'");
    // The same pointer travels with a row dragged into a terminal
    const data = new Map<string, string>();
    const drag = new Event('dragstart', { bubbles: true });
    Object.assign(drag, { dataTransfer: { setData: (type: string, value: string) => data.set(type, value) } });
    const live = host.querySelector('.hs-dir .hs-item') as HTMLButtonElement;
    await act(async () => { live.dispatchEvent(drag); });
    expect([...data]).toEqual([['application/x-mcr-session', 'r1'], ['text/plain', "mcr:r1 'Fixing tests'"]]);
    expect(live.getAttribute('draggable')).toBe('true');
    expect(host.querySelector('[role="menu"]')).toBeNull();
    // Restart: the conversation continues under a new id, which takes the old one's place
    const fresh: Hosted = { ...running, id: 'r2' };
    vi.mocked(harnessApi.restart).mockResolvedValue({ ...fresh, replaced: 'r1', resumed: true });
    await act(async () => (host.querySelector('.hs-item') as HTMLButtonElement).click()); await flush();
    await act(async () => button('Actions for Fixing tests').click());
    vi.mocked(harnessApi.list).mockResolvedValue([shell, fresh]);
    await act(async () => item('Restart').click()); await flush();
    expect(harnessApi.restart).toHaveBeenCalledWith('r1');
    expect(host.querySelector('[data-terminal="r1"]')).toBeNull();
    expect(host.querySelector('.hs-pane:not([hidden]) [data-terminal="r2"]')).not.toBeNull();
    // A shell has nothing to continue
    await act(async () => button('Actions for Shell').click());
    expect(item('Restart')).toBeUndefined();
    await act(async () => button('Actions for Shell').click());
    // Close ends the session; once it has ended it is dropped without a second step
    await act(async () => button('Actions for Fixing tests').click());
    await act(async () => item('Close session').click()); await flush();
    expect(harnessApi.signal).toHaveBeenCalledWith('r2', 'HUP');
    expect(harnessApi.forget).not.toHaveBeenCalled();
    vi.mocked(harnessApi.list).mockResolvedValue([shell, { ...fresh, exit: { code: 0, signal: 'HUP', at: 4 } }]);
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    // The close, and only it, asks for the worktree check (MCR-233)
    expect(harnessApi.forget).toHaveBeenCalledExactlyOnceWith('r2', true);
    expect(host.querySelector('[data-terminal="r2"]')).toBeNull();
    expect(rows().map(r => r.querySelector('strong')?.textContent?.trim())).toEqual(['Shell']);
  });

  describe('Automatic review for its Codex executors in the row menu (MCR-548)', () => {
    const lead = (reviewGrant?: 'open' | 'held'): Hosted => ({ ...running, reviewGrant });
    const item = () => [...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes('automatic review')) as HTMLButtonElement | undefined;
    const menu = async () => { await act(async () => button('Actions for Fixing tests').click()); };
    const show = async (h: Hosted) => {
      vi.mocked(harnessApi.list).mockResolvedValue([h]);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      await menu();
    };

    it.each([['open', true, 'Allow'], ['held', false, 'Withdraw']] as const)('%s: asks the service for that one step', async (mark, grant, word) => {
      vi.mocked(harnessApi.reviewGrant).mockReset().mockResolvedValue(null);
      await show(lead(mark));
      expect(item()!.textContent).toBe(`${word} automatic review for its Codex executors…`);
      await act(async () => item()!.click()); await flush();
      expect(harnessApi.reviewGrant).toHaveBeenCalledExactlyOnceWith('r1', grant);
      expect(host.querySelector('[role="alert"]')).toBeNull();
    });

    it('is absent where the service says nothing, and on an ended session', async () => {
      await show(lead());
      expect(host.querySelector('[role="menu"]')).not.toBeNull();
      expect(item()).toBeUndefined();
      await menu();
      await show({ ...lead('held'), exit: { code: 0, signal: null, at: 1 } });
      expect(item()).toBeUndefined();
    });

    it('does nothing on a second click while one is being carried out, and works again after it', async () => {
      let finish = (_: object | null) => {};
      vi.mocked(harnessApi.reviewGrant).mockReset().mockImplementation(() => new Promise(resolve => { finish = resolve; }));
      await show(lead('open'));
      await act(async () => item()!.click()); await flush();
      await menu();
      await act(async () => item()!.click()); await flush();
      expect(harnessApi.reviewGrant).toHaveBeenCalledTimes(1);
      await act(async () => finish(null)); await flush();
      await menu();
      await act(async () => item()!.click()); await flush();
      expect(harnessApi.reviewGrant).toHaveBeenCalledTimes(2);
      await act(async () => finish(null)); await flush();
    });

    it('shows a refusal where the other actions show theirs', async () => {
      vi.mocked(harnessApi.reviewGrant).mockReset().mockRejectedValue('Refused: that session has ended');
      await show(lead('open'));
      await act(async () => item()!.click()); await flush();
      expect(host.querySelector('[role="alert"]')?.textContent).toContain('Refused: that session has ended');
    });
  });

  describe('Clear hold in the row menu (MCR-339)', () => {
    const since = Date.now() - 60_000;
    const held = (over: object, profile = 'claude'): Hosted => ({ ...running, meta: { ...running.meta, profile }, harness: { name: '', profile, state: 'idle', since: 1, precise: true, agentSession: null, lastMessage: null, attention: null, draft: true, typed: since, ...over } });
    const unsent = { what: 'task', at: since };
    const item = () => [...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes('Clear hold')) as HTMLButtonElement | undefined;
    const menu = async () => { await act(async () => button('Actions for Fixing tests').click()); };
    const show = async (h: Hosted) => {
      vi.mocked(harnessApi.list).mockResolvedValue([h]);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      await menu();
    };

    it.each([
      ["a person's line in an agent", held({})],
      ["the harness's unsent text in a shell", held({ unsent }, 'shell')],
    ])('clears the hold of %s, with no Supervisor running', async (_, h) => {
      vi.mocked(harnessApi.clearDraft).mockResolvedValue();
      await show(h);
      expect(item()!.title).toContain('looked at its input box and found it empty');
      await act(async () => item()!.click()); await flush();
      expect(harnessApi.clearDraft).toHaveBeenCalledExactlyOnceWith('r1', since);
      expect(host.querySelector('[role="alert"]')).toBeNull();
    });

    it('is absent without a hold', async () => {
      await show(held({ draft: false }));
      expect(host.querySelector('[role="menu"]')).not.toBeNull();
      expect(item()).toBeUndefined();
    });

    it('shows a refusal where the other actions show theirs', async () => {
      vi.mocked(harnessApi.clearDraft).mockRejectedValue('The hold changed. Check the input box again.');
      await show(held({ unsent }));
      await act(async () => item()!.click()); await flush();
      expect(host.querySelector('[role="alert"]')?.textContent).toContain('The hold changed. Check the input box again.');
    });

    it('names the hold that stood when the menu opened, not one that began while it was open', async () => {
      vi.mocked(harnessApi.clearDraft).mockResolvedValue();
      await show(held({ unsent }));
      const later = held({ unsent: { what: 'notice', at: since + 5 }, typed: since + 5 });
      vi.mocked(harnessApi.list).mockResolvedValue([later]);
      await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
      await act(async () => item()!.click()); await flush();
      expect(harnessApi.clearDraft).toHaveBeenCalledExactlyOnceWith('r1', since);
      // Opened again, it is about the hold that stands now
      await menu();
      await act(async () => item()!.click()); await flush();
      expect(harnessApi.clearDraft).toHaveBeenLastCalledWith('r1', since + 5);
    });

    it('does not appear in an open menu for a hold that began meanwhile', async () => {
      await show(held({ draft: false }));
      vi.mocked(harnessApi.list).mockResolvedValue([held({ unsent, status: 'redrawn' })]);
      await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
      expect(host.textContent).toContain('redrawn');
      expect(host.querySelector('[role="menu"]')).not.toBeNull();
      expect(item()).toBeUndefined();
    });
  });

  it.each(['done', 'needs_human'] as const)('forgets a closed session only after its current %s report is marked as seen', async report => {
    vi.mocked(harnessApi.signal).mockResolvedValue();
    vi.mocked(harnessApi.forget).mockResolvedValue();
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => rows()[0].querySelector('button')!.click());
    const action = async (text: string) => {
      await act(async () => button('Actions for Fixing tests').click());
      const item = [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.includes(text))!;
      await act(async () => item.click()); await flush();
    };
    const exited = withReport({ ...running, exit: ended.exit }, report, 'Read the first report');
    vi.mocked(harnessApi.list).mockResolvedValue([exited]);
    await action('Close session');
    expect(harnessApi.forget).not.toHaveBeenCalled();
    expect(kept.forget).toHaveBeenCalledWith('r1');
    expect(host.querySelector('[data-terminal="r1"]')).toBeNull();
    expect(rows()[0].textContent).toContain('Read the first report');

    const updated = withReport(exited, report, 'Read the newer report', 6);
    vi.mocked(harnessApi.ack).mockImplementationOnce(async () => {
      vi.mocked(harnessApi.list).mockResolvedValue([updated]);
    });
    await action('Mark report as seen');
    expect(harnessApi.ack).toHaveBeenLastCalledWith('r1', 5);
    expect(harnessApi.forget).not.toHaveBeenCalled();
    expect(rows()[0].textContent).toContain('Read the newer report');

    await act(async () => rows()[0].querySelector('button')!.click());
    vi.mocked(harnessApi.ack).mockImplementationOnce(async () => {
      vi.mocked(harnessApi.list).mockResolvedValue([{ ...updated, harness: { ...updated.harness!, attention: null } }]);
    });
    await action('Mark report as seen');
    expect(harnessApi.ack).toHaveBeenLastCalledWith('r1', 6);
    expect(harnessApi.forget).toHaveBeenCalledExactlyOnceWith('r1', true);
    expect(host.querySelector('[data-terminal="r1"]')).toBeNull();
    expect(rows()).toHaveLength(0);
  });

  it('finishes Close when the process exits before HUP reaches it', async () => {
    // The runner refuses the HUP because the session ended: its list says so, and the close goes on, with the worktree check
    vi.mocked(harnessApi.signal).mockImplementation(async () => {
      vi.mocked(harnessApi.list).mockResolvedValue([{ ...running, exit: ended.exit }]);
      throw 'The session has ended';
    });
    vi.mocked(harnessApi.forget).mockResolvedValue();
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => button('Actions for Fixing tests').click());
    const close = [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.includes('Close session'))!;
    await act(async () => close.click()); await flush();
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect(harnessApi.forget).toHaveBeenCalledExactlyOnceWith('r1', true);
  });

  // Review r17: a bare Supervisor of an earlier build restarts into its role on another agent, with a new conversation
  it('says a restart that moved agent started a new conversation for that reason', async () => {
    const codex: Hosted = { ...running, meta: { ...running.meta, profile: 'codex' }, harness: { ...running.harness!, profile: 'codex' } };
    vi.mocked(harnessApi.list).mockResolvedValue([codex]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const fresh: Hosted = { ...running, id: 'r2' };
    vi.mocked(harnessApi.restart).mockResolvedValue({ ...fresh, replaced: 'r1', resumed: false, movedAgent: true });
    vi.mocked(harnessApi.list).mockResolvedValue([fresh]);
    await act(async () => button('Actions for Fixing tests').click());
    await act(async () => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes('Restart')) as HTMLButtonElement).click()); await flush();
    expect(host.textContent).toContain('Fixing tests now runs Claude Code, as its role says, so it started a new conversation: the earlier one belongs to Codex.');
    expect(host.textContent).not.toContain('had no saved conversation');
  });

  it('gives a session restarted in a pane that is not the selected one its terminal', async () => {
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    const item = (text: string) => [...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes(text)) as HTMLButtonElement;
    // Two panes: the shell in the first (and selected), the agent in the second
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => row('Shell').click()); await flush();
    await act(async () => button('Two columns').click()); await flush();
    expect([...host.querySelectorAll('.hs-layout-root [data-terminal]')].map(t => t.getAttribute('data-terminal'))).toEqual(['s1', 'r1']);
    const fresh: Hosted = { ...running, id: 'r2' };
    vi.mocked(harnessApi.restart).mockResolvedValue({ ...fresh, replaced: 'r1', resumed: true });
    await act(async () => button('Actions for Fixing tests').click());
    vi.mocked(harnessApi.list).mockResolvedValue([shell, fresh]);
    await act(async () => item('Restart').click()); await flush();
    expect(host.querySelector('[data-terminal="r1"]')).toBeNull();
    expect([...host.querySelectorAll('.hs-layout-root [data-terminal]')].map(t => t.getAttribute('data-terminal'))).toEqual(['s1', 'r2']);
  });

  it('moves every pane, the selection and Back and Forward to the ids the runner restart resumed under (MCR-271)', async () => {
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null };
    const other: Hosted = { ...running, id: 't1', title: 'Third one', started: 4 };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running, other]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    const shown = () => [...host.querySelectorAll('.hs-layout-root [data-terminal]')].map(t => t.getAttribute('data-terminal'));
    // Two panes, one each; r1 is shown last, so it is selected and Back leads to t1
    await act(async () => row('Third one').click()); await flush();
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => button('Two columns').click()); await flush();
    await act(async () => row('Third one').click()); await flush();
    await act(async () => row('Fixing tests').click()); await flush();
    expect(shown()).toEqual(['r1', 't1']);
    const focusedLeaf = useSessionsLayout.getState().focused.live;
    expect(host.querySelector('.hs-dir li.selected')?.textContent).toContain('Fixing tests');
    // The restart resumed both agents under new ids; the shell ended and the new runner does not list it
    const r2: Hosted = { ...running, id: 'r2' }; const t2: Hosted = { ...other, id: 't2' };
    vi.mocked(harnessApi.list).mockResolvedValue([r2, t2]);
    const reads = vi.mocked(harnessApi.resumable).mock.calls.length;
    await act(async () => { window.dispatchEvent(new CustomEvent(SESSIONS_MOVED, { detail: { r1: 'r2', t1: 't2' } })); }); await flush();
    expect(shown()).toEqual(['r2', 't2']);
    // The same pane keeps the focus, and the selection followed it
    expect(useSessionsLayout.getState().focused.live).toBe(focusedLeaf);
    expect(host.querySelector('.hs-dir li.selected')?.textContent).toContain('Fixing tests');
    // The earlier sessions are read again: one taken in the restart's gap is not kept (MCR-277)
    expect(vi.mocked(harnessApi.resumable).mock.calls.length).toBeGreaterThan(reads);
    // Back leads to t1's new id
    expect(button('Back').title).toBe('Back to Third one (Alt+Left)');
    await act(async () => button('Back').click()); await flush();
    expect(host.querySelector('.hs-dir li.selected')?.textContent).toContain('Third one');
    // Nothing moved, or something that is no map: nothing changes
    for (const detail of [{}, null, 'r2', { r2: 5 }]) {
      await act(async () => { window.dispatchEvent(new CustomEvent(SESSIONS_MOVED, { detail })); }); await flush();
      expect(shown()).toEqual(['r2', 't2']);
    }
  });

  it('goes Back and Forward between the sessions shown, like a browser, and never types (MCR-108)', async () => {
    const shell: Hosted = { ...running, id: 's1', title: '', meta: { label: 'Shell', profile: 'shell' } };
    const third: Hosted = { ...running, id: 't1', title: 'Third one', started: 3 };
    vi.mocked(harnessApi.list).mockResolvedValue([ended, shell, running, third]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    const shown = () => [...host.querySelectorAll('.hs-layout-root [data-terminal]')].map(t => t.getAttribute('data-terminal'));
    const back = () => button('Back'); const forward = () => button('Forward');
    // Nothing shown yet: no buttons
    expect(back()).toBeNull();
    // A row click counts; then a link from that terminal to another session
    await act(async () => row('Fixing tests').click()); await flush();
    expect([back().disabled, forward().disabled]).toEqual([true, true]);
    linkTo = 's1';
    await act(async () => button('link in r1').click()); await flush();
    expect(shown()).toEqual(['s1']);
    expect(back().title).toBe('Back to Fixing tests (Alt+Left)');
    focused.length = 0;
    await act(async () => back().click()); await flush();
    expect(shown()).toEqual(['r1']);
    // Back shows the session; it does not hand it the keyboard, as a link click does
    expect(focused).toEqual([]);
    expect(forward().disabled).toBe(false);
    await act(async () => forward().click()); await flush();
    expect(shown()).toEqual(['s1']);
    expect(forward().disabled).toBe(true);
    // Going somewhere new after Back drops what was ahead
    await act(async () => back().click()); await flush();
    await act(async () => row('Third one').click()); await flush();
    expect(shown()).toEqual(['t1']);
    expect(forward().disabled).toBe(true);
    // An ended session is passed over: r1 ends, Back goes past it to nothing left
    vi.mocked(harnessApi.list).mockResolvedValue([ended, shell, withReport({ ...running, exit: { code: 0, signal: null, at: 9 } }, 'done', 'Result to read'), third]);
    await act(async () => { await new Promise(r => setTimeout(r, 2100)); }); await flush();
    expect(rows().map(r => r.textContent).join(' ')).toContain('Result to read');
    expect(back().disabled).toBe(true);
    // Nothing was ever written to a terminal
    expect(harnessApi.signal).not.toHaveBeenCalled();
    expect(harnessApi.spawn).not.toHaveBeenCalled();
  });

  it('takes the app\'s Back and Forward commands while it is shown, and gives them back when it is not', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, { ...running, id: 't1', title: 'Third one', started: 3 }]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => row('Third one').click()); await flush();
    expect(liveNav.current?.canBack()).toBe(true);
    expect(liveNav.current?.canForward()).toBe(false);
    await act(async () => liveNav.current!.back()); await flush();
    expect([...host.querySelectorAll('.hs-layout-root [data-terminal]')].map(t => t.getAttribute('data-terminal'))).toEqual(['r1']);
    expect(liveNav.current?.canForward()).toBe(true);
    // Another view or Documents shown: the commands go to the document tabs again
    await act(async () => root.render(<LiveWorkspace active={false} recentDirectories={[]}/>));
    expect(liveNav.current).toBeNull();
  });

  it('follows a session pointer clicked in a terminal: that session is shown and its terminal takes the keyboard', async () => {
    const shell: Hosted = { ...running, id: 's1', title: '', meta: { label: 'Shell', profile: 'shell' } };
    vi.mocked(harnessApi.list).mockResolvedValue([ended, shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    const shown = () => [...host.querySelectorAll('.hs-layout-root [data-terminal]')].map(t => t.getAttribute('data-terminal'));
    const pane = (id: string) => host.querySelector(`[data-terminal="${id}"]`) as HTMLElement;
    await act(async () => row('Fixing tests').click()); await flush();
    expect(shown()).toEqual(['r1']);
    // Running sessions are links; an ended one and an id nobody has are not
    expect(pane('r1').dataset.links).toBe('r1 s1');
    expect(pane('r1').dataset.focusAt).toBe('');
    focused.length = 0;
    // One pane: the linked session takes it
    linkTo = 's1';
    await act(async () => button('link in r1').click()); await flush();
    expect(shown()).toEqual(['s1']);
    expect(row('Shell').closest('li')?.className).toContain('selected');
    expect(focused).toEqual(['s1']);
    // Served: the request is gone, so no later mount of that pane gets it
    expect(pane('s1').dataset.focusAt).toBe('');
    // Two panes, both shown: the click in one marks the other for the keyboard and moves nothing
    await act(async () => button('Two columns').click()); await flush();
    await act(async () => row('Fixing tests').click()); await flush();
    const both = shown();
    expect([...both].sort()).toEqual(['r1', 's1']);
    linkTo = 'r1';
    await act(async () => button('link in s1').click()); await flush();
    expect(shown()).toEqual(both);
    expect(focused).toEqual(['s1', 'r1']);
    expect([pane('r1').dataset.focusAt, pane('s1').dataset.focusAt]).toEqual(['', '']);
    // A pointer to a session that ended, or to nothing, does nothing
    for (const id of ['e1', 'nobody']) {
      linkTo = id;
      await act(async () => button('link in s1').click()); await flush();
      expect(shown()).toEqual(both);
      expect(focused).toEqual(['s1', 'r1']);
    }
    // The linked session's pane mounted again later (here: the session forgotten from the list and back): no keyboard without a click
    // A new status object makes the view read its list again
    const reload = async (list: Hosted[]) => {
      vi.mocked(harnessApi.list).mockResolvedValue(list);
      vi.mocked(harnessApi.status).mockResolvedValue({ ...await harnessApi.status() });
      await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush(); await flush();
    };
    await reload([ended, shell]);
    expect(pane('r1')).toBeNull();
    const before = mounts.filter(id => id === 'r1').length;
    await reload([ended, shell, running]);
    await act(async () => row('Fixing tests').click()); await flush();
    expect(pane('r1')).not.toBeNull();
    expect(mounts.filter(id => id === 'r1').length).toBe(before + 1);
    expect(focused).toEqual(['s1', 'r1']);
  });

  it('keeps a terminal only for a session a pane shows, and mounts it anew when it is shown again (MCR-139)', async () => {
    const shell: Hosted = { ...running, id: 's1', title: '', meta: { label: 'Shell', profile: 'shell' } };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    const terminals = () => [...host.querySelectorAll('[data-terminal]')].map(t => t.getAttribute('data-terminal'));
    const mountsOf = (id: string) => mounts.filter(m => m === id).length;
    const before = mountsOf('r1');
    await act(async () => row('Fixing tests').click()); await flush();
    expect(terminals()).toEqual(['r1']);
    // Another session in the one pane: the first one's terminal is gone, not kept hidden and streaming
    await act(async () => row('Shell').click()); await flush();
    expect(terminals()).toEqual(['s1']);
    expect(host.querySelector('[hidden] [data-terminal]')).toBeNull();
    // Shown again: a new terminal, which attaches and gets the scrollback from the runner
    await act(async () => row('Fixing tests').click()); await flush();
    expect(terminals()).toEqual(['r1']);
    expect(mountsOf('r1')).toBe(before + 2);
    // Two panes show two sessions: both have their terminal
    await act(async () => button('Two columns').click()); await flush();
    await act(async () => row('Shell').click()); await flush();
    expect(terminals().sort()).toEqual(['r1', 's1']);
  });

  it('sets no new list when a poll brings the same sessions, so the view does not render again (MCR-139)', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      let lastOutput = 1;
      vi.mocked(harnessApi.list).mockImplementation(() => Promise.resolve([{ ...ended }, { ...running, lastOutput: ++lastOutput }]));
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
      await act(async () => row('Fixing tests').click()); await flush();
      const rendered = renders.length;
      const calls = vi.mocked(harnessApi.list).mock.calls.length;
      // New PTY traffic, same display data: the stamp is unchanged.
      for (let i = 0; i < 3; i++) { await act(async () => { vi.advanceTimersByTime(2000); }); await flush(); }
      expect(vi.mocked(harnessApi.list).mock.calls.length).toBeGreaterThan(calls);
      expect(renders.length).toBe(rendered);
      // A change does come through
      vi.mocked(harnessApi.list).mockImplementation(() => Promise.resolve([{ ...ended }, { ...running, title: 'Writing docs' }]));
      await act(async () => { vi.advanceTimersByTime(2000); }); await flush();
      expect(row('Writing docs')).toBeTruthy();
    } finally { vi.useRealTimers(); }
  });

  it('reads the list and the earlier sessions again when the window gets focus, and renders nothing when they are the same (MCR-139)', async () => {
    vi.mocked(harnessApi.list).mockImplementation(() => Promise.resolve([{ ...ended }, { ...running }]));
    vi.mocked(harnessApi.resumable).mockImplementation(() => Promise.resolve([{ agent: 'codex', id: 'old-1', cwd: '/work/repo', modified: 5 }]));
    // Every answer a fresh object with the same content, as from the service
    const base = await harnessApi.status();
    vi.mocked(harnessApi.status).mockImplementation(() => Promise.resolve(JSON.parse(JSON.stringify(base))));
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    await act(async () => row('Fixing tests').click()); await flush();
    const [lists, earlier, statuses, rendered] = [vi.mocked(harnessApi.list).mock.calls.length, vi.mocked(harnessApi.resumable).mock.calls.length, vi.mocked(harnessApi.status).mock.calls.length, renders.length];
    await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush(); await flush();
    expect(vi.mocked(harnessApi.status).mock.calls.length).toBe(statuses + 1);
    expect(vi.mocked(harnessApi.list).mock.calls.length).toBeGreaterThan(lists);
    expect(vi.mocked(harnessApi.resumable).mock.calls.length).toBeGreaterThan(earlier);
    expect(renders.length).toBe(rendered);
  });

  it('takes the terminals away while the Live view itself is hidden, and gives them back when it is shown (MCR-139)', async () => {
    const shell: Hosted = { ...running, id: 's1', title: '', meta: { label: 'Shell', profile: 'shell' } };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    const terminals = () => [...host.querySelectorAll('[data-terminal]')].map(t => t.getAttribute('data-terminal'));
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => row('Shell').click()); await flush();
    await act(async () => button('Two columns').click()); await flush();
    expect(terminals().sort()).toEqual(['r1', 's1']);
    const before = mounts.length;
    // Another view of the Sessions workspace, or another workspace: no terminal streams
    await act(async () => root.render(<LiveWorkspace active={false} recentDirectories={[]}/>)); await flush();
    expect(terminals()).toEqual([]);
    // Back: the same panes, each with its terminal mounted again
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(terminals().sort()).toEqual(['r1', 's1']);
    expect(mounts.length).toBe(before + 2);
  });

  it('lets kept terminals go with their sessions from the list, once the list has been read (MCR-139)', async () => {
    kept.retained = [];
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(kept.retained[kept.retained.length - 1]).toEqual(['e1', 'r1']);
    expect(kept.retained.every(ids => ids.length > 0)).toBe(true);
  });

  it('drops a session the person quit from its own terminal', async () => {
    vi.mocked(harnessApi.forget).mockResolvedValue();
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => (host.querySelector('.hs-item') as HTMLButtonElement).click()); await flush();
    expect(host.querySelector('.hs-pane:not([hidden]) [data-terminal="r1"]')).not.toBeNull();
    // Ctrl-D twice in the terminal: the agent exits, the pane reports it
    vi.mocked(harnessApi.list).mockResolvedValue([ended, { ...running, exit: { code: 0, signal: null, at: 4 } }]);
    await act(async () => button('quit r1').click()); await flush();
    expect(harnessApi.signal).not.toHaveBeenCalled();
    expect(harnessApi.forget).toHaveBeenCalledExactlyOnceWith('r1');
    expect(kept.forget).toHaveBeenCalledWith('r1');
    expect(rows()).toHaveLength(0);
    expect(host.querySelector('[data-terminal="r1"]')).toBeNull();
    expect(host.textContent).toContain('Select a session, or start one.');
  });

  it('keeps folders in place: active ones first, then the rest, each by path', async () => {
    const s = (id: string, started: number, cwd: string, extra: Partial<Hosted> = {}): Hosted => ({ ...running, id, started, title: `${id} job`, cwd, ...extra });
    const tracked = { name: '', profile: 'claude', since: 1, precise: true, agentSession: null, lastMessage: null };
    localStorage.setItem('hs-dirs', JSON.stringify(['/Users/me/notes']));
    vi.mocked(harnessApi.list).mockResolvedValue([
      s('one', 9, '/Users/me/api'), s('two', 8, '/Users/me/api', { peers: ['ask'] }),
      s('ask', 2, '/Users/me/web', { harness: { ...tracked, state: 'waiting', attention: { kind: 'permission', text: 'Needs you', since: 5 } } }),
    ]);
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'codex', id: 'old-1', cwd: '/Users/me/legacy', modified: 5 }, { agent: 'claude', id: 'old-2', cwd: '/Users/me/api', modified: 4 }]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(folders().map(f => `${f.querySelector('.hs-dir-path')?.textContent}${f.className.includes('live') ? ' (live)' : ''}`)).toEqual(['~/api (live)', '~/web (live)', '~/legacy', '~/notes']);
    expect([...folders()[0].querySelectorAll('.hs-item strong')].map(e => e.textContent?.trim())).toEqual(['two job', 'one job']);
    // Who a session talks to is in its tooltip, wherever the peer runs
    expect(folders()[0].querySelectorAll('.hs-item')[0].getAttribute('title')).toContain('In contact with: ask job');
    // The terminal is headed by the name its session has in the list
    await act(async () => (folders()[0].querySelector('.hs-item') as HTMLButtonElement).click()); await flush();
    expect(host.querySelector('.hs-pane:not([hidden]) .hs-pane-title strong')?.textContent).toBe('two job');
    expect(host.querySelector('.hs-pane:not([hidden]) .hs-pane-title')?.textContent).toContain('/Users/me/api');
    // An added folder with nothing in it can be removed again
    await act(async () => button('Remove folder /Users/me/notes').click());
    expect(folders()).toHaveLength(3);
    expect(localStorage.getItem('hs-dirs')).toBe('[]');
  });

  it('offers plan mode in the New agent dialog for a harness that plans first, on unless turned off (MCR-318)', async () => {
    let controller: LiveControllerContext | undefined;
    pluginRegistry.register(createPlugin({ id: 'mcr-318-dialog', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
    try {
      vi.mocked(harnessApi.list).mockResolvedValue([]);
      const status = await vi.mocked(harnessApi.status)();
      vi.mocked(harnessApi.status).mockResolvedValue({ ...status, profiles: status.profiles.map(p => p.id === 'claude' ? { ...p, planFirst: true, command: 'claude --permission-mode acceptEdits' } : p) });
      vi.mocked(harnessApi.spawn).mockResolvedValue({ ...running, cwd: '/Users/me/new' });
      await act(async () => root.render(<LiveWorkspace active recentDirectories={['/Users/me/new']}/>)); await flush();
      const inDialog = (text: string) => [...document.querySelectorAll('button')].find(b => b.textContent?.trim() === text) as HTMLButtonElement;
      const check = () => [...document.querySelectorAll('label')].find(l => l.textContent === 'Start in plan mode')?.querySelector('input') as HTMLInputElement | undefined;
      const open = async () => { await act(async () => controller!.sidebarState!.openNewAgentInDir('/Users/me/new')); await flush(); };
      await open();
      expect(check()?.checked).toBe(true);
      // The harness's own tooltip names the line the start will be, for the one that plans first only
      const tip = (label: string) => ([...document.querySelectorAll('[role="radio"]')].find(b => b.textContent === label) as HTMLButtonElement).title;
      const codexTip = tip('Codex');
      expect(tip('Claude')).toBe('claude --permission-mode plan');
      expect(codexTip).not.toContain('plan');
      await act(async () => inDialog('Start Claude Code').click()); await flush();
      expect(harnessApi.spawn).toHaveBeenLastCalledWith('claude', '/Users/me/new', 120, 32, undefined, undefined, true);
      // Turned off, the session starts as it did before
      await open();
      await act(async () => check()!.click());
      expect([tip('Claude'), tip('Codex')]).toEqual(['claude --permission-mode acceptEdits', codexTip]);
      await act(async () => inDialog('Start Claude Code').click()); await flush();
      expect(harnessApi.spawn).toHaveBeenLastCalledWith('claude', '/Users/me/new', 120, 32, undefined, undefined, false);
      // That was for the one session: the next dialog offers it on again
      await open();
      expect(check()?.checked).toBe(true);
      await act(async () => inDialog('Start Claude Code').click()); await flush();
      expect(harnessApi.spawn).toHaveBeenLastCalledWith('claude', '/Users/me/new', 120, 32, undefined, undefined, true);
      // A harness without it is not asked, and nothing is sent for it
      await open();
      await act(async () => ([...document.querySelectorAll('[role="radio"]')].find(b => b.textContent === 'Codex') as HTMLButtonElement).click());
      expect(check()).toBeUndefined();
      await act(async () => inDialog('Start Codex').click()); await flush();
      expect(harnessApi.spawn).toHaveBeenLastCalledWith('codex', '/Users/me/new', 120, 32);
    } finally { pluginRegistry.unregister('mcr-318-dialog'); }
  });

  it('says before a start what is known to ask, for the profile and folder chosen, and never waits for it (MCR-703)', async () => {
    let controller: LiveControllerContext | undefined;
    pluginRegistry.register(createPlugin({ id: 'mcr-703-dialog', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
    try {
      vi.mocked(harnessApi.list).mockResolvedValue([]);
      const answers: Record<string, (asks: unknown) => void> = {};
      vi.mocked(harnessApi.startAsks).mockImplementation(([id], folder) => new Promise(done => { answers[`${id} ${folder}`] = asks => done({ [id]: asks } as never); }));
      await act(async () => root.render(<LiveWorkspace active recentDirectories={['/Users/me/new', '/Users/me/other']}/>)); await flush();
      const dialog = () => document.querySelector('[role="dialog"]')!;
      const inDialog = (text: string) => [...dialog().querySelectorAll('button')].find(b => b.textContent?.trim() === text) as HTMLButtonElement;
      const says = () => dialog().querySelector('.hs-modal-sec [role="status"]')?.textContent;
      const pick = async (label: string) => { await act(async () => ([...dialog().querySelectorAll('[role="radio"]')].find(b => b.textContent === label) as HTMLButtonElement).click()); };
      expect(harnessApi.startAsks).not.toHaveBeenCalled();
      await act(async () => controller!.sidebarState!.openNewAgentInDir('/Users/me/new')); await flush();
      // Unknown so far: nothing is said, and the start is open
      expect(says()).toBe('');
      expect(inDialog('Start Claude Code').disabled).toBe(false);
      await act(async () => answers['claude /Users/me/new']({ willAsk: ['no_root'], mayAsk: [] }));
      expect(says()).toMatch(/^None of your auto-mode roots covers this folder/);
      // Another profile: the last one's words go at once, and what only a launch can tell is a "may"
      await pick('Codex');
      expect(says()).toBe('');
      await act(async () => answers['codex /Users/me/new']({ willAsk: [], mayAsk: ['operator_reviews', 'sandbox_plain'] }));
      expect(says()).toMatch(/Codex may send its approval requests to you.*Codex may start without Unix sockets/);
      expect(says()).not.toContain('auto-mode root');
      // An answer for a folder no longer chosen is dropped
      await act(async () => (dialog().querySelector('button[title="/Users/me/other"]') as HTMLButtonElement).click());
      await pick('Claude');
      await act(async () => answers['claude /Users/me/other']({ willAsk: ['no_root'], mayAsk: [] }));
      await act(async () => answers['codex /Users/me/other']({ willAsk: [], mayAsk: ['operator_reviews'] }));
      expect(says()).toMatch(/^None of your auto-mode roots covers this folder[^.]*\.$/);
      // On a branch the folder is made at the start, so nothing is known of it
      const calls = vi.mocked(harnessApi.startAsks).mock.calls.length;
      await act(async () => ([...dialog().querySelectorAll('label')].find(l => l.textContent?.startsWith('Work on a branch'))!.querySelector('input') as HTMLInputElement).click());
      expect(says()).toBe('');
      expect(harnessApi.startAsks).toHaveBeenCalledTimes(calls);
    } finally { pluginRegistry.unregister('mcr-703-dialog'); vi.mocked(harnessApi.startAsks).mockReset(); }
  });

  it('marks a folder below no auto-mode root in its "+" menu, for the sessions a root would change (MCR-703)', async () => {
    const status = await vi.mocked(harnessApi.status)();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, agentProfiles: ['claude', 'gone'].map(adapter => ({ id: adapter === 'gone' ? 'dev@gone' : 'dev@dev', label: 'dev', adapter, role: 'dev', usable: true }) as never) });
    vi.mocked(harnessApi.startAsks).mockResolvedValue({ claude: { willAsk: ['no_root'], mayAsk: [] }, codex: { willAsk: [], mayAsk: ['operator_reviews'] }, shell: null, 'dev@dev': { willAsk: ['no_root'], mayAsk: [] } });
    try {
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      const items = () => [...document.querySelectorAll('[role="menuitem"]')] as HTMLButtonElement[];
      const item = (text: string) => items().find(i => i.textContent?.startsWith(text));
      expect(harnessApi.startAsks).not.toHaveBeenCalled();
      await act(async () => button('Start a session in /work/repo').click()); await flush();
      const [profiles, folder] = vi.mocked(harnessApi.startAsks).mock.lastCall!;
      expect(folder).toBe('/work/repo');
      expect(profiles).toEqual(expect.arrayContaining(['claude', 'codex', 'dev@dev']));
      // One the menu does not offer can't mark the folder
      expect(profiles).not.toContain('dev@gone');
      // Last, so nothing above it moved when the answer came
      expect(items().slice(-1)[0]?.textContent).toMatch(/^No auto-mode root covers this folder/);
      expect(item('Claude')?.title).toContain('None of your auto-mode roots');
      expect(item('dev')?.title).toMatch(/dev@dev[\s\S]*None of your auto-mode roots/);
      expect(item('Codex')?.title).toContain('may send its approval requests to you');
      expect(item('Codex')?.title).not.toContain('auto-mode roots');
      // Closed and opened again below a root: the mark is gone
      await act(async () => button('Start a session in /work/repo').click());
      vi.mocked(harnessApi.startAsks).mockResolvedValue({ claude: { willAsk: [], mayAsk: [] } });
      await act(async () => button('Start a session in /work/repo').click()); await flush();
      expect(items().length).toBeGreaterThan(0);
      expect(item('No auto-mode root')).toBeUndefined();
      expect(item('Claude')?.title ?? '').not.toContain('auto-mode');
      // No answer at all: the menu is as it was
      await act(async () => button('Start a session in /work/repo').click());
      vi.mocked(harnessApi.startAsks).mockRejectedValue('no such command');
      await act(async () => button('Start a session in /work/repo').click()); await flush();
      expect(item('Claude')).toBeDefined();
      expect(item('No auto-mode root')).toBeUndefined();
    } finally { vi.mocked(harnessApi.startAsks).mockReset(); }
  });

  it('offers a branch of its own in the New agent dialog for a new agent session, and sends what was typed (MCR-233)', async () => {
    let controller: LiveControllerContext | undefined;
    pluginRegistry.register(createPlugin({ id: 'mcr-233-dialog', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
    try {
      vi.mocked(harnessApi.list).mockResolvedValue([]);
      vi.mocked(harnessApi.spawn).mockResolvedValue({ ...running, cwd: '/Users/me/wt/feature%2Fnew' });
      await act(async () => root.render(<LiveWorkspace active recentDirectories={['/Users/me/new']}/>)); await flush();
      const inDialog = (text: string) => [...document.querySelectorAll('button')].find(b => b.textContent?.trim() === text) as HTMLButtonElement;
      const check = () => [...document.querySelectorAll('label')].find(l => l.textContent?.startsWith('Work on a branch'))?.querySelector('input') as HTMLInputElement | undefined;
      const field = (label: string) => document.querySelector(`input[aria-label="${label}"]`) as HTMLInputElement | null;
      const type = (element: HTMLInputElement, value: string) => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(element, value);
        element.dispatchEvent(new Event('input', { bubbles: true }));
      };
      const harness = (label: string) => [...document.querySelectorAll('[role="radio"]')].find(b => b.textContent === label) as HTMLButtonElement;
      // The dialog's own line: the list's error line is behind it, and goes with the next poll
      const refusal = () => [...document.querySelectorAll('[role="alert"]')].find(a => !host.contains(a))?.textContent;
      const open = async () => { await act(async () => controller!.sidebarState!.openNewAgentInDir('/Users/me/new')); await flush(); };
      await open();
      // Off until asked, and then nothing starts before a branch is named
      expect(check()?.checked).toBe(false);
      expect(field('Branch')).toBeNull();
      await act(async () => check()!.click());
      expect(inDialog('Start Claude Code').disabled).toBe(true);
      await act(async () => type(field('Branch')!, '   '));
      expect(inDialog('Start Claude Code').disabled).toBe(true);
      await act(async () => type(field('Branch')!, ' feature/new '));
      expect(inDialog('Start Claude Code').disabled).toBe(false);
      await act(async () => inDialog('Start Claude Code').click()); await flush();
      // The folder as chosen, the branch as typed, no base and no repository: the backend settles those
      expect(harnessApi.spawn).toHaveBeenLastCalledWith('claude', '/Users/me/new', 120, 32, undefined, undefined, undefined, undefined, { branch: 'feature/new' });
      expect(field('Branch')).toBeNull();
      // The next dialog does not ask for it again by itself; a base goes as typed
      await open();
      expect(check()?.checked).toBe(false);
      await act(async () => check()!.click());
      expect(field('Branch')!.value).toBe('');
      await act(async () => type(field('Branch')!, 'lane'));
      await act(async () => type(field('Base of a new branch')!, ' origin/main'));
      await act(async () => inDialog('Start Claude Code').click()); await flush();
      expect(harnessApi.spawn).toHaveBeenLastCalledWith('claude', '/Users/me/new', 120, 32, undefined, undefined, undefined, undefined, { branch: 'lane', base: 'origin/main' });
      // A refusal is said in the dialog, which stays open with what was typed, until the request changes
      vi.mocked(harnessApi.spawn).mockRejectedValue('Invalid worktree branch name');
      await open();
      await act(async () => check()!.click());
      await act(async () => type(field('Branch')!, 'a..b'));
      expect(refusal()).toBeUndefined();
      await act(async () => inDialog('Start Claude Code').click()); await flush();
      expect(refusal()).toBe('Invalid worktree branch name');
      expect(field('Branch')!.value).toBe('a..b');
      // It outlasts a read of the list, which clears the list's own error line
      await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
      expect(refusal()).toBe('Invalid worktree branch name');
      await act(async () => type(field('Branch')!, 'ab'));
      expect(refusal()).toBeUndefined();
      // A terminal gets no worktree: it is not offered one, and none is asked for it
      vi.mocked(harnessApi.spawn).mockResolvedValue({ ...running, cwd: '/Users/me/new' });
      await act(async () => harness('Terminal').click());
      expect(check()).toBeUndefined();
      expect(field('Branch')).toBeNull();
      await act(async () => inDialog('Start Terminal').click()); await flush();
      expect(harnessApi.spawn).toHaveBeenLastCalledWith('shell', '/Users/me/new', 120, 32);
      // Offered with roles and supervision (Beta): off, the dialog is as before
      await open();
      await act(async () => harness('Claude').click());
      expect(check()).toBeDefined();
      await act(async () => useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'supervision', channel: 'beta', label: 'Roles and supervision', summary: '', on: false, inUse: false, own: null }] } }));
      expect(check()).toBeUndefined();
      await act(async () => inDialog('Start Claude Code').click()); await flush();
      expect(harnessApi.spawn).toHaveBeenLastCalledWith('claude', '/Users/me/new', 120, 32);
    } finally { pluginRegistry.unregister('mcr-233-dialog'); useFeatures.setState({ status: null }); }
  });

  it('says in the list that a closed session\'s managed worktree stayed, and why; a removed one needs no line (MCR-233)', async () => {
    vi.mocked(harnessApi.signal).mockResolvedValue();
    const other: Hosted = { ...running, id: 'r3', title: 'Third session' };
    vi.mocked(harnessApi.list).mockResolvedValue([running, other]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const close = async (h: Hosted, rest: Hosted[]) => {
      await act(async () => button(`Actions for ${h.title}`).click());
      await act(async () => ([...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.includes('Close session'))!).click()); await flush();
      vi.mocked(harnessApi.list).mockResolvedValue([{ ...h, exit: ended.exit }, ...rest]);
      await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
      vi.mocked(harnessApi.list).mockResolvedValue(rest);
      await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    };
    const note = () => host.querySelector('.hs-error[role="status"]')?.textContent;
    vi.mocked(harnessApi.forget).mockResolvedValue({ worktree: { status: 'kept', path: '/work/wt/lane', bytesFreed: 0, reason: 'the worktree has uncommitted or untracked changes' } });
    await close(running, [other]);
    expect(harnessApi.forget).toHaveBeenCalledExactlyOnceWith('r1', true);
    // It stays through the reads of the list that followed
    expect(note()).toBe('The session is closed and its worktree /work/wt/lane is kept: the worktree has uncommitted or untracked changes. Reports has the same note.');
    // The next session chosen takes it away
    await act(async () => rows().find(r => r.textContent?.includes('Third session'))!.querySelector('button')!.click());
    expect(note()).toBeUndefined();
    vi.mocked(harnessApi.forget).mockResolvedValue({ worktree: { status: 'removed', path: '/work/wt/third', bytesFreed: 4096 } });
    await close(other, []);
    expect(harnessApi.forget).toHaveBeenLastCalledWith('r3', true);
    expect(note()).toBeUndefined();
  });

  // MCR-233 review, P2: only Close session removes a checkout. A session that ended on its own keeps its worktree and its row
  it('leaves a session that quit from its terminal listed while it holds a worktree, and closes it from its ended row', async () => {
    const holds = (h: Hosted): Hosted => ({ ...h, harness: { name: '', profile: 'claude', state: h.exit ? 'exited' : 'idle', since: 1, precise: true, agentSession: null, lastMessage: null, attention: null, worktree: { path: '/work/wt/lane' } } });
    const gone = holds({ ...running, exit: { code: 0, signal: null, at: 4 } });
    vi.mocked(harnessApi.list).mockResolvedValue([holds(running)]);
    vi.mocked(harnessApi.forget).mockResolvedValue({ checkout: '/work/wt/lane' });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => (host.querySelector('.hs-item') as HTMLButtonElement).click()); await flush();
    const note = () => host.querySelector('.hs-error[role="status"]')?.textContent;
    const item = (text: string) => [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.includes(text));
    // The agent exits after keys typed in its terminal: the forget that follows is no close
    vi.mocked(harnessApi.list).mockResolvedValue([gone]);
    await act(async () => button('quit r1').click()); await flush();
    expect(harnessApi.forget).toHaveBeenCalledExactlyOnceWith('r1');
    expect(harnessApi.signal).not.toHaveBeenCalled();
    expect(host.querySelector('[data-terminal="r1"]')).toBeNull();
    // It was not forgotten: the row stays as ended, and the line says why
    expect(rows().map(r => r.querySelector('strong')?.textContent?.trim())).toEqual(['Fixing tests']);
    expect(note()).toBe('The session ended and stays in the list, because it holds the worktree /work/wt/lane. Close session (its row\'s menu) checks the worktree and removes it when nothing in it would be lost.');
    // Reads of the list ask nothing again
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect(harnessApi.forget).toHaveBeenCalledTimes(1);

    // Close session on the ended row: nothing to hang up, the forget is the close. One that could not be checked stays, to close again,
    // and no plugin hears of a close
    const emitted = vi.spyOn(pluginRegistry, 'emitEvent');
    const closedEvents = () => emitted.mock.calls.filter(([name]) => name === 'session:closed');
    vi.mocked(harnessApi.forget).mockRejectedValueOnce('Not closed: the worktree /work/wt/lane was not checked, because the runner no longer lists the session. The session stays in the list: close it again');
    await act(async () => button('Actions for Fixing tests').click());
    await act(async () => item('Close session')!.click()); await flush();
    expect(harnessApi.signal).not.toHaveBeenCalled();
    expect(harnessApi.forget).toHaveBeenLastCalledWith('r1', true);
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect(note()).toBe('Not closed: the worktree /work/wt/lane was not checked, because the runner no longer lists the session. The session stays in the list: close it again');
    expect(rows()).toHaveLength(1);
    expect(harnessApi.forget).toHaveBeenCalledTimes(2);
    expect(closedEvents()).toEqual([]);

    vi.mocked(harnessApi.forget).mockImplementationOnce(async () => {
      vi.mocked(harnessApi.list).mockResolvedValue([]);
      return { worktree: { status: 'removed', path: '/work/wt/lane', bytesFreed: 4096 } };
    });
    await act(async () => button('Actions for Fixing tests').click());
    await act(async () => item('Close session')!.click()); await flush();
    expect(harnessApi.forget).toHaveBeenLastCalledWith('r1', true);
    expect(harnessApi.forget).toHaveBeenCalledTimes(3);
    expect(harnessApi.signal).not.toHaveBeenCalled();
    expect(rows()).toHaveLength(0);
    // The close that went through is told, once
    expect(closedEvents()).toEqual([['session:closed', { id: 'r1' }]]);
  });

  it('makes a Close session whose hang-up failed no close: the forget after the exit does not ask for the worktree check (MCR-233)', async () => {
    const holds = (h: Hosted): Hosted => ({ ...h, harness: { name: '', profile: 'claude', state: h.exit ? 'exited' : 'idle', since: 1, precise: true, agentSession: null, lastMessage: null, attention: null, worktree: { path: '/work/wt/lane' } } });
    vi.mocked(harnessApi.list).mockResolvedValue([holds(running)]);
    vi.mocked(harnessApi.signal).mockRejectedValueOnce('Runner: no such session');
    vi.mocked(harnessApi.forget).mockResolvedValue({ checkout: '/work/wt/lane' });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => button('Actions for Fixing tests').click());
    await act(async () => ([...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.includes('Close session'))!).click()); await flush();
    expect(harnessApi.signal).toHaveBeenCalledExactlyOnceWith('r1', 'HUP');
    // The agent then exits on its own: its forget is no close
    vi.mocked(harnessApi.list).mockResolvedValue([holds({ ...running, exit: { code: 0, signal: null, at: 4 } })]);
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect(harnessApi.forget).toHaveBeenCalledExactlyOnceWith('r1');
  });

  describe('ended executors that hold a worktree (MCR-600)', () => {
    const executor = (id: string, title: string, over: Partial<Hosted> = {}, tracked: Partial<NonNullable<Hosted['harness']>> = {}): Hosted => ({
      ...running, id, title, cwd: `/work/repo/wt/${id}`, exit: { code: 0, signal: null, at: 4 }, ...over,
      harness: { name: '', profile: 'claude', state: 'exited', since: 1, precise: true, agentSession: null, lastMessage: null, attention: null, supervisor: 'r1', createdBy: 'r1', worktree: { path: `/work/repo/wt/${id}` }, ...tracked },
    });
    const names = (box: ParentNode | null) => [...box?.querySelectorAll('.hs-row') ?? []].map(r => r.querySelector('.hs-actions button')?.getAttribute('aria-label')?.replace('Actions for ', ''));
    const inFolders = () => names(host.querySelector('.hs-dirs'));
    const entry = () => host.querySelector('.hs-ended');
    const toggle = () => entry()?.querySelector<HTMLButtonElement>('.hs-earlier-toggle');
    const show = async (list: Hosted[]) => {
      vi.mocked(harnessApi.list).mockResolvedValue(list);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    };
    const closeRow = async (title: string) => {
      await act(async () => button(`Actions for ${title}`).click());
      await act(async () => [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.includes('Close session'))!.click()); await flush();
    };

    it('lists them apart, closed at first, and leaves every other row in its folder', async () => {
      await show([
        running,
        executor('done', 'Done lane'),
        executor('failed', 'Failed lane', { exit: { code: 1, signal: null, at: 4 } }),
        withReport(executor('told', 'Reported lane'), 'done', 'Read me'),
        executor('busy', 'Busy lane', { exit: null }, { state: 'working' }),
        executor('mine', 'My branch', {}, { createdBy: null, supervisor: null }),
      ]);
      expect(inFolders().sort()).toEqual(['Busy lane', 'Failed lane', 'Fixing tests', 'My branch', 'Reported lane']);
      expect(toggle()?.textContent?.trim()).toBe('Ended executors · 1');
      expect(toggle()?.getAttribute('aria-expanded')).toBe('false');
      expect(names(entry())).toEqual([]);
      await act(async () => toggle()!.click());
      expect(toggle()?.getAttribute('aria-expanded')).toBe('true');
      expect(names(entry())).toEqual(['Done lane']);
      // In its lead's folder, with its own named on the row
      expect(entry()!.querySelector('section')?.getAttribute('aria-label')).toBe('Ended executors in /work/repo');
      expect(entry()!.querySelector('.hs-rel.subdir')?.textContent).toBe('done');
      // Showing them asks the harness for nothing
      expect(harnessApi.forget).not.toHaveBeenCalled();
      expect(harnessApi.signal).not.toHaveBeenCalled();
    });

    it('keeps Earlier under the repository after the lead and checkout are gone (MCR-605)', async () => {
      const liveTree = { repo: '/work/repo', path: '/other/lane', branch: 'feature/one' };
      vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'old', cwd: liveTree.path, modified: 1, title: 'Earlier worker', gone: true, liveTree }]);
      await show([executor('a', 'Lane A', { cwd: liveTree.path }, { supervisor: null, worktree: liveTree, liveTree })]);
      expect(folders().map(f => f.getAttribute('aria-label'))).toEqual(['Folder /work/repo']);
      expect(button('Start a session in /work/repo')).toBeNull();
      await act(async () => folders()[0].querySelector<HTMLButtonElement>('.hs-earlier-toggle')!.click());
      const tag = folders()[0].querySelector('.hs-rel.subdir');
      expect(tag?.textContent).toBe('feature/one');
      expect(tag?.getAttribute('title')).toBe('In /other/lane');
      await act(async () => toggle()!.click());
      expect(entry()!.querySelector('section')?.getAttribute('aria-label')).toBe('Ended executors in /work/repo');
      expect(entry()!.querySelector('.hs-rel.subdir')?.getAttribute('title')).toBe('Works in /other/lane');
    });

    it('keeps no folder in the list for them, and shows no entry without one', async () => {
      // An older service gave no repository and the lead is gone.
      await show([{ ...running, cwd: '/work/other' }, executor('a', 'Lane A', {}, { supervisor: null }), executor('b', 'Lane B', {}, { supervisor: null })]);
      expect(folders().map(f => f.getAttribute('aria-label'))).toEqual(['Folder /work/other']);
      await act(async () => toggle()!.click());
      expect([...entry()!.querySelectorAll('section')].map(s => s.getAttribute('aria-label'))).toEqual(['Ended executors in /work/repo/wt/a', 'Ended executors in /work/repo/wt/b']);
      vi.mocked(harnessApi.list).mockResolvedValue([running]);
      await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
      expect(entry()).toBeNull();
    });

    it('closes one from its row there, with the worktree check, and says where one that was refused still is', async () => {
      await show([running, executor('done', 'Done lane')]);
      await act(async () => toggle()!.click());
      vi.mocked(harnessApi.forget).mockRejectedValueOnce('Not closed: close it again');
      await closeRow('Done lane');
      expect(harnessApi.forget).toHaveBeenCalledExactlyOnceWith('done', true);
      expect(host.querySelector('.hs-error[role="status"]')?.textContent).toBe('Not closed: close it again (the session is under Ended executors)');
      expect(names(entry())).toEqual(['Done lane']);
      vi.mocked(harnessApi.forget).mockImplementationOnce(async () => {
        vi.mocked(harnessApi.list).mockResolvedValue([running]);
        return { worktree: { status: 'removed', path: '/work/repo/wt/done', bytesFreed: 4096 } };
      });
      await closeRow('Done lane');
      expect(harnessApi.forget).toHaveBeenLastCalledWith('done', true);
      expect(harnessApi.signal).not.toHaveBeenCalled();
      expect(entry()).toBeNull();
      expect(inFolders()).toEqual(['Fixing tests']);
    });

    it('moves a reported one there once its report is seen', async () => {
      const told = withReport(executor('told', 'Reported lane'), 'done', 'Read me');
      const before = { ...told, harness: { ...executor('told', '').harness!, attention: told.harness!.attention } };
      await show([running, before]);
      expect(inFolders()).toContain('Reported lane');
      expect(entry()).toBeNull();
      vi.mocked(harnessApi.list).mockResolvedValue([running, executor('told', 'Reported lane')]);
      await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
      expect(inFolders()).toEqual(['Fixing tests']);
      expect(toggle()?.textContent?.trim()).toBe('Ended executors · 1');
    });
  });

  it('offers no Close session on an ended row that holds no worktree', async () => {
    const reported = withReport({ ...running, exit: ended.exit }, 'done', 'Read the report');
    vi.mocked(harnessApi.list).mockResolvedValue([reported]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => button('Actions for Fixing tests').click());
    const labels = [...host.querySelectorAll('[role="menuitem"]')].map(b => b.textContent?.trim());
    expect(labels).toContain('Mark report as seen');
    expect(labels).not.toContain('Close session');
  });

  it.each(['claude', 'codex', 'antigravity', 'pi', 'opencode', 'shell'])('adds a project folder and starts %s inside it', async profile => {
    vi.mocked(harnessApi.list).mockResolvedValue([]);
    vi.mocked(harnessApi.spawn).mockResolvedValue({ ...running, cwd: '/Users/me/new' });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.textContent).toContain('No sessions. Add a project with the folder button above, then start an agent from its +. Sessions keep running when you close the window.');
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/new/');
    await act(async () => button('Add project').click()); await flush();
    expect(folders().map(f => f.querySelector('.hs-dir-path')?.textContent)).toEqual(['~/new']);
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...running, cwd: '/Users/me/new' }]);
    // One "+" per folder: offer every launch profile supplied by the backend
    await act(async () => button('Start a session in /Users/me/new').click());
    const offered = [...host.querySelectorAll('[role="menuitem"]')] as HTMLButtonElement[];
    expect(offered.map(b => b.textContent?.trim())).toEqual(['Claude Code', 'Codex', 'Antigravity', 'Pi', 'OpenCode', 'Terminal']);
    await act(async () => offered[['claude', 'codex', 'antigravity', 'pi', 'opencode', 'shell'].indexOf(profile)].click()); await flush();
    expect(harnessApi.spawn).toHaveBeenCalledWith(profile, '/Users/me/new', 120, 32);
    expect(host.querySelector('[data-terminal="r1"]')).not.toBeNull();
  });

  it('shows what each session is doing and marks the one waiting for the person without moving it', async () => {
    const tracked = { name: '', profile: 'claude', since: 1, precise: true, agentSession: null, lastMessage: null };
    const working: Hosted = { ...running, id: 'w1', openTasks: 2, harness: { ...tracked, state: 'working', attention: null } };
    const blocked: Hosted = { ...running, id: 'b1', harness: { ...tracked, name: 'reviewer', state: 'waiting', attention: { kind: 'permission', text: 'Claude needs your permission to use Bash', since: 5 } } };
    vi.mocked(harnessApi.list).mockResolvedValue([working, blocked]);
    vi.mocked(harnessApi.cockpit).mockResolvedValue({ schema: 2, version: 1, updated: 1, sessions: {}, tracks: [], actions: [{ id: 'prompt:b1', title: 'Asks', kind: 'answer_prompt', derived: 'prompt', where: { session: 'b1' }, since: 5 }] });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.textContent).toContain('2 tasks');
    expect(host.querySelector('.hs-dot.waiting')?.getAttribute('aria-label')).toBe('waiting for you');
    // One row per session, in start order: the waiting one says why, with no second card for it
    // The list's header counts what needs the person
    expect(needsButton().closest('.ui-pane__header')).not.toBeNull();
    expect(needsButton().textContent).toBe('1 needs you');
    expect(rows()).toHaveLength(2);
    expect(rows()[0].className).toContain('needs-you');
    expect(rows()[0].textContent).toContain('reviewer');
    expect(rows()[0].textContent).toContain('Claude needs your permission to use Bash');
    await act(async () => (rows()[0].querySelector('.hs-item') as HTMLButtonElement).click()); await flush();
    expect(host.querySelector('[data-terminal="b1"]')).not.toBeNull();
    expect(harnessApi.ack).not.toHaveBeenCalled();
  });

  // MCR-703: the offer opens the setting, which has the only button that adds
  it('offers an auto-mode root while the feature is on, and opens Settings at Auto mode', async () => {
    const roots = (on: boolean) => useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'auto-mode-roots', channel: 'alpha', label: '', summary: '', on, inUse: false, own: null }] } });
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    vi.mocked(harnessApi.cockpit).mockResolvedValue({ schema: 2, version: 1, updated: 1, sessions: {}, tracks: [], actions: [], rootOffer: { session: running.id, at: 5 } });
    roots(false);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.querySelector('.hs-needs-open')?.textContent ?? '').not.toContain('1');
    await act(async () => roots(true)); await flush();
    expect(needsButton().textContent).toBe('1 needs you');
    await act(async () => needsButton().click()); await flush();
    await act(async () => [...document.querySelectorAll('button')].find(b => b.textContent === 'Open Settings → Auto mode')!.click());
    expect(useStore.getState()).toMatchObject({ settingsOpen: true, settingsTarget: 'auto-mode' });
    expect(harnessApi.autoRoots.offerSeen).not.toHaveBeenCalled();
    useStore.getState().setSettingsOpen(false);
  });

  // MCR-822: one read for the button, the list and the Work pane; a row opens the form and does nothing else
  it('counts a prepared work manifest, hands it to the Work pane and opens the start form from its row', async () => {
    useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'work-units', channel: 'alpha', label: '', summary: '', on: true, inUse: false, own: null }] } });
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    const draft = { id: 'd1', by: 'Backlog lead', session: running.id, reference: 'jira:MCR-1', at: 5 };
    vi.mocked(harnessApi.cockpit).mockResolvedValue({ schema: 2, version: 1, updated: 1, sessions: {}, tracks: [], actions: [], drafts: [draft] });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(needsButton().textContent).toBe('1 needs you');
    expect(useDrafts.getState().drafts).toEqual([draft]);
    await act(async () => needsButton().click()); await flush();
    await act(async () => needsBox()!.querySelector<HTMLButtonElement>('[aria-label="Open the form for MCR-1"]')!.click()); await flush();
    expect(needsBox()).toBeNull();
    expect([...document.querySelectorAll('[role="dialog"]')].some(box => box.textContent?.includes('Start a unit'))).toBe(true);
    expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
  });

  it('lists what needs the person apart from what is done, and opens the chosen session without dismissing requests', async () => {
    const tracked = { name: '', profile: 'codex', state: 'idle' as const, since: 1, precise: true, agentSession: null, lastMessage: null };
    const request: Hosted = { ...running, id: 'request', harness: { ...tracked, name: 'Reviewer', attention: { kind: 'assessment', text: 'Which branch?', since: 5 } } };
    const done: Hosted = { ...running, id: 'done', harness: { ...tracked, name: 'Builder', attention: { kind: 'notification', text: 'Build passed', since: 6 } } };
    vi.mocked(harnessApi.list).mockResolvedValue([request, done]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => needsButton().click()); await flush();
    expect([...needsBox()!.querySelectorAll('[data-action]')].map(row => row.getAttribute('data-action'))).toEqual(['mark:request']);
    expect([...needsBox()!.querySelectorAll('[data-done]')].map(row => row.getAttribute('data-done'))).toEqual(['done']);
    await act(async () => needsBox()!.querySelector<HTMLButtonElement>('[data-done="done"] .nl-open')!.click()); await flush();
    expect(needsBox()).toBeNull();
    expect(host.querySelector('.hs-pane:not([hidden]) [data-terminal="done"]')).not.toBeNull();
    expect(harnessApi.ack).toHaveBeenCalledWith('done', 6);
    vi.mocked(harnessApi.ack).mockClear();
    await act(async () => needsButton().click()); await flush();
    await act(async () => needsBox()!.querySelector<HTMLButtonElement>('[data-action="mark:request"] .nl-open')!.click()); await flush();
    expect(host.querySelector('.hs-pane:not([hidden]) [data-terminal="request"]')).not.toBeNull();
    expect(harnessApi.ack).not.toHaveBeenCalled();
  });

  it('acknowledges new notices in the focused session only while the app is visible', async () => {
    const tracked = { name: '', profile: 'codex', state: 'idle' as const, since: 1, precise: true, agentSession: null, lastMessage: null };
    const session: Hosted = { ...running, harness: { ...tracked, attention: null } };
    vi.mocked(harnessApi.list).mockResolvedValue([session]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => (host.querySelector('.hs-item') as HTMLButtonElement).click()); await flush();
    vi.mocked(document.hasFocus).mockReturnValue(false);
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...session, harness: { ...tracked, attention: { kind: 'notification', text: 'Done', since: 8 } } }]);
    await act(async () => root.render(<LiveWorkspace active={false} recentDirectories={[]}/>));
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(harnessApi.ack).not.toHaveBeenCalled();
    vi.mocked(document.hasFocus).mockReturnValue(true);
    vi.mocked(harnessApi.list).mockResolvedValue([session]);
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect(harnessApi.ack).toHaveBeenCalledWith('r1', 8);
  });

  it('lists a session\'s subagents under it, with unread messages and its status', async () => {
    const now = Date.now();
    const parent: Hosted = {
      ...running, id: 'p1', unread: 2,
      shells: [
        { pid: 901, command: 'cargo test -p kafka --lib control', started: now - 131_000, cpu: 42, quietSince: now - 5_000 },
        { pid: 902, command: 'kafka-c8c1 control', started: now - 1_500_000, cpu: 1.31, quietSince: now - 1_440_000 },
        { pid: 903, command: 'vim notes', started: now - 60_000, cpu: 0.2, stopped: true, quietSince: now - 1_000 },
      ],
      harness: { name: 'Memory', profile: 'claude', state: 'working', since: 1, precise: true, agentSession: null, lastMessage: null, attention: null, status: 'running the regrade' },
      subagents: [
        { id: 'a1', description: 'MEM-653 false-premise template', agentType: 'general-purpose', model: 'sonnet', started: now - 60_000, lastActivity: now - 5_000 },
        { id: 'b2b2b2b2b2', description: '', agentType: 'Explore', model: '', started: now - 3_000_000, lastActivity: now - 1_800_000 },
        { id: 'c3', description: 'MEM-650 guard', agentType: 'general-purpose', model: 'opus', started: now - 3_000_000, lastActivity: now - 2_000_000, finished: true },
      ],
    };
    vi.mocked(harnessApi.list).mockResolvedValue([parent]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.textContent).toContain('2 unread');
    // What it is doing, in its own words; how long it has been at it is in the state mark of the meter column
    expect(host.querySelector('.hs-status')?.textContent).toBe('running the regrade');
    expect(host.querySelector('.hs-meters .hs-state.working')?.textContent).toMatch(/^Working \d+h \d+m$/);
    // A shell command it left running, with how long
    const shell = [...host.querySelectorAll('.hs-shells li')];
    expect(shell.map(li => li.className)).toEqual(['active', 'quiet', 'stopped']);
    expect(shell[0].textContent).toBe('cargo test -p kafka --lib control2m');
    expect(shell[0].getAttribute('title')).toContain('pid 901');
    // No processor use for a long time: said as quiet, since waiting and stuck look alike
    expect(shell[1].textContent).toBe('kafka-c8c1 controlquiet 24m · 25m');
    expect(shell[1].getAttribute('title')).toContain('1.3s of processor time');
    expect(shell[1].getAttribute('title')).toContain('may be waiting');
    expect(shell[2].textContent).toBe('vim notesstopped · 1m');
    const subs = [...host.querySelectorAll('.hs-subs:not(.hs-shells) li')];
    // Finished ones are not shown; the rest are one line each, details in the tooltip
    expect(subs.map(li => li.className)).toEqual(['active', '']);
    expect(subs[0].textContent).toBe('MEM-653 false-premise template');
    expect(subs[0].getAttribute('title')).toContain('general-purpose · sonnet · active');
    expect(subs[1].textContent).toBe('Subagent b2b2b2b2');
    // A subagent has no terminal: its row is not a button
    expect(subs[0].querySelector('button')).toBeNull();
  });

  it('folds the file watchers of an agent into one line, which is not work it left running', async () => {
    const idle: Hosted = { ...running, id: 'w1', shells: [], fileWatchers: 14, harness: { name: 'Lead', profile: 'claude', state: 'idle', since: 1, precise: true, agentSession: null, lastMessage: null, attention: null } };
    const lines = () => [...host.querySelectorAll('.hs-shells li')].map(li => [li.className, li.textContent]);
    const show = async (h: Hosted) => {
      vi.mocked(harnessApi.list).mockResolvedValue([h]);
      await act(async () => root.render(<LiveWorkspace key={JSON.stringify(h)} active recentDirectories={[]}/>)); await flush();
    };
    await show(idle);
    expect(lines()).toEqual([['helpers', '14 file watchers']]);
    expect(host.querySelector('.hs-row')?.className).toContain('idle');
    // After the commands, whose rows stay
    await show({ ...idle, fileWatchers: 1, shells: [{ pid: 901, command: 'cargo test', started: Date.now() - 131_000, quietSince: Date.now() }] });
    expect(lines()).toEqual([['active', 'cargo test2m'], ['helpers', '1 file watcher']]);
    expect(host.querySelector('.hs-row')?.className).not.toContain('idle');
    await show({ ...idle, fileWatchers: undefined });
    expect(host.querySelector('.hs-shells')).toBeNull();
  });

  it('says below the supervisor\'s own report that work is stuck behind it', async () => {
    const attention = { kind: 'assessment' as const, text: 'Needs you: which key?', since: 1, report: 'needs_human' as const, waitingWork: 'A message waits' };
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...running, id: 'sup1', meta: { profile: 'claude', name: 'Supervisor', role: 'supervisor' }, harness: { profile: 'claude', state: 'idle', name: 'Supervisor', attention } as Hosted['harness'] }]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect([...host.querySelectorAll('.hs-supervisor .hs-needs')].map(x => x.textContent)).toEqual(['Needs you: which key?', 'A message waits']);
  });

  it('opens the supervisor with one click and keeps it on top', async () => {
    const boss: Hosted = { ...running, id: 'sup1', started: 1, meta: { profile: 'claude', name: 'Supervisor', role: 'supervisor' } };
    vi.mocked(harnessApi.supervisor).mockResolvedValue(boss);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const open = host.querySelector('.hs-supervisor-open') as HTMLButtonElement;
    expect(open.textContent).toContain('Open supervisor');
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, boss]);
    await act(async () => open.click()); await flush();
    expect(harnessApi.supervisor).toHaveBeenCalledWith(120, 32);
    expect(host.querySelector('[data-terminal="sup1"]')).not.toBeNull();
    // Its own tile above the list, not a row in it
    expect(host.querySelector('.hs-supervisor')?.className).toContain('running selected');
    expect(host.querySelector('.hs-supervisor strong')?.textContent).toBe('Supervisor');
    expect(rows()).toHaveLength(1);
    expect(folders()).toHaveLength(1);
    expect(button('Actions for the supervisor')).not.toBeNull();
    // A second click selects the running one instead of starting another
    await act(async () => (host.querySelector('.hs-supervisor-open') as HTMLButtonElement).click()); await flush();
    expect(harnessApi.supervisor).toHaveBeenCalledTimes(1);
  });

  const emptyCockpit = { schema: 2, version: 1, updated: 1, sessions: {}, tracks: [], actions: [] };
  /** The Supervisor's read is `all`; a session's board reads only its own actions (`boards`), else nothing */
  const cockpitReads = (all: Cockpit, boards: Record<string, Cockpit['actions']> = {}) =>
    vi.mocked(harnessApi.cockpit).mockImplementation(async session => (session ? { ...emptyCockpit, actions: boards[session] ?? [] } : all));
  const supervisorReads = () => vi.mocked(harnessApi.cockpit).mock.calls.filter(([session]) => !session).length;

  // MCR-219, MCR-568: one read of the cockpit for the button, the list and every terminal; a need link opens the card
  const decision = { id: 'pr18-q2', title: 'Which way?', kind: 'decision' as const, by: 'supervisor', where: { session: 'r1' }, options: ['A', 'B'], risk: 'reversible' as const, need: true, updated: 3 };
  for (const withSupervisor of [true, false]) it(`gives terminals the open needs from the one cockpit read, and a need link opens the list at the card, ${withSupervisor ? 'with' : 'without'} a Supervisor`, async () => {
    const boss: Hosted = { ...running, id: 'sup1', started: 1, meta: { profile: 'claude', name: 'Supervisor', role: 'supervisor' } };
    vi.mocked(harnessApi.list).mockResolvedValue(withSupervisor ? [running, boss] : [running]);
    // A session's board reads its own part: the Supervisor's decision is not on r1's, nor is the prompt in r1 itself
    const prompt = { id: 'prompt:r1', title: 'At a prompt', kind: 'answer_prompt' as const, derived: 'prompt' as const, where: { session: 'r1' }, since: 1 };
    cockpitReads({ schema: 2, version: 1, updated: 1, sessions: {}, tracks: [], actions: [decision, prompt] }, { r1: [prompt] });
    const scroll = vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(() => {});
    const frame = async () => { await act(async () => { await new Promise(resolve => requestAnimationFrame(() => resolve(null))); }); await flush(); };
    const keyboard = (id: string) => host.querySelector(`textarea[aria-label="keyboard of ${id}"]`);
    try {
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      await act(async () => rows().find(row => row.textContent?.includes('Fixing tests'))?.querySelector('button')?.click()); await flush();
      await frame();
      expect(document.activeElement).toBe(keyboard('r1'));
      // Its own part is its id; only open needs are named
      expect(host.querySelector('[data-terminal="r1"]')!.getAttribute('data-needs')).toBe('r1: supervisor/pr18-q2');
      const reads = supervisorReads();
      expect(reads).toBe(1);
      await act(async () => button('need link in r1').click()); await flush();
      const card = needsBox()!.querySelector<HTMLElement>('[data-need="supervisor/pr18-q2"]')!;
      expect(card.classList.contains('ck-target')).toBe(true);
      expect(scroll).toHaveBeenCalled();
      // The card has the keyboard, and keeps it: no terminal takes it a frame later, and no other session was opened
      expect(document.activeElement).toBe(card);
      await frame();
      expect(document.activeElement).toBe(card);
      expect(host.querySelector('[data-terminal="sup1"]')).toBeNull();
      // Nor does a terminal that comes on screen while the list is open: the pane had no room and has it again
      for (const height of [0, 400]) { slotHeight = height; await act(async () => resizes.forEach(notify => notify())); await frame(); }
      expect(host.querySelector('.hs-pane:not([hidden]) [data-terminal="r1"]')).not.toBeNull();
      expect(document.activeElement).toBe(card);
      // One poller: the list reads nothing of its own, the shared read only went faster once it was open
      expect(supervisorReads()).toBe(reads + 1);
      expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
      // Escape closes it; the box the link was clicked from is gone, so the button gets the keyboard
      const escape = async () => { await act(async () => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); }); await flush(); };
      await escape();
      expect(needsBox()).toBeNull();
      expect(document.activeElement).toBe(needsButton());
      // From a terminal that stays on screen it goes back to that terminal
      await act(async () => (keyboard('r1') as HTMLTextAreaElement).focus());
      await act(async () => button('need link in r1').click()); await flush();
      expect(document.activeElement).toBe(needsBox()!.querySelector('[data-need="supervisor/pr18-q2"]'));
      await escape();
      expect(document.activeElement).toBe(keyboard('r1'));
    } finally { scroll.mockRestore(); }
  });

  // MCR-568: what needs the person, with nobody supervising and the supervision feature off
  describe('the "N need you" list', () => {
    const tracked = { name: '', profile: 'claude', state: 'idle' as const, since: 1, precise: true, agentSession: null, lastMessage: null, attention: null };
    const own = { ...decision, by: 'r1', where: undefined };
    const cockpitOf = (...actions: CockpitAction[]): Cockpit => ({ schema: 2, version: 1, updated: 1, sessions: { r1: { name: 'Fixing tests' } }, tracks: [], actions });
    const open = async () => { await act(async () => needsButton().click()); await flush(); };
    const drawn = () => [...needsBox()!.querySelectorAll('[data-action]')].map(row => row.getAttribute('data-action'));
    const start = async () => { await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush(); };

    it('lists a prompt, an unsent line, a question with choices and a done report without a Supervisor and with supervision off, and opens the session of each', async () => {
      useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'supervision', channel: 'beta', label: 'Roles and supervision', summary: '', on: false, inUse: false, own: null }] } });
      const prompted: Hosted = { ...running, id: 'p1', title: 'Prompted', harness: { ...tracked, state: 'waiting', attention: { kind: 'permission', text: 'Claude needs your permission to use Bash', since: 5 } } };
      const held: Hosted = { ...running, id: 'h1', title: 'Held', harness: { ...tracked, draft: true } };
      const asking = withReport({ ...running, id: 'a1', title: 'Asking' }, 'needs_human', 'Needs you: Which way?', 4);
      const done = withReport({ ...running, id: 'd1', title: 'Built' }, 'done', 'Done: the build', 6);
      vi.mocked(harnessApi.list).mockResolvedValue([prompted, held, asking, done]);
      cockpitReads(cockpitOf(
        { ...own, by: 'a1' },
        { id: 'held:h1', title: 'A line you typed stands unsent', kind: 'human_wait', derived: 'held', where: { session: 'h1' }, since: 3 },
        { id: 'prompt:p1', title: 'It asks for your answer in its terminal', kind: 'answer_prompt', derived: 'prompt', where: { session: 'p1' }, since: 5 },
      ));
      await start();
      expect(needsButton().textContent).toBe('3 need you');
      expect(needsButton().getAttribute('aria-expanded')).toBe('false');
      await open();
      expect(needsButton().getAttribute('aria-expanded')).toBe('true');
      expect(drawn()).toEqual(['prompt:p1', 'held:h1', 'pr18-q2']);
      expect(needsBox()!.querySelector('[data-action="prompt:p1"]')!.textContent).toContain('Claude needs your permission to use Bash');
      expect([...needsBox()!.querySelectorAll('[data-done]')].map(row => row.getAttribute('data-done'))).toEqual(['d1']);
      for (const [row, id] of [['[data-action="held:h1"]', 'h1'], ['[data-action="prompt:p1"]', 'p1'], ['[data-action="pr18-q2"]', 'a1'], ['[data-done="d1"]', 'd1']]) {
        if (!needsBox()) await open();
        await act(async () => needsBox()!.querySelector<HTMLButtonElement>(`${row} .nl-open`)!.click()); await flush();
        expect(needsBox()).toBeNull();
        expect(host.querySelector(`.hs-pane:not([hidden]) [data-terminal="${id}"]`)).not.toBeNull();
      }
      expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
    });

    it('places a choice by ids through the cockpit\'s own call, then shows that session with a note until the line is gone', async () => {
      const asking = withReport(running, 'needs_human', 'Needs you: Which way?');
      vi.mocked(harnessApi.list).mockResolvedValue([asking]);
      cockpitReads(cockpitOf(own));
      vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'r1' });
      await start(); await open();
      vi.mocked(harnessApi.list).mockResolvedValue([{ ...asking, harness: { ...asking.harness!, draft: true } }]);
      await act(async () => byTextIn(needsBox()!, 'B').click()); await flush();
      // The action, its publisher and the version on screen; the place of the option; no text and no Enter
      expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['r1', 'pr18-q2', 3, 'choose', 1]]);
      expect(needsBox()).toBeNull();
      expect(host.querySelector('.hs-pane:not([hidden]) [data-terminal="r1"]')).not.toBeNull();
      expect(host.querySelector('.nl-placed')!.textContent).toContain('not sent. Press Enter there to send it');
      vi.mocked(harnessApi.list).mockResolvedValue([asking]);
      await act(async () => root.render(<LiveWorkspace active={false} recentDirectories={[]}/>)); await flush();
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      expect(host.querySelector('.nl-placed')).toBeNull();
    });

    it('marks as seen only what stands under Done, as it was shown, and says it when the app holds it back', async () => {
      const rowsNow = [withReport(running, 'done', 'Done: the build', 6), withReport({ ...running, id: 'a1' }, 'needs_human', 'Needs you: Which way?', 4), withReport(ended, 'needs_human', 'Needs you: the key is gone', 7),
        { ...running, id: 'p1', harness: { ...tracked, state: 'waiting' as const, attention: { kind: 'permission' as const, text: 'Bash?', since: 5 } } }];
      vi.mocked(harnessApi.list).mockResolvedValue(rowsNow);
      cockpitReads(cockpitOf({ ...own, by: 'a1' }, { id: 'prompt:p1', title: 'Asks', kind: 'answer_prompt', derived: 'prompt', where: { session: 'p1' }, since: 5 }));
      await start(); await open();
      const refusal = 'Held: you came back by a notification';
      vi.mocked(harnessApi.ack).mockRejectedValue(refusal);
      await act(async () => byTextIn(needsBox()!, 'Mark all seen').click()); await flush();
      expect(needsBox()!.querySelector('[role="alert"]')!.textContent).toContain(refusal);
      expect(needsBox()!.querySelectorAll('[data-done]')).toHaveLength(1);
      vi.mocked(harnessApi.ack).mockClear(); vi.mocked(harnessApi.ack).mockResolvedValue();
      await act(async () => byTextIn(needsBox()!, 'Mark all seen').click()); await flush();
      // Never a request, a prompt, or the open report of a session that ended
      expect(vi.mocked(harnessApi.ack).mock.calls).toEqual([['r1', 6]]);
      expect(needsBox()!.querySelector('[role="alert"]')).toBeNull();
    });

    it('stays on screen at zero and after a read that failed, and never says then that nothing needs the person', async () => {
      vi.mocked(harnessApi.list).mockResolvedValue([running]);
      cockpitReads(cockpitOf());
      await start();
      expect(needsButton().textContent).toBe('0 need you');
      expect(needsButton().classList.contains('needs')).toBe(false);
      await open();
      expect(needsBox()!.textContent).toContain('Nothing needs you.');
      vi.mocked(harnessApi.cockpit).mockRejectedValue(new Error('Harness service unavailable'));
      await act(async () => { document.dispatchEvent(new Event('visibilitychange')); }); await flush();
      expect(needsButton().textContent).toBe('could not be read');
      expect(needsBox()!.querySelector('[role="alert"]')!.textContent).toContain('could not be read');
      expect(needsBox()!.textContent).not.toContain('Nothing needs you');
    });

    // The number is made of two reads: the cockpit's alone says nothing of the sessions
    it('names no number while the session list has not answered, and says so when it could not be read', async () => {
      cockpitReads(cockpitOf());
      let answer: (rows: Hosted[]) => void = () => {};
      vi.mocked(harnessApi.list).mockReturnValue(new Promise(resolve => { answer = resolve; }));
      await start(); await open();
      expect(needsButton().textContent).toBe('reading…');
      expect(needsBox()!.textContent).toContain('Reading…');
      expect(needsBox()!.textContent).not.toContain('Nothing needs you');
      const again = async () => { await act(async () => window.dispatchEvent(new Event('focus'))); await flush(); };
      vi.mocked(harnessApi.list).mockRejectedValue(new Error('The session list did not answer'));
      await again();
      expect(needsButton().textContent).toBe('could not be read');
      expect(needsBox()!.querySelector('[role="alert"]')!.textContent).toContain('The session list did not answer');
      expect(needsBox()!.textContent).not.toContain('Nothing needs you');
      vi.mocked(harnessApi.list).mockResolvedValue([running]);
      await again();
      expect(needsButton().textContent).toBe('0 need you');
      expect(needsBox()!.textContent).toContain('Nothing needs you.');
      // Failed after a good one: the rows stay, and are not said to be as of now
      vi.mocked(harnessApi.list).mockResolvedValue([withReport(running, 'done', 'Done: the build')]);
      await again();
      vi.mocked(harnessApi.list).mockRejectedValue(new Error('The session list did not answer'));
      await again();
      expect(needsButton().textContent).toBe('could not be read');
      expect(needsBox()!.textContent).toContain('from the last good read');
      expect(needsBox()!.querySelectorAll('[data-done]')).toHaveLength(1);
      answer([]);
    });

    it('records an unavailable service through the app without logging the service error', async () => {
      vi.mocked(harnessApi.status).mockRejectedValue(new Error('No answer: curl --token=secret'));
      const writes: unknown[] = [];
      mockIPC((command, args) => { if (command === 'record_incidents') writes.push(args); });
      const stop = startIncidentLog();
      try {
        await start();
        expect(host.textContent).toContain('No answer: curl --token=secret');
        expect(writes).toEqual([{ events: [{ site: 'live.list.service', count: 1 }] }]);
      } finally {
        stop();
        clearMocks();
      }
    });

    // Without the service's status the list is not even asked for
    it('says it could not be read when the service gave no status, and takes no other failure of the page for one of the list', async () => {
      cockpitReads(cockpitOf());
      const good = await harnessApi.status();
      vi.mocked(harnessApi.status).mockRejectedValue(new Error('No answer from the service'));
      const again = async () => { await act(async () => window.dispatchEvent(new Event('focus'))); await flush(); };
      await start(); await open();
      expect(harnessApi.listSince).not.toHaveBeenCalled();
      expect(needsButton().textContent).toBe('could not be read');
      expect(needsBox()!.querySelector('[role="alert"]')!.textContent).toContain('No answer from the service');
      vi.mocked(harnessApi.status).mockResolvedValue(good);
      await again();
      expect(needsButton().textContent).toBe('0 need you');
      vi.mocked(harnessApi.status).mockRejectedValue(new Error('No answer from the service'));
      await act(async () => window.dispatchEvent(new Event(HARNESS_PREFERENCES_CHANGED))); await flush();
      expect(host.querySelector('.hs-list-body .hs-error')!.textContent).toContain('No answer from the service');
      expect(needsButton().textContent).toBe('0 need you');
    });

    // The service puts the lead's open report on its card, so the lead has no row of its own there
    for (const [name, behind] of [['ended', { sessionEnded: true }], ['was typed in', { ownerTyped: 9 }]] as const) it(`counts a running lead whose question points at a worker that ${name}, and opens the lead`, async () => {
      const lead = withReport({ ...running, id: 'l1', title: 'Lead' }, 'needs_human', 'Needs you: Which way?', 4);
      vi.mocked(harnessApi.list).mockResolvedValue(name === 'ended' ? [lead] : [lead, running]);
      const card = { ...own, by: 'l1', where: { session: 'r1' }, live: { reportOpen: true }, ...behind } as CockpitAction;
      cockpitReads({ ...cockpitOf(card), rows: [{ ...card, waits: true, asker: 'l1' }] });
      await start();
      expect(needsButton().textContent).toBe('1 needs you');
      await open();
      expect(drawn()).toEqual(['pr18-q2']);
      await act(async () => byTextIn(needsBox()!, 'Open Lead').click()); await flush();
      expect(needsBox()).toBeNull();
      expect(host.querySelector('.hs-pane:not([hidden]) [data-terminal="l1"]')).not.toBeNull();
    });

    it('opens the terminal of a session that ended with its report open', async () => {
      vi.mocked(harnessApi.list).mockResolvedValue([running, withReport(ended, 'needs_human', 'Needs you: the key is gone', 7)]);
      cockpitReads(cockpitOf());
      await start(); await open();
      await act(async () => byTextIn(needsBox()!, 'Open its terminal').click()); await flush();
      expect(host.querySelector('.hs-pane:not([hidden]) [data-terminal="e1"]')).not.toBeNull();
    });

    it('gives the Supervisor\'s own terminal the part it publishes under, so a bare id there is its own need', async () => {
      const boss: Hosted = { ...running, id: 'sup1', started: 1, meta: { profile: 'claude', name: 'Supervisor', role: 'supervisor' } };
      vi.mocked(harnessApi.list).mockResolvedValue([running, boss]);
      cockpitReads(cockpitOf(decision));
      await start();
      await act(async () => (host.querySelector('.hs-supervisor-open') as HTMLButtonElement).click()); await flush();
      expect(host.querySelector('[data-terminal="sup1"]')!.getAttribute('data-needs')).toBe('supervisor: supervisor/pr18-q2');
    });
  });

  // Review 17589: the last good read may name a need that closed while the service could not be read
  it('has no need links after a cockpit read that failed, and has them again after the next good one', async () => {
    const boss: Hosted = { ...running, id: 'sup1', started: 1, meta: { profile: 'claude', name: 'Supervisor', role: 'supervisor' } };
    const cockpit = { schema: 2, version: 1, updated: 1, sessions: {}, tracks: [], actions: [
      { id: 'pr18-q2', title: 'Which way?', kind: 'decision' as const, by: 'supervisor', where: { session: 'r1' }, options: ['A', 'B'], risk: 'reversible' as const, need: true, updated: 3 },
    ] };
    vi.mocked(harnessApi.list).mockResolvedValue([running, boss]);
    cockpitReads(cockpit);
    const needs = () => host.querySelector('[data-terminal="r1"]')!.getAttribute('data-needs');
    const readAgain = async () => { await act(async () => { document.dispatchEvent(new Event('visibilitychange')); }); await flush(); };
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => rows().find(row => row.textContent?.includes('Fixing tests'))?.querySelector('button')?.click()); await flush();
    expect(needs()).toBe('r1: supervisor/pr18-q2');
    vi.mocked(harnessApi.cockpit).mockImplementation(async session => { if (session) return emptyCockpit; throw new Error('Harness service unavailable'); });
    await readAgain();
    expect(needs()).toBe('');
    // A click on what was a link a moment ago opens nothing
    await act(async () => button('need link in r1').click()); await flush();
    expect(needsBox()).toBeNull();
    cockpitReads(cockpit);
    await readAgain();
    expect(needs()).toBe('r1: supervisor/pr18-q2');
  });

  // Session boards: a session shows what it and the sessions below it published, the Supervisor's cockpit shows all
  it('shows a session its own board over its terminal, a lead with the sessions below it, and only on screen', async () => {
    const boss: Hosted = { ...running, id: 'sup1', started: 1, meta: { profile: 'claude', name: 'Supervisor', role: 'supervisor' } };
    const executor: Hosted = { ...running, id: 'x1', started: 3, title: 'Executing', harness: { name: '', profile: 'claude', state: 'working', since: 1, precise: true, agentSession: null, lastMessage: null, attention: null, supervisor: 'r1' } };
    const decision = { id: 'q1', title: 'Which store?', kind: 'decision' as const, by: 'x1', where: { session: 'x1' }, options: ['A', 'B'], risk: 'reversible' as const, need: true, updated: 3 };
    vi.mocked(harnessApi.list).mockResolvedValue([running, executor, boss]);
    cockpitReads({ ...emptyCockpit, actions: [decision] }, { r1: [decision], x1: [decision] });
    vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'x1' });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    // No session pane shown: no board is read
    expect(vi.mocked(harnessApi.cockpit).mock.calls.filter(([session]) => session)).toEqual([]);
    await act(async () => rows().find(row => row.textContent?.includes('Fixing tests'))?.querySelector('button')?.click()); await flush();
    expect(harnessApi.cockpit).toHaveBeenCalledWith('r1');
    const board = host.querySelector('.ck-board')!;
    expect(board.querySelector('.ck-scope')?.textContent).toBe('this session and 1 below it');
    expect(board.textContent).toContain('Which store?');
    // The same clicks as on the cockpit: ids and the stamp on screen, nothing placed without Enter
    await act(async () => [...board.querySelectorAll('button')].find(b => b.textContent === 'A')!.click()); await flush();
    expect(harnessApi.cockpitAct).toHaveBeenCalledWith('x1', 'q1', 3, 'choose', 0);
    // The Supervisor's pane has the whole cockpit, not a board
    await act(async () => (host.querySelector('.hs-supervisor-open') as HTMLButtonElement).click()); await flush();
    expect(host.querySelector('.ck-board')).toBeNull();
    expect(host.querySelector('.ck-panel')).not.toBeNull();
  });

  it('resumes an earlier session from inside its folder', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([]);
    const now = Date.now();
    vi.mocked(harnessApi.resumable).mockResolvedValue([
      { agent: 'codex', id: 'aaaaaaaa-1111-4111-8111-111111111111', cwd: '/work/api', modified: now - 1000 },
      { agent: 'claude', id: 'bbbbbbbb-1111-4111-8111-111111111111', cwd: '/work/api', modified: now - 2000 },
    ]);
    vi.mocked(harnessApi.spawn).mockResolvedValue(running);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]} titles={{ 'aaaaaaaa-1111-4111-8111-111111111111': 'Fix the retention job' }}/>)); await flush();
    // A folder with only history: its earlier sessions are one click away
    const toggle = host.querySelector('.hs-earlier-toggle') as HTMLButtonElement;
    expect(toggle.textContent).toContain('Earlier · 2 · last just now');
    expect(host.querySelector('.hs-resume')).toBeNull();
    await act(async () => toggle.click());
    // Newest first; the title comes from the Sessions index when it has one
    expect([...host.querySelectorAll('.hs-resume strong')].map(e => e.textContent?.trim())).toEqual(['Fix the retention job', 'Claude session']);
    await act(async () => (host.querySelector('.hs-resume') as HTMLButtonElement).click()); await flush();
    expect(harnessApi.spawn).toHaveBeenCalledWith('', '', 120, 32, 'aaaaaaaa-1111-4111-8111-111111111111');
  });

  describe('resuming a conversation that already runs (MCR-865)', () => {
    const past = { agent: 'claude', id: 'talk-1', cwd: '/work/repo', title: 'Fix the parser', modified: 5 };
    const live: Hosted = { ...running, id: 'live-1', title: 'Live one', harness: { name: '', profile: 'claude', state: 'idle', since: 1, precise: true, agentSession: 'talk-1', lastMessage: null, attention: null } };
    let controller: LiveControllerContext | undefined;
    beforeEach(() => { pluginRegistry.register(createPlugin({ id: 'mcr-865-dialog', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } })); });
    afterEach(() => { pluginRegistry.unregister('mcr-865-dialog'); });
    let emitted: ReturnType<typeof vi.spyOn>;
    const names = () => emitted.mock.calls.map((c: unknown[]) => c[0]);
    /** From the list of earlier sessions in the folder, or from the New agent dialog */
    const ways = [
      ['the list of earlier sessions', async () => {
        await act(async () => host.querySelector<HTMLButtonElement>('.hs-earlier-toggle')!.click());
        return host.querySelector<HTMLButtonElement>('.hs-earlier .hs-resume')!;
      }],
      ['the New agent dialog', async () => {
        await act(async () => controller!.sidebarState!.openNewAgentInDir('/work/repo')); await flush();
        await act(async () => [...document.querySelectorAll<HTMLButtonElement>('.hs-session-pick')].find(b => b.textContent?.includes('Fix the parser'))!.click());
        expect(document.querySelector('[role="dialog"]')).not.toBeNull();
        return [...document.querySelectorAll('button')].find(b => b.textContent?.trim().startsWith('Resume Claude'))!;
      }],
    ] as const;
    /** Shown with nothing of the conversation running; `before` is what happens between that and the click */
    const resume = async (way: () => Promise<HTMLButtonElement>, before: () => void) => {
      vi.mocked(harnessApi.resumable).mockResolvedValue([past]);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={['/work/repo']}/>)); await flush();
      const go = await way();
      before();
      emitted = vi.spyOn(pluginRegistry, 'emitEvent');
      await act(async () => go.click()); await flush(); await flush();
    };
    const opened = () => {
      expect(host.querySelector('[data-terminal="live-1"]')).not.toBeNull();
      expect(document.querySelector('[role="dialog"]')).toBeNull();
      expect(host.querySelector('[role="alert"]')).toBeNull();
      expect(names()).toContain('session:selected');
      expect(names()).not.toContain('session:started');
    };

    it.each(ways)('opens the running session from %s, started after the last read, with no check of its agent', async (_, way) => {
      vi.mocked(harnessApi.spawn).mockRejectedValue('refused');
      await resume(way, () => {
        vi.mocked(harnessApi.list).mockResolvedValue([ended, running, live]);
        vi.mocked(harnessApi.agentReady).mockClear().mockResolvedValue({ ready: false, check: { checked: 'done', shell: 'zsh', posix: true, agents: [] } });
      });
      opened();
      expect(harnessApi.spawn).not.toHaveBeenCalled();
      expect(harnessApi.agentReady).not.toHaveBeenCalled();
    });

    it.each(ways)('opens it from %s when it started between the check and the refusal', async (_, way) => {
      vi.mocked(harnessApi.spawn).mockImplementation(async () => { vi.mocked(harnessApi.list).mockResolvedValue([ended, running, live]); throw 'refused'; });
      await resume(way, () => {});
      expect(harnessApi.spawn).toHaveBeenCalledTimes(1);
      opened();
    });

    it.each(ways)('shows any other refusal from %s, and an ended session of it is not opened', async (_, way) => {
      vi.mocked(harnessApi.spawn).mockRejectedValue('A Unit conversation cannot resume outside its run');
      await resume(way, () => { vi.mocked(harnessApi.list).mockResolvedValue([running, { ...live, exit: { code: 0, signal: null, at: 3 } }]); });
      expect(harnessApi.spawn).toHaveBeenCalledWith('', '', 120, 32, 'talk-1');
      expect(document.body.textContent).toContain('A Unit conversation cannot resume outside its run');
      expect(host.querySelector('[data-terminal="live-1"]')).toBeNull();
      expect(names()).not.toContain('session:started');
    });

    it.each(ways)('resumes an ended one from %s after the check of its agent, and says it started', async (_, way) => {
      const fresh: Hosted = { ...live, id: 'fresh-1' };
      vi.mocked(harnessApi.spawn).mockImplementation(async () => { vi.mocked(harnessApi.list).mockResolvedValue([running, fresh]); return fresh; });
      await resume(way, () => { vi.mocked(harnessApi.agentReady).mockClear(); });
      expect(harnessApi.agentReady).toHaveBeenCalledWith('claude', '/work/repo');
      expect(harnessApi.spawn).toHaveBeenCalledWith('', '', 120, 32, 'talk-1');
      expect(host.querySelector('[data-terminal="fresh-1"]')).not.toBeNull();
      expect(names()).toContain('session:started');
    });
  });

  it('opens the search for a folder and shows why a start was refused', async () => {
    const onSearch = vi.fn();
    vi.mocked(harnessApi.spawn).mockRejectedValue('Start sessions in a folder you opened');
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]} onSearch={onSearch}/>)); await flush();
    await act(async () => button('Search the history of /work/repo').click());
    expect(onSearch).toHaveBeenCalledWith('/work/repo');
    await act(async () => button('Start a session in /work/repo').click());
    await act(async () => (host.querySelector('[role="menuitem"]') as HTMLButtonElement).click()); await flush();
    expect(host.querySelector('[role="alert"]')?.textContent).toContain('Start sessions in a folder you opened');
  });

  it('welcomes a fresh install: the question first, then a folder and a first session (MCR-251 S2)', async () => {
    const status = await harnessApi.status();
    vi.mocked(harnessApi.status).mockRejectedValueOnce(new Error('Background processes are not allowed'));
    vi.mocked(harnessApi.background).mockResolvedValue({ consent: 'new', units: [], sessions: 0 });
    vi.mocked(harnessApi.allowBackground).mockResolvedValue(true);
    vi.mocked(harnessApi.askNotifications).mockResolvedValue();
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ checked: 'done', shell: 'zsh', posix: true, agents: [{ id: 'claude', path: '/bin/claude', function: false, version: '2.1.326' }, { id: 'codex', path: null, function: false, version: null }] });
    vi.mocked(harnessApi.list).mockResolvedValue([]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const card = () => host.querySelector('[aria-label="Welcome"]') as HTMLElement | null;
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toMatch(/^On this (Mac|computer): ✓ Claude Code 2\.1\.326 · ✗ Codex not found · ✗ Qwen Code not found · ✗ Antigravity not found · ✗ OpenCode not found$/);
    expect(harnessApi.list).not.toHaveBeenCalled();
    expect(host.querySelector('[role="alert"]')).toBeNull();
    // The Supervisor's line waits for the service: there is no status yet
    expect(host.querySelector('.hs-supervisor-note')).toBeNull();
    vi.mocked(harnessApi.status).mockResolvedValue(status);
    await act(async () => byText('Allow and continue…').click()); await flush();
    expect(harnessApi.allowBackground).toHaveBeenCalled();
    // Step 2 in place of the empty list's line
    expect(card()!.querySelector('strong')!.textContent).toBe('Start your first session');
    expect(host.querySelector('.hs-empty')).toBeNull();
    expect(host.querySelector('.hs-supervisor-note')!.textContent).toBe("Claude asks whether you trust Agent MCR's own folder. It holds nothing of yours.");
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    vi.mocked(harnessApi.spawn).mockResolvedValue({ ...running, cwd: '/Users/me/work/app' });
    await act(async () => byText('Choose folder…').click()); await flush();
    // The folder joins the list as with Add project
    expect(host.querySelector('[aria-label="Folder /Users/me/work/app"]')).not.toBeNull();
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...running, cwd: '/Users/me/work/app' }]);
    await act(async () => byText('Start Claude Code').click()); await flush();
    expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/Users/me/work/app', 120, 32);
    expect(card()).toBeNull();
    expect(useStore.getState().liveList.welcome).toBe('done');
  });

  // The earlier sessions (MCR-251 S4): a failed read asks the grant itself, never the refusal's wording
  const offerRow = () => host.querySelector('[aria-label="Earlier sessions"]');
  const alert = () => host.querySelector('[role="alert"]');
  const refuse = () => { vi.mocked(harnessApi.resumable).mockRejectedValue('Some refusal in any words'); vi.mocked(sessionApi.access).mockResolvedValue(false); };
  const failWithGrant = (why: string) => { vi.mocked(harnessApi.resumable).mockRejectedValue(why); vi.mocked(sessionApi.access).mockResolvedValue(true); };
  const focus = async () => { await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush(); };

  it('offers earlier sessions when the grant is off, whatever the refusal says, and says any other failure', async () => {
    refuse();
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    // This install answered the background question before: the first session is behind it
    expect(offerRow()).not.toBeNull();
    expect(alert()).toBeNull();
    // The grant is on, so a failure is the line, never the row too
    failWithGrant('Turn on the Sessions workspace to resume earlier sessions');
    await focus();
    expect(offerRow()).toBeNull();
    expect(alert()!.textContent).toBe('Earlier sessions could not be read: Turn on the Sessions workspace to resume earlier sessions');
    // A grant that cannot be asked counts as on: the failure is said
    vi.mocked(harnessApi.resumable).mockRejectedValue('The harness service did not answer');
    vi.mocked(sessionApi.access).mockRejectedValue('no answer');
    await focus();
    expect(offerRow()).toBeNull();
    expect(alert()!.textContent).toBe('Earlier sessions could not be read: The harness service did not answer');
    // A read that works again clears both
    vi.mocked(harnessApi.resumable).mockResolvedValue([]);
    await focus();
    expect(offerRow()).toBeNull();
    expect(alert()).toBeNull();
  });

  it('a revoke hides the earlier sessions at once', async () => {
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'old-1', cwd: '/work/repo', modified: 5, title: 'First try' }]);
    await act(async () => root.render(<LiveWorkspace active sessionAccess recentDirectories={[]}/>)); await flush();
    expect(host.textContent).toContain('Earlier · 1');
    // Revoked in Settings → Session access: the read on that change is refused, and the list goes with it
    refuse();
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.textContent).not.toContain('Earlier · 1');
    expect(host.textContent).not.toContain('First try');
    // This window saw the grant on: no row either
    expect(offerRow()).toBeNull();
    expect(alert()).toBeNull();
  });

  it('never offers earlier sessions where the grant is on', async () => {
    refuse();
    await act(async () => root.render(<LiveWorkspace active sessionAccess recentDirectories={[]}/>)); await flush();
    expect(offerRow()).toBeNull();
    expect(useStore.getState().liveList.earlierOffer).toBe('granted');
  });

  it('reads the earlier sessions again, once, when the grant is given, here or in the Journal', async () => {
    refuse();
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const reads = vi.mocked(harnessApi.resumable).mock.calls.length;
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'old-1', cwd: '/work/repo', modified: 5, title: 'First try' }]);
    vi.mocked(sessionApi.access).mockResolvedValue(true);
    await act(async () => root.render(<LiveWorkspace active sessionAccess recentDirectories={[]}/>)); await flush();
    expect(vi.mocked(harnessApi.resumable).mock.calls.length).toBe(reads + 1);
    expect(offerRow()).toBeNull();
    expect(host.textContent).toContain('Earlier · 1');
  });

  it('tries a failed read once more a little later', async () => {
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      const tick = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
      failWithGrant('The harness service did not answer');
      await act(async () => { window.dispatchEvent(new Event('focus')); }); await tick(0);
      expect(alert()!.textContent).toBe('Earlier sessions could not be read: The harness service did not answer');
      const reads = vi.mocked(harnessApi.resumable).mock.calls.length;
      // Still failing at the retry: the line stays, and there is no third try
      await tick(EARLIER_RETRY_MS);
      expect(vi.mocked(harnessApi.resumable).mock.calls.length).toBe(reads + 1);
      await tick(EARLIER_RETRY_MS * 3);
      expect(vi.mocked(harnessApi.resumable).mock.calls.length).toBe(reads + 1);
      expect(alert()).not.toBeNull();
      // A new failure gets its own retry, which works and clears the line
      await act(async () => { window.dispatchEvent(new Event('focus')); }); await tick(0);
      vi.mocked(harnessApi.resumable).mockResolvedValue([]);
      await tick(EARLIER_RETRY_MS);
      expect(alert()).toBeNull();
    } finally { vi.useRealTimers(); }
  });

  it('reads the earlier sessions again when the list comes back after a failure', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      // The service restarts: the list's poll and the earlier sessions both fail
      const listSince = vi.mocked(harnessApi.listSince).getMockImplementation()!;
      vi.mocked(harnessApi.listSince).mockRejectedValue('The harness service did not answer');
      failWithGrant('The harness service did not answer');
      await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
      await act(async () => { vi.advanceTimersByTime(2000); }); await flush();
      expect([...host.querySelectorAll('[role="alert"]')].map(a => a.textContent)).toContain('Earlier sessions could not be read: The harness service did not answer');
      // It is back: the next poll works, and the earlier sessions are read again at once
      vi.mocked(harnessApi.listSince).mockImplementation(listSince);
      vi.mocked(harnessApi.resumable).mockResolvedValue([]);
      const reads = vi.mocked(harnessApi.resumable).mock.calls.length;
      await act(async () => { vi.advanceTimersByTime(2000); }); await flush();
      expect(vi.mocked(harnessApi.resumable).mock.calls.length).toBeGreaterThan(reads);
      expect([...host.querySelectorAll('[role="alert"]')].map(a => a.textContent)).toEqual([]);
    } finally { vi.useRealTimers(); }
  });

  it('starts no second read of the earlier sessions beside one without an answer, and reads once more after it', async () => {
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const resumable = vi.mocked(harnessApi.resumable);
    const before = resumable.mock.calls.length;
    let answer!: () => void;
    resumable.mockImplementation(() => new Promise(resolve => { answer = () => resolve([]); }));
    for (let i = 0; i < 5; i++) await focus();
    expect(resumable.mock.calls.length).toBe(before + 1);
    resumable.mockResolvedValue([{ agent: 'claude', id: 'old-1', cwd: '/work/repo', modified: 5, title: 'First try' }]);
    await act(async () => answer()); await flush();
    expect(resumable.mock.calls.length).toBe(before + 2);
    expect(host.textContent).toContain('Earlier · 1');
    // A revoke waits for no read: it is refused, and the list goes, while one still has no answer
    resumable.mockImplementation(() => new Promise(() => {}));
    await focus();
    refuse();
    await act(async () => root.render(<LiveWorkspace active sessionAccess recentDirectories={[]}/>)); await flush();
    expect(host.textContent).not.toContain('Earlier · 1');
  });

  it('refreshes Earlier on the existing list tick when a background folder answer arrives', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      const earlier = { agent: 'claude', id: 'old', cwd: '/side', modified: 5 };
      vi.mocked(harnessApi.resumable).mockResolvedValue([{ ...earlier, folderPending: true }]);
      vi.mocked(harnessApi.list).mockResolvedValue([]);
      await act(async () => root.render(<LiveWorkspace active sessionAccess recentDirectories={[]}/>)); await flush();
      expect(folders()).toHaveLength(0);
      expect(host.textContent).toContain('Checking session folders…');
      expect(host.textContent).not.toContain('No sessions.');
      vi.mocked(harnessApi.resumable).mockResolvedValue([{ ...earlier, folderUnknown: true, title: 'Broken checkout' }]);
      vi.mocked(harnessApi.listSince).mockResolvedValueOnce({ stamp: '[]', sessions: null, earlierRevision: 1 });
      await act(async () => { vi.advanceTimersByTime(2000); }); await flush();
      expect(folders()[0].getAttribute('aria-label')).toBe('Folder /side');
      await act(async () => folders()[0].querySelector<HTMLButtonElement>('.hs-earlier-toggle')!.click());
      expect(folders()[0].textContent).toContain('Broken checkout');
      expect(host.textContent).not.toContain('Checking session folders…');
      vi.mocked(harnessApi.resumable).mockResolvedValue([{ ...earlier, liveTree: { path: '/side', repo: '/repo', branch: 'fix' } }]);
      vi.mocked(harnessApi.listSince).mockResolvedValueOnce({ stamp: '[]', sessions: null, earlierRevision: 2 });
      await act(async () => { vi.advanceTimersByTime(2000); }); await flush();
      expect(folders()[0].getAttribute('aria-label')).toBe('Folder /repo');
    } finally { vi.useRealTimers(); }
  });

  it('keeps a failed lookup visible in its own folder, including below another section', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    const old = { agent: 'claude', modified: 5, folderUnknown: true };
    vi.mocked(harnessApi.resumable).mockResolvedValue([
      { ...old, id: 'existing', cwd: running.cwd },
      { ...old, id: 'nested', cwd: running.cwd + '/side' },
      { ...old, id: 'saved', cwd: '/side', liveTree: { path: '/side', repo: running.cwd, branch: 'fix' } },
    ]);
    await act(async () => root.render(<LiveWorkspace active sessionAccess recentDirectories={[]}/>)); await flush();
    expect(folders().map(f => f.getAttribute('aria-label'))).toEqual(['Folder /work/repo', 'Folder /work/repo/side']);
    expect(folders()[0].textContent).toContain('Earlier · 2');
    expect(folders()[1].textContent).toContain('Earlier · 1');
  });

  it('keeps known history in place through unread answers and never lists a new temporary folder', async () => {
    const linked = { agent: 'claude', id: 'linked', cwd: '/side', modified: 5 };
    const gone = { agent: 'claude', id: 'gone', cwd: '/wt/gone', modified: 4 };
    const plain = { agent: 'claude', id: 'plain', cwd: '/plain', modified: 3 };
    vi.mocked(harnessApi.list).mockResolvedValue([]);
    vi.mocked(harnessApi.resumable).mockResolvedValue([
      { ...linked, liveTree: { path: linked.cwd, repo: '/repo', branch: 'fix' } }, { ...gone, gone: true }, plain,
    ]);
    await act(async () => root.render(<LiveWorkspace active sessionAccess recentDirectories={[]}/>)); await flush();
    const paths = () => folders().map(f => f.getAttribute('aria-label'));
    expect(paths()).toEqual(['Folder /plain', 'Folder /repo']);
    vi.mocked(harnessApi.resumable).mockResolvedValue([linked, gone, plain, { ...gone, id: 'other', cwd: '/wt/other' }]
      .map(row => ({ ...row, folderPending: true })));
    for (let i = 0; i < 2; i++) {
      await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
      expect(paths()).toEqual(['Folder /plain', 'Folder /repo']);
    }
  });

  it('starts no second poll of the list while one has no answer', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      const listSince = vi.mocked(harnessApi.listSince);
      const usual = listSince.getMockImplementation()!;
      let fail!: (why: string) => void;
      listSince.mockImplementation(() => new Promise((_, reject) => { fail = reject; }));
      const before = listSince.mock.calls.length;
      for (let i = 0; i < 5; i++) { await act(async () => { vi.advanceTimersByTime(2000); }); await flush(); }
      expect(listSince.mock.calls.length).toBe(before + 1);
      // It came late: said, and the next tick asks again
      listSince.mockImplementation(usual);
      await act(async () => fail('Harness service: no answer in time')); await flush();
      expect(host.querySelector('.hs-list-body .hs-error')?.textContent).toBe('Harness service: no answer in time');
      await act(async () => { vi.advanceTimersByTime(2000); }); await flush();
      expect(listSince.mock.calls.length).toBe(before + 2);
      expect(host.querySelector('.hs-list-body .hs-error')).toBeNull();
    } finally { vi.useRealTimers(); }
  });

  it('keeps the stopped gate after the person stopped everything', async () => {
    vi.mocked(harnessApi.status).mockRejectedValueOnce(new Error('Background processes are not allowed'));
    vi.mocked(harnessApi.background).mockResolvedValue({ consent: 'stopped', units: [], sessions: 0 });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.querySelector('[aria-label="Background processes"]')!.textContent).toContain('Sessions and background processes are stopped');
    expect(host.querySelector('[aria-label="Welcome"]')).toBeNull();
    expect(harnessApi.agentCheck).not.toHaveBeenCalled();
  });

  it('drops the Supervisor\'s line once a Supervisor ran here', async () => {
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.querySelector('.hs-supervisor-note')).not.toBeNull();
    vi.mocked(harnessApi.list).mockResolvedValue([running, { ...running, id: 'sup1', meta: { ...running.meta, role: 'supervisor' } }]);
    await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
    expect(useStore.getState().liveList.supervisorStarted).toBe(true);
    expect(host.querySelector('.hs-supervisor-note')).toBeNull();
  });

  it('offers team memory only once the background runs (MCR-196), and on a fresh install not at all (MCR-251)', async () => {
    const status = await harnessApi.status();
    vi.mocked(memoryApi.status).mockResolvedValue({ state: 'disconnected', endpoint: 'https://mcp.memory.teob.cc/mcp', since: 0, defaultMemory: 'mcr-agents', suggestedName: 'me' });
    vi.mocked(harnessApi.status).mockRejectedValueOnce(new Error('Background processes are not allowed'));
    vi.mocked(harnessApi.background).mockResolvedValue({ consent: 'new', units: [], sessions: 0 });
    vi.mocked(harnessApi.allowBackground).mockResolvedValue(true);
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ checked: 'timeout', shell: 'zsh', posix: true, agents: [] });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(host.querySelector('[aria-label="Welcome"]')).not.toBeNull();
    expect(host.querySelector('[aria-label="Memory"]')).toBeNull();
    vi.mocked(harnessApi.status).mockResolvedValue(status);
    await act(async () => byText('Allow and continue…').click()); await flush();
    expect(host.querySelector('[aria-label="Welcome"]')).toBeNull();
    // Memory is a preview: a fresh install is offered no sign-in
    expect(host.querySelector('[aria-label="Memory"]')).toBeNull();
    // A sign-in that lapsed is still said, right after the gate's place, above the folders
    vi.mocked(memoryApi.status).mockResolvedValue({ state: 'signed_out', endpoint: 'https://mcp.memory.teob.cc/mcp', since: 0, defaultMemory: 'mcr-agents', suggestedName: 'me' });
    await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
    const card = host.querySelector('[aria-label="Memory"]') as HTMLElement;
    expect(card.textContent).toContain('Sign in to memory again');
    expect(card.compareDocumentPosition(host.querySelector('.hs-dirs')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
});

describe('the pane beside the terminal (MCR-176)', () => {
  beforeEach(() => { for (const key of ['hs-side', 'hs-stats', 'hs-changes-tab', 'hs-usage']) localStorage.removeItem(key); sidePanes.length = 0; });
  const toggle = (label: string) => [...host.querySelectorAll('.hs-pane-title .hs-pane-tools button')].find(b => b.textContent?.includes(label)) as HTMLButtonElement;

  it('opens Changes for the session the pane shows, one side pane at a time, and keeps the choice', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>));
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click());
    expect(host.querySelector('[data-changes]')).toBeNull();
    await act(async () => toggle('Changes').click());
    expect(host.querySelector('[data-changes]')?.getAttribute('data-changes')).toBe('r1');
    expect(sidePanes.every(p => p === 'changes:r1:true')).toBe(true);
    expect(toggle('Changes').getAttribute('aria-pressed')).toBe('true');
    expect(localStorage.getItem('hs-side')).toBe('changes');
    // Profile takes its place: never both
    await act(async () => toggle('Profile').click());
    expect(host.querySelector('[data-changes]')).toBeNull();
    expect(host.querySelector('[aria-label="Session profile"] [data-usage]')?.getAttribute('data-usage')).toBe('r1');
    expect(localStorage.getItem('hs-side')).toBe('profile');
    await act(async () => toggle('Profile').click());
    expect(host.querySelector('[aria-label="Session profile"], [data-changes]')).toBeNull();
    expect(localStorage.getItem('hs-side')).toBe('');
  });

  it('offers the Timeline only while its flag is on, also to who had it open (MCR-727)', async () => {
    const flag = (on: boolean) => useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'track', channel: 'alpha', label: '', summary: '', on, inUse: false, own: null }] } });
    localStorage.setItem('hs-side', 'timeline');
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running]);
    await act(async () => { flag(false); root.render(<LiveWorkspace active recentDirectories={[]}/>); });
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click());
    expect(toggle('Timeline')).toBeUndefined();
    expect(host.querySelector('[data-timeline]')).toBeNull();
    await act(async () => flag(true));
    expect(host.querySelector('[data-timeline]')?.getAttribute('data-timeline')).toBe('r1');
    await act(async () => toggle('Changes').click());
    expect(host.querySelector('[data-timeline]')).toBeNull();
    await act(async () => toggle('Timeline').click());
    expect(host.querySelector('[data-changes]')).toBeNull();
    expect(host.querySelector('[data-timeline]')).not.toBeNull();
  });

  it('opens Memory (the documents pane) beside Changes, not under it, for the folder of the session the pane shows', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>));
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click());
    const tools = [...host.querySelectorAll('.hs-pane-title .hs-pane-tools button')].map(b => b.textContent);
    expect(tools.indexOf('Memory')).toBe(tools.indexOf('Changes') + 1);
    await act(async () => toggle('Memory').click());
    expect(host.querySelector('[data-documents]')?.getAttribute('data-documents')).toBe(running.cwd);
    expect(host.querySelector('[data-changes]')).toBeNull();
    expect(toggle('Memory').getAttribute('aria-pressed')).toBe('true');
    expect(localStorage.getItem('hs-side')).toBe('documents');
    // Changes takes its place: one side pane at a time
    await act(async () => toggle('Changes').click());
    expect(host.querySelector('[data-documents]')).toBeNull();
    expect(host.querySelector('[data-changes]')).not.toBeNull();
  });

  it('opens Memory for a viewer who had the Documents tab of the older Changes pane open', async () => {
    localStorage.setItem('hs-side', 'changes');
    localStorage.setItem('hs-changes-tab', 'documents');
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>));
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click());
    expect(toggle('Memory').getAttribute('aria-pressed')).toBe('true');
    expect(toggle('Changes').getAttribute('aria-pressed')).toBe('false');
  });

  it('reads the older usage key', async () => {
    localStorage.setItem('hs-stats', '1');
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>));
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click());
    expect(toggle('Profile').getAttribute('aria-pressed')).toBe('true');
    expect(toggle('Changes').getAttribute('aria-pressed')).toBe('false');
    // Moved once: the old key is gone (review P2)
    expect(localStorage.getItem('hs-stats')).toBeNull();
    expect(localStorage.getItem('hs-side')).toBe('profile');
  });

  it('opens Profile with the usage for a viewer who had the Usage pane open or had folded it, and takes the kept fold away (MCR-495, MCR-557)', async () => {
    localStorage.setItem('hs-side', 'usage');
    localStorage.setItem('hs-usage', '0');
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>));
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click());
    expect(toggle('Profile').getAttribute('aria-pressed')).toBe('true');
    expect(host.querySelector('[data-usage]')?.getAttribute('data-usage')).toBe('r1');
    // The old value was moved when it was read (review P2)
    expect(localStorage.getItem('hs-side')).toBe('profile');
    expect(localStorage.getItem('hs-usage')).toBeNull();
  });
});

describe('panes on the workbench layout', () => {
  const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
  const shown = () => [...host.querySelectorAll('.hs-layout-root [data-terminal]')].map(t => t.getAttribute('data-terminal'));
  /** The ⋯ of a session's or an empty pane (by its place among them), or of the list. */
  const paneMenu = (index: number) => host.querySelectorAll<HTMLButtonElement>('.hs-layout-root .hs-pane-title button[aria-label$="pane menu"]')[index];
  const listMenu = () => host.querySelector<HTMLButtonElement>('.hs-list button[aria-label$="pane menu"]')!;
  const choose = async (label: string) => {
    await act(async () => [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent === label)!.click()); await flush();
  };
  const types = () => leaves(useSessionsLayout.getState().layouts.live).map(l => l.pane?.type);

  it('keeps terminals mounted while panes are split and closed; a hidden one goes to the keep (MCR-139)', async () => {
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => row('Shell').click()); await flush();
    await act(async () => button('Two columns').click()); await flush();
    expect(shown()).toEqual(['s1', 'r1']);
    const before = mounts.length;

    // Split the first pane from its menu: an empty pane below it, both terminals where they were
    await act(async () => paneMenu(0).click());
    await choose('Split Down');
    expect(host.querySelector('.hs-pane-title--empty')).not.toBeNull();
    expect(shown()).toEqual(['s1', 'r1']);
    // Close the empty pane from its menu, then one pane and two columns again
    await act(async () => host.querySelector<HTMLButtonElement>('.hs-pane-title--empty button[aria-label$="pane menu"]')!.click());
    await choose('Close Pane');
    expect(host.querySelector('.hs-pane-title--empty')).toBeNull();
    expect(mounts.length).toBe(before);
    await act(async () => button('Single pane').click()); await flush();
    expect(shown()).toHaveLength(1);
    // No terminal is kept mounted hidden: the other one detached and went to the keep
    expect(host.querySelectorAll('[data-terminal]')).toHaveLength(1);
    await act(async () => button('Two columns').click()); await flush();
    expect(shown()).toHaveLength(2);
    // Shown again, it is mounted again (and takes from the keep only what it missed)
    expect(mounts.length).toBe(before + 1);
  });

  it('presses a side pane\'s button only in the pane that shows it, and a press in the other pane moves it there (MCR-495 review P3)', async () => {
    localStorage.removeItem('hs-side');
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => row('Shell').click()); await flush();
    await act(async () => button('Two columns').click()); await flush();
    expect(shown()).toEqual(['s1', 'r1']);
    const titles = () => [...host.querySelectorAll<HTMLElement>('.hs-pane-title:not(.hs-pane-title--empty)')];
    const tool = (pane: number, name: string) => [...titles()[pane].querySelectorAll<HTMLButtonElement>('.hs-pane-tools button')].find(b => b.textContent === name)!;
    const pressed = (name: string) => titles().map((_, i) => tool(i, name).getAttribute('aria-pressed'));
    // A press as the mouse makes it: pointerdown (on which the layout focuses that pane), mousedown, then the click.
    // A browser lets React render between the leaf's focus listener and the pane's content (a portal inside the leaf):
    // a capture listener after the layout's own does that render here, as happy-dom runs no task between listeners
    for (const leaf of host.querySelectorAll('.wb-leaf')) leaf.addEventListener('pointerdown', () => flushSync(() => {}), true);
    const press = async (pane: number, name: string) => {
      await act(async () => { tool(pane, name).dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); });
      await act(async () => { tool(pane, name).dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); });
      await act(async () => { tool(pane, name).dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 })); });
      await flush();
    };
    const profileBeside = () => titles().map(t => !!t.closest('.hs-pane')?.querySelector('[aria-label="Session profile"]'));
    await press(0, 'Profile');
    expect(pressed('Profile')).toEqual(['true', 'false']);
    expect(profileBeside()).toEqual([true, false]);
    // The other pane's button opens it there: it does not close it
    await press(1, 'Profile');
    expect(pressed('Profile')).toEqual(['false', 'true']);
    expect(profileBeside()).toEqual([false, true]);
    expect(localStorage.getItem('hs-side')).toBe('profile');
    // Changes and Memory go the same way; a press on the pressed one closes it
    await press(0, 'Changes');
    expect(pressed('Changes')).toEqual(['true', 'false']);
    expect(pressed('Profile')).toEqual(['false', 'false']);
    await press(1, 'Changes');
    expect(pressed('Changes')).toEqual(['false', 'true']);
    await press(1, 'Changes');
    expect(pressed('Changes')).toEqual(['false', 'false']);
    expect(localStorage.getItem('hs-side')).toBe('');
  });

  describe('the Terminal and Conversation switch in a title (MCR-530)', () => {
    const chat = (id: string, title: string, started: number): Hosted => {
      const h = { ...running, id, title, started };
      return { ...h, harness: { ...withReport(h, 'done', '').harness!, agentSession: `c-${id}`, attention: null } };
    };
    const titles = () => [...host.querySelectorAll<HTMLElement>('.hs-pane-title:not(.hs-pane-title--empty)')];
    const SWITCH = '[aria-label="Session view"]';
    const view = (within: Element, name: string) => within.querySelector<HTMLButtonElement>(`${SWITCH} button[aria-label="${name}"]`)!;
    const open = async (...sessions: Hosted[]) => {
      vi.mocked(harnessApi.list).mockResolvedValue(sessions);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]} sessionAccess/>)); await flush();
      for (const h of sessions) { await act(async () => row(h.title).click()); await flush(); }
    };
    let readable = true;
    beforeEach(() => {
      readable = true;
      offerConversation(true);
      mockIPC((command, args) => {
        if (command !== 'live_conversation' || !readable) throw new Error(command);
        const { sessionId, provider, id } = args as Record<string, string>;
        return { sessionId, provider, id, revision: 'r', reset: true, hasOlder: false, hasNewer: false, events: [{ seq: 1, at: '', kind: 'assistant', text: `Said in ${id}`, tool: null, truncated: false, fact: null }] };
      });
    });
    afterEach(() => clearMocks());

    it('is each pane\'s own with two panes: a click acts on the session of its title', async () => {
      await open(chat('r1', 'First chat', 2), chat('r2', 'Second chat', 3));
      await act(async () => button('Two columns').click()); await flush();
      expect(titles()).toHaveLength(2);
      expect(titles().map(t => t.querySelectorAll(SWITCH).length)).toEqual([1, 1]);
      expect(host.querySelectorAll(SWITCH)).toHaveLength(2);
      const reading = () => titles().map(t => view(t, 'Conversation').getAttribute('aria-pressed'));
      const feeds = () => titles().map(t => t.closest('.hs-pane')!.querySelector('.hs-feed')?.textContent ?? '');
      const ids = shown();
      await act(async () => view(titles()[1], 'Conversation').click()); await flush();
      expect(reading()).toEqual(['false', 'true']);
      expect(feeds()[0]).toBe('');
      expect(feeds()[1]).toContain(`Said in c-${ids[1]}`);
      await act(async () => view(titles()[0], 'Conversation').click()); await flush();
      expect(reading()).toEqual(['true', 'true']);
      expect(feeds()[0]).toContain(`Said in c-${ids[0]}`);
      await act(async () => view(titles()[1], 'Terminal').click()); await flush();
      expect(reading()).toEqual(['true', 'false']);
    });

    it('is a row above the terminal under a plugin\'s own title, and moves to the title without mounting the terminal again', async () => {
      const own = createPlugin({ id: 'mcr-530-own', name: 'Own title', setup(api) { api.overrideComponent('live:session-header', () => <header data-own-title/>); } });
      const wraps = createPlugin({ id: 'mcr-530-wraps', name: 'Wrapped title', setup(api) { api.overrideComponent('live:session-header', ({ defaultRender }) => <div data-wrapped-title>{defaultRender()}</div>); } });
      try {
        pluginRegistry.register(own);
        await open(chat('r1', 'First chat', 2));
        expect(host.querySelector('[data-own-title]')).not.toBeNull();
        expect(host.querySelectorAll(SWITCH)).toHaveLength(1);
        expect(host.querySelector(`.hs-live-session > ${SWITCH}`)).not.toBeNull();
        const terminal = host.querySelector('[data-terminal="r1"]');
        const before = [mounts.length, unmounts.length];
        // The place appears: Agent MCR's own title, then one a plugin draws around it
        for (const title of ['.hs-pane > .hs-pane-title', '[data-wrapped-title] > .hs-pane-title']) {
          await act(async () => { pluginRegistry.unregister('mcr-530-own'); if (title.startsWith('[')) pluginRegistry.register(wraps); }); await flush();
          expect(host.querySelectorAll(SWITCH)).toHaveLength(1);
          expect(host.querySelector(`${title} ${SWITCH}`)).not.toBeNull();
          expect(host.querySelector('[data-terminal="r1"]')).toBe(terminal);
          expect([mounts.length, unmounts.length]).toEqual(before);
        }
        // And goes again
        await act(async () => { pluginRegistry.unregister('mcr-530-wraps'); pluginRegistry.register(own); }); await flush();
        expect(host.querySelector(`.hs-live-session > ${SWITCH}`)).not.toBeNull();
        expect(host.querySelector('[data-terminal="r1"]')).toBe(terminal);
        expect([mounts.length, unmounts.length]).toEqual(before);
      } finally {
        await act(async () => { pluginRegistry.unregister('mcr-530-own'); pluginRegistry.unregister('mcr-530-wraps'); });
      }
    });

    it('says in the title that a transcript cannot be read, by an icon that has the words', async () => {
      readable = false;
      await open(chat('r1', 'First chat', 2));
      await act(async () => view(titles()[0], 'Conversation').click()); await flush();
      const status = titles()[0].querySelector<HTMLElement>(`${SWITCH} [role="status"]`)!;
      expect([status.title, status.textContent]).toEqual(['Transcript unavailable', 'Transcript unavailable']);
      expect(status.querySelector('svg')).not.toBeNull();
    });

    it('shows the side panes\' buttons as icons in a narrow title, each still named', async () => {
      let width = 900;
      vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockImplementation(() => width);
      await open(chat('r1', 'First chat', 2));
      const narrow = async (px: number) => { width = px; await act(async () => resizes.forEach(notify => notify())); return titles()[0].classList.contains('narrow'); };
      expect(titles()[0].classList.contains('narrow')).toBe(false);
      expect(await narrow(560)).toBe(true);
      expect(titles()[0].querySelector('strong')?.title).toBe('First chat');
      for (const name of ['Changes', 'Memory', 'Profile']) {
        const tool = titles()[0].querySelector<HTMLButtonElement>(`button[aria-label="${name}"]`)!;
        expect(tool.title.startsWith(`${name}: `)).toBe(true);
        expect(tool.querySelector('.hs-tool-label')?.textContent).toBe(name);
      }
      // Not laid out: it stays as it was
      expect(await narrow(0)).toBe(true);
      expect(await narrow(561)).toBe(false);
    });
  });

  it('opens the session asked about a selection beside the one asked in, only an agent\'s offering it (MCR-125 S1)', async () => {
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null, title: 'Second shell' };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => row('Fixing tests').click()); await flush();
    expect(shown()).toEqual(['r1']);
    // Not offered while its feature is off (none is read here)
    expect(button('ask in r1')).toBeNull();
    const ask = { id: 'ask-in-session' as const, channel: 'beta' as const, label: '', summary: '', inUse: false, own: null };
    act(() => useFeatures.setState({ status: { preset: 'beta', chosen: true, features: [{ ...ask, on: true }] } }));
    await flush();
    expect(button('ask in r1')).not.toBeNull();
    await act(async () => row('Second shell').click()); await flush();
    expect(button('ask in s1')).toBeNull();
    await act(async () => row('Fixing tests').click()); await flush();
    const answer: Hosted = { ...running, id: 'n1', started: 4, title: 'Answering' };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running, answer]);
    await act(async () => button('ask in r1').click()); await flush();
    // A pane of its own beside the source, which keeps its pane
    expect(shown()).toEqual(['r1', 'n1']);
    expect(types()).toEqual(['live-sessions', 'session', 'session']);
  });

  it('has the list as a pane: it splits into an empty pane, which offers the sessions no pane shows', async () => {
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null, title: 'Second shell' };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    // The one pane a session can open in asks for one from the list, and has the workbench's menu
    expect(host.querySelector('.hs-placeholder')?.textContent).toContain('Select a session');
    await act(async () => row('Fixing tests').click()); await flush();
    expect(types()).toEqual(['live-sessions', 'session']);
    await act(async () => listMenu().click());
    await choose('Split Right');
    expect(types()).toEqual(['live-sessions', 'empty', 'session']);
    // Two panes can take a session now: the empty one picks among those no pane shows
    const picks = [...host.querySelectorAll<HTMLButtonElement>('.hs-pane-pick')];
    expect(picks.map(b => b.querySelector('strong')?.textContent)).toEqual(['Second shell']);
    // No panel to offer here (none is registered): no heading for them either
    expect(host.querySelector('.hs-empty-panels')).toBeNull();
    await act(async () => picks[0].click()); await flush();
    expect(types()).toEqual(['live-sessions', 'session', 'session']);
    expect(shown()).toEqual(['s1', 'r1']);
    // The menus name sessions by their names
    await act(async () => paneMenu(0).click());
    expect([...document.querySelectorAll('[role="menuitem"]')].map(b => b.textContent)).toContain('Swap with Fixing tests');
    await act(async () => paneMenu(0).click());
  });

  it('opens a session in a pane that can take one, never in the list', async () => {
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    // The chosen pane now holds the list (swapped): the session goes to the first pane that can take it
    const { layouts } = useSessionsLayout.getState();
    const [list, pane] = leaves(layouts.live);
    useSessionsLayout.getState().focus('live', list.id);
    await act(async () => row('Fixing tests').click()); await flush();
    expect(types()).toEqual(['live-sessions', 'session']);
    expect(useSessionsLayout.getState().focused.live).toBe(pane.id);
    expect(shown()).toEqual(['r1']);
  });

  it('shows the sessions of the panes kept from the last run again, and empties the pane of one that is gone', async () => {
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => row('Shell').click()); await flush();
    await act(async () => button('Two columns').click()); await flush();
    expect(shown()).toEqual(['s1', 'r1']);
    // r1's pane is the one chosen when the app closes; when it opens again s1 has gone, r1 still runs
    await act(async () => { host.querySelector('[data-terminal="r1"]')!.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); });
    await act(async () => root.unmount());
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    root = createRoot(host);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(types()).toEqual(['live-sessions', 'empty', 'session']);
    expect(shown()).toEqual(['r1']);
    // Its session is the selected one again, without a click
    expect(host.querySelector('.hs-dir li.selected')?.textContent).toContain('Fixing tests');
  });
});

describe('a missing agent (MCR-281)', () => {
  const offers = [
    { id: 'claude-native', agent: 'claude', line: 'curl -fsSL https://claude.ai/install.sh | bash', needs: 'curl' as const, runs: true, note: '', docs: 'https://code.claude.com/docs/en/setup', ready: true },
    { id: 'claude-brew', agent: 'claude', line: 'brew install --cask claude-code', needs: 'brew' as const, runs: true, note: '', docs: 'https://code.claude.com/docs/en/setup', ready: false },
  ];
  const without: AgentCheck = { checked: 'done', shell: 'zsh', posix: true, profile: '~/.zshrc', installs: offers, agents: [{ id: 'claude', path: null, function: false, version: null }, { id: 'codex', path: null, function: false, version: null }] };
  const withClaude: AgentCheck = { ...without, agents: [{ id: 'claude', path: '/Users/me/.local/bin/claude', function: false, version: '2.1.326' }, { id: 'codex', path: null, function: false, version: null }] };
  const installer: Hosted = { ...running, id: 'i1', argv: ['/bin/zsh', '-l', '-i', '-c', offers[0].line], title: '', meta: { label: 'Terminal', profile: 'shell', install: 'claude-native' } };
  const panel = () => host.querySelector('[aria-label="Install Claude Code"]') as HTMLElement | null;
  const startHere = async () => {
    await act(async () => button('Start a session in /work/repo').click());
    await act(async () => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent === 'Claude Code') as HTMLButtonElement).click()); await flush();
  };
  const focus = async () => { await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush(); };

  it('opens the install panel in place of a doomed start, installs on the click, checks again and starts', async () => {
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await startHere();
    expect(harnessApi.agentReady).toHaveBeenCalledWith('claude', '/work/repo');
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    expect(panel()!.textContent).toContain('Claude Code is not installed');
    expect(panel()!.textContent).toContain('Agent MCR did not start Claude Code in /work/repo');
    // The exact command, shown before anything runs; the other one is to copy, and says what it needs
    expect(panel()!.querySelector('.hs-install-run')!.textContent).toBe(offers[0].line);
    expect(panel()!.textContent).toContain('brew install --cask claude-code Copy Needs Homebrew.');
    expect(harnessApi.install).not.toHaveBeenCalled();
    vi.mocked(harnessApi.install).mockResolvedValue(installer);
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, installer]);
    await act(async () => byText('Install for me').click()); await flush();
    expect(harnessApi.install).toHaveBeenCalledWith('claude-native', '/Users/me', 120, 32);
    expect(panel()?.classList.contains('hs-install-run-strip')).toBe(true);
    expect(panel()!.textContent).toContain('Installing Claude Code.');
    expect(host.querySelector('[data-terminal="i1"]')).not.toBeNull();
    // The install ends with 0: the check runs again and offers the start it was for
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(withClaude);
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, { ...installer, exit: { code: 0, signal: null, at: 9 } }]);
    vi.mocked(harnessApi.installedAgents).mockClear();
    await focus();
    expect(harnessApi.agentCheck).toHaveBeenCalledTimes(1);
    expect(panel()!.textContent).toContain('Claude Code 2.1.326 is installed.');
    // ... and the start menus ask again which agents are installed, besides the focus's own ask (MCR-406 review r1)
    expect(vi.mocked(harnessApi.installedAgents).mock.calls.length).toBeGreaterThanOrEqual(2);
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check: withClaude });
    vi.mocked(harnessApi.spawn).mockResolvedValue(running);
    await act(async () => byText('Start Claude Code here').click()); await flush();
    expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/work/repo', 120, 32);
  });

  it('says the exit code of an install that failed, and Close leaves the pane as it was', async () => {
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await startHere();
    await act(async () => byText('Close').click());
    expect(panel()).toBeNull();
    await startHere();
    vi.mocked(harnessApi.install).mockResolvedValue(installer);
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, { ...installer, exit: { code: 1, signal: null, at: 9 } }]);
    await act(async () => byText('Install for me').click()); await flush();
    expect(panel()!.textContent).toContain('The install ended with code 1. The terminal below shows why.');
    expect(harnessApi.agentCheck).not.toHaveBeenCalled();
  });

  it('starts as before when the agent is found, or when the check cannot be asked', async () => {
    vi.mocked(harnessApi.agentReady).mockRejectedValue('no answer');
    vi.mocked(harnessApi.spawn).mockResolvedValue(running);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await startHere();
    expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/work/repo', 120, 32);
    expect(panel()).toBeNull();
    // A terminal is never checked
    vi.mocked(harnessApi.agentReady).mockClear();
    await act(async () => button('Start a session in /work/repo').click());
    await act(async () => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent === 'Terminal') as HTMLButtonElement).click()); await flush();
    expect(harnessApi.agentReady).not.toHaveBeenCalled();
  });

  it('shows the panel over the focused pane, as for every agent, and adds nothing to the layout (MCR-320 review r3, 3 and 4)', async () => {
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
    vi.mocked(harnessApi.spawn).mockResolvedValue(running);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    const layout = () => useSessionsLayout.getState().layouts.live;
    const types = () => leaves(layout()).map(l => l.pane?.type);
    // The default layout, with a pane that can take a session and has the focus
    const pane = leaves(layout())[1];
    const first = JSON.stringify(layout());
    await startHere();
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    expect(host.querySelector('.hs-pane > .hs-install-over')!.contains(panel())).toBe(true);
    expect(host.querySelectorAll('.hs-install').length).toBe(1);
    expect(panel()!.querySelector('.hs-install-run')!.textContent).toBe(offers[0].line);
    expect(JSON.stringify(layout())).toBe(first);
    await act(async () => byText('Close').click()); await flush();
    expect(panel()).toBeNull();
    expect(JSON.stringify(layout())).toBe(first);
    // Only the list is left: no pane is made for a panel, the layout is the person's. (Nothing
    // shows the panel then, for any agent, as on main: MCR-344)
    await act(async () => { useSessionsLayout.getState().setLayout('live', closeLeaf(layout(), pane.id)); }); await flush();
    expect(types()).toEqual(['live-sessions']);
    await startHere();
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    expect(types()).toEqual(['live-sessions']);
  });

  it('says in the panel too why an install did not start (MCR-320 review r4, 2)', async () => {
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
    vi.mocked(harnessApi.install).mockRejectedValue('Terminal sessions are turned off in Settings → Harnesses.');
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await startHere();
    const said = () => host.querySelector('.hs-install-over [role="alert"]')?.textContent;
    expect(said()).toBeUndefined();
    await act(async () => byText('Install for me').click()); await flush();
    expect(said()).toBe('Terminal sessions are turned off in Settings → Harnesses.');
    expect((byText('Install for me') as HTMLButtonElement).disabled).toBe(false);
    // The next try takes the line away while it runs, and an install that starts takes the panel
    vi.mocked(harnessApi.install).mockResolvedValue(installer);
    vi.mocked(harnessApi.list).mockResolvedValue([installer]);
    await act(async () => byText('Install for me').click()); await flush();
    expect(host.querySelector('.hs-install-over')).toBeNull();
    expect(panel()?.classList.contains('hs-install-run-strip')).toBe(true);
    // Another stopped start's panel does not show the last one's reason
    vi.mocked(harnessApi.install).mockRejectedValue('Terminal sessions are turned off in Settings → Harnesses.');
    await startHere();
    expect(said()).toBeUndefined();
    await act(async () => byText('Install for me').click()); await flush();
    expect(said()).toBe('Terminal sessions are turned off in Settings → Harnesses.');
    await act(async () => byText('Close').click()); await flush();
    await startHere();
    expect(said()).toBeUndefined();
  });

  it('gives each stopped start its own panel, with its own answer (MCR-320 review r2, 1)', async () => {
    const pick = async (name: string) => {
      await act(async () => button('Start a session in /work/repo').click());
      await act(async () => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent === name) as HTMLButtonElement).click()); await flush();
    };
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    // Codex is missing where Claude Code is found
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: withClaude });
    await pick('Codex');
    expect(host.querySelector('[aria-label="Install Codex"] strong')!.textContent).toBe('Codex is not installed');
    // With that panel open, a start of Claude Code is stopped by another answer: the panel shows that one, not the first
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
    await pick('Claude Code');
    expect(host.querySelector('[aria-label="Install Codex"]')).toBeNull();
    expect(panel()!.querySelector('strong')!.textContent).toBe('Claude Code is not installed');
    expect(panel()!.querySelector('.hs-install-run')!.textContent).toBe(offers[0].line);
    expect(harnessApi.spawn).not.toHaveBeenCalled();
  });

  it('offers no start in the panel of a Supervisor that ended on another agent than its role names (review r13, 2)', async () => {
    const boss: Hosted = { ...running, id: 'sup1', started: 1, meta: { profile: 'codex', name: 'Supervisor', role: 'supervisor' } };
    vi.mocked(harnessApi.list).mockResolvedValue([boss]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => (host.querySelector('.hs-supervisor-open') as HTMLButtonElement).click()); await flush();
    // It ends at once; the check finds Codex, but the role names Claude (review r14, 4: Codex found, so Start would show)
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check: { ...without, agents: [{ id: 'claude', path: null, function: false, version: null }, { id: 'codex', path: '/opt/bin/codex', function: false, version: '0.80.0' }] } });
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...boss, exit: { code: 127, signal: null, at: 900 }, missingAgent: 'codex' }]);
    await focus();
    expect(host.querySelector('[aria-label="Install Codex"]')).not.toBeNull();
    expect(byText('Start Codex here')).toBeUndefined();
    expect(byText('Start anyway')).toBeUndefined();
    expect(harnessApi.supervisor).not.toHaveBeenCalled();
  });

  it('starts the Supervisor again as the Supervisor after it ended with "not found" (MCR-320 review r2, 4)', async () => {
    const boss: Hosted = { ...running, id: 'sup1', started: 1, meta: { profile: 'claude', name: 'Supervisor', role: 'supervisor' } };
    vi.mocked(harnessApi.list).mockResolvedValue([]);
    vi.mocked(harnessApi.supervisor).mockResolvedValue(boss);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    vi.mocked(harnessApi.list).mockResolvedValue([boss]);
    await act(async () => (host.querySelector('.hs-supervisor-open') as HTMLButtonElement).click()); await flush();
    expect(harnessApi.supervisor).toHaveBeenCalledTimes(1);
    // It ends at once; the agent is there now
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check: withClaude });
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...boss, exit: { code: 127, signal: null, at: 900 }, missingAgent: 'claude' }]);
    await focus();
    expect(panel()!.textContent).toContain('was found, but the session ended at once with exit 127');
    // Clicked twice while the first request is under way: one request (r3, 2)
    let started = (_: Hosted) => {};
    vi.mocked(harnessApi.supervisor).mockReturnValue(new Promise<Hosted>(resolve => { started = resolve; }));
    await act(async () => { byText('Start Claude Code here').click(); byText('Start Claude Code here').click(); }); await flush();
    await act(async () => byText('Start Claude Code here')?.click()); await flush();
    expect(harnessApi.supervisor).toHaveBeenCalledTimes(2);
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...boss, id: 'sup2' }]);
    await act(async () => started({ ...boss, id: 'sup2' })); await flush();
    expect(host.querySelector('.hs-supervisor')?.className).toContain('running');
  });

  it('Start anyway starts the session as asked, without asking again (review 17904 P2-1)', async () => {
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
    vi.mocked(harnessApi.spawn).mockResolvedValue(running);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await startHere();
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    await act(async () => byText('Start anyway').click()); await flush();
    expect(harnessApi.agentReady).toHaveBeenCalledTimes(1);
    expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/work/repo', 120, 32);
    expect(panel()).toBeNull();
  });

  it('New executor checks its agent in the folder first, and its panel starts the executor (review 17904 P3-1)', async () => {
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
    vi.mocked(harnessApi.spawn).mockResolvedValue({ ...running, id: 'x1' });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => button('Actions for Fixing tests').click());
    await act(async () => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes('New executor (Claude Code)')) as HTMLButtonElement).click()); await flush();
    expect(harnessApi.agentReady).toHaveBeenCalledWith('claude', '/work/repo');
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    expect(panel()!.textContent).toContain('Claude Code is not installed');
    await act(async () => byText('Start anyway').click()); await flush();
    expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/work/repo', 120, 32, undefined, 'r1');
    expect(harnessApi.agentReady).toHaveBeenCalledTimes(1);
  });

  it('a continue from the Journal whose agent is missing opens its panel in Live (review 17904 P3-1)', async () => {
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    expect(panel()).toBeNull();
    await act(async () => useSessionsView.getState().openMissing({ agent: 'claude', cwd: '/work/repo', resume: 'c-1', check: without })); await flush();
    expect(panel()!.textContent).toContain('Agent MCR did not start Claude Code in /work/repo');
    vi.mocked(harnessApi.spawn).mockResolvedValue(running);
    await act(async () => byText('Start anyway').click()); await flush();
    expect(harnessApi.spawn).toHaveBeenCalledWith('', '', 120, 32, 'c-1');
  });

  it('a plugin\'s start gets an error that names the missing agent, not a panel (review 17904 P3-5)', async () => {
    let controller: LiveControllerContext | undefined;
    pluginRegistry.register(createPlugin({ id: 'mcr-281-start', name: 'Start', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
    try {
      vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      let failure: unknown;
      await act(async () => { await controller!.sidebarState!.startSession('claude', '/work/repo').catch(e => { failure = e; }); }); await flush();
      expect((failure as Error).message).toBe('Claude Code is not installed: the claude command was not found. Install it, then start the session again.');
      expect(harnessApi.agentReady).toHaveBeenCalledWith('claude', '/work/repo');
      expect(harnessApi.spawn).not.toHaveBeenCalled();
      expect(panel()).toBeNull();
    } finally { pluginRegistry.unregister('mcr-281-start'); }
  });

  // MCR-406 review r4: asked when the start is sent, so neither a plugin nor a role that moved to another agent reaches
  // an older service with what it starts in `auto`
  it('sends no start the running older service does not offer, from a plugin or a role (and no role at all: r5)', async () => {
    const status = await harnessApi.status();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, legacyService: true, profiles: status.profiles.filter(p => p.id !== 'antigravity'),
      agentProfiles: [{ id: 'dev@dev', label: 'dev', adapter: 'claude', role: 'dev', usable: true } as never] });
    let controller: LiveControllerContext | undefined;
    pluginRegistry.register(createPlugin({ id: 'mcr-406-legacy', name: 'Start', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
    try {
      vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check: withClaude });
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      for (const id of ['antigravity', 'ops@ops', 'dev@dev']) {
        let failure: unknown;
        await act(async () => { await controller!.sidebarState!.startSession(id, '/work/repo').catch(e => { failure = e; }); }); await flush();
        expect((failure as Error).message, id).toContain('is not started by the running harness service');
      }
      expect(harnessApi.spawn).not.toHaveBeenCalled();
      // What it does offer, a bare agent on this build's line, still starts
      vi.mocked(harnessApi.spawn).mockResolvedValue(running);
      await act(async () => { await controller!.sidebarState!.startSession('claude', '/work/repo'); }); await flush();
      expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/work/repo', 120, 32);
    } finally { pluginRegistry.unregister('mcr-406-legacy'); }
  });

  // Review r5: the Journal knows a conversation's agent though Live's list (14 days) does not hold it
  it('a Journal retry under an older service keeps Start for an agent it offers', async () => {
    const status = await harnessApi.status();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, legacyService: true, profiles: status.profiles.filter(p => p.id !== 'antigravity') });
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => useSessionsView.getState().openMissing({ agent: 'claude', cwd: '/work/repo', resume: 'old-1', check: without })); await flush();
    vi.mocked(harnessApi.spawn).mockResolvedValue(running);
    await act(async () => byText('Start anyway').click()); await flush();
    expect(harnessApi.spawn).toHaveBeenCalledWith('', '', 120, 32, 'old-1');    // Start asks the install check for the Journal's agent, in its folder, though Live's list does not hold it (review r6, 3)
    vi.mocked(harnessApi.spawn).mockClear();
    // Check again found it; then it was removed, and the kept answer (5 minutes) ran out before Start: the
    // backend asks the shell again (review r7, 4). Within those minutes the 127 backstop catches a removal
    await act(async () => useSessionsView.getState().openMissing({ agent: 'claude', cwd: '/work/repo', resume: 'old-2', check: withClaude })); await flush();
    vi.mocked(harnessApi.agentReady).mockClear().mockResolvedValue({ ready: false, check: without });
    await act(async () => byText('Start Claude Code here').click()); await flush();
    expect(harnessApi.agentReady).toHaveBeenCalledWith('claude', '/work/repo');
    expect(harnessApi.spawn).not.toHaveBeenCalled();
  });

  it('Install for me on the welcome card keeps the card: its terminal is not a first session (review 17904 P2-2)', async () => {
    const status = await harnessApi.status();
    vi.mocked(harnessApi.status).mockRejectedValueOnce(new Error('Background processes are not allowed'));
    vi.mocked(harnessApi.background).mockResolvedValue({ consent: 'new', units: [], sessions: 0 });
    vi.mocked(harnessApi.allowBackground).mockResolvedValue(true);
    vi.mocked(harnessApi.askNotifications).mockResolvedValue();
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(without);
    vi.mocked(harnessApi.list).mockResolvedValue([]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    vi.mocked(harnessApi.status).mockResolvedValue(status);
    await act(async () => byText('Allow and continue…').click()); await flush();
    const card = () => host.querySelector('[aria-label="Welcome"]') as HTMLElement | null;
    expect(card()!.querySelector('strong')!.textContent).toBe('No Claude Code, Codex, Qwen Code, Antigravity or OpenCode found');
    vi.mocked(harnessApi.install).mockResolvedValue(installer);
    vi.mocked(harnessApi.list).mockResolvedValue([installer]);
    await act(async () => byText('Install for me').click()); await flush();
    expect(harnessApi.install).toHaveBeenCalledWith('claude-native', '/Users/me', 120, 32);
    expect(card()).not.toBeNull();
    expect(useStore.getState().liveList.welcome).toBe('shown');
    // The install ends with 0 and finds the agent: the card goes on to step 2 and its start
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(withClaude);
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...installer, exit: { code: 0, signal: null, at: 9 } }]);
    await focus();
    expect(card()!.querySelector('strong')!.textContent).toBe('Start your first session');
    expect(useStore.getState().liveList.welcome).toBe('shown');
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    await act(async () => byText('Choose folder…').click()); await flush();
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check: withClaude });
    vi.mocked(harnessApi.spawn).mockResolvedValue({ ...running, cwd: '/Users/me/work/app' });
    await act(async () => byText('Start Claude Code').click()); await flush();
    expect(harnessApi.spawn).toHaveBeenCalledWith('claude', '/Users/me/work/app', 120, 32);
  });

  // MCR-406 review r3: an older service that outlived the update starts Antigravity in auto; a retry
  // after an install never asks it to, as the menus never offer it
  it('offers no start again of an agent the running service does not offer', async () => {
    const status = await harnessApi.status();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, legacyService: true, profiles: status.profiles.filter(p => p.id !== 'antigravity') });
    const agy = { ...running, meta: { ...running.meta, profile: 'antigravity', label: 'Antigravity' }, harness: { ...running.harness!, profile: 'antigravity' } };
    vi.mocked(harnessApi.list).mockResolvedValue([agy]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click()); await flush();
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check: withClaude });
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...agy, exit: { code: 127, signal: null, at: 900 }, missingAgent: 'antigravity' }]);
    await focus();
    expect(host.querySelector('[aria-label="Install Antigravity"]')!.textContent).toContain('exit 127');
    expect(byText('Start Antigravity here')).toBeUndefined();
    expect(byText('Start anyway')).toBeUndefined();
    expect(harnessApi.spawn).not.toHaveBeenCalled();
  });

  // Review r14, 1 and 4: a role's retry starts the role, so only while the role is still on the agent the panel
  // checked; asked with Codex found (Start) and missing (Start anyway), so neither button can hide behind the check
  // Review r15: an earlier name the list does not hold (validator@codex) is the service's to resolve, so it is offered;
  // every role retry sends the agent it expects, and the service refuses a role that now resolves to another
  it.each([
    ['still on Codex', 'dev@dev', 'codex', true, true],
    ['still on Codex', 'dev@dev', 'codex', true, false],
    ['moved to Claude', 'dev@dev', 'claude', false, true],
    ['moved to Claude', 'dev@dev', 'claude', false, false],
    ['known to the service by an earlier name', 'validator@codex', 'codex', true, true],
  ])('a role session that ended with "not found" offers its start again only while the role is %s', async (_, id, adapter, offered, found) => {
    const status = await harnessApi.status();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, agentProfiles: [{ id: 'dev@dev', label: 'dev', adapter, role: 'dev', usable: true } as never] });
    const dev = { ...running, meta: { ...running.meta, profile: 'codex' }, harness: { ...running.harness!, profile: 'codex', agentProfile: { id, version: 1 } } } as Hosted;
    vi.mocked(harnessApi.list).mockResolvedValue([dev]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click()); await flush();
    const withCodex: AgentCheck = { ...without, agents: [{ id: 'claude', path: null, function: false, version: null }, { id: 'codex', path: '/opt/bin/codex', function: false, version: '0.80.0' }] };
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: found, check: found ? withCodex : without });
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...dev, exit: { code: 127, signal: null, at: 900 }, missingAgent: 'codex' }]);
    await focus();
    const button = found ? 'Start Codex here' : 'Start anyway';
    expect(host.querySelector('[aria-label="Install Codex"]')).not.toBeNull();
    expect(!!byText(button), button).toBe(offered);
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    if (!offered) return;
    vi.mocked(harnessApi.spawn).mockResolvedValue(running);
    await act(async () => byText(button).click()); await flush();
    expect(harnessApi.spawn).toHaveBeenCalledWith(id, '/work/repo', 120, 32, undefined, undefined, false, 'codex');
  });

  it('shows the panel in the pane of an agent session that ended at once with "not found"', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([running]);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click()); await flush();
    expect(panel()).toBeNull();
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...running, exit: { code: 127, signal: null, at: 900 }, missingAgent: 'claude' }]);
    await focus();
    expect(panel()!.textContent).toContain('The session ended at once with exit 127');
    // Asked once, in the session's folder, as a start asks; a fresh answer, since the one the start rested on found it (MCR-320 review r2, 2)
    expect(harnessApi.agentReady).toHaveBeenCalledTimes(1);
    expect(harnessApi.agentReady).toHaveBeenCalledWith('claude', '/work/repo', true);
    expect(harnessApi.agentCheck).not.toHaveBeenCalled();
    expect(host.querySelector('[data-terminal="r1"]')).not.toBeNull();
    vi.mocked(harnessApi.install).mockResolvedValue(installer);
    await act(async () => byText('Install for me').click()); await flush();
    expect(harnessApi.install).toHaveBeenCalledWith('claude-native', '/Users/me', 120, 32);
  });

  it('starts again after such an end in plan mode or not, as the ended session was started (MCR-318)', async () => {
    for (const planning of [true, false]) {
      vi.mocked(harnessApi.spawn).mockClear();
      vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: without });
      const ended = { ...running, harness: { ...running.harness!, ...(planning ? { planning } : {}) }, exit: { code: 127, signal: null, at: 900 }, missingAgent: 'claude' };
      vi.mocked(harnessApi.list).mockResolvedValue([running]);
      await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
      await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector('button')!.click()); await flush();
      vi.mocked(harnessApi.list).mockResolvedValue([ended]);
      await focus();
      await act(async () => byText('Start anyway').click()); await flush();
      expect(harnessApi.spawn).toHaveBeenLastCalledWith('claude', '/work/repo', 120, 32, undefined, undefined, planning);
      await act(async () => root.render(<></>));
    }
  });
});

describe('tile colours', () => {
  const chat: Hosted = { ...running, harness: { profile: 'claude', state: 'working', name: '', agentSession: 'c1' } as Hosted['harness'] };
  const row = () => rows().find(r => r.textContent?.includes('Fixing tests')) as HTMLLIElement;
  const strip = () => host.querySelector('[role="radiogroup"][aria-label="Colour for Fixing tests"]');
  const radio = (name: string) => host.querySelector(`[role="radio"][aria-label="${name}"]`) as HTMLButtonElement;
  const openStrip = async () => {
    await act(async () => button('Actions for Fixing tests').click());
    await act(async () => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes('Colour…')) as HTMLButtonElement).click());
  };
  const render = async (list: Hosted[] = [chat]) => {
    vi.mocked(harnessApi.list).mockResolvedValue(list);
    await act(async () => root.render(<LiveWorkspace active recentDirectories={[]}/>)); await flush();
  };

  it("shows a sub-chat in its parent's colour, and its own strip says None", async () => {
    const child: Hosted = { ...running, id: 'k1', title: 'Planning', harness: { profile: 'claude', state: 'idle', name: '', agentSession: 'c2', supervisor: 'r1' } as Hosted['harness'] };
    useStore.getState().setLiveList(p => ({ ...p, colours: { c1: 'blue' } }));
    await render([chat, child]);
    const kid = rows().find(r => r.textContent?.includes('Planning')) as HTMLLIElement;
    expect(kid.className).toContain('tagged');
    expect(kid.style.getPropertyValue('--tile')).toBe('var(--tag-blue)');
    await act(async () => button('Actions for Planning').click());
    await act(async () => ([...host.querySelectorAll('[role="menuitem"]')].find(b => b.textContent?.includes('Colour…')) as HTMLButtonElement).click());
    expect(host.querySelector('[role="radio"][aria-checked="true"]')?.getAttribute('aria-label')).toBe('None');
  });

  it('colours a tile from its menu', async () => {
    await render();
    await openStrip();
    expect([...strip()!.querySelectorAll('[role="radio"]')].map(r => r.getAttribute('aria-label'))).toEqual(['None', 'Red', 'Orange', 'Yellow', 'Green', 'Blue', 'Purple', 'Grey']);
    expect(radio('None').getAttribute('aria-checked')).toBe('true');
    await act(async () => radio('Blue').click());
    expect(row().classList.contains('tagged')).toBe(true);
    expect(row().style.getPropertyValue('--tile')).toBe('var(--tag-blue)');
    expect(strip()).toBeNull();
    expect(useStore.getState().liveList.colours).toEqual({ 'hosted:r1': 'blue', c1: 'blue' });
  });

  it('None clears the colour', async () => {
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, colours: { c1: 'red' } } });
    await render();
    expect(row().classList.contains('tagged')).toBe(true);
    await openStrip();
    expect(radio('Red').getAttribute('aria-checked')).toBe('true');
    await act(async () => radio('None').click());
    expect(row().classList.contains('tagged')).toBe(false);
    expect(useStore.getState().liveList.colours).toEqual({});
  });

  it('Escape closes the strip without a change', async () => {
    await render();
    await openStrip();
    await act(async () => { strip()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); });
    expect(strip()).toBeNull();
    expect(useStore.getState().liveList.colours).toEqual({});
  });

  it('a colour keeps the selected and idle marks', async () => {
    const done: Hosted = { ...chat, id: 'd1', title: 'Old chat', harness: { ...chat.harness!, state: 'idle', agentSession: 'c2' } };
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, colours: { c1: 'green', c2: 'grey' } } });
    await render([chat, done]);
    await act(async () => (row().querySelector('.hs-item') as HTMLButtonElement).click());
    expect([...row().classList]).toEqual(expect.arrayContaining(['selected', 'tagged']));
    const old = rows().find(r => r.textContent?.includes('Old chat'))!;
    expect([...old.classList]).toEqual(expect.arrayContaining(['idle', 'tagged']));
  });

  it('an earlier row shows its conversation colour', async () => {
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, colours: { c9: 'purple' } } });
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'c9', cwd: '/work/repo', modified: 1, title: 'Plan review' }]);
    await render();
    await act(async () => (host.querySelector('.hs-earlier-toggle') as HTMLButtonElement).click());
    const earlier = host.querySelector('.hs-earlier-row') as HTMLLIElement;
    expect(earlier.classList.contains('tagged')).toBe(true);
    expect(earlier.style.getPropertyValue('--tile')).toBe('var(--tag-purple)');
  });

  it('a closed chat keeps its colour while the history is still being read', async () => {
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, colours: { c1: 'red' } } });
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'other', cwd: '/work/repo', modified: 1 }]);
    await render([chat]);
    vi.mocked(harnessApi.resumable).mockReturnValue(new Promise(() => {}));
    vi.mocked(harnessApi.list).mockResolvedValue([]);
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect(useStore.getState().liveList.colours).toEqual({ c1: 'red', 'hosted:r1': 'red' });
  });

  it('a colour given before the conversation is known follows it', async () => {
    const early: Hosted = { ...chat, harness: { ...chat.harness!, agentSession: null } };
    await render([early]);
    await openStrip();
    await act(async () => radio('Red').click());
    expect(useStore.getState().liveList.colours).toEqual({ 'hosted:r1': 'red' });
    vi.mocked(harnessApi.list).mockResolvedValue([chat]);
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect(useStore.getState().liveList.colours).toEqual({ 'hosted:r1': 'red', c1: 'red' });
    expect(row().style.getPropertyValue('--tile')).toBe('var(--tag-red)');
  });

  it('a colour stays on a chat whose conversation changes (/clear), and on the earlier one', async () => {
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, colours: { 'hosted:r1': 'green', c1: 'green' } } });
    await render([chat]);
    expect(row().style.getPropertyValue('--tile')).toBe('var(--tag-green)');
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...chat, harness: { ...chat.harness!, agentSession: 'c2' } }]);
    await act(async () => window.dispatchEvent(new Event('focus'))); await flush();
    expect(row().style.getPropertyValue('--tile')).toBe('var(--tag-green)');
    expect(useStore.getState().liveList.colours).toEqual({ 'hosted:r1': 'green', c1: 'green', c2: 'green' });
  });
});

// A unit starts from the same + as a session, with one click (MCR-676): through `unit_runtime` only, never through
// a session's spawn, with no form, no task and no opt-in. Its runs and their recovery open from the same + (MCR-670)
describe('a unit from + (MCR-670, MCR-676)', () => {
  const units = (on: boolean) => useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'work-units', label: 'Agent Units', summary: '', channel: 'alpha', on, own: on, inUse: false }] } });
  const lead: Hosted = { ...running, id: 'lead-1', started: 9, title: 'Unit lead', meta: { label: 'Claude Code', profile: 'claude', unitRun: 'run-abcdef-1', unitMember: 'supervisor' } };
  // What the service says of a Local project: it has no opt-in and no approval to give
  const ready = { revision: 'r', digest: 'd'.repeat(64), covered: 'shown', charter: 'c', optedIn: true, approved: true, blockers: [] as string[], limitations: ['Local only'], runs: [] as unknown[] };
  const started = { ...ready, started: { runId: 'run-abcdef-1', member: 'supervisor', session: 'lead-1' } };
  /** Every command the page sent to Rust, in order */
  let sent: [string, Record<string, unknown>][];
  let label: string;
  let revision: string;
  let gaps: string[];
  let contexts: unknown[];
  /** What the service says to `unit_context`: at once unless a test holds it */
  let context: (args: Record<string, unknown>) => unknown;
  let answer: (request: Record<string, unknown>) => unknown;
  const requests = () => sent.filter(([command]) => command === 'unit_runtime').map(([, args]) => args.request as Record<string, unknown>);
  const starts = () => requests().filter(r => r.action === 'start');
  const unitCommands = () => sent.map(([command]) => command).filter(command => command.startsWith('unit'));
  const menu = () => [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')];
  const item = (text: string) => menu().find(b => b.textContent?.includes(text));
  const plus = async (dir = '/work/repo') => { await act(async () => button(`Start a session in ${dir}`).click()); };
  /** One click on the folder's unit, and the answers that follow it */
  const startUnit = async (name = 'Feature delivery') => { await plus(); await act(async () => item(name)!.click()); await flush(); await flush(); };
  const said = (text: string) => [...host.querySelectorAll('[role="alert"]')].find(a => a.textContent?.includes(text));
  const pick = (name: string) => [...document.querySelectorAll<HTMLButtonElement>('.hs-session-pick')].find(b => b.querySelector('strong')?.textContent === name);
  const shown = () => [...host.querySelectorAll('.hs-layout-root [data-terminal]')].map(t => t.getAttribute('data-terminal'));
  const show = async (props: Partial<Parameters<typeof LiveWorkspace>[0]> = {}) => { await act(async () => root.render(<LiveWorkspace active recentDirectories={[]} {...props}/>)); await flush(); };
  /** An answer the test gives when it chooses */
  function held<T>() {
    let give!: (value: T) => void;
    let refuse!: (reason: unknown) => void;
    const promise = new Promise<T>((yes, no) => { give = yes; refuse = no; });
    return { promise, give, refuse };
  }
  /** The dialog as a plugin's sidebar opens it for a folder */
  const withDialog = async (run: (open: (dir: string) => Promise<void>) => Promise<void>) => {
    let controller: LiveControllerContext | undefined;
    pluginRegistry.register(createPlugin({ id: 'mcr-670-dialog', name: 'Dialog', setup(api) { api.overrideComponent('live:sidebar', ctx => { controller = ctx.controller; return ctx.defaultRender(); }); } }));
    try { await run(async dir => { await act(async () => controller!.sidebarState!.openNewAgentInDir(dir)); await flush(); }); }
    finally { pluginRegistry.unregister('mcr-670-dialog'); }
  };

  beforeEach(async () => {
    const { definition } = await import('./units/fixture');
    sent = []; label = 'Feature delivery'; revision = 'r'; gaps = []; contexts = [];
    // The folder is on `main`, as the app reads it
    context = () => ({ contexts, branch: 'main' });
    answer = request => ({ status: ready, start: started } as Record<string, unknown>)[request.action as string];
    mockIPC((command, args) => {
      sent.push([command, args as Record<string, unknown>]);
      switch (command) {
        case 'units_load': return { shipped: 'yaml', yaml: 'yaml', revision, runtime: true };
        case 'units_preview': return { definition: { ...definition, spec: { ...definition.spec, label } }, gaps };
        case 'unit_context': return context(args as Record<string, unknown>);
        case 'unit_runtime': return answer((args as { request: Record<string, unknown> }).request);
        default: throw new Error(command);
      }
    });
    units(true);
  });
  afterEach(() => clearMocks());

  it('offers no session or unit start for a section with only Earlier conversations', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([]);
    vi.mocked(harnessApi.resumable).mockResolvedValue([{
      agent: 'claude', id: 'old', cwd: '/side', modified: 5, liveTree: { path: '/side', repo: '/repo', branch: 'topic' },
    }]);
    await show();
    expect(folders()[0].getAttribute('aria-label')).toBe('Folder /repo');
    expect(button('Start a session in /repo')).toBeNull();
    expect(item('Feature delivery')).toBeUndefined();
    expect(host.textContent).toContain('Earlier · 1');
    expect(starts()).toEqual([]);
  });

  it('a folder\'s + offers the saved unit below the agents, and one click starts its lead there: no form, no task, nothing to opt in or approve', async () => {
    const emitted = vi.spyOn(pluginRegistry, 'emitEvent');
    await show();
    await plus();
    const texts = menu().map(b => b.textContent?.trim());
    expect(texts.slice(-3)).toEqual(['Units', 'Feature deliveryClaude lead, engineers and independent review', 'Unit runs…']);
    // Agents, profiles and the terminal as before, above the group; its heading is no choice
    expect(texts).toContain('Claude Code');
    expect(item('Units')!.disabled).toBe(true);
    expect(host.querySelectorAll('[role="separator"]').length).toBeGreaterThan(0);
    expect(item('Feature delivery')!.title).toContain('Starts the lead for this folder at once. It says how the unit works and asks you for the task.');
    expect(requests()).toEqual([]);
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
    await act(async () => item('Feature delivery')!.click()); await flush(); await flush();
    // One check and one start for that folder, with the saved revision and no task: nothing else was asked of the runtime
    expect(requests().map(r => r.action)).toEqual(['status', 'start']);
    expect(requests()[1]).toMatchObject({ repository: '/work/repo', local: true, base: 'main', revision: 'r', digest: 'd'.repeat(64), covered: 'shown' });
    expect(requests().map(r => r.issue)).toEqual([undefined, undefined]);
    // No dialog was shown, and the lead the service named is in the pane
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(document.querySelector('form')).toBeNull();
    expect(shown()).toEqual(['lead-1']);
    expect(host.querySelector('.hs-dir li.selected')?.textContent).toContain('Unit lead');
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    expect(emitted.mock.calls.filter(([name]) => name === 'session:started')).toEqual([]);
  });

  it('starts from the branch the folder is on, as the app read it, and never from a base it guessed', async () => {
    const earlier = { local: true, repository: '/work/repo', base: 'develop', localBuild: 'local', ciEnvironment: 'none' };
    context = () => ({ contexts: [earlier], branch: 'feature/x' });
    await show();
    await startUnit();
    expect(sent.find(([command]) => command === 'unit_context')![1]).toEqual({ repository: '/work/repo' });
    expect(requests().map(r => [r.action, r.base])).toEqual([['status', 'feature/x'], ['start', 'feature/x']]);
  });

  it('shows a missing folder trust from the launch even without a preview note', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
    answer = request => request.action === 'start' ? { ...started, started: { ...started.started, willAsk: ['trust'] } } : ready;
    await show();
    await startUnit();
    expect(shown()).toEqual(['lead-1']);
    expect(host.textContent).toContain('Claude Code may ask you to trust the folder.');
  });

  it('says in the list whether an auto-mode root covers the unit it starts, and asks and holds back nothing for it (MCR-669)', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
    answer = request => ({ status: { ...ready, autoMode: 'Your auto-mode root /work covers /work/wt' }, start: started } as Record<string, unknown>)[request.action as string];
    await show();
    await startUnit();
    expect(requests().map(r => r.action)).toEqual(['status', 'start']);
    expect(shown()).toEqual(['lead-1']);
    expect(document.querySelector('[role="dialog"], [role="alert"]')).toBeNull();
    const note = [...host.querySelectorAll('[role="status"]')].find(e => e.textContent!.includes('Unit in /work/repo: Your auto-mode root /work covers /work/wt'))!;
    // However long the names in it are, they scroll in a part of their own and Dismiss stays outside it
    const scrolled = note.querySelector('.hs-unit-auto-text')!;
    expect(scrolled.textContent).toContain('/work/wt');
    expect(scrolled.getAttribute('tabindex')).toBe('0');
    expect(scrolled.querySelector('button')).toBeNull();
    await act(async () => note.querySelector('button')!.click());
    expect(host.textContent).not.toContain('auto-mode root');
  });

  it('says nothing of an auto-mode root for a start that was refused, and leaves the note of a unit that runs (MCR-669)', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
    let refuses = true;
    let root = '/first';
    answer = request => {
      if (request.action !== 'start') return { ...ready, autoMode: `Your auto-mode root ${root} covers /work/wt` };
      if (refuses) throw 'What your auto-mode roots give the unit changed since the check.';
      return started;
    };
    await show();
    await startUnit();
    expect(starts()).toHaveLength(1);
    expect(said('Starting the unit in /work/repo failed. What your auto-mode roots give the unit changed')).toBeDefined();
    expect(host.textContent).not.toContain('Your auto-mode root');
    refuses = false;
    await startUnit();
    expect(host.textContent).toContain('Unit in /work/repo: Your auto-mode root /first covers');
    refuses = true; root = '/second';
    await startUnit();
    expect(starts()).toHaveLength(3);
    expect(host.textContent).toContain('Your auto-mode root /first covers');
    expect(host.textContent).not.toContain('/second');
  });

  it('starts in any folder, as a session does (owner, 20 Dec 2026): with no branch to start from, with no base, and the members work in the folder itself', async () => {
    const earlier = { local: true, repository: '/work/repo', base: 'develop', localBuild: 'local', ciEnvironment: 'none' };
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
    // Outside Git, below a checkout's top folder, on a detached head: the app names no branch. Neither the base of
    // an earlier run nor `main` is taken in its place, and nothing is asked or refused
    for (const none of [{ contexts: [earlier] }, { contexts: [] }]) {
      sent = [];
      context = () => none;
      await show();
      await startUnit();
      expect(requests().map(r => [r.action, r.base, r.local])).toEqual([['status', '', true], ['start', '', true]]);
      expect(host.querySelector('[role="alert"]')).toBeNull();
      expect(document.querySelector('[role="dialog"]')).toBeNull();
      expect(shown()).toEqual(['lead-1']);
    }
    // Git that gave no answer is not "no branch": a checkout nobody could read is not worked in without its worktrees
    sent = [];
    context = () => ({ contexts: [earlier], unread: 'Git did not answer for /work/repo: timed out' });
    await startUnit();
    expect(requests()).toEqual([]);
    const alert = said('No unit started in /work/repo. Git did not answer for /work/repo: timed out. Whether this folder is a Git checkout on a branch decides how the unit works, so nothing was started. A unit needs Git installed and answering, in a folder outside a repository too: start the unit again when it does.')!;
    await act(async () => [...alert.querySelectorAll('button')].find(b => b.textContent === 'Dismiss')!.click());
    // A folder no session may start in, or a service that did not answer: said as it was, and nothing is asked with a guess
    context = () => { throw 'The service did not answer'; };
    await startUnit();
    expect(requests()).toEqual([]);
    expect(said('No unit started in /work/repo. The service did not answer')).toBeDefined();
  });

  it('never shows a session the service did not name: not the newest row, and no later poll moves the focus', async () => {
    await show();
    await act(async () => rows().find(r => r.textContent?.includes('Fixing tests'))!.querySelector<HTMLButtonElement>('.hs-item')!.click()); await flush();
    // An older service names no lead: a newer row is there, and stays unopened
    answer = () => ready;
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, { ...lead, id: 'newest' }]);
    await startUnit();
    expect(said('The unit started in /work/repo, and this service did not name the lead\'s session')).toBeDefined();
    expect(shown()).toEqual(['r1']);
    expect(harnessApi.spawn).not.toHaveBeenCalled();
  });

  it('two clicks while a start is on its way send one start; the folder\'s unit is offered again when it is answered', async () => {
    const wait = held<unknown>();
    answer = request => request.action === 'start' ? wait.promise : ready;
    await show();
    await startUnit();
    expect(starts()).toHaveLength(1);
    await plus();
    expect(item('Feature delivery')!.disabled).toBe(true);
    await act(async () => item('Feature delivery')!.click()); await flush();
    expect(starts()).toHaveLength(1);
    // The folder's runs stay open meanwhile
    expect(item('Unit runs…')!.disabled).toBe(false);
    await act(async () => button('Start a session in /work/repo').click());
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
    await act(async () => wait.give(started)); await flush(); await flush();
    expect(shown()).toEqual(['lead-1']);
    await plus();
    expect(item('Feature delivery')!.disabled).toBe(false);
  });

  it('says in Live, with the folder, that a start failed, reads the list for what it left, and sends no second start', async () => {
    answer = request => { if (request.action === 'start') throw 'The runner did not answer. Unit launch unconfirmed. Check Live for lead-1 before proceeding.'; return ready; };
    await show();
    const lists = vi.mocked(harnessApi.listSince).mock.calls.length;
    await startUnit();
    // It stays through the list reads that follow, until the person dismisses it
    const line = () => said('Starting the unit in /work/repo failed. The runner did not answer. Unit launch unconfirmed. Check Live for lead-1 before proceeding. Nothing is started twice: open Unit runs from this folder\'s + to check for a launch.');
    expect(line()).toBeDefined();
    expect(vi.mocked(harnessApi.listSince).mock.calls.length).toBeGreaterThan(lists);
    expect(starts()).toHaveLength(1);
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    await act(async () => [...line()!.querySelectorAll('button')].find(b => b.textContent === 'Dismiss')!.click());
    expect(line()).toBeUndefined();
  });

  it.each([
    ['something blocks', { ...ready, approved: false, blockers: ['Role validator: claude-opus is not installed', 'Check the unconfirmed launch before starting another session'] }, 'No unit started in /work/repo. Role validator: claude-opus is not installed Check the unconfirmed launch before starting another session'],
    ['its history waits for a restore', { revision: 'r', recovery: { digest: 'x', backup: 'saved' } }, 'No unit started in /work/repo. Its Units history waits for a verified restore: open Unit runs from this folder\'s + to restore it.'],
  ])('starts nothing while %s, and says why with the folder', async (_, status, why) => {
    answer = () => status;
    await show();
    await startUnit();
    expect(said(why)).toBeDefined();
    expect(requests().map(r => r.action)).toEqual(['status']);
    expect(shown()).toEqual([]);
    expect(harnessApi.spawn).not.toHaveBeenCalled();
  });

  it('says what the service refused at the check, with the folder', async () => {
    answer = () => { throw 'Start a unit in a folder you opened, your home folder, or a folder an agent worked in'; };
    await show();
    await startUnit();
    expect(said('No unit started in /work/repo. Start a unit in a folder you opened, your home folder, or a folder an agent worked in')).toBeDefined();
    expect(requests().map(r => r.action)).toEqual(['status']);
  });

  it('starts nothing while the saved unit lacks a role it needs, and asks the runtime nothing', async () => {
    gaps = ['members.validator.role: no role validator@claude-opus in roles.yaml'];
    await show();
    await startUnit();
    expect(said('No unit started in /work/repo. This installation lacks roles the unit needs: members.validator.role: no role validator@claude-opus in roles.yaml')).toBeDefined();
    expect(requests()).toEqual([]);
  });

  it('New agent offers the unit beside New session, apart from past sessions, and starts it with one button in place of the session\'s controls', async () => {
    vi.mocked(harnessApi.resumable).mockResolvedValue([{ agent: 'claude', id: 'past-1', cwd: '/work/repo', modified: 1 }]);
    await withDialog(async open => {
      await show({ recentDirectories: ['/work/repo'] });
      await open('/work/repo');
      const picks = () => [...document.querySelectorAll('.hs-session-picks > *')].map(e => e.getAttribute('role') === 'separator' ? '—' : e.querySelector('strong')?.textContent);
      expect(picks().slice(0, 3)).toEqual(['New session', 'Feature delivery', '—']);
      expect(picks()).toHaveLength(4);
      // An ordinary session is the default, with its controls
      expect(pick('New session')!.className).toContain('active');
      expect(document.querySelector('[aria-label="Launch profile"]')).not.toBeNull();
      const start = () => [...document.querySelectorAll('button')].find(b => b.textContent?.trim().startsWith('Start '));
      expect(start()!.textContent?.trim()).toBe('Start Claude Code');
      expect(pick('Feature delivery')!.textContent).toContain('Claude lead, engineers and independent review');
      await act(async () => pick('Feature delivery')!.click()); await flush();
      // What the click will do, for the dialog's folder; the profile, plan-first and branch controls are gone, and there is no task to type
      expect(pick('Feature delivery')!.className).toContain('active');
      const dialog = document.querySelector('[role="dialog"]')!;
      expect(dialog.textContent).toContain('Starts the lead for this folder at once. It says how the unit works and asks you for the task.');
      expect(document.querySelector('[aria-label="Launch profile"]')).toBeNull();
      expect(dialog.querySelector('form')).toBeNull();
      expect(start()!.textContent?.trim()).toBe('Start Feature delivery');
      expect(requests()).toEqual([]);
      // A past session, or New session, brings the session's controls back
      await act(async () => pick('New session')!.click()); await flush();
      expect(document.querySelector('[aria-label="Launch profile"]')).not.toBeNull();
      expect(start()!.textContent?.trim()).toBe('Start Claude Code');
      // The unit's button closes the dialog and starts the lead in its folder
      await act(async () => pick('Feature delivery')!.click()); await flush();
      vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
      await act(async () => start()!.click()); await flush(); await flush();
      expect(document.querySelector('[role="dialog"]')).toBeNull();
      expect(requests().map(r => [r.action, r.repository, r.issue])).toEqual([['status', '/work/repo', undefined], ['start', '/work/repo', undefined]]);
      expect(shown()).toEqual(['lead-1']);
      expect(harnessApi.spawn).not.toHaveBeenCalled();
      // The next dialog is a session's again
      await open('/work/repo');
      expect(pick('New session')!.className).toContain('active');
      expect(start()!.textContent?.trim()).toBe('Start Claude Code');
    });
  });

  it('with the feature off offers no unit anywhere and sends no Units command', async () => {
    units(false);
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
    await withDialog(async open => {
      await show({ recentDirectories: ['/work/repo'] });
      await plus();
      expect(menu().map(b => b.textContent?.trim()).filter(t => /Unit|Feature delivery/.test(t ?? ''))).toEqual([]);
      await act(async () => button('Start a session in /work/repo').click());
      await act(async () => button('Actions for Unit lead').click());
      expect(item('View unit run')).toBeUndefined();
      await open('/work/repo');
      expect(pick('New session')).not.toBeUndefined();
      expect(pick('Feature delivery')).toBeUndefined();
      expect(document.querySelector('.hs-session-picks-rule')).toBeNull();
      expect(unitCommands()).toEqual([]);
    });
  });

  it('names the saved unit, and starts the revision saved at the click; an edit that was not saved is not there', async () => {
    label = 'Bug fixing'; revision = 'saved-one';
    await show();
    await plus();
    expect(item('Bug fixing')).not.toBeUndefined();
    expect(item('Feature delivery')).toBeUndefined();
    await act(async () => button('Start a session in /work/repo').click());
    // The Units tab shows meanwhile, and saves another revision: Live asks for it when it is back
    await show({ active: false });
    label = 'Hotfix'; revision = 'saved-two';
    await show({ active: true });
    await plus();
    expect(item('Hotfix')).not.toBeUndefined();
    // Saved once more while the menu is open: the click reads it again
    revision = 'saved-three';
    await act(async () => item('Hotfix')!.click()); await flush(); await flush();
    expect(requests().map(r => [r.action, r.revision])).toEqual([['status', 'saved-three'], ['start', 'saved-three']]);
    // Every revision came from `units_load`: the page holds no draft to send
    expect(sent.filter(([command]) => command === 'units_save')).toEqual([]);
  });

  it('says why when Claude is missing, starts nothing in its place, and still offers the runs', async () => {
    const status = await harnessApi.status();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, profiles: status.profiles.filter(p => p.id !== 'claude') });
    await show();
    await startUnit();
    expect(said('No unit started in /work/repo. Claude Code is not installed: the claude command was not found.')).toBeDefined();
    expect(said('No other agent is started in its place.')).toBeDefined();
    expect(requests()).toEqual([]);
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    // Recovery stays reachable
    await plus();
    expect(item('Unit runs…')!.disabled).toBe(false);
  });

  it('sets the line on auto-mode roots apart from the units above it (MCR-703)', async () => {
    vi.mocked(harnessApi.startAsks).mockResolvedValue({ claude: { willAsk: ['no_root'], mayAsk: [] } });
    try {
      await show();
      await plus(); await flush();
      const rows = [...host.querySelectorAll('[role="menu"] [role="menuitem"], [role="menu"] [role="separator"]')].map(e => e.getAttribute('role') === 'separator' ? '—' : e.textContent?.trim());
      expect(rows.slice(-3)).toEqual(['Unit runs…', '—', expect.stringMatching(/^No auto-mode root covers this folder/)]);
    } finally { vi.mocked(harnessApi.startAsks).mockReset(); }
  });

  it('keeps + open for a unit\'s runs when no agent can start at all', async () => {
    const status = await harnessApi.status();
    vi.mocked(harnessApi.status).mockResolvedValue({ ...status, profiles: [] });
    await show();
    expect(button('Start a session in /work/repo').disabled).toBe(false);
    await plus();
    expect(menu().map(b => b.textContent?.trim())).toEqual(['Units', 'Feature deliveryClaude lead, engineers and independent review', 'Unit runs…']);
    contexts = [{ local: true, repository: '/work/repo', base: 'develop', localBuild: 'local', ciEnvironment: 'none' }];
    await act(async () => item('Unit runs…')!.click()); await flush();
    // The folder's runs for the branch it is on, where a start from here goes, read without a task
    expect(document.querySelector('.units-runs')).not.toBeNull();
    expect(sent.find(([command]) => command === 'unit_context')![1]).toEqual({ repository: '/work/repo' });
    expect(requests()).toEqual([expect.objectContaining({ action: 'status', repository: '/work/repo', base: 'main' })]);
    expect(requests()[0].issue ?? '').toBe('');
    // The base its earlier runs started from is one click away, and is asked for as it is
    const other = () => [...document.querySelectorAll<HTMLButtonElement>('.units-runs-bases button')];
    expect(other().map(b => b.textContent)).toEqual(['develop']);
    await act(async () => other()[0].click()); await flush();
    expect(requests().map(r => [r.action, r.base])).toEqual([['status', 'main'], ['status', 'develop']]);
    expect(other().map(b => b.textContent)).toEqual(['main']);
  });

  // PR 197 review: the service refuses a folder whose history it cannot read. Closing Unit runs on that with a line
  // about the branch lost what it said, and left no way to the restore from the folder's own +
  it('shows what the service said of a history it cannot read in the folder\'s Unit runs, and blocks and restores it there with no base made up', async () => {
    const damaged = 'Units history is missing or damaged. Block it and recover from a verified backup.';
    context = () => { throw new Error(damaged); };
    await show();
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush(); await flush();
    const dialog = () => document.querySelector('.units-runs')!;
    const press = async (text: string) => { await act(async () => [...document.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === text)!.click()); await flush(); await flush(); };
    // Its own words, for this folder, and nothing about a branch in their place
    expect([...dialog().querySelectorAll('[role="alert"]')].map(a => a.textContent)).toEqual([damaged]);
    expect(dialog().querySelector('code')!.textContent).toBe('/work/repo');
    expect(host.textContent).not.toContain('Open Unit runs again');
    // No base was read: none is stated, "no branch" is not said, and nothing is asked with one
    const base = () => [...dialog().querySelectorAll<HTMLInputElement>('input')].map(i => [i.value, i.placeholder]);
    expect(base()).toEqual([['', 'Not read: check the project']]);
    expect(dialog().textContent).not.toMatch(/no branch|folder itself/i);
    expect(requests()).toEqual([]);
    // The check asks for the folder again, and still nothing with a base
    await press('Check project');
    expect(sent.filter(([command]) => command === 'unit_context').map(([, args]) => args)).toEqual([{ repository: '/work/repo' }, { repository: '/work/repo' }]);
    expect(requests()).toEqual([]);
    expect([...dialog().querySelectorAll('[role="alert"]')].map(a => a.textContent)).toEqual([damaged]);
    // The block and the restore are for the folder's history, asked in the app's own dialogs
    const digest = 'd'.repeat(64);
    answer = request => ({ revoke: { revision, recovery: { digest, backup: 'unit-1.backup' } }, recover: { revision, restored: true }, status: ready } as Record<string, unknown>)[request.action as string];
    await press('Block and restore history…');
    expect(requests()).toEqual([expect.objectContaining({ action: 'revoke', local: true, repository: '/work/repo', base: '' })]);
    expect(requests()[0].digest).toBeUndefined();
    expect(dialog().textContent).toContain('This repository\'s Units history is blocked.');
    expect(dialog().textContent).not.toMatch(/no branch|folder itself/i);
    await press('Restore verified history…');
    expect(requests()[1]).toEqual(expect.objectContaining({ action: 'recover', local: true, repository: '/work/repo', base: '', digest }));
    expect(dialog().textContent).toContain('History restored. Check the project again.');
    expect(base()).toEqual([['', 'Not read: check the project']]);
    // Restored, the check reads the folder: its runs are shown for the branch the app says it is on
    context = () => ({ contexts, branch: 'main' });
    await press('Check project');
    expect(requests().slice(2)).toEqual([expect.objectContaining({ action: 'status', repository: '/work/repo', base: 'main' })]);
    expect(base()).toEqual([['main', 'None: the members work in this folder itself']]);
    expect(requests().filter(r => r.action === 'start')).toEqual([]);
  });

  it('on no branch opens the runs started with no base, and offers the bases it has runs from; a start that is answered leaves them open', async () => {
    const at = (base: string) => ({ local: true, repository: '/work/repo', base, localBuild: 'local', ciEnvironment: 'none' });
    context = () => ({ contexts: [at('develop'), at('main'), at('main'), at('develop')] });
    await show();
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    // What a start here would take now comes first: no base, the folder itself
    expect(requests()).toEqual([expect.objectContaining({ action: 'status', base: '' })]);
    expect(document.querySelector('.units-launch-state')!.textContent).toContain('no branch to start from: the members work in the folder itself');
    // Each base once, however many runs started from it
    expect([...document.querySelectorAll('.units-runs-bases button')].map(b => b.textContent)).toEqual(['develop', 'main']);
    // Git that gave no answer says nothing of the base: the latest run's is shown
    await act(async () => [...document.querySelectorAll('button')].find(b => b.textContent === 'Close')!.click());
    sent = [];
    context = () => ({ contexts: [at('develop'), at('main')], unread: 'Git did not answer for /work/repo: timed out' });
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    expect(requests()).toEqual([expect.objectContaining({ action: 'status', base: 'develop' })]);
    expect([...document.querySelectorAll('.units-runs-bases button')].map(b => b.textContent)).toEqual(['main']);
    await act(async () => [...document.querySelectorAll('button')].find(b => b.textContent === 'Close')!.click());
    // With no run recorded either, nothing says which runs to show: "no base" is not stated for a folder nobody read
    sent = [];
    context = () => ({ contexts: [], unread: 'Git did not answer for /work/repo: timed out' });
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    expect([requests(), document.querySelector('.units-runs')]).toEqual([[], null]);
    expect(host.textContent).toContain('Git did not answer for /work/repo: timed out. Open Unit runs again.');
    // The service refused the folder: what it said is shown with the folder, and no base is stated or asked with
    context = () => { throw new Error('down'); };
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    expect(requests()).toEqual([]);
    expect([...document.querySelectorAll('.units-runs [role="alert"]')].map(a => a.textContent)).toEqual(['down']);
    expect(document.querySelector('.units-launch-state')).toBeNull();
    await act(async () => [...document.querySelectorAll('button')].find(b => b.textContent === 'Close')!.click());
    // A start is on its way when the runs are opened: its answer shows the lead and closes nothing
    context = () => ({ contexts: [], branch: 'main' });
    const start = held<unknown>();
    answer = request => request.action === 'start' ? start.promise : ready;
    sent = [];
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
    await startUnit();
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    expect(document.querySelector('.units-runs')).not.toBeNull();
    const checks = () => requests().filter(r => r.action === 'status').length;
    const before = checks();
    const dialog = [...document.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Check project')!;
    dialog.focus();
    await act(async () => start.give(started)); await flush(); await flush();
    await act(async () => { await new Promise(resolve => requestAnimationFrame(() => resolve(null))); }); await flush();
    expect(shown()).toEqual(['lead-1']);
    expect(document.querySelector('.units-runs')).not.toBeNull();
    // The runs read before the start lack this lead: they are read again
    expect(checks()).toBe(before + 1);
    // The lead waits for the task it records once: what is typed into the dialog does not reach its terminal
    expect(document.activeElement).not.toBe(host.querySelector('textarea[aria-label="keyboard of lead-1"]'));
    expect(document.activeElement).toBe(dialog);
  });

  it('reads open Unit runs again after a start that failed: it may have left a launch to check (MCR-681)', async () => {
    const start = held<unknown>();
    answer = request => request.action === 'start' ? start.promise : ready;
    await show();
    await startUnit();
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    const checks = () => requests().filter(r => r.action === 'status').length;
    const before = checks();
    const left = { confirmed: false, runId: 'run-left', digest: 'c', issue: '', member: 'supervisor', session: 'lead-left', head: null };
    answer = () => ({ ...ready, runs: [left] });
    await act(async () => start.refuse('The runner did not answer.')); await flush(); await flush();
    expect(checks()).toBe(before + 1);
    expect(document.querySelector('.units-runs')!.textContent).toContain('Launch unconfirmed');
    expect(starts()).toHaveLength(1);
  });

  it('leaves the keyboard with New agent, opened while a unit starts (MCR-681)', async () => {
    const start = held<unknown>();
    answer = request => request.action === 'start' ? start.promise : ready;
    await withDialog(async open => {
      await show();
      await startUnit();
      await open('/work/repo');
      vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
      const held = pick('New session')!;
      held.focus();
      await act(async () => start.give(started)); await flush(); await flush();
      await act(async () => { await new Promise(resolve => requestAnimationFrame(() => resolve(null))); }); await flush();
      // The lead is shown behind the dialog, and what is typed does not reach its terminal
      expect(shown()).toEqual(['lead-1']);
      expect(document.querySelector('[role="dialog"]')).not.toBeNull();
      expect(document.activeElement).toBe(held);
    });
  });

  it('a plugin that draws New agent does not take the folder\'s unit away', async () => {
    pluginRegistry.register(createPlugin({ id: 'mcr-670-own-dialog', name: 'Own dialog', setup(api) { api.overrideComponent('live:new-agent', () => <div data-own-dialog/>); } }));
    try {
      await show();
      vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
      await startUnit();
      expect(starts()).toHaveLength(1);
      expect(shown()).toEqual(['lead-1']);
    } finally {
      pluginRegistry.unregister('mcr-670-own-dialog');
    }
  });

  it('goes to the pane that asked for the unit, whichever has the focus when the start is answered', async () => {
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null, title: 'Second shell' };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    await show();
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => host.querySelector<HTMLButtonElement>('.hs-list button[aria-label$="pane menu"]')!.click());
    await act(async () => [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent === 'Split Right')!.click()); await flush();
    await act(async () => host.querySelector<HTMLButtonElement>('.hs-pane-pick')!.click()); await flush();
    expect(shown()).toEqual(['s1', 'r1']);
    const [, first, second] = leaves(useSessionsLayout.getState().layouts.live);
    // Asked from the first pane…
    act(() => useSessionsLayout.getState().focus('live', first.id));
    const wait = held<unknown>();
    answer = request => request.action === 'start' ? wait.promise : ready;
    await startUnit();
    // …and the person looks at the other one while the service starts the lead
    act(() => useSessionsLayout.getState().focus('live', second.id));
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running, lead]);
    await act(async () => wait.give(started)); await flush(); await flush();
    expect(shown()).toEqual(['lead-1', 'r1']);
    expect(useSessionsLayout.getState().focused.live).toBe(first.id);
  });

  const unit: NonNullable<Hosted['unit']> = {
    repository: '/work/repo', issue: 'demo/w-3', local: false, pr: 7, phase: 'building', max: 4, reviewing: 'v2',
    rounds: [{ round: 1, validator: 'v1', head: 'c372e85', verdict: 'request-changes', counts: [0, 1, 2] }],
  };
  const member = (id: string, seat: string, started: number): Hosted => ({
    ...lead, unit, started, id, title: id, cwd: '/scratch/' + id, meta: { ...lead.meta, name: id, unitMember: seat },
    harness: { name: id, profile: 'claude', state: 'working', since: 1, precise: true, agentSession: null, lastMessage: null, attention: null,
      unitTitle: seat === 'supervisor' ? 'Export <b>items</b>' : undefined },
  });
  const team = [member('lead', 'supervisor', 1), member('eng', 'engineer', 3),
    withReport(member('v1', 'validator', 4), 'done', '<b>long report</b>'.repeat(500)), member('v2', 'validator', 5)];
  const lines = () => [...host.querySelectorAll('.hs-unit-head strong, .hs-unit-head small, .hs-unit-text')].map(e => e.textContent);
  const review = ['demo/w-3 · Export <b>items</b>', 'In review (round 2 of 4) · PR #7',
    'lead · working', 'engineer · working', 'Round 1: changes requested c372e85, 1 P2, 2 P3', 'validator 2 · working'];

  it('renders one compact unit in start order, with keyboard buttons, member menus and remembered full rows', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([running, ...team.slice().reverse()]);
    await show();
    expect(folders().map(f => f.getAttribute('aria-label'))).toEqual(['Folder /work/repo']);
    expect(rows()).toHaveLength(2);
    expect(rows()[0].classList.contains('hs-unit')).toBe(true);
    expect(lines()).toEqual(review);
    expect(rows()[0].querySelector('b, .needs-you')).toBeNull();
    expect(rows()[0].classList.contains('needs-you')).toBe(false);
    expect(rows()[0].textContent).not.toContain('long report');
    const buttons = host.querySelectorAll<HTMLButtonElement>('.hs-unit-member > button');
    expect(buttons).toHaveLength(4);
    await act(async () => buttons[2].focus());
    expect(document.activeElement).toBe(buttons[2]);
    await act(async () => buttons[2].click());
    expect(shown()).toEqual(['v1']);
    await act(async () => button('Actions for v1').click());
    expect(item('View unit run')).toBeDefined();
    await act(async () => button('Actions for v1').click());
    await act(async () => button('Expand unit sessions').click());
    expect(host.querySelectorAll('.hs-unit .hs-row')).toHaveLength(4);
    expect(host.querySelector('.hs-unit .hs-needs')?.textContent).toBe(team[2].harness!.attention!.text.slice(0, 160));
    expect(host.querySelector('.hs-unit b')).toBeNull();
    expect(useStore.getState().liveList.expandedRuns).toEqual([lead.meta.unitRun]);
    await act(async () => root.render(<></>));
    await show();
    expect(button('Collapse unit sessions').getAttribute('aria-expanded')).toBe('true');
    await act(async () => button('Collapse unit sessions').click());
    expect(lines()).toEqual(review);
    expect(requests()).toEqual([]);
    await act(async () => button('Actions for unit run run-abcd').click());
    await act(async () => item('Unit runs')!.click());
    expect(sent.find(([command]) => command === 'unit_context')?.[1]).toEqual({ session: 'lead' });
  });

  it('shows indexed context on the member line and keeps different runs of one item separate', async () => {
    const pick = vi.spyOn(sessionApi, 'pick').mockResolvedValue([{ id: 's1', provider: 'claude', context: { now: 850 } } as Session]);
    const eng = { ...team[1], harness: { ...team[1].harness!, agentSession: 's1' } };
    const other = { ...team[0], id: 'other', meta: { ...lead.meta, unitRun: 'another-run' } };
    vi.mocked(harnessApi.list).mockResolvedValue([team[0], eng, other]);
    try {
      await show({ sessionAccess: true });
      expect(host.querySelectorAll('.hs-unit')).toHaveLength(2);
      expect(host.querySelector('.hs-unit-context')?.textContent).toBe('850');
      expect(pick).toHaveBeenCalledWith(['claude:s1']);
    } finally { pick.mockRestore(); }
  });

  it('keeps earlier rounds after validators leave and shows local runs without a pull request', async () => {
    const local: NonNullable<Hosted['unit']> = { ...unit, local: true, issue: 'Local task', reviewing: null, phase: 'approved',
      rounds: [...unit.rounds, { round: 2, validator: 'v2', head: 'dab1234', verdict: 'approve', counts: [0, 0, 2] }] };
    vi.mocked(harnessApi.list).mockResolvedValue([{ ...team[1], unit: local }, { ...team[3], unit: local }, { ...lead, unit: undefined }]);
    await show();
    expect(lines()).toEqual(['Local task', 'approved', 'engineer · working',
      'Round 1: changes requested c372e85, 1 P2, 2 P3', 'Round 2: approved dab1234, 2 P3']);
    expect(rows()).toHaveLength(2);
    expect(host.querySelectorAll('.hs-unit-member, .hs-row')).toHaveLength(3);
  });

  it('keeps the tile and its member buttons in place when run details arrive after startup', async () => {
    const pending = { ...unit, issue: 'Unit run run-abcd', phase: 'Run details unavailable', reviewing: null, rounds: [], pr: null };
    vi.mocked(harnessApi.list).mockResolvedValue([running, ...team.map(h => ({ ...h, unit: pending }))]);
    await show();
    const tile = rows()[0];
    const member = tile.querySelectorAll('.hs-unit-member > button')[2];
    expect(lines()[1]).toBe('Run details unavailable');
    vi.mocked(harnessApi.list).mockResolvedValue([...team, running]);
    await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
    expect(rows()[0]).toBe(tile);
    expect(tile.querySelectorAll('.hs-unit-member > button')[2]).toBe(member);
    expect(lines()).toEqual(review);
  });

  it('keeps watchdog flags, queued work and overdue waits on folded lines without asking the operator', async () => {
    const engineer = { ...team[1], harness: { ...team[1].harness!, unitWaiting: true } };
    const done = team[2];
    const validator: Hosted = { ...done, flags: ['May be stuck', 'Turn end missing'],
      harness: { ...done.harness!, attention: { ...done.harness!.attention!, waitingWork: 'A message waits' } },
      waits: [{ id: 'w', kind: 'pipeline', on: 'Build', ref: 'CI 5', since: 1, expectBy: 2, overdue: true, escalated: 'supervisor' }] };
    vi.mocked(harnessApi.list).mockResolvedValue([team[0], engineer, validator, team[3]]);
    await show();
    expect(lines()).toEqual(review.map(line => line === 'engineer · working' ? 'engineer · waiting for first task' : line));
    expect(rows()[0].classList.contains('needs-you')).toBe(false);
    const button = rows()[0].querySelectorAll<HTMLButtonElement>('.hs-unit-member > button')[2];
    const mark = button.querySelector('[role="img"]')!;
    for (const text of ['May be stuck', 'Turn end missing', 'A message waits', 'Overdue wait for Build', 'pipeline · CI 5', 'its supervisor was told']) {
      expect(button.title).toContain(text);
      expect(mark.getAttribute('aria-label')).toContain(text);
    }
    expect(mark.getAttribute('aria-hidden')).not.toBe('true');
    expect(button.title).not.toContain('long report');
  });

  it('shows both a permission and a question on folded validators without moving the tile', async () => {
    vi.mocked(harnessApi.list).mockResolvedValue([...team, running]);
    await show();
    const tile = rows()[0];
    const permission = { ...team[2], harness: { ...team[2].harness!, attention: { kind: 'permission' as const, text: 'Allow?', since: 1 } } };
    const question = withReport(team[3], 'needs_human', 'Which one?');
    vi.mocked(harnessApi.list).mockResolvedValue([running, ...team.slice(0, 2), permission, question]);
    await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
    expect(rows()[0]).toBe(tile);
    expect(tile.classList.contains('needs-you')).toBe(true);
    expect(lines()).toEqual([review[0], 'Needs you · validator 1 · PR #7', 'lead · working', 'engineer · working',
      'validator 1 · permission', 'validator 2 · needs you']);
    await act(async () => tile.querySelector<HTMLButtonElement>('.hs-unit-head')!.click());
    expect(shown()).toEqual(['v1']);
    await act(async () => tile.querySelectorAll<HTMLButtonElement>('.hs-unit-member > button')[3].click());
    expect(shown()).toEqual(['v2']);
  });

  it('marks a unit\'s member in its row and opens its run with the binding the service holds, never the row\'s folder', async () => {
    const validator: Hosted = { ...lead, id: 'val-1', title: 'Checking the commit', cwd: '/elsewhere/scratch', meta: { label: 'Claude Code', profile: 'claude', unitRun: 'run-abcdef-1', unitMember: 'validator' } };
    vi.mocked(harnessApi.list).mockResolvedValue([running, lead, validator]);
    contexts = [{ local: true, repository: '/work/repo', base: 'main', localBuild: 'local', ciEnvironment: 'none', runId: 'run-abcdef-1', member: 'validator' }];
    answer = () => ({ ...ready, runs: [{ confirmed: true, runId: 'run-abcdef-1', member: 'supervisor', session: 'lead-1', issue: 'Add the export button', branch: 'unit/run-abcdef-1' }, { confirmed: true, runId: 'run-abcdef-1', member: 'validator', session: 'val-1', issue: 'Add the export button' }] });
    await show();
    const mark = (title: string) => rows().find(r => r.textContent?.includes(title))!.querySelector('.hs-rel.unit');
    expect(mark('Unit lead')!.textContent).toBe('lead');
    expect(mark('Checking the commit')!.getAttribute('aria-label')).toBe('Unit validator');
    expect(mark('Fixing tests')).toBeNull();
    await act(async () => button('Actions for Checking the commit').click());
    await act(async () => item('View unit run')!.click()); await flush();
    expect(sent.find(([command]) => command === 'unit_context')![1]).toEqual({ session: 'val-1' });
    expect(requests()).toEqual([expect.objectContaining({ action: 'status', repository: '/work/repo', base: 'main', local: true })]);
    const run = document.querySelector('.units-run')!;
    expect(run.getAttribute('aria-label')).toBe('Run run-abcd');
    expect(run.textContent).toContain('Add the export button');
    // A session of the run opens from there
    await act(async () => [...run.querySelectorAll('button')].find(b => b.textContent?.includes('lead-1'))!.click()); await flush();
    expect(document.querySelector('.units-runs')).toBeNull();
    expect(shown()).toEqual(['lead-1']);
    // A session the service holds no run for says so, and opens nothing
    contexts = [];
    await act(async () => button('Actions for Checking the commit').click());
    await act(async () => item('View unit run')!.click()); await flush();
    expect(host.textContent).toContain('The service holds no unit run for this session.');
    expect(document.querySelector('.units-runs')).toBeNull();
  });

  const close = () => act(async () => [...document.querySelectorAll('button')].find(b => b.textContent === 'Close')!.click());
  const here = { local: true, repository: '/work/repo', base: 'main', localBuild: 'local', ciEnvironment: 'none' };

  it('a late answer for a folder\'s runs opens nothing after the dialog was closed, and one in time opens the runs', async () => {
    const wait = held<unknown>();
    context = () => wait.promise;
    await show();
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    await close();
    await act(async () => wait.give({ contexts: [here] })); await flush();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(requests()).toEqual([]);
    // Asked again and answered while it waits: the runs, under the base the service holds
    const again = held<unknown>();
    context = () => again.promise;
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    await act(async () => again.give({ contexts: [{ ...here, base: 'develop' }], branch: 'develop' })); await flush();
    expect(document.querySelector('.units-runs')).not.toBeNull();
    expect(requests()).toEqual([expect.objectContaining({ action: 'status', repository: '/work/repo', base: 'develop' })]);
  });

  it('shows the run that was asked for last, whichever answer comes last', async () => {
    const validator: Hosted = { ...lead, id: 'val-1', title: 'Checking the commit', meta: { label: 'Claude Code', profile: 'claude', unitRun: 'run-zzzzzz-2', unitMember: 'validator' } };
    vi.mocked(harnessApi.list).mockResolvedValue([running, lead, validator]);
    const waits: Record<string, ReturnType<typeof held<unknown>>> = { 'val-1': held<unknown>(), 'lead-1': held<unknown>() };
    context = args => waits[args.session as string].promise;
    answer = request => ({ ...ready, runs: [
      { confirmed: true, runId: 'run-abcdef-1', member: 'supervisor', session: 'lead-1', issue: 'First task' },
      { confirmed: true, runId: 'run-zzzzzz-2', member: 'supervisor', session: 'lead-2', issue: 'Second task' },
      { confirmed: true, runId: 'run-zzzzzz-2', member: 'validator', session: 'val-1', issue: 'Second task' }], _for: request.repository });
    await show();
    await act(async () => button('Actions for Checking the commit').click());
    await act(async () => item('View unit run')!.click()); await flush();
    await close();
    await act(async () => button('Actions for Unit lead').click());
    await act(async () => item('View unit run')!.click()); await flush();
    await act(async () => waits['lead-1'].give({ contexts: [{ ...here, runId: 'run-abcdef-1', member: 'supervisor' }] })); await flush();
    expect(document.querySelector('.units-run')!.getAttribute('aria-label')).toBe('Run run-abcd');
    // The first row's answer comes last, and fails: neither its run nor its error takes the place of what is shown
    await act(async () => waits['val-1'].refuse('The service did not answer')); await flush();
    expect([...document.querySelectorAll('.units-run')].map(r => r.getAttribute('aria-label'))).toEqual(['Run run-abcd']);
    expect(host.textContent).not.toContain('The service did not answer');
  });

  it('turned off, closes the runs for good and shows no lead: neither comes back when the feature is on again', async () => {
    const wait = held<unknown>();
    context = () => wait.promise;
    await show();
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    expect(document.querySelector('[role="dialog"]')).not.toBeNull();
    await act(async () => units(false)); await flush();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    await act(async () => units(true)); await flush();
    // Nor does an answer that was asked for before it was turned off
    await act(async () => wait.give({ contexts: [here] })); await flush();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(requests()).toEqual([]);
    // A start answered after it was turned off lists the lead and leaves the pane alone
    context = () => ({ contexts, branch: 'main' });
    const start = held<unknown>();
    answer = request => request.action === 'start' ? start.promise : ready;
    await startUnit();
    await act(async () => units(false)); await flush();
    vi.mocked(harnessApi.list).mockResolvedValue([ended, running, lead]);
    await act(async () => start.give(started)); await flush(); await flush();
    expect(host.textContent).toContain('Unit lead');
    expect(shown()).toEqual([]);
  });

  it('leaves the other panes alone when the pane that asked is closed before the lead is listed', async () => {
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null, title: 'Second shell' };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    await show();
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => host.querySelector<HTMLButtonElement>('.hs-list button[aria-label$="pane menu"]')!.click());
    await act(async () => [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent === 'Split Right')!.click()); await flush();
    // The new, empty pane asks for the unit
    const [, empty, kept] = leaves(useSessionsLayout.getState().layouts.live);
    expect(shown()).toEqual(['r1']);
    act(() => useSessionsLayout.getState().focus('live', empty.id));
    const wait = held<unknown>();
    answer = request => request.action === 'start' ? wait.promise : ready;
    await startUnit();
    // …and is closed while the service starts the lead
    await act(async () => host.querySelector<HTMLButtonElement>('.hs-pane-title--empty button[aria-label$="pane menu"]')!.click());
    await act(async () => [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent === 'Close Pane')!.click()); await flush();
    expect(shown()).toEqual(['r1']);
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running, lead]);
    await act(async () => wait.give(started)); await flush(); await flush();
    // The lead is in the list; the pane the person kept shows what it showed
    expect(host.textContent).toContain('Unit lead');
    expect(shown()).toEqual(['r1']);
    expect(leaves(useSessionsLayout.getState().layouts.live).map(l => l.id)).toContain(kept.id);
  });

  it('opens the confirmed lead in a new pane when Live has none left for a session (MCR-671)', async () => {
    await show();
    const layout = () => useSessionsLayout.getState().layouts.live;
    await act(async () => { useSessionsLayout.getState().setLayout('live', closeLeaf(layout(), leaves(layout())[1].id)); }); await flush();
    expect(leaves(layout()).map(l => l.pane?.type)).toEqual(['live-sessions']);
    vi.mocked(harnessApi.list).mockResolvedValue([running, lead]);
    await startUnit(); await flush();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(shown()).toEqual(['lead-1']);
    expect(leaves(layout()).map(l => l.pane?.type)).toEqual(['live-sessions', 'session']);
  });

  it('leaves the other panes alone when the pane that asked shows a panel before the lead is listed (MCR-671)', async () => {
    const shell: Hosted = { ...ended, id: 's1', started: 3, exit: null, title: 'Second shell' };
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running]);
    const row = (name: string) => [...host.querySelectorAll('.hs-item')].find(b => b.textContent?.includes(name)) as HTMLButtonElement;
    await show();
    await act(async () => row('Fixing tests').click()); await flush();
    await act(async () => host.querySelector<HTMLButtonElement>('.hs-list button[aria-label$="pane menu"]')!.click());
    await act(async () => [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent === 'Split Right')!.click()); await flush();
    const layout = () => useSessionsLayout.getState().layouts.live;
    const [, empty, kept] = leaves(layout());
    act(() => useSessionsLayout.getState().focus('live', empty.id));
    const wait = held<unknown>();
    answer = request => request.action === 'start' ? wait.promise : ready;
    await startUnit();
    // …and the pane that asked is given to a panel while the service starts the lead: a session cannot open there any more
    await act(async () => { useSessionsLayout.getState().setLayout('live', setPane(layout(), empty.id, { type: 'board', key: 'board' })); }); await flush();
    expect(shown()).toEqual(['r1']);
    vi.mocked(harnessApi.list).mockResolvedValue([shell, running, lead]);
    await act(async () => wait.give(started)); await flush(); await flush();
    // The lead is in the list; the panel and the pane the person kept show what they showed
    expect(host.textContent).toContain('Unit lead');
    expect(shown()).toEqual(['r1']);
    expect(leaves(layout()).map(l => [l.id, l.pane?.type])).toEqual([[expect.any(String), 'live-sessions'], [empty.id, 'board'], [kept.id, 'session']]);
  });

  it('says in Live that a member\'s launch failed after its runs were closed, and reads the list for what it left (MCR-671)', async () => {
    const waits = [held<unknown>(), held<unknown>()];
    const wait = waits[0];
    let launches = 0;
    const runs = { ...ready, charter: 'c', runs: [{ confirmed: true, runId: 'run-abcdef-1', digest: 'c', member: 'supervisor', session: 'lead-1', issue: 'Add the export button', head: null }] };
    answer = request => request.action === 'engineer' ? waits[launches++].promise : runs;
    contexts = [here];
    await show();
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    await act(async () => [...document.querySelectorAll<HTMLButtonElement>('.units-run button')].find(b => b.textContent === 'Start engineer…')!.click());
    await close();
    const lists = vi.mocked(harnessApi.listSince).mock.calls.length;
    await act(async () => wait.refuse('The runner did not answer. Unit launch unconfirmed. Check Live for eng-1 before proceeding.')); await flush();
    const line = (start: string) => [...host.querySelectorAll('[role="alert"]')].find(a => a.textContent?.startsWith(start) && /Nothing is started twice: open Unit runs for \S+ to check the launch\. Dismiss$/.test(a.textContent));
    const said = () => line('The runner did not answer. Unit launch unconfirmed. Check Live for eng-1 before proceeding.');
    expect(said()).toBeDefined();
    expect(vi.mocked(harnessApi.listSince).mock.calls.length).toBeGreaterThan(lists);
    expect(requests().filter(r => r.action === 'engineer')).toHaveLength(1);
    // A second one is said beside the first, and each goes when dismissed
    await plus();
    await act(async () => item('Unit runs…')!.click()); await flush();
    await act(async () => [...document.querySelectorAll<HTMLButtonElement>('.units-run button')].find(b => b.textContent === 'Start engineer…')!.click());
    await close();
    await act(async () => waits[1].refuse('The service did not answer.')); await flush();
    expect(said()).toBeDefined();
    expect(line('The service did not answer.')).toBeDefined();
    await act(async () => [...said()!.querySelectorAll('button')].find(b => b.textContent === 'Dismiss')!.click());
    expect(said()).toBeUndefined();
    expect(line('The service did not answer.')).toBeDefined();
  });
});
