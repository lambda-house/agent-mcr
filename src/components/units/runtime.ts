// What Live asks the Units runtime (MCR-670): the saved preset, a project's status and every
// action on it. The editor (`Units.tsx`) imports nothing from here: it configures the preset,
// and only Live starts and manages its runs. A Local unit's `start` asks nothing and sends no
// task (MCR-676). Each other action but `status` asks the person in a native dialog of the
// app's own (`harness_commands::unit_runtime`); nothing here confirms one. A Work unit's launch
// asks there for the opt-in and the charter too, where they are missing (MCR-795).
import { invoke } from '@tauri-apps/api/core';
import type { UnitActivation, UnitRead } from './unit';

/** `past`: saved with another base branch, remote, build or CI setting than asked for. It is listed to read: only a launch that never came up can be closed in it (MCR-794) */
export interface MemberChoice { model?: string; effort?: string }
export type Choices = Record<string, MemberChoice>;
export interface Run { inference?: MemberChoice; past?: boolean; confirmed: boolean; closed?: boolean; replaces?: string; runId: string; digest: string; /** `jira:MCR-1` or `demo/w-3`, or a Local run's task */ issue: string; jiraKey?: string | null; member: string; session: string; head: string | null }
export interface Finding { id: string; severity: string; title: string; where: string }
export interface Round { command?: { base: string; passed: boolean } | null; round: number; validator: string; head: string; verdict: string; findings: Finding[]; resolved: string[];
  /** The version of the criteria it judged; none where the run had none (MCR-796) */
  plan?: number | null; results?: { n: number; result: 'met' | 'not-met' | 'not-checked' }[]; /** What the criteria leave out */ omits?: string[] }
/** A run's criteria. A version without `by` is the operator's own, approved with the start; a later one has a reason */
export interface CriteriaVersion { version: number; criteria: string[]; reason: string | null; by: string | null; at: number | null }
/** `version` is null while only the scope is approved and nobody has recorded criteria */
export interface RunPlan { version: number | null; criteria: { n: number; text: string }[]; scopeIn: string[]; scopeOut: string[]; versions: CriteriaVersion[] }
/** The run's item. `read` is false for a Jira issue, which the app never reads. `unread` is a change the lead did not record as read, `elsewhere` one found under another sign-in than the run started under; `unchecked` says why the merge check did not look, `notLooked` why the look just now found nothing out */
export interface RunItem { read: boolean; changes: number; unread: { digest: string; at: number; elsewhere?: boolean } | null; unchecked: string | null; notLooked?: string }
/** What a run's members recorded with the `unit` tool: their word, not checked against git or GitHub. */
export interface Delivery { checkCommand?: string; baseMoved?: boolean; mergeCheck?: string; ready?: { branch?: string; head: string }[]; runId: string; pullRequest: number | null; head: string | null; rounds: Round[]; open: Record<string, string>; followUps: Record<string, string>; checked: string | null; merged: string | null;
  plan?: RunPlan | null; item?: RunItem | null; /** What came after the latest verdict, where that approves */ afterApproval?: { item: boolean; criteria: boolean } }
/** The session a start confirmed, in the launch's own words: the page selects this one and guesses none. */
export interface Started { runId: string; member: string; session: string; willAsk?: string[] }
const promptNotice: Record<string, string> = {
  trust: 'Folder trust was not recorded. Claude Code may ask you to trust the folder.',
  no_root: 'No auto-mode root covered this launch.',
  operator_reviews: 'Codex sends approvals to you.',
  sandbox_plain: 'Codex uses the plain sandbox without Unix sockets or build caches.',
};
export const trustNotice = (start: Started) => (start.willAsk ?? []).map(key => promptNotice[key]).filter(Boolean).join(' ');
/** A run with a live session, as the app's question names it */
export interface OpenRun { runId: string; issue: string }
/** Such runs in one line */
export const openRuns = (runs: OpenRun[]) => runs.map(run => `run ${run.runId.slice(0, 8)} for ${run.issue}`).join(', ');
export interface Status {
  offers?: Record<string, { defaults: MemberChoice; model: boolean; models: string[]; efforts: string[] }>;
  revision: string;
  digest: string;
  charter: string;
  optedIn: boolean;
  /** An opt-in or approval is saved for this repository, perhaps for other settings than asked for: a revoke takes it */
  consent?: boolean;
  approved: boolean;
  blockers: string[];
  limitations: string[];
  /** Whether an auto-mode root of the operator covers the members' folder now, and what follows (MCR-669). It blocks nothing */
  autoMode?: string | null;
  /** The digest of the members' folder and what a start then gets of that. The start sends it back, and is refused if it would get something else. For a run's later member the app's own question does that */
  covered?: string | null;
  runs: Run[];
  delivery?: Delivery[];
  started?: Started;
  /** Where a Work unit's lead pushes, as the app read it from Git: the project page of `origin` */
  remote?: string;
  /** Only in the answer to a Work unit's check that asked for a fetch: the commit its members start from (MCR-794) */
  base?: Base;
  /** The issue a check or a start named, as the service took it (MCR-797) */
  source?: SourceStatus;
  /** Only in the answer to a check that names a source (MCR-677) */
  start?: StartCheck;
  /** The members' roles as the charter has them, a line each */
  roles?: string;
  /** What each role may do at most: its executors and owner words, a line each */
  rights?: string;
  /** What a Work start would be held to, in the answer to a check that names a source and a commit, or why there is none (MCR-796) */
  manifest?: Manifest | { refused: string };
  /** The open runs whose members lose the unit tool once a launch gives the approval that is missing now (MCR-795) */
  loses?: OpenRun[];
  /** The open runs whose members get it back by that approval, as after a revoke */
  regains?: OpenRun[];
}
/** The service's own words and facts, which the page only shows: a start names the digest, in the app and not here */
export interface Manifest {
  digest: string;
  approved: {
    repository: { name: string; remote: string };
    base: { branch: string; commit: string; date: string };
    checks: { checkCommand?: string; localBuild: string; environment: string; pullRequestCi: { found: 'named'; files: string[]; /** Every workflow there was read */ complete: boolean } | { found: 'none' } | { found: 'unread' } };
    members: Record<string, { role: string; agent: string; model?: string | null; fallbackModel?: string | null; effort?: string | null; mode?: string | null }>;
    limits: { engineersAtOnce: number; engineers: number; reviewRounds: number; validatorsWithoutVerdict: number };
    may: string[];
    operatorOnly: string[];
    /** Whether a root covers the members' folder: they run in auto mode then, whatever mode their role has */
    autoMode: { applies: boolean };
    /** The scope and criteria named in the form, each list only where it has a line (MCR-822) */
    plan?: Partial<PlanLines>;
    /** The session whose draft the form was filled from */
    preparedBy?: string;
  };
}
/** Text that is not the app's own, in quotes it cannot close: as `quoted_text` has it in the native questions */
export const quotedText = (text: string) => `“${text.replace(/[“”"]/g, "'")}”`;
/** The most characters of a build or environment name that the app's native question shows whole: `LABEL` in unit_runtime/question.rs */
export const QUESTION_LABEL = 50;
/** Whether that question cuts the middle out of the name: it shows one line, with single spaces */
export const cutInQuestion = (text: string) => [...text.trim().replace(/\s+/g, ' ')].length > QUESTION_LABEL;
/** What a Work start agrees on beside its charter. The criteria become version 1 of the run's own (MCR-822) */
export interface PlanLines { scopeIn: string[]; scopeOut: string[]; criteria: string[] }
/** A session's draft of a Work start, for the form. All of it is an agent's text and grants nothing (MCR-822) */
export interface UnitDraft extends PlanLines {
  choices?: Choices;
  id: string; by: string; at: number; until: number; reference: string; source: RunSource;
  /** Only a folder the person opened before; another one is `checkoutNamed`, a text to show */
  checkout: string | null; checkoutNamed?: string;
  checkCommand?: string | null; base: string | null; localBuild: string | null; ciEnvironment: string | null;
  /** For a Work item: the memory sign-in to check it under, null where memory is another one now */
  signIn?: string | null;
}
export const readDraft = (draft: string) => invoke<UnitDraft>('unit_draft', { draft });
/**
 * A commit of the remote's base branch, and how many commits this checkout's own branch of that name is behind it: null
 * for none. `own` is the branch the remote calls its own now, where it says one
 */
export interface Base { commit: string; date: string; subject: string; behind: number | null; own?: string | null }
/** What a Work unit's run is for: a Jira issue, or a workgraph item with the Jira issue it may have (MCR-797) */
export type RunSource = { kind: 'jira'; key: string } | { kind: 'workItem'; project: string; id: string; jiraKey?: string };
/** `state` is null where nobody read it, as for every Jira issue: only the lead reads that one, with its own tools */
export interface SourceStatus { kind: RunSource['kind']; reference: string; jiraKey?: string; state: 'open' | 'closed' | null; readWith: 'jira' | 'memory';
  /** The memory sign-in a Work item was read under. The start sends it back, and is refused under another one */
  signIn?: string;
  /** What a Work item says of itself, only where memory was read. An earlier service leaves both out */
  title?: string | null; labels?: string[] }
/** Whether a run can start for a source now: why not, with the run that holds it, or the ended run a further attempt follows */
export interface StartCheck { refused?: string; held?: { runId: string; session: string } | null; earlier?: string }
export interface Recovery { digest: string; backup: string }
export type Answer = Status | { revision: string; recovery: Recovery } | { revision: string; restored: true };
export type Action = 'recover' | 'status' | 'revoke' | 'start' | 'engineer' | 'validate' | 'replaceLead' | 'replaceValidator' | 'reconcile' | 'closeMissing';

/** What a repository is bound to. A local run names no build or environment. */
export interface Binding { local: boolean; repository: string; base: string; localBuild: string; ciEnvironment: string }
/** A binding the service recorded, and for a member session its run and seat. */
export interface Context extends Binding { runId?: string; member?: string }

export const WORK_FIELDS = { base: 'Base branch', localBuild: 'Local build', ciEnvironment: 'CI environment' } as const;
/** A Local unit's binding. `base` is the branch its members' checkouts start from, or '' for none: they work in the folder itself */
export const localBinding = (repository: string, base: string): Binding => ({ local: true, repository, base, localBuild: '', ciEnvironment: '' });
/**
 * A unit whose members all work in the repository folder itself (owner, 20 Dec 2026, MCR-676): a Local one with no
 * base, as a folder outside Git, below a checkout's top or on a detached head has none. It has no commits to name:
 * the service names each review, and a head it shows there is that name.
 */
export const shared = (b: Binding) => b.local && !b.base;
/** Whether a binding names all the runtime needs to check it */
export const bound = (b: Binding) => !!b.repository && (b.local || [b.base, b.localBuild, b.ciEnvironment].every(v => v.trim()));

export interface SavedMember { id: string; role: string; activation: UnitActivation; sessions: number }
/** The one saved unit, as `units_load` and `units_preview` give it. An editor's unsaved text is never here. */
export interface SavedUnit { revision: string; label: string; summary: string; agent: string; members: SavedMember[]; gaps: string[] | null; /** The file itself, with the members' skills */ text: string }

/** The saved revision and what it says of itself. Live starts this and nothing the editor holds unsaved. */
export async function loadSavedUnit(): Promise<SavedUnit> {
  const { yaml, revision } = await invoke<{ yaml: string; revision: string }>('units_load');
  const read = await invoke<UnitRead>('units_preview', { text: yaml });
  if ('error' in read) throw new Error(`The saved unit cannot be read: ${read.error}`);
  const { label, summary, agent, members } = read.definition.spec;
  return { revision, label, summary, agent, text: yaml,
    members: Object.entries(members).map(([id, m]) => ({ id, role: m.role, activation: m.activation, sessions: m.max_sessions })),
    gaps: read.gaps };
}

const seats = (unit: SavedUnit) => unit.members.filter(m => m.activation !== 'run-end')
  .map(m => m.activation === 'run-start' ? 'lead' : m.activation === 'harness' ? 'independent review' : m.sessions > 1 ? `${m.id}s` : m.id);
const agentName = (unit: SavedUnit) => unit.agent.charAt(0).toUpperCase() + unit.agent.slice(1);
/** Who runs, in the order they start, as one phrase for a menu: "Claude lead, engineers and independent review". A member that starts at a run's end is out of this runtime. */
export function whoRuns(unit: SavedUnit): string {
  const all = seats(unit);
  return `${agentName(unit)} ${all.length > 1 ? `${all.slice(0, -1).join(', ')} and ${all[all.length - 1]}` : all.join('')}`;
}
/** Why no member of a unit can be started on this installation now, given the unit's agent once it is read; '' when one can */
export type Unavailable = (agent?: string) => string;

/** The roles a start needs and this installation lacks. The inactive member's role is not asked for. */
export const roleGaps = (unit: SavedUnit) => (unit.gaps ?? []).filter(g => !unit.members.some(m => m.activation === 'run-end' && g.startsWith(`members.${m.id}.`)));

export interface Ask { action: Action; binding: Binding; revision: string; digest?: string; run?: Run; head?: string;
  /** For a Work unit's check or start */
  source?: RunSource;
  /** From the check that was shown before a start */
  covered?: string | null;
  /** The memory sign-in a Work item was read under: the row's for a check, the check's for a start */
  readUnder?: string;
  /** The ended run of this source, as the check named it, that a start is a further attempt after */
  earlier?: string;
  choices?: Choices;
  /** For a Work unit's check or start: its scope and criteria, and the id of the draft its form was filled from */
  plan?: PlanLines;
  checkCommand?: string;
  draft?: string;
  /** The app fetches a Work unit's base for this check: only for a click, on Continue, Check again or Check choices in the start form or on Check project in Unit runs. Without it a check asks no network (MCR-794) */
  fetch?: boolean }

/** One request to the runtime. The app checks the folder and asks the person; the service checks the rest. */
export function unitRuntime({ action, binding, revision, digest, run, source, head, earlier, covered, readUnder, fetch, choices, plan, checkCommand, draft }: Ask): Promise<Answer> {
  const { local, ...work } = binding;
  const launch = !!source && (action === 'start' || action === 'status');
  const request = {
    ...work,
    ...(launch && !local && checkCommand ? { checkCommand } : {}),
    ...(local ? { local: true, localBuild: 'local', ciEnvironment: 'none' } : {}),
    ...(fetch && !local && action === 'status' ? { fetch } : {}),
    revision, action, runId: action === 'start' ? earlier : run?.runId,
    target: ['replaceLead', 'replaceValidator', 'reconcile', 'closeMissing'].includes(action) ? run?.session : undefined,
    // A check and a revocation depend on no charter: they are asked whatever was last read
    digest: action === 'status' || action === 'revoke' ? undefined : digest,
    // A check that names a source is told whether a run can start for it
    source: action === 'start' || action === 'status' ? source : undefined,
    covered: action === 'start' ? covered ?? undefined : undefined,
    readUnder: source?.kind === 'workItem' && (action === 'start' || action === 'status') ? readUnder : undefined,
    // Left out where nothing is named: a service of an earlier build takes neither
    plan: launch && plan && (plan.scopeIn.length || plan.scopeOut.length || plan.criteria.length) ? plan : undefined,
    choices: (launch || (local && action === 'start')) && choices && Object.keys(choices).length ? choices : undefined,
    draft: launch ? draft : undefined,
    // Where the members share the folder nobody names a commit: the service names the review
    head: shared(binding) ? undefined : action === 'validate' ? head : action === 'replaceValidator' ? run?.head ?? undefined : undefined,
  };
  return invoke<Answer>('unit_runtime', { request });
}

/** The binding a member session's run was started with, from the service's records. A row's own mark is only a hint. */
export const sessionContext = async (session: string): Promise<Context | undefined> =>
  (await invoke<{ contexts: Context[] }>('unit_context', { session })).contexts[0];

/**
 * The local bindings this folder has history under, latest first, and the branch a unit started here takes as its
 * base: the folder's, when it is a checkout's top folder on a branch. None means a unit works in the folder itself.
 * `unread` says Git gave no answer, which is not "no branch". The app reads all of it: the page names no base of its own.
 */
export const repositoryContexts = (repository: string) => invoke<{ contexts: Context[]; branch?: string; unread?: string }>('unit_context', { repository });

/** The branch a checkout's remote calls its own, as the checkout last heard: null when it does not say. Asks no network */
export const remoteBase = (repository: string) => invoke<string | null>('unit_default_base', { repository });

/** The person said no in the app's own dialog: nothing changed and nothing failed. */
export const cancelled = (reason: unknown) => String(reason) === 'Cancelled';
export const FULL_COMMIT = /^[a-f0-9]{40}([a-f0-9]{24})?$/;
