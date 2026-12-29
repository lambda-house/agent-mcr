import type { InferenceEndpoint, RoleAgent, RoleDef, RolesFile } from './harness';
import { BEST_EFFORT_GUARD } from './agents';

// Settings → Roles (MCR-400): the pure part of the form. The file's own rules
// are checked in Rust (`roles.rs`, `profiles::check`); what is here only keeps
// the form from offering what the chosen agent cannot take, and words it.

export const SUPERVISOR = 'supervisor';

/** The harness's own kinds of role; a role without one is the person's own */
export const RULES = ['lead', 'validator', 'implementer', 'sre', 'backlog'] as const;

export const DONE_FIELDS = ['refs', 'gates', 'verdict', 'unverified'] as const;

/** What each mode lets the agent do, in one sentence */
export const MODE_SAYS: Record<string, string> = {
  plan: 'Reads and plans. It changes no file.',
  'read-only': 'Reads and plans. It changes no file.',
  manual: 'Asks you before every edit and every command.',
  default: 'Asks you before every edit and every command.',
  acceptEdits: 'Edits files in its folder without asking. Commands still ask.',
  'auto-edit': 'Edits files in its folder without asking. Commands still ask.',
  'workspace-write': 'Edits files and runs commands inside its folder without asking. Anything outside asks.',
  // OpenCode and Antigravity (MCR-407)
  ask: 'Asks you before every edit and every command.',
  edit: 'Edits files in its folder without asking. Commands, the web and files outside its folder ask.',
  'accept-edits': 'Edits files in its folder without asking. Commands still ask.',
};

/** A role's or skill's name: lower-case letters, digits and '-', at most 40 */
export const validName = (s: string): boolean => /^[a-z0-9][a-z0-9-]{0,39}$/.test(s);

/** Items typed one per line, or separated by commas, without blanks or repeats */
export const parseList = (text: string, lines = false): string[] =>
  [...new Set(text.split(lines ? /\n/ : /[\n,]/).map(s => s.trim()).filter(Boolean))];

/** A role without the fields that are empty: the file leaves them out */
export function clean(def: RoleDef): RoleDef {
  const drop = (o: Record<string, unknown>) => {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(o)) {
      if (v === undefined || v === null || v === '' || v === false || (Array.isArray(v) && v.length === 0)) continue;
      if (typeof v === 'object' && !Array.isArray(v)) {
        const inner = drop(v as Record<string, unknown>);
        if (Object.keys(inner).length) out[k] = inner;
        continue;
      }
      out[k] = v;
    }
    return out;
  };
  const out = drop(def as unknown as Record<string, unknown>) as unknown as RoleDef;
  // An explicit empty list disables every built-in tool. Omitting it restores defaults.
  if (def.permissions?.only?.length === 0) out.permissions = { ...out.permissions, only: [] };
  if (out.permissions?.push === 'none') delete out.permissions.push;
  return { ...out, agent: def.agent };
}

/** The modes a role may have on an agent: never plan (MCR-318) or auto (MCR-126 M8) for the Supervisor, which the file check refuses (review r12–r14) */
export function roleModes(name: string, a: RoleAgent | undefined): string[] {
  // Never auto, for any role, until D18a (MCR-407); a service of this build leaves it out of `modes`, an older one still sends it
  return (a?.modes ?? []).filter(m => m !== 'auto' && !(name === SUPERVISOR && m === 'plan'));
}

/** The ladder's steps as a sentence names them */
const STEP_SAYS: Record<string, string> = { readOnly: 'read-only step', ask: 'step that asks before every edit', edit: 'step that edits without asking' };

/**
 * The role's explicit mode on agent `a`, moved from agent `from`: the word
 * `a` has for the same step of the ladder (MCR-407 review round 3, P2-5).
 * `undefined` when `a` has no such step this role may take: the operator
 * chooses, as nothing wider is ever chosen for them
 */
export function sameStep(name: string, mode: string, from: RoleAgent | undefined, a: RoleAgent): string | undefined {
  const offered = roleModes(name, a);
  const step = from?.rungs?.[mode];
  const there = a.rungs;
  if (step && there) return offered.find(m => there[m] === step);
  // Without the steps (an older service, a word the old agent did not have), only the same word, where it is offered
  return offered.includes(mode) ? mode : undefined;
}

/**
 * The role on another agent: what that agent cannot take is taken out, and
 * named. A mode it lacks becomes its first; a lead that delivers on an agent
 * with tool rules keeps the force-push denies
 */
export function onAgent(name: string, def: RoleDef, a: RoleAgent, endpoints: InferenceEndpoint[] = [], from?: RoleAgent): { def: RoleDef; cleared: string[] } {
  const cleared: string[] = [];
  const next: RoleDef = { ...def, agent: a.id, permissions: { ...def.permissions } };
  const p = next.permissions!;
  // An endpoint stays where the agent speaks its API, with its model (MCR-408)
  if (next.endpoint) {
    const speaks = a.inference ?? [];
    const e = endpoints.find(x => x.id === next.endpoint);
    if (!speaks.length || (e && !speaks.includes(e.api))) { delete next.endpoint; delete next.model; cleared.push('endpoint and its model'); }
  }
  if (next.model && !next.endpoint && (!a.model || (name === SUPERVISOR && def.agent !== a.id))) { delete next.model; cleared.push('model'); }
  if (next.fallback_model && !a.fallbackModel) { delete next.fallback_model; cleared.push('fallback model'); }
  if (next.effort && !a.efforts.includes(next.effort)) { delete next.effort; cleared.push('effort'); }
  const modes = roleModes(name, a);
  if (p.mode && modes.length) {
    // A mode the role named keeps its step, in the new agent's word; never a wider one (review round 3, P2-5)
    const same = sameStep(name, p.mode, from, a);
    const step = from?.rungs?.[p.mode];
    if (same && same !== p.mode) {
      cleared.push(`mode (now ${same}, the same step)`);
      p.mode = same;
    } else if (!same) {
      // Kept as it is, which the form shows as refused, until the operator chooses
      cleared.push(`mode (${a.label} has no ${step ? STEP_SAYS[step] : `mode ${p.mode}`}: choose a mode)`);
    }
  } else if (p.mode) {
    cleared.push('mode');
    delete p.mode;
  } else if (!a.modeOptional && modes.length) {
    // A role that named no mode keeps the agent's default where it may (OpenCode, Antigravity), else the lowest step
    p.mode = modes[0];
  }
  if (next.inventory && !a.inventory) { delete next.inventory; cleared.push('startup inventory'); }
  if (p.plan_first && !a.planFirst) { delete p.plan_first; cleared.push('plan first'); }
  if ((p.deny_sets?.length || p.deny?.length || p.only) && !a.tools) { delete p.deny_sets; delete p.deny; delete p.only; cleared.push('deny rules'); }
  // Qwen Code takes deny rules but no only list (MCR-407)
  if (p.only && !(a.toolsOnly ?? a.tools)) { delete p.only; cleared.push('only list'); }
  if (name !== SUPERVISOR && next.rules && !a.takesTasks) { delete next.rules; cleared.push('harness rules'); }
  if (p.push === 'delivery' && next.rules !== 'lead') { delete p.push; cleared.push('push'); }
  if (p.worktree && !a.takesTasks) { delete p.worktree; cleared.push('worktree'); }
  // An agent that takes no tasks has no executors: the file check refuses a limit on one (review r10)
  if (next.limits?.max_executors !== undefined && !a.takesTasks) { next.limits = { ...next.limits }; delete next.limits.max_executors; cleared.push('executors'); }
  if (p.push === 'delivery' && a.tools && !p.deny_sets?.includes('force-push')) p.deny_sets = [...(p.deny_sets ?? []), 'force-push'];
  return { def: clean(next), cleared };
}

/** A name for a new role that no role has yet */
export function newName(file: RolesFile): string {
  let name = 'new-role';
  for (let n = 2; name in file.roles; n++) name = `new-role-${n}`;
  return name;
}

/** The roles with one renamed, in the same order */
export function renamed(file: RolesFile, from: string, to: string): RolesFile {
  return { ...file, roles: Object.fromEntries(Object.entries(file.roles).map(([k, v]) => [k === from ? to : k, v])) };
}

/** One line for the lineup: the agent, the model, the effort, and delivery */
export function lineupText(def: RoleDef, agents: RoleAgent[]): string {
  const agent = agents.find(a => a.id === def.agent)?.label ?? def.agent;
  return [agent, def.endpoint ? `${def.model ?? 'default model'} on ${def.endpoint}` : def.model, def.effort, def.permissions?.push === 'delivery' ? 'pushes and merges' : ''].filter(Boolean).join(' · ');
}

/** What the role may do, in fixed sentences: the words the first design's approval dialog had */
export function inShort(name: string, def: RoleDef, a: RoleAgent | undefined, deliversWithoutAsking: boolean | undefined): string[] {
  if (!a) return [`No agent "${def.agent}" in this app.`];
  const p = def.permissions ?? {};
  const out: string[] = [];
  out.push(name === SUPERVISOR ? "The Supervisor's rules are fixed." : def.rules ? `The harness's rules for a ${def.rules} come first.` : 'No harness rules: the definition is the whole role.');
  // A mode the Supervisor never takes (plan, auto) refuses the role: the built-in Claude Supervisor starts instead,
  // and the summary says so rather than promise the mode (review r35)
  const effective = p.mode ?? (a.modeOptional ? a.bareMode ?? undefined : undefined);
  if (name === SUPERVISOR && p.mode && !roleModes(name, a).includes(p.mode)) out.push(`The Supervisor never starts in the mode ${p.mode}: this role is refused, and the built-in Claude Code Supervisor starts instead, editing files in its folder without asking.`);
  // A saved mode the form no longer offers (auto, until D18a) is refused when the role starts: never promised (MCR-407 P3-11)
  else if (p.mode && a.modes.length && !roleModes(name, a).includes(p.mode)) out.push(p.mode === 'auto' ? 'The mode auto is refused: no role may let the agent approve its own actions (D18a). This role does not start until you choose another mode.' : `${a.label} has no mode ${p.mode}: this role is refused. Choose another mode.`);
  // What the mode does here, where it differs from its words: OpenCode's edit on Windows asks (MCR-407 P3-10)
  else if (effective && a.editAsks?.includes(effective)) out.push(`${p.mode ? `Starts in the mode ${effective}` : `Starts in the mode ${effective}, its default`}, but on this system it asks you before every edit: the rule meant to keep it out of Agent MCR's settings folder cannot be written here. Commands, the web and files outside its folder ask too.`);
  // A best-effort block promises no read-only (MCR-442)
  else if (a.guard === 'permissionBestEffort' && effective === 'read-only') out.push('Its edit tools are denied, but only best-effort: a project\'s own OpenCode agent settings can allow them again.');
  else if (!p.mode && a.modeOptional && a.bareMode) out.push(`Starts in the mode ${a.bareMode}, its default.`);
  else out.push(p.mode && MODE_SAYS[p.mode] ? MODE_SAYS[p.mode] : p.mode ? `Starts in the mode ${p.mode}.` : `${a.label} is started as its own settings say. A role cannot set how it asks.`);
  // The Supervisor never starts in plan mode (roles.rs drops it): no promise of a plan (review r33, 2)
  if (p.plan_first && a.planFirst && name !== SUPERVISOR) out.push('Shows you its plan before it starts.');
  if (p.push === 'delivery') out.push(deliversWithoutAsking ? 'Pushes branches and merges pull requests without asking (never a force push).' : `Pushes and merges its track's work; ${a.label} asks you before each.`);
  if (def.inventory) out.push(name === SUPERVISOR
    ? 'The Supervisor’s direct executors use their own startup inventory.'
    : 'Executors inherit these startup restrictions. An agent that cannot apply them cannot start as an executor.');
  const denied = p.deny_sets?.includes('push-and-merge') || (p.deny?.includes('Bash(git push:*)') && p.deny?.includes('Bash(gh pr merge:*)'));
  if (a.tools && p.push !== 'delivery' && !denied) out.push('No rule of it denies git push and gh pr merge: it asks you first, as for any command.');
  if (!a.tools) out.push(`${a.label} takes no deny rules from a role.`);
  // Where its mode is shown, the limit of its guard too: nothing here says OpenCode protects the settings folder (MCR-442)
  if (a.guard === 'permissionBestEffort') out.push(BEST_EFFORT_GUARD);
  if (def.endpoint) out.push(`Runs on your endpoint "${def.endpoint}" (Settings → Inference) with ${def.model ? `its model "${def.model}"` : 'its default model'}, not on ${a.label}'s own provider.`);
  else if (def.model) out.push(`The model name "${def.model}" is passed to ${a.label} as written.`);
  return out;
}
