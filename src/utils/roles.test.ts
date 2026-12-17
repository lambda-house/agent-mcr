import { describe, expect, it } from 'vitest';
import type { RoleAgent, RoleDef } from './harness';
import { BEST_EFFORT_GUARD } from './agents';
import { clean, inShort, lineupText, MODE_SAYS, newName, onAgent, parseList, renamed, roleModes, validName } from './roles';

const agent = (id: string, over: Partial<RoleAgent> = {}): RoleAgent => ({
  id, label: id === 'claude' ? 'Claude Code' : id === 'codex' ? 'Codex' : id, supervises: id === 'claude', takesTasks: ['claude', 'codex', 'qwen'].includes(id),
  model: ['claude', 'codex', 'qwen'].includes(id), fallbackModel: ['claude', 'qwen'].includes(id),
  efforts: id === 'claude' ? ['low', 'medium', 'high', 'xhigh', 'max'] : id === 'codex' ? ['low', 'medium', 'high', 'xhigh'] : [],
  modes: id === 'claude' ? ['plan', 'manual', 'acceptEdits', 'auto'] : id === 'codex' ? ['read-only', 'workspace-write'] : id === 'opencode' ? ['read-only', 'ask', 'edit'] : id === 'antigravity' ? ['plan', 'accept-edits', 'auto'] : [],
  bareMode: ({ claude: 'acceptEdits', codex: 'workspace-write', opencode: 'edit', antigravity: 'accept-edits' } as Record<string, string>)[id] ?? null,
  modeOptional: id === 'opencode' || id === 'antigravity',
  rungs: ({
    claude: { plan: 'readOnly', manual: 'ask', acceptEdits: 'edit' }, codex: { 'read-only': 'readOnly', 'workspace-write': 'edit' },
    opencode: { 'read-only': 'readOnly', ask: 'ask', edit: 'edit' }, antigravity: { plan: 'readOnly', 'accept-edits': 'edit' },
  } as Record<string, RoleAgent['rungs']>)[id] ?? {},
  tools: id === 'claude', planFirst: id === 'claude', ...over,
});
const lead: RoleDef = { label: 'Lead', rules: 'lead', agent: 'claude', model: 'opus', effort: 'max', permissions: { mode: 'acceptEdits', plan_first: true, push: 'delivery', deny_sets: ['force-push'] } };

describe('roles form', () => {
  it('takes out what another agent cannot take, and names it', () => {
    const { def, cleared } = onAgent('lead', lead, agent('codex'), [], agent('claude'));
    expect(def).toEqual({ label: 'Lead', rules: 'lead', agent: 'codex', model: 'opus', permissions: { mode: 'workspace-write', push: 'delivery' } });
    expect(cleared).toEqual(['effort', 'mode (now workspace-write, the same step)', 'plan first', 'deny rules']);
    // An agent that takes no tasks loses the harness rules, and with them delivery
    const pi = onAgent('lead', lead, agent('pi'));
    expect(pi.def).toEqual({ label: 'Lead', agent: 'pi' });
    expect(pi.cleared).toContain('harness rules');
    expect(pi.cleared).toContain('push');
    // ... and its executor limit, which the file check refuses on an agent without tasks (review r10)
    const opencode = onAgent('implementer', { agent: 'claude', rules: 'implementer', limits: { max_executors: 2 } }, agent('opencode'));
    expect(opencode.def.limits?.max_executors).toBeUndefined();
    expect(opencode.cleared).toContain('executors');
  });

  it('keeps a mode the role named on its step, and leaves one it never named to OpenCode\'s and Antigravity\'s default (MCR-407)', () => {
    const onOpencode = onAgent('notes', { agent: 'claude', permissions: { mode: 'acceptEdits' } }, agent('opencode'), [], agent('claude'));
    expect(onOpencode.def.permissions?.mode).toBe('edit');
    expect(onOpencode.cleared).toEqual(['mode (now edit, the same step)']);
    // A word both have stays
    expect(onAgent('notes', { agent: 'claude', permissions: { mode: 'plan' } }, agent('antigravity'), [], agent('claude')).def.permissions?.mode).toBe('plan');
    // A role that never named one keeps the default
    expect(onAgent('notes', { agent: 'opencode' }, agent('antigravity'), [], agent('opencode'))).toEqual({ def: { agent: 'antigravity' }, cleared: [] });
    expect(inShort('notes', { agent: 'opencode' }, agent('opencode'), false)).toContain('Starts in the mode edit, its default.');
    expect(inShort('notes', { agent: 'antigravity' }, agent('antigravity'), false)).toContain('Starts in the mode accept-edits, its default.');
    // Every other agent gets a mode, as before
    expect(onAgent('notes', { agent: 'opencode' }, agent('codex')).def.permissions?.mode).toBe('read-only');
  });

  it('says what OpenCode\'s edit does where it asks before each edit, as on Windows (MCR-407 P3-10)', () => {
    const windows = agent('opencode', { editAsks: ['edit'] });
    for (const def of [{ agent: 'opencode', permissions: { mode: 'edit' } }, { agent: 'opencode' }] as RoleDef[]) {
      const said = inShort('notes', def, windows, false).join(' ');
      expect(said).toContain('on this system it asks you before every edit');
      expect(said).not.toContain('without asking');
    }
    expect(inShort('notes', { agent: 'opencode', permissions: { mode: 'edit' } }, agent('opencode'), false)).toContain(MODE_SAYS.edit);
    expect(inShort('notes', { agent: 'opencode', permissions: { mode: 'ask' } }, windows, false)).toContain(MODE_SAYS.ask);
  });

  it('promises no guard OpenCode cannot keep: its block is best-effort until MCR-442', () => {
    const opencode = agent('opencode', { guard: 'permissionBestEffort' });
    for (const mode of [undefined, 'read-only', 'ask', 'edit']) {
      const said = inShort('notes', { agent: 'opencode', permissions: mode ? { mode } : {} }, opencode, false).join(' ');
      expect(said).toContain(BEST_EFFORT_GUARD);
      expect(said).not.toMatch(/protects|It changes no file/);
    }
    expect(inShort('notes', { agent: 'opencode', permissions: { mode: 'read-only' } }, opencode, false)).toContain('Its edit tools are denied, but only best-effort: a project\'s own OpenCode agent settings can allow them again.');
    // A guard that holds says nothing of the kind
    expect(inShort('notes', { agent: 'claude', permissions: { mode: 'plan' } }, agent('claude', { guard: 'denyRules' }), false).join(' ')).not.toContain('best-effort');
  });

  it('shows a saved auto role as refused, never as starting in auto (MCR-407 P3-11)', () => {
    const agy = agent('antigravity', { modes: ['plan', 'accept-edits'] });
    const said = inShort('notes', { agent: 'antigravity', permissions: { mode: 'auto' } }, agy, false);
    expect(said.join(' ')).toContain('The mode auto is refused');
    expect(said.join(' ')).not.toContain('Starts in the mode auto');
    // From an older service that still lists auto: the same
    expect(inShort('notes', { agent: 'antigravity', permissions: { mode: 'auto' } }, agent('antigravity'), false).join(' ')).toContain('The mode auto is refused');
    expect(inShort('lead', { agent: 'claude', permissions: { mode: 'auto' } }, agent('claude'), false).join(' ')).toContain('The mode auto is refused');
  });

  it('keeps an endpoint where the next agent speaks its API, and its model with it (MCR-408)', () => {
    const endpoints = [{ id: 'local', name: 'Ollama', baseUrl: 'http://h/v1', api: 'openai-chat' as const, models: ['qwen3:8b'], defaultModel: null }];
    const onLocal: RoleDef = { agent: 'qwen', endpoint: 'local', model: 'qwen3:8b' };
    // OpenCode takes no model of its own, but takes one of an endpoint
    expect(onAgent('notes', onLocal, agent('opencode', { inference: ['openai-chat'] }), endpoints)).toEqual({ def: { agent: 'opencode', endpoint: 'local', model: 'qwen3:8b' }, cleared: [] });
    const codex = onAgent('notes', onLocal, agent('codex', { inference: ['openai-responses'] }), endpoints);
    expect([codex.def.endpoint, codex.def.model, codex.cleared[0]]).toEqual([undefined, undefined, 'endpoint and its model']);
    expect(onAgent('notes', onLocal, agent('pi'), endpoints).cleared).toContain('endpoint and its model');
    expect(lineupText(onLocal, [agent('qwen')])).toBe('qwen · qwen3:8b on local');
    expect(inShort('notes', { agent: 'qwen', endpoint: 'local' }, agent('qwen'), false).join(' ')).toContain('Runs on your endpoint "local" (Settings → Inference) with its default model');
  });

  it('moves the Supervisor onto a mode the file check takes, never plan or auto (review r14)', () => {
    expect(roleModes('supervisor', agent('claude'))).toEqual(['manual', 'acceptEdits']);
    // Never auto for any role until D18a (MCR-407), also from an older service that still lists it
    expect(roleModes('lead', agent('claude'))).toEqual(['plan', 'manual', 'acceptEdits']);
    expect(roleModes('notes', agent('antigravity'))).toEqual(['plan', 'accept-edits']);
    const { def, cleared } = onAgent('supervisor', { agent: 'codex', permissions: { mode: 'workspace-write' } }, agent('claude'), [], agent('codex'));
    expect(def.permissions?.mode).toBe('acceptEdits');
    expect(cleared).toEqual(['mode (now acceptEdits, the same step)']);
    // Its read-only step is a plan, which it never takes: the operator chooses
    const plan = onAgent('supervisor', { agent: 'opencode', permissions: { mode: 'read-only' } }, agent('claude'), [], agent('opencode'));
    expect(plan.def.permissions?.mode).toBe('read-only');
    expect(plan.cleared).toEqual(['mode (Claude Code has no read-only step: choose a mode)']);
  });

  it('never widens an explicit mode when the agent changes: the same step, or the operator\'s choice (review round 3, P2-5)', () => {
    // The review's case: a custom Codex role on read-only moved to Antigravity is on plan, not accept-edits
    const agy = onAgent('notes', { agent: 'codex', permissions: { mode: 'read-only' } }, agent('antigravity'), [], agent('codex'));
    expect(agy).toEqual({ def: { agent: 'antigravity', permissions: { mode: 'plan' } }, cleared: ['mode (now plan, the same step)'] });
    expect(inShort('notes', agy.def, agent('antigravity'), false)).toContain(MODE_SAYS.plan);
    // Ask has no word on Codex or Antigravity: the word stays, refused, until the operator chooses
    for (const to of ['codex', 'antigravity']) {
      const moved = onAgent('notes', { agent: 'claude', permissions: { mode: 'manual' } }, agent(to), [], agent('claude'));
      expect(moved.def.permissions?.mode).toBe('manual');
      expect(moved.cleared).toEqual([`mode (${agent(to).label} has no step that asks before every edit: choose a mode)`]);
      expect(inShort('notes', moved.def, agent(to), false).join(' ')).toContain(`${agent(to).label} has no mode manual: this role is refused. Choose another mode.`);
    }
    // From an older service, without the steps: the same word where the agent has it, else the operator chooses
    const older = (id: string) => agent(id, { rungs: undefined });
    expect(onAgent('notes', { agent: 'claude', permissions: { mode: 'plan' } }, older('antigravity'), [], older('claude')).def.permissions?.mode).toBe('plan');
    expect(onAgent('notes', { agent: 'codex', permissions: { mode: 'read-only' } }, older('antigravity'), [], older('codex')).def.permissions?.mode).toBe('read-only');
  });

  it('keeps the force-push denies of a delivering lead on an agent with tool rules', () => {
    const codexLead: RoleDef = { rules: 'lead', agent: 'codex', permissions: { mode: 'workspace-write', push: 'delivery' } };
    expect(onAgent('lead', codexLead, agent('claude')).def.permissions?.deny_sets).toEqual(['force-push']);
  });

  it('leaves out empty fields, as the file does', () => {
    expect(clean({ agent: 'claude', label: '', skills: [], permissions: { push: 'none', plan_first: false, mode: 'manual' }, limits: { max_executors: 0 } }))
      .toEqual({ agent: 'claude', permissions: { mode: 'manual' }, limits: { max_executors: 0 } });
  });

  it('names, lists and renames', () => {
    expect(validName('lead-codex')).toBe(true);
    expect(validName('Lead')).toBe(false);
    expect(validName('-x')).toBe(false);
    expect(parseList('a, b,,a\nc')).toEqual(['a', 'b', 'c']);
    expect(parseList('Bash(a, b)\nEdit', true)).toEqual(['Bash(a, b)', 'Edit']);
    const file = { roles: { supervisor: { agent: 'claude' }, 'new-role': { agent: 'claude' }, lead } };
    expect(newName(file)).toBe('new-role-2');
    expect(Object.keys(renamed(file, 'new-role', 'notes').roles)).toEqual(['supervisor', 'notes', 'lead']);
    expect(lineupText(lead, [agent('claude')])).toBe('Claude Code · opus · max · pushes and merges');
  });

  it('says in fixed sentences what a role may do', () => {
    const said = inShort('lead', lead, agent('claude'), true);
    expect(said).toContain('Shows you its plan before it starts.');
    // Review r35: a Supervisor role in plan mode is refused: the summary says so, never "changes no file"
    const planned = inShort('supervisor', { agent: 'claude', permissions: { mode: 'plan' } }, agent('claude'), false);
    expect(planned.join(' ')).not.toContain('changes no file');
    expect(planned.join(' ')).toContain('this role is refused');
    // Review r33, 2: the Supervisor's plan_first is ignored at launch, so it promises no plan
    expect(inShort('supervisor', { ...lead, permissions: { ...lead.permissions, plan_first: true } }, agent('claude'), true)).not.toContain('Shows you its plan before it starts.');
    expect(said).toContain('Pushes branches and merges pull requests without asking (never a force push).');
    const own: RoleDef = { agent: 'claude', permissions: { mode: 'manual' } };
    expect(inShort('notes', own, agent('claude'), false)).toEqual([
      'No harness rules: the definition is the whole role.',
      'Asks you before every edit and every command.',
      'No rule of it denies git push and gh pr merge: it asks you first, as for any command.',
    ]);
    // Every agent is on (MCR-406): no note says one is off
    expect(inShort('notes', { agent: 'codex' }, agent('codex'), false).join(' ')).not.toContain('Settings → Harnesses');
  });
});

it('keeps startup limits on supporting agents, names removed limits on a switch, and omits defaults', () => {
  const inventory = { harness_mcp_only: true, skills_off: ['demo'] };
  const def = { ...lead, inventory };
  expect(inShort('supervisor', { agent: 'claude', inventory }, agent('claude'), false).join(' ')).toContain('use their own startup inventory');
  expect(inShort('lead', def, agent('claude'), false).join(' ')).toContain('inherit these startup restrictions');
  expect(onAgent('lead', def, agent('claude', { inventory: true })).def.inventory).toEqual(inventory);
  const changed = onAgent('lead', def, agent('codex'));
  expect(changed.def.inventory).toBeUndefined();
  expect(changed.cleared).toContain('startup inventory');
  expect(clean({ agent: 'claude', inventory: { skills_off: [], plugins_off: [], disable_skills: false, harness_mcp_only: false }, permissions: { only: [] } }))
    .toEqual({ agent: 'claude', permissions: { only: [] } });
});
