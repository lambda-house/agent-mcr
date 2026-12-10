// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AgentInstall, InstallRun, agentProgram, agentToCheck, installAgent, primaryInstall } from './AgentInstall';
import { harnessApi, type AgentCheck, type Hosted, type InstallOffer, type Resumable } from '../utils/harness';
import { openExternal } from '../utils/tauri';

const platform = vi.hoisted(() => ({ value: 'macos' }));
vi.mock('../utils/platform', async importOriginal => ({ ...await importOriginal<object>(), get PLATFORM() { return platform.value; } }));
vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { agentCheck: vi.fn(), agentReady: vi.fn(), copyText: vi.fn() } }));
vi.mock('../utils/tauri', () => ({ openExternal: vi.fn() }));

const offer = (id: string, agent: string, line: string, needs: InstallOffer['needs'], ready: boolean, runs = true, note = ''): InstallOffer => ({ id, agent, line, needs, runs, note, docs: `https://docs.example/${agent}`, ready });
const installs = [
  offer('claude-native', 'claude', 'curl -fsSL https://claude.ai/install.sh | bash', 'curl', true),
  offer('claude-brew', 'claude', 'brew install --cask claude-code', 'brew', true),
  offer('codex-brew', 'codex', 'brew install --cask codex', 'brew', false),
  offer('codex-npm', 'codex', 'npm install -g @openai/codex', 'npm', false),
  offer('codex-script', 'codex', 'curl -fsSL https://chatgpt.com/codex/install.sh | sh', 'curl', true, false, 'It adds a PATH line to your shell profile.'),
];
const check = (claude: string | null, more: Partial<AgentCheck> = {}): AgentCheck => ({
  checked: 'done', shell: 'zsh', posix: true, profile: '~/.zshrc', installs,
  agents: [{ id: 'claude', path: claude, function: false, version: claude ? '2.1.326' : null }, { id: 'codex', path: null, function: false, version: null }],
  ...more,
});

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const byText = (text: string) => [...host.querySelectorAll('button')].find(b => b.textContent === text) as HTMLButtonElement | undefined;

beforeEach(() => {
  vi.resetAllMocks();
  platform.value = 'macos';
  vi.mocked(harnessApi.copyText).mockResolvedValue();
  vi.mocked(openExternal).mockResolvedValue();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

describe('what is checked and offered', () => {
  it('checks the program a start would run, every agent and Pi (MCR-406)', () => {
    const resumable = [{ agent: 'codex', id: 'r-1', cwd: '/w', modified: 0 } as Resumable];
    const profiles = [{ id: 'implementer@claude-opus', adapter: 'claude' }, { id: 'x@pi', adapter: 'pi' }];
    expect(agentToCheck('claude', '', profiles, resumable)).toBe('claude');
    expect(agentToCheck('codex', '', profiles, resumable)).toBe('codex');
    expect(agentToCheck('qwen', '', profiles, resumable)).toBe('qwen');
    expect(agentToCheck('', 'r-2', profiles, [...resumable, { agent: 'qwen', id: 'r-2', cwd: '/w', modified: 0 } as Resumable])).toBe('qwen');
    expect(agentToCheck('implementer@claude-opus', '', profiles, resumable)).toBe('claude');
    expect(agentToCheck('', 'r-1', profiles, resumable)).toBe('codex');
    // Every program the harness runs is checked before a start, Pi too (MCR-406); never the shell or what it does not know
    expect(agentToCheck('pi', '', profiles, resumable)).toBe('pi');
    expect(agentToCheck('x@pi', '', profiles, resumable)).toBe('pi');
    for (const p of ['shell', 'unknown@nothing']) expect(agentToCheck(p, '', profiles, resumable)).toBeNull();
    expect(agentToCheck('', 'r-unknown', profiles, resumable)).toBeNull();
    expect(installAgent('codex-npm-windows')).toBe('codex');
    expect(installAgent('qwen-brew')).toBe('qwen');
    // MCR-320: Antigravity is checked too, by its id; its command is `agy`
    expect(agentToCheck('antigravity', '', profiles, resumable)).toBe('antigravity');
    expect(agentToCheck('x@agy', '', [...profiles, { id: 'x@agy', adapter: 'antigravity' }], resumable)).toBe('antigravity');
    expect(installAgent('antigravity-brew')).toBe('antigravity');
    expect(installAgent('antigravity-windows-script')).toBe('antigravity');
    expect(['claude', 'codex', 'qwen', 'antigravity'].map(agentProgram)).toEqual(['claude', 'codex', 'qwen', 'agy']);
  });

  it('Install for me offers the first command that runs and whose needs are there', () => {
    expect(primaryInstall(check(null), 'claude')?.id).toBe('claude-native');
    expect(primaryInstall(check(null), 'codex')).toBeUndefined();
    expect(primaryInstall(check(null, { installs: installs.map(o => o.id === 'codex-npm' ? { ...o, ready: true } : o) }), 'codex')?.id).toBe('codex-npm');
    // An answer that did not finish offers nothing to run
    expect(primaryInstall(check(null, { checked: 'timeout' }), 'claude')).toBeUndefined();
  });
});

describe('the panel', () => {
  it('shows the command before it runs, copies the others, opens the guide, and starts once found', async () => {
    const onInstall = vi.fn(); const onStart = vi.fn(); const onClose = vi.fn();
    await act(async () => root.render(<AgentInstall agent="claude" why="before" folder="~/work/app" initial={check(null)} onInstall={onInstall} onStart={onStart} onClose={onClose}/>)); await flush();
    const panel = host.querySelector('[aria-label="Install Claude Code"]')!;
    expect(panel.querySelector('strong')!.textContent).toBe('Claude Code is not installed');
    expect(panel.textContent).toContain('Agent MCR did not start Claude Code in ~/work/app: your login shell does not find the claude command there.');
    expect(panel.querySelector('.hs-install-run')!.textContent).toBe('curl -fsSL https://claude.ai/install.sh | bash');
    expect(harnessApi.agentCheck).not.toHaveBeenCalled();
    await act(async () => byText('Install for me')!.click());
    expect(onInstall).toHaveBeenCalledWith('claude-native');
    const copies = [...panel.querySelectorAll('.hs-welcome-install button')] as HTMLButtonElement[];
    await act(async () => copies[1].click()); await flush();
    expect(harnessApi.copyText).toHaveBeenLastCalledWith('brew install --cask claude-code');
    expect(copies[1].textContent).toBe('Copied');
    await act(async () => (panel.querySelector('a') as HTMLAnchorElement).click());
    expect(openExternal).toHaveBeenCalledWith('https://docs.example/claude');
    expect(byText('Start Claude Code here')).toBeUndefined();
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(check('/Users/me/.local/bin/claude'));
    await act(async () => byText('Check again')!.click()); await flush();
    expect(panel.querySelector('strong')!.textContent).toBe('Claude Code is installed');
    expect(byText('Install for me')).toBeUndefined();
    await act(async () => byText('Start Claude Code here')!.click());
    expect(onStart).toHaveBeenCalled();
    await act(async () => byText('Close')!.click());
    expect(onClose).toHaveBeenCalled();
  });

  // MCR-320: the owner's requirement of 6 Dec 2026. A missing `agy` gives the person enough to act on
  it('a missing OpenCode, with no command to give: the guide, never "Run one in Terminal" (review r30, 2)', async () => {
    const missing = check(null, { installs, agents: [...check(null).agents, { id: 'opencode', path: null, function: false, version: null }] });
    await act(async () => root.render(<AgentInstall agent="opencode" why="before" folder="~/work/app" initial={missing} onInstall={vi.fn()} onStart={vi.fn()}/>)); await flush();
    const panel = host.querySelector('[aria-label="Install OpenCode"]')!;
    expect(panel.textContent).not.toContain('Run one in');
    expect(panel.textContent).toContain('Install it with its install guide, then click Check again.');
    await act(async () => (panel.querySelector('a') as HTMLAnchorElement).click());
    expect(openExternal).toHaveBeenCalledWith('https://opencode.ai/docs/');
  });

  it('a missing agy: the brew command to run, the script to copy, and the link to Google\'s guide', async () => {
    const agy: InstallOffer[] = [
      { ...offer('antigravity-brew', 'antigravity', 'brew install --cask antigravity-cli', 'brew', true, true, 'Its first start asks you to sign in with your Google account in the browser.'), docs: 'https://antigravity.google/docs/getting-started/' },
      { ...offer('antigravity-script', 'antigravity', 'curl -fsSL https://antigravity.google/cli/install.sh | bash', 'curl', true, false, 'It adds a PATH line to your shell profile.'), docs: 'https://antigravity.google/docs/getting-started/' },
    ];
    const missing = (more: Partial<AgentCheck> = {}) => check(null, { installs: [...installs, ...agy], agents: [...check(null).agents, { id: 'antigravity', path: null, function: false, version: null }], ...more });
    const onInstall = vi.fn(); const onStart = vi.fn();
    await act(async () => root.render(<AgentInstall agent="antigravity" why="before" folder="~/work/app" initial={missing()} onInstall={onInstall} onStart={onStart} onStartAnyway={vi.fn()}/>)); await flush();
    const panel = host.querySelector('[aria-label="Install Antigravity"]')!;
    expect(panel.querySelector('strong')!.textContent).toBe('Antigravity is not installed');
    expect(panel.textContent).toContain('Agent MCR did not start Antigravity in ~/work/app: your login shell does not find the agy command there.');
    expect(panel.querySelector('.hs-install-run')!.textContent).toBe('brew install --cask antigravity-cli');
    await act(async () => byText('Install for me')!.click());
    expect(onInstall).toHaveBeenCalledWith('antigravity-brew');
    expect(panel.textContent).toContain('brew install --cask antigravity-cli Copy Its first start asks you to sign in with your Google account in the browser.');
    expect(panel.textContent).toContain('curl -fsSL https://antigravity.google/cli/install.sh | bash Copy It adds a PATH line to your shell profile.');
    await act(async () => (panel.querySelector('a') as HTMLAnchorElement).click());
    expect(openExternal).toHaveBeenCalledWith('https://antigravity.google/docs/getting-started/');
    // Installed: found as `agy`, and the start it was for is offered. No number: a check never runs an optional harness's program
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check: missing({ agents: [...check(null).agents, { id: 'antigravity', path: '/opt/homebrew/bin/agy', function: false, version: null }] }) });
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(missing({ agents: [...check(null).agents, { id: 'antigravity', path: '/opt/homebrew/bin/agy', function: false, version: null }] }));
    await act(async () => byText('Check again')!.click()); await flush();
    expect(panel.querySelector('strong')!.textContent).toBe('Antigravity is installed');
    expect(panel.textContent).toContain('Antigravity was found. Start it now');
    await act(async () => byText('Start Antigravity here')!.click());
    expect(onStart).toHaveBeenCalled();
  });

  it('a missing agy without Homebrew, and on Windows: nothing to run, the command to copy and the guide stay', async () => {
    const copyOnly = (id: string, line: string, needs: InstallOffer['needs'], ready: boolean, runs: boolean, note: string): InstallOffer => ({ ...offer(id, 'antigravity', line, needs, ready, runs, note), docs: 'https://antigravity.google/docs/getting-started/' });
    const agents = [...check(null).agents, { id: 'antigravity', path: null, function: false, version: null }];
    const noBrew = check(null, { agents, installs: [copyOnly('antigravity-brew', 'brew install --cask antigravity-cli', 'brew', false, true, ''), copyOnly('antigravity-script', 'curl -fsSL https://antigravity.google/cli/install.sh | bash', 'curl', true, false, 'It adds a PATH line to your shell profile.')] });
    await act(async () => root.render(<AgentInstall agent="antigravity" why="ended" initial={noBrew} onInstall={vi.fn()}/>)); await flush();
    let panel = host.querySelector('[aria-label="Install Antigravity"]')!;
    expect(panel.textContent).toContain('a command was not found, most likely agy, which your login shell does not find either.');
    expect(panel.textContent).toContain('Install for me needs Homebrew first. You can still install it yourself.');
    expect(byText('Install for me')).toBeUndefined();
    expect(panel.textContent).toContain('brew install --cask antigravity-cli Copy Needs Homebrew.');
    expect(panel.querySelector('a')!.getAttribute('href')).toBe('https://antigravity.google/docs/getting-started/');
    await act(async () => root.unmount()); root = createRoot(host);
    platform.value = 'windows';
    const onWindows = check(null, { shell: 'cmd', profile: '', agents, installs: [copyOnly('antigravity-windows-script', 'powershell -Command "irm https://antigravity.google/cli/install.ps1 | iex"', null, true, false, 'It changes your user PATH.')] });
    await act(async () => root.render(<AgentInstall agent="antigravity" why="before" initial={onWindows} onInstall={vi.fn()}/>)); await flush();
    panel = host.querySelector('[aria-label="Install Antigravity"]')!;
    expect(panel.textContent).toContain('Windows does not find the agy command there.');
    expect(panel.textContent).toContain('There is no install command Agent MCR can run here. You can still install it yourself.');
    expect(byText('Install for me')).toBeUndefined();
    expect(panel.textContent).toContain('irm https://antigravity.google/cli/install.ps1 | iex" Copy It changes your user PATH.');
    // The running app keeps its PATH: what to restart is said where the command is copied (MCR-320 review r2, 5)
    expect(panel.textContent).toContain('Run one in PowerShell, then click Check again. Windows gives a changed PATH only to programs started after the change, and Agent MCR and its background processes started before it: if Check again still does not find it, stop the background processes in Settings → Harnesses → Background processes, quit Agent MCR and open it again.');
    expect(panel.querySelector('a')!.getAttribute('href')).toBe('https://antigravity.google/docs/getting-started/');
  });

  it('says what Install for me needs when nothing can run, and offers the script to copy only', async () => {
    await act(async () => root.render(<AgentInstall agent="codex" why="ended" initial={check(null)} onInstall={vi.fn()}/>)); await flush();
    const panel = host.querySelector('[aria-label="Install Codex"]')!;
    expect(panel.textContent).toContain('The session ended at once with exit 127: a command was not found, most likely codex, which your login shell does not find either. The terminal below shows which command it was.');
    expect(panel.textContent).toContain('Install for me needs Homebrew or Node.js (npm) first. You can still install it yourself.');
    expect(byText('Install for me')).toBeUndefined();
    expect(panel.textContent).toContain('curl -fsSL https://chatgpt.com/codex/install.sh | sh Copy It adds a PATH line to your shell profile.');
    expect(panel.textContent).toContain('npm install -g @openai/codex Copy Needs Node.js (npm).');
  });

  it('installed in a known place off PATH: the line for the profile, shown and copied, never written', async () => {
    const elsewhere = check(null, { agents: [{ id: 'claude', path: null, function: false, version: null, elsewhere: { path: '/Users/me/.local/bin/claude', line: 'export PATH="$HOME/.local/bin:$PATH"' } }, { id: 'codex', path: null, function: false, version: null }] });
    await act(async () => root.render(<AgentInstall agent="claude" why="before" initial={elsewhere} onInstall={vi.fn()}/>)); await flush();
    const panel = host.querySelector('[aria-label="Install Claude Code"]')!;
    expect(panel.querySelector('strong')!.textContent).toBe('Claude Code is not on your PATH');
    expect(panel.querySelector('.hs-install-path')!.textContent).toBe('Claude Code is installed at /Users/me/.local/bin/claude, but your login shell\'s PATH does not include its folder. Add this line to ~/.zshrc, then click Check again:export PATH="$HOME/.local/bin:$PATH" CopyAgent MCR does not change your shell profile.');
    await act(async () => (panel.querySelector('.hs-install-path button') as HTMLButtonElement).click()); await flush();
    expect(harnessApi.copyText).toHaveBeenCalledWith('export PATH="$HOME/.local/bin:$PATH"');
  });

  it('on Windows: the user PATH line for PowerShell, and what restarts the PATH', async () => {
    platform.value = 'windows';
    const line = "[Environment]::SetEnvironmentVariable('PATH', [Environment]::GetEnvironmentVariable('PATH', 'User') + ';C:\\Users\\me\\.local\\bin', 'User')";
    const elsewhere = check(null, { shell: 'cmd', profile: '', agents: [{ id: 'claude', path: null, function: false, version: null, elsewhere: { path: 'C:\\Users\\me\\.local\\bin\\claude.exe', line } }, { id: 'codex', path: null, function: false, version: null }] });
    await act(async () => root.render(<AgentInstall agent="claude" why="before" initial={elsewhere} onInstall={vi.fn()}/>)); await flush();
    const panel = host.querySelector('[aria-label="Install Claude Code"]')!;
    expect(panel.textContent).toContain('Windows does not find the claude command there.');
    expect(panel.querySelector('.hs-install-path')!.textContent).toContain('Run this in PowerShell to add it to your user PATH:' + line);
    // Review 17904 P3-2: the app's own PATH is old too, so it must be opened again after the background stops
    expect(panel.textContent).toContain('Stop the background processes in Settings → Harnesses → Background processes, quit Agent MCR and open it again, then start the session.');
  });

  it('offers Start anyway while the agent is not found, and Check again looks in the session\'s folder (review 17904 P2-1)', async () => {
    const onStart = vi.fn(); const onStartAnyway = vi.fn();
    await act(async () => root.render(<AgentInstall agent="claude" why="before" folder="~/work/app" cwd="/Users/me/work/app" initial={check(null)} onInstall={vi.fn()} onStart={onStart} onStartAnyway={onStartAnyway}/>)); await flush();
    expect(host.querySelector('.hs-install-anyway')!.textContent).toContain('Start anyway starts Claude Code as asked.');
    await act(async () => byText('Start anyway')!.click());
    expect(onStartAnyway).toHaveBeenCalledTimes(1);
    expect(onStart).not.toHaveBeenCalled();
    vi.mocked(harnessApi.agentReady).mockResolvedValue({ ready: true, check: check('/Users/me/work/app/node_modules/.bin/claude') });
    await act(async () => byText('Check again')!.click()); await flush();
    // A fresh answer, never one kept from before (MCR-320 review r2, 2)
    expect(harnessApi.agentReady).toHaveBeenCalledWith('claude', '/Users/me/work/app', true);
    expect(harnessApi.agentCheck).not.toHaveBeenCalled();
    // Found: the start, and no Start anyway
    expect(byText('Start anyway')).toBeUndefined();
    expect(byText('Start Claude Code here')).toBeDefined();
  });

  it('a 127 from an agent that is found says another command was missing (review 17904 P3-4)', async () => {
    await act(async () => root.render(<AgentInstall agent="claude" why="ended" code={127} initial={check('/opt/homebrew/bin/claude')} onInstall={vi.fn()} onStart={vi.fn()}/>)); await flush();
    expect(host.textContent).toContain('Claude Code 2.1.326 was found, but the session ended at once with exit 127: a command was not found, possibly one Claude Code needs (for example node for an npm install). The terminal below shows which.');
    expect(host.textContent).not.toContain('did not find the claude command');
  });

  it('asks the check itself when it has no answer', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(check(null));
    await act(async () => root.render(<AgentInstall agent="claude" why="ended" onInstall={vi.fn()}/>)); await flush();
    expect(harnessApi.agentCheck).toHaveBeenCalledTimes(1);
    expect(host.querySelector('.hs-install-run')!.textContent).toBe('curl -fsSL https://claude.ai/install.sh | bash');
  });
});

describe('an install\'s own terminal', () => {
  const installer: Hosted = { id: 'i1', pid: 1, argv: [], cwd: '/w', started: 1, cols: 120, rows: 32, title: '', exit: null, meta: { profile: 'shell', install: 'codex-npm' } };

  it('checks once when the install ended with 0, then offers the start', async () => {
    const onStart = vi.fn(); const onInstalled = vi.fn();
    await act(async () => root.render(<InstallRun session={installer} onStart={onStart} onInstalled={onInstalled}/>)); await flush();
    expect(host.textContent).toBe('Installing Codex. Its output is below; Ctrl-C there stops it.');
    expect(harnessApi.agentCheck).not.toHaveBeenCalled();
    vi.mocked(harnessApi.agentCheck).mockResolvedValue({ ...check(null), agents: [{ id: 'claude', path: null, function: false, version: null }, { id: 'codex', path: '/opt/homebrew/bin/codex', function: false, version: '0.172.0' }] });
    await act(async () => root.render(<InstallRun session={{ ...installer, exit: { code: 0, signal: null, at: 5 } }} onStart={onStart} onInstalled={onInstalled}/>)); await flush();
    expect(harnessApi.agentCheck).toHaveBeenCalledTimes(1);
    expect(host.textContent).toContain('Codex 0.172.0 is installed. The first time it starts it asks you to sign in.');
    expect(onInstalled).toHaveBeenCalledTimes(1);
    await act(async () => byText('Start Codex here')!.click());
    expect(onStart).toHaveBeenCalled();
  });

  it('ended with 0 but still not found: says so and offers Check again; without a target there is no start', async () => {
    vi.mocked(harnessApi.agentCheck).mockResolvedValue(check(null));
    await act(async () => root.render(<InstallRun session={{ ...installer, exit: { code: 0, signal: null, at: 5 } }}/>)); await flush();
    expect(host.textContent).toContain('The install finished, but your login shell does not find the codex command yet.');
    expect(byText('Check again')).toBeDefined();
    expect(byText('Start Codex here')).toBeUndefined();
    await act(async () => root.render(<InstallRun session={{ ...installer, exit: { code: 130, signal: 'SIGINT', at: 5 } }}/>)); await flush();
    expect(host.textContent).toContain('The install ended with SIGINT.');
  });
});
