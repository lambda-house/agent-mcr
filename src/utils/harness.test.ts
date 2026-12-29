import { describe, expect, it } from 'vitest';
import { normalizeLiveList } from '../store';
import { startAsksText, agentProfileLabel, agentProfileTitle, launchProfile, canRestart, endedLinks, sessionResolver, canUnlockStore, clearableHold, DEFAULT_LIVE_LIST, folderVisibility, temporaryFolder, type DirSection, gist, heldNote, hostedLabel, hostedState, pastedImage, needLinks, pointerMatcher, pointerSpans, programHint, runningFor, secretStoreName, sessionLinks, sessionReference, sessionSummary, stateMark, shellQuote, showHostedRow, endedExecutor, type Hosted, relationRows, executorsBelow, branchRequest, keptWorktreeNote, heldCheckout, heldCheckoutNote, heldCheckoutsNote, supervisorChoices, reportGroups, type Report, directorySections, pathBelow, subfolderTag, type Resumable, unframe, frameStart, frameReplay } from './harness';

const hosted = (over: Partial<Hosted> = {}): Hosted => ({ id: 'a', pid: 1, argv: ['/bin/zsh', '-l', '-i', '-c', 'exec codex'], cwd: '/w', started: 0, cols: 80, rows: 24, title: '', lastOutput: 0, exit: null, meta: {}, ...over });

it('names the secret store of each system, and offers an unlock only for the Linux keyring', () => {
  expect(secretStoreName('macos')).toBe('the macOS Keychain');
  expect(secretStoreName('windows')).toBe('Windows Credential Manager');
  expect(secretStoreName('linux')).toBe('your desktop keyring');
  expect(['macos', 'windows', 'linux'].filter(p => canUnlockStore(p as 'macos'))).toEqual(['linux']);
});

it('shows running rows and applies the ended-row grace from the exit time', () => {
  const ended = hosted({ exit: { code: 1, signal: null, at: 1000 } });
  expect(showHostedRow(hosted(), 1000)).toBe(true);
  expect(showHostedRow(ended, 1000)).toBe(false);
  expect(showHostedRow(ended, 30_999, 30_000)).toBe(true);
  expect(showHostedRow(ended, 31_000, 30_000)).toBe(false);
  // MCR-233: an ended session that holds a managed worktree stays listed, for Close session to check the checkout
  const holding = { name: '', profile: 'claude', state: 'exited' as const, since: 1, precise: true, agentSession: null, lastMessage: null, attention: null, worktree: { path: '/w/wt/lane' } };
  expect(showHostedRow({ ...ended, harness: holding }, 1000)).toBe(true);
  expect(showHostedRow({ ...ended, harness: { ...holding, worktree: undefined } }, 1000)).toBe(false);
});

describe('an ended executor kept for its worktree (MCR-600)', () => {
  const harness = { name: '', profile: 'claude', state: 'exited' as const, since: 1, precise: true, agentSession: null, lastMessage: null, attention: null, supervisor: 'lead', createdBy: 'lead', worktree: { path: '/w/wt/lane' } };
  const exit = (code: number, signal: string | null = null) => ({ code, signal, at: 1000 });
  const executor = (over: Partial<Hosted> = {}, tracked: Partial<typeof harness> | object = {}) => hosted({ exit: exit(0), harness: { ...harness, ...tracked }, ...over });

  it.each([
    ['left with 0', exit(0)], ['hung up by executor_end, macOS', exit(1, 'Hangup: 1')], ['hung up, Linux', exit(1, 'Hangup')], ['caught the hangup', exit(129)],
  ])('moves out of the folders when it %s', (_, how) => {
    expect(endedExecutor(executor({ exit: how }))).toBe(true);
    expect(showHostedRow(executor({ exit: how }), 1000)).toBe(false);
  });

  it.each([
    ['it runs', executor({ exit: null }, { state: 'idle' })],
    ['it failed', executor({ exit: exit(1) })],
    ['its agent was not found', executor({ exit: exit(127), missingAgent: 'claude' })],
    ['it was killed', executor({ exit: exit(1, 'Killed: 9') })],
    ['it has an open done report', executor({}, { attention: { kind: 'notification', report: 'done', text: 'Built', since: 5 } })],
    ['it has an open question', executor({}, { attention: { kind: 'assessment', report: 'needs_human', text: 'Which?', since: 5 } })],
    ['the person started it', executor({}, { createdBy: null, supervisor: null })],
    ['the person started it and connected it to a supervisor', executor({}, { createdBy: null })],
    ['an earlier service does not say who started it', executor({}, { createdBy: undefined })],
  ])('keeps its row when %s', (_, h) => {
    expect(endedExecutor(h)).toBe(false);
    expect(showHostedRow(h, 1000)).toBe(true);
  });

  it('stays an ended executor when its supervisor is gone, and is none without a worktree', () => {
    expect(endedExecutor(executor({}, { supervisor: null }))).toBe(true);
    const released = executor({}, { worktree: undefined });
    expect([endedExecutor(released), showHostedRow(released, 1000)]).toEqual([false, false]);
  });
});

function transfer(items: { kind: string; type: string }[]): DataTransfer {
  const file = new File([new Uint8Array([1])], 'x.png', { type: 'image/png' });
  return { items: items.map(i => ({ ...i, getAsFile: () => (i.kind === 'file' ? file : null) })) } as unknown as DataTransfer;
}

describe('session summary', () => {
  const tracked = (over: object) => hosted({ harness: { name: '', profile: 'claude', state: 'idle', since: 1_000, precise: true, agentSession: null, attention: null, lastMessage: null, ...over } as Hosted['harness'] });
  const now = 1_000 + 12 * 60_000;
  it('takes the first plain line of a message', () => {
    expect(gist('\n## Done\n\nMore below')).toBe('Done');
    expect(gist('```\ncode\n```')).toBe('code');
    expect(gist('- **Fixed** the `parser` ([PR](https://x/1))')).toBe('Fixed the parser (PR)');
    expect(gist('x'.repeat(300), 20)).toBe(`${'x'.repeat(19)}…`);
  });
  it('says what a working session does and what an idle one finished with', () => {
    expect(sessionSummary(tracked({ state: 'working', status: 'running the regrade' }), now)).toMatchObject({ lead: 'Working 12m', text: 'running the regrade' });
    // Still shown at work without a status: how long it has been at it
    expect(sessionSummary(tracked({ state: 'working' }), now)).toMatchObject({ lead: 'Working 12m', text: '' });
    // A turn that ended (the task may go on): how its last message begins, timed from when it ended; the rest is in the tooltip
    const done = sessionSummary(tracked({ status: 'reviewing', lastMessage: '**All 69 tests pass.**\n\nDetails…', lastMessageAt: now - 5 * 60_000 }), now);
    expect(done).toMatchObject({ lead: 'Stopped 5m ago', text: 'All 69 tests pass.' });
    expect(done?.full).toBe('Status: reviewing\n\nLast message:\n**All 69 tests pass.**\n\nDetails…');
    // No message yet: its own status
    expect(sessionSummary(tracked({ status: 'waiting for CI' }), now)).toMatchObject({ lead: 'Idle 12m', text: 'waiting for CI' });
    expect(sessionSummary(tracked({}), now)).toBeNull();
    expect(sessionSummary(hosted({ exit: { code: 0, signal: null, at: 1 } }), now)).toBeNull();
  });
  it('marks a row with its state and since when, working and done apart', () => {
    expect(stateMark(tracked({ state: 'working', status: 'running the regrade' }), now)).toEqual({ kind: 'working', label: 'Working 12m' });
    // A finished turn is done, timed from its last message; an idle session that said nothing is idle
    expect(stateMark(tracked({ lastMessage: 'All 69 tests pass.', lastMessageAt: now - 5 * 60_000 }), now)).toEqual({ kind: 'done', label: 'Stopped 5m ago' });
    expect(stateMark(tracked({}), now)).toEqual({ kind: 'idle', label: 'Idle 12m' });
    expect(stateMark(tracked({ state: 'waiting', lastMessage: 'May I?' }), now)).toEqual({ kind: 'waiting', label: 'Waiting for you' });
    expect(stateMark(tracked({ state: 'starting' }), now)).toEqual({ kind: 'starting', label: 'Starting' });
    // No hooks, or a plain shell: it runs, and an ended one says how
    expect(stateMark(hosted({}), now)).toEqual({ kind: 'running', label: 'Running' });
    expect(stateMark(hosted({ exit: { code: 0, signal: null, at: now } }), now)).toEqual({ kind: 'exited', label: 'Exited' });
    expect(stateMark(hosted({ exit: { code: 1, signal: null, at: now } }), now)).toEqual({ kind: 'failed', label: 'Failed' });
  });
});

describe('harness helpers', () => {
  it('replaces generic agent names with indexed conversation titles while keeping assigned names', () => {
    const session = hosted({ title: 'Codex | /work/api', meta: { profile: 'codex', label: 'Codex' }, harness: { name: 'Codex', named: false, profile: 'codex', since: 0, precise: true, agentSession: 'conversation', attention: null, lastMessage: null, state: 'idle' } });
    const titles = { conversation: 'Fix authentication retries' };
    expect(hostedLabel(session, titles)).toBe('Fix authentication retries');
    expect(hostedLabel({ ...session, meta: { ...session.meta, name: 'Reviewer' } }, titles)).toBe('Reviewer');
    expect(hostedLabel({ ...session, harness: { ...session.harness!, named: true } }, titles)).toBe('Codex');
    expect(hostedLabel({ ...session, harness: { ...session.harness!, name: 'API maintainer' } }, titles)).toBe('API maintainer');
    expect(hostedLabel(session)).toBe('Codex');
  });
  it('reads no name from what Qwen Code puts before the folder in its title', () => {
    const qwen = (title: string) => hosted({ title, cwd: '/work/api', meta: { profile: 'qwen', label: 'Qwen Code' }, harness: { name: '', named: false, profile: 'qwen', since: 0, precise: true, agentSession: 'conversation', attention: null, lastMessage: null, state: 'idle' } });
    // Its title is its status glyph, `Qwen - ` and the folder, padded to 80 characters
    for (const title of ['Qwen - api', '\u25d0 Qwen - api', '\u2733 Qwen - api'.padEnd(80), 'Qwen', '\u25d0 Qwen - Qwen Code']) expect(hostedLabel(qwen(title))).toBe('Qwen Code');
    // A name the session has there stays
    expect(hostedLabel(qwen('\u25d0 Qwen - parser review'.padEnd(80)))).toBe('parser review');
    expect(canRestart(qwen('Qwen - api'))).toBe(true);
    expect(canRestart({ ...qwen('Qwen - api'), exit: { code: 0, signal: null, at: 1 } })).toBe(false);
  });
  it('restarts an agent and the Supervisor on whatever it runs, never a terminal (MCR-406 review r1)', () => {
    const on = (profile: string, role?: string) => hosted({ cwd: '/w', meta: { profile, label: profile, ...(role ? { role } : {}) } });
    expect(canRestart(on('claude'))).toBe(true);
    expect(canRestart(on('pi'))).toBe(false);
    expect(canRestart(on('shell'))).toBe(false);
    // A bare Supervisor of an earlier build on Pi: Restart reaches its move to the role
    expect(canRestart(on('pi', 'supervisor'))).toBe(true);
    expect(canRestart({ ...on('pi', 'supervisor'), exit: { code: 0, signal: null, at: 1 } })).toBe(false);
    // ... not under an older service, whose restart refuses it (review r2)
    expect(canRestart(on('pi', 'supervisor'), true)).toBe(false);
    expect(canRestart(on('claude', 'supervisor'), true)).toBe(true);
    // ... nor a bare Codex one there: the older service would start another bare Codex Supervisor (review r6, 2)
    expect(canRestart(on('codex', 'supervisor'), true)).toBe(false);
    expect(canRestart(on('codex', 'supervisor'))).toBe(true);
  });
  it('escapes pasted paths the way Terminal does for dropped files', () => {
    expect(shellQuote('/Users/me/Library/Caches/agent-mcr/a.png')).toBe('/Users/me/Library/Caches/agent-mcr/a.png');
    expect(shellQuote("/tmp/my shot (1)'s.png")).toBe("/tmp/my\\ shot\\ \\(1\\)\\'s.png");
  });
  it('takes an image only when the clipboard holds no text', () => {
    expect(pastedImage(transfer([{ kind: 'file', type: 'image/png' }]))?.name).toBe('x.png');
    expect(pastedImage(transfer([{ kind: 'string', type: 'text/plain' }, { kind: 'file', type: 'image/png' }]))).toBeNull();
    expect(pastedImage(transfer([{ kind: 'file', type: 'application/pdf' }]))).toBeNull();
    expect(pastedImage(null)).toBeNull();
  });
  it('labels sessions and reads their exit state', () => {
    expect(hostedLabel(hosted({ meta: { label: 'Claude Code' } }))).toBe('Claude Code');
    expect(hostedLabel(hosted())).toBe('codex');
    expect(hostedState(hosted())).toBe('running');
    expect(hostedState(hosted({ exit: { code: 0, signal: null, at: 1 } }))).toBe('exited');
    expect(hostedState(hosted({ exit: { code: 1, signal: null, at: 1 } }))).toBe('failed');
    // A hangup is how the harness ends a session: Claude Code leaves with 129, others by the signal itself
    for (const exit of [{ code: 129, signal: null }, { code: 1, signal: 'Hangup: 1' }, { code: 1, signal: 'Hangup' }, { code: 0, signal: 'HUP' }]) expect(hostedState(hosted({ exit: { ...exit, at: 1 } }))).toBe('exited');
    for (const exit of [{ code: 137, signal: null }, { code: 1, signal: 'Killed: 9' }, { code: 1, signal: 'Segmentation fault: 11' }]) expect(hostedState(hosted({ exit: { ...exit, at: 1 } }))).toBe('failed');
    const tracked = { name: 'reviewer', profile: 'claude', since: 0, precise: true, agentSession: null, attention: null, lastMessage: null };
    expect(hostedState(hosted({ harness: { ...tracked, state: 'waiting' } }))).toBe('waiting');
    expect(hostedState(hosted({ harness: { ...tracked, state: 'unknown' } }))).toBe('running');
    expect(hostedState(hosted({ harness: { ...tracked, state: 'working' }, exit: { code: 0, signal: null, at: 1 } }))).toBe('exited');
    expect(hostedLabel(hosted({ meta: { label: 'Claude Code' }, harness: { ...tracked, state: 'idle' } }))).toBe('reviewer');
  });
});

describe('session reference', () => {
  it('carries nothing a shell would run or that ends the quotes or the line', () => {
    const named = (name: string) => sessionReference(hosted({ meta: { label: 'Claude Code', profile: 'claude', name } } as Partial<Hosted>));
    expect(named('Fixing tests')).toMatch(/^mcr:\S+ 'Fixing tests'$/);
    expect(named('a $(rm -rf ~) `id` \\ "b" \'c\'\nrm\u001b[0m')).toMatch(/^mcr:\S+ 'a \(rm -rf ~\) id {2}b crm\[0m'$/);
  });
});

describe('session pointers in terminal text', () => {
  const live = new Set(['a27f56d8749b', '5f7c7dccd5aa']);
  const links = (text: string) => sessionLinks(text, id => live.has(id));
  it('finds mcr:<id> of a known session, with where it is', () => {
    expect(links('type this in mcr:a27f56d8749b now')).toEqual([{ start: 13, end: 29, id: 'a27f56d8749b' }]);
    expect(links("(mcr:5f7c7dccd5aa 'Fixing tests'), then mcr:a27f56d8749b.").map(l => l.id)).toEqual(['5f7c7dccd5aa', 'a27f56d8749b']);
  });
  it('leaves an unknown id, a bare id and near misses as plain text', () => {
    expect(links('mcr:000000000000')).toEqual([]);
    expect(links('session a27f56d8749b')).toEqual([]);
    expect(links('mcr:a27f56d8749')).toEqual([]);
    expect(links('mcr:a27f56d8749b0')).toEqual([]);
    expect(links('mcr:A27F56D8749B')).toEqual([]);
    expect(links('xmcr:a27f56d8749b agent-mcr:a27f56d8749b')).toEqual([]);
    expect(links('mcr:<id>')).toEqual([]);
  });
});

describe('supervisors and executors', () => {
  const session = (id: string, cwd: string, supervisor?: string): Hosted => ({
    id, pid: 1, argv: ['claude'], cwd, started: 1, cols: 120, rows: 32, title: '', lastOutput: 1, exit: null,
    meta: { profile: 'claude', label: 'Claude Code' }, harness: { profile: 'claude', state: 'idle', name: id, supervisor } as Hosted['harness'],
  });

  it('lists a folder as trees: two supervisors, a three-level chain and an independent session', () => {
    const all = [
      session('lead', '/w'), session('solo', '/w'), session('worker', '/w', 'lead'), session('second', '/w'),
      session('helper', '/w', 'worker'), session('aide', '/w', 'second'), session('remote', '/other', 'lead'),
    ];
    const rows = relationRows(all.filter(h => h.cwd === '/w'), all);
    expect(rows.map(r => `${r.session.id}:${r.depth}`)).toEqual(['lead:0', 'worker:1', 'helper:2', 'solo:0', 'second:0', 'aide:1']);
    // An executor in another folder counts for its supervisor, and names it where it is listed
    expect(rows[0].executors).toBe(2);
    expect(rows.find(r => r.session.id === 'solo')?.executors).toBe(0);
    const elsewhere = relationRows(all.filter(h => h.cwd === '/other'), all);
    expect(elsewhere.map(r => [r.session.id, r.depth, r.elsewhere?.id])).toEqual([['remote', 0, 'lead']]);
  });

  it('keeps every session when a relation points nowhere or in a circle', () => {
    const all = [session('a', '/w', 'b'), session('b', '/w', 'a'), session('c', '/w', 'gone')];
    expect(relationRows(all, all).map(r => r.session.id).sort()).toEqual(['a', 'b', 'c']);
    expect([...executorsBelow('a', all)].sort()).toEqual(['a', 'b']);
  });

  it('knows who is below a session, so it is not offered as its supervisor', () => {
    const all = [session('lead', '/w'), session('worker', '/w', 'lead'), session('helper', '/w', 'worker'), session('solo', '/w')];
    expect([...executorsBelow('lead', all)].sort()).toEqual(['helper', 'worker']);
    expect(executorsBelow('solo', all).size).toBe(0);
  });
});

describe('executors in a folder below their supervisor (MCR-133)', () => {
  const session = (id: string, cwd: string, supervisor?: string, started = 1): Hosted => ({
    id, pid: 1, argv: ['claude'], cwd, started, cols: 120, rows: 32, title: '', lastOutput: 1, exit: null,
    meta: { profile: 'claude', label: 'Claude Code' }, harness: { profile: 'claude', state: 'idle', name: id, supervisor } as Hosted['harness'],
  });
  const past = (id: string, cwd: string, modified = 5): Resumable => ({ agent: 'claude', id, cwd, modified });
  const lead = '/u/work/teob-ai';
  const wt = (name: string, under = lead) => `${under}/.claude/worktrees/${name}`;
  /** Each section as `path: rows`, a row as `id:depth[tag]` */
  const shape = (sessions: Hosted[], resumable: Resumable[] = [], pinned: string[] = []) => directorySections(sessions, resumable, pinned).map(d => {
    const tag = (cwd: string) => subfolderTag(d.path, cwd)?.tag;
    const rows = relationRows(d.sessions, sessions).map(r => `${r.session.id}:${r.depth}${tag(r.session.cwd) ? `[${tag(r.session.cwd)}]` : ''}`);
    const earlier = d.earlier.map(r => `${r.id}${tag(r.cwd) ? `[${tag(r.cwd)}]` : ''}`);
    return `${d.path}: ${rows.join(' ')}${earlier.length ? ` | ${earlier.join(' ')}` : ''}`;
  });

  it('lists an executor in <lead>/.claude/worktrees/x under its lead, tagged x, with the full path to show', () => {
    const all = [session('lead', lead), session('x', wt('agent-mcr-129'), 'lead'), session('y', wt('agent-mcr-130'), 'lead')];
    expect(shape(all)).toEqual([`${lead}: lead:0 x:1[agent-mcr-129] y:1[agent-mcr-130]`]);
    expect(subfolderTag(lead, wt('agent-mcr-129'))).toEqual({ tag: 'agent-mcr-129', path: wt('agent-mcr-129') });
    expect(subfolderTag(lead, lead)).toBeNull();
  });

  it('groups a lead, engineer and two validators by checkout regardless of location or state', () => {
    const repo = '/work/repo';
    const tree = (id: string, path: string, branch: string | null, up?: string) => {
      const h = session(id, path, up);
      h.harness!.liveTree = { repo, path, branch };
      return h;
    };
    const all = [tree('lead', '/work/lead', 'main-task'), tree('dev', '/work/code', 'dev', 'lead'),
      tree('one', '/work/repo/check', null, 'lead'), tree('two', '/tmp/other', null, 'lead')];
    const sections = () => directorySections(all, [], []);
    expect(sections().map(d => [d.path, d.sessions.map(h => h.id)])).toEqual([[repo, ['lead', 'dev', 'one', 'two']]]);
    all[1].harness!.state = 'working';
    expect(folderVisibility(sections(), DEFAULT_LIVE_LIST).shown.map(d => d.path)).toEqual([repo]);
    expect(subfolderTag(repo, all[3].cwd, all[3].harness!.liveTree)).toEqual({ tag: 'scratch', path: '/tmp/other' });
  });

  it('keeps checkout history together in either conversation order below a listed parent', () => {
    const repo = '/work/repo', path = '/side';
    const own = past('own', repo, 4);
    const tree = { ...past('tree', path, 5), liveTree: { path, repo, branch: 'fix' } };
    for (const history of [[own, tree], [tree, own]]) {
      const sections = directorySections([session('lead', '/work')], history, []);
      expect(sections.map(d => [d.path, d.earlier.map(r => r.id)])).toEqual([['/work', []], [repo, ['tree', 'own']]]);
    }
  });

  it('keeps worktree history under the repository when its executor leaves the lead', () => {
    const repo = '/repo', path = '/work/lane';
    const executor = session('dev', path, 'lead');
    const liveTree = { path, repo, branch: 'fix' };
    executor.harness!.liveTree = liveTree;
    const history = [{ ...past('old', path), liveTree }];
    const lead = session('lead', '/work');
    for (const all of [[lead, executor], [lead], []]) {
      const sections = directorySections(all, history, []);
      expect(sections.find(d => d.earlier.length)?.path).toBe(repo);
      if (all.includes(executor)) expect(sections.find(d => d.sessions.includes(executor))?.path).toBe('/work');
    }
  });

  it('keeps a pinned worktree and its history together even below its supervisor', () => {
    const path = '/work/repo/long';
    const h = session('dev', path, 'lead');
    const liveTree = { path, repo: '/work/repo', branch: 'long-lived' };
    h.harness!.liveTree = liveTree;
    const history = [{ ...past('old', path), liveTree }];
    const all = [session('lead', '/work/repo'), h];
    expect(directorySections(all, history, [path]).find(d => d.pinned)).toMatchObject({ path, sessions: [h], earlier: history });
    expect(directorySections(all, history, []).map(d => d.path)).toEqual(['/work/repo']);
    expect(directorySections([session('plain', '/work/repo/wt/unknown')], [], [])[0].path).toBe('/work/repo/wt/unknown');
  });

  it('lists a two-level executor in tree order under its supervisor', () => {
    const inner = wt('helper', wt('x'));
    const all = [session('lead', lead), session('x', wt('x'), 'lead'), session('solo', lead), session('helper', inner, 'x')];
    expect(shape(all)).toEqual([`${lead}: lead:0 x:1[x] helper:2[helper] solo:0`]);
  });

  it('keeps an executor in its supervisor\'s own folder with it when that supervisor moves up', () => {
    const all = [session('lead', '/a'), session('worker', '/a/w', 'lead'), session('helper', '/a/w', 'worker'), session('mate', '/a/w/x', 'helper')];
    expect(shape(all)).toEqual(['/a: lead:0 worker:1[w] helper:2[w] mate:3[x]']);
  });

  it('does not hide a section as gone for a gone worktree listed in it', () => {
    const ended = (h: Hosted): Hosted => ({ ...h, exit: { code: 0, signal: null, at: 9 } });
    const sections = directorySections([ended(session('lead', '/a')), { ...ended(session('x', '/a/w', 'lead')), cwdGone: true }],
      [past('own', '/a'), { ...past('wt', '/a/v'), gone: true }], []);
    const { shown, hidden } = folderVisibility(sections, DEFAULT_LIVE_LIST);
    expect(shown.map(d => d.path)).toEqual(['/a']);
    expect(hidden).toEqual([]);
    // Its own folder gone still hides it
    const gone = directorySections([{ ...ended(session('lead', '/a')), cwdGone: true }], [], []);
    expect(folderVisibility(gone, DEFAULT_LIVE_LIST).hidden.map(h => [h.section.path, h.reason])).toEqual([['/a', 'gone']]);
  });

  it('keeps an executor outside its supervisor\'s folder where it was, naming its supervisor', () => {
    const all = [session('lead', lead), session('far', '/u/work/infra', 'lead')];
    expect(shape(all)).toEqual(['/u/work/infra: far:0', `${lead}: lead:0`]);
    expect(relationRows(all.filter(h => h.cwd === '/u/work/infra'), all)[0].elsewhere?.id).toBe('lead');
  });

  it('keeps an executor of the root Supervisor in its own folder', () => {
    const root = { ...session('root', '/u/sup'), meta: { profile: 'claude', label: 'Claude Code', role: 'supervisor' } } as Hosted;
    expect(shape([root, session('x', '/u/sup/x', 'root')]).sort()).toEqual(['/u/sup/x: x:0', '/u/sup: root:0']);
  });

  it('gives a subfolder its own section for a session that is not such an executor', () => {
    const all = [session('lead', lead), session('x', wt('x'), 'lead'), session('own', wt('x')), session('other', wt('o'), 'someone-else')];
    expect(shape(all)).toEqual([`${lead}: lead:0 x:1[x]`, `${wt('o')}: other:0`, `${wt('x')}: own:0`]);
  });

  it('folds earlier conversations from a folder inside a listed section into it, with the same tag', () => {
    const all = [session('lead', lead), session('x', wt('x'), 'lead')];
    const history = [past('old-x', wt('x'), 9), past('old-y', wt('y'), 7), past('old-lead', lead, 8), past('deep', `${wt('y')}/sub`, 6), past('far', '/u/work/infra', 3)];
    expect(shape(all, history)).toEqual([
      `${lead}: lead:0 x:1[x] | old-x[x] old-lead old-y[y] deep[sub]`,
      '/u/work/infra:  | far',
    ]);
    // The nearest listed section takes them: a pinned subfolder keeps its own
    expect(shape(all, history, [wt('y')])).toEqual([
      `${lead}: lead:0 x:1[x] | old-x[x] old-lead`,
      '/u/work/infra:  | far',
      `${wt('y')}:  | old-y deep[sub]`,
    ]);
  });

  it('does not let a folder with nothing but history gather another\'s', () => {
    expect(shape([], [past('a', '/u/w', 2), past('b', '/u/w/sub', 1)])).toEqual(['/u/w:  | a', '/u/w/sub:  | b']);
  });

  it('tells inside by whole folder names', () => {
    expect(pathBelow('/a/teob-ai', '/a/teob')).toBe('');
    expect(pathBelow('/a/teob/x', '/a/teob')).toBe('x');
    expect(pathBelow('/a/teob/x/', '/a/teob/')).toBe('x');
    expect(pathBelow('/a/teob', '/a/teob')).toBe('');
    expect(pathBelow('/a', '/')).toBe('a');
    expect(pathBelow('C:\\w\\x\\y', 'C:\\w')).toBe('x/y');
    const all = [session('lead', '/a/teob'), session('x', '/a/teob-ai', 'lead')];
    expect(shape(all, [past('p', '/a/teob-ai/z')])).toEqual(['/a/teob: lead:0', '/a/teob-ai: x:0 | p[z]']);
  });
});

describe('reports by supervisor', () => {
  const session = (id: string, supervisor?: string, exit = false): Hosted => ({
    id, pid: 1, argv: ['claude'], cwd: '/w', started: 1, cols: 120, rows: 32, title: '', lastOutput: 1, exit: exit ? { code: 0, signal: null, at: 9 } : null,
    meta: { profile: 'claude', label: 'Claude Code' }, harness: { profile: 'claude', state: 'idle', supervisor } as Hosted['harness'],
  });
  const report = (id: string, from: string, kind: Report['kind'], created: number, supervisor?: string): Report => ({ id, session: from, name: from.toUpperCase(), cwd: '/w', kind, text: id, created, supervisor });
  const shape = (reports: Report[], hosted: Hosted[]) => reportGroups(reports, hosted).map(g => [g.session, g.rows.map(r => `${r.report.id}:${r.depth}`).join(' ')]);

  it('puts a supervisor first with its status on top, then its executors and theirs', () => {
    const hosted = [session('lead'), session('worker', 'lead'), session('helper', 'worker'), session('solo'), session('second'), session('aide', 'second')];
    const reports = [
      report('r1', 'worker', 'done', 1), report('r2', 'lead', 'done', 2), report('r3', 'solo', 'done', 3), report('r4', 'lead', 'status', 4),
      report('r5', 'helper', 'needs_human', 5), report('r6', 'worker', 'status', 6), report('r7', 'worker', 'done', 7), report('r8', 'aide', 'done', 8), report('r9', 'lead', 'done', 9),
    ];
    expect(shape(reports, hosted)).toEqual([
      // The group with the newest report first; 'second' has no report itself and still heads its group
      ['lead', 'r4:0 r9:0 r2:0 r6:1 r7:1 r1:1 r5:2'],
      ['second', 'r8:1'],
      ['', 'r3:0'],
    ]);
    const [lead, second] = reportGroups(reports, hosted);
    expect([lead.name, lead.live, second.name, second.live]).toEqual(['LEAD', true, 'Claude Code', true]);
  });

  it('keeps a session that ended under the supervisor its report names, and lists the rest newest first', () => {
    const hosted = [session('lead'), session('left', undefined, true), session('free')];
    const reports = [
      report('r1', 'gone', 'done', 1, 'lead'), report('r2', 'left', 'done', 2, 'lead'), report('r3', 'free', 'done', 3, 'lead'),
      report('r4', 'orphan', 'done', 4, 'nobody'), report('r5', 'old', 'done', 5),
    ];
    expect(shape(reports, hosted)).toEqual([
      // 'nobody' is known from a report only: its group says that it ended
      ['nobody', 'r4:1'],
      // 'free' is live and works for nobody now: what its old report recorded does not count
      ['lead', 'r1:1 r2:1'],
      ['', 'r5:0 r3:0'],
    ]);
    expect(reportGroups(reports, hosted).map(g => [g.name, g.live])).toEqual([['nobody', false], ['Claude Code', true], ['', false]]);
  });

  it('gives a supervisor its group before any executor has reported', () => {
    const root = { ...session('root'), meta: { role: 'supervisor' } };
    const hosted = [root, session('lead'), session('worker', 'lead'), session('solo')];
    const was = { ...report('r3', 'past', 'status', 3), executors: [{ session: 'x', name: 'X', state: 'idle', needsOperator: false, waits: [] }] };
    const groups = reportGroups([report('r1', 'root', 'status', 1), report('r2', 'lead', 'status', 2), was, report('r4', 'solo', 'status', 4)], hosted);
    expect(groups.map(g => [g.session, g.name, g.rows.length])).toEqual([['past', 'PAST', 1], ['lead', 'LEAD', 1], ['root', 'Supervisor', 1], ['', '', 1]]);
  });

  it('loses no report to a relation that goes in a circle', () => {
    const reports = [report('r1', 'a', 'done', 1, 'b'), report('r2', 'b', 'done', 2, 'a')];
    expect(reportGroups(reports, []).flatMap(g => g.rows.map(r => r.report.id)).sort()).toEqual(['r1', 'r2']);
    expect(reportGroups([], [session('lead')])).toEqual([]);
  });
});

describe('choosing a supervisor', () => {
  const session = (id: string, cwd: string, name: string): Hosted => ({
    id, pid: 1, argv: ['claude'], cwd, started: 1, cols: 120, rows: 32, title: '', lastOutput: 1, exit: null,
    meta: { profile: 'claude', label: 'Claude Code' }, harness: { profile: 'claude', state: 'idle', name } as Hosted['harness'],
  });
  const me = session('me', '/w', 'Me');
  const ids = (list: Hosted[]) => list.map(h => h.id);

  it('offers the sessions of the same folder first, each group by title without regard to case', () => {
    const { here, elsewhere } = supervisorChoices(me, [
      session('z', '/other', 'zebra'), session('b', '/w', 'beta'), session('a', '/other', 'Alpha'), session('c', '/w', 'Charlie'), session('d', '/w', 'alpha'),
    ]);
    expect(ids(here)).toEqual(['d', 'b', 'c']);
    expect(ids(elsewhere)).toEqual(['a', 'z']);
  });

  it('breaks a tie of titles by folder, then by id', () => {
    const { elsewhere } = supervisorChoices(me, [session('k2', '/b', 'Same'), session('k1', '/b', 'same'), session('k3', '/a', 'SAME')]);
    expect(ids(elsewhere)).toEqual(['k3', 'k1', 'k2']);
  });

  it('leaves a group empty when nothing belongs in it', () => {
    expect(supervisorChoices(me, [session('a', '/other', 'A')])).toEqual({ here: [], elsewhere: [expect.objectContaining({ id: 'a' })] });
    expect(supervisorChoices(me, [session('a', '/w', 'A')]).elsewhere).toEqual([]);
    expect(supervisorChoices(me, [])).toEqual({ here: [], elsewhere: [] });
  });
});

describe('clearableHold', () => {
  const at = 1_000_000;
  const unsent = { what: 'task', at };
  const session = (profile: string, harness: object = {}, over: Partial<Hosted> = {}) => hosted({ harness: { name: '', profile, state: 'idle', draft: true, typed: at, ...harness } as Hosted['harness'], ...over });
  it("is a person's line only in an agent, once it has stood as long as the cockpit asks", () => {
    for (const profile of ['claude', 'codex', 'qwen', 'antigravity']) {
      expect(clearableHold(session(profile), at + 29_999)).toBeUndefined();
      expect(clearableHold(session(profile), at + 30_000)).toBe(at);
    }
    // Not where the keys may go to a program that runs there; the Supervisor's own line is not offered in the cockpit either
    for (const profile of ['shell', 'pi', 'opencode']) expect(clearableHold(session(profile), at + 60_000)).toBeUndefined();
    expect(clearableHold(session('claude', {}, { meta: { role: 'supervisor' } }), at + 60_000)).toBeUndefined();
  });
  it("is the harness's own unsent text in any session, at once", () => {
    for (const profile of ['claude', 'shell', 'a-later-agent']) expect(clearableHold(session(profile, { unsent }), at)).toBe(at);
    expect(clearableHold(session('claude', { unsent }, { meta: { role: 'supervisor' } }), at)).toBe(at);
  });
  it('is nothing without a hold, in an ended session, or without the time that names it', () => {
    expect(clearableHold(hosted(), at + 60_000)).toBeUndefined();
    expect(clearableHold(session('claude', { draft: false }), at + 60_000)).toBeUndefined();
    expect(clearableHold(session('claude', { unsent }, { exit: { code: 0, signal: null, at } }), at + 60_000)).toBeUndefined();
    expect(clearableHold(session('claude', { unsent, typed: undefined }), at + 60_000)).toBeUndefined();
  });
});

describe('heldNote', () => {
  const session = (draft: boolean, over: Partial<Hosted> = {}) => hosted({ harness: { name: '', profile: 'claude', state: 'idle', draft } as Hosted['harness'], ...over });
  it('says that messages or tasks wait for the unsent line, and nothing otherwise', () => {
    expect(heldNote(session(true, { unread: 1 }))).toBe('held: you have an unsent line here');
    expect(heldNote(session(true, { openTasks: 2 }))).toBe('held: you have an unsent line here');
    // Nothing waits, no draft, or the session has ended
    expect(heldNote(session(true))).toBe('');
    expect(heldNote(session(false, { unread: 1 }))).toBe('');
    expect(heldNote(session(true, { unread: 1, exit: { code: 0, signal: null, at: 1 } }))).toBe('');
    expect(heldNote(hosted({ unread: 1 }))).toBe('');
  });
  it("says that the harness's own text was not sent, at the prompt too and with nothing waiting (MCR-339)", () => {
    const unsent = (over: Partial<Hosted> = {}) => hosted({ harness: { name: '', profile: 'shell', state: 'waiting', draft: true, unsent: { what: 'task', at: 1 } } as Hosted['harness'], ...over });
    expect(heldNote(unsent())).toBe('held: text was typed here but not sent, a prompt opened or a key was pressed here; look at the input box');
    expect(heldNote(unsent({ exit: { code: 0, signal: null, at: 1 } }))).toBe('');
    // How its typing ended is not known (MCR-725)
    expect(heldNote(hosted({ harness: { name: '', profile: 'claude', state: 'working', draft: true, unsent: { what: 'task', at: 1, unsure: true } } as Hosted['harness'] })))
      .toBe('held: text was being typed here, and nobody knows whether it was sent; look at the input box');
  });
});

describe('pointerSpans (MCR-106)', () => {
  const row = (text: string) => [...text].flatMap(c => c.charCodeAt(0) > 0x2e80 ? [{ chars: c, width: 2 }, { chars: '', width: 0 }] : [{ chars: c, width: 1 }]);
  const live = pointerMatcher((id: string) => id === 'a27f56d8749b');
  it('gives a pointer its cells, also after wide characters and across a wrapped row', () => {
    expect(pointerSpans([row('go mcr:a27f56d8749b')], live)).toEqual([{ id: 'a27f56d8749b', kind: 'session', text: 'mcr:a27f56d8749b', cells: [{ row: 0, x: 3, width: 16 }] }]);
    expect(pointerSpans([row('日本 mcr:a27f56d8749b')], live)[0].cells).toEqual([{ row: 0, x: 5, width: 16 }]);
    expect(pointerSpans([row('see: mcr:a27f'), row('56d8749b ok')], live)[0].cells).toEqual([{ row: 0, x: 5, width: 8 }, { row: 1, x: 0, width: 8 }]);
  });
  it('finds an unknown id as ended (MCR-403), and nothing for a bare id or an empty cell inside a pointer', () => {
    expect(pointerSpans([row('mcr:000000000000 a27f56d8749b')], live)).toEqual([{ id: '000000000000', kind: 'ended', text: 'mcr:000000000000', cells: [{ row: 0, x: 0, width: 16 }] }]);
    const gap = row('mcr:a27f56d8749b');
    gap[6] = { chars: '', width: 1 };
    expect(pointerSpans([gap], live)).toEqual([]);
  });
});

describe('need pointers (MCR-219)', () => {
  const openNeeds = new Set(['supervisor/mcr205-design', 'supervisor/pr18-q2', 'supervisor/merge', '9fe3ce8c726f/mcr193-plan', '9fe3ce8c726f/rel']);
  const open = (part: string, id: string) => openNeeds.has(`${part}/${id}`);
  const found = (text: string, own?: string) => needLinks(text, { open, own }).map(l => [text.slice(l.start, l.end), l.id]);

  it('links need:<part>/<id> of an open need in any terminal', () => {
    expect(found('blocks need:supervisor/pr18-q2.')).toEqual([['need:supervisor/pr18-q2', 'supervisor/pr18-q2']]);
    expect(found('(need:9fe3ce8c726f/mcr193-plan)', 'a27f56d8749b')).toEqual([['need:9fe3ce8c726f/mcr193-plan', '9fe3ce8c726f/mcr193-plan']]);
    // Closed, or named by no need: plain text
    expect(found('need:supervisor/pr18-q3 need:other/pr18-q2')).toEqual([]);
    // Inside a longer word or path it is not a pointer
    expect(found('xneed:supervisor/pr18-q2 need:supervisor/pr18-q2x need:supervisor/pr18-q2/more')).toEqual([]);
  });

  it('links a bare id in its own session\'s terminal only, standing alone and holding a - or a digit', () => {
    const list = 'Still waiting on you:\n- mcr205-design: accepting it lets me merge #23\n- pr18-q2\n- merge';
    expect(found(list, 'supervisor')).toEqual([['mcr205-design', 'supervisor/mcr205-design'], ['pr18-q2', 'supervisor/pr18-q2']]);
    // Another session's terminal: the same ids are its own, or nothing
    expect(found(list, '9fe3ce8c726f')).toEqual([]);
    expect(found(list)).toEqual([]);
    // An id that is a word links nowhere bare, but does in the need: form
    expect(found('rel and need:9fe3ce8c726f/rel', '9fe3ce8c726f')).toEqual([['need:9fe3ce8c726f/rel', '9fe3ce8c726f/rel']]);
    // Word edges: a letter, digit, -, _, / or a : before it, or a : that does not end the word after it
    for (const text of ['xmcr205-design', 'mcr205-designs', '-mcr205-design', 'mcr205-design-', '_pr18-q2', 'pr18-q2_', 'a/pr18-q2', 'pr18-q2/b', 'x:pr18-q2', 'pr18-q2:b', 'Épr18-q2']) {
      expect(found(text, 'supervisor')).toEqual([]);
    }
    expect(found('"pr18-q2", (mcr205-design). pr18-q2:', 'supervisor').map(f => f[0])).toEqual(['pr18-q2', 'mcr205-design', 'pr18-q2']);
  });

  it('gives a need pointer cut by the wrap the cells of both rows, beside a session pointer', () => {
    const row = (text: string) => [...text].map(c => ({ chars: c, width: 1 }));
    const match = pointerMatcher(id => id === 'a27f56d8749b', { open, own: 'supervisor' });
    expect(pointerSpans([row('ask mcr:a27f56d8749b: need:superv'), row('isor/pr18-q2 or pr18-q2')], match)).toEqual([
      { id: 'a27f56d8749b', kind: 'session', text: 'mcr:a27f56d8749b', cells: [{ row: 0, x: 4, width: 16 }] },
      { id: 'supervisor/pr18-q2', kind: 'need', text: 'need:supervisor/pr18-q2', cells: [{ row: 0, x: 22, width: 11 }, { row: 1, x: 0, width: 12 }] },
      { id: 'supervisor/pr18-q2', kind: 'need', text: 'pr18-q2', cells: [{ row: 1, x: 16, width: 7 }] },
    ]);
    // No needs known, or none open: only the session pointer
    expect(pointerSpans([row('need:supervisor/pr18-q2 pr18-q2')], pointerMatcher(() => false))).toEqual([]);
  });
});

describe('folders the Live list leaves out (MCR-107)', () => {
  it('tells an agent\'s temporary folder from its path, on every system', () => {
    for (const path of ['/private/tmp/claude-501/-Users-me/abc/scratchpad', '/tmp/x', '/private/tmp/claude-501/x/scratchpad/trust-claude-1', '/var/folders/rh/T/mcr-store-1', '/private/var/folders/rh/T/x',
      '/Users/me/work/agent-mcr/.claude/live-check', '/Users/me/work/agent-mcr/.claude/live-check/hooks', '/Users/me/work/agent-mcr/.claude/live-check/inner',
      'C:\\Users\\Me\\AppData\\Local\\Temp\\scratch', 'c:/users/me/appdata/local/temp', 'C:\\Windows\\Temp\\x', 'C:\\Users\\Me\\work\\.claude\\live-check\\inner']) {
      expect(temporaryFolder(path), path).toBe(true);
    }
    for (const path of ['/Users/me/work/agent-mcr', '/Users/me/tmp', '/Users/me/tmpfoo', '/tmpx/y', '/Users/me/work/agent-mcr/.claude/worktrees/mcr-49', '/Users/me/.claude/live-checks', 'C:\\Users\\Me\\work', 'D:\\Temp\\project']) {
      expect(temporaryFolder(path), path).toBe(false);
    }
  });

  const live = { ...hosted(), cwd: '/tmp/x', exit: null };
  const over = { ...hosted(), cwd: '/tmp/x', exit: { code: 0, signal: null, at: 1 } };
  const section = (path: string, more: Partial<DirSection> = {}): DirSection => ({ path, sessions: [], earlier: [], pinned: false, latest: 0, ...more });
  const view = (sections: DirSection[], prefs = DEFAULT_LIVE_LIST) => {
    const v = folderVisibility(sections, prefs);
    return { shown: v.shown.map(d => d.path), hidden: v.hidden.map(h => [h.section.path, h.reason]) };
  };

  it('always shows a folder with a running session, whatever was chosen', () => {
    const prefs = { ...DEFAULT_LIVE_LIST, hiddenFolders: ['/tmp/x'] };
    expect(view([section('/tmp/x', { sessions: [live], earlier: [{ agent: 'claude', id: 'a', cwd: '/tmp/x', modified: 1, gone: true }] })], prefs)).toEqual({ shown: ['/tmp/x'], hidden: [] });
    expect(view([section('/tmp/x', { sessions: [over] })], prefs)).toEqual({ shown: [], hidden: [['/tmp/x', 'hidden']] });
  });

  it('always shows a folder with an ended session that holds a managed worktree, the row Close session is on (MCR-233)', () => {
    const harness = { name: '', profile: 'claude', state: 'exited' as const, since: 1, precise: true, agentSession: null, lastMessage: null, attention: null, worktree: { path: '/tmp/x/wt/lane' } };
    const holding = { ...over, harness };
    // Hidden by the person, temporary, and its own folder gone: the row stays all the same
    expect(view([section('/tmp/x', { sessions: [{ ...holding, cwdGone: true }] })], { ...DEFAULT_LIVE_LIST, hiddenFolders: ['/tmp/x'] })).toEqual({ shown: ['/tmp/x'], hidden: [] });
    expect(view([section('/tmp/x', { sessions: [{ ...holding, harness: { ...harness, worktree: undefined } }] })])).toEqual({ shown: [], hidden: [['/tmp/x', 'temporary']] });
  });

  it('says why a folder is out: hidden by the person first, then gone, then temporary', () => {
    const r = (cwd: string, more = {}) => ({ agent: 'claude' as const, id: cwd, cwd, modified: 1, ...more });
    const all = [
      section('/Users/me/a', { earlier: [r('/Users/me/a')] }),
      section('/Users/me/gone', { earlier: [r('/Users/me/gone', { gone: true })] }),
      section('/Users/me/removed', { sessions: [{ ...over, cwd: '/Users/me/removed', cwdGone: true }] }),
      section('/private/tmp/s/scratchpad', { earlier: [r('/private/tmp/s/scratchpad')] }),
      section('/private/tmp/mine', { earlier: [r('/private/tmp/mine', { gone: true })] }),
    ];
    expect(view(all, { ...DEFAULT_LIVE_LIST, hiddenFolders: ['/private/tmp/mine'] }).hidden.sort()).toEqual([
      ['/Users/me/gone', 'gone'], ['/Users/me/removed', 'gone'], ['/private/tmp/mine', 'hidden'], ['/private/tmp/s/scratchpad', 'temporary'],
    ]);
    // The switch off: only what the person hid
    expect(view(all, { ...DEFAULT_LIVE_LIST, hideNoise: false, hiddenFolders: ['/private/tmp/mine'] }).hidden).toEqual([['/private/tmp/mine', 'hidden']]);
    // Shown again by the person, or added by them: the rule does not take it back
    expect(view(all, { ...DEFAULT_LIVE_LIST, shownFolders: ['/Users/me/gone'] }).shown).toContain('/Users/me/gone');
    expect(view([section('/tmp/added', { pinned: true })]).shown).toEqual(['/tmp/added']);
  });

  it('hides past sessions by id, counts them, and puts a folder that has nothing else into the hidden entry', () => {
    const earlier = [{ agent: 'claude' as const, id: 's1', cwd: '/Users/me/a', modified: 2 }, { agent: 'claude' as const, id: 's2', cwd: '/Users/me/a', modified: 1 }];
    const v = folderVisibility([section('/Users/me/a', { earlier })], { ...DEFAULT_LIVE_LIST, hiddenSessions: ['s1'] });
    expect([v.shown[0].earlier.map(r => r.id), v.shown[0].hiddenEarlier]).toEqual([['s2'], 1]);
    expect(view([section('/Users/me/a', { earlier })], { ...DEFAULT_LIVE_LIST, hiddenSessions: ['s1', 's2'] }).hidden).toEqual([['/Users/me/a', 'sessions hidden']]);
    // A parent folder hides nothing below it: by exact path only
    expect(view([section('/Users/me'), section('/Users/me/a', { earlier })], { ...DEFAULT_LIVE_LIST, hiddenFolders: ['/Users/me'] }).shown).toEqual(['/Users/me/a']);
  });
});

describe('the Live list choices as stored (MCR-107)', () => {
  it('keeps lists of strings and a switch, and drops anything else', () => {
    expect(normalizeLiveList({ expandedRuns: ['run-a', 1] }).expandedRuns).toEqual(['run-a']);
    expect(normalizeLiveList(undefined)).toEqual(DEFAULT_LIVE_LIST);
    expect(normalizeLiveList('rubbish')).toEqual(DEFAULT_LIVE_LIST);
    expect(normalizeLiveList({ hiddenFolders: ['/a', 7, null, { x: 1 }], shownFolders: 'not a list', hiddenSessions: [['nested']], hideNoise: 'yes' }))
      .toEqual({ hiddenFolders: ['/a'], shownFolders: [], hiddenSessions: [], hideNoise: true, memoryCardDismissed: false, supervisorStarted: false, colours: {} });
    expect(normalizeLiveList({ hideNoise: false }).hideNoise).toBe(false);
  });
  it('keeps the memory card\'s dismissal (MCR-196), and only as a switch', () => {
    expect(normalizeLiveList({ memoryCardDismissed: true }).memoryCardDismissed).toBe(true);
    expect(normalizeLiveList({ memoryCardDismissed: 'yes' }).memoryCardDismissed).toBe(false);
    expect(normalizeLiveList({ hiddenFolders: ['/a'] }).memoryCardDismissed).toBe(false);
  });
  it('keeps the earlier sessions row\'s choice (MCR-251 S4), and only the two it knows', () => {
    expect(normalizeLiveList({ earlierOffer: 'dismissed' }).earlierOffer).toBe('dismissed');
    expect(normalizeLiveList({ earlierOffer: 'granted' }).earlierOffer).toBe('granted');
    for (const junk of ['yes', true, 1, null, { x: 1 }]) expect('earlierOffer' in normalizeLiveList({ earlierOffer: junk })).toBe(false);
    expect('earlierOffer' in normalizeLiveList({ hiddenFolders: ['/a'] })).toBe(false);
  });
});

describe('runningFor', () => {
  it('says how long, and nothing for a missing start time', () => {
    expect(runningFor(0, 125 * 60_000)).toBe('2h 5m');
    expect(runningFor(0, 59_000)).toBe('59s');
    expect(runningFor(Number.NaN, 1)).toBe('');
    expect(runningFor(undefined as unknown as number, 1)).toBe('');
  });
});

describe('programHint (MCR-115)', () => {
  const now = Date.now();
  const hooks = (state: 'working' | 'idle' | 'waiting') => ({ name: '', profile: 'claude', state, precise: true, hooked: true } as Hosted['harness']);
  it('shows the root record, else the one updated last, as the program\'s word', () => {
    const h = hosted({ program: { records: [
      { id: 'lint', state: 'done', at: now - 5000 },
      { state: 'working', progress: 40, app: 'cargo', title: 'cargo build', at: now - 1000 },
      { id: 'deploy', state: 'blocked', kind: 'permission', msg: 'Approve deploy?', at: now },
    ] } });
    const hint = programHint(h)!;
    expect(hint.lead).toBe('program cargo');
    expect(hint.text).toBe('working 40% · cargo build · +2 more');
    expect(hint.progress).toBe(40);
    // The tooltip says where it comes from and that nothing checked it, then every record, newest first
    expect(hint.full).toContain('Not checked: any output can print this');
    expect(hint.full.split('\n').slice(-3).map(l => l.split(':')[0])).toEqual(['deploy', '(root)', 'lint']);
    const noRoot = programHint(hosted({ program: { records: [{ id: 'a', state: 'done', at: now - 9 }, { id: 'b', state: 'error', msg: 'tests failed', app: 'npm', at: now }] } }))!;
    expect([noRoot.lead, noRoot.text, noRoot.progress]).toEqual(['program npm', 'error · tests failed · +1 more', undefined]);
  });

  it('ranks below the hooks: a forged report never changes the state, and says that the hooks differ', () => {
    // Output printed "blocked on a permission" while the hooks say the agent works
    const h = hosted({ harness: hooks('working'), program: { records: [{ state: 'blocked', kind: 'permission', msg: 'Approve rm -rf?', at: now }] } });
    expect(hostedState(h)).toBe('working');
    const hint = programHint(h)!;
    expect(hint.disagrees).toBe(true);
    expect(hint.full).toContain("The agent's hooks say working, and the hooks rank first.");
    expect(hint.text).toBe('blocked (permission) · Approve rm -rf?');
    // Where they agree, nothing is struck
    expect(programHint(hosted({ harness: hooks('waiting'), program: h.program }))!.disagrees).toBe(false);
    expect(programHint(hosted({ harness: hooks('working'), program: { records: [{ state: 'working', at: now }] } }))!.disagrees).toBe(false);
    // Without hooks there is nothing to disagree with
    expect(programHint(hosted({ program: h.program }))!.disagrees).toBe(false);
  });

  it('falls back to OSC 9;4 progress, then to the OSC 133 mark', () => {
    expect(programHint(hosted({ program: { progress: { state: 'normal', value: 30, at: now } } }))).toMatchObject({ lead: 'program', text: 'progress 30%', progress: 30 });
    expect(programHint(hosted({ program: { progress: { state: 'indeterminate', at: now } } }))).toMatchObject({ text: 'busy', progress: undefined });
    expect(programHint(hosted({ program: { progress: { state: 'error', value: 80, at: now } } }))!.text).toBe('error 80%');
    expect(programHint(hosted({ program: { prompt: { mark: 'D', exit: 2, at: now } } }))).toMatchObject({ lead: 'shell', text: 'command finished with 2' });
    expect(programHint(hosted({ program: { prompt: { mark: 'A', at: now } } }))!.text).toBe('at a prompt');
    // A 7501 record outranks both
    expect(programHint(hosted({ program: { records: [{ state: 'idle', at: now }], progress: { state: 'normal', value: 3, at: now } } }))!.text).toBe('idle');
  });

  it('says nothing when the program said nothing, or the session ended', () => {
    expect(programHint(hosted())).toBeNull();
    expect(programHint(hosted({ program: {} }))).toBeNull();
    expect(programHint(hosted({ program: { records: [{ state: 'done', at: now }] }, exit: { code: 0, signal: null, at: now } }))).toBeNull();
  });
});

describe('launchProfile (MCR-495)', () => {
  const tracked = (over: object) => hosted({ meta: { profile: 'codex' }, harness: { name: '', profile: 'codex', state: 'idle', since: 1_000, precise: true, agentSession: null, attention: null, lastMessage: null, ...over } as Hosted['harness'] });
  const saved = { id: 'reviewer@codex', version: 1, role: 'reviewer', digest: 'a'.repeat(64) };
  const pin = { id: 'reviewer@codex', version: 1, label: 'Reviewer', adapter: 'codex', model: 'gpt-5.5', effort: 'high' };

  it('names the launch profile by the label, model and effort of the copy pinned at its launch', () => {
    expect(launchProfile(tracked({ agentProfile: saved }), pin)).toEqual({ name: 'Reviewer', id: 'reviewer@codex', agent: 'codex', model: 'gpt-5.5', effort: 'high', unknown: false, lowered: false });
    // The pin sets no model or effort: the agent's own default, nothing invented
    expect(launchProfile(tracked({ agentProfile: saved }), { ...pin, model: null, effort: undefined })).toMatchObject({ model: '', effort: '', unknown: false });
    // No label: the saved id
    expect(launchProfile(tracked({ agentProfile: saved }), { ...pin, label: ' ' }).name).toBe('reviewer@codex');
    // Lowered at launch: what the pin says, which is what ran
    expect(launchProfile(tracked({ agentProfile: { ...saved, lowered: true } }), pin)).toMatchObject({ model: 'gpt-5.5', lowered: true });
  });

  it('shows only the saved id and the session\'s own agent while the pin is read, or when it cannot be (review P1)', () => {
    expect(launchProfile(tracked({ agentProfile: saved }), undefined)).toEqual({ name: 'reviewer@codex', id: 'reviewer@codex', agent: 'codex', model: '', effort: '', unknown: false, lowered: false });
    expect(launchProfile(tracked({ agentProfile: saved }), new Error('The pinned copy of reviewer@codex v1 was changed'))).toEqual({ name: 'reviewer@codex', id: 'reviewer@codex', agent: 'codex', model: '', effort: '', unknown: true, lowered: false });
    // A pin of another profile is never taken for this one
    expect(launchProfile(tracked({ agentProfile: saved }), { ...pin, id: 'lead@lead', adapter: 'claude' })).toMatchObject({ name: 'reviewer@codex', agent: 'codex', model: '', unknown: true });
  });

  it('names the agent of a session started without a profile, also before the first reply', () => {
    expect(launchProfile(tracked({ agentProfile: null }), null)).toMatchObject({ name: 'Codex', id: 'codex', agent: 'codex', model: '', effort: '' });
    expect(launchProfile(hosted({ meta: { profile: 'claude' } }), undefined).name).toBe('Claude Code');
    expect(launchProfile(hosted({ meta: { profile: 'unknown-agent' } }), undefined).name).toBe('unknown-agent');
  });
});

describe('startAsksText', () => {
  it('has words for the known codes only, and none for an answer that is missing or empty (MCR-703)', () => {
    expect(startAsksText({ willAsk: ['no_root'], mayAsk: ['operator_reviews', 'sandbox_plain'] })).toHaveLength(3);
    // A code of a later version, or one in the list it does not belong to
    expect(startAsksText({ willAsk: ['later', 'sandbox_plain'], mayAsk: ['no_root'] })).toEqual([]);
    for (const none of [null, undefined, { willAsk: [], mayAsk: [] }, {} as never]) expect(startAsksText(none)).toEqual([]);
  });
});

describe('agentProfileTitle', () => {
  it('says what a profile is and how it runs, leaving out what it does not set', () => {
    expect(agentProfileTitle({ id: 'implementer@claude-opus', version: 1, role: 'implementer', adapter: 'claude', summary: 'Builds one issue', model: 'opus', effort: 'high', mode: 'acceptEdits' }))
      .toBe('Builds one issue (implementer@claude-opus; model opus, effort high, mode acceptEdits)');
    expect(agentProfileTitle({ id: 'lead@codex', version: 2, role: 'lead', adapter: 'codex', summary: '', model: null, effort: 'high', mode: 'workspace-write' }))
      .toBe('lead@codex; effort high, mode workspace-write');
    expect(agentProfileTitle({ id: 'custom@pi', version: 1, role: 'custom', adapter: 'pi', summary: 'Pi' })).toBe('Pi (custom@pi)');
  });

  it('names a role by its label in the menu, and by its id when it has none (MCR-400)', () => {
    const lead = { id: 'lead@lead', version: 1, role: 'lead', adapter: 'claude', summary: 'Leads one track' };
    expect(agentProfileLabel({ ...lead, label: 'Lead' })).toBe('Lead');
    expect(agentProfileLabel({ ...lead, label: '  ' })).toBe('lead@lead');
    expect(agentProfileLabel(lead)).toBe('lead@lead');
  });

  it('says that a delivering profile pushes and merges without asking, from the flag and not the id (MCR-251 17755)', () => {
    const lead = { id: 'lead@claude-opus', version: 2, role: 'lead', adapter: 'claude', summary: 'Leads one track', model: 'opus', mode: 'acceptEdits' };
    expect(agentProfileTitle({ ...lead, deliversWithoutAsking: true }))
      .toBe('Leads one track (lead@claude-opus; model opus, mode acceptEdits). Pushes branches and merges pull requests without asking.');
    // lead@codex asks first; an older build sends no flag
    expect(agentProfileTitle({ ...lead, id: 'lead@codex', adapter: 'codex', deliversWithoutAsking: false })).not.toContain('without asking');
    expect(agentProfileTitle(lead)).not.toContain('without asking');
    // An operator's own delivering profile
    expect(agentProfileTitle({ ...lead, id: 'lead@mine', summary: 'Mine', deliversWithoutAsking: true })).toContain('Pushes branches and merges pull requests without asking.');
  });
});

describe('terminal output frames (MCR-139)', () => {
  const frame = (bytes: number[], size = 1024) => { const b = new ArrayBuffer(Math.max(size, bytes.length + 4)); new DataView(b).setUint32(0, bytes.length, true); new Uint8Array(b).set(bytes, 4); return b; };
  it('takes the bytes a frame says it holds and leaves the padding', () => {
    expect([...unframe(frame([27, 91, 72, 104, 105]))]).toEqual([27, 91, 72, 104, 105]);
    const big = Array.from({ length: 3000 }, (_, i) => i % 251);
    expect([...unframe(frame(big))]).toEqual(big);
  });
  it('reads where a view starts and how much of it is replay from its start frame (MCR-155)', () => {
    const start = (from: bigint, replay: bigint) => { const b = new ArrayBuffer(1024); const v = new DataView(b); v.setUint32(0, 0xffffffff, true); v.setBigUint64(4, from, true); v.setBigUint64(12, replay, true); return b; };
    const max = 0xffffffffffffffffn;
    expect([frameStart(start(4_294_967_301n, 5000n)), frameReplay(start(4_294_967_301n, 5000n))]).toEqual([4_294_967_301, 5000]);
    // Not said by the runner: before MCR-139 no offset, before MCR-155 no replay
    expect([frameStart(start(max, max)), frameReplay(start(10n, max))]).toEqual([null, null]);
    expect(frameReplay(start(10n, 0n))).toBe(0);
    expect(frameStart(frame([1, 2, 3]))).toBeUndefined();
  });
  it('reads the end of the stream as nothing, and never past the frame', () => {
    expect(unframe(frame([])).length).toBe(0);
    expect(unframe(new ArrayBuffer(2)).length).toBe(0);
    const lying = frame([1, 2, 3], 8); new DataView(lying).setUint32(0, 999, true);
    expect([...unframe(lying)]).toEqual([1, 2, 3, 0]);
  });
});

describe('former ids and ended sessions (MCR-403)', () => {
  const h = (id: string, formerIds?: string[], exit: unknown = null) => ({ id, exit, harness: { formerIds } }) as unknown as Hosted;

  it('leads a former id to the running session that took over, and a running id to itself', () => {
    const resolve = sessionResolver([h('e5d556b59eea', ['7c1ab01cba99', '111111111111']), h('a79a07b5d14d'), h('222222222222', ['333333333333'], { code: 0 })]);
    expect(resolve.get('7c1ab01cba99')).toBe('e5d556b59eea');
    expect(resolve.get('111111111111')).toBe('e5d556b59eea');
    expect(resolve.get('a79a07b5d14d')).toBe('a79a07b5d14d');
    // An exited session leads nowhere, nor do its former ids
    expect(resolve.has('222222222222') || resolve.has('333333333333')).toBe(false);
  });

  it('keeps a running id its own even when another session holds it as former', () => {
    expect(sessionResolver([h('aaaaaaaaaaaa', ['bbbbbbbbbbbb']), h('bbbbbbbbbbbb')]).get('bbbbbbbbbbbb')).toBe('bbbbbbbbbbbb');
  });

  it('marks the pointers no running session answers to as ended, and only the mcr: form', () => {
    const known = (id: string) => id === 'a27f56d8749b';
    const text = 'mcr:7c1ab01cba99 and mcr:a27f56d8749b, bare 7c1ab01cba99, xmcr:7c1ab01cba99';
    expect(endedLinks(text, known).map(l => text.slice(l.start, l.end))).toEqual(['mcr:7c1ab01cba99']);
    expect(pointerMatcher(known)(text).map(p => [p.kind, p.id])).toEqual([['ended', '7c1ab01cba99'], ['session', 'a27f56d8749b']]);
    // Without sessions named, nothing is ended either
    expect(pointerMatcher(undefined)(text)).toEqual([]);
  });
});

describe('a session on a branch (MCR-233)', () => {
  it('asks for the branch as typed, without a base when none is given, and for nothing while no branch is named', () => {
    expect(branchRequest('  feature/new ', '')).toEqual({ branch: 'feature/new' });
    expect(branchRequest('lane', '  origin/main  ')).toEqual({ branch: 'lane', base: 'origin/main' });
    expect(branchRequest('lane', '   ')).toEqual({ branch: 'lane' });
    expect(branchRequest('   ', 'main')).toBeUndefined();
    // Nothing is checked or rewritten here: the backend decides what is a branch
    expect(branchRequest('--force', '-x')).toEqual({ branch: '--force', base: '-x' });
  });

  it('says that a closed session\'s worktree stayed, with the reason, and nothing when it was removed', () => {
    expect(keptWorktreeNote({ worktree: { status: 'kept', path: '/w/wt/lane', bytesFreed: 0, reason: 'branch lane has an unpushed or unmerged HEAD (checked local refs/remotes/origin/lane and base refs/heads/main)' } }))
      .toBe('The session is closed and its worktree /w/wt/lane is kept: branch lane has an unpushed or unmerged HEAD (checked local refs/remotes/origin/lane and base refs/heads/main). Reports has the same note.');
    expect(keptWorktreeNote({ worktree: { status: 'kept', path: '/w/wt/lane', bytesFreed: 0 } })).toContain('is kept: it could not be checked.');
    expect(keptWorktreeNote({ worktree: { status: 'removed', path: '/w/wt/lane', bytesFreed: 2048 } })).toBe('');
    // Not found while Git still lists it: it may hold work on a disk that is away
    expect(keptWorktreeNote({ worktree: { status: 'gone', path: '/w/wt/lane', bytesFreed: 0, reason: 'the worktree folder is gone (No such file or directory)', listed: true } }))
      .toBe('The session is closed. Its worktree folder /w/wt/lane was not found, but Git still lists it. If it is on a disk that is away, look there for unsaved work: Agent MCR no longer manages it. Reports has a note of it.');
    // A folder removed through Git before the close: nothing stayed
    expect(keptWorktreeNote({ worktree: { status: 'gone', path: '/w/wt/lane', bytesFreed: 0, reason: 'the worktree folder is gone (No such file or directory)' } })).toBe('');
    // A session without a managed worktree, and an answer of an earlier service
    for (const none of [{}, null, undefined]) expect(keptWorktreeNote(none)).toBe('');
    // A forget that was no close and met a checkout forgot nothing: no worktree was kept or removed
    expect(keptWorktreeNote({ checkout: '/w/wt/lane' })).toBe('');
  });

  it('says that a session a forget left holds a checkout, and how many Settings left', () => {
    expect(heldCheckout({ checkout: '/w/wt/lane' })).toBe('/w/wt/lane');
    expect(heldCheckoutNote({ checkout: '/w/wt/lane' }))
      .toBe('The session ended and stays in the list, because it holds the worktree /w/wt/lane. Close session (its row\'s menu) checks the worktree and removes it when nothing in it would be lost.');
    expect(heldCheckoutNote({ checkout: '/w/wt/lane' }, true)).toContain('stays under Ended executors, because it holds the worktree /w/wt/lane.');
    // A forgotten session, a closed one, and an answer of an earlier service hold nothing
    for (const none of [{}, null, undefined, { worktree: { status: 'removed' as const, path: '/w/wt/lane', bytesFreed: 1 } }]) {
      expect(heldCheckout(none)).toBe('');
      expect(heldCheckoutNote(none)).toBe('');
    }
    expect(heldCheckoutsNote(0)).toBe('');
    expect(heldCheckoutsNote(1)).toBe('1 ended session was not forgotten, because it holds a checkout: close it in Live. An executor may stand under Ended executors there.');
    expect(heldCheckoutsNote(3)).toBe('3 ended sessions were not forgotten, because each holds a checkout: close them in Live. An executor may stand under Ended executors there.');
  });
});
