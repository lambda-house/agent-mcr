// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import RolesSettings from './RolesSettings';
import { harnessApi, type RoleAgent, type RolesFile, type RolesView } from '../utils/harness';

vi.mock('../utils/harness', async importOriginal => ({
  ...await importOriginal<object>(),
  harnessApi: { roles: vi.fn(), parseRoles: vi.fn(), renderRoles: vi.fn(), saveRoles: vi.fn(), acceptRoles: vi.fn(), inference: vi.fn() },
}));

const agents: RoleAgent[] = [
  { id: 'claude', label: 'Claude Code', supervises: true, takesTasks: true, model: true, fallbackModel: true, efforts: ['low', 'medium', 'high', 'xhigh', 'max'], modes: ['plan', 'manual', 'acceptEdits', 'auto'], rungs: { plan: 'readOnly', manual: 'ask', acceptEdits: 'edit' }, tools: true, planFirst: true },
  { id: 'codex', label: 'Codex', supervises: true, takesTasks: true, model: true, fallbackModel: false, efforts: ['low', 'medium', 'high', 'xhigh'], modes: ['read-only', 'workspace-write'], rungs: { 'read-only': 'readOnly', 'workspace-write': 'edit' }, tools: false, planFirst: false, inference: ['openai-responses'] },
];
const file: RolesFile = { roles: {
  supervisor: { label: 'Supervisor', agent: 'claude', model: 'opus', permissions: { mode: 'acceptEdits' } },
  lead: { label: 'Lead', rules: 'lead', agent: 'claude', model: 'opus', permissions: { mode: 'acceptEdits', push: 'delivery', deny_sets: ['force-push'] } },
  validator: { label: 'Validator', rules: 'validator', agent: 'codex', permissions: { mode: 'workspace-write', worktree: 'scratch' } },
} };
const view = (f: RolesFile): RolesView => ({ file: f, roles: Object.keys(f.roles).map(name => ({ name, id: `${f.roles[name].rules ?? (name === 'supervisor' ? 'supervisor' : 'custom')}@${name}`, deliversWithoutAsking: f.roles[name].permissions?.push === 'delivery' && f.roles[name].agent === 'claude' })) });
const TEXT = '# my roles\nroles:\n  supervisor: {}\n';

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const q = <T extends Element>(sel: string) => host.querySelector(sel) as T;
const rows = () => [...host.querySelectorAll('[role="option"]')].map(r => r.querySelector('.roles-row-name')!.textContent);
const tab = (name: string) => [...host.querySelectorAll('[role="tab"]')].find(t => t.textContent === name) as HTMLButtonElement;
const button = (name: string) => [...host.querySelectorAll('button')].find(b => b.textContent === name) as HTMLButtonElement | undefined;
const type = async (el: HTMLInputElement | HTMLTextAreaElement, value: string) => {
  await act(async () => {
    const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value')!.set!.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await flush();
};

beforeEach(() => {
  vi.resetAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  vi.mocked(harnessApi.roles).mockResolvedValue({ text: TEXT, saved: true, view: view(file), agents });
  vi.mocked(harnessApi.renderRoles).mockImplementation(async f => ({ text: `rendered ${Object.keys(f.roles).join(',')}`, view: view(f) }));
  vi.mocked(harnessApi.saveRoles).mockResolvedValue();
  vi.mocked(harnessApi.inference).mockResolvedValue({ settings: { endpoints: [], defaults: {} }, speaks: {} });
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it('shows the lineup beside the selected role, without buttons on the rows', async () => {
  await act(async () => root.render(<RolesSettings/>)); await flush();
  expect(rows()).toEqual(['Supervisor', 'Lead', 'Validator']);
  expect(q('[role="option"][aria-selected="true"]').textContent).toContain('Lead');
  expect(host.querySelectorAll('[role="option"] button').length).toBe(0);
  expect(q<HTMLFormElement>('form').getAttribute('aria-label')).toBe('Role Lead');
  expect(host.textContent).toContain('Pushes branches and merges pull requests');
  // The Supervisor's form has no Delete, and its name and rules are fixed
  await act(async () => (host.querySelector('[data-role-row="supervisor"]') as HTMLButtonElement).click()); await flush();
  expect(button('Delete role')).toBeUndefined();
  expect(host.textContent).toContain('cannot be deleted');
  expect(q<HTMLInputElement>('input[aria-label="Name"]').disabled).toBe(true);
  expect(q('select[aria-label="Harness rules"]')).toBeNull();
  expect([...q<HTMLSelectElement>('select[aria-label="Agent"]').options].find(o => o.value === 'codex')?.disabled).toBe(false);
  // It never starts with a plan, so the form does not offer it (review r11)
  expect(host.textContent).not.toContain('Show me its plan first');
  // Nor plan mode (review r12) or auto (review r13), which the file check refuses
  expect([...q<HTMLSelectElement>('select[aria-label="Mode"]').options].map(o => o.value)).toEqual(['manual', 'acceptEdits']);
});

it('switches the Supervisor to Codex with its default model and equivalent sandbox', async () => {
  await act(async () => root.render(<RolesSettings/>)); await flush();
  await act(async () => (host.querySelector('[data-role-row="supervisor"]') as HTMLButtonElement).click()); await flush();
  const agent = q<HTMLSelectElement>('select[aria-label="Agent"]');
  await act(async () => {
    agent.value = 'codex';
    agent.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await flush();
  expect(harnessApi.renderRoles).toHaveBeenLastCalledWith({ roles: { ...file.roles, supervisor: { label: 'Supervisor', agent: 'codex', permissions: { mode: 'workspace-write' } } } });
});

it('says a hand-written plan_first on the Supervisor is not used, and takes it out on a click (review r11)', async () => {
  const planned: RolesFile = { roles: { ...file.roles, supervisor: { ...file.roles.supervisor, permissions: { mode: 'acceptEdits', plan_first: true } } } };
  vi.mocked(harnessApi.roles).mockResolvedValue({ text: TEXT, saved: true, view: view(planned), agents });
  await act(async () => root.render(<RolesSettings/>)); await flush();
  await act(async () => (host.querySelector('[data-role-row="supervisor"]') as HTMLButtonElement).click()); await flush();
  expect(host.textContent).toContain('Its plan_first is not used.');
  await act(async () => button('Take it out')!.click()); await flush();
  expect(harnessApi.renderRoles).toHaveBeenLastCalledWith({ roles: { ...planned.roles, supervisor: { label: 'Supervisor', agent: 'claude', model: 'opus', permissions: { mode: 'acceptEdits' } } } });
});

it('edits, deletes and adds roles in the draft, and saves the text', async () => {
  await act(async () => root.render(<RolesSettings/>)); await flush();
  expect(button('Save')!.disabled).toBe(true);
  await type(q<HTMLInputElement>('input[aria-label="Label"]'), 'Track lead');
  expect(harnessApi.renderRoles).toHaveBeenLastCalledWith({ roles: { ...file.roles, lead: { ...file.roles.lead, label: 'Track lead' } } });
  expect(rows()).toEqual(['Supervisor', 'Track lead', 'Validator']);
  expect(host.textContent).toContain('its comments are not kept');
  await act(async () => button('Delete role')!.click()); await flush();
  expect(rows()).toEqual(['Supervisor', 'Validator']);
  expect(q('[role="option"][aria-selected="true"]').textContent).toContain('Validator');
  await act(async () => button('Add a role…')!.click()); await flush();
  expect(rows()).toEqual(['Supervisor', 'Validator', 'New role']);
  expect(q<HTMLInputElement>('input[aria-label="Name"]').value).toBe('new-role');
  expect(button('Save')!.disabled).toBe(false);
  await act(async () => button('Save')!.click()); await flush();
  expect(harnessApi.saveRoles).toHaveBeenCalledWith('rendered supervisor,validator,new-role');
  expect(harnessApi.roles).toHaveBeenCalledTimes(2);
});

it('switches to the YAML view and back only when the text parses', async () => {
  await act(async () => root.render(<RolesSettings/>)); await flush();
  await act(async () => tab('YAML').click()); await flush();
  const area = q<HTMLTextAreaElement>('textarea[aria-label="roles.yaml"]');
  expect(area.value).toBe(TEXT);
  vi.mocked(harnessApi.parseRoles).mockResolvedValueOnce({ error: 'line 3: unknown field `colour`' });
  await type(area, 'roles:\n  supervisor:\n    colour: red\n');
  expect(q('[role="alert"]').textContent).toBe('line 3: unknown field `colour`');
  expect(button('Save')!.disabled).toBe(true);
  await act(async () => tab('Form').click()); await flush();
  expect(q('textarea[aria-label="roles.yaml"]')).not.toBeNull();
  const fixed: RolesFile = { roles: { supervisor: file.roles.supervisor } };
  vi.mocked(harnessApi.parseRoles).mockResolvedValueOnce({ view: view(fixed) });
  await type(q<HTMLTextAreaElement>('textarea[aria-label="roles.yaml"]'), 'roles:\n  supervisor:\n    agent: claude\n');
  await act(async () => tab('Form').click()); await flush();
  expect(rows()).toEqual(['Supervisor']);
  // Saved from the YAML view: the text as typed, comments and all
  await act(async () => button('Save')!.click()); await flush();
  expect(harnessApi.saveRoles).toHaveBeenCalledWith('roles:\n  supervisor:\n    agent: claude\n');
});

it('says what a change of agent took out', async () => {
  await act(async () => root.render(<RolesSettings/>)); await flush();
  const select = q<HTMLSelectElement>('select[aria-label="Agent"]');
  await act(async () => { select.value = 'codex'; select.dispatchEvent(new Event('change', { bubbles: true })); }); await flush();
  expect(host.textContent).toContain('Cleared, because Codex does not take it: mode (now workspace-write, the same step), deny rules.');
  expect(harnessApi.renderRoles).toHaveBeenLastCalledWith({ roles: { ...file.roles, lead: { label: 'Lead', rules: 'lead', agent: 'codex', model: 'opus', permissions: { mode: 'workspace-write', push: 'delivery' } } } });
});

it('keeps a read-only role read-only on another agent, and makes the operator choose where it has no such step (review round 3, P2-5)', async () => {
  const agy: RoleAgent = { id: 'antigravity', label: 'Antigravity', supervises: false, takesTasks: false, model: false, fallbackModel: false, efforts: [], modes: ['plan', 'accept-edits'], rungs: { plan: 'readOnly', 'accept-edits': 'edit' }, tools: false, planFirst: false, bareMode: 'accept-edits', modeOptional: true };
  const roles: RolesFile = { roles: { ...file.roles, notes: { label: 'Notes', agent: 'codex', permissions: { mode: 'read-only' } }, asks: { label: 'Asks', agent: 'claude', permissions: { mode: 'manual' } } } };
  vi.mocked(harnessApi.roles).mockResolvedValue({ text: TEXT, saved: true, view: view(roles), agents: [...agents, agy] });
  await act(async () => root.render(<RolesSettings/>)); await flush();
  const toAntigravity = async () => {
    const select = q<HTMLSelectElement>('select[aria-label="Agent"]');
    await act(async () => { select.value = 'antigravity'; select.dispatchEvent(new Event('change', { bubbles: true })); }); await flush();
  };
  await act(async () => (host.querySelector('[data-role-row="notes"]') as HTMLButtonElement).click()); await flush();
  await toAntigravity();
  expect(q<HTMLSelectElement>('select[aria-label="Mode"]').value).toBe('plan');
  expect(harnessApi.renderRoles).toHaveBeenLastCalledWith(expect.objectContaining({ roles: expect.objectContaining({ notes: { label: 'Notes', agent: 'antigravity', permissions: { mode: 'plan' } } }) }));
  // Claude Code's manual asks before every edit; Antigravity has no such step
  await act(async () => (host.querySelector('[data-role-row="asks"]') as HTMLButtonElement).click()); await flush();
  await toAntigravity();
  const mode = q<HTMLSelectElement>('select[aria-label="Mode"]');
  expect([mode.value, [...mode.options].find(o => o.value === 'manual')?.disabled]).toEqual(['manual', true]);
  expect(host.textContent).toContain('Antigravity has no step that asks before every edit: choose a mode');
  expect(host.textContent).toContain('Antigravity has no mode manual: this role is refused. Choose another mode.');
});

it('offers the endpoints the agent speaks, and then only their models (MCR-408)', async () => {
  vi.mocked(harnessApi.inference).mockResolvedValue({ settings: { endpoints: [
    { id: 'vllm', name: 'vLLM', baseUrl: 'http://h/v1', api: 'openai-responses', models: ['coder', 'org/big@q4'], defaultModel: null },
    { id: 'ollama', name: 'Ollama', baseUrl: 'http://h/v1', api: 'openai-chat', models: ['qwen3:8b'], defaultModel: null },
  ], defaults: {} }, speaks: { codex: ['openai-responses'] } });
  await act(async () => root.render(<RolesSettings/>)); await flush();
  // Claude Code speaks none of them here: no picker
  expect(q('select[aria-label="Endpoint"]')).toBeNull();
  await act(async () => (host.querySelector('[data-role-row="validator"]') as HTMLButtonElement).click()); await flush();
  const endpoint = q<HTMLSelectElement>('select[aria-label="Endpoint"]');
  expect([...endpoint.options].map(o => o.value)).toEqual(['', 'vllm']);
  await act(async () => { endpoint.value = 'vllm'; endpoint.dispatchEvent(new Event('change', { bubbles: true })); }); await flush();
  const model = q<HTMLSelectElement>('select[aria-label="Model"]');
  expect([...model.options].map(o => o.value)).toEqual(['', 'coder', 'org/big@q4']);
  await act(async () => { model.value = 'org/big@q4'; model.dispatchEvent(new Event('change', { bubbles: true })); }); await flush();
  expect(harnessApi.renderRoles).toHaveBeenLastCalledWith({ roles: { ...file.roles, validator: { ...file.roles.validator, endpoint: 'vllm', model: 'org/big@q4' } } });
});

it('shows a role\'s endpoint its agent cannot use as it is, never as its own provider (review of 66d756c)', async () => {
  const onChat = { ...file, roles: { ...file.roles, validator: { ...file.roles.validator, endpoint: 'ollama' } } };
  vi.mocked(harnessApi.roles).mockResolvedValue({ text: TEXT, saved: true, view: view(onChat), agents });
  vi.mocked(harnessApi.inference).mockResolvedValue({ settings: { endpoints: [
    { id: 'ollama', name: 'Ollama', baseUrl: 'http://h/v1', api: 'openai-chat', models: ['qwen3:8b'], defaultModel: null },
  ], defaults: {} }, speaks: {} });
  await act(async () => root.render(<RolesSettings/>)); await flush();
  await act(async () => (host.querySelector('[data-role-row="validator"]') as HTMLButtonElement).click()); await flush();
  const endpoint = q<HTMLSelectElement>('select[aria-label="Endpoint"]');
  expect(endpoint.value).toBe('ollama');
  expect(endpoint.selectedOptions[0].textContent).toContain('Codex cannot use it');
  // Unread settings: said so, not "not in Settings → Inference"
  vi.mocked(harnessApi.inference).mockRejectedValue('no service');
  await act(async () => root.unmount()); root = createRoot(host);
  await act(async () => root.render(<RolesSettings/>)); await flush();
  await act(async () => (host.querySelector('[data-role-row="validator"]') as HTMLButtonElement).click()); await flush();
  expect(q<HTMLSelectElement>('select[aria-label="Endpoint"]').selectedOptions[0].textContent).toContain('could not be read');
});

it('cannot edit a file it cannot read', async () => {
  vi.mocked(harnessApi.roles).mockResolvedValue({ saved: false, unreadable: true, error: 'roles.yaml is not a regular file (a link is never followed)', agents });
  await act(async () => root.render(<RolesSettings/>)); await flush();
  expect(q('[role="alert"]').textContent).toContain('only the Supervisor is offered');
  expect(button('Save')).toBeUndefined();
});

it('says when the file changed outside the screen, and lets the operator take it as theirs', async () => {
  vi.mocked(harnessApi.roles).mockResolvedValueOnce({ text: TEXT, saved: true, view: view(file), agents, outside: { changed: true } });
  vi.mocked(harnessApi.acceptRoles).mockResolvedValue();
  await act(async () => root.render(<RolesSettings/>)); await flush();
  expect(q('.roles-outside').textContent).toContain('changed outside this screen');
  // A notice only: the roles are shown and can be edited
  expect(rows()).toEqual(['Supervisor', 'Lead', 'Validator']);
  await act(async () => button('I read it; it is mine')!.click()); await flush();
  expect(harnessApi.acceptRoles).toHaveBeenCalledTimes(1);
  expect(q('.roles-outside')).toBeNull();
});

it('never offers auto, on any role or agent, and offers the default where a role may leave its mode out (MCR-407)', async () => {
  const agy: RoleAgent = { id: 'antigravity', label: 'Antigravity', supervises: false, takesTasks: false, model: false, fallbackModel: false, efforts: [], modes: ['plan', 'accept-edits', 'auto'], tools: false, planFirst: false, bareMode: 'accept-edits', modeOptional: true };
  const withAgy: RolesFile = { roles: { ...file.roles, notes: { label: 'Notes', agent: 'antigravity' } } };
  vi.mocked(harnessApi.roles).mockResolvedValue({ text: TEXT, saved: true, view: view(withAgy), agents: [...agents, agy] });
  await act(async () => root.render(<RolesSettings/>)); await flush();
  const modes = () => [...q<HTMLSelectElement>('select[aria-label="Mode"]').options].map(o => [o.value, o.textContent]);
  // The lead on Claude Code: its rungs below auto
  expect(modes().map(m => m[0])).toEqual(['plan', 'manual', 'acceptEdits']);
  // A role on Antigravity without a mode: its default, then its rungs below auto
  await act(async () => (host.querySelector('[data-role-row="notes"]') as HTMLButtonElement).click()); await flush();
  expect(modes()).toEqual([['', 'accept-edits (adapter default)'], ['plan', 'plan'], ['accept-edits', 'accept-edits']]);
  expect(host.textContent).toContain('Starts in the mode accept-edits, its default.');
});

it('shows a saved auto mode as refused, not as a choice, and says the role does not start (MCR-407 P3-11)', async () => {
  const agy: RoleAgent = { id: 'antigravity', label: 'Antigravity', supervises: false, takesTasks: false, model: false, fallbackModel: false, efforts: [], modes: ['plan', 'accept-edits'], tools: false, planFirst: false, bareMode: 'accept-edits', modeOptional: true };
  const withAuto: RolesFile = { roles: { ...file.roles, notes: { label: 'Notes', agent: 'antigravity', permissions: { mode: 'auto' } } } };
  vi.mocked(harnessApi.roles).mockResolvedValue({ text: TEXT, saved: true, view: view(withAuto), agents: [...agents, agy] });
  await act(async () => root.render(<RolesSettings/>)); await flush();
  await act(async () => (host.querySelector('[data-role-row="notes"]') as HTMLButtonElement).click()); await flush();
  const select = q<HTMLSelectElement>('select[aria-label="Mode"]');
  const options = [...select.options].map(o => [o.value, o.textContent, o.disabled]);
  expect(options).toEqual([['', 'accept-edits (adapter default)', false], ['auto', 'auto (refused)', true], ['plan', 'plan', false], ['accept-edits', 'accept-edits', false]]);
  expect(select.value).toBe('auto');
  expect(host.textContent).toContain('The mode auto is refused');
  expect(host.textContent).not.toContain('Starts in the mode auto');
});

it('offers startup controls only when supported and writes them to the selected role', async () => {
  vi.mocked(harnessApi.roles).mockResolvedValue({ text: TEXT, saved: true, view: view(file), agents: [{ ...agents[0], inventory: true, toolsOnly: true }, agents[1]] });
  await act(async () => root.render(<RolesSettings/>)); await flush();
  const toggle = async (label: string) => {
    const field = [...host.querySelectorAll('label.roles-check')].find(el => el.textContent?.includes(label))!;
    await act(async () => field.querySelector('input')!.click()); await flush();
  };
  const draft = () => vi.mocked(harnessApi.renderRoles).mock.lastCall![0].roles.lead;
  expect(host.textContent).toContain('Leave unchecked to use Claude’s standard tools');
  expect(host.textContent).toContain('include ToolSearch');
  await toggle('Use only harness MCP servers');
  await toggle('Disable all skills');
  expect(draft().inventory).toEqual({ harness_mcp_only: true, disable_skills: true });
  await toggle('Disable all skills');
  await type(q('input[aria-label="Skills off"]'), 'deploy, ops, deploy');
  await type(q('input[aria-label="Plugins off"]'), 'extra@store');
  await type(q('input[aria-label="Skills"]'), 'close-out');
  await toggle('Use only listed built-in tools');
  expect(draft().permissions?.only).toEqual([]);
  expect(host.textContent).toContain('exclude the Skill tool');
  await type(q('input[aria-label="Built-in tools"]'), 'default');
  expect(host.textContent).not.toContain('exclude the Skill tool');
  await type(q('textarea[aria-label="More deny rules"]'), 'Skill');
  expect(host.textContent).toContain('exclude the Skill tool');
  await type(q('textarea[aria-label="More deny rules"]'), '');
  await type(q('input[aria-label="Built-in tools"]'), 'Read, Edit');
  expect(draft().permissions?.only).toEqual(['Read', 'Edit']);
  await toggle('Use only listed built-in tools');
  expect(draft().permissions?.only).toBeUndefined();
  expect(draft().inventory).toEqual({ harness_mcp_only: true, skills_off: ['deploy', 'ops'], plugins_off: ['extra@store'] });
  await act(async () => q<HTMLButtonElement>('[data-role-row="validator"]').click()); await flush();
  expect(host.textContent).not.toContain('Startup inventory');
});

it('selects the Supervisor from Live without saving or changing the role', async () => {
  await act(async () => root.render(<RolesSettings initialRole="supervisor"/>)); await flush();
  expect(q('[role="option"][aria-selected="true"]').getAttribute('data-role-row')).toBe('supervisor');
  expect(harnessApi.saveRoles).not.toHaveBeenCalled();
  expect(harnessApi.renderRoles).not.toHaveBeenCalled();
});
