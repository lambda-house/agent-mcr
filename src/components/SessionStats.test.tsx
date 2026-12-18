// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import SessionStats from './SessionStats';
import { sessionApi, type Session } from '../utils/sessions';
import { harnessApi, type Hosted } from '../utils/harness';
import { attachCounts } from '../utils/attachCount';

vi.mock('../utils/sessions', async importOriginal => ({ ...await importOriginal<object>(), sessionApi: { stats: vi.fn() } }));
vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { appCounters: vi.fn() } }));

const hosted = (profile: string, agentSession: string | null): Hosted => ({
  id: 'h1', pid: 1, argv: [], cwd: '/work/repo', started: 1, cols: 80, rows: 24, title: '', lastOutput: 1, exit: null, meta: { profile },
  harness: { name: '', profile, state: 'idle', since: 1, precise: true, agentSession, attention: null, lastMessage: null },
});
const indexed = {
  provider: 'claude', id: 'c1', usageKnown: true, usage: { input: 2_000_000, cached: 1_500_000, cacheWrite: 80_000, output: 40_000, reasoning: 0 },
  models: { opus: { input: 2_000_000, cached: 0, cacheWrite: 0, output: 40_000, reasoning: 0 } }, tools: { Bash: 30, Read: 12, Skill: 1 },
  context: { now: 120_000, first: 30_000, peak: 150_000, window: 0, compactions: 2, toolBytes: { Read: 900_000, Bash: 40_000 }, skills: { deploy: 1 } },
} as unknown as Session;

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(harnessApi.appCounters).mockRejectedValue('not in a test');
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

describe('Session usage pane', () => {
  it('shows context, tokens, tools by what they returned, and skills', async () => {
    vi.mocked(sessionApi.stats).mockResolvedValue(indexed);
    await act(async () => root.render(<SessionStats session={hosted('claude', 'c1')} active/>)); await flush();
    expect(sessionApi.stats).toHaveBeenCalledWith('claude', 'c1');
    // Claude records no limit: 200K is assumed and marked
    expect(host.querySelector('.hs-stats-figure')?.textContent).toBe('120K of ~200K · 60%');
    expect(host.querySelector('.hs-cache-warm, .hs-cache-cold')).toBeNull();
    const text = host.textContent ?? '';
    expect(text).toContain('At start30K');
    expect(text).toContain('Compactions2');
    expect(text).toContain('Cached1.5M · 75%');
    // The tool that put most into the context comes first, whatever its call count
    const rows = [...host.querySelectorAll('section:nth-of-type(3) li')].map(li => li.textContent);
    expect(rows).toEqual(['Read12879 KB', 'Bash3039 KB', 'Skill10 B']);
    expect(text).toContain('deploy1');
  });

  it('shows whether the cache is warm, and what cold wakeups cost so far', async () => {
    const withCache = (cacheAt: number) => ({ ...indexed, context: { ...indexed.context!, peak: 250_000, cacheTtl: 3600, cacheAt, coldWakeups: 3, coldTokens: 400_000 } });
    vi.mocked(sessionApi.stats).mockResolvedValue(withCache(Date.now() - 20 * 60_000));
    await act(async () => root.render(<SessionStats session={hosted('claude', 'c1')} active/>)); await flush();
    // Past 200K the session can only be on the long window
    expect(host.querySelector('.hs-stats-figure')?.textContent).toBe('120K of ~1M · 12%');
    const warm = host.querySelector('.hs-cache-warm')?.textContent ?? '';
    expect(warm).toMatch(/^CacheWarm (39|40)m left, until \d/);
    // What that means for the next message is the heading's tooltip
    expect(host.querySelector('.hs-cache-warm h4')?.getAttribute('title')).toMatch(/A message before .+ reads the context from the cache\.$/);
    expect(warm).toContain('Lifetime1 h');
    expect(warm).toContain('Cold wakeups3');
    expect(warm).toContain('Read uncached400K · 20% of input');
    await act(async () => root.unmount()); root = createRoot(host);
    vi.mocked(sessionApi.stats).mockResolvedValue(withCache(Date.now() - 3 * 3600_000));
    await act(async () => root.render(<SessionStats session={hosted('claude', 'c1')} active/>)); await flush();
    const cold = host.querySelector('.hs-cache-cold')?.textContent ?? '';
    // What waking it costs is readable without the tooltip
    expect(cold).toContain('Cold for 2h 0m, wakes with 120K');
    expect(host.querySelector('.hs-cache-cold h4')?.getAttribute('title')).toContain('Waking it up writes about 120K tokens to the cache again.');
  });

  it('reads a Qwen Code session like the others: its context window is recorded', async () => {
    const qwen = {
      provider: 'qwen', id: 'q1', usageKnown: true, usage: { input: 300_000, cached: 90_000, cacheWrite: 0, output: 30_000, reasoning: 12_000 },
      models: { 'qwen3-coder-plus': { input: 300_000, cached: 90_000, cacheWrite: 0, output: 30_000, reasoning: 12_000 } },
      tools: { read_file: 12, skill: 1 },
      context: { now: 120_000, first: 30_000, peak: 150_000, window: 1_000_000, compactions: 0, toolBytes: { read_file: 900_000 }, skills: { deploy: 1 } },
    } as unknown as Session;
    vi.mocked(sessionApi.stats).mockResolvedValue(qwen);
    await act(async () => root.render(<SessionStats session={hosted('qwen', 'q1')} active/>)); await flush();
    expect(sessionApi.stats).toHaveBeenCalledWith('qwen', 'q1');
    expect(host.textContent).not.toContain('Usage is not read for Qwen Code sessions yet');
    // The window is recorded, not assumed
    expect(host.querySelector('.hs-stats-figure')?.textContent).toBe('120K of 1M · 12%');
    const text = host.textContent ?? '';
    expect(text).toContain('Cached90K · 30%');
    expect(text).toContain('Reasoning12K');
    expect(text).toContain('deploy1');
    const rows = [...host.querySelectorAll('section:nth-of-type(3) li')].map(li => li.textContent);
    expect(rows).toEqual(['read_file12879 KB', 'skill10 B']);
  });

  it('reads an OpenCode session from its database: figures, tools, no window and no cost', async () => {
    const opencode = {
      provider: 'opencode', id: 'ses_dad6d8579ffegCfNJF1f66m2SO', usageKnown: true,
      usage: { input: 31_628, cached: 20_608, cacheWrite: 0, output: 546, reasoning: 34 },
      models: { 'big-pickle': { input: 31_628, cached: 20_608, cacheWrite: 0, output: 546, reasoning: 34 } },
      tools: { read: 3, shell: 2 },
      context: { now: 20_289, first: 11_339, peak: 20_289, window: 0, compactions: 1, toolBytes: { read: 4096, shell: 30 }, skills: {} },
    } as unknown as Session;
    vi.mocked(sessionApi.stats).mockResolvedValue(opencode);
    await act(async () => root.render(<SessionStats session={hosted('opencode', 'ses_dad6d8579ffegCfNJF1f66m2SO')} active/>)); await flush();
    expect(sessionApi.stats).toHaveBeenCalledWith('opencode', 'ses_dad6d8579ffegCfNJF1f66m2SO');
    const text = host.textContent ?? '';
    expect(text).not.toContain('Usage is not read for OpenCode');
    // OpenCode records no context limit: the size, without a share of one
    expect(host.querySelector('.hs-stats-figure')?.textContent).toBe('20.3K tokens now');
    expect(text).toContain('Cached20.6K · 65%');
    expect(text).toContain('Reasoning34');
    expect(text).not.toContain('≈ $');
    expect(host.querySelector('[title^="Estimated at"]')).toBeNull();
    expect(text).toContain("From OpenCode's session database, as of the last reply.");
    const rows = [...host.querySelectorAll('section:nth-of-type(3) li')].map(li => li.textContent);
    expect(rows).toEqual(['read34 KB', 'shell230 B']);
  });

  it('shows what a Claude Code session started with, what its context cost, and the skills it never used (MCR-47)', async () => {
    const full = {
      ...indexed, tools: { Bash: 30, Read: 12, Skill: 1, mcp__mcr__whoami: 2 },
      context: {
        ...indexed.context!, responses: 40, contextSum: 8_800_000, largeResponses: 22, largeSum: 6_600_000,
        held: { Read: 100_000 }, carried: { Bash: 2_048_000, Read: 1_024_000 },
        start: {
          system: 19_456, tools: { Bash: 4_096, 'mcp__claude-artifacts__guide': 2_048 }, toolsNow: 5, toolBytesNow: 10_240,
          deferred: { mcr: { count: 34, bytes: 1_024 }, 'home-assistant': { count: 70, bytes: 3_072 } },
          skillsListed: 3, skills: { deploy: 1_024, 'atlassian:catch-up': 2_048, 'atlassian:assess-release': 1_024 }, skillListings: 3, skillBytesSent: 12_288,
          mcpInstructions: { mcr: 1_024 }, files: { 'repo/CLAUDE.md': 8_192 }, agents: 0,
        },
      },
    } as unknown as Session;
    vi.mocked(sessionApi.stats).mockResolvedValue(full);
    await act(async () => root.render(<SessionStats session={hosted('claude', 'c1')} active/>)); await flush();
    const text = () => host.textContent ?? '';
    expect(text()).toContain('Average220K');
    expect(text()).toContain('Above 200K55% of responses · 75% of input');
    const start = host.querySelector('.hs-stats-start')!;
    expect(start.querySelector('h4')?.textContent).toBe('At start42 KB');
    // Largest first; a part with more inside it opens, the system prompt is one figure
    const groups = () => [...start.querySelectorAll(':scope > ul > li')].map(li => li.textContent);
    expect(groups()).toEqual(['System prompt19 KB', 'Instruction files18 KB', 'Tool definitions26 KB', 'Skill listing34 KB', 'Tool names1044 KB', 'MCP instructions11 KB', 'Tool definitions now510 KB', 'MCP servers not called25 KB']);
    const button = (label: string) => [...host.querySelectorAll<HTMLButtonElement>('button.hs-stats-toggle')].find(b => b.textContent?.startsWith(label))!;
    // The whole row is the button that opens it, and says whether it is open
    expect(button('Tool names').getAttribute('aria-expanded')).toBe('false');
    expect(button('Tool names').textContent).toBe('Tool names1044 KB');
    await act(async () => button('Tool names').click());
    expect(button('Tool names').getAttribute('aria-expanded')).toBe('true');
    expect([...start.querySelectorAll('li.hs-stats-sub')].map(li => li.textContent)).toEqual(['home-assistant703 KB', 'mcr341 KB']);
    // Servers whose tools were never called, with what they put into the start
    await act(async () => button('MCP servers not called').click());
    expect([...start.querySelectorAll(':scope > ul > li:last-child li')].map(li => li.textContent)).toEqual(['home-assistant3 KB', 'claude-artifacts2 KB']);
    // Tools by what their output cost to read again, not by what they returned
    const table = host.querySelector('.hs-stats-start')!.nextElementSibling!.nextElementSibling!;
    const tools = [...table.querySelectorAll('li')].map(li => li.textContent);
    expect(tools).toEqual(['Bash3039 KB2.0 MB', 'Read12879 KB1000 KB', 'mcp__mcr__whoami20 B0 B', 'Skill10 B0 B']);
    expect([...table.querySelectorAll('h4 > span')].map(span => span.textContent)).toEqual(['Tools', 'calls', 'returned', 'read again']);
    expect(text()).toContain('Listed34 KB');
    expect(text()).toContain('Listing sent3 times12 KB');
    expect(button('Never invoked').textContent).toBe('Never invoked23 KB');
    await act(async () => button('Never invoked').click());
    expect(text()).toContain('atlassian:catch-up2 KB');
  });

  it('lists every running session with figures, dearest first, from what the Live list already read (MCR-47)', async () => {
    localStorage.removeItem('hs-usage-all');
    vi.mocked(sessionApi.stats).mockResolvedValue(indexed);
    const other = (id: string, agentSession: string, exit: Hosted['exit'] = null): Hosted => ({ ...hosted('claude', agentSession), id, exit });
    const figures = (id: string, output: number, more: object) => ({ ...indexed, id, usage: { ...indexed.usage, output }, models: { 'claude-opus-4-6': { input: 2_000_000, cached: 1_500_000, cacheWrite: 80_000, output, reasoning: 0 } }, context: { ...indexed.context!, ...more } }) as unknown as Session;
    const picked: string[] = [];
    const all = {
      hosted: [hosted('claude', 'c1'), other('h2', 'c2'), other('h3', 'c3', { code: 0, signal: null } as Hosted['exit']), { ...hosted('shell', null), id: 'h4' }],
      data: { 'claude:c1': figures('c1', 40_000, { responses: 10, contextSum: 1_000_000 }), 'claude:c2': figures('c2', 400_000, { now: 300_000, coldWakeups: 2, coldTokens: 500_000 }), 'claude:c3': figures('c3', 9_000_000, {}) },
      label: (h: Hosted) => `session ${h.id}`, onSession: (id: string) => picked.push(id),
    };
    await act(async () => root.render(<SessionStats session={hosted('claude', 'c1')} active all={all}/>)); await flush();
    const table = host.querySelector('.hs-usage-all')!;
    // Closed until asked for; an ended session and a shell are no rows
    const head = table.querySelector<HTMLButtonElement>('h4 button')!;
    expect(head.textContent).toBe('All sessions · 2≈ $17.70');
    expect(table.querySelector('li')).toBeNull();
    await act(async () => head.click());
    expect([...table.querySelectorAll('li')].map(li => li.textContent)).toEqual([
      'session h2≈ $13.35start 30K · now 300K · peak 150K · 2 comp. · 2 cold',
      'session h1≈ $4.35start 30K · now 120K · avg 100K · peak 150K · 2 comp.',
    ]);
    expect(table.textContent).toContain('Held now: 420K · at start: 60K · compactions: 4 · cold wakeups: 2 (500K read uncached)');
    // The session shown is marked and is no link; another one is opened by its row
    expect(table.querySelector('li[aria-current]')?.textContent).toContain('session h1');
    await act(async () => table.querySelector<HTMLButtonElement>('li button')!.click());
    expect(picked).toEqual(['h2']);
    expect(localStorage.getItem('hs-usage-all')).toBe('1');
    // One session alone is no table
    await act(async () => root.render(<SessionStats session={hosted('claude', 'c1')} active all={{ ...all, hosted: all.hosted.slice(0, 1) }}/>)); await flush();
    expect(host.querySelector('.hs-usage-all')).toBeNull();
    localStorage.removeItem('hs-usage-all');
  });

  it('says why there is nothing to show', async () => {
    vi.mocked(sessionApi.stats).mockRejectedValue('Enable session access first');
    await act(async () => root.render(<SessionStats session={hosted('codex', 't1')} active/>)); await flush();
    expect(host.textContent).toContain('Turn on session access');
    await act(async () => root.render(<SessionStats session={hosted('claude', null)} active/>)); await flush();
    expect(host.textContent).toContain('No conversation yet');
    await act(async () => root.render(<SessionStats session={hosted('shell', null)} active/>)); await flush();
    expect(host.textContent).toContain('A shell has no usage');
    await act(async () => root.render(<SessionStats session={hosted('pi', null)} active/>)); await flush();
    expect(host.textContent).toContain('Usage is not read for Pi sessions yet.');
    await act(async () => root.render(<SessionStats session={hosted('antigravity', null)} active/>)); await flush();
    expect(host.textContent).toContain('No conversation yet');
    // An OpenCode session is read once its plugin named the conversation
    await act(async () => root.render(<SessionStats session={hosted('opencode', null)} active/>)); await flush();
    expect(host.textContent).toContain('No conversation yet');
    vi.mocked(sessionApi.stats).mockRejectedValue('Enable session access first');
    await act(async () => root.render(<SessionStats session={hosted('opencode', 'ses_dad6d8579ffegCfNJF1f66m2SO')} active/>)); await flush();
    expect(host.textContent).toContain("Usage is read from OpenCode's session database.");
  });

  it('shows estimated cost, single model, session metadata, and expands past 14 tools', async () => {
    const tools = Object.fromEntries(Array.from({ length: 16 }, (_, i) => [`Tool${i + 1}`, 16 - i]));
    const toolBytes = Object.fromEntries(Array.from({ length: 16 }, (_, i) => [`Tool${i + 1}`, (16 - i) * 1024]));
    const detailed = {
      provider: 'claude', id: 'c2', usageKnown: true,
      usage: { input: 1_000_000, cached: 600_000, cacheWrite: 100_000, output: 10_000, reasoning: 0 },
      models: { 'claude-opus-4-6': { input: 1_000_000, cached: 600_000, cacheWrite: 100_000, output: 10_000, reasoning: 0 } },
      effort: 'high', eventCount: 42, started: '2026-01-01T10:00:00Z', updated: '2026-01-01T10:30:00Z',
      tickets: ['MCR-101'], memoryRefs: ['mem-1'],
      tools,
      context: { now: 120_000, first: 20_000, peak: 140_000, window: 0, compactions: 1, toolBytes, skills: {} },
    } as unknown as Session;
    vi.mocked(sessionApi.stats).mockResolvedValue(detailed);
    await act(async () => root.render(<SessionStats session={hosted('claude', 'c2')} active/>)); await flush();
    const text = host.textContent ?? '';
    expect(text).toContain('Tokens≈ $2.67');
    expect(host.querySelector('[title^="Estimated at standard API rates"]')?.textContent).toBe('≈ $2.67');
    expect(text).toContain('claude-opus-4-61M');
    expect(text).toContain('Efforthigh');
    expect(text).toContain('Events42');
    expect(text).toContain('TicketsMCR-101');
    expect(text).toContain('Memory refs1');
    expect(text).not.toContain('Tool15');
    const toggle = host.querySelector('.hs-stats-toggle') as HTMLButtonElement;
    expect(toggle.textContent).toBe('Show all 16 tools (2 more)');
    await act(async () => toggle.click());
    expect(host.textContent).toContain('Tool15');
    expect(host.textContent).toContain('Tool16');
    expect(host.querySelector('.hs-stats-toggle')?.textContent).toBe('Show fewer tools');
  });

  it('shows what the last terminal attach got, also for a shell, and leaves the app counters to the top bar (MCR-155, MCR-495)', async () => {
    await act(async () => root.render(<SessionStats session={hosted('shell', null)} active/>)); await flush();
    expect(host.textContent).toContain('Not attached in this window yet.');
    // The pane attaches while the panel is open: the line follows
    const counter = attachCounts.begin(4096);
    await act(async () => { counter.start(4096, 12, 0); attachCounts.publish('h1', counter); counter.data(12, 1); attachCounts.changed(); });
    const text = host.textContent ?? '';
    expect(text).toContain('#1 · since · since 4096 → from 4096 · replay 12 B');
    // The line rounds; its tooltip has the exact bytes
    expect(host.querySelector('[title^="since 4096"]')?.getAttribute('title')).toBe('since 4096, from 4096, replay 12 bytes of 12 the runner said');
    expect(text).not.toContain('Live list');
    expect(harnessApi.appCounters).not.toHaveBeenCalled();
  });
});

it('puts explicit work before usage even without the index, and folds the remaining mentions', async () => {
  const session = hosted('claude', 'c1');
  session.harness!.refs = ['jira:MCR-609', 'demo/w-9'];
  session.harness!.selfLinks = [{ key: 'jira:MCR-609' }, { key: 'github:lambda-house/agent-mcr#169' }];
  await act(async () => root.render(<SessionStats session={session} active={false}/>));
  const work = host.querySelector('.hs-explicit-work')!;
  expect(work.textContent).toContain('MCR-609Assigned and self-linked');
  expect(work.textContent).toContain('github:lambda-house/agent-mcr#169Self-linked');
  expect(work.textContent).toContain('demo/w-9Assigned');
  expect(work.querySelector('button')).toBeNull();
  vi.mocked(sessionApi.stats).mockResolvedValue({ ...indexed, tickets: ['MCR-609', 'MCR-1', 'MCR-1'], memoryRefs: ['demo/w-9'] });
  await act(async () => root.render(<SessionStats session={session} active/>)); await flush();
  expect(host.textContent?.match(/MCR-609/g)).toHaveLength(1);
  const mentions = host.querySelector<HTMLDetailsElement>('details.hs-mentions')!;
  expect(mentions.open).toBe(false);
  expect(mentions.textContent).toBe('Other mentions (1)TicketsMCR-1');
});
