import type { AgentGuard } from './agents';
import { basename } from './paths';
export { tildePath } from './paths';
import { Channel, invoke } from '@tauri-apps/api/core';
import type { Platform } from './platform';
import type { TileColour } from './tileColours';
import type { WorkAway, WorkChanged, WorkItem, WorkMemory, WorkProject } from './work';
import { agentInfo, setAgents, type AgentInfo } from './agents';

/** A launch profile held by the backend; the webview can only pick one by id. Every agent is on (MCR-406). */
export interface Profile {
  id: string; label: string; command: string; canSupervise: boolean; taskTracking: boolean;
  /** A session of it that the person starts by hand starts in plan mode unless they say otherwise (MCR-318) */
  planFirst?: boolean;
}
/** Something the start menus depend on changed (features, roles, the background processes): status is asked again */
export const HARNESS_PREFERENCES_CHANGED = 'harness-preferences-changed';
/** A completed install check in Settings → Agents, its answer as `detail`: Live asks again which agents are installed (MCR-406 review r19, 3), and the welcome card takes it (review r20, 2) */
export const AGENTS_CHECKED = 'agents-checked';

/** The wire API an inference endpoint speaks (`inference.rs`, MCR-408) */
export type InferenceApi = 'openai-chat' | 'openai-responses' | 'anthropic-messages';
/**
 * An inference endpoint of the owner's own. Keyless: there is no key field, a URL with credentials is
 * refused, and `keyed` is refused until MCR-409.
 */
export interface InferenceEndpoint { id: string; name: string; baseUrl: string; api: InferenceApi; models: string[]; defaultModel: string | null; keyed?: boolean }
/** inference.json: the endpoints, and per agent the one its launches use when a role names neither a model nor an endpoint */
export interface InferenceSettings { endpoints: InferenceEndpoint[]; defaults: Record<string, string> }
/** The settings, and the APIs each agent that can be pointed at an endpoint speaks */
/** `error`: inference.json is there but not valid; `settings` is then empty, and a save replaces the file */
export interface InferenceRead { settings: InferenceSettings; speaks: Record<string, InferenceApi[]>; error?: string }

/** One role of roles.yaml (MCR-400), in the file's own field names; a field left out is not set */
export interface RoleDef {
  label?: string;
  summary?: string;
  /** The harness's own rules: lead, validator, implementer, sre or backlog; left out: none */
  rules?: string;
  definition?: string;
  skills?: string[];
  agent: string;
  model?: string;
  fallback_model?: string;
  effort?: string;
  /** An endpoint of Settings → Inference by id (MCR-408); `model` is then one of its models */
  endpoint?: string;
  permissions?: {
    mode?: string;
    plan_first?: boolean;
    push?: 'none' | 'delivery' | 'feature-branches';
    deny_sets?: DenySet[];
    deny?: string[];
    only?: string[];
    worktree?: 'scratch';
  };
  inventory?: {
    harness_mcp_only?: boolean;
    disable_skills?: boolean;
    skills_off?: string[];
    plugins_off?: string[];
  };
  mcp?: string[];
  contract?: { done?: string[]; report_status_every_min?: number; owner_words?: string[] };
  limits?: { max_executors?: number; tokens_soft?: number; reservations?: string[] };
}
export type DenySet = 'force-push' | 'push-and-merge';
export interface RolesFile { roles: Record<string, RoleDef>; skills?: Record<string, { description: string; text: string }> }
/** Each role in file order with the id it is started as, or the check's fault */
export interface RolesView { roles: { name: string; id?: string; fault?: string; deliversWithoutAsking?: boolean }[]; file: RolesFile }
/** An agent a role can run on, and what it takes */
export interface RoleAgent {
  id: string; label: string; supervises: boolean; takesTasks: boolean;
  model: boolean; fallbackModel: boolean; efforts: string[];
  /** The rung words a role may name, lowest first: never its Auto word, which every role is refused until D18a (MCR-407; an older service still sends it) */
  modes: string[];
  /** The step of the ladder each of `modes` is (MCR-407): a role moved to another agent keeps its step; absent from an older service */
  rungs?: Record<string, 'readOnly' | 'ask' | 'edit'>;
  /** Takes deny rules */
  tools: boolean;
  /** Takes a list of the only tools it has; absent from an older service: as `tools` */
  toolsOnly?: boolean;
  /** Supports startup inventory settings. Older services omit this. */
  inventory?: boolean;
  /** The mode its bare line starts in; absent from an older service */
  bareMode?: string | null;
  /** A role may leave its mode out and runs on `bareMode` (OpenCode, Antigravity; MCR-407) */
  modeOptional?: boolean;
  /** The modes that on this system still ask before each edit (OpenCode's edit on Windows, MCR-407); absent from an older service: none */
  editAsks?: string[];
  /** How the config folder's guard reaches it; `permissionBestEffort` promises nothing (MCR-442); absent from an older service */
  guard?: AgentGuard;
  planFirst: boolean;
  /** The endpoint APIs it speaks (MCR-408); absent from an older service: none */
  inference?: InferenceApi[];
}
/** Whether Homebrew has a newer Agent MCR (MCR-401): `via` null when Homebrew did not install this app */
export type UpdateCheck = { via: null; running: string } | { via: 'brew'; running: string; latest: string; newer: boolean; installed?: string; install?: string; updateFailed?: string | null;
  /** The changelog the Homebrew tap holds, read from its local checkout (no request of the app's own); absent when the tap has none */
  notes?: string | null };
/** The fixed install-table lines that update Agent MCR through Homebrew (`agent_install::UPDATE`, `REINSTALL`) */
export const UPDATE_INSTALL = 'agent-mcr-update';
export const ANTIGRAVITY_PLUGIN_INSTALL = 'antigravity-plugin';
export const isUpdateInstall = (id: string | undefined) => id === UPDATE_INSTALL || id === 'agent-mcr-reinstall';
/** `outside`: whether roles.yaml changed since it was last saved from Settings → Roles, as the service keeps it (MCR-400) */
export interface RolesRead { text?: string; saved: boolean; error?: string; unreadable?: boolean; view?: RolesView; agents: RoleAgent[]; outside?: { changed?: boolean; unknown?: string } }
/**
 * The runner restart resumed sessions under new ids (MCR-271): a window event whose `detail` is
 * the map old id → new id, sent by Settings (`BackgroundPanel`) for Live, which moves its panes,
 * selection and Back/Forward places to the new ids.
 */
export const SESSIONS_MOVED = 'harness-sessions-moved';
export interface HostedExit { code: number; signal: string | null; at: number }
/**
 * A new session on a branch, in a worktree the harness makes (MCR-233). Both are what the person typed: the
 * backend checks them, and takes the repository from the folder it checked, never from the page
 */
export interface OnBranch { branch: string; base?: string }
/** What the New agent dialog asks for a branch and a base as typed: nothing while no branch is named, no base when none is given */
export function branchRequest(branch: string, base: string): OnBranch | undefined {
  const name = branch.trim();
  if (!name) return undefined;
  const from = base.trim();
  return from ? { branch: name, base: from } : { branch: name };
}
/** What became of a session's managed worktree when Close session closed it (`Harness::close_worktree`, through `end_worktree`) */
export interface WorktreeEnd { status: 'removed' | 'kept' | 'gone'; path: string; bytesFreed: number; reason?: string;
  /** With `gone`: the folder was not found, but Git still has its entry, so it may be on a volume that is away */
  listed?: boolean }
/**
 * What `harness_forget` answers (MCR-233). `worktree`: the session was closed with Close session and had a managed
 * worktree, checked before it was forgotten. `checkout`: the session was NOT forgotten, because it holds that managed
 * worktree and the forget was no Close session; it stays in the list as ended
 */
export type Forgotten = { worktree?: WorktreeEnd; checkout?: string } | null | void;
/**
 * The line Live shows when a closed session's worktree stayed, or was not found while Git still lists it: nobody manages it
 * after the close. Nothing when it was removed, by the close or through Git before it, which Reports records
 */
export function keptWorktreeNote(forgotten: Forgotten): string {
  const end = forgotten ? forgotten.worktree : undefined;
  if (end?.status === 'gone' && end.listed) return `The session is closed. Its worktree folder ${end.path} was not found, but Git still lists it. If it is on a disk that is away, look there for unsaved work: Agent MCR no longer manages it. Reports has a note of it.`;
  if (end?.status !== 'kept') return '';
  return `The session is closed and its worktree ${end.path} is kept: ${end.reason || 'it could not be checked'}. Reports has the same note.`;
}
/** The managed worktree an ended session was left in the list for, when a forget that was no Close session met it; else nothing */
export function heldCheckout(forgotten: Forgotten): string {
  return (forgotten ? forgotten.checkout : undefined) || '';
}
/** The line Live shows when a session that ended on its own stays listed for its worktree; `executor`: below Ended executors (`endedExecutor`) */
export function heldCheckoutNote(forgotten: Forgotten, executor = false): string {
  const path = heldCheckout(forgotten);
  return path ? `The session ended and stays ${executor ? 'under Ended executors' : 'in the list'}, because it holds the worktree ${path}. Close session (its row's menu) checks the worktree and removes it when nothing in it would be lost.` : '';
}
/** What Settings → Harnesses says of the ended sessions its forget left: they hold a checkout, which only Close session in Live checks */
export function heldCheckoutsNote(count: number): string {
  if (count <= 0) return '';
  return count > 1 ? `${count} ended sessions were not forgotten, because each holds a checkout: close them in Live. An executor may stand under Ended executors there.` : '1 ended session was not forgotten, because it holds a checkout: close it in Live. An executor may stand under Ended executors there.';
}
/** Why a session needs the person: a prompt only they may answer, or a notification. */
/** `assessment` and `report` come from the agent's own `report` tool: it needs the person, or finished a piece of work. */
export interface Attention { kind: 'permission' | 'assessment' | 'notification'; text: string; since: number; report?: 'needs_human' | 'done';
  /** Read from the terminal by the harness, not reported by the agent */
  guess?: boolean;
  /** On the session's own report: a task or a message waits behind it and cannot be typed into the terminal */
  waitingWork?: string;
  /** A notice or a task the harness typed was not taken in the wait time (MCR-292) */
  untaken?: 'notice' | 'task';
  /** The prompt is the plan dialog (MCR-318): the session's plan report is the one to answer */
  plan?: boolean;
  /** On a needs_human report that repeats an earlier one (MCR-702): when it was first asked. `since` stays the stamp a click names */
  first?: number;
  /** How often it was asked again */
  repeats?: number;
  answerFrom?: AnswerFrom }
/** Who has the answer to a needs_human report, a fixed word of its sender's. Absent: the person themselves */
export type AnswerFrom = 'someone_else';
/**
 * `mode_now::ModeSeen`: the agent's word, which nothing checks. `mode` is one of the service's fixed names.
 * `unrestricted`: null when the service doesn't know the mode, which is not a no.
 * `stale`: it may be in another mode by now, and `reportedAt` is the last time that is known
 */
export interface ReportedMode { mode: string; unrestricted: boolean | null; reportedBy: 'agent'; reportedAt: number; stale: boolean }

/** What the harness service knows about a session (`harness::Tracked`). */
export interface Tracked {
  unitTitle?: string;
  unitWaiting?: boolean;
  name: string; profile: string; state: 'starting' | 'working' | 'idle' | 'waiting' | 'unknown' | 'exited';
  since: number; precise: boolean; agentSession: string | null;
  /** Another conversation is open in this terminal (MCR-179), even under a permission notice. */
  foreign?: string | null;
  /** The ids it had before a restart or a resume from Past (MCR-403): a pointer to one leads here */
  formerIds?: string[];
  /**
   * The agent profile it was launched with (MCR-126; `profiles::ProfileRef`), set by the harness at launch;
   * absent for a bare launch. `version` and `role` are absent from an older service
   */
  agentProfile?: { id: string; version?: number; role?: string; digest?: string; lowered?: boolean } | null;
  /** The launch sandbox, reviewer and reason reported by the harness. */
  effectiveMode?: string | null;
  /** The mode its agent last reported (MCR-702); null before the first report, absent from an older service */
  modeNow?: ReportedMode | null;
  /** It started in plan mode, or last reported that mode (MCR-318); absent when not */
  planning?: boolean;
  /** The agent has reported through a hook: with `precise`, the state is the hooks' word */
  hooked?: boolean; attention: Attention | null; lastMessage: string | null;
  /** When its last turn ended with `lastMessage` */
  lastMessageAt?: number;
  /** False when `name` is the title the agent gave the session, not a name someone chose */
  named?: boolean;
  /** What the agent says it is doing (its `set_status` tool) */
  status?: string;
  /** The part it plays, in its own words or the supervisor's */
  role?: string;
  /** The person has an unsent line in its input box: notices and tasks wait (MCR-85) */
  draft?: boolean;
  /** When `draft` last changed, by the service's clock: names one hold to `clearDraft` */
  typed?: number;
  /** That line is the harness's own text, typed but not sent: a prompt opened or a key came
   * (MCR-339, MCR-170). `unsure`: nobody knows whether it was typed or sent (D20) */
  unsent?: { what: string; at: number; unsure?: boolean };
  /** The session it works for (id): that one gives it tasks and reads its results */
  supervisor?: string | null;
  /** The session that started it with `executor_create` (id), kept when that one is gone; null for a session the person started, also one connected to a supervisor later */
  createdBy?: string | null;
  /** The worktree the harness made for it and still holds (MCR-204, MCR-233); absent when it has none */
  worktree?: { path: string; repo?: string; checkout?: { Branch?: { branch: string }; Scratch?: { commit: string } } };
  liveTree?: LiveTree;
  /** What it works on, as whoever assigned its work named it, at its creation or with a task (MCR-427) */
  refs?: string[];
  /** Independent declarations by this session. Sign-in checks belong to the service. */
  selfLinks?: { key: string }[];
}
/** A subagent a Claude session started, as its files show it (activity, not verified liveness). */
export interface Subagent { id: string; description: string; agentType: string; model: string; started: number; lastActivity: number; finished?: boolean }
/** A command the agent started in a shell and that is still running (from the process table). */
export interface RunningShell {
  pid: number; command: string; started: number;
  /** Processor seconds used by the shell and everything under it */
  cpu?: number;
  /** Suspended (Ctrl-Z, a debugger) */
  stopped?: boolean;
  /** Since when its processor time has not moved, as the service saw it */
  quietSince?: number;
}
/** One OSC 7501 record a program keeps in its terminal (`program::Record`): exactly its last report with that id. */
export interface ProgramRecord {
  /** Absent for the root record */
  id?: string;
  state: 'idle' | 'working' | 'done' | 'blocked' | 'error';
  kind?: 'permission' | 'question' | 'auth'; progress?: number; app?: string; title?: string; msg?: string; at: number;
}
/** What the program in a terminal said of itself (`program::Program`, MCR-115). Untrusted: any output can print it. */
export interface ProgramStatus {
  /** Least recently updated first */
  records?: ProgramRecord[];
  /** The last OSC 133 mark: A a prompt starts, B input, C a command runs, D it finished */
  prompt?: { mark: 'A' | 'B' | 'C' | 'D'; exit?: number; at: number };
  /** The last OSC 9;4 progress */
  progress?: { state: 'normal' | 'error' | 'indeterminate' | 'paused'; value?: number; at: number };
}
/** A terminal the runner hosts (`runner::Info`), with the service's view of it. */
/** Recorded by the members, never inferred from their report text. */
export interface LiveRound {
  round: number; validator: string; head: string | null;
  verdict: 'approve' | 'request-changes' | 'reject'; counts: [number, number, number];
}
export interface LiveUnit {
  repository: string | null; issue: string; local: boolean; pr: number | null;
  phase: string; reviewing: string | null; max: number | null; rounds: LiveRound[];
}
export interface Hosted {
  unit?: LiveUnit;
  id: string; pid: number | null; argv: string[]; cwd: string; started: number;
  cols: number; rows: number; title: string; lastOutput?: number;
  exit: HostedExit | null; meta: Record<string, string>;
  /** What the program said of itself in its output (absent from a runner older than MCR-115) */
  program?: ProgramStatus;
  /** From the service: the session ended and its folder is no longer on disk (MCR-107) */
  cwdGone?: boolean;
  /** From the service: an agent session that ended at once because its program was not found (MCR-281) */
  missingAgent?: string;
  harness?: Tracked; openTasks?: number;
  /**
   * From the service: the operator can let this Claude session pass automatic approval review to its Codex
   * executors (`open`), or it has that (`held`); absent where it is refused (MCR-548)
   */
  reviewGrant?: 'open' | 'held';
  /** Messages from other sessions it hasn't read yet */
  unread?: number;
  /** Live sessions it exchanged messages with in the last day (ids) */
  peers?: string[];
  /** Shell commands of the agent that are running now, oldest first */
  shells?: RunningShell[];
  /** Git's file watchers the agent keeps for its checkouts: helpers, never among `shells`; absent when there are none */
  fileWatchers?: number;
  /** Subagents active in the last hour, newest first */
  subagents?: Subagent[];
  /** What it registered that it waits for outside itself, oldest first */
  waits?: SessionWait[];
  /** From the service: an idle executor whose supervisor read its last hand-in a while ago (MCR-702). A hint: never a need, and it hides no other mark */
  canBeEnded?: boolean;
  /** From the service: what its watchdog found and is still so, in fixed words (MCR-726) */
  flags?: string[];
  /** From the service: a handed-off unit member that would close by itself, but for a shell below it (MCR-660). Never which command */
  keptByShell?: boolean;
  /** From the service: the permission prompts it waited at (MCR-702); absent without any, and from an older service */
  prompts?: SessionPrompts;
}
/** What a prompt asked for, as far as the service knows for sure; `tool` is also everything it can't tell apart */
export type PromptKind = 'trust' | 'plan' | 'tool' | 'sandbox' | 'held';
/** A session's prompts, from the service's ledger: those that ended, by kind, and those that stand now. Never what was asked */
export interface SessionPrompts {
  ended: Partial<Record<PromptKind, { count: number; ms: number }>>;
  open: { kind: PromptKind; tool?: string | null; start: number }[];
}

/** How long an ended session stays in Live without an open report. */
export const ENDED_ROW_GRACE_MS = 0;

/**
 * An executor an agent started, that ended without a failure and is kept only for its managed worktree (MCR-600): Live lists it
 * under Ended executors, not in its folder. One that failed, has an open report or was started by the person keeps its row
 */
export function endedExecutor(h: Hosted): boolean {
  return hostedState(h) === 'exited' && !!h.harness?.createdBy && !!h.harness.worktree && !h.harness.attention?.report;
}

/** An ended session that holds a managed worktree stays too (MCR-233): only Close session on its row checks the checkout and forgets it. An `endedExecutor` has that row under Ended executors */
export function showHostedRow(h: Hosted, now: number, graceMs = ENDED_ROW_GRACE_MS): boolean {
  return !h.exit || !!h.harness?.attention?.report || (!!h.harness?.worktree && !endedExecutor(h)) || (graceMs > 0 && now - h.exit.at < graceMs);
}

/** Something outside a session that it waits for (its `wait_register` tool). */
export interface SessionWait {
  id: string; kind: 'pipeline' | 'integration' | 'human' | 'peer' | 'timer' | 'other'; on: string; ref: string;
  since: number; expectBy: number; overdue: boolean;
  /** Who was told that it runs late */
  escalated: 'supervisor' | 'operator' | null;
}
/** An earlier session of an agent whose conversations the harness reads, that can continue in the harness. */
export interface Resumable {
  /** No folder answer yet. Never treat this as evidence of a plain folder. */
  folderPending?: boolean;
  /** A completed lookup could not establish the checkout. */
  folderUnknown?: boolean;
  liveTree?: LiveTree;
  /** The agent's id (`agents[]`) */
  agent: string;
  id: string;
  cwd: string;
  modified: number;
  title?: string;
  role?: string;
  tags?: string[];
  /** From the service: its folder is no longer on disk (MCR-107) */
  gone?: boolean;
}
/** An agent profile the app may start a session from (MCR-126): the service loads and checks it again */
export interface AgentProfileChoice {
  id: string; version: number; role: string; adapter: string; summary: string; model?: string | null; effort?: string | null; mode?: string | null;
  /** The role's label from roles.yaml (MCR-400); empty or absent: the id is shown */
  label?: string;
  /** Its launch pre-approves pushing and merging pull requests (a delivering profile on Claude Code); absent from an older build */
  deliversWithoutAsking?: boolean;
}

/**
 * What to do about a harness service of an earlier build (MCR-406 review r19). The app restarts one of its
 * own once when it opens; Background processes says why it did not (another copy of the app, a failed
 * restart). No button there restarts the service alone, and the runner's restart would end sessions
 */
export const LEGACY_SERVICE_HINT = 'Settings → Harnesses → Background processes says why it was not updated; quitting Agent MCR and opening it again tries once more.';

/** What the tooltip says of a profile that pushes and merges without the operator's prompt (MCR-251, owner's decision 17755) */
export const DELIVERS_WITHOUT_ASKING = 'Pushes branches and merges pull requests without asking.';

/** A profile's name in a start menu: its label from roles.yaml, else its id */
export function agentProfileLabel(p: AgentProfileChoice): string {
  return p.label?.trim() || p.id;
}

/**
 * The profile a session was launched with, as its pin holds it (`harness_launch_profile`, MCR-495): the
 * text launched, checked against the digest the harness recorded at launch. Null: launched without one
 */
export interface PinnedProfile { id: string; version: number; label?: string; adapter: string; model?: string | null; effort?: string | null }

/** What the Profile pane shows of the profile a session was launched with (MCR-495) */
export interface LaunchProfile {
  /** The pinned profile's label, else the saved profile id; a bare launch: its agent's name */
  name: string;
  /** The saved profile id (`role@variant`), or the agent's for a bare launch */
  id: string;
  /** The agent it runs: the pin's adapter, else the session's own */
  agent: string;
  /** The model and effort it was launched with; empty when the pin does not set them or is not read */
  model: string; effort: string;
  /** No pin of the launch could be read: the profile changed or went since, and only the saved id is known */
  unknown: boolean;
  /** The text launched was lowered to its creator's (L6) */
  lowered: boolean;
}

/**
 * The profile a session was launched with, read before its first reply. The harness records the saved id and
 * the digest of the text launched (`agentProfile`); its label, model and effort come only from that pin
 * (`pinned`: undefined while it is read, an Error when it cannot be). roles.yaml now is never asked: an edited
 * role keeps its id and version 1, so it could say what the session does not run (review P1)
 */
export function launchProfile(h: Hosted, pinned: PinnedProfile | null | Error | undefined): LaunchProfile {
  const agent = h.harness?.profile || h.meta.profile || '';
  const saved = h.harness?.agentProfile;
  if (!saved?.id) return { name: agentInfo(agent)?.label ?? agent, id: agent, agent, model: '', effort: '', unknown: false, lowered: false };
  const pin = pinned && !(pinned instanceof Error) && pinned.id === saved.id ? pinned : undefined;
  return {
    name: pin?.label?.trim() || saved.id,
    id: saved.id,
    agent: pin?.adapter || agent,
    model: pin?.model || '',
    effort: pin?.effort || '',
    unknown: pinned instanceof Error || (!!pinned && !pin),
    lowered: !!saved.lowered,
  };
}

/** The tooltip of a profile in a start menu: what it is, how it runs, and whether it delivers without asking */
export function agentProfileTitle(p: AgentProfileChoice): string {
  const how = [p.model && `model ${p.model}`, p.effort && `effort ${p.effort}`, p.mode && `mode ${p.mode}`].filter(Boolean).join(', ');
  // The menu shows the label, so the id goes here (MCR-400)
  const inner = [p.id, how].filter(Boolean).join('; ');
  const what = p.summary ? `${p.summary} (${inner})` : inner;
  return p.deliversWithoutAsking ? `${what}. ${DELIVERS_WITHOUT_ASKING}` : what;
}

/** What is known to ask the person in a new session, by fixed codes, before it starts (MCR-703) */
export interface StartAsks { willAsk: string[]; mayAsk: string[] }

const START_ASKS: [keyof StartAsks, string, string][] = [
  ['willAsk', 'no_root', 'None of your auto-mode roots covers this folder, so the session will ask you about steps a root lets it take by itself.'],
  ['mayAsk', 'operator_reviews', 'Codex may send its approval requests to you. Some sessions always do; for others it shows only once they have started.'],
  ['mayAsk', 'sandbox_plain', 'Codex may start without Unix sockets and the build caches, and then ask you about them.'],
];

/** The answer in plain words. Nothing for an answer that is missing or empty: neither says that nothing will ask */
export const startAsksText = (asks: StartAsks | null | undefined): string[] =>
  START_ASKS.filter(([list, code]) => asks?.[list]?.includes(code)).map(([, , text]) => text);

export interface HarnessStatus {
  runner: { protocol: number; pid: number; version: string; exe: string }; profiles: Profile[]; home: string;
  /** Every agent and terminal program (MCR-406); absent from an older build */
  agents?: AgentInfo[];
  /** Agent profiles for the start menu; absent from an older build */
  agentProfiles?: AgentProfileChoice[];
  /** Each agent's channel, for its badge only: every installed agent is offered (features.rs) */
  agentChannels?: Record<string, 'stable' | 'beta' | 'alpha'>;
  /** The agent of the roles file's supervisor role (MCR-406); null when it has no usable one */
  supervisorAgent?: string | null;
  /** An older service that outlived the update: `profiles` and `supervisorAgent` are its own switches (MCR-406) */
  legacyService?: boolean;
  /** Run once in a terminal to give an outside agent the supervisor tools */
  supervisorCommand?: string;
  /** The operator lets agents outside the harness use the supervisor tools */
  outsideSupervisors?: boolean;
  /** New Codex sessions are started with the harness's hooks (the person trusts them once in Codex) */
  codexHooks?: boolean;
  /** A Codex hook has reported under this program's path: Codex runs them, so the person trusted them. Remembered after the sessions are gone */
  codexHooksReporting?: boolean;
  /** The service answers a program's OSC 7501 feature query (MCR-115; off by default) */
  programQuery?: boolean;
  /** Seconds a typed notice or task waits for the session's own sign that it took it (MCR-292); absent or null from an older service */
  turnWaitSeconds?: number | null;
  /** Seconds a session may work with no sign of it before the watchdog says so (MCR-726); absent or null from an older service */
  silentSeconds?: number | null;
  /** What the service could not read of its state file at its last start, until the person has seen it */
  storeNotice?: StoreNotice | null;
}

/** The service's word about a state file it could not read whole (MCR-99). Part names and ids only, never stored text. */
export interface StoreNotice {
  at: number; kind: 'unread' | 'partial';
  /** Where the file is kept as it was found; empty when it could not be kept */
  kept: string; lost: string[]; why: string;
  /** The file could not be kept aside, so the service saves nothing in this run */
  frozen: boolean;
}

/** What the Live view says for a notice: what happened, then where the file is. */
export function storeNoticeLines(n: StoreNotice): { what: string; kept: string } {
  const what = n.kind === 'unread'
    ? `The harness service could not read its state file${n.why ? ` (${n.why})` : ''} and started with an empty store: relations, messages, tasks, reports and notes from before are not loaded.`
    : `The harness service left out what it could not read of its state file: ${n.lost.join('; ')}. The rest is loaded.`;
  const kept = n.frozen
    ? 'The file is left as it is and the service saves nothing until it is restarted, and types no tasks and no message notices: make the file readable and its folder writable first.'
    : `The file as it was found is kept at ${n.kept}. To use it again, stop the background processes, put it back as harness-state.json (repaired, or with a build that reads it) and start them again: what was stored since is then replaced.`;
  return { what, kept };
}

/** One of the app's two background processes, as found without starting it. */
export interface BackgroundUnit {
  name: 'runner' | 'harness service'; label: string; plist: string | null; installed: boolean;
  running: boolean; pid: number | null; since: string | null; version: string | null; exe: string | null;
  /** Running another build than this app (MCR-251 S3): another version or another program file */
  differs?: boolean;
  /** A runner this app cannot use: its protocol is too old */
  tooOld?: boolean;
}
/** What the app's automatic restart of the harness service did in this app process (MCR-251 S3) */
export type ServiceUpdate =
  | { kind: 'updated'; from: string; to: string; at: number }
  | { kind: 'unchanged'; version: string; at: number }
  | { kind: 'failed'; from: string; error: string; at: number }
  | { kind: 'other_copy'; exe: string | null; version: string | null };
/** `consent`: the person allowed the background processes, stopped them, or was never asked. */
export interface Background {
  consent: 'allowed' | 'stopped' | 'new'; units: BackgroundUnit[]; sessions: number;
  app?: { version: string; build: string | null };
  serviceUpdate?: ServiceUpdate | null;
}

export interface AntigravityPluginStatus {
  state: 'absent' | 'current' | 'stale' | 'foreign';
  installCommand: string;
  uninstallCommand: string;
  installedPath: string;
  stagedPath: string;
}

/** One agent as the welcome card's check found it (MCR-251 S2, `agent_check.rs`) */
export interface AgentFound {
  id: string;
  /** The program on the login shell's PATH a session would run */
  path: string | null;
  /** A zsh function of that name, which a session's `exec` runs first */
  function: boolean;
  /** Only the version number its `--version` printed */
  version: string | null;
  /** Not on the login shell's PATH, but installed in a known place: the line that adds its folder (MCR-281) */
  elsewhere?: { path: string; line: string } | null;
}
/** One install command of the fixed table in Rust (`agent_install.rs`), named by its id (MCR-281) */
export interface InstallOffer {
  id: string;
  agent: string;
  /** Shown in full, and copied; Install for me runs exactly this */
  line: string;
  needs: 'brew' | 'npm' | 'curl' | null;
  /** Install for me may run it; otherwise it is to copy only */
  runs: boolean;
  note: string;
  docs: string;
  /** What it needs is on the login shell's PATH */
  ready: boolean;
}
/** Which agents a session could start here, from the login shell as a session runs it; reads no project folder */
export interface AgentCheck {
  checked: 'done' | 'timeout' | 'no_answer' | 'not_here';
  /** The login shell's name, and whether it is POSIX (if not, agents start through zsh) */
  shell: string;
  posix: boolean;
  agents: AgentFound[];
  /** The shell profile an `elsewhere` line goes in (`~/.zshrc`); empty on Windows */
  profile?: string;
  /** This system's install commands, in the table's order */
  installs?: InstallOffer[];
  /** PATH has an entry read from the working folder: a check for no folder cannot say what a folder lacks (MCR-406) */
  byFolder?: boolean;
  /** The order of the question this answers, strictly increasing in the app; the highest wins, whenever it arrives (review r23) */
  order?: number;
  /** Global Antigravity `agent-mcr` plugin state and install/uninstall commands */
  antigravityPlugin?: AntigravityPluginStatus;
}

/** Whether `next` is an answer to a question asked no earlier than `held`'s, so it may replace it (MCR-406 review r23) */
export function laterAnswer(next: AgentCheck, held: AgentCheck | null): boolean {
  return !held || (next.order ?? 0) >= (held.order ?? 0);
}
/** The backend's answer while the background processes are not allowed (`runner::NOT_ALLOWED`). */
export const notAllowed = (e: unknown) => String(e instanceof Error ? e.message : e).includes('Background processes are not allowed');

/** What an agent told the person with its `report` tool. */
/** An executor in a status report, as the service knew it when the report was made. */
export interface ExecutorLine { session: string; name: string; state: string; needsOperator: boolean; waits: string[] }
export interface Report {
  id: string; session: string; name: string; cwd: string; text: string; created: number;
  /** `status` notifies nobody and marks nothing; the board holds the latest one of each session */
  /** `plan`: the plan a session asked the person to approve, recorded by the harness from the agent's hook; the board holds each session's latest */
  kind: 'needs_human' | 'done' | 'status' | 'plan';
  /** A plan: when the agent said it went through, which is the person's approval in the terminal */
  approved?: number;
  /** A plan: its session stands at the plan dialog with this plan, as the board said with the row */
  asked?: boolean;
  /** The session it worked for when it reported (id) */
  supervisor?: string;
  /** On a status report of a supervising session */
  executors?: ExecutorLine[];
  /** A question or a done report: when it stopped waiting for the person, and how (MCR-724) */
  closed?: { at: number; outcome: string };
}
/** A note on the bulletin board, read by sessions until it expires. */
export interface Note {
  id: string; from: { id: string; name: string }; folder: string; scope: 'folder' | 'all'; text: string;
  posted: number; expires: number; untilItsSessionEnds: boolean; readBy: number;
}
export interface Board { reports: Report[]; notes: Note[] }

/**
 * The cockpit (MCR-94, MCR-95): what sessions published for the person, joined by the
 * service with what it knows itself. Everything a session wrote is text to show, never to run:
 * `say`, `where.command` and `where.url` are strings, and a click must check them again.
 */
export type TrackState = 'moving' | 'waiting_human' | 'blocked' | 'parked' | 'done';
export type ItemState = 'doing' | 'review' | 'ready' | 'waiting' | 'done';
export interface CockpitWaitsOn {
  kind: 'human' | 'session' | 'ci' | 'timer' | 'external';
  /** With kind `session`: its id */
  who?: string; what?: string; since?: number;
  /** Set when the service took it from a wait the owner registered, not from published text */
  derived?: 'wait'; wait?: string; ref?: string; overdue?: boolean;
}
export interface CockpitItem {
  id: string; title: string; ref?: string;
  /** A session id, or `human` */
  owner: string; state: ItemState; waitsOn?: CockpitWaitsOn; next?: string;
}
export interface CockpitTrack {
  id: string; title: string;
  /** Session id */
  lead: string; refs?: string[]; state: TrackState; line?: string; items?: CockpitItem[]; updated?: number;
  /** The session that published it; `supervisor` for the root Supervisor */
  by: string;
  /** From the service, never published: the operator pressed Enter in its lead's terminal at this time, after it was last published as waiting for them (MCR-103) */
  ownerTyped?: number;
}
/** `answer_prompt` and `report` come from the service only (`derived`); sessions publish the others. */
/** `question`: a need asked with `report` that has no choices (MCR-124), in its older action form */
export type CockpitActionKind = 'typed_word' | 'decision' | 'secret_step' | 'live_check' | 'external' | 'question' | 'answer_prompt' | 'report' | 'held_line' | 'human_wait';
export interface CockpitAction {
  id: string; title: string; kind: CockpitActionKind;
  track?: string; trackBy?: string; item?: string;
  where?: { session?: string; url?: string; command?: string };
  /** `typed_word`: the line for that session's input box, to be placed unsent */
  say?: string; options?: string[]; recommended?: string; why?: string; blocks?: string[];
  /** Absent on derived actions */
  risk?: 'reversible' | 'irreversible' | 'spend'; amount?: string;
  urgency?: 'now' | 'today' | 'whenever';
  source?: string[]; detail?: string; since?: number; updated?: number;
  by?: string;
  /** Built by the service: a session's prompt, its open needs_human report, the operator's unsent line there, a human wait past its time (MCR-118) */
  derived?: 'prompt' | 'report' | 'held' | 'wait';
  /** Its track was removed since */
  trackMissing?: boolean;
  /** From the service, never published: the operator pressed Enter in `where.session` at this time, after the action was last published (MCR-103) */
  ownerTyped?: number;
  /** From the service: `where.session` has ended or is gone */
  sessionEnded?: boolean;
  /** From the service: which of its texts a click would refuse (stored under an earlier rule). Shown as text, no button */
  unclickable?: ('say' | 'options' | 'url' | 'command')[];
  /** The action form of a need asked with `report` (MCR-124): a click names the need, and the service resolves it */
  need?: boolean;
  /** A need's references, in its order: a click names one by its index (MCR-457) */
  refs?: string[];
  /** From the service: how often this question was asked again. `since` is its first time (MCR-702) */
  repeats?: number;
  answerFrom?: AnswerFrom;
  /**
   * From the service, never published. `reportOpen`: it names a report in
   * `source`, and whether that report is still open. The rest is what the
   * harness knows of the session it points at, merged into it instead of a
   * derived row of its own (MCR-118)
   */
  live?: CockpitLive;
}
/** A row of the service's list of what needs the operator (`needs.rs`, MCR-724): an action, or one made for a session that no action speaks of */
export interface CockpitRow extends CockpitAction {
  /** It counts; else it is behind what happened since */
  waits: boolean;
  /** The ended session whose open report this row holds */
  endedReport?: string;
  /** The running session whose report is still open though its card is behind */
  asker?: string;
  /** Why messages or tasks wait at that session's input box too */
  work?: string;
}
/** What the harness knows of the session a published action points at (`Cockpit::read`). */
export interface CockpitLive {
  reportOpen?: boolean;
  /** At a prompt since */
  prompt?: number;
  /** The operator's unsent line there, since */
  held?: number;
  /** Its open needs_human report */
  report?: { id: string; since: number; text: string };
  /** Its human waits past their time */
  waits?: { id: string; on: string; ref?: string; since: number }[];
}
/** A link as the service's parser reads it: what the question shows and what is opened (MCR-97). */
export interface CockpitLink { href: string; host: string; path: string; query: string; known: boolean }
/** What a click in the cockpit asks for. `open` opens the link the service names for that action. */
export type CockpitAct = 'place' | 'choose' | 'ask' | 'link' | 'open' | 'copy' | 'ref_link' | 'ref_open';
/** Where a reference sits that a click names by its place (MCR-457): `option` is its index there */
export type CockpitRefOn = 'track' | 'item' | 'need';
export interface CockpitActed { placed?: string; link?: CockpitLink; opened?: string; copied?: boolean;
  /** `ref_link` (MCR-457): the agent wrote the address itself, rather than the setting building it */
  written?: boolean;
  /** `link`, `ref_link`: the question's number, which its `open` or `ref_open` sends back */
  question?: number }

/** What the service knows of a session the cockpit names. The details only where the reader may see them. */
export interface CockpitSession {
  name?: string; state?: string; ended?: boolean;
  /** No such session any more */
  gone?: boolean;
  needsOperator?: boolean; doneReport?: string | null;
  waits?: { id: string; kind: string; on: string; ref: string; since: number; overdue: boolean }[];
}
export interface Cockpit {
  schema: number;
  /** One up per accepted change: unchanged means nothing was published since */
  version: number; updated: number;
  tracks: CockpitTrack[]; actions: CockpitAction[]; sessions: Record<string, CockpitSession>;
  /** Only on the whole cockpit; none from a service before MCR-724 */
  rows?: CockpitRow[];
  /** The one offer to add an auto-mode root (MCR-703): the session that raised it, and no words of anyone's */
  rootOffer?: RootOffer | null;
  /** The drafts of a Work start that wait for the operator (MCR-822), oldest first; none from an earlier service */
  drafts?: DraftWaiting[];
}
/** `by` is what the session was called when it prepared it; `session` is its id now, null once it is gone */
export interface DraftWaiting { id: string; by: string; session: string | null; reference: string; at: number }
export interface RootOffer { session: string; at: number }

export interface AutoRoot {
  /** As the file has it: what a removal names */
  entry: string;
  /** For the page: what cannot be seen is written out */
  shown: string;
  state: 'used' | 'missing' | 'notAFolder' | 'ignored' | 'unresolved'; why: string | null;
}
export interface AutoRoots {
  canAdd: boolean; file: string; roots: AutoRoot[]; allowedMcpServers: string[]; codexAllowedDomains?: string[];
  /** The file is refused as it is: nothing is listed, and a launch refuses it too */
  error?: string;
  outside: { changed?: boolean; first?: boolean; unknown?: string };
}
/** `notNoted`: the change was written, but the service could not keep that it came from here */
export interface AutoRootsAnswer { cancelled?: boolean; added?: string; covered?: string; by?: string; notNoted?: string | null }

/** How long until a moment: "in 20 min", "in 5 h", "in 3 days". */
export function formatUntil(ms: number, now = Date.now()): string {
  const minutes = Math.round((ms - now) / 60000);
  if (minutes < 1) return 'now';
  if (minutes < 60) return `in ${minutes} min`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `in ${hours} h`;
  return `in ${Math.round(hours / 24)} days`;
}

/**
 * Reports the person has not acted on: of each session the newest question or
 * done report, unless the service says it is closed. The session's mark can be
 * about something else meanwhile and decides nothing (MCR-724). A record the
 * service made of a session's end stands in front of no question.
 */
export function openReports(reports: Report[], hosted: Hosted[]): Set<string> {
  const open = new Set<string>();
  for (const h of hosted) {
    const last = reports.filter(r => r.session === h.id && ['needs_human', 'done'].includes(r.kind) && r.closed?.outcome !== 'recorded').pop();
    if (last && !last.closed) open.add(last.id);
  }
  return open;
}

/** A report in its group: `depth` is the number of supervisors above its session inside the group. */
export interface ReportRow { report: Report; depth: number }
/**
 * The reports of one supervisor and of the sessions below it, or (`session`
 * empty) of the sessions that work for nobody and supervise nobody.
 */
export interface ReportGroup { session: string; name: string; live: boolean; rows: ReportRow[] }

/**
 * Reports by supervisor: a group per top session, with its own reports first
 * and then each executor's, and theirs, in the order of the tree. Inside a
 * session the status report comes first, then the rest, newest first. Who
 * works for whom is what the session list says now; for a session that ended
 * it is what its last report recorded. Groups with the newest report come
 * first; sessions outside any tree are one last group, newest report first.
 */
export function reportGroups(reports: Report[], hosted: Hosted[]): ReportGroup[] {
  const live = new Map(hosted.filter(h => !h.exit).map(h => [h.id, h]));
  const own = new Map<string, Report[]>();
  for (const r of reports) own.set(r.session, [...own.get(r.session) ?? [], r]);
  const above = (id: string) => live.has(id) ? live.get(id)!.harness?.supervisor || '' : [...own.get(id) ?? []].reverse().find(r => r.supervisor)?.supervisor ?? '';
  // Every session with a report, and the supervisors above them; a circle ends where it closes
  const up = new Map<string, string>();
  for (const id of own.keys()) {
    const path = new Set<string>();
    for (let at = id; at && !path.has(at) && !up.has(at); at = up.get(at)!) {
      path.add(at);
      const next = above(at);
      up.set(at, path.has(next) ? '' : next);
    }
  }
  const newest = (ids: string[]) => Math.max(0, ...ids.flatMap(id => (own.get(id) ?? []).map(r => r.created)));
  const name = (id: string) => {
    const h = hosted.find(x => x.id === id);
    return h && isSupervisor(h) ? 'Supervisor' : (own.get(id) ?? []).slice(-1)[0]?.name || (h ? hostedLabel(h) : '') || id;
  };
  const rows = (id: string, depth: number): ReportRow[] => {
    const mine = [...own.get(id) ?? []].reverse();
    const status = mine.find(r => r.kind === 'status');
    return [...status ? [status] : [], ...mine.filter(r => r !== status)].map(report => ({ report, depth }));
  };
  const below = (id: string) => [...up].filter(([, s]) => s === id).map(([child]) => child).sort((a, b) => name(a).localeCompare(name(b)) || a.localeCompare(b));
  const tree = (id: string, depth: number): ReportRow[] => [...rows(id, depth), ...below(id).flatMap(child => tree(child, depth + 1))];
  const members = (id: string): string[] => [id, ...below(id).flatMap(members)];
  const tops = [...up].filter(([, s]) => !s).map(([id]) => id);
  // A supervisor heads a group before any of its executors has reported
  const supervises = (id: string) => below(id).length > 0 || [...live.values()].some(h => h.id === id ? isSupervisor(h) : h.harness?.supervisor === id) || (own.get(id) ?? []).some(r => r.executors?.length);
  const groups = tops.filter(supervises)
    .map(id => ({ group: { session: id, name: name(id), live: live.has(id), rows: tree(id, 0) }, at: newest(members(id)) }))
    .sort((a, b) => b.at - a.at || a.group.session.localeCompare(b.group.session))
    .map(g => g.group);
  const alone = tops.filter(id => !supervises(id)).flatMap(id => own.get(id) ?? []).sort((a, b) => b.created - a.created);
  return alone.length ? [...groups, { session: '', name: '', live: false, rows: alone.map(report => ({ report, depth: 0 })) }] : groups;
}

/** The Slack connector as the harness service reports it (decision D14). No token is in it. */
export interface SlackConnection {
  team: string; url: string; botName: string; operator: string; operatorName: string; approveInSlack: boolean; connected: number;
  /** Permissions of the manifest that the bot lacks */
  missingScopes?: string[];
}
export type SlackListen = 'off' | 'mentions' | 'all';
export type SlackPosting = 'never' | 'approve' | 'thread' | 'auto';
export interface SlackChannel {
  id: string; name: string; private: boolean; member: boolean; listen: SlackListen; senders: string[];
  route: { kind: 'none' | 'session' | 'supervisor'; session: string }; posting: SlackPosting; posters: string[]; skipped: boolean;
  /** Why a message that arrives now would reach no session (its route names nobody who runs); the service's words */
  routeProblem?: string | null;
}
export type SlackPostState = 'waiting' | 'approved' | 'sending' | 'sent' | 'denied' | 'cancelled' | 'failed' | 'unknown';
export interface SlackPost {
  id: string; session: string; sessionName: string; channel: string; channelName: string; threadTs?: string | null; text: string;
  state: SlackPostState; created: number; decided: number; allowedBy: string; reason?: string | null; link?: string | null;
}
export interface SlackReceived {
  key: string; channel: string; channelName: string; user: string; userName: string; text: string; at: number;
  caughtUp: boolean; session?: string | null; held?: string | null;
  /** The text was longer than what the service keeps */
  cut?: boolean;
}
export interface SlackStatus {
  /** `unreadable`: the keyring cannot say whether the tokens are there (locked, or no keyring running) */
  connection: SlackConnection | null; enabled: boolean; link: 'off' | 'connecting' | 'connected' | 'reconnecting' | 'refused' | 'unreadable'; linkError: string; lastEvent: number;
  /** When Slack last accepted the connection, and what arrived since the service started */
  connectedAt?: number; eventsSeen?: number; actionsSeen?: number;
  /** Frames of any kind from Slack, the kind of the last one, and the last event that was not kept (type and why, never its text) */
  envelopesSeen?: number; lastEnvelope?: string; lastDropped?: string;
  /** Slack asked to wait before giving these channels' history: their names and when they are read again */
  catchUpWait?: { until: number; channels: string[] } | null;
  /** Why the service could not write its Slack state; while set it sends and delivers nothing */
  storeError?: string | null;
  channels: SlackChannel[]; users: Record<string, string>; posts: SlackPost[]; received: SlackReceived[];
  audit: { at: number; kind: string; text: string }[];
  counts: { sentWithoutApproval: number; refusedApprovals: number; deliveredFromStrangers: number; held: number; waiting: number };
}
export type SlackPolicy = Partial<{ listen: SlackListen; posting: SlackPosting; route: 'none' | 'session' | 'supervisor'; session: string; senders: string[]; posters: string[] }>;
export const SLACK_POSTING: Record<SlackPosting, string> = {
  never: 'Never', approve: 'Ask me each time', thread: 'Thread replies at once, the rest asks', auto: 'At once, without asking',
};

export const slackApi = {
  status: () => invoke<SlackStatus>('slack_status'),
  waiting: () => invoke<number>('slack_waiting'),
  /** Null when the person said no in the native dialog */
  connect: (bot: string, appToken: string, operator: string) => invoke<SlackStatus | null>('slack_connect', { bot, appToken, operator }),
  disconnect: () => invoke<SlackStatus>('slack_disconnect'),
  enable: (on: boolean) => invoke<SlackStatus>('slack_enable', { on }),
  approval: (on: boolean) => invoke<SlackStatus>('slack_approval', { on }),
  refresh: () => invoke<SlackStatus>('slack_refresh'),
  policy: (channel: string, policy: SlackPolicy) => invoke<SlackStatus>('slack_policy', { channel, policy }),
  decide: (post: string, approve: boolean, text?: string, reason?: string) => invoke<SlackStatus>('slack_decide', { post, approve, text: text ?? null, reason: reason || null }),
};

/** The memory server's connection (D16), as the service reports it. It never carries a token. */
export interface MemoryStatus {
  state: 'disconnected' | 'connecting' | 'connected' | 'signed_out';
  /** MCR-246, absent from a service of an earlier build (which has an address built in): memory is turned on */
  on?: boolean;
  /** The memory service's address the person entered, kept for the next Connect; none on a fresh install */
  address?: string | null;
  /** Where the sign-in is while connected, else the address entered, else "" */
  endpoint: string;
  issuer?: string | null;
  /** When it was connected, ms; 0 when it is not */
  since: number;
  /** The memory a call goes to when it names none */
  defaultMemory: string;
  /** The last thing that went wrong, in the service's words */
  problem?: { kind: MemoryProblemKind; text: string; at: number } | null;
  /** MCR-196, absent from a service of an earlier build. Who and where the memory service says this sign-in is, while connected */
  organisation?: string | null;
  person?: string | null;
  /** The name the client of this connection registered under, while connected ("Agent MCR" for one made before names) */
  clientName?: string | null;
  /** What the name field starts with; a service that sends none takes no name */
  suggestedName?: string;
  /** A well-formed answer of the memory service said this sign-in does not reach `defaultMemory` */
  defaultMemoryMissing?: boolean;
}

/** The kinds of `MemoryStatus.problem` (`Fail::kind` and the link's own in memory.rs); a service of a later build may send another.
 *  `keychain_question` (MCR-257): a call ran out of time while macOS asks whether Agent MCR may use its stored sign-in. */
export type MemoryProblemKind =
  | 'off' | 'not_connected' | 'signed_out' | 'no_model_key' | 'unreachable' | 'keychain_question' | 'vault_unavailable' | 'vault_unsaved'
  | 'sign_in_unusable' | 'refused' | 'sign_in' | 'not_revoked' | 'not_removed'
  | (string & {});

/** Problems that leave memory unusable while connected: the bridge's tool list fails (`noted` in memory.rs clears them at the next call that gets through).
 *  `no_model_key` is not one: the tools are listed and calls that need no model still work. Neither is `vault_unsaved`
 *  (the store reads but did not save a renewed token): calls go through, and an unlock would not help. */
const MEMORY_DOWN: Record<string, string> = {
  vault_unavailable: 'the sign-in cannot be read from the secret store',
  unreachable: 'the memory service cannot be reached',
  // Neither a reconnect nor an unlock: the question on screen is answered, and the next call clears it (MCR-257)
  keychain_question: 'macOS is asking whether Agent MCR may use its stored sign-in. Answer the question on screen; memory works again once you allow it',
  refused: 'the memory service refuses its calls',
};
/** What a session started without the memory tools does to get them: the bridge says `listChanged: false`, so a later fix is not told to it. */
const MEMORY_RESTART = 'restarted or reconnected (in Claude Code, /mcp and then reconnect mcr-memory)';

/** "Connected to …" with what the memory service says of the sign-in, as far as it says it (MCR-196). */
function connectedTo(status: MemoryStatus): string {
  const { organisation, person, endpoint } = status;
  if (organisation && person) return `Connected to ${organisation} as ${person} at ${endpoint}.`;
  if (organisation) return `Connected to ${organisation} at ${endpoint}.`;
  if (person) return `Connected to ${endpoint} as ${person}.`;
  return `Connected to ${endpoint}.`;
}

/** One line on where the memory connection stands, for Settings. `unlocked`: the person unlocked the keyring for the current problem. */
export function memoryStateLine(status: MemoryStatus, unlocked = false): string {
  if (status.state === 'connected' && status.problem?.kind === 'vault_unsaved') {
    return `${connectedTo(status)} Memory works and new and restarted sessions have the memory tools, but the secret store could not save a renewed token: the last problem says what that means until a save succeeds.`;
  }
  if (status.state === 'connected' && status.problem?.kind === 'sign_in_unusable') {
    return `Signed in to ${status.endpoint}, but the description kept with the sign-in in the secret store cannot be read or used, so the sign-in cannot be renewed. Nothing was removed. Disconnect and connect again.`;
  }
  const down = status.state === 'connected' && status.problem ? MEMORY_DOWN[status.problem.kind] : undefined;
  if (down && unlocked && status.problem?.kind === 'vault_unavailable') {
    return `Signed in to ${status.endpoint}. The keyring is unlocked: memory is used again at its next call. Sessions started while it was locked have no memory tools until they are ${MEMORY_RESTART}.`;
  }
  if (down) {
    return `Signed in to ${status.endpoint}; no new sign-in is needed. Memory cannot be used now: ${down}. Sessions started meanwhile have no memory tools until they are ${MEMORY_RESTART}.`;
  }
  switch (status.state) {
    case 'connected': return `${connectedTo(status)} New and restarted sessions have the memory tools${status.defaultMemoryMissing ? '.' : `; a call that names no memory goes to ${status.defaultMemory}.`}`;
    case 'connecting': return 'Waiting for the sign-in in your browser. It is given up after five minutes.';
    case 'signed_out': return 'The sign-in is no longer valid. Sign in again; until then sessions are told that memory is not available.';
    default: return 'Not connected. New and restarted sessions have a memory server that says so.';
  }
}

/** An example of what the address field takes, and where it says what it takes (MCR-246) */
export const MEMORY_ADDRESS_EXAMPLE = 'https://memory.example.com/mcp';

/**
 * Whether the person's entry can be the memory service's address (MCR-246): the
 * service's rule (`memory::address_ok`), told before it is asked. https, a host,
 * no user part, query or fragment, printable ASCII only (no blank, control,
 * format or other invisible character, no look-alike letter: the Connect dialog
 * shows exactly the address used).
 */
export function memoryAddressOk(address: string): boolean {
  if (address.length > 2048 || !/^[\x21-\x7e]+$/.test(address) || !address.startsWith('https://')) return false;
  const rest = address.slice('https://'.length);
  const end = rest.search(/[/?#]/);
  const host = end < 0 ? rest : rest.slice(0, end);
  return host.length > 0 && !host.includes('@') && !/[?#]/.test(rest.slice(host.length));
}

export const memoryApi = {
  /** `check`: the service first looks whether the sign-in reaches the default memory (at most once a minute) */
  status: (check = false) => invoke<MemoryStatus>('memory_status', { check }),
  /** Asks in a native dialog, then opens the browser; resolves to the status either way. `name`: the person's part of the client name;
   *  `address`: the memory service's address the person entered (none: the one entered before) */
  connect: (name?: string, address?: string) => invoke<MemoryStatus>('memory_connect', { name: name ?? null, address: address ?? null }),
  /** Asks in a native dialog unless a sign-in is only under way */
  disconnect: () => invoke<MemoryStatus>('memory_disconnect'),
  /** Turn memory on (no question) or off (a question first while signed in; the sign-in ends, the address stays) */
  switch: (on: boolean) => invoke<MemoryStatus>('memory_switch', { on }),
};

/** Where the Slack and memory tokens are kept, in the words of the app's native dialogs (`vault::STORE_NAME`). */
export function secretStoreName(platform: Platform): string {
  return platform === 'macos' ? 'the macOS Keychain' : platform === 'windows' ? 'Windows Credential Manager' : 'your desktop keyring';
}

/** Only the Linux keyring is unlocked from the app, on the person's word; the harness service never unlocks it (MCR-177). */
export const canUnlockStore = (platform: Platform): boolean => platform === 'linux';

export const vaultApi = {
  /** The keyring asks for its password in its own prompt; resolves once it is unlocked */
  unlock: () => invoke<void>('vault_unlock'),
};

export const harnessApi = {
  /** The profile a session was launched with, from its pin (MCR-495); null: launched without one. Refused when no pin is readable */
  launchProfile: (id: string) => invoke<PinnedProfile | null>('harness_launch_profile', { id }),
  status: async () => {
    const status = await invoke<HarnessStatus>('harness_status');
    setAgents(status?.agents);
    return status;
  },
  /** The programs the login shell finds: the kept answer, else one check without versions. Null: the shell did not answer */
  installedAgents: () => invoke<string[] | null>('harness_agents_installed'),
  /** Settings → Inference: the endpoints, the agents' defaults and what each agent speaks */
  inference: () => invoke<InferenceRead>('harness_inference', {}),
  /** Saves them whole (validated by the service) and reads them back */
  saveInference: (settings: InferenceSettings) => invoke<InferenceRead>('harness_inference', { settings }),
  /** The roles file and what the Roles screen needs (MCR-400) */
  roles: () => invoke<RolesRead>('roles_read'),
  /** The YAML view's text read as roles, or the error with its line */
  parseRoles: (text: string) => invoke<{ view?: RolesView; error?: string }>('roles_parse', { text }),
  /** The form's roles as the file's text */
  renderRoles: (file: RolesFile) => invoke<{ text: string; view: RolesView }>('roles_render', { file }),
  /**
   * Writes roles.yaml; refused when the text does not parse or has no Supervisor, and when the person
   * cancels the question a new Supervisor agent asks (MCR-406). The start menus read the roles again
   */
  saveRoles: async (text: string) => {
    await invoke<void>('roles_save', { text });
    window.dispatchEvent(new Event(HARNESS_PREFERENCES_CHANGED));
  },
  /** The operator takes roles.yaml as it is now: the changed-outside notice goes */
  acceptRoles: () => invoke<void>('roles_accept'),
  /** Settings → Auto mode (MCR-703). `add` names nothing: the picker and the question are the app's own */
  autoRoots: {
    list: () => invoke<AutoRoots>('auto_roots_list'),
    add: () => invoke<AutoRootsAnswer>('auto_roots_add'),
    remove: (entry: string) => invoke<AutoRootsAnswer>('auto_roots_remove', { entry }),
    /** The operator takes auto-mode.json as it is now: the changed-outside notice goes */
    accept: () => invoke<void>('auto_mode_accept'),
    /** The offer in the list of what needs the operator is not made again */
    offerSeen: () => invoke<void>('auto_mode_offer_seen'),
  },
  /** The background processes and the person's decision about them; starts nothing */
  background: () => invoke<Background>('harness_background'),
  /** Asks in a native dialog; resolves to whether they are allowed now */
  allowBackground: () => invoke<boolean>('harness_background_allow'),
  /** Ends every session and both processes after a native dialog; resolves to whether it was done */
  stopBackground: (uninstall: boolean) => invoke<boolean>('harness_background_stop', { uninstall }),
  /**
   * The runner restart, asked in a native dialog; its Claude Code and Codex sessions resume (MCR-251 S3).
   * Null when the person cancelled; else `moved`, each resumed session's old id to its new one (MCR-271)
   */
  /** Ask Homebrew whether a newer Agent MCR is out (the app asks; Homebrew makes the request) */
  updateCheck: () => invoke<UpdateCheck>('update_check'),
  /** Homebrew replaced this app's program file since the window started */
  updateReplaced: () => invoke<boolean>('update_replaced'),
  /** Start the window again on the replaced program file; sessions keep running */
  updateRestart: () => invoke<void>('update_restart'),
  restartRunner: () => invoke<{ moved: Record<string, string> } | null>('harness_runner_restart'),
  /** The welcome card's "On this Mac" line: the login shell's PATH searched for the agents, at most about 7 s */
  agentCheck: () => invoke<AgentCheck>('harness_agent_check'),
  /**
   * Whether a session of an agent program may start in `folder`: false only when the check ran there and found the
   * agent nowhere (MCR-281). The login shell runs in that folder, as the session's line will
   */
  agentReady: (agent: string, folder: string, fresh = false) => invoke<{ ready: boolean; check: AgentCheck }>('harness_agent_ready', { agent, folder: folder || null, fresh }),
  /** What is known to ask in a new session of each profile in `folder` (MCR-703); null where it isn't known. The app reads it itself and starts nothing */
  startAsks: (profiles: string[], folder: string) => invoke<Record<string, StartAsks | null> | null>('harness_start_asks', { profiles, folder }),
  /** Runs an install command of the fixed table, by its id, in a plain terminal of its own in `cwd`, the home folder (MCR-281) */
  /** Run a curated installer (`agent_install.rs`) or the Antigravity plugin installer (`antigravity-plugin`) in a plain terminal */
  install: (id: string, cwd: string, cols: number, rows: number) => invoke<Hosted>('harness_spawn', { profile: 'shell', cwd, cols, rows, resume: null, supervisor: null, install: id }),
  /** macOS's notification question, asked right after consent; returns at once */
  askNotifications: () => invoke<void>('harness_notifications_ask'),
  list: () => invoke<{ sessions: Hosted[] }>('harness_list').then(r => r.sessions),
  /** `banner`: the app's banner hold after the rows were read, and in `rowsAfter` the stamp it had before (MCR-180) */
  listSince: (stamp: string) => invoke<{ stamp: string; sessions: Hosted[] | null; earlierRevision?: number; banner?: { at: number; held: boolean; session: string | null; rowsAfter: number } }>('harness_list_since', { stamp: stamp || null }),
  /** The app's banner hold as it is now (MCR-180, utils/bannerHold.ts) */
  banner: () => invoke<{ at: number; held: boolean; session: string | null }>('harness_banner'),
  /** `supervisor`: the session the new one works for, as its executor */
  /** `plan`: start in plan mode or not, where the agent can; left out, the service decides (MCR-318) */
  /** `agent`: the agent a role's retry expects; the service refuses the start if the role now resolves to another (review r15) */
  /** `onBranch`: the session works on a branch, in a worktree the harness makes from the Git checkout `cwd` is (MCR-233) */
  spawn: (profile: string, cwd: string, cols: number, rows: number, resume?: string, supervisor?: string, plan?: boolean, agent?: string, onBranch?: OnBranch) => invoke<Hosted>('harness_spawn', { profile, cwd, cols, rows, resume, supervisor: supervisor ?? null, ...(plan === undefined ? {} : { plan }), ...(agent ? { agent } : {}), ...(onBranch ? { branch: onBranch.branch, ...(onBranch.base ? { base: onBranch.base } : {}) } : {}) }),
  /** Connect a session to a supervising one (asked in a native dialog; null when the person said no), or detach it */
  bind: (id: string, supervisor: string | null) => invoke<Hosted | null>('harness_bind', { id, supervisor }),
  /** Grant (or withdraw) automatic approval review for the Codex executors a session starts: asked in a native dialog; null when the person said no */
  reviewGrant: (id: string, grant: boolean) => invoke<object | null>('harness_review_grant', { id, grant }),
  /** The hosted supervisor session: the running one, or a new one */
  /** The person has read the notice; resolves to the notice as it is afterwards (one the service still has to say stays) */
  storeNoticeSeen: () => invoke<StoreNotice | null>('harness_store_notice_seen'),
  /** Asks in a native dialog before turning it on; resolves to the setting as it is now */
  outsideSupervisors: (on: boolean) => invoke<boolean>('harness_outside_supervisors', { on }),
  /** Asks in a native dialog before turning it on; resolves to the setting as it is afterwards */
  codexHooks: (on: boolean) => invoke<boolean>('harness_codex_hooks', { on }),
  /** Asks in a native dialog before turning it on; resolves to the setting as it is afterwards */
  programQuery: (on: boolean) => invoke<boolean>('harness_program_query', { on }),
  /** How long a typed notice or task waits to be taken before the operator is told (MCR-292); 0 for the default. Resolves to the time in force */
  turnWait: (seconds: number) => invoke<number>('harness_turn_wait', { seconds }),
  /** How long a session may work with no sign of it before the watchdog says so (MCR-726); 0 for the default. Resolves to the time in force */
  silent: (seconds: number) => invoke<number>('harness_silent', { seconds }),
  supervisor: (cols: number, rows: number) => invoke<Hosted>('harness_supervisor', { cols, rows }),
  /** End the agent and continue its conversation in a new process; the session id changes */
  /** `movedAgent`: it started fresh on another agent (a bare Supervisor of an earlier build into its role); absent from an older service */
  restart: (id: string) => invoke<Hosted & { replaced: string; resumed: boolean; movedAgent?: boolean }>('harness_restart', { id }),
  resumable: () => invoke<{ sessions: Resumable[] }>('harness_resumable').then(r => r.sessions),
  /** What sessions reported to the person, and the live notes of the bulletin board */
  board: () => invoke<Board>('harness_board'),
  /** The Work pane (MCR-426): one work-graph project of the service's own memory (`mcr-agents`), read only */
  /** `signIn`: the one the project was chosen under; under another the service asks nothing and answers `changed` */
  work: (project: string, signIn?: string) => invoke<WorkProject | WorkAway | WorkChanged>('harness_work', { project, signIn: signIn ?? null }),
  /** The sign-in a project chosen now is bound to before it is kept or read; asks memory nothing */
  workSignIn: () => invoke<{ state: 'ok'; memory: string; signIn: string } | WorkAway>('harness_work_sign_in'),
  workMemory: (project: string, signIn: string, scope: string) => invoke<WorkMemory | WorkAway | WorkChanged>('harness_work_memory', { project, signIn, scope }),
  /** One item of it, when its row is opened (`work_show`) */
  /** `signIn`: the one the row was read under; memory is asked under that one only */
  workItem: (project: string, id: string, signIn: string) => invoke<WorkItem | WorkAway | WorkChanged>('harness_work_item', { project, id, signIn }),
  /**
   * The cockpit: published tracks and actions with the service's own facts; `CockpitPanel` shows it over the Supervisor's terminal.
   * `session`: its board, that session's part and those of the sessions below it, as the session itself reads it
   */
  cockpit: (session?: string) => invoke<Cockpit>('harness_cockpit', { session: session ?? null }),
  /**
   * A click in the cockpit (MCR-97). Ids only: the part, the action, the stamp
   * the panel showed, and for `choose` the option's place in the list. No text,
   * session, link or command is ever sent from the page; the service takes them from its store.
   */
  cockpitAct: (by: string, id: string, updated: number, act: CockpitAct, option?: number, on?: CockpitRefOn, question?: number) => invoke<CockpitActed>('harness_cockpit_act', { by, id, updated, act, option: option ?? null, on: on ?? null, question: question ?? null }),
  /** Copy as task (MCR-125 v0): the instruction and the excerpt as one task text on the clipboard. Starts and stores nothing */
  copyAsTask: (source: string, instruction: string, excerpt: string) => invoke<void>('harness_copy_as_task', { source, instruction, excerpt }),
  /**
   * Ask about a selection in a session of its own (MCR-125 S1). With `fork`, a copy of the
   * source's conversation, which the service takes from its own record; else a fresh
   * session of `profile` in the source's folder. `supervise` lists it under the source, quiet
   */
  askInSession: (a: { source: string; instruction: string; excerpt: string; fork: boolean; profile: string | null; supervise: boolean; plan: boolean; cols?: number; rows?: number }) =>
    invoke<Hosted>('harness_ask_in_session', { source: a.source, instruction: a.instruction, excerpt: a.excerpt, fork: a.fork, profile: a.profile, cwd: null, supervise: a.supervise, plan: a.plan, cols: a.cols ?? 120, rows: a.rows ?? 32 }),
  /** The operator's copy of a terminal selection, through the platform's clipboard tool */
  copyText: (text: string) => invoke<void>('harness_copy_text', { text }),
  /** A note from the person; without a folder it is for every session */
  postNote: (text: string, hours: number, folder?: string) => invoke<void>('harness_note_post', { text, hours, folder: folder || null }),
  removeNote: (note: string) => invoke<void>('harness_note_remove', { note }),
  /** The person looked at a session's notification */
  ack: (id: string, since?: number) => invoke<void>('harness_ack', { id, since }),
  signal: (id: string, signal: 'INT' | 'TERM' | 'HUP' | 'KILL') => invoke<void>('harness_signal', { id, signal }),
  /**
   * Forgets an ended session. `close` is Live's Close session and nothing else (MCR-233): only then is a managed
   * worktree checked, and removed or kept (`worktree` in the answer). Without it a session that holds one is not
   * forgotten: the answer names its `checkout`
   */
  forget: (id: string, close?: boolean) => invoke<Forgotten>('harness_forget', close ? { id, close: true } : { id }),
  resize: (id: string, cols: number, rows: number) => invoke<void>('terminal_resize', { id, cols, rows }),
  /**
   * A view of a session's output. `start` comes first, with the offset of the
   * first byte in all the session's output (null: the runner does not say);
   * with `since` the runner starts there when it still holds it, and `replay`,
   * how many of the bytes are replay before live output (null: the runner
   * does not say, MCR-155). Then raw bytes; an empty buffer means the stream ended.
   */
  attach: (id: string, since: number | null, on: { start: (from: number | null, replay?: number | null) => void; data: (bytes: Uint8Array) => void }) => {
    const output = new Channel<ArrayBuffer>();
    output.onmessage = data => { const from = frameStart(data); if (from !== undefined) on.start(from, frameReplay(data)); else on.data(unframe(data)); };
    return invoke<number>('terminal_attach', { id, since, output });
  },
  input: (view: number, data: string) => invoke<void>('terminal_input', { view, data }),
  clearDraft: (id: string, since: number) => invoke<void>('harness_clear_draft', { id, since }),
  detach: (view: number) => invoke<void>('terminal_detach', { view }),
  saveImage: (id: string, bytes: ArrayBuffer) => invoke<string>('terminal_save_image', bytes, { headers: { session: id } }),
  /** The app process's own counts (MCR-155, `app_counters.rs`); numbers only, read from atomics */
  appCounters: () => invoke<AppCounters>('app_counters'),
};

/** The app process's counters (`app_counters.rs`). `index` is null until the sessions index counts its scans (MCR-332). */
export type AppCounters = {
  liveList: { full: number; unchanged: number; fullBytes: number };
  attach: { fresh: number; since: number; fellBack: number; replayBytes: number; replayUnknown: number };
  index: Record<string, number> | null;
};

/**
 * The bytes of one frame of terminal output (`frame` in harness_commands.rs):
 * a little-endian u32 length, the bytes, zeros up to 1024. Frames are never
 * shorter, so Tauri fetches them as bytes instead of sending them as source
 * text the web view compiles (MCR-139). Length 0 is the end of the stream.
 * The first frame of a view says where its bytes start: the length u32::MAX,
 * then that offset (u64; u64::MAX when the runner does not say), then how
 * many bytes are replay (u64; u64::MAX when the runner does not say, MCR-155).
 */
export function frameStart(data: ArrayBuffer): number | null | undefined {
  if (data.byteLength < 12) return undefined;
  const view = new DataView(data);
  if (view.getUint32(0, true) !== 0xffffffff) return undefined;
  const from = view.getBigUint64(4, true);
  return from > BigInt(Number.MAX_SAFE_INTEGER) ? null : Number(from);
}

/** The replay bytes a start frame announces (see `frameStart`); null when the runner does not say. */
export function frameReplay(data: ArrayBuffer): number | null {
  if (data.byteLength < 20) return null;
  const replay = new DataView(data).getBigUint64(12, true);
  return replay > BigInt(Number.MAX_SAFE_INTEGER) ? null : Number(replay);
}

/** The bytes of a data frame (see `frameStart` for the first frame of a view). */
export function unframe(data: ArrayBuffer): Uint8Array {
  if (data.byteLength < 4) return new Uint8Array(0);
  const length = new DataView(data).getUint32(0, true);
  return new Uint8Array(data, 4, Math.min(length, data.byteLength - 4));
}

/** Escape a path the way Terminal does when a file is dropped on it. */
export function shellQuote(path: string): string {
  return path.replace(/([^A-Za-z0-9_\-.,:/@+=%^~])/g, '\\$1');
}

const HARNESS_NAME = /^(claude code|claude|codex|qwen code|qwen|antigravity|antigravity cli|agy|pi|opencode|shell|terminal|root)$/i;

/** The name in a terminal title: without the agent's status glyph, Codex's folder suffix and what Qwen Code puts before the folder (`title_name` in Rust). */
function titleName(h: Hosted): string {
  const text = h.title.replace(/^[^\p{L}\p{N}]+/u, '').split(' | ')[0].trim().replace(/^Qwen - /, '').trim();
  const folder = basename(h.cwd);
  return !text || text === folder || HARNESS_NAME.test(text) ? '' : text;
}

export const isSupervisor = (h: Hosted) => h.meta.role === 'supervisor';

export function hostedLabel(h: Hosted, titles: Record<string, string> = {}): string {
  const name = h.harness?.name?.trim() ?? '';
  const named = h.harness?.named ? name : '';
  const meaningfulName = HARNESS_NAME.test(name) || /^[0-9a-f-]{8,}$/i.test(name) ? '' : name;
  return named || h.meta.name || meaningfulName || h.harness?.role?.trim() || titles[h.harness?.agentSession ?? ''] || titleName(h) || h.meta.label || h.argv[h.argv.length - 1]?.replace(/^exec /, '') || h.id;
}

/** Display name shown in the Live sidebar (and command panel) for a hosted session. */
export function liveSessionLabel(h: Hosted, titles: Record<string, string> = {}): string {
  return isSupervisor(h) ? 'Supervisor' : hostedLabel(h, titles);
}

export type HostedState = 'running' | 'starting' | 'working' | 'idle' | 'waiting' | 'exited' | 'failed';

/**
 * Ended by a hangup, which on macOS and Linux is how Close session, a supervisor's end and a restart end a session: no failure.
 * Windows has no hangup: a session ended there leaves with code 1, as a failure does, and is not told apart here. The runner
 * names the signal ("Hangup: 1" on macOS, "Hangup" on Linux), or the program caught it and left with 128 + 1, as Claude Code does
 */
export const hungUp = (exit: HostedExit) => exit.signal ? /^(SIG)?HUP\b|^Hangup\b/i.test(exit.signal) : exit.code === 129;

/** `running` means alive with nothing more known (a shell, or an agent that hasn't reported yet). */
export function hostedState(h: Hosted): HostedState {
  if (h.exit) return (h.exit.code === 0 && !h.exit.signal) || hungUp(h.exit) ? 'exited' : 'failed';
  const state = h.harness?.state;
  return state === 'starting' || state === 'working' || state === 'idle' || state === 'waiting' ? state : 'running';
}

export const STATE_LABEL: Record<HostedState, string> = {
  running: 'running', starting: 'starting', working: 'working', idle: 'idle', waiting: 'waiting for you', exited: 'exited', failed: 'failed',
};

/** A session changed this recently may still be open in another terminal. */
export const maybeOpenElsewhere = (r: Resumable, now: number) => now - r.modified < 5 * 60_000;

/** The image in a paste event, if the clipboard holds one and no text. */
export function pastedImage(data: DataTransfer | null): File | null {
  if (!data) return null;
  const items = Array.from(data.items || []);
  if (items.some(i => i.kind === 'string' && i.type === 'text/plain')) return null;
  const image = items.find(i => i.kind === 'file' && i.type.startsWith('image/'));
  return image?.getAsFile() ?? null;
}

/** A subagent that wrote to its transcript this recently counts as active. */
export const subagentActive = (a: Subagent, now: number) => now - a.lastActivity < 90_000;


/**
 * The session pointers in a line of terminal text: `mcr:` and a session id,
 * for the ids `known` says are sessions. `start` and `end` are indexes into
 * `text` (`end` is past the last character). A bare id is not a pointer: only
 * the `mcr:` form is, so other hex strings stay plain text.
 */
export function sessionLinks(text: string, known: (id: string) => boolean): { start: number; end: number; id: string }[] {
  const found: { start: number; end: number; id: string }[] = [];
  for (const m of text.matchAll(/(?<![\w:-])mcr:([0-9a-f]{12})(?![0-9a-f])/g)) {
    if (known(m[1])) found.push({ start: m.index, end: m.index + m[0].length, id: m[1] });
  }
  return found;
}

/**
 * The `mcr:` pointers to sessions no running session answers to (MCR-403):
 * they have ended. Drawn as ended, and a click offers Past.
 */
export function endedLinks(text: string, known: (id: string) => boolean): { start: number; end: number; id: string }[] {
  const found: { start: number; end: number; id: string }[] = [];
  for (const m of text.matchAll(/(?<![\w:-])mcr:([0-9a-f]{12})(?![0-9a-f])/g)) {
    if (!known(m[1])) found.push({ start: m.index, end: m.index + m[0].length, id: m[1] });
  }
  return found;
}

/**
 * Which running session an id names (MCR-403): its own id, or one it had
 * before a restart or a resume from Past. Each former id leads to the
 * running session that holds it; none when no running session does.
 */
export function sessionResolver(hosted: Pick<Hosted, 'id' | 'exit' | 'harness'>[]): Map<string, string> {
  const live = hosted.filter(h => !h.exit);
  const resolve = new Map<string, string>();
  for (const h of live) for (const former of h.harness?.formerIds ?? []) resolve.set(former, h.id);
  // A running session's own id is its own, whatever another holds as former
  for (const h of live) resolve.set(h.id, h.id);
  return resolve;
}

/** The open needs a terminal may link to (MCR-219). */
export interface NeedLinks {
  /** Whether the cockpit has this need open now: `part` is its publisher's part key (`supervisor` for the root Supervisor) */
  open: (part: string, id: string) => boolean;
  /** The part of the session whose terminal this is: its bare need ids are links there, and nowhere else */
  own?: string;
}

// Beside a need id stands no letter, digit, `-`, `_` or `/`, nor a `:` before
// it. A `:` after it ends the word only when what follows is a space or the
// end of the line ("- mcr205-design: accepting it"); `mcr:<id>` and `a:b` stay plain
const NEED_ID = '[a-z0-9][a-z0-9_-]{0,39}';
const NEED_AFTER = '(?![\\p{L}\\p{N}_/-]|:[^\\s])';
const NEED_FORM = new RegExp(`(?<![\\p{L}\\p{N}_:/-])need:(${NEED_ID})/(${NEED_ID})${NEED_AFTER}`, 'gu');
const BARE_NEED = new RegExp(`(?<![\\p{L}\\p{N}_:/-])${NEED_ID}${NEED_AFTER}`, 'gu');

/**
 * The need pointers in a line of terminal text (MCR-219), for open needs only:
 * `need:<part>/<id>` in any terminal, and a bare `<id>` of the terminal's own
 * session (`own`) when it stands alone and holds a `-` or a digit, so that a
 * need called `merge` does not make the word a link in prose. `id` is
 * `<part>/<id>`.
 */
export function needLinks(text: string, needs: NeedLinks): { start: number; end: number; id: string }[] {
  const found: { start: number; end: number; id: string }[] = [];
  for (const m of text.matchAll(NEED_FORM)) {
    if (needs.open(m[1], m[2])) found.push({ start: m.index, end: m.index + m[0].length, id: `${m[1]}/${m[2]}` });
  }
  const own = needs.own;
  if (own) for (const m of text.matchAll(BARE_NEED)) {
    if (/[-0-9]/.test(m[0]) && needs.open(own, m[0])) found.push({ start: m.index, end: m.index + m[0].length, id: `${own}/${m[0]}` });
  }
  return found.sort((a, b) => a.start - b.start);
}

/** What a pointer names: a running session (`mcr:<id>`), one that ended, or an open need (`<part>/<id>`). */
export type PointerKind = 'session' | 'ended' | 'need';
/** The pointers in a line of text, in order: where each stands and what it names. */
export type PointerMatcher = (text: string) => { start: number; end: number; id: string; kind: PointerKind }[];

/** Session pointers for the ids `isSession` knows, the others as ended (MCR-403), and need pointers for the open `needs` (MCR-219). */
export function pointerMatcher(isSession?: (id: string) => boolean, needs?: NeedLinks): PointerMatcher {
  return text => [
    ...(isSession ? sessionLinks(text, isSession).map(l => ({ ...l, kind: 'session' as const })) : []),
    ...(isSession ? endedLinks(text, isSession).map(l => ({ ...l, kind: 'ended' as const })) : []),
    ...(needs ? needLinks(text, needs).map(l => ({ ...l, kind: 'need' as const })) : []),
  ].sort((a, b) => a.start - b.start);
}

/** One terminal cell as xterm has it: its characters, and how many columns it takes (0: the second half of a wide character). */
export interface TerminalCell { chars: string; width: number }

/** Where a pointer stands on screen: per row of the line it is on, the first column and how many columns it covers. */
export interface PointerSpan {
  id: string; kind: PointerKind; text: string;
  /** Rows counted from the line's first row; columns from 0 */
  cells: { row: number; x: number; width: number }[];
}

/**
 * The pointers in one line of terminal output, which may run over several
 * rows when the terminal wrapped it (MCR-106: a pointer cut by the wrap is
 * still one pointer). `rows` are the line's rows in order, each as its
 * cells. An empty cell counts as a space. `match` finds the pointers in the
 * line's text (`pointerMatcher`).
 */
export function pointerSpans(rows: TerminalCell[][], match: PointerMatcher): PointerSpan[] {
  return textSpans(rows, match).map(({ id, kind, text, cells }) => ({ id, kind, text, cells }));
}

/**
 * Where the stretches `find` names in a line's text stand on screen. `rows`
 * are the line's rows in order, each as its cells; a stretch cut by the wrap
 * has cells on both rows. An empty cell counts as a space.
 */
export function textSpans<T extends { start: number; end: number }>(rows: TerminalCell[][], find: (text: string) => T[]): (T & Pick<PointerSpan, 'text' | 'cells'>)[] {
  let text = '';
  // Where each character of `text` stands
  const at: { row: number; x: number; width: number }[] = [];
  rows.forEach((cells, row) => cells.forEach((cell, x) => {
    if (cell.width === 0) return;
    const chars = cell.chars || ' ';
    for (let i = 0; i < chars.length; i++) at.push({ row, x, width: cell.width });
    text += chars;
  }));
  return find(text).map(link => {
    const cells: PointerSpan['cells'] = [];
    for (const c of at.slice(link.start, link.end)) {
      const last = cells[cells.length - 1];
      if (last && last.row === c.row) {
        if (c.x >= last.x + last.width) last.width = c.x + c.width - last.x;
      } else cells.push({ row: c.row, x: c.x, width: c.width });
    }
    return { ...link, text: text.slice(link.start, link.end), cells };
  });
}

/** The drag type of a session row; its text/plain data is the session's reference. */
export const SESSION_DRAG_TYPE = 'application/x-mcr-session';

/**
 * A pointer to a session, to paste or drop into another one: `mcr:<id>` is
 * what the mcr tools take as `to` (hosted agents are told so, `PEER_NOTE`);
 * the name after it is for the reader. The name can be set by an agent (a
 * terminal title, a name the supervisor chose) and the pointer may be dropped
 * into a shell: it goes in single quotes, without anything a shell would
 * expand or that would end the quotes or the line.
 */
export function sessionReference(h: Hosted, titles: Record<string, string> = {}): string {
  const name = hostedLabel(h, titles).replace(/[\u0000-\u001f\u007f-\u009f'"`$\\]/g, '').trim();
  return `mcr:${h.id} '${name}'`;
}

/**
 * Whether a session can be ended and started again on its conversation.
 * Restart is for an agent, and for the Supervisor whatever it runs on: a bare
 * Supervisor of an earlier build (on Pi, say) restarts as its role (MCR-406).
 * Not under an older service that outlived the update (`legacyService`): its
 * restart refuses what is not an agent (review r2)
 */
export const canRestart = (h: Hosted, legacyService = false) => {
  if (h.exit) return false;
  const agent = agentInfo(h.harness?.profile || h.meta.profile || '');
  // A Supervisor: this build restarts it as its role; an older service restarts it bare on its own agent,
  // so there only on one this build seats, never a new bare Codex or Pi Supervisor (review r6, 2)
  if (h.meta.role === 'supervisor') return !legacyService || !!agent?.canSupervise;
  return !!agent?.isAgent;
};

/** How long something has been running, short: 40s, 12m, 3h 5m. */
export function runningFor(started: number, now: number): string {
  // A missing start time says nothing, not "NaNh NaNm"
  if (!Number.isFinite(now - started)) return '';
  const seconds = Math.max(0, Math.round((now - started) / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? `${minutes}m` : `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

/** The first thing a message says, as one plain line: no Markdown marks, at most `max` characters. */
export function gist(message: string, max = 220): string {
  const line = message.split('\n').map(l => l.trim()).find(l => l && !/^(```|---|\|[-\s|:]+\|?$)/.test(l)) ?? '';
  const plain = line.replace(/^(#{1,6}|[-*+]|\d+[.)]|>)\s+/, '').replace(/\[([^\]]+)\]\([^)]*\)/g, '$1').replace(/(\*\*|__|`)/g, '').trim();
  return plain.length > max ? `${plain.slice(0, max - 1).trimEnd()}…` : plain;
}

/**
 * What a live session is doing, or where its last turn stopped, for its row.
 * `lead` says since when; `text` is the agent's own status while it works,
 * and when its turn has ended, how its last message begins (its status when
 * it left no message). A turn that ends says "Stopped", not "Done": the agent
 * may only be waiting, and its task go on. `full` is the whole of both, for a tooltip.
 */
export function sessionSummary(h: Hosted, now: number): { lead: string; text: string; full: string } | null {
  const t = h.harness;
  if (h.exit || !t) return null;
  const status = t.status?.trim() ?? '';
  const last = t.lastMessage?.trim() ?? '';
  const full = [status && `Status: ${status}`, last && `Last message:\n${last}`].filter(Boolean).join('\n\n');
  if (t.state === 'working') return { lead: `Working ${runningFor(t.since, now)}`, text: status, full };
  if (t.state === 'idle' || t.state === 'waiting') {
    const ended = t.lastMessageAt || t.since;
    const text = gist(last) || status;
    if (!text) return null;
    return { lead: last ? `Stopped ${runningFor(ended, now)} ago` : `Idle ${runningFor(ended, now)}`, text, full };
  }
  return status ? { lead: '', text: status, full } : null;
}

/** What a row's state mark says: `done` is an idle session that left a message (shown "Stopped": its task may go on), `idle` one that left none. */
export type StateMarkKind = 'working' | 'done' | 'idle' | 'waiting' | 'starting' | 'running' | 'exited' | 'failed';

/**
 * The state of a session as the one mark of its row: the kind, which draws
 * working and done apart, and the words with since when. The same times as
 * `sessionSummary`'s lead, which the row no longer repeats.
 */
export function stateMark(h: Hosted, now: number): { kind: StateMarkKind; label: string } {
  const state = hostedState(h);
  const t = h.harness;
  if (state === 'working' && t) return { kind: 'working', label: `Working ${runningFor(t.since, now)}` };
  if (state === 'idle' && t) {
    return t.lastMessage?.trim()
      ? { kind: 'done', label: `Stopped ${runningFor(t.lastMessageAt || t.since, now)} ago` }
      : { kind: 'idle', label: `Idle ${runningFor(t.since, now)}` };
  }
  if (state === 'waiting') return { kind: 'waiting', label: 'Waiting for you' };
  return { kind: state, label: state[0].toUpperCase() + state.slice(1) };
}

/** A shell whose processor time has not moved for this long is shown as quiet. */
export const SHELL_QUIET_MS = 120_000;

/**
 * Alive, quiet or suspended. Quiet means no processor use: the command may be
 * waiting (the network, a lock, a sleep) or stuck; the two look the same.
 */
export function shellHealth(sh: RunningShell, now: number): 'active' | 'quiet' | 'stopped' {
  if (sh.stopped) return 'stopped';
  return sh.quietSince !== undefined && now - sh.quietSince >= SHELL_QUIET_MS ? 'quiet' : 'active';
}

/** "14 file watchers" */
export const fileWatchersText = (count: number) => `${count} file watcher${count === 1 ? '' : 's'}`;
export const FILE_WATCHERS_TITLE = 'Git watches the agent\'s checkouts for changed files. The agent starts these helpers itself; they are not work it left running.';

/** A folder as a section of the Live list: what runs in it, and what ran in it before. */
/** A session's place among supervisors and executors, inside one folder's list. */
export interface RelationRow {
  session: Hosted;
  /** Levels of supervisor above it that are shown in the same folder */
  depth: number;
  /** Live sessions that work for it, in any folder */
  executors: number;
  /** Its supervisor, when that one is listed in another folder */
  elsewhere?: Hosted;
}

/**
 * The sessions of one folder in tree order: each supervisor followed by its
 * executors, and theirs. A session whose supervisor sits in another folder
 * stays at the top level here and names it. `all` is every hosted session.
 */
export function relationRows(inFolder: Hosted[], all: Hosted[]): RelationRow[] {
  const here = new Set(inFolder.map(h => h.id));
  const above = (h: Hosted) => h.harness?.supervisor || '';
  const count = (id: string) => all.filter(h => !h.exit && above(h) === id).length;
  const out: RelationRow[] = [];
  const seen = new Set<string>();
  const add = (h: Hosted, depth: number) => {
    if (seen.has(h.id)) return;
    seen.add(h.id);
    const up = above(h);
    out.push({ session: h, depth, executors: count(h.id), elsewhere: up && !here.has(up) ? all.find(x => x.id === up) : undefined });
    inFolder.filter(c => above(c) === h.id).forEach(c => add(c, depth + 1));
  };
  inFolder.filter(h => !here.has(above(h))).forEach(h => add(h, 0));
  // Never lose a row to a relation that makes no sense
  inFolder.forEach(h => add(h, 0));
  return out;
}

/**
 * The sessions offered as supervisor for `session`, in the order of the
 * chooser: those in its own folder first, then the others; each group by the
 * title shown, A to Z without regard to case, then by folder, then by id.
 */
export function supervisorChoices(session: Hosted, candidates: Hosted[]): { here: Hosted[]; elsewhere: Hosted[] } {
  const title = (h: Hosted) => hostedLabel(h).toLowerCase();
  const order = (a: Hosted, b: Hosted) => title(a).localeCompare(title(b)) || a.cwd.localeCompare(b.cwd) || a.id.localeCompare(b.id);
  const sorted = [...candidates].sort(order);
  return { here: sorted.filter(h => h.cwd === session.cwd), elsewhere: sorted.filter(h => h.cwd !== session.cwd) };
}

/** The sessions below one: its executors and theirs (ids). */
export function executorsBelow(id: string, all: Hosted[]): Set<string> {
  const below = new Set<string>();
  const walk = (up: string) => all.filter(h => h.harness?.supervisor === up && !below.has(h.id)).forEach(h => { below.add(h.id); walk(h.id); });
  walk(id);
  return below;
}

export interface DirSection { path: string; sessions: Hosted[]; earlier: Resumable[]; pinned: boolean; latest: number }

/** A path with one separator, none at the end but the root's. */
const normPath = (x: string) => x.replace(/\\/g, '/').replace(/(?<=[^/:])\/+$/, '');

/**
 * The rest of `path` below `folder` with `/` between its parts, or '' when it
 * is not inside it (the same folder is not inside). Told by whole folder
 * names: `/a/teob-ai` is not inside `/a/teob`.
 */
export function pathBelow(path: string, folder: string): string {
  const p = normPath(path), f = normPath(folder);
  const base = f.endsWith('/') ? f : `${f}/`;
  return f && p !== f && p.startsWith(base) ? p.slice(base.length).replace(/^\/+/, '') : '';
}

interface LiveTree { path: string; repo: string; branch?: string | null }

export function sessionTree(h: Hosted): LiveTree | undefined {
  const tree = h.harness?.worktree;
  return h.harness?.liveTree ?? (tree?.repo ? { path: tree.path, repo: tree.repo, branch: tree.checkout?.Branch?.branch } : undefined);
}

export function subfolderTag(sectionPath: string, cwd: string, tree?: LiveTree): { tag: string; path: string } | null {
  if (tree) return { tag: tree.branch || 'scratch', path: tree.path };
  const rest = pathBelow(cwd, sectionPath);
  if (!rest) return null;
  const parts = rest.split('/').filter(Boolean);
  return { tag: parts[parts.length - 1] ?? rest, path: cwd };
}

/** Pins win, then the supervisor of a nested executor, then the main checkout (MCR-133, MCR-837). */
export function sectionFolders(sessions: Hosted[], pinned: string[] = []): Map<string, string> {
  const byId = new Map(sessions.map(h => [h.id, h]));
  const out = new Map<string, string>();
  // In its supervisor's folder or below it: it goes where its supervisor is listed
  const within = (path: string, folder: string) => normPath(path) === normPath(folder) || !!pathBelow(path, folder);
  const home = (h: Hosted, seen: Set<string>): string => {
    const known = out.get(h.id);
    if (known !== undefined) return known;
    const up = byId.get(h.harness?.supervisor || '');
    // A circle of relations keeps every session in its own folder
    const tree = sessionTree(h);
    const pin = pinned.find(path => path === h.cwd || path === tree?.path);
    const folder = pin ?? (up && !isSupervisor(up) && !seen.has(up.id) && within(h.cwd, up.cwd)
      ? home(up, new Set(seen).add(h.id)) : tree?.repo ?? h.cwd);
    out.set(h.id, folder);
    return folder;
  };
  sessions.forEach(h => home(h, new Set([h.id])));
  return out;
}

/**
 * The Live list by folder, in an order that does not move while work goes on:
 * folders with at least one running session first, then the rest, each group
 * sorted by path. A session that starts waiting changes its row, not its place.
 */
export function directorySections(sessions: Hosted[], resumable: Resumable[], pinned: string[], folders = sectionFolders(sessions, pinned)): DirSection[] {
  const by = new Map<string, DirSection>();
  const at = (path: string) => {
    let section = by.get(path);
    if (!section) { section = { path, sessions: [], earlier: [], pinned: pinned.includes(path), latest: 0 }; by.set(path, section); }
    return section;
  };
  pinned.forEach(at);
  for (const h of sessions) { const d = at(folders.get(h.id) ?? h.cwd); d.sessions.push(h); d.latest = Math.max(d.latest, h.started); }
  // Only a section that something else lists takes in the history of the folders below it, the nearest first:
  // a folder with nothing but history never gathers another's
  const listed = [...by.keys()].sort((a, b) => b.length - a.length);
  // A checkout named by history keeps its own conversations even when
  // a parent folder is listed. Never depend on which conversation came first.
  const repos = new Set(resumable.map(r => r.liveTree?.repo));
  const into = (cwd: string) => repos.has(cwd) || listed.includes(cwd) ? cwd : listed.find(path => pathBelow(cwd, path)) ?? cwd;
  for (const r of resumable) {
    const tree = r.liveTree;
    const pin = pinned.find(path => path === r.cwd || path === tree?.path);
    if (r.folderPending && !tree && !pin) continue;
    const d = at(pin ?? tree?.repo ?? (r.folderUnknown ? r.cwd : into(r.cwd)));
    d.earlier.push(r);
    d.latest = Math.max(d.latest, r.modified);
  }
  const active = (d: DirSection) => d.sessions.some(h => !h.exit);
  return [...by.values()].map(d => ({ ...d, earlier: [...d.earlier].sort((a, b) => b.modified - a.modified) }))
    .sort((a, b) => Number(active(b)) - Number(active(a)) || a.path.localeCompare(b.path, undefined, { sensitivity: 'base' }));
}

/** What the person chose to see of the Live list (MCR-107). Kept in the app's settings, not in the harness. */
export interface LiveListPrefs {
  expandedRuns?: string[];
  /** Folders the person hid, by exact path */
  hiddenFolders: string[];
  /** Folders the automatic rule would leave out and the person showed again */
  shownFolders: string[];
  /** Earlier (past) sessions the person hid, by conversation id */
  hiddenSessions: string[];
  /** Leave out folders that are gone and agents' temporary folders */
  hideNoise: boolean;
  /** The person said "Not now" to the memory card; a read that shows memory connected resets it (MCR-196) */
  memoryCardDismissed: boolean;
  /**
   * The welcome card (MCR-251 S2): absent while this build never showed it, `shown` from its first
   * showing, `done` for good once a first session started or the install answered the background
   * question before this build (`nextWelcome` in Welcome.tsx)
   */
  welcome?: 'shown' | 'done';
  /**
   * This window showed the welcome card while features were not chosen: a new install, which is never
   * written down as an earlier one (features.ts), even when its own Stable could not be kept
   */
  newInstall?: true;
  /** A Supervisor was started from this window once: the tile's line about its folder's trust question goes */
  supervisorStarted: boolean;
  /**
   * The row offering earlier sessions (MCR-251 S4): absent while it may still be offered, `granted` once this
   * window saw the Sessions grant on (it is never offered again, also after a revoke), `dismissed` after Not now
   */
  earlierOffer?: 'granted' | 'dismissed';
  /** Tile colours by running session (`hosted:<id>`) and by each conversation it held: visual only, per window (`tileColours.ts`) */
  colours: Record<string, TileColour>;
}
export const DEFAULT_LIVE_LIST: LiveListPrefs = { hiddenFolders: [], shownFolders: [], hiddenSessions: [], hideNoise: true, memoryCardDismissed: false, supervisorStarted: false, colours: {} };

/**
 * An agent's temporary folder: under the system's temp folder (scratchpads,
 * test homes made there) or a `.claude/live-check` test home. Told from the
 * path alone, on macOS, Linux and Windows.
 */
export function temporaryFolder(path: string): boolean {
  const p = path.replace(/\\/g, '/').toLowerCase();
  if (/(^|\/)\.claude\/live-check(\/|$)/.test(p)) return true;
  return ['/tmp/', '/private/tmp/', '/var/tmp/', '/var/folders/', '/private/var/folders/'].some(root => `${p}/`.startsWith(root))
    || /^[a-z]:\/users\/[^/]+\/appdata\/local\/temp(\/|$)/.test(p)
    || /^[a-z]:\/windows\/temp(\/|$)/.test(p);
}

/** Why a folder is in the hidden entry. */
export type HiddenReason = 'hidden' | 'gone' | 'temporary' | 'sessions hidden';
export const HIDDEN_REASON: Record<HiddenReason, string> = { hidden: 'hidden by you', gone: 'folder gone', temporary: 'temporary', 'sessions hidden': 'its sessions hidden' };

/** A folder as the list shows it: its earlier sessions without the hidden ones, and how many those are. */
export interface ShownSection extends DirSection { hiddenEarlier: number }

/**
 * Which folders the Live list shows and which go into "Hidden folders", with
 * the reason. A folder with a running session, an open report or an ended session that holds a managed worktree
 * (MCR-233: its row is where Close session is, which Settings points to) always shows.
 * Hiding changes what is shown only: no session ends and no transcript is touched.
 */
export function folderVisibility(sections: DirSection[], prefs: LiveListPrefs): { shown: ShownSection[]; hidden: { section: ShownSection; reason: HiddenReason }[] } {
  const hiddenSessions = new Set(prefs.hiddenSessions);
  const shown: ShownSection[] = [];
  const hidden: { section: ShownSection; reason: HiddenReason }[] = [];
  for (const d of sections) {
    const earlier = d.earlier.filter(r => !hiddenSessions.has(r.id));
    const section: ShownSection = { ...d, earlier, hiddenEarlier: d.earlier.length - earlier.length };
    const reason = ((): HiddenReason | null => {
      if (d.sessions.some(h => !h.exit || h.harness?.attention?.report || h.harness?.worktree)) return null;
      if (prefs.hiddenFolders.includes(d.path)) return 'hidden';
      // Added by the person, or shown again by them: the automatic rule is theirs to overrule
      if (prefs.hideNoise && !d.pinned && !prefs.shownFolders.includes(d.path)) {
        // Only what lies in the folder itself: a gone worktree listed here (MCR-133) says nothing of this folder
        if (d.sessions.some(h => h.cwdGone && h.cwd === d.path) || d.earlier.some(r => r.gone && r.cwd === d.path)) return 'gone';
        if (temporaryFolder(d.path)) return 'temporary';
      }
      if (!d.pinned && !d.sessions.length && !earlier.length && section.hiddenEarlier) return 'sessions hidden';
      return null;
    })();
    if (reason) hidden.push({ section, reason }); else shown.push(section);
  }
  hidden.sort((a, b) => b.section.latest - a.section.latest);
  return { shown, hidden };
}

/** A path for a section heading: the last two folders, since the start is the same everywhere. */
export function shortPath(path: string): string {
  const parts = path.split(/[\\/]/);
  const separator = path.includes('\\') ? '\\' : '/';
  return parts.length > 3 ? `…${separator}${parts.slice(-2).join(separator)}` : path;
}

/** Why a session's messages or tasks are not typed into it yet: the person has
 * a line there that is not sent, and the harness keeps out of it (MCR-85).
 * The harness's own unsent text (MCR-339) is said whether something waits or not. */
export function heldNote(h: Hosted): string {
  if (h.harness?.unsent?.unsure && !h.exit) return 'held: text was being typed here, and nobody knows whether it was sent; look at the input box';
  if (h.harness?.unsent && !h.exit) return 'held: text was typed here but not sent, a prompt opened or a key was pressed here; look at the input box';
  return h.harness?.draft && !h.exit && (h.unread || h.openTasks) ? 'held: you have an unsent line here' : '';
}

/** How long a person's line stands before its hold is offered for clearing: `HELD_SHOW_MS` in harness.rs */
const HELD_SHOW_MS = 30_000;

/** The hold a person may clear after a look at the input box, as the `since` that
 * `clearDraft` takes; undefined when there is none. The cockpit's condition
 * (`cockpit_facts`): the harness's own unsent text in any session and at once, a
 * person's line only in an agent other than the Supervisor, once it has stood a while. */
export function clearableHold(h: Hosted, now = Date.now()): number | undefined {
  const t = h.harness;
  if (h.exit || !t?.draft || !t.typed) return undefined;
  if (t.unsent) return t.typed;
  return agentInfo(t.profile)?.isAgent && !isSupervisor(h) && now - t.typed >= HELD_SHOW_MS ? t.typed : undefined;
}

/** A program's word about itself, as the Live row shows it (MCR-115). */
export interface ProgramHint {
  /** Who says it: "program" with the program's own `app` name, which is its claim (a forged `app=Supervisor` must read as a program's word), or "shell" for an OSC 133 mark */
  lead: string;
  text: string;
  /** The tooltip: where it comes from, that it is unchecked, every record */
  full: string;
  /** 0 to 100 while a percent was reported */
  progress?: number;
  /** The hooks say otherwise; theirs is the state the row shows */
  disagrees: boolean;
}

const PROGRAM_SOURCE = 'Reported by the program in this terminal (OSC 7501, 133 or 9;4). Not checked: any output can print this, a file shown in the terminal too. It never answers a prompt and never changes the session\'s state.';

const recordWords = (r: ProgramRecord) => {
  const state = r.state === 'blocked' ? `blocked${r.kind ? ` (${r.kind})` : ''}` : r.state;
  return [`${state}${r.progress !== undefined ? ` ${r.progress}%` : ''}`, r.title, r.msg].filter(Boolean).join(' · ');
};

/**
 * What the program in a running session said of itself, ranked below what
 * the harness knows: the root record, else the record updated last; else
 * OSC 9;4 progress; else the last OSC 133 mark. The row's state dot and
 * state stay the hooks'; when they disagree the hint says so. Null when the
 * program said nothing or the session ended.
 */
export function programHint(h: Hosted): ProgramHint | null {
  const p = h.program;
  if (!p || h.exit) return null;
  const records = p.records ?? [];
  const fromHooks = !!(h.harness?.precise && h.harness?.hooked);
  const hooks = fromHooks ? `The agent's hooks say ${STATE_LABEL[hostedState(h)].toLowerCase()}, and the hooks rank first.` : '';
  const main = records.find(r => !r.id) ?? records[records.length - 1];
  if (main) {
    const more = records.length - 1;
    const lines = records.slice().reverse().map(r => `${r.id || '(root)'}: ${recordWords(r)} · ${formatAgo(r.at)}`);
    const disagrees = fromHooks && disagreement(main.state, hostedState(h));
    return {
      lead: ['program', main.app || records.find(r => r.app)?.app].filter(Boolean).join(' '),
      text: `${recordWords(main)}${more > 0 ? ` · +${more} more` : ''}`,
      full: [PROGRAM_SOURCE, hooks, ...lines].filter(Boolean).join('\n'),
      progress: main.state === 'working' || main.state === 'blocked' ? main.progress : undefined,
      disagrees,
    };
  }
  if (p.progress) {
    const g = p.progress;
    const text = g.state === 'indeterminate' ? 'busy' : `${g.state === 'normal' ? 'progress' : g.state}${g.value !== undefined ? ` ${g.value}%` : ''}`;
    return { lead: 'program', text, full: [PROGRAM_SOURCE, hooks, `OSC 9;4 · ${formatAgo(g.at)}`].filter(Boolean).join('\n'), progress: g.state === 'indeterminate' ? undefined : g.value, disagrees: false };
  }
  if (p.prompt) {
    const m = p.prompt;
    const text = m.mark === 'C' ? 'a command runs' : m.mark === 'D' ? `command finished${m.exit !== undefined ? ` with ${m.exit}` : ''}` : 'at a prompt';
    return { lead: 'shell', text, full: [PROGRAM_SOURCE, hooks, `OSC 133 ${m.mark} · ${formatAgo(m.at)}`].filter(Boolean).join('\n'), disagrees: false };
  }
  return null;
}

/** A program's state that contradicts the hooks' (asks while they say it works, works while they say it waits). */
function disagreement(program: ProgramRecord['state'], hooks: string): boolean {
  if (program === 'blocked') return hooks !== 'waiting';
  if (program === 'working') return hooks === 'idle' || hooks === 'waiting';
  if (program === 'idle') return hooks === 'working' || hooks === 'waiting';
  return false;
}

const formatAgo = (at: number) => {
  const s = Math.max(0, Math.round((Date.now() - at) / 1000));
  return s < 60 ? `${s}s ago` : s < 3600 ? `${Math.floor(s / 60)}m ago` : `${Math.floor(s / 3600)}h ago`;
};
