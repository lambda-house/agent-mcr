// @vitest-environment happy-dom
import { act, Profiler, useEffect } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import SessionWorkspace, { sessionViews } from './SessionWorkspace';
import { sessionApi, type Session } from '../utils/sessions';
import { harnessApi, slackApi, type Hosted } from '../utils/harness';
import FeaturesSettings from './FeaturesSettings';
import { featuresApi, useFeatures } from '../utils/features';
import { useSlack } from './SlackView';
import { createPlugin, pluginRegistry } from '../plugins';
import { journal } from '../journal';
import { savedView, useSessionsView } from '../sessionsView';
vi.mock('../utils/sessions', async importOriginal => ({ ...await importOriginal<object>(), sessionApi: { access: vi.fn(), enable: vi.fn(), disable: vi.fn(), snapshot: vi.fn(), journalSince: vi.fn(), detail: vi.fn(), control: vi.fn(), context: vi.fn() } }));
vi.mock('../utils/tauri', () => ({ isTauri: () => true, getAppVersion: vi.fn(async () => null), openExternal: vi.fn() }));
vi.mock('../utils/agent', () => ({ formatAge: () => 'just now' }));
// The Live view connects to the runner; these tests are about History.
vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { status: vi.fn(() => new Promise(() => {})), list: vi.fn(), listSince: vi.fn(), spawn: vi.fn(), agentReady: vi.fn() }, slackApi: { waiting: vi.fn() } }));
const session: Session = { id:'a',provider:'codex',parentId:null,name:'root',cwd:'/work/demo',title:'Fix CORE-123',model:'model-a',effort:'high',started:'2026-01-01T00:00:00Z',updated:'2026-01-01T00:00:00Z',modified:Date.now(),status:'working',usage:{input:100,cached:70,cacheWrite:0,output:20,reasoning:5},usageKnown:true,models:{},tools:{shell:2},tickets:['CORE-123'],memoryRefs:[],events:[{seq:1,at:'2026-01-01T00:00:00Z',kind:'assistant',text:'<script>untrusted()</script>',tool:null}],eventCount:1,malformedLines:0,source:'/fake/session.jsonl',turnId:'turn'};
// The journal's store is the app's one; each test starts from its first state
const fresh = journal.store.getState();
// Its views, as App's documentsPlugin contributes them
pluginRegistry.workbench.register({ id: 'sessions-views', name: 'Sessions views', required: true, setup: api => { for (const view of sessionViews) api.contribute('workbench:view', view); } });
const showView = (view: string) => useSessionsView.setState({ view });
let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve,0)); }); };
const button = (text: string) => [...host.querySelectorAll('button')].find(b => b.textContent?.trim().toLowerCase() === text) || [...host.querySelectorAll('button')].find(b => b.textContent?.toLowerCase().includes(text))!;
beforeEach(() => { vi.resetAllMocks(); journal.store.setState(fresh, true); showView('history'); Object.assign(globalThis,{IS_REACT_ACT_ENVIRONMENT:true});host=document.createElement('div');document.body.appendChild(host);root=createRoot(host);vi.mocked(sessionApi.access).mockResolvedValue(true);vi.mocked(sessionApi.snapshot).mockResolvedValue({sessions:[{...session,events:[]}],scannedFiles:1,pendingFiles:0,indexedAt:Date.now(),errors:[]});vi.mocked(sessionApi.detail).mockResolvedValue(session);
  // The stamped read answers with what `snapshot` gives, each time as changed
  let stamps = 0; vi.mocked(sessionApi.journalSince).mockImplementation(async () => ({ stamp: `s${++stamps}`, snapshot: await sessionApi.snapshot() }));
  vi.mocked(harnessApi.listSince).mockImplementation(async stamp => ({ stamp: 'live', sessions: stamp ? null : [] }));
  vi.mocked(harnessApi.list).mockResolvedValue([]);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });
describe('Sessions workspace', () => {
  it('reads the snapshot every minute while Live is shown, and every five seconds in Journal (MCR-139)', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      showView('live');
      await act(async () => root.render(<SessionWorkspace/>)); await flush();
      const reads = () => vi.mocked(sessionApi.journalSince).mock.calls.length;
      const first = reads();
      await act(async () => { vi.advanceTimersByTime(55_000); }); await flush();
      expect(reads()).toBe(first);
      await act(async () => { vi.advanceTimersByTime(5_000); }); await flush();
      expect(reads()).toBe(first + 1);
      // Journal: read at once, then every five seconds
      await act(async () => button('past').click()); await flush();
      const journal = reads();
      expect(journal).toBe(first + 2);
      await act(async () => { vi.advanceTimersByTime(5_000); }); await flush();
      expect(reads()).toBe(journal + 1);
    } finally { vi.useRealTimers(); }
  });

  it('takes the index again only when its content changed, and says which stamp it holds (MCR-141)', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      const full = await sessionApi.snapshot();
      let finish!: (answer: { stamp: string; snapshot: null }) => void;
      vi.mocked(sessionApi.journalSince).mockReset()
        .mockResolvedValueOnce({ stamp: 'a', snapshot: full })
        .mockReturnValue(new Promise(resolve => { finish = resolve; }));
      const commit = vi.fn();
      await act(async () => root.render(<Profiler id="journal" onRender={commit}><SessionWorkspace/></Profiler>)); await flush();
      expect(host.textContent).toContain('Fix CORE-123');
      commit.mockClear();
      await act(async () => { vi.advanceTimersByTime(5000); }); await flush();
      expect(commit).not.toHaveBeenCalled();
      await act(async () => finish({ stamp: 'a', snapshot: null }));
      // The second read names the stamp held; an answer without a snapshot keeps what is shown
      expect(vi.mocked(sessionApi.journalSince).mock.calls.map(c => c[0])).toEqual(['', 'a']);
      expect(vi.mocked(harnessApi.listSince).mock.calls.map(c => c[0])).toEqual(['', 'live']);
      expect(host.textContent).toContain('Fix CORE-123');
    } finally { vi.useRealTimers(); }
  });
  it('keeps unchanged rows when a Journal poll moves a changed session and removes another', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      const full = await sessionApi.snapshot();
      const second = { ...session, id: 'b', source: '/fake/b.jsonl', title: 'Another task', events: [] };
      const third = { ...session, id: 'c', source: '/fake/c.jsonl', title: 'Removed task', events: [] };
      vi.mocked(sessionApi.journalSince)
        .mockResolvedValueOnce({ stamp: 'a', snapshot: { ...full, sessions: [...full.sessions, second, third] } })
        .mockResolvedValueOnce({ stamp: 'b', snapshot: { ...full, sessions: [{ ...second, title: 'Changed task' }] }, positions: [0], removed: [third.source] });
      await act(async () => root.render(<SessionWorkspace/>)); await flush();
      expect(host.textContent).toContain(third.title);
      const detailReads = vi.mocked(sessionApi.detail).mock.calls.length;
      await act(async () => { vi.advanceTimersByTime(5000); }); await flush();
      expect(host.textContent).toContain('Fix CORE-123');
      expect(host.textContent).toContain('Changed task');
      expect(host.textContent).not.toContain(second.title);
      expect(host.textContent).not.toContain(third.title);
      expect(sessionApi.detail).toHaveBeenCalledTimes(detailReads);
    } finally { vi.useRealTimers(); }
  });
  it('opens on the Live view until Journal is chosen, and remembers the choice', async () => {
    localStorage.removeItem('agent-mcr.sessions.view');
    showView(savedView());
    await act(async () => root.render(<SessionWorkspace />)); await flush();
    expect(host.textContent).toContain('Open supervisor');
    // The journal stays mounted under Live (its snapshot names Live's sessions), hidden
    const journalView = () => host.querySelector('[data-view="history"]') as HTMLElement;
    expect(journalView().hidden).toBe(true);
    await act(async () => button('past').click()); await flush();
    expect(journalView().hidden).toBe(false);
    expect(journalView().textContent).toContain('Fix CORE-123');
    expect(localStorage.getItem('agent-mcr.sessions.view')).toBe('history');
  });
  it('renders actual session details as text and loads linked work only on request', async () => {
    await act(async () => root.render(<SessionWorkspace />)); await flush();
    expect(host.textContent).toContain('Fix CORE-123');expect(host.textContent).toContain('<script>untrusted()</script>');expect(host.querySelector('script')).toBeNull();
    await act(async () => button('linked work').click());expect(host.textContent).toContain('CORE-123');
    expect(host.querySelector('.sc-ticket-list button')).toBeNull();
  });
  it('draws a found session as the Live list does: an earlier one as mark, title and age', async () => {
    await act(async () => root.render(<SessionWorkspace />)); await flush();
    const row = host.querySelector('.ss-results .sc-session')!;
    expect(row.classList.contains('hs-item') && row.classList.contains('hs-resume')).toBe(true);
    expect(row.querySelector('strong')?.textContent?.trim()).toBe('Fix CORE-123');
    expect([...row.querySelectorAll('small')].map(e => e.textContent)).toEqual(['just now']);
    expect(row.querySelector('.hs-dot')).toBeNull();
    // Tokens, origin and the guessed state are in the tooltip, as the list keeps its detail
    expect(row.textContent).not.toMatch(/tokens|working|unknown/);
    expect(row.getAttribute('title')).toContain('120 tokens');
    expect(row.getAttribute('title')).toContain('working (inferred from the transcript)');
    expect(host.querySelector('.ss-dir .ss-dir-path')?.textContent).toContain('demo');
  });
  it('draws a found session that runs now as its Live row', async () => {
    const hosted: Hosted = { id: 'h1', pid: 42, argv: ['codex'], cwd: '/work/demo', started: 1, cols: 120, rows: 32, title: '', lastOutput: 1, exit: null, unread: 1,
      meta: { label: 'Codex', profile: 'codex', name: 'Parser fixer' }, harness: { profile: 'codex', state: 'waiting', agentSession: 'a', attention: { kind: 'permission', text: 'Approve the command?' } } as Hosted['harness'] };
    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: 'live', sessions: [hosted] });
    await act(async () => root.render(<SessionWorkspace/>)); await flush(); await flush();
    const row = host.querySelector('.ss-results .sc-session')!;
    expect(row.classList.contains('hs-resume')).toBe(false);
    expect(row.querySelector('.hs-dot.waiting')).not.toBeNull();
    expect(row.querySelector('strong')?.textContent?.trim()).toBe('Parser fixer');
    expect([...row.querySelectorAll('small')].map(e => e.textContent)).toEqual(['1 unread', 'Approve the command?']);
    // The name's own tooltip must not hide the detail the row left out
    expect(row.querySelector('strong')?.getAttribute('title')).toContain('120 tokens');
    // Selecting it still opens the conversation in the Journal
    await act(async () => (row as HTMLElement).click());
    expect(row.classList.contains('selected')).toBe(true);
  });
  it('shows an ended hosted conversation in Journal and selects the new session when resumed', async () => {
    const ended: Hosted = { id: 'old', pid: 42, argv: ['codex'], cwd: session.cwd, started: 1, cols: 120, rows: 32, title: '',
      exit: { code: 0, signal: null, at: 2 }, meta: { profile: 'codex' }, harness: { profile: 'codex', agentSession: session.id } as Hosted['harness'] };
    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: 'ended', sessions: [ended] });
    vi.mocked(harnessApi.spawn).mockResolvedValue({ ...ended, id: 'resumed', exit: null });
    const selected = vi.spyOn(pluginRegistry, 'emitEvent');
    try {
      await act(async () => root.render(<SessionWorkspace/>)); await flush();
      expect(host.querySelector('.ss-results .hs-resume')?.textContent).toContain(session.title);
      // The running service, asked before the continue (MCR-406 review r10)
      vi.mocked(harnessApi.status).mockResolvedValueOnce({ profiles: [{ id: 'codex' }] } as never);
      await act(async () => button('resume in live').click()); await flush();
      expect(harnessApi.spawn).toHaveBeenCalledWith('', '', 120, 32, session.id);
      // Live is shown, with the resumed session brought forward
      expect(useSessionsView.getState().view).toBe('live');
      expect(selected).toHaveBeenCalledWith('session:selected', { id: 'resumed' });
    } finally { selected.mockRestore(); }
  });
  it('a continue is not sent to an older service that does not start its agent (MCR-406 review r10)', async () => {
    const ended: Hosted = { id: 'old', pid: 42, argv: ['codex'], cwd: session.cwd, started: 1, cols: 120, rows: 32, title: '',
      exit: { code: 0, signal: null, at: 2 }, meta: { profile: 'codex' }, harness: { profile: 'codex', agentSession: session.id } as Hosted['harness'] };
    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: 'ended', sessions: [ended] });
    await act(async () => root.render(<SessionWorkspace/>)); await flush();
    vi.mocked(harnessApi.status).mockResolvedValueOnce({ legacyService: true, profiles: [{ id: 'claude' }] } as never);
    await act(async () => button('resume in live').click()); await flush();
    expect(harnessApi.agentReady).not.toHaveBeenCalled();
    expect(harnessApi.spawn).not.toHaveBeenCalled();
    expect(host.textContent).toContain('Codex is not started by the running harness service');
  });
  it('a continue whose agent is missing shows Live with its install panel instead (review 17904 P3-1)', async () => {
    const ended: Hosted = { id: 'old', pid: 42, argv: ['codex'], cwd: session.cwd, started: 1, cols: 120, rows: 32, title: '',
      exit: { code: 0, signal: null, at: 2 }, meta: { profile: 'codex' }, harness: { profile: 'codex', agentSession: session.id } as Hosted['harness'] };
    vi.mocked(harnessApi.listSince).mockResolvedValue({ stamp: 'ended', sessions: [ended] });
    const check = { checked: 'done' as const, shell: 'zsh', posix: true, agents: [] };
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check });
    const openMissing = vi.spyOn(useSessionsView.getState(), 'openMissing');
    try {
      await act(async () => root.render(<SessionWorkspace/>)); await flush();
      vi.mocked(harnessApi.status).mockResolvedValueOnce({ profiles: [{ id: 'codex' }] } as never);
      await act(async () => button('resume in live').click()); await flush();
      expect(harnessApi.agentReady).toHaveBeenCalledWith(session.provider, session.cwd);
      expect(harnessApi.spawn).not.toHaveBeenCalled();
      expect(openMissing).toHaveBeenCalledWith({ agent: session.provider, cwd: session.cwd, resume: session.id, check });
      expect(useSessionsView.getState().view).toBe('live');
    } finally { openMissing.mockRestore(); }
  });
  describe('a conversation that already runs in Live (MCR-865)', () => {
    const live: Hosted = { id: 'live-1', pid: 42, argv: ['codex'], cwd: session.cwd, started: 1, cols: 120, rows: 32, title: '',
      exit: null, meta: { profile: 'codex' }, harness: { profile: 'codex', agentSession: session.id } as Hosted['harness'] };
    const over: Hosted = { ...live, id: 'old', exit: { code: 0, signal: null, at: 2 } };
    const resume = async () => {
      await act(async () => root.render(<SessionWorkspace/>)); await flush();
      vi.mocked(harnessApi.status).mockResolvedValueOnce({ profiles: [{ id: 'codex' }] } as never);
      await act(async () => button('resume in live').click()); await flush();
    };
    it('is opened there: no second session, no check of its agent, no error', async () => {
      // The page's own list is older: only the read made for the resume names it
      vi.mocked(harnessApi.list).mockResolvedValue([over, live]);
      vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check: { checked: 'done', shell: 'zsh', posix: true, agents: [] } });
      vi.mocked(harnessApi.spawn).mockRejectedValue('refused');
      const selected = vi.spyOn(pluginRegistry, 'emitEvent');
      try {
        await resume();
        expect(useSessionsView.getState()).toMatchObject({ view: 'live', focus: { id: 'live-1' } });
        expect(selected).toHaveBeenCalledWith('session:selected', { id: 'live-1' });
        expect(selected.mock.calls.filter(([name]) => name === 'session:started')).toEqual([]);
        expect(harnessApi.spawn).not.toHaveBeenCalled();
        expect(harnessApi.agentReady).not.toHaveBeenCalled();
        expect(host.textContent).not.toContain('refused');
      } finally { selected.mockRestore(); }
    });
    it('is opened when it started between the check and the refusal', async () => {
      vi.mocked(harnessApi.spawn).mockImplementation(async () => { vi.mocked(harnessApi.list).mockResolvedValue([live]); throw 'refused'; });
      await resume();
      expect(harnessApi.spawn).toHaveBeenCalledTimes(1);
      expect(useSessionsView.getState()).toMatchObject({ view: 'live', focus: { id: 'live-1' } });
      expect(host.textContent).not.toContain('refused');
    });
    it.each([['no session runs it', async () => [over, { ...live, harness: { ...live.harness!, agentSession: 'another' } }]], ['the list cannot be read', async () => { throw new Error('no list'); }]] as const)('a refusal keeps its own reason when %s', async (_, list) => {
      useSessionsView.setState({ focus: undefined });
      vi.mocked(harnessApi.list).mockImplementation(list);
      vi.mocked(harnessApi.spawn).mockRejectedValue('A Unit conversation cannot resume outside its run');
      await resume();
      expect(harnessApi.spawn).toHaveBeenCalledTimes(1);
      expect(host.textContent).toContain('A Unit conversation cannot resume outside its run');
      expect(host.textContent).not.toContain('no list');
      expect(useSessionsView.getState().view).toBe('history');
      expect(useSessionsView.getState().focus).toBeUndefined();
    });
    // Both views as the app mounts them: Live keeps its install panel while Past is shown (review of 7122d3ec)
    describe('and Live still shows an install panel', () => {
      const check = { checked: 'done' as const, shell: 'zsh', posix: true, agents: [] };
      const panel = (name: string) => host.querySelector(`[aria-label="Install ${name}"]`);
      const again = async () => {
        showView('history'); await flush();
        vi.mocked(harnessApi.status).mockResolvedValueOnce({ profiles: [{ id: 'codex' }] } as never);
        await act(async () => button('resume in live').click()); await flush();
      };
      it.each([
        ['already runs', () => { vi.mocked(harnessApi.list).mockResolvedValue([live]); }],
        ['is started now', () => { vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check }); vi.mocked(harnessApi.spawn).mockResolvedValue(live); }],
      ] as const)('the panel of an earlier try goes when the conversation %s', async (_, then) => {
        vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: false, check });
        await resume();
        expect(panel('Codex')).not.toBeNull();
        then();
        const selected = vi.spyOn(pluginRegistry, 'emitEvent');
        try {
          await again();
          expect(selected).toHaveBeenCalledWith('session:selected', { id: 'live-1' });
          expect(panel('Codex')).toBeNull();
        } finally { selected.mockRestore(); }
      });
      it.each([['another conversation', 'other'], ['a new session', '']])('the panel for %s stays', async (_, of) => {
        await act(async () => root.render(<SessionWorkspace/>)); await flush();
        await act(async () => useSessionsView.getState().openMissing({ agent: 'claude', cwd: session.cwd, resume: of, check })); await flush();
        expect(panel('Claude Code')).not.toBeNull();
        vi.mocked(harnessApi.list).mockResolvedValue([live]);
        const selected = vi.spyOn(pluginRegistry, 'emitEvent');
        try {
          await again();
          expect(selected).toHaveBeenCalledWith('session:selected', { id: 'live-1' });
          expect(panel('Claude Code')).not.toBeNull();
        } finally { selected.mockRestore(); }
      });
    });
  });
  it('mounts the global overlays only while Sessions is shown, so their keys stay free over Documents', async () => {
    const onKey = vi.fn();
    function Overlay() { useEffect(() => { window.addEventListener('keydown', onKey); return () => window.removeEventListener('keydown', onKey); }, []); return <div data-overlay="test"/>; }
    pluginRegistry.register(createPlugin({ id: 'test-overlay', name: 'Test overlay', setup(api) { api.registerGlobalOverlay({ id: 'test-overlay', render: () => <Overlay key="test-overlay"/> }); } }));
    const cmdS = () => window.dispatchEvent(new KeyboardEvent('keydown', { key: 's', metaKey: true, cancelable: true }));
    try {
      await act(async () => root.render(<SessionWorkspace active={false} />)); await flush();
      expect(host.querySelector('[data-overlay]')).toBeNull();
      await act(async () => { cmdS(); });
      expect(onKey).not.toHaveBeenCalled();
      // The built-in command panel is one of them: Cmd+S over Documents is Save, not the palette
      expect(document.querySelector('.cmd-panel, [role="dialog"]')).toBeNull();
      await act(async () => root.render(<SessionWorkspace active />)); await flush();
      expect(host.querySelector('[data-overlay]')).not.toBeNull();
      await act(async () => { window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a' })); });
      expect(onKey).toHaveBeenCalledTimes(1);
      await act(async () => root.render(<SessionWorkspace active={false} />)); await flush();
      expect(host.querySelector('[data-overlay]')).toBeNull();
    } finally { pluginRegistry.unregister('test-overlay'); }
  });
  it('draws a plugin’s view between Live and the Journal, active while it is shown', async () => {
    const shown = vi.fn();
    pluginRegistry.register(createPlugin({ id: 'test-view', name: 'Test view', setup(api) { api.registerTopTab({ id: 'notes', label: 'Notes', icon: null, render: ({ active }) => { shown(active); return <p data-notes/>; } }); } }));
    try {
      await act(async () => root.render(<SessionWorkspace />)); await flush();
      const options = [...document.querySelectorAll('[aria-label="Sessions view"] [class*="segmented__option"]')].map(o => o.textContent?.trim());
      expect(options).toEqual(['Live', 'Notes', 'Past']);
      expect(host.querySelector('[data-notes]')).toBeNull();
      await act(async () => button('notes').click()); await flush();
      expect(host.querySelector('[data-notes]')).not.toBeNull();
      expect(shown).toHaveBeenLastCalledWith(true);
      expect(useSessionsView.getState().view).toBe('notes');
    } finally { pluginRegistry.unregister('test-view'); }
  });
  it('does not read transcripts before access is enabled', async () => {
    vi.mocked(sessionApi.access).mockResolvedValue(false);
    await act(async () => root.render(<SessionWorkspace />));await flush();expect(host.textContent).toContain('Enable session access');expect(sessionApi.snapshot).not.toHaveBeenCalled();
  });
});

describe('the Integrations tab', () => {
  const slack = (on: boolean) => useFeatures.setState({ status: { preset: on ? 'alpha' : 'stable', chosen: true, features: [{ id: 'slack', channel: 'alpha', label: 'Slack', summary: '', on, inUse: false, own: null }] } });
  afterEach(() => useFeatures.setState({ status: null }));

  it('waits for Slack status before replacing a saved selection and returns to Live on disable', async () => {
    useSessionsView.getState().show('slack');
    await act(async () => root.render(<SessionWorkspace/>)); await flush();
    expect(button('integrations')).toBeUndefined();
    expect(savedView()).toBe('slack');
    expect(host.textContent).toContain('Waiting for Slack settings');
    expect(host.querySelector('[data-view="live"]:not([hidden])')).toBeNull();
    await act(async () => slack(true)); await flush();
    expect(button('integrations').textContent).toContain('Experimental');
    expect(host.querySelector('[data-view="slack"]:not([hidden])')).not.toBeNull();
    await act(async () => slack(false)); await flush();
    expect(button('integrations')).toBeUndefined();
    expect(host.querySelector('[data-view="live"]:not([hidden])')).not.toBeNull();
    expect(savedView()).toBe('live');
  });

  it('keeps a connected Slack account out of Stable unless explicitly requested', async () => {
    vi.mocked(slackApi.waiting).mockResolvedValue(0);
    const connected = (own: boolean | null) => useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'slack', channel: 'alpha', label: 'Slack', summary: '', on: true, inUse: true, own }] } });
    useSessionsView.getState().show('slack');
    connected(null);
    const read = vi.spyOn(featuresApi, 'status').mockResolvedValue(useFeatures.getState().status!);
    const write = vi.spyOn(featuresApi, 'set').mockImplementation(async () => {
      connected(true);
      return useFeatures.getState().status!;
    });
    await act(async () => root.render(<><SessionWorkspace/><FeaturesSettings/></>)); await flush();
    expect(savedView()).toBe('live');
    expect([...host.querySelectorAll('button')].some(b => b.textContent?.startsWith('Integrations'))).toBe(false);
    expect(slackApi.waiting).not.toHaveBeenCalled();
    await act(async () => button('show integrations tab').click()); await flush();
    expect(write).toHaveBeenCalledWith({ id: 'slack', on: true });
    read.mockRestore();
    write.mockRestore();
    expect(button('show integrations tab')).toBeUndefined();
    expect(button('integrations')).toBeDefined();
  });

  it('restores Live when the first response disables Slack', async () => {
    useSessionsView.getState().show('slack');
    slack(false);
    await act(async () => root.render(<SessionWorkspace/>)); await flush();
    expect(savedView()).toBe('live');
    expect(button('integrations')).toBeUndefined();
    expect(slackApi.waiting).not.toHaveBeenCalled();
  });

  it('asks Slack what waits only while Slack is on', async () => {
    vi.mocked(slackApi.waiting).mockResolvedValue(0);
    slack(false);
    await act(async () => root.render(<SessionWorkspace/>)); await flush();
    expect(button('integrations')).toBeUndefined();
    expect(slackApi.waiting).not.toHaveBeenCalled();
    await act(async () => slack(true)); await flush();
    expect(slackApi.waiting).toHaveBeenCalled();
  });

  it('shows no count while Slack is off, also one a late reply writes after it was switched off', async () => {
    vi.mocked(slackApi.waiting).mockResolvedValue(3);
    slack(true);
    await act(async () => root.render(<SessionWorkspace/>)); await flush();
    expect(host.querySelector('.hs-slack-badge')?.textContent).toBe('3');
    await act(async () => slack(false)); await flush();
    // A pane's status that was on its way when Slack went off
    await act(async () => useSlack.setState({ waiting: 3 }));
    expect(host.querySelector('.hs-slack-badge')).toBeNull();
  });
});

it('waits for explicit Units support and returns passively to Live when disabled', async () => {
  vi.mocked(slackApi.waiting).mockResolvedValue(0);
  const units = (on: boolean) => useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [
    { id: 'work-units', label: 'Agent Units', summary: '', channel: 'alpha', on, own: null, inUse: false },
  ] } });
  try {
    useFeatures.setState({ status: null });
    useSessionsView.getState().show('units');
    await act(async () => root.render(<SessionWorkspace/>)); await flush();
    expect(button('units')).toBeUndefined();
    expect(savedView()).toBe('units');
    await act(async () => units(true)); await flush();
    expect(button('units').textContent).toContain('Experimental');
    expect(host.querySelector('[data-view="units"]:not([hidden])')).not.toBeNull();
    await act(async () => units(false)); await flush();
    expect(button('units')).toBeUndefined();
    expect(host.querySelector('[data-view="units"]')).toBeNull();
    expect(savedView()).toBe('live');
    expect(useSessionsView.getState().passive).toBe(true);
  } finally { useFeatures.setState({ status: null }); }
});
