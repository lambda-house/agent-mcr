// @vitest-environment happy-dom
import { StrictMode, act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AgentsSettings, GAP_TEXT, agentFacts } from './AgentsSettings';
import { ANTIGRAVITY_PLUGIN_INSTALL, harnessApi, type AgentCheck, type AgentFound } from '../utils/harness';
import { BEST_EFFORT_GUARD, agentInfo, agents } from '../utils/agents';
import { openExternal } from '../utils/tauri';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { agentCheck: vi.fn(), install: vi.fn() } }));
vi.mock('../utils/tauri', () => ({ openExternal: vi.fn() }));

const found = (id: string, version: string | null = null): AgentFound => ({ id, path: `/usr/local/bin/${id}`, function: false, version });
const missing = (id: string): AgentFound => ({ id, path: null, function: false, version: null });
const answer = (agents: AgentFound[]): AgentCheck => ({ checked: 'done', shell: 'zsh', posix: true, agents });

let host: HTMLDivElement;
let root: Root;
const flush = () => act(async () => { await new Promise(r => setTimeout(r, 0)); });

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  vi.mocked(openExternal).mockResolvedValue(undefined);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.clearAllMocks();
});

describe('Settings → Agents (MCR-406)', () => {
  it('lists every agent and terminal of the backend with no switch', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(answer([found('claude', '2.1.326')]));
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    for (const a of agents()) expect(host.textContent).toContain(a.label);
    expect(host.querySelector('input[type="checkbox"], [role="switch"]')).toBeNull();
    expect(host.textContent).toContain('Installed 2.1.326');
    expect(host.textContent).toContain('Always there');
  });

  it('says each level and what an agent still lacks', () => {
    // Its rungs a role may name, never Auto (MCR-407)
    expect(agentFacts(agentInfo('antigravity')!)).toContain('modes plan, accept-edits (starts in accept-edits)');
    expect(agentFacts(agentInfo('opencode')!)).toContain('modes read-only, ask, edit (starts in edit)');
    // OpenCode's block is best-effort until MCR-442, and its facts say so; a guard that holds is not qualified
    expect(agentFacts(agentInfo('opencode')!)).toContain(BEST_EFFORT_GUARD);
    expect(agentFacts(agentInfo('claude')!)).not.toContain('best-effort');
    expect(agentFacts(agentInfo('claude')!)).toContain('modes plan, manual, acceptEdits (starts in acceptEdits)');
    const agy = agentInfo('antigravity')!;
    expect(agentFacts(agy)).toContain(`level ${agy.level}`);
    for (const gap of agy.gaps) expect(agentFacts(agy)).toContain(GAP_TEXT[gap]);
    expect(agentFacts(agentInfo('claude')!)).toContain('can be the Supervisor');
    expect(agentFacts(agentInfo('codex')!)).toContain('can be the Supervisor');
    expect(agentFacts(agentInfo('qwen')!)).not.toContain('Supervisor');
    expect(agentFacts(agentInfo('pi')!)).toMatch(/^Terminal: .*no tasks, roles or supervisor seat/);
    // Every gap the backend can name has a sentence
    for (const a of agents()) for (const gap of a.gaps) expect(GAP_TEXT[gap]).toBeTruthy();
  });

  it('links the install guide of an agent that is not installed, opened only on a click', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(answer([found('claude'), missing('opencode')]));
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    const links = [...host.querySelectorAll('a')].filter(a => a.textContent === 'Install guide');
    // Every program the check did not find, OpenCode among them; never Claude Code or the shell
    expect(links.length).toBe(agents().filter(a => a.program && a.id !== 'claude').length);
    expect(openExternal).not.toHaveBeenCalled();
    const opencode = links.find(l => l.getAttribute('href') === agentInfo('opencode')!.installDocs)!;
    await act(async () => opencode.click());
    expect(openExternal).toHaveBeenCalledWith(agentInfo('opencode')!.installDocs);
  });

  // Review r18: the check runs without a terminal, so a PATH set only inside one is missed; the tab says where to set it
  it('tells Live when its check is done, so a found agent is offered there at once (review r19, 3)', async () => {
    const heard = vi.fn();
    window.addEventListener('agents-checked', heard);
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(answer([found('claude')]));
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    window.removeEventListener('agents-checked', heard);
    expect(heard).toHaveBeenCalledTimes(1);
  });

  it('a tab closed before its check answered tells nobody (review r22, 4)', async () => {
    const heard = vi.fn();
    window.addEventListener('agents-checked', heard);
    let answerLate: (c: AgentCheck) => void = () => {};
    vi.mocked(harnessApi.agentCheck).mockReturnValue(new Promise(r => { answerLate = r; }));
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    await act(async () => root.render(<div/>)); await flush();
    await act(async () => answerLate(answer([found('claude')]))); await flush();
    window.removeEventListener('agents-checked', heard);
    expect(heard).not.toHaveBeenCalled();
  });

  it('under StrictMode only the second run speaks, even when the first answers last (review r23, 3)', async () => {
    const heard = vi.fn();
    window.addEventListener('agents-checked', heard);
    let first: (c: AgentCheck) => void = () => {};
    vi.mocked(harnessApi.agentCheck)
      .mockReturnValueOnce(new Promise(r => { first = r; }))
      .mockResolvedValueOnce(answer([found('claude'), found('codex')]));
    await act(async () => root.render(<StrictMode><AgentsSettings/></StrictMode>)); await flush();
    await act(async () => first(answer([found('claude')]))); await flush();
    window.removeEventListener('agents-checked', heard);
    expect(heard).toHaveBeenCalledTimes(1);
    expect((heard.mock.calls[0][0] as CustomEvent<AgentCheck>).detail.agents.map(a => a.id)).toContain('codex');
    expect(host.textContent!.match(/Installed/g)).toHaveLength(2);
  });

  it('says where to set a PATH the check does not see', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ ...answer([found('claude'), missing('opencode')]), profile: '~/.zshrc' });
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    expect(host.textContent).toContain('without a terminal attached');
    expect(host.textContent).toContain('~/.zprofile or ~/.zshenv');
  });

  // Review r19, 2: the files are the shell's own, and Windows, whose check reads PATH itself, gets no such advice
  // ... by the shell the line ran, not the account's: a fish account's line runs zsh (review r20, 1)
  it.each([
    ['bash', '~/.bash_profile', '~/.bash_profile, outside any test for a terminal'],
    ['fish', '~/.zshrc', '~/.zprofile or ~/.zshenv'],
    ['cmd', undefined, null],
  ])('gives the PATH advice for the shell the check ran (account %s)', async (shell, profile, says) => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ ...answer([found('claude'), missing('opencode')]), shell, profile });
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    if (says) expect(host.textContent).toContain(says);
    else expect(host.textContent).not.toContain('without a terminal attached');
    expect(host.textContent).not.toContain('config.fish');
  });

  it('says where an agent off PATH is, and links no installer for it (review r4)', async () => {
    const offPath: AgentFound = { ...missing('claude'), elsewhere: { path: '/Users/me/.local/bin/claude', line: 'export PATH="$HOME/.local/bin:$PATH"' } };
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ ...answer([offPath]), profile: '~/.zshrc' });
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    const row = [...host.querySelectorAll('span')].find(x => x.textContent === 'Not on PATH: /Users/me/.local/bin/claude')!;
    expect(row.getAttribute('title')).toBe('Add this line to ~/.zshrc: export PATH="$HOME/.local/bin:$PATH"');
    expect([...host.querySelectorAll('a')].some(a => a.getAttribute('href') === agentInfo('claude')!.installDocs)).toBe(false);    // Windows: no profile; the line is run once, not put in a profile
    act(() => root.unmount()); root = createRoot(host);
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ ...answer([{ ...offPath, elsewhere: { path: 'C:\\Users\\me\\.local\\bin\\claude.exe', line: 'setx PATH x' } }]), profile: '' });
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    expect([...host.querySelectorAll('span')].find(x => x.textContent?.startsWith('Not on PATH'))!.getAttribute('title')).toBe('Run this once in PowerShell: setx PATH x');
  });

  it('says per project, with no installer, where PATH reads the project folder (review r7, 3)', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ ...answer([found('claude'), missing('opencode')]), byFolder: true });
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    expect(host.textContent).toContain('Per project');
    expect(host.textContent).not.toContain('Not installed');
    expect([...host.querySelectorAll('a')].some(a => a.textContent === 'Install guide')).toBe(false);    // A copy off PATH too: per project still leads, the copy is detail (review r8)
    act(() => root.unmount()); root = createRoot(host);
    const both: AgentFound = { ...missing('opencode'), elsewhere: { path: '/Users/me/.local/bin/opencode', line: 'export PATH=x' } };
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ ...answer([found('claude'), both]), byFolder: true, profile: '~/.zshrc' });
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    expect(host.textContent).not.toContain('Not on PATH');
    expect([...host.querySelectorAll('span')].find(x => x.textContent === 'Per project' && x.title.includes('/Users/me/.local/bin/opencode'))).toBeDefined();
  });

  it('says it is checking, and could not check, rather than not installed', async () => {
    let resolve: (c: AgentCheck) => void = () => {};
    vi.mocked(harnessApi.agentCheck).mockReturnValue(new Promise(r => { resolve = r; }));
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    expect(host.textContent).toContain('Checking…');
    expect(host.textContent).not.toContain('Not installed');
    await act(async () => resolve({ ...answer([]), checked: 'timeout' })); await flush();
    expect(host.textContent).toContain('Could not check');
    expect(host.textContent).not.toContain('Not installed');
  });

  it('shows Antigravity plugin status and lets the operator install or update it', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({
      ...answer([found('antigravity', '1.5.32')]),
      antigravityPlugin: {
        state: 'absent',
        installCommand: "agy plugin install '/cfg/antigravity-plugin/agent-mcr'",
        uninstallCommand: 'agy plugin uninstall agent-mcr',
        installedPath: '/Users/me/.gemini/config/plugins/agent-mcr',
        stagedPath: '/cfg/antigravity-plugin/agent-mcr',
      },
    });
    vi.mocked(harnessApi.install).mockResolvedValue({} as never);
    await act(async () => root.render(<AgentsSettings/>)); await flush();
    expect(host.textContent).toContain('Installed 1.5.32');
    expect(host.textContent).toContain('Plugin not installed');
    const btn = [...host.querySelectorAll('button')].find(b => b.textContent === 'Install plugin')!;
    await act(async () => btn.click()); await flush();
    expect(harnessApi.install).toHaveBeenCalledWith(ANTIGRAVITY_PLUGIN_INSTALL, '', 100, 24);
  });
});
