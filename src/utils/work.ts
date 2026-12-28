import type { Hosted } from './harness';
import { referenceFor, type ReferenceRules } from './terminalLinks';

// The Work pane's data (MCR-426): a work-graph project of teob memory as the
// service reads it (`work.rs`), and how the pane groups it. Everything here
// came from memory: text to show, never a command, a link or a click, except a
// `jira:KEY` label whose key passes `jiraKey`: `jiraUrl` makes its one link,
// on the site the person's setting names for that key.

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

export interface DeliveryRecord {
  fields: Record<string, string>;
  last: number | null;
  /** When the last of the statements about the record itself ended; `fields` keep their values after that */
  ended: number | null;
  /** Another such statement may still hold: memory does not say which one gives the status */
  endedPartly: boolean;
  related: string[];
  items: string[];
  /** Memory has more entries or links for it than these */
  more: boolean;
}

export type WorkMemory = {
  state: 'ok';
  project: string;
  signIn: string;
  scope: string;
} & ({ ids: string[] } | { /** null: memory has nothing under this ID */ record: DeliveryRecord | null });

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
 * last work call one of them made on it, with when it was sent, and the
 * sessions whose work was given with refs that name it, under this sign-in. Dated events,
 * never who holds it: memory's own row says that. Of the sign-in of the
 * answer it came with.
 */
export interface WorkBound {
  last?: WorkSession & { verb: string; at: number };
  named?: WorkSession[];
  linked?: WorkSession[];
}

/** A session as a row names it: its name, else its id */
const sessionName = (s: WorkSession) => s.name || s.session;

/** What the pane says of an item's sessions, as text; empty when there is nothing */
export function boundText(b: WorkBound | undefined, ago: (at: number) => string): string {
  if (!b) return '';
  const parts: string[] = [];
  if (b.last) parts.push(`last call here: ${sessionName(b.last)}, ${b.last.verb}, ${ago(b.last.at)}`);
  if (b.named?.length) parts.push(`assigned to ${b.named.map(sessionName).join(', ')}`);
  if (b.linked?.length) parts.push(`linked by ${b.linked.map(sessionName).join(', ')}`);
  return parts.join(' · ');
}

export interface WorkItem {
  state: 'ok';
  /** The row shows the rest; the close reason stays with memory. The status is newer than the row's */
  item: { id: string; status?: string | null; body?: string | null };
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

/** The words typed into the pane's filter (MCR-777); none is no filter */
export const filterWords = (text: string) => text.toLowerCase().split(/\s+/).filter(Boolean);

/** Whether a row holds every word, in any case, in its id, title or labels (its Jira key is one, `jira:KEY`): text, never a pattern */
export function matchesFilter(row: WorkRow, words: readonly string[]): boolean {
  if (!words.length) return true;
  const fields = [row.id, row.title ?? '', ...row.labels].map(f => f.toLowerCase());
  return words.every(word => fields.some(f => f.includes(word)));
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

/** Jira's own state, as an import wrote it into a label (MCR-777): never who holds the item in memory */
export const IN_PROGRESS_LABEL = 'jira-status:in-progress';
export const inProgressInJira = (labels: readonly string[]) => labels.includes(IN_PROGRESS_LABEL);

/**
 * The one link a row may have: its strict key on the Jira site that Settings →
 * Links names for the key's project (MCR-25), built by the terminal's resolver.
 * No site, no link: the app knows none of its own accord.
 */
export function jiraUrl(labels: readonly string[], rules: ReferenceRules | null): string | undefined {
  const key = jiraKey(labels);
  return (key && rules && referenceFor(key, rules)) || undefined;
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

/**
 * The project the pane dropped last and the sign-in it was bound to (MCR-777):
 * a name to offer in the box, never a choice. It is kept apart from the choice,
 * so nothing that reads the choice can read this project.
 */
const DROPPED_KEY = 'hs-work-dropped';

/** The run of the service a sign-in names (`run:number`, `work.rs` `identity`) */
const runOf = (signIn: string) => signIn.includes(':') ? signIn.slice(0, signIn.lastIndexOf(':')) : '';

export function keepDropped(project: string, signIn: string): void {
  try { localStorage.setItem(DROPPED_KEY, JSON.stringify({ project, signIn })); } catch { /* not offered after a restart of the app */ }
}

export function forgetDropped(): void {
  try { localStorage.removeItem(DROPPED_KEY); } catch { /* none kept */ }
}

/**
 * The name to offer under the sign-in there is now: only when the service was
 * started again since. On the same run memory was connected again, perhaps as
 * another account: the name is forgotten.
 */
export function offeredProject(signIn: string): string | undefined {
  try {
    const kept = JSON.parse(localStorage.getItem(DROPPED_KEY) ?? 'null') as Record<string, unknown> | null;
    const { project, signIn: was } = kept ?? {};
    const [now, then] = [runOf(signIn), typeof was === 'string' ? runOf(was) : ''];
    if (typeof project === 'string' && projectNameOk(project) && now && then && now !== then) return project;
  } catch { /* none kept that can be read */ }
  forgetDropped();
  return undefined;
}

/** Keep both sources, displaying an overlapping identity once. */
export function explicitWork(session: Hosted) {
  const assigned = new Set(session.harness?.refs);
  const linked = new Set(session.harness?.selfLinks?.map(l => l.key));
  return [...new Set([...assigned, ...linked])].map(key => ({
    key,
    text: key.startsWith('jira:') ? key.slice(5) : key,
    group: key.startsWith('jira:') ? 'Tickets' : key.includes(':') ? 'Changes' : 'Work',
    source: assigned.has(key) ? linked.has(key) ? 'Assigned and self-linked' : 'Assigned' : 'Self-linked',
  }));
}

/** A qualified change must match the configured provider too. Never pass
 * an unqualified work id or an address through as a terminal reference. */
export function workUrl(key: string, rules: ReferenceRules | null) {
  if (!rules) return null;
  if (key.startsWith('jira:')) return jiraUrl([key], rules) ?? null;
  const kind = key.split(':', 1)[0];
  if (kind !== 'github' && kind !== 'gitlab') return null;
  const token = key.slice(kind.length + 1);
  if (!token.includes('/') || !token.includes(kind === 'github' ? '#' : '!')) return null;
  const repos = (rules.repos ?? (rules.repo ? [rules.repo] : [])).filter(r => r.kind === kind);
  return referenceFor(token, { jira: [], repo: null, repos });
}
