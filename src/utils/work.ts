// The Work pane's data (MCR-426): a work-graph project of teob memory as the
// service reads it (`work.rs`), and how the pane groups it. Everything here
// came from memory: text to show, never a command, a link or a click, except a
// `jira:KEY` label whose key passes `jiraKey`: `jiraUrl` makes its one link.

/** An item as a row shows it: never its body (the service leaves it out) */
export interface WorkRow {
  id: string;
  title?: string;
  kind?: string;
  status?: string;
  /** `parked` keeps an open item out of ready */
  disposition?: string;
  priority?: number | null;
  labels: string[];
  source?: string;
  outcome?: string;
  superseded_by?: string;
  /** ms since 1970 */
  created?: number | null;
  closed?: number | null;
}

/** A live claim on an item */
export interface WorkClaim { holder?: string | null; since?: number | null; until?: number | null }

/** Why an open item is not ready (`work_blocked`) */
export interface WorkWhy {
  id: string;
  parked: boolean;
  waitingFor: string[];
  claim: WorkClaim | null;
  gates: { id?: string | null; type?: string | null; deadline?: number | null }[];
  failed: string[];
}

/** A memory that cannot be asked is a state, not an error */
export type WorkAway = { state: 'off' | 'not_connected' | 'signed_out'; memory: string; project: string };
/** A row opened under another sign-in than its rows were read with: the rows are dropped and read again */
export type WorkChanged = { state: 'changed'; memory: string; project: string };

export interface WorkProject {
  state: 'ok';
  memory: string;
  project: string;
  /** When the service read it; it keeps an answer 30 s */
  readAt: number;
  items: WorkRow[];
  blocked: WorkWhy[];
  matched: number;
  omitted: number;
  /** Closed items older than seven days, not sent */
  closedEarlier: number;
  /** The sign-in it was read under, with the run of the service: rows opened under another are closed */
  signIn?: string;
  /** This app's sessions behind the items, by item id (MCR-427): recorded under this same sign-in by the service */
  bound?: Record<string, WorkBound>;
}

/** A hosted session, by id and the name the app shows */
export interface WorkSession { session: string; name: string }

/**
 * What the service knows of an item from this app's sessions (MCR-427): the
 * session whose claim memory shows (`holder`, only while that claim is the
 * one it saw made), the last work call a session made on it, and the sessions
 * whose refs name it. Recorded under the sign-in of the answer it came with.
 */
export interface WorkBound {
  holder?: WorkSession;
  last?: WorkSession & { verb: string; at: number };
  named?: WorkSession[];
}

/** A session as a row names it: its name, else its id */
const sessionName = (s: WorkSession) => s.name || s.session;

/** What the pane says of an item's sessions, as text; empty when there is nothing */
export function boundText(b: WorkBound | undefined, ago: (at: number) => string): string {
  if (!b) return '';
  const parts: string[] = [];
  if (b.holder) parts.push(`session ${sessionName(b.holder)}`);
  if (b.last && !(b.holder && b.last.session === b.holder.session && b.last.verb === 'claim')) {
    parts.push(`last ${b.last.verb} by ${sessionName(b.last)} ${ago(b.last.at)}`);
  }
  const named = (b.named ?? []).filter(n => n.session !== b.holder?.session);
  if (named.length) parts.push(`named by ${named.map(sessionName).join(', ')}`);
  return parts.join(' · ');
}

export interface WorkItem {
  state: 'ok';
  /** The row shows the rest; the close reason stays with memory */
  item: { id: string; body?: string | null };
  /** The sign-in it was read under, with the run of the service: shown only under the project's own */
  signIn?: string;
  claim: WorkClaim | null;
  waitingFor: string[];
  links: { from?: string | null; kind?: string | null; to?: string | null }[];
  comments: { at?: number | null; by?: string | null; text?: string | null }[];
  commentsEarlier: number;
}

export type WorkGroupKey = 'ready' | 'inWork' | 'held' | 'parked' | 'closed';
export const WORK_GROUPS: { key: WorkGroupKey; title: string }[] = [
  { key: 'ready', title: 'Ready' },
  { key: 'inWork', title: 'In work' },
  { key: 'held', title: 'Held' },
  { key: 'parked', title: 'Parked' },
  { key: 'closed', title: 'Closed in the last 7 days' },
];

export interface WorkLine { row: WorkRow; why?: WorkWhy }

/**
 * The project's items in the pane's groups, each in memory's order (most
 * urgent first): an open item is ready unless `work_blocked` names it; a named
 * one is in work when claimed, else parked when parked, else held by what it
 * waits for. Closed items newest first.
 */
export function workGroups(project: WorkProject): Record<WorkGroupKey, WorkLine[]> {
  const why = new Map(project.blocked.map(b => [b.id, b]));
  const groups: Record<WorkGroupKey, WorkLine[]> = { ready: [], inWork: [], held: [], parked: [], closed: [] };
  for (const row of project.items) {
    if (row.status === 'closed') { groups.closed.push({ row }); continue; }
    if (row.status !== 'open') continue;
    const b = why.get(row.id);
    if (!b) groups.ready.push({ row });
    else if (b.claim?.holder) groups.inWork.push({ row, why: b });
    else if (b.parked || row.disposition === 'parked') groups.parked.push({ row, why: b });
    else groups.held.push({ row, why: b });
  }
  groups.closed.sort((a, b) => (b.row.closed ?? 0) - (a.row.closed ?? 0));
  return groups;
}

/** What a held item waits for, in words */
export function waitsFor(why: WorkWhy): string {
  const parts = [
    ...why.waitingFor.length ? [`waits for ${why.waitingFor.join(', ')}`] : [],
    ...why.gates.map(g => `gate ${g.id ?? '?'}${g.type ? ` (${g.type.toLowerCase()})` : ''}`),
    ...why.failed.map(f => `failed gate ${f}`),
  ];
  return parts.join(' · ') || 'not ready';
}

/**
 * Only a key of this shape becomes a link: an upper-case project key of 2 to
 * 10 letters and digits, a dash, and a number of 1 to 7 digits. Nothing else
 * of a label goes into the link.
 */
export const JIRA_KEY = /^[A-Z][A-Z0-9]{1,9}-[0-9]{1,7}$/;
/** The fixed Jira site; a link is this and a key that passes `JIRA_KEY`, never anything memory wrote */
export const JIRA_BROWSE = 'https://teob.atlassian.net/browse/';

/** The Jira key of a row's first `jira:KEY` label that is a key, if any */
export function jiraKey(labels: readonly string[]): string | undefined {
  for (const label of labels) {
    const key = label.startsWith('jira:') ? label.slice(5) : '';
    if (JIRA_KEY.test(key)) return key;
  }
  return undefined;
}

/** The first `jira:` label, whatever it holds: shown as text when it is no key */
export const jiraLabel = (labels: readonly string[]) => labels.find(l => l.startsWith('jira:'));

/** The one link a row may have: the fixed Jira site and its strict key, else none */
export function jiraUrl(labels: readonly string[]): string | undefined {
  const key = jiraKey(labels);
  return key ? JIRA_BROWSE + key : undefined;
}

/**
 * The project the pane shows and the sign-in it was chosen under (`signIn` of
 * the service's answers: the run of the service and its sign-in number), kept
 * for this viewer. The project is read under that sign-in only: at any other,
 * the service answers `changed` and asks memory nothing, and the pane drops
 * the choice (`project: null`) until a project is chosen again. A choice is
 * bound to its sign-in before it is kept (WorkPane.tsx). With nothing kept,
 * the project is `main`, bound at its first look.
 */
export interface WorkChoice { project: string | null; signIn?: string }
const CHOICE_KEY = 'hs-work-choice';
export const DEFAULT_PROJECT = 'main';
/** The names the service takes (`work.rs`, teob memory's own rule): checked here too, so a typo is said at once */
export const projectNameOk = (name: string) => /^[a-z0-9][a-z0-9._-]{0,39}$/.test(name);

export function keptChoice(): WorkChoice {
  try {
    const kept = JSON.parse(localStorage.getItem(CHOICE_KEY) ?? 'null') as unknown;
    if (kept && typeof kept === 'object') {
      const { project, signIn } = kept as Record<string, unknown>;
      // Dropped at a change of sign-in: none until one is chosen
      if (project === null) return { project: null };
      // A project without the sign-in it is bound to is none of it
      if (typeof project === 'string' && projectNameOk(project) && typeof signIn === 'string' && signIn) return { project, signIn };
    }
  } catch { /* none kept that can be read */ }
  return { project: DEFAULT_PROJECT };
}

export function keepChoice(choice: WorkChoice): void {
  try { localStorage.setItem(CHOICE_KEY, JSON.stringify(choice)); } catch { /* kept for this window only */ }
}
