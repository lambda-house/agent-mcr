import { useIncidentState } from '../utils/incidents';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Button } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import { harnessApi, type InferenceEndpoint, type RoleAgent, type RoleDef, type RolesFile, type RolesRead, type RolesView } from '../utils/harness';
import { DONE_FIELDS, RULES, SUPERVISOR, clean, inShort, lineupText, newName, onAgent, parseList, renamed, roleModes, validName } from '../utils/roles';

export const ROLES_DESCRIPTION = 'Every role the app offers, in one file, roles.yaml, in its config folder. Each role runs on one agent and is checked before a session starts with it. There is always a Supervisor. Saving needs no approval: any program you run can change the file too, so read a role before you start it. A running session keeps the role it was started with until it is restarted.';

type Info = RolesView['roles'][number];

/** Settings → Roles (MCR-400): the lineup with the selected role's form, and the whole file as YAML; one Save. */
export default function RolesSettings({ initialRole }: { initialRole?: string }) {
  const [read, setRead] = useState<RolesRead | null>(null);
  const [savedText, setSavedText] = useState<string | null>(null);
  const [text, setText] = useState('');
  const [file, setFile] = useState<RolesFile | null>(null);
  const [info, setInfo] = useState<Info[]>([]);
  const [selected, setSelected] = useState(initialRole ?? '');
  const [view, setView] = useState<'form' | 'yaml'>('form');
  const [yamlError, setYamlError] = useIncidentState('roles.yaml.invalid', '');
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState('');
  const [error, setError] = useIncidentState('roles.edit.failed', '');
  const [cleared, setCleared] = useState('');
  const [formEdited, setFormEdited] = useState(false);
  // Settings → Inference's endpoints, for the endpoint picker; null until read, or when they could not be
  const [endpoints, setEndpoints] = useState<InferenceEndpoint[] | null>(null);
  // Only the answer to the newest change counts
  const seq = useRef(0);

  const show = (v: RolesView) => {
    setFile(v.file);
    setInfo(v.roles);
    setSelected(s => v.roles.some(r => r.name === s) ? s : v.roles.find(r => r.name !== SUPERVISOR)?.name ?? v.roles[0]?.name ?? '');
  };
  const load = async () => {
    const r = await harnessApi.roles();
    seq.current++;
    setRead(r);
    setSavedText(r.saved ? r.text ?? null : null);
    setText(r.text ?? '');
    setFormEdited(false);
    if (r.view) { show(r.view); setYamlError(''); }
    else { setFile(null); setInfo([]); setYamlError(r.error ?? ''); if (!r.unreadable) setView('yaml'); }
  };
  useEffect(() => {
    load().catch(e => setError(String(e)));
    harnessApi.inference().then(r => setEndpoints(r.error ? null : r.settings.endpoints)).catch(() => setEndpoints(null));
  }, []);

  if (!read) return error ? <SettingsSection title="Roles" description={ROLES_DESCRIPTION}><p role="alert" className="roles-error">{error}</p></SettingsSection> : null;
  if (read.unreadable) {
    return <SettingsSection title="Roles" description={ROLES_DESCRIPTION}>
      <p role="alert" className="roles-error">{read.error} Until it is fixed, only the Supervisor is offered, and nothing can be saved here.</p>
    </SettingsSection>;
  }

  const agents = read.agents;
  const editFile = (next: RolesFile) => {
    setFile(next); setNote(''); setError(''); setFormEdited(true);
    const n = ++seq.current;
    harnessApi.renderRoles(next)
      .then(r => { if (n === seq.current) { setText(r.text); setInfo(r.view.roles); } })
      .catch(e => { if (n === seq.current) setError(String(e)); });
  };
  const editText = (t: string) => {
    setText(t); setNote(''); setError(''); setFormEdited(false);
    const n = ++seq.current;
    harnessApi.parseRoles(t)
      .then(r => { if (n !== seq.current) return; if (r.view) { show(r.view); setYamlError(''); } else setYamlError(r.error ?? 'The text is not a roles file.'); })
      .catch(e => { if (n === seq.current) setYamlError(String(e)); });
  };
  const toView = (v: 'form' | 'yaml') => {
    if (v === 'form' && yamlError) { setNote('Fix what is said below the text to go back to the form.'); return; }
    setNote(''); setView(v);
  };
  const save = async () => {
    setBusy(true); setError(''); setNote('');
    try {
      await harnessApi.saveRoles(text);
      await load();
      setNote('Saved. New sessions of a role start with it; a running session keeps its role until it is restarted.');
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };
  const add = () => {
    if (!file) return;
    const name = newName(file);
    const claude = agents.find(a => a.id === 'claude') ?? agents[0];
    const mode = claude?.modes.includes('manual') ? 'manual' : claude?.modes[0];
    const def = clean({ label: 'New role', agent: claude?.id ?? 'claude', permissions: { mode, deny_sets: claude?.tools ? ['push-and-merge'] : undefined } });
    setSelected(name); setCleared(''); setView('form');
    editFile({ ...file, roles: { ...file.roles, [name]: def } });
  };

  const accept = async () => {
    setBusy(true);
    try { await harnessApi.acceptRoles(); await load(); } catch (e) { setError(String(e)); } finally { setBusy(false); }
  };
  const dirty = !read.saved || text !== savedText;
  const faults = info.filter(r => r.fault).length;
  const comments = formEdited && /^\s*#/m.test(savedText ?? '');
  const status = error ? <span role="alert" className="roles-error">{error}</span>
    : note ? <span role="status">{note}</span>
    : <span>
        {!read.saved ? 'Not saved yet: these are the roles the app starts with.' : dirty ? 'Not saved yet.' : 'Saved.'}
        {faults ? ` ${faults === 1 ? 'One role has a fault and is' : `${faults} roles have a fault and are`} not offered.` : ''}
        {comments ? ' A change in the form writes the file anew: its comments are not kept.' : ''}
      </span>;

  return <SettingsSection title="Roles" description={ROLES_DESCRIPTION}>
    <div className="roles-bar">
      <div className="roles-seg" role="tablist" aria-label="View">
        <button type="button" role="tab" aria-selected={view === 'form'} onClick={() => toView('form')}>Form</button>
        <button type="button" role="tab" aria-selected={view === 'yaml'} onClick={() => toView('yaml')}>YAML</button>
      </div>
      <span className="roles-status">{status}</span>
      <Button size="sm" disabled={busy || !file || !!yamlError} onClick={add}>Add a role…</Button>
      <Button variant="primary" size="sm" disabled={busy || !dirty || !!yamlError} onClick={() => void save()}>Save</Button>
    </div>
    {read.outside?.changed && <div className="roles-outside" role="alert">
      <span>roles.yaml changed outside this screen since it was last saved here: another program, or an agent, wrote it. It is read as it is; read the roles before you start one.</span>
      <Button size="sm" disabled={busy} onClick={() => void accept()}>I read it; it is mine</Button>
    </div>}
    {read.outside?.unknown && <p className="roles-hint">Whether roles.yaml changed outside this screen is not known: {read.outside.unknown}.</p>}
    {view === 'yaml' || !file
      ? <div className="roles-yaml">
          <textarea aria-label="roles.yaml" value={text} spellCheck={false} wrap="off" disabled={busy} onChange={e => editText(e.target.value)}/>
          {yamlError && <p role="alert" className="roles-error">{yamlError}</p>}
        </div>
      : <div className="roles-split">
          <Lineup file={file} info={info} agents={agents} selected={selected} onSelect={name => { setSelected(name); setCleared(''); }}/>
          {file.roles[selected] && <RoleForm key={selected} name={selected} def={file.roles[selected]} info={info.find(r => r.name === selected)} agents={agents} endpoints={endpoints} file={file} busy={busy} cleared={cleared}
            onChange={(def, gone) => { setCleared(gone ?? ''); editFile({ ...file, roles: { ...file.roles, [selected]: def } }); }}
            onRename={to => { setSelected(to); editFile(renamed(file, selected, to)); }}
            onDelete={() => {
              const names = Object.keys(file.roles);
              const at = names.indexOf(selected);
              const roles = { ...file.roles }; delete roles[selected];
              const rest = Object.keys(roles);
              setSelected(rest[Math.min(at, rest.length - 1)] ?? ''); setCleared('');
              editFile({ ...file, roles });
            }}/>}
        </div>}
  </SettingsSection>;
}

function Lineup({ file, info, agents, selected, onSelect }: { file: RolesFile; info: Info[]; agents: RoleAgent[]; selected: string; onSelect: (name: string) => void }) {
  const names = Object.keys(file.roles);
  const go = (i: number) => { if (i >= 0 && i < names.length) { onSelect(names[i]); (document.querySelector(`[data-role-row="${names[i]}"]`) as HTMLElement | null)?.focus(); } };
  return <div className="roles-lineup" role="listbox" aria-label="Roles">
    {names.map((name, i) => {
      const def = file.roles[name];
      const fault = info.find(r => r.name === name)?.fault;
      return <button key={name} type="button" role="option" data-role-row={name} aria-selected={name === selected} tabIndex={name === selected ? 0 : -1}
        className={`roles-row${name === selected ? ' on' : ''}`} onClick={() => onSelect(name)}
        onKeyDown={e => { if (e.key === 'ArrowDown') { e.preventDefault(); go(i + 1); } else if (e.key === 'ArrowUp') { e.preventDefault(); go(i - 1); } }}>
        <span className="roles-row-name">{def.label || name}{fault && <span className="roles-fault-mark" title={fault}>Fault</span>}</span>
        <span className="roles-row-what">{lineupText(def, agents)}</span>
      </button>;
    })}
  </div>;
}

/** Text that is a list: typed freely, read when it changes */
function ListField({ label, value, lines, onChange, disabled, placeholder }: { label: string; value: string[]; lines?: boolean; onChange: (v: string[]) => void; disabled?: boolean; placeholder?: string }) {
  const join = (v: string[]) => v.join(lines ? '\n' : ', ');
  const [draft, setDraft] = useState(join(value));
  const key = value.join('\u0000');
  useEffect(() => { if (parseList(draft, lines).join('\u0000') !== key) setDraft(join(value)); }, [key]); // eslint-disable-line react-hooks/exhaustive-deps
  const change = (t: string) => { setDraft(t); onChange(parseList(t, lines)); };
  return lines
    ? <textarea aria-label={label} className="roles-input roles-mono" rows={Math.min(8, Math.max(2, value.length + 1))} value={draft} spellCheck={false} disabled={disabled} placeholder={placeholder} onChange={e => change(e.target.value)}/>
    : <input type="text" aria-label={label} className="roles-input roles-mono" value={draft} spellCheck={false} disabled={disabled} placeholder={placeholder} onChange={e => change(e.target.value)}/>;
}

/** A whole number, or nothing */
function NumberField({ label, value, onChange, disabled }: { label: string; value: number | undefined; onChange: (v: number | undefined) => void; disabled?: boolean }) {
  return <input type="number" aria-label={label} className="roles-input roles-number" min={0} value={value ?? ''} disabled={disabled}
    onChange={e => { const n = e.target.value === '' ? undefined : Math.max(0, Math.floor(Number(e.target.value))); onChange(Number.isFinite(n) ? n : undefined); }}/>;
}

function Field({ label, children, hint, top }: { label: string; children: ReactNode; hint?: ReactNode; top?: boolean }) {
  return <div className={`roles-field${top ? ' top' : ''}`}>
    <span className="roles-label">{label}</span>
    <div className="roles-control">{children}{hint && <small className="roles-hint">{hint}</small>}</div>
  </div>;
}

function RoleForm({ name, def, info, agents, endpoints: read, file, busy, cleared, onChange, onRename, onDelete }: {
  name: string; def: RoleDef; info: Info | undefined; agents: RoleAgent[]; endpoints: InferenceEndpoint[] | null; file: RolesFile; busy: boolean; cleared: string;
  onChange: (def: RoleDef, cleared?: string) => void; onRename: (to: string) => void; onDelete: () => void;
}) {
  const [nameDraft, setNameDraft] = useState(name);
  const [nameError, setNameError] = useIncidentState('roles.name.invalid', '');
  const supervisor = name === SUPERVISOR;
  const a = agents.find(x => x.id === def.agent);
  // The Supervisor is never in plan mode or auto: the file check refuses both (review r12, r13)
  const modes = roleModes(name, a);
  const endpoints = read ?? [];
  const current = def.endpoint ? endpoints.find(x => x.id === def.endpoint) : undefined;
  const speaks = (x: InferenceEndpoint) => (a?.inference ?? []).includes(x.api);
  const p = def.permissions ?? {};
  const set = (patch: Partial<RoleDef>) => onChange(clean({ ...def, ...patch }));
  const perm = (patch: Partial<NonNullable<RoleDef['permissions']>>) => set({ permissions: { ...p, ...patch } });
  const inventory = def.inventory ?? {};
  const startup = (patch: RoleDef['inventory']) => set({ inventory: { ...inventory, ...patch } });
  const contract = (patch: Partial<NonNullable<RoleDef['contract']>>) => set({ contract: { ...def.contract, ...patch } });
  const limits = (patch: Partial<NonNullable<RoleDef['limits']>>) => set({ limits: { ...def.limits, ...patch } });
  const rename = (to: string) => {
    setNameDraft(to);
    if (to === name) { setNameError(''); return; }
    if (!validName(to)) { setNameError("Lower-case letters, digits and '-', at most 40."); return; }
    if (to in file.roles) { setNameError('Another role has this name.'); return; }
    setNameError(''); onRename(to);
  };
  const setSet = (s: 'force-push' | 'push-and-merge', on: boolean) => perm({ deny_sets: on ? [...(p.deny_sets ?? []).filter(x => x !== s), s] : (p.deny_sets ?? []).filter(x => x !== s) });
  const id = info?.id ?? (supervisor ? 'supervisor@supervisor' : `${def.rules ?? 'custom'}@${name}`);

  return <form className="roles-form" aria-label={`Role ${def.label || name}`} onSubmit={e => e.preventDefault()}>
    <div className="roles-form-head">
      <b>{def.label || name}</b>
      <span className="roles-mono roles-id" title="The id a session or a supervisor starts it with">{id}</span>
    </div>
    {info?.fault && <p role="alert" className="roles-error roles-fault">{info.fault}</p>}
    {cleared && <p role="status" className="roles-cleared">{cleared}</p>}

    <h4>Role</h4>
    <Field label="Name" hint={nameError ? <span className="roles-error">{nameError}</span> : supervisor ? 'The Supervisor keeps its name.' : undefined}>
      <input type="text" aria-label="Name" className="roles-input roles-mono" value={nameDraft} disabled={busy || supervisor} spellCheck={false} onChange={e => rename(e.target.value)}/>
    </Field>
    <Field label="Label"><input type="text" aria-label="Label" className="roles-input" value={def.label ?? ''} maxLength={60} disabled={busy} onChange={e => set({ label: e.target.value })}/></Field>
    <Field label="Summary"><input type="text" aria-label="Summary" className="roles-input" value={def.summary ?? ''} maxLength={200} disabled={busy} onChange={e => set({ summary: e.target.value })}/></Field>
    <Field label="Harness rules" hint={supervisor ? 'Fixed for the Supervisor.' : def.rules ? "The harness's own rules for this kind come before your definition." : 'None: the definition is the whole role.'}>
      {supervisor
        ? <span>supervisor</span>
        : <select aria-label="Harness rules" value={def.rules ?? ''} disabled={busy} onChange={e => set({ rules: e.target.value || undefined, permissions: e.target.value === 'lead' ? p : { ...p, push: undefined } })}>
            <option value="">None</option>
            {RULES.map(r => <option key={r} value={r} disabled={!!a && !a.takesTasks}>{r}</option>)}
          </select>}
    </Field>

    <h4>Definition</h4>
    <Field label="In your words" top hint="Given to the session after the harness's role guide, which wins. Never typed into a terminal.">
      <textarea aria-label="Definition" className="roles-input" rows={4} value={def.definition ?? ''} disabled={busy} onChange={e => set({ definition: e.target.value })}/>
    </Field>
    <Field label="Skills" hint="Skills this role expects, separated by commas. Other installed skills remain available unless disabled.">
      <ListField label="Skills" value={def.skills ?? []} disabled={busy} onChange={v => set({ skills: v })}/>
    </Field>

    <h4>Agent</h4>
    <Field label="Agent" hint="Every agent Agent MCR runs; Settings → Agents shows which are installed.">
      <select aria-label="Agent" value={def.agent} disabled={busy} onChange={e => {
        const next = agents.find(x => x.id === e.target.value);
        if (!next) return;
        const r = onAgent(name, def, next, endpoints, a);
        onChange(r.def, r.cleared.length ? `Cleared, because ${next.label} does not take it: ${r.cleared.join(', ')}.` : '');
      }}>
        {!a && <option value={def.agent}>{def.agent} (not in this app)</option>}
        {agents.map(x => <option key={x.id} value={x.id} disabled={x.id !== def.agent && supervisor && !x.supervises}>
          {x.label}{supervisor && !x.supervises ? ' (cannot supervise)' : ''}
        </option>)}
      </select>
    </Field>
 {/* Shown too where the agent takes none but the role names one, so it can be cleared (review of d3f8914) */}
    {a && ((a.inference ?? []).length > 0 || def.endpoint) && <Field label="Endpoint" hint="One of your own model servers (Settings → Inference); its own provider: the agent's, or its default endpoint there.">
      <select aria-label="Endpoint" value={def.endpoint ?? ''} disabled={busy} onChange={e => set({ endpoint: e.target.value || undefined, model: undefined, fallback_model: undefined })}>
        <option value="">Its own provider</option>
        {/* The role's endpoint is always shown as it is, never as another choice (review of 66d756c, P2 9) */}
        {def.endpoint && !current && <option value={def.endpoint}>{def.endpoint} ({read ? 'not in Settings → Inference' : 'Settings → Inference could not be read'})</option>}
        {current && !speaks(current) && <option value={current.id}>{current.name} ({current.id}): {a.label} cannot use it</option>}
        {endpoints.filter(speaks).map(x => <option key={x.id} value={x.id}>{x.name} ({x.id})</option>)}
      </select>
    </Field>}
    {a && def.endpoint
      ? <Field label="Model" hint="One the endpoint serves.">
          <select aria-label="Model" value={def.model ?? ''} disabled={busy} onChange={e => set({ model: e.target.value || undefined })}>
            <option value="">The endpoint's default</option>
            {def.model && !endpoints.find(x => x.id === def.endpoint)?.models.includes(def.model) && <option value={def.model}>{def.model}</option>}
            {(endpoints.find(x => x.id === def.endpoint)?.models ?? []).map(m => <option key={m} value={m}>{m}</option>)}
          </select>
        </Field>
      : a && (a.model
      ? <>
          <Field label="Model" hint={`Passed to ${a.label} as written; empty: its own choice.`}>
            <input type="text" aria-label="Model" className="roles-input roles-mono" value={def.model ?? ''} spellCheck={false} disabled={busy} onChange={e => set({ model: e.target.value.trim() || undefined })}/>
          </Field>
          {a.fallbackModel && <Field label="Fallback model">
            <input type="text" aria-label="Fallback model" className="roles-input roles-mono" value={def.fallback_model ?? ''} spellCheck={false} disabled={busy} onChange={e => set({ fallback_model: e.target.value.trim() || undefined })}/>
          </Field>}
        </>
      : <Field label="Model"><small className="roles-hint">{a.label} takes no model from a role.</small></Field>)}
    {a && a.efforts.length > 0 && <Field label="Effort">
      <select aria-label="Effort" value={def.effort ?? ''} disabled={busy} onChange={e => set({ effort: e.target.value || undefined })}>
        <option value="">The agent's own</option>
        {a.efforts.map(x => <option key={x} value={x}>{x}</option>)}
      </select>
    </Field>}

    <h4>Permissions</h4>
    {a && (a.modes.length
      ? <Field label="Mode">
          <select aria-label="Mode" value={p.mode ?? ''} disabled={busy} onChange={e => perm({ mode: e.target.value || undefined })}>
            {a.modeOptional && a.bareMode ? <option value="">{a.bareMode} (adapter default)</option> : !p.mode && <option value="">Choose</option>}
            {/* A saved mode the form does not offer stays shown, to be corrected: never as a choice (MCR-407 P3-11) */}
            {p.mode && !modes.includes(p.mode) && <option value={p.mode} disabled>{p.mode} (refused)</option>}
            {modes.map(m => <option key={m} value={m}>{m}</option>)}
          </select>
          {supervisor && p.mode === 'plan' && <small className="roles-hint">The Supervisor acts on your requests, so it never starts in plan mode; the file check refuses it. Choose another mode.</small>}
          {supervisor && p.mode === 'auto' && <small className="roles-hint">The Supervisor never runs in auto mode; the file check refuses it. Choose another mode.</small>}
          {!supervisor && p.mode && !modes.includes(p.mode) && <small className="roles-hint">{p.mode === 'auto' ? 'No role runs in auto mode until its security review (D18a); the file check refuses it.' : `${a.label} has no mode ${p.mode}; the file check refuses it.`} Choose another mode.</small>}
        </Field>
      : <Field label="Mode"><small className="roles-hint">{a.label} is started as its own settings say. A role cannot set how it asks.</small></Field>)}
    {/* The Supervisor never starts in plan mode: it acts on your requests (MCR-318). Not offered for it; a file that sets it is told so (review r11) */}
    {a?.planFirst && !supervisor && <Field label="Start">
      <label className="roles-check"><input type="checkbox" checked={!!p.plan_first} disabled={busy} onChange={e => perm({ plan_first: e.target.checked })}/> Show me its plan first</label>
    </Field>}
    {supervisor && p.plan_first && <Field label="Start"><small className="roles-hint">The Supervisor never starts with a plan: it acts on your requests. Its plan_first is not used. </small><Button variant="ghost" size="sm" disabled={busy} onClick={() => perm({ plan_first: undefined })}>Take it out</Button></Field>}
    {(def.rules === 'lead' || p.push === 'delivery') && <Field label="Push">
      <select aria-label="Push" value={p.push ?? 'none'} disabled={busy} onChange={e => {
        const push = e.target.value as 'none' | 'delivery';
        const sets = push === 'delivery' && a?.tools && !p.deny_sets?.includes('force-push') ? [...(p.deny_sets ?? []), 'force-push' as const] : p.deny_sets;
        perm({ push, deny_sets: sets });
      }}>
        <option value="none">Never</option>
        <option value="delivery">Delivery: push and merge its track's work</option>
      </select>
    </Field>}
    {a?.tools && <>
      <Field label="Deny" top>
        <label className="roles-check"><input type="checkbox" checked={!!p.deny_sets?.includes('push-and-merge')} disabled={busy} onChange={e => setSet('push-and-merge', e.target.checked)}/> Push and merge</label>
        <label className="roles-check"><input type="checkbox" checked={!!p.deny_sets?.includes('force-push')} disabled={busy} onChange={e => setSet('force-push', e.target.checked)}/> Force push, mirror push, deleting main</label>
      </Field>
      <Field label="More rules" top hint="Tool rules of the agent's own, one per line, such as Edit or Bash(kubectl apply:*).">
        <ListField label="More deny rules" lines value={p.deny ?? []} disabled={busy} onChange={v => perm({ deny: v })}/>
      </Field>
    </>}
    {a?.takesTasks && <Field label="Worktree">
      <label className="roles-check"><input type="checkbox" checked={p.worktree === 'scratch'} disabled={busy} onChange={e => perm({ worktree: e.target.checked ? 'scratch' : undefined })}/> A scratch worktree at the commit it reviews</label>
    </Field>}

    {a?.inventory && <>
      <h4>Startup inventory</h4>
      <Field label="MCP" hint="Keeps Agent MCR, connected memory and the Supervisor server when applicable. Remove external servers from the role’s expectations first.">
        <label className="roles-check"><input type="checkbox" checked={!!inventory.harness_mcp_only} disabled={busy}
          onChange={e => startup({ harness_mcp_only: e.target.checked })}/> Use only harness MCP servers</label>
      </Field>
      <Field label="Commands" hint="Includes Agent MCR skills. The role guide remains available through MCP.">
        <label className="roles-check"><input type="checkbox" checked={!!inventory.disable_skills} disabled={busy}
          onChange={e => startup({ disable_skills: e.target.checked })}/> Disable all skills and slash commands</label>
      </Field>
      <Field label="Skills off" hint="Enter skill names separated by commas. For marketplace skills, disable the plugin below.">
        <ListField label="Skills off" value={inventory.skills_off ?? []} disabled={busy} onChange={v => startup({ skills_off: v })}/>
      </Field>
      <Field label="Plugins off" hint="Enter marketplace plugin IDs separated by commas.">
        <ListField label="Plugins off" placeholder="plugin@marketplace" value={inventory.plugins_off ?? []} disabled={busy} onChange={v => startup({ plugins_off: v })}/>
      </Field>
      {a.toolsOnly && <Field label="Built-in tools" top hint="Claude starts with a smaller coding tool set. To use all standard tools, check the box and enter “default” on its own. For a custom list, separate names with commas and include ToolSearch for deferred tools. An empty list turns off every built-in tool. A parent’s list can narrow this selection.">
        <label className="roles-check"><input type="checkbox" checked={p.only !== undefined} disabled={busy}
          onChange={e => perm({ only: e.target.checked ? [] : undefined })}/> Use only listed built-in tools</label>
        {p.only && <ListField label="Built-in tools" placeholder="Read, Edit, Bash" value={p.only} disabled={busy} onChange={v => perm({ only: v })}/>}
      </Field>}
      {!!def.skills?.length && (p.deny?.includes('Skill') || (p.only && !p.only.includes('default') && !p.only.includes('Skill'))) &&
        <p role="status" className="roles-hint">This role expects skills, but its tool rules exclude the Skill tool. Allow Skill to let Claude invoke them.</p>}
    </>}

    <h4>Contract and limits</h4>
    <Field label="Done carries" top>
      <span className="roles-checks">{DONE_FIELDS.map(f => <label key={f} className="roles-check"><input type="checkbox" checked={!!def.contract?.done?.includes(f)} disabled={busy}
        onChange={e => contract({ done: e.target.checked ? [...(def.contract?.done ?? []).filter(x => x !== f), f] : (def.contract?.done ?? []).filter(x => x !== f) })}/> {f}</label>)}</span>
    </Field>
    <Field label="Status every" hint="Minutes between status reports, 5 to 1440.">
      <NumberField label="Status report minutes" value={def.contract?.report_status_every_min} disabled={busy} onChange={v => contract({ report_status_every_min: v })}/>
    </Field>
    <Field label="Owner words" hint="Words besides merge, push, build, release, spend and paid that only you give it.">
      <ListField label="Owner words" value={def.contract?.owner_words ?? []} disabled={busy} onChange={v => contract({ owner_words: v })}/>
    </Field>
    <Field label="MCP servers" hint="Your own servers the role expects; named in its guide, never added.">
      <ListField label="MCP servers" value={def.mcp ?? []} disabled={busy} onChange={v => set({ mcp: v })}/>
    </Field>
    {a?.takesTasks && <Field label="Executors" hint="At most this many sessions of its own.">
      <NumberField label="Executors" value={def.limits?.max_executors} disabled={busy} onChange={v => limits({ max_executors: v })}/>
    </Field>}
    <Field label="Token budget" hint="A soft budget that never interrupts.">
      <NumberField label="Token budget" value={def.limits?.tokens_soft} disabled={busy} onChange={v => limits({ tokens_soft: v })}/>
    </Field>
    <Field label="Reservations">
      <ListField label="Reservations" value={def.limits?.reservations ?? []} disabled={busy} onChange={v => limits({ reservations: v })}/>
    </Field>

    <h4>In short</h4>
    <ul className="roles-short">{inShort(name, def, a, info?.deliversWithoutAsking).map(s => <li key={s}>{s}</li>)}</ul>

    <div className="roles-foot">
      {supervisor
        ? <small className="roles-hint">There is always a Supervisor: it cannot be deleted.</small>
        : <><Button size="sm" disabled={busy} onClick={onDelete}>Delete role</Button><small className="roles-hint">Takes it out of the draft. Save writes the file.</small></>}
    </div>
  </form>;
}
