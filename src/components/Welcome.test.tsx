// @vitest-environment happy-dom
import { StrictMode, act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { EarlierOffer, INSTALL, Welcome, earlierOfferShown, nextWelcome, welcomeStep, type Consent } from './Welcome';
import { AGENTS_CHECKED, DEFAULT_LIVE_LIST, harnessApi, type AgentCheck, type HarnessStatus } from '../utils/harness';
import { pickDirectory } from '../utils/tauri';
import { sessionApi } from '../utils/sessions';
import { journal } from '../journal';
import { useStore } from '../store';
import { featuresApi, useFeatures, type FeaturesStatus } from '../utils/features';

const platform = vi.hoisted(() => ({ value: 'macos' }));
vi.mock('../utils/platform', async importOriginal => ({ ...await importOriginal<object>(), get PLATFORM() { return platform.value; } }));
vi.mock('../utils/harness', async importOriginal => ({
  ...await importOriginal<object>(),
  harnessApi: { agentCheck: vi.fn(), askNotifications: vi.fn(), allowBackground: vi.fn(), copyText: vi.fn() },
}));
vi.mock('../utils/tauri', () => ({ isTauri: () => true, pickDirectory: vi.fn() }));
vi.mock('../utils/sessions', async importOriginal => { const real = await importOriginal<typeof import('../utils/sessions')>(); return { ...real, sessionApi: { ...real.sessionApi, enable: vi.fn() } }; });

const profile = (id: string, label: string) => ({ id, label, command: id, canSupervise: id !== 'shell', taskTracking: id !== 'shell' });
const status: HarnessStatus = { runner: { protocol: 1, pid: 7, version: '0.2.0', exe: '/x' }, profiles: [profile('claude', 'Claude Code'), profile('codex', 'Codex'), profile('shell', 'Terminal')], home: '/Users/me', supervisorAgent: 'claude' };
const checked = (claude: boolean, codex: boolean, more: Partial<AgentCheck> = {}): AgentCheck => ({
  checked: 'done', shell: 'zsh', posix: true,
  agents: [
    { id: 'claude', path: claude ? '/Users/me/.local/bin/claude' : null, function: false, version: claude ? '2.1.326' : null },
    { id: 'codex', path: codex ? '/opt/homebrew/bin/codex' : null, function: false, version: codex ? '0.172.0' : null },
  ],
  ...more,
});

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const card = () => host.querySelector('[aria-label="Welcome"]') as HTMLElement | null;
const button = (label: string) => [...host.querySelectorAll('button')].find(b => b.textContent === label) as HTMLButtonElement | undefined;
const labels = () => [...(card()?.querySelectorAll('button') ?? [])].map(b => b.textContent);
const progress = () => useStore.getState().liveList.welcome;
const calls = { allowed: vi.fn(), folder: vi.fn(), start: vi.fn() };
const show = async (consent: Consent, sessions: boolean | null = null, starting = false) => {
  await act(async () => root.render(<Welcome consent={consent} sessions={sessions} status={consent === 'allowed' ? status : null} starting={starting} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start}/>));
  await flush();
};

beforeEach(() => {
  vi.resetAllMocks();
  platform.value = 'macos';
  useStore.setState({ liveList: DEFAULT_LIVE_LIST });
  vi.mocked(harnessApi.askNotifications).mockResolvedValue();
  vi.mocked(harnessApi.copyText).mockResolvedValue();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

describe('the steps, from what Live knows', () => {
  it('keeps the progress the design names (17744 section 2)', () => {
    // This build never showed the card
    expect(nextWelcome(undefined, 'new', null)).toBe('shown');
    expect(nextWelcome(undefined, 'allowed', true)).toBe('done');
    expect(nextWelcome(undefined, 'allowed', false)).toBe('done');
    expect(nextWelcome(undefined, 'stopped', null)).toBe('done');
    expect(nextWelcome(undefined, null, null)).toBeUndefined();
    // Shown: only a session ends it
    expect(nextWelcome('shown', 'allowed', false)).toBeUndefined();
    expect(nextWelcome('shown', 'allowed', null)).toBeUndefined();
    expect(nextWelcome('shown', 'allowed', true)).toBe('done');
    expect(nextWelcome('done', 'new', null)).toBeUndefined();
  });

  it('shows the question while unanswered, step 2 only to a new person and the stopped gate after a stop', () => {
    expect(welcomeStep('new', undefined, null)).toBe('consent');
    expect(welcomeStep('new', 'done', null)).toBe('consent');
    expect(welcomeStep('stopped', 'shown', null)).toBe('stopped');
    expect(welcomeStep('allowed', 'shown', false)).toBe('start');
    expect(welcomeStep('allowed', 'shown', null)).toBeNull();
    expect(welcomeStep('allowed', 'shown', true)).toBeNull();
    expect(welcomeStep('allowed', 'done', false)).toBeNull();
    expect(welcomeStep(null, 'shown', false)).toBeNull();
  });

  it('asks a new install which features to offer between the question and step 2, and nobody else', () => {
    expect(welcomeStep('allowed', 'shown', false, false)).toBe('features');
    expect(welcomeStep('allowed', 'shown', true, false)).toBe('features');
    expect(welcomeStep('allowed', 'shown', false, true)).toBe('start');
    // Not known yet, or an install that finished the card: never asked here
    expect(welcomeStep('allowed', 'shown', false, null)).toBe('start');
    expect(welcomeStep('allowed', 'done', false, false)).toBeNull();
    expect(welcomeStep('new', 'shown', null, false)).toBe('consent');
  });
});

describe('the card', () => {
  it('consent new, check running: looking for the agents, and Allow can be pressed', async () => {
    vi.mocked(harnessApi.agentCheck).mockReturnValue(new Promise(() => {}));
    await show('new');
    expect(card()!.querySelector('strong')!.textContent).toBe('Run your coding agents here');
    expect(card()!.textContent).toContain('On this Mac: looking for Claude Code, Codex, Qwen Code, Antigravity and OpenCode…');
    expect(card()!.textContent).toContain('They keep working when you close this window, and the list shows which one waits for you.');
    expect(card()!.textContent).toContain('To keep them running, Agent MCR starts two helper processes of its own. They start only when you allow it and stop by themselves ten minutes after your last session ends. macOS will show a "Background Items Added" notice for them.');
    expect(card()!.textContent).not.toContain('network');
    expect(card()!.textContent).toContain('You can change this later in Settings → Harnesses → Background processes.');
    expect(button('Allow and continue…')!.disabled).toBe(false);
    expect(progress()).toBe('shown');
    expect(harnessApi.agentCheck).toHaveBeenCalledTimes(1);
  });

  it('consent new, both found: each with its version, the path in the tooltip', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, true));
    await show('new');
    const line = card()!.querySelector('.hs-welcome-here') as HTMLElement;
    expect(line.textContent).toBe('On this Mac: ✓ Claude Code 2.1.326 · ✓ Codex 0.172.0 · ✗ Qwen Code not found · ✗ Antigravity not found · ✗ OpenCode not found');
    expect((line.querySelector('.hs-welcome-found') as HTMLElement).title).toBe('/Users/me/.local/bin/claude');
  });

  // Owner, 10 Dec 2026 (MCR-406): the card checks every agent, so an agy alone is an agent found
  it('an agy alone is an agent found: no install help', async () => {
    const onlyAgy = checked(false, false);
    onlyAgy.agents.push({ id: 'qwen', path: null, function: false, version: null }, { id: 'antigravity', path: '/opt/homebrew/bin/agy', function: false, version: '1.5.25' });
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(onlyAgy);
    await show('new');
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toBe('On this Mac: ✗ Claude Code not found · ✗ Codex not found · ✗ Qwen Code not found · ✓ Antigravity 1.5.25 · ✗ OpenCode not found');
    await show('allowed', false);
    expect(card()!.querySelector('strong')!.textContent).not.toContain('found');
  });

  // Review r20, 2: a check Settings → Agents completed is the card's answer too, as it is Live's menus'
  it('takes the answer of a check Settings completed', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, false));
    await show('new');
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toContain('✗ Codex not found');
    await act(async () => { window.dispatchEvent(new CustomEvent(AGENTS_CHECKED, { detail: checked(true, true) })); }); await flush();
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toContain('✓ Codex 0.172.0');
    expect(harnessApi.agentCheck).toHaveBeenCalledTimes(1);
  });

  // Review r21: an older request of the card's own never overwrites a newer answer from Settings
  it('keeps a newer answer over an older request that finishes after it', async () => {
    let late: (c: AgentCheck) => void = () => {};
    vi.mocked(harnessApi.agentCheck).mockReturnValue(new Promise(r => { late = r; }));
    await show('new');
    await act(async () => { window.dispatchEvent(new CustomEvent(AGENTS_CHECKED, { detail: checked(true, true, { order: 2 }) })); }); await flush();
    await act(async () => late(checked(true, false, { order: 1 }))); await flush();
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toContain('✓ Codex 0.172.0');
  });

  // Review r23, 2: Settings' answer to an earlier question, arriving after the card's later one, is not taken
  it('keeps its later answer over Settings\' earlier one that arrives after it', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, true, { order: 5 }));
    await show('new');
    await act(async () => { window.dispatchEvent(new CustomEvent(AGENTS_CHECKED, { detail: checked(true, false, { order: 4 }) })); }); await flush();
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toContain('✓ Codex 0.172.0');
  });

  // Review r22, 5: a request that fails after Settings' answer leaves that answer
  it('keeps a newer answer over an older request that fails after it', async () => {
    let fail: (e: Error) => void = () => {};
    vi.mocked(harnessApi.agentCheck).mockReturnValue(new Promise((_, reject) => { fail = reject; }));
    await show('new');
    await act(async () => { window.dispatchEvent(new CustomEvent(AGENTS_CHECKED, { detail: checked(true, true) })); }); await flush();
    await act(async () => fail(new Error('gone'))); await flush();
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toContain('✓ Codex 0.172.0');
  });

  // Review r22, 1: the card's own check found nothing, Live's newer list has Codex: the starts show, not the install help
  it('shows the starts when Live finds an agent the card did not', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(false, false));
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await act(async () => root.render(<Welcome consent="allowed" sessions={false} status={status} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} offered={['codex']}/>));
    await flush();
    expect(card()!.textContent).not.toContain('found');
    await act(async () => button('Choose folder…')!.click()); await flush();
    expect(labels()).toEqual(['Change…', 'Start Codex', 'Open a terminal']);
  });

  // Review r23, 1: the card found Codex, Live's newer list has none: the install help shows, not a terminal alone
  it('shows the install help when Live no longer finds the agent the card found', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(false, true));
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await act(async () => root.render(<Welcome consent="allowed" sessions={false} status={status} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} offered={[]}/>));
    await flush();
    expect(card()!.querySelector('strong')!.textContent).toContain('found');
    expect(button('Check again')).toBeDefined();
  });

  // Review r24, 1: the card's own check timed out, Live's sure list is empty: the install help shows all the same
  it('shows the install help on Live\'s empty list when its own check timed out', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ checked: 'timeout', shell: 'zsh', posix: true, agents: [] });
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await act(async () => root.render(<Welcome consent="allowed" sessions={false} status={status} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} offered={[]}/>));
    await flush();
    expect(card()!.querySelector('strong')!.textContent).toContain('found');
    expect(button('Check again')).toBeDefined();
  });

  // Review r25, 1: Windows with no answer of the card's own gets each vendor's guide, never macOS's commands
  it('gives Windows the vendor guides when its own check gave nothing', async () => {
    platform.value = 'windows';
    vi.mocked(harnessApi.agentCheck).mockRejectedValue(new Error('gone'));
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await act(async () => root.render(<Welcome consent="allowed" sessions={false} status={status} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} offered={[]}/>));
    await flush();
    expect(card()!.textContent).not.toContain('brew');
    expect(card()!.textContent).not.toContain('curl');
    expect(card()!.querySelectorAll('.hs-welcome-install a').length).toBeGreaterThan(0);
  });

  // Review r26, 1: Linux too gets the vendor guides, never macOS's brew lines
  it('gives Linux the vendor guides when its own check gave nothing', async () => {
    platform.value = 'linux';
    vi.mocked(harnessApi.agentCheck).mockRejectedValue(new Error('gone'));
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await act(async () => root.render(<Welcome consent="allowed" sessions={false} status={status} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} offered={[]}/>));
    await flush();
    expect(card()!.textContent).not.toContain('brew');
    expect(card()!.querySelectorAll('.hs-welcome-install a').length).toBeGreaterThan(0);
  });

  // Review r26, 2: Live could not tell (a PATH that depends on the folder) and offers every agent: so does the card
  it('offers every start when Live could not tell, before its own check answers', async () => {
    vi.mocked(harnessApi.agentCheck).mockReturnValue(new Promise(() => {}));
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await act(async () => root.render(<Welcome consent="allowed" sessions={false} status={status} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} offered="any"/>));
    await flush();
    await act(async () => button('Choose folder…')!.click()); await flush();
    expect(labels()).toEqual(['Change…', 'Start Claude Code', 'Start Codex', 'Open a terminal']);
    expect(card()!.textContent).not.toContain('Looking for');
  });

  // Review r25, 2: Live's list came first, the card's own check is still out: the starts show from Live's
  it('shows the starts from Live\'s list before its own check answers', async () => {
    vi.mocked(harnessApi.agentCheck).mockReturnValue(new Promise(() => {}));
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await act(async () => root.render(<Welcome consent="allowed" sessions={false} status={status} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} offered={['codex']}/>));
    await flush();
    await act(async () => button('Choose folder…')!.click()); await flush();
    expect(labels()).toEqual(['Change…', 'Start Codex', 'Open a terminal']);
    expect(card()!.textContent).not.toContain('Looking for');
  });

  // Review r24, 2: a failed retry shows "could not check" but keeps the highest order: the oldest answer never returns
  it('keeps question order across a failed retry', async () => {
    let first: (c: AgentCheck) => void = () => {};
    vi.mocked(harnessApi.agentCheck).mockReturnValueOnce(new Promise(r => { first = r; })).mockRejectedValueOnce(new Error('gone'));
    const render = (installed: number) => act(async () => root.render(<Welcome consent="new" sessions={null} status={null} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} installed={installed}/>));
    await render(0); await flush();
    await act(async () => { window.dispatchEvent(new CustomEvent(AGENTS_CHECKED, { detail: checked(true, false, { order: 2 }) })); }); await flush();
    await render(1); await flush();
    await act(async () => first(checked(true, true, { order: 1 }))); await flush();
    expect(card()!.textContent).not.toContain('✓ Codex');
  });

  // Review r24, 3: StrictMode's replay runs the cleanup first; the card still takes its own answers
  it('takes its own answers under StrictMode', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, true));
    await act(async () => root.render(<StrictMode><Welcome consent="new" sessions={null} status={null} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start}/></StrictMode>));
    await flush();
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toContain('✓ Codex 0.172.0');
  });

  // Review r21: Live's list, kept current on focus, after an install and after Settings' check, decides the starts
  it('starts what Live offers', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, true));
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await act(async () => root.render(<Welcome consent="allowed" sessions={false} status={status} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} offered={['claude']}/>));
    await flush();
    await act(async () => button('Choose folder…')!.click()); await flush();
    expect(labels()).toEqual(['Change…', 'Start Claude Code', 'Open a terminal']);
  });

  it('tells the start menus when a check answered (MCR-406 review r2)', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, false));
    const onChecked = vi.fn();
    await act(async () => root.render(<Welcome consent="new" sessions={null} status={null} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} onChecked={onChecked}/>));
    await flush();
    expect(onChecked).toHaveBeenCalledTimes(1);
  });

  it('links the install guide of an agent it has no command for', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(false, false));
    await show('new');
    await show('allowed', false);
    const guide = [...card()!.querySelectorAll('a')].find(a => a.getAttribute('href') === 'https://opencode.ai/docs/');
    expect(guide).toBeTruthy();
  });

  it('consent new, none found: two crosses, and step 2 after consent is the install help', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(false, false));
    await show('new');
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toBe('On this Mac: ✗ Claude Code not found · ✗ Codex not found · ✗ Qwen Code not found · ✗ Antigravity not found · ✗ OpenCode not found');
    await show('allowed', false);
    expect(card()!.querySelector('strong')!.textContent).toBe('No Claude Code, Codex, Qwen Code, Antigravity or OpenCode found');
    // The check is not asked again for step 2
    expect(harnessApi.agentCheck).toHaveBeenCalledTimes(1);
  });

  it('an answer that depends on the folder is no answer: step 2 offers every agent, not the install help (review r6, 4)', async () => {
    // PATH holds node_modules/.bin: OpenCode may be in the project only
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ ...checked(false, false), byFolder: true });
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    await show('new');
    // The consent card says per project, not "not found" (review r7, 3)
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).toContain('? OpenCode: per project');
    expect(card()!.querySelector('.hs-welcome-here')!.textContent).not.toContain('not found');
    await show('allowed', false);
    expect(card()!.querySelector('strong')!.textContent).not.toContain('found');
    await act(async () => button('Choose folder…')!.click()); await flush();
    expect(labels()).toEqual(['Change…', 'Start Claude Code', 'Start Codex', 'Open a terminal']);
  });

  it('consent new, check unfinished: says so, and step 2 offers every enabled agent', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ checked: 'timeout', shell: 'zsh', posix: true, agents: [] });
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    await show('new');
    expect(card()!.textContent).toContain('On this Mac: could not check. Your shell did not answer within 4 seconds.');
    await show('allowed', false);
    await act(async () => button('Choose folder…')!.click()); await flush();
    expect(labels()).toEqual(['Change…', 'Start Claude Code', 'Start Codex', 'Open a terminal']);
    expect(card()!.textContent).toContain('Agent MCR could not check which agents are installed. If the one you start is missing, its terminal says so.');
  });

  it('allow, dialog cancelled: the card stays and nothing is asked of macOS', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, false));
    vi.mocked(harnessApi.allowBackground).mockResolvedValue(false);
    await show('new');
    await act(async () => button('Allow and continue…')!.click()); await flush();
    expect(harnessApi.allowBackground).toHaveBeenCalledTimes(1);
    expect(harnessApi.askNotifications).not.toHaveBeenCalled();
    expect(calls.allowed).not.toHaveBeenCalled();
    expect(card()!.querySelector('strong')!.textContent).toBe('Run your coding agents here');
  });

  it('allow, dialog allowed: macOS is asked once, then the notification line and Choose folder', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, false));
    vi.mocked(harnessApi.allowBackground).mockResolvedValue(true);
    await show('new');
    await act(async () => button('Allow and continue…')!.click()); await flush();
    expect(harnessApi.askNotifications).toHaveBeenCalledTimes(1);
    expect(calls.allowed).toHaveBeenCalledTimes(1);
    await show('allowed', false);
    expect(card()!.textContent).toContain('Next, macOS asks whether Agent MCR may send notifications. It sends one when a session needs you or reports that it finished.');
    expect(card()!.querySelector('strong')!.textContent).toBe('Start your first session');
    expect(card()!.textContent).toContain('Choose the project folder the agent should work in.');
    expect(button('Choose folder…')).toBeDefined();
  });

  it('outside macOS: no notification question and no line', async () => {
    platform.value = 'linux';
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, false));
    vi.mocked(harnessApi.allowBackground).mockResolvedValue(true);
    await show('new');
    expect(card()!.textContent).toContain('On this computer:');
    expect(card()!.textContent).not.toContain('Background Items Added');
    await act(async () => button('Allow and continue…')!.click()); await flush();
    expect(harnessApi.askNotifications).not.toHaveBeenCalled();
    await show('allowed', false);
    expect(card()!.textContent).not.toContain('notifications');
  });

  it('folder chosen: a button for each agent found and enabled, a terminal always', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, false));
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await show('allowed', false);
    await act(async () => button('Choose folder…')!.click()); await flush();
    expect(calls.folder).toHaveBeenCalledWith('/Users/me/work/app');
    expect(card()!.querySelector('.hs-welcome-folder b')!.textContent).toBe('~/work/app');
    expect(labels()).toEqual(['Change…', 'Start Claude Code', 'Open a terminal']);
    expect(card()!.textContent).toContain('The agent asks whether you trust this folder, and the first time asks you to sign in. Answer in its terminal, which opens on the right.');
    await act(async () => button('Start Claude Code')!.click());
    expect(calls.start).toHaveBeenCalledWith('claude', '/Users/me/work/app');
    await act(async () => button('Open a terminal')!.click());
    expect(calls.start).toHaveBeenLastCalledWith('shell', '/Users/me/work/app');
  });

  it('no agent found, with the table: Install for me runs its command by id, the rest are copied, and a finished install checks again (MCR-281)', async () => {
    const offer = (id: string, agent: string, line: string, needs: 'brew' | 'npm' | 'curl' | null, ready: boolean, runs = true) => ({ id, agent, line, needs, runs, note: '', docs: 'https://example.invalid', ready });
    const installs = [
      offer('claude-native', 'claude', 'curl -fsSL https://claude.ai/install.sh | bash', 'curl', true),
      offer('claude-brew', 'claude', 'brew install --cask claude-code', 'brew', false),
      offer('codex-brew', 'codex', 'brew install --cask codex', 'brew', false),
      offer('codex-npm', 'codex', 'npm install -g @openai/codex', 'npm', true),
      offer('codex-script', 'codex', 'curl -fsSL https://chatgpt.com/codex/install.sh | sh', 'curl', true, false),
      offer('qwen-brew', 'qwen', 'brew install qwen-code', 'brew', false),
      offer('qwen-npm', 'qwen', 'npm install -g @qwen-code/qwen-code@latest', 'npm', true),
    ];
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(false, false, { installs }));
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    const install = vi.fn();
    const render = (installed: number) => root.render(<Welcome consent="allowed" sessions={false} status={status} starting={false} onAllowed={calls.allowed} onFolder={calls.folder} onStart={calls.start} installed={installed} onInstall={install}/>);
    await act(async () => render(0)); await flush();
    const items = [...card()!.querySelectorAll('.hs-welcome-install li')].map(li => li.textContent);
    expect(items[0]).toBe('Claude Code: curl -fsSL https://claude.ai/install.sh | bash Install for me Copy or brew install --cask claude-code Copy');
    // Codex: npm is there, brew is not; the standalone script is only copied
    expect(items[1]).toBe('Codex: npm install -g @openai/codex Install for me Copy or brew install --cask codex Copy or curl -fsSL https://chatgpt.com/codex/install.sh | sh Copy');
    // Qwen Code (MCR-285): the same rule, npm before a Homebrew that is not there
    expect(items[2]).toBe('Qwen Code: npm install -g @qwen-code/qwen-code@latest Install for me Copy or brew install qwen-code Copy');
    const runs = [...card()!.querySelectorAll('.hs-welcome-install button')].filter(b => b.textContent === 'Install for me') as HTMLButtonElement[];
    await act(async () => runs[1].click());
    expect(install).toHaveBeenCalledWith('codex-npm');
    expect(harnessApi.agentCheck).toHaveBeenCalledTimes(1);
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(false, true, { installs }));
    await act(async () => render(1)); await flush();
    expect(harnessApi.agentCheck).toHaveBeenCalledTimes(2);
    expect(card()!.querySelector('strong')!.textContent).toBe('Start your first session');
  });

  it('no agent found: copies the vendors\' commands, checks again, and can open a terminal instead', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(false, false));
    vi.mocked(pickDirectory).mockResolvedValue('/Users/me/work/app');
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await show('allowed', false);
    expect(card()!.textContent).toContain('Agent MCR runs the coding agents you install yourself. Install one in Terminal, then click Check again:');
    expect(card()!.textContent).toContain(`(or ${INSTALL.claudeBrew})`);
    expect(card()!.textContent).toContain('Using Claude Desktop? It does not add the claude command. Install Claude Code and sign in with the same Claude account.');
    expect(card()!.querySelector('.hs-welcome-shell')).toBeNull();
    const copies = [...card()!.querySelectorAll('.hs-welcome-install button')] as HTMLButtonElement[];
    await act(async () => copies[0].click()); await flush();
    expect(harnessApi.copyText).toHaveBeenLastCalledWith('curl -fsSL https://claude.ai/install.sh | bash');
    expect(copies[0].textContent).toBe('Copied');
    await act(async () => copies[1].click()); await flush();
    expect(harnessApi.copyText).toHaveBeenLastCalledWith('brew install --cask codex');
    await act(async () => button('Open a terminal instead…')!.click()); await flush();
    expect(calls.start).toHaveBeenCalledWith('shell', '/Users/me/work/app');
    // Installed meanwhile: while Check again runs the screen stays, busy; then step 2
    let answer: (c: AgentCheck) => void = () => {};
    vi.mocked(harnessApi.agentCheck).mockReturnValue(new Promise(resolve => { answer = resolve; }));
    await act(async () => button('Check again')!.click()); await flush();
    expect(harnessApi.agentCheck).toHaveBeenCalledTimes(2);
    expect(card()!.querySelector('strong')!.textContent).toBe('No Claude Code, Codex, Qwen Code, Antigravity or OpenCode found');
    expect(card()!.getAttribute('aria-busy')).toBe('true');
    expect(button('Checking…')!.disabled).toBe(true);
    expect(button('Check again')).toBeUndefined();
    await act(async () => answer(checked(false, true))); await flush();
    expect(card()!.querySelector('strong')!.textContent).toBe('Start your first session');
    expect(card()!.getAttribute('aria-busy')).toBeNull();
  });

  it('no agent found with a login shell that is not POSIX: says where PATH is read', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(false, false, { shell: 'fish', posix: false }));
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await show('allowed', false);
    expect(card()!.querySelector('.hs-welcome-shell')!.textContent).toBe("Your login shell is fish. Agent MCR starts agents through zsh, so a PATH set only in fish's configuration is not seen. Add the folder to ~/.zprofile as well.");
  });

  it('first session started: the card goes for good, also for one started elsewhere', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, true));
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await show('allowed', false);
    expect(card()).not.toBeNull();
    await show('allowed', true);
    expect(progress()).toBe('done');
    expect(card()).toBeNull();
    await show('allowed', false);
    expect(card()).toBeNull();
  });

  it('a new install whose Stable could not be kept is never written down as an earlier one', async () => {
    const unchosen: FeaturesStatus = { preset: 'beta', chosen: false, features: [] };
    const read = vi.spyOn(featuresApi, 'status').mockResolvedValue(unchosen);
    const set = vi.spyOn(featuresApi, 'set').mockRejectedValue(new Error('disk full'));
    useFeatures.setState({ status: unchosen });
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, true));
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await show('allowed', false);
    expect(useStore.getState().liveList.newInstall).toBe(true);
    // A first session started from the list while the card still asked
    await show('allowed', true);
    expect(progress()).toBe('done');
    // The next launch: the card was done before this window opened
    await act(async () => root.unmount()); root = createRoot(host);
    await show('allowed', true);
    expect(set).toHaveBeenCalled();
    expect(set.mock.calls.some(([c]) => c.preset === 'beta')).toBe(false);
    expect(set.mock.calls.every(([c]) => c.preset === 'stable' && c.pending && c.onlyIfUnset)).toBe(true);
    useFeatures.setState({ status: null });
    read.mockRestore(); set.mockRestore();
  });

  it('an install that answered before this build sees no card; a new person who quit before a session sees step 2', async () => {
    await show('allowed', false);
    expect(progress()).toBe('done');
    expect(host.textContent).toBe('');
    expect(harnessApi.agentCheck).not.toHaveBeenCalled();
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, false));
    await show('allowed', false);
    expect(card()!.querySelector('strong')!.textContent).toBe('Start your first session');
    // Without the notification line: it belongs to the moment of consent
    expect(card()!.textContent).not.toContain('notifications');
  });

  it('stopped gives the stopped gate as it was; after Remove background items only the question comes back', async () => {
    await show('stopped');
    const gate = host.querySelector('[aria-label="Background processes"]') as HTMLElement;
    expect(gate.textContent).toContain('Sessions and background processes are stopped');
    // No promise about updates until S3 is verified (17765)
    expect(gate.textContent).toContain('keep your agents working when you close the app:');
    expect(gate.textContent).not.toContain('update');
    // No claim about who may connect, as in the dialog (17765)
    expect(gate.textContent).toContain('They never listen on the network, and exit ten minutes after the last session ends.');
    expect(gate.textContent).not.toContain('private to your user');
    expect(button('Start again…')).toBeDefined();
    expect(card()).toBeNull();
    // Done before: the question, then nothing more
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(checked(true, true));
    vi.mocked(harnessApi.allowBackground).mockResolvedValue(true);
    await show('new');
    expect(card()!.querySelector('strong')!.textContent).toBe('Run your coding agents here');
    await act(async () => button('Allow and continue…')!.click()); await flush();
    await show('allowed', false);
    expect(card()).toBeNull();
    expect(progress()).toBe('done');
  });
});

describe('the earlier sessions row (MCR-251 S4)', () => {
  const offer = () => host.querySelector('[aria-label="Earlier sessions"]') as HTMLElement | null;
  const showOffer = async (refused: boolean, granted = false, error = '') => {
    await act(async () => root.render(<EarlierOffer refused={refused} granted={granted} error={error}/>));
    await flush();
  };
  const done = (more: Partial<typeof DEFAULT_LIVE_LIST> = {}) => useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'done', ...more } });

  it('shows only after the first session, while refused, never granted and not put off', () => {
    expect(earlierOfferShown('done', undefined, true, false)).toBe(true);
    expect(earlierOfferShown(undefined, undefined, true, false)).toBe(false);
    expect(earlierOfferShown('shown', undefined, true, false)).toBe(false);
    expect(earlierOfferShown('done', undefined, false, false)).toBe(false);
    expect(earlierOfferShown('done', undefined, true, true)).toBe(false);
    expect(earlierOfferShown('done', 'granted', true, false)).toBe(false);
    expect(earlierOfferShown('done', 'dismissed', true, false)).toBe(false);
  });

  it('before the first session: no row, even while refused', async () => {
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await showOffer(true);
    expect(offer()).toBeNull();
  });

  it('after the first session, while refused: the quiet row', async () => {
    done();
    await showOffer(true);
    expect(offer()!.textContent).toBe('See your earlier Claude Code, Codex and Qwen Code sessions and continue them here.Show earlier sessions…Not now');
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });

  it('granted: no row, and none after a later revoke', async () => {
    done();
    await showOffer(false, true);
    expect(offer()).toBeNull();
    expect(useStore.getState().liveList.earlierOffer).toBe('granted');
    // Revoked in Settings later: the earlier sessions are refused again, and the row stays away
    await showOffer(true, false);
    expect(offer()).toBeNull();
  });

  it('Not now hides it for good', async () => {
    done();
    await showOffer(true);
    await act(async () => button('Not now')!.click());
    expect(offer()).toBeNull();
    expect(useStore.getState().liveList.earlierOffer).toBe('dismissed');
    await showOffer(true);
    expect(offer()).toBeNull();
    // Also after a restart: what the store wrote is read back
    const written = localStorage.getItem('mdviewer-storage')!;
    done();
    localStorage.setItem('mdviewer-storage', written);
    await act(async () => { await useStore.persist.rehydrate(); });
    expect(useStore.getState().liveList.earlierOffer).toBe('dismissed');
    await showOffer(true);
    expect(offer()).toBeNull();
  });

  it('Show earlier sessions asks in the Sessions dialog and tells the journal, which Live reads again on', async () => {
    done();
    journal.store.getState().setEnabled(false);
    await showOffer(true);
    vi.mocked(sessionApi.enable).mockResolvedValue(false);
    await act(async () => button('Show earlier sessions…')!.click()); await flush();
    // Cancelled: the row stays, the journal still says off
    expect(sessionApi.enable).toHaveBeenCalledTimes(1);
    expect(journal.store.getState().enabled).toBe(false);
    expect(offer()).not.toBeNull();
    vi.mocked(sessionApi.enable).mockResolvedValue(true);
    await act(async () => button('Show earlier sessions…')!.click()); await flush();
    expect(journal.store.getState().enabled).toBe(true);
    expect(useStore.getState().liveList.earlierOffer).toBe('granted');
    expect(offer()).toBeNull();
  });

  it('a refusal is the row; another failure is said, not swallowed', async () => {
    done();
    await showOffer(false, false, 'The harness service is not running');
    expect(offer()).toBeNull();
    expect(host.querySelector('[role="alert"]')!.textContent).toBe('Earlier sessions could not be read: The harness service is not running');
    // Before the first session too: the failure is not part of the offer
    useStore.setState({ liveList: { ...DEFAULT_LIVE_LIST, welcome: 'shown' } });
    await showOffer(false, false, 'boom');
    expect(host.querySelector('[role="alert"]')!.textContent).toBe('Earlier sessions could not be read: boom');
  });
});
