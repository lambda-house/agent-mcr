// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { HostedRow, ProgramLine, needsYou } from './SessionRow';
import type { Hosted, ReportedMode } from '../utils/harness';

let root: Root; let host: HTMLDivElement;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

const now = Date.now();
const hosted = (over: Partial<Hosted> = {}): Hosted => ({
  id: 'a', pid: 1, argv: ['claude'], cwd: '/w', started: now, cols: 80, rows: 24, title: '', lastOutput: now, exit: null, meta: { profile: 'claude' },
  harness: { name: 'build', profile: 'claude', state: 'working', since: now, precise: true, hooked: true, agentSession: null, attention: null, lastMessage: null },
  ...over,
});

it('shows what the program reports as its word under the hooks\' state, never as a state of its own (MCR-115)', async () => {
  const h = hosted({ program: { records: [{ state: 'blocked', kind: 'permission', app: 'terraform', msg: 'Apply 3 to add?', progress: 60, at: now }] } });
  await act(async () => root.render(<HostedRow hosted={h} label="build"/>));
  // One state dot, and it is the hooks'
  expect([...host.querySelectorAll('.hs-dot')].map(d => d.className)).toEqual(['hs-dot working']);
  const line = host.querySelector('.hs-program')!;
  expect(line.textContent).toBe('program terraformreportsblocked (permission) 60% · Apply 3 to add?');
  expect(line.getAttribute('title')).toContain('Not checked: any output can print this');
  expect(line.getAttribute('title')).toContain("The agent's hooks say working, and the hooks rank first.");
  // The hooks say otherwise: struck, not hidden
  expect(line.classList.contains('disagrees')).toBe(true);
  expect(host.querySelector('[role="progressbar"]')?.getAttribute('aria-valuenow')).toBe('60');
  // Nothing in it is a control
  expect(line.querySelector('button, a, input')).toBeNull();
  // And the row says nothing of the prompt it claims: no needs-you line
  expect(host.querySelector('.hs-needs')).toBeNull();
});

it('draws nothing for a program that said nothing, and a short form for the pane title', async () => {
  await act(async () => root.render(<HostedRow hosted={hosted()} label="build"/>));
  expect(host.querySelector('.hs-program')).toBeNull();
  await act(async () => root.render(<ProgramLine compact hosted={hosted({ program: { progress: { state: 'normal', value: 30, at: now } } })}/>));
  const compact = host.querySelector('span.hs-program.compact')!;
  expect(compact.textContent).toBe('programreportsprogress 30%');
  expect(compact.classList.contains('disagrees')).toBe(false);
});

it('labels a program that names itself as one of ours as a program, in plain weight (MCR-115 review)', async () => {
  await act(async () => root.render(<HostedRow hosted={hosted({ program: { records: [{ state: 'done', app: 'Supervisor', at: now }] } })} label="build"/>));
  const lead = host.querySelector('.hs-program-lead')!;
  expect(lead.textContent).toBe('program Supervisor');
  // Only the session's own name is in the row's bold title
  expect(host.querySelector('strong')!.textContent).not.toContain('Supervisor');
});

it('draws the meters in their own column: working filled, done with a check, the cockpit only when it holds anything', async () => {
  await act(async () => root.render(<HostedRow hosted={hosted({ harness: { ...hosted().harness!, status: 'running tests' } })} label="build" board={{ entries: 3, needs: 1 }}/>));
  const meters = host.querySelector('.hs-meters')!;
  // The state and since when stand in the mark, once: the status line is the agent's words alone
  expect(meters.querySelector('.hs-state.working')?.textContent).toMatch(/^Working /);
  expect(host.querySelector('.hs-status')?.textContent).toBe('running tests');
  expect(meters.querySelector('.hs-board-mark.needs')?.textContent).toBe('Cockpit 31');
  expect(meters.querySelector('.hs-board-mark')?.getAttribute('title')).toBe('Its cockpit holds 3 entries, 1 for you to act on: over its terminal');
  expect(meters.querySelector('.hs-board-needs')?.getAttribute('aria-label')).toBe('1 for you');
  // Nothing in the row is a control of its own: the row is one button
  expect(host.querySelector('button, a, input')).toBeNull();
  const done = hosted({ harness: { ...hosted().harness!, state: 'idle', lastMessage: 'Fixed', lastMessageAt: now - 120_000 } });
  await act(async () => root.render(<HostedRow hosted={done} label="build" board={{ entries: 0, needs: 0 }}/>));
  const mark = host.querySelector('.hs-state.done')!;
  expect(mark.textContent).toBe('Stopped 2m ago');
  // A check in place of the dot, with the same word for a reader that cannot see it
  expect(mark.querySelector('svg')?.getAttribute('aria-label')).toBe('idle');
  expect(host.querySelector('.hs-dot')).toBeNull();
  expect(host.querySelector('.hs-board-mark')).toBeNull();
});

it('says what a session works on, as text with no link, no claim of who named it, and no work call (MCR-427)', async () => {
  const base = hosted();
  // A row that still carried a work call (an older service) shows none of it: the Work pane is the one place for those
  const h = hosted({ ...({ lastWork: { ref: 'demo/w-5', verb: 'claim', at: now - 120_000, signIn: 'run-a:1' } } as Partial<Hosted>), harness: { ...base.harness!, refs: ['jira:MCR-30', 'demo/w-4'] } });
  await act(async () => root.render(<HostedRow hosted={h} label="build"/>));
  const line = host.querySelector('.hs-work-refs')!;
  expect(line.textContent).toBe('on jira:MCR-30, demo/w-4');
  expect(host.textContent).not.toContain('demo/w-5');
  expect(host.textContent).not.toContain('last worked');
  // Neutral (review r5, P3-2): a state file of an earlier build may hold refs a session named itself
  expect(line.getAttribute('title')).toBe('Work items of this session: jira:MCR-30, demo/w-4');
  expect(line.getAttribute('title')).not.toMatch(/given|assign|named/i);
  expect(line.querySelector('a, button')).toBeNull();
  // Nothing named, nothing drawn; an ended session shows none
  await act(async () => root.render(<HostedRow hosted={hosted()} label="build"/>));
  expect(host.querySelector('.hs-work-refs')).toBeNull();
  await act(async () => root.render(<HostedRow hosted={{ ...h, exit: { code: 0, signal: null, at: now } }} label="build"/>));
  expect(host.querySelector('.hs-work-refs')).toBeNull();
});

it('calls a session the harness hung up ended, and a crash failed', async () => {
  const row = async (exit: { code: number; signal: string | null }) => {
    await act(async () => root.render(<HostedRow hosted={hosted({ exit: { ...exit, at: Date.now() } })} label="build"/>));
    return [host.querySelector('.hs-state-text')?.textContent, host.querySelector('.hs-item-text > small')?.textContent?.split(' · ')[0]];
  };
  expect(await row({ code: 129, signal: null })).toEqual(['Exited', 'ended']);
  expect(await row({ code: 1, signal: 'Hangup: 1' })).toEqual(['Exited', 'ended']);
  expect(await row({ code: 1, signal: null })).toEqual(['Failed', 'exited with 1']);
  expect(await row({ code: 1, signal: 'Killed: 9' })).toEqual(['Failed', 'exited by Killed: 9']);
});

it('shows the Codex launch permissions and reviewer reason in Live', async () => {
  const base = hosted();
  const effectiveMode = 'workspace-write + unix sockets · automatic approval review (root ~/work)';
  const session = hosted({ harness: { ...base.harness!, profile: 'codex', effectiveMode } });
  await act(async () => root.render(<HostedRow hosted={session} label="Codex"/>));
  const group = host.querySelector('.hs-permissions')!;
  expect(group.getAttribute('aria-label')).toBe('Permissions at launch · ' + effectiveMode);
  expect([...group.children].map(c => c.getAttribute('title')?.split('\n')[0])).toEqual([
    'Workspace write access', 'Unix sockets enabled', 'Automatic approval review',
  ]);
  expect(group.closest('.hs-meters')).toBeTruthy();
  expect(host.querySelector('.hs-permission-detail')?.textContent).toContain(effectiveMode);
  expect(host.querySelector('[tabindex], button, a')).toBeNull();
  await act(async () => root.render(<HostedRow hosted={hosted({ harness: { ...base.harness!, effectiveMode: 'acceptEdits (adapter default)' } })} label="Claude"/>));
  expect(host.querySelector('.hs-permissions')).toBeNull();
});

it('keeps permission icons clear of folder names without inferring access from the reason', async () => {
  const render = (effectiveMode: string, ended = false) => act(async () => root.render(
    <HostedRow hosted={hosted({ harness: { ...hosted().harness!, profile: 'codex', effectiveMode },
      exit: ended ? { at: now, code: 0, signal: null } : null })} label="Codex" under={<small>folder</small>}/>));
  await render("workspace-write + unix sockets · operator review requested (root ~/work, Codex management policy restricts automatic approval review). Codex's managed policy can override this");
  const hints = () => [...host.querySelectorAll('.hs-permissions > span')].map(e => e.getAttribute('title')?.split('\n')[0]);
  expect(hints()).toEqual(['Workspace write access', 'Unix sockets enabled', 'Operator review requested', 'Launch restriction']);
  expect(host.querySelector('.hs-item-text > small')?.textContent).toBe('folder');
  expect(host.querySelector('.hs-meters .hs-permissions')).toBeTruthy();
  await render("workspace-write · operator review requested (root ~/work, implementers always ask the operator). Codex's managed policy can override this");
  expect(hints()).toEqual(['Workspace write access', 'Operator review requested']);
  await render('workspace-write (root ~/work + ports, network not checked, unix sockets refused: timed out)');
  expect(hints()).toEqual(['Workspace write access', 'Launch restriction']);
  await render('workspace-write (adapter default, auto-mode roots not used: invalid file)');
  expect(hints()).toEqual(['Workspace write access', 'Launch restriction']);
  await render('workspace-write + unix sockets + ports (root ~/work)');
  expect(hints()).toHaveLength(3);
  expect(hints()[2]).toContain('TCP');
  await render('read-only (profile)');
  expect(hints()).toEqual(['Read-only access']);
  await render('read-only (profile)', true);
  expect(hints()).toEqual([]);
});

it('says under the session\'s own report that work is stuck behind its input box', async () => {
  const report = (over: object) => hosted({ harness: { ...hosted().harness!, state: 'idle', attention: { kind: 'assessment', report: 'needs_human', text: 'Needs you: Which key?', since: now, ...over } } });
  const lines = () => [...host.querySelectorAll('.hs-needs')].map(l => l.textContent);
  await act(async () => root.render(<HostedRow hosted={report({})} label="build"/>));
  expect(lines()).toEqual(['Needs you: Which key?']);
  await act(async () => root.render(<HostedRow hosted={report({ waitingWork: 'A message waits' })} label="build"/>));
  expect(lines()).toEqual(['Needs you: Which key?', 'A message waits']);
  // Behind a done report as well
  await act(async () => root.render(<HostedRow hosted={report({ kind: 'notification', report: 'done', text: 'Done: built', waitingWork: 'A message waits' })} label="build"/>));
  expect(lines()).toEqual(['Done: built', 'A message waits']);
});

it('marks a session whose agent reports no limits, as its word and no need of the person (MCR-702)', async () => {
  const at = now - 5 * 60_000;
  const reported = (over: Partial<ReportedMode>): Hosted => {
    const h = hosted({});
    return { ...h, harness: { ...h.harness!, state: 'idle', modeNow: { mode: 'danger-full-access, approvals never', unrestricted: true, reportedBy: 'agent', reportedAt: at, stale: false, ...over } } as Hosted['harness'] };
  };
  const badge = () => host.querySelector('.hs-unrestricted');
  const draw = (h: Hosted) => act(async () => root.render(<HostedRow hosted={h} label="build"/>));
  await draw(reported({ mode: 'workspace-write, approvals never', unrestricted: false }));
  expect(badge()).toBeNull();
  const meters = host.querySelector('.hs-meters')!.outerHTML;
  const open = reported({});
  await draw(open);
  expect(badge()!.textContent).toBe('Unrestricted');
  const tip = badge()!.getAttribute('title')!;
  expect(tip).toContain('Its agent reported 5');
  expect(tip).toContain('danger-full-access, approvals never');
  expect(tip).toContain('did not check');
  expect(host.querySelector('.hs-meters')!.outerHTML).toBe(meters);
  expect(host.querySelector('.hs-needs')).toBeNull();
  expect(needsYou(open)).toBe(false);
  await draw(reported({ stale: true }));
  expect(badge()!.textContent).toBe('Unrestricted when last reported');
  expect(badge()!.getAttribute('title')).toContain('may be in another mode by now');
  // Not known is not limited, and no claim that it is unrestricted
  const unknown = () => host.querySelector('.hs-mode-unknown');
  expect(unknown()).toBeNull();
  const lost = reported({ mode: 'unknown sandbox, approvals never', unrestricted: null });
  await draw(lost);
  expect(badge()).toBeNull();
  expect(unknown()!.textContent).toBe('Mode unknown');
  expect(unknown()!.getAttribute('title')).toContain('may be working without limits');
  expect(needsYou(lost)).toBe(false);
  await draw({ ...lost, exit: { code: 0, at: now } as Hosted['exit'] });
  expect(unknown()).toBeNull();
  await draw({ ...open, exit: { code: 0, at: now } as Hosted['exit'] });
  expect(badge()).toBeNull();
  await draw(hosted({}));
  expect(badge()).toBeNull();
});

it('says that a shell keeps a handed-off unit member open, and not which (MCR-660)', async () => {
  const kept = hosted({ keptByShell: true, shells: [{ pid: 7, command: 'secret-build --token', started: now }] });
  const mark = () => [...host.querySelectorAll('.hs-can-end')].map(e => e.outerHTML).join('');
  await act(async () => root.render(<HostedRow hosted={kept} label="build"/>));
  expect(host.querySelector('.hs-can-end')!.textContent).toBe('Kept open by a shell');
  expect(mark()).not.toContain('secret-build');
  // At work again, or ended: nothing is said
  await act(async () => root.render(<HostedRow hosted={{ ...kept, keptByShell: undefined }} label="build"/>));
  expect(mark()).toBe('');
  await act(async () => root.render(<HostedRow hosted={{ ...kept, exit: { code: 0, at: now } as Hosted['exit'] }} label="build"/>));
  expect(mark()).toBe('');
});

it('shows what the watchdog found, and nothing of it once the session ended (MCR-726)', async () => {
  const stuck = hosted({ flags: ['May be stuck', 'It waits'] });
  const lines = () => [...host.querySelectorAll('.hs-needs')].map(e => e.textContent);
  await act(async () => root.render(<HostedRow hosted={stuck} label="build"/>));
  expect(lines()).toEqual(['May be stuck', 'It waits']);
  await act(async () => root.render(<HostedRow hosted={{ ...stuck, exit: { code: 0, at: now } as Hosted['exit'] }} label="build"/>));
  expect(lines()).toEqual([]);
});

it('shows that an executor can be ended beside its other marks, as no need of the person (MCR-702)', async () => {
  const idle = hosted({ canBeEnded: true, openTasks: 0 });
  idle.harness = { ...idle.harness!, state: 'idle', attention: { kind: 'notification', report: 'done', text: 'Built', since: now } } as Hosted['harness'];
  await act(async () => root.render(<HostedRow hosted={{ ...idle, canBeEnded: undefined }} label="build"/>));
  const without = ['.hs-meters', '.hs-needs'].map(c => host.querySelector(c)!.outerHTML);
  expect(host.querySelector('.hs-can-end')).toBeNull();
  await act(async () => root.render(<HostedRow hosted={idle} label="build"/>));
  expect(host.querySelector('.hs-can-end')!.textContent).toBe('Can be ended');
  // The state mark and the report's line are what they were
  expect(['.hs-meters', '.hs-needs'].map(c => host.querySelector(c)!.outerHTML)).toEqual(without);
  expect(needsYou({ ...idle, harness: { ...idle.harness!, attention: null } })).toBe(false);
  await act(async () => root.render(<HostedRow hosted={{ ...idle, exit: { code: 0, at: now } as Hosted['exit'] }} label="build"/>));
  expect(host.querySelector('.hs-can-end')).toBeNull();
});
