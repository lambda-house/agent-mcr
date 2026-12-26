import { formatAge } from './agent';
import { hostedState, isSupervisor, STATE_LABEL, type Cockpit, type CockpitAction, type CockpitTrack, type Hosted } from './harness';

/**
 * The cockpit's read side (MCR-96). Two kinds of text are kept apart all the
 * way to the screen: what a session published (its words, with who said it
 * and when) and what the harness knows (state, prompts, waits), which is asked
 * again at every display and never taken from the published text.
 */

/** A published entry not touched for this long is marked as possibly out of date. */
export const STALE_AFTER_MS = 6 * 3600_000;

/** How the root Supervisor's own part is keyed in the cockpit. */
export const ROOT_PART = 'supervisor';

const URGENCY = { now: 0, today: 1, whenever: 2 } as const;

/**
 * Whether the harness itself knows that this row needs the person: a row it
 * derived, or a published action into which it merged what it knows of that
 * session (MCR-118). Such a row is ranked and kept in sight as the harness's own.
 */
export const harnessSaw = (a: CockpitAction) => !!a.derived || !!(a.live && (a.live.prompt || a.live.held || a.live.report || a.live.waits?.length));

/**
 * The harness's urgency for a row, if it has one: a prompt holds an agent in
 * the middle of its turn (`now`); an unsent line, an open report and a late
 * wait for the person are `today`.
 */
export function harnessUrgency(a: CockpitAction): 'now' | 'today' | null {
  if (a.derived === 'prompt' || a.live?.prompt) return 'now';
  return harnessSaw(a) ? 'today' : null;
}

/**
 * How soon an action wants the person, lowest first. What the harness knows
 * comes before what a publisher claims: a publisher's urgency never ranks a
 * row above the harness's own. An action without urgency comes last.
 */
export function urgencyRank(a: CockpitAction): number {
  const harness = harnessUrgency(a);
  if (harness) return URGENCY[harness];
  return a.urgency ? URGENCY[a.urgency] : URGENCY.whenever;
}

/** The urgency a row shows: the harness's where it knows one, else the publisher's; none on a row that is behind. */
export const shownUrgency = (a: CockpitAction) => (stillAwaits(a) ? harnessUrgency(a) ?? a.urgency ?? '' : '');

/** Since when an action stands: what the service saw for a derived one, else when it was first published. */
export const actionSince = (a: CockpitAction) => a.since || a.updated || 0;

/**
 * An action that still stands as published. Not one the harness knows to be
 * behind: the operator typed into its session since it was published, or
 * that session is no more (MCR-103). Such a row stays in sight, after the
 * others and without its urgency, until its publisher updates or removes it.
 */
export const stillAwaits = (a: CockpitAction) => !a.ownerTyped && !a.sessionEnded;

/**
 * "Needs you": what the harness itself saw (a prompt, an open report) first,
 * whatever a session published as urgent; then what still stands, by urgency,
 * then the oldest first; what is behind last. Urgency is a publisher's claim:
 * it orders published rows among themselves and never puts one above the
 * harness's own. An action without a time comes last in its group.
 */
export function needsYouRows(cockpit: Pick<Cockpit, 'actions'>): CockpitAction[] {
  const age = (a: CockpitAction) => actionSince(a) || Number.MAX_SAFE_INTEGER;
  return [...cockpit.actions].sort((a, b) => Number(!harnessSaw(a)) - Number(!harnessSaw(b)) || Number(!stillAwaits(a)) - Number(!stillAwaits(b)) || urgencyRank(a) - urgencyRank(b) || age(a) - age(b) || a.id.localeCompare(b.id));
}

/** How many published rows of one publisher are shown before the rest folds. */
export const ROWS_PER_PUBLISHER = 3;

/**
 * The rows that are shown at once, and per publisher how many are folded
 * away: one session cannot push the others, or the harness's own rows, out
 * of sight by publishing many. `open` holds the publishers whose rows were unfolded.
 */
export function foldRows(rows: CockpitAction[], open: ReadonlySet<string>): { shown: CockpitAction[]; folded: Map<string, number> } {
  const seen = new Map<string, number>();
  const folded = new Map<string, number>();
  const shown = rows.filter(a => {
    // What the harness knows never folds away, also when it rides on a published row
    if (harnessSaw(a) || !a.by) return true;
    const n = (seen.get(a.by) ?? 0) + 1;
    seen.set(a.by, n);
    if (n <= ROWS_PER_PUBLISHER || open.has(a.by)) return true;
    folded.set(a.by, (folded.get(a.by) ?? 0) + 1);
    return false;
  });
  return { shown, folded };
}

/**
 * The track a need belongs to in the one view (MCR-131), or null for the
 * Unassigned group:
 * 1. its own `track` (of its publisher's part, or of `trackBy`), when that track exists;
 * 2. else the first track, in published order, led by its session (`where.session`,
 *    else its publisher's own box) or by the nearest supervisor above that session;
 * 3. else, when that session is the root Supervisor, the first track the Supervisor published.
 * A need whose track was removed (`trackMissing`) is Unassigned. The relation
 * between sessions is the Live list's (`supervisor`), so a session that left
 * the list is attached by its own lead only.
 */
export function attachTrack(a: CockpitAction, tracks: CockpitTrack[], hosted: Hosted[]): CockpitTrack | null {
  if (a.trackMissing) return null;
  if (a.track) {
    const own = tracks.find(t => t.id === a.track && t.by === (a.trackBy ?? a.by ?? t.by));
    if (own) return own;
  }
  const session = a.where?.session || a.by;
  if (!session) return null;
  const root = hosted.find(h => !h.exit && isSupervisor(h));
  // The root Supervisor's part key and its session are the same session
  const canon = (id: string) => (root && id === root.id ? ROOT_PART : id);
  const byId = new Map(hosted.map(h => [h.id, h]));
  const seen = new Set<string>();
  for (let at: string | undefined = session; at && !seen.has(canon(at)); at = byId.get(at)?.harness?.supervisor || undefined) {
    seen.add(canon(at));
    const id = canon(at);
    const led = tracks.find(t => canon(t.lead) === id);
    if (led) return led;
  }
  if (canon(session) === ROOT_PART) return tracks.find(t => t.by === ROOT_PART) ?? null;
  return null;
}

/** What the harness itself saw among a group's needs, for its header row: each kind once, a prompt first. */
export function harnessMarks(rows: CockpitAction[]): string[] {
  const has = (derived: CockpitAction['derived'], live: (l: NonNullable<CockpitAction['live']>) => unknown) => rows.some(a => a.derived === derived || (!a.derived && a.live && live(a.live)));
  return [
    has('prompt', l => l.prompt) ? 'at a prompt' : '',
    has('held', l => l.held) ? 'unsent line' : '',
    has('report', l => l.report) ? 'open report' : '',
    has('wait', l => l.waits?.length) ? 'late wait' : '',
  ].filter(Boolean);
}

/** A track of the one view with its needs, or the Unassigned group (`track` null). */
export interface NeedGroup {
  track: CockpitTrack | null;
  /** Shown, in the order of `needsYouRows` */
  rows: CockpitAction[];
  /** Per publisher, how many of this group's rows are folded away */
  folded: Map<string, number>;
  /** What the harness saw among them (`harnessMarks`) */
  marks: string[];
}

/**
 * The one "Tracks and needs" view (MCR-131): every track in published order,
 * each with its needs, and an Unassigned group first when it holds any. Inside
 * a group the needs keep the order of `needsYouRows`; the per-publisher fold
 * (`foldRows`) is counted over the whole view, so one session cannot fill it
 * by spreading its rows over tracks. `open` holds the unfolded publishers.
 */
export function oneView(cockpit: Cockpit, hosted: Hosted[], open: ReadonlySet<string>): { unassigned: NeedGroup | null; tracks: NeedGroup[]; all: CockpitAction[] } {
  const all = needsYouRows(cockpit);
  const { shown } = foldRows(all, open);
  const visible = new Set(shown);
  const groups = new Map<CockpitTrack | null, NeedGroup>([[null, { track: null, rows: [], folded: new Map(), marks: [] }]]);
  for (const t of cockpit.tracks) groups.set(t, { track: t, rows: [], folded: new Map(), marks: [] });
  for (const a of all) {
    const g = groups.get(attachTrack(a, cockpit.tracks, hosted))!;
    if (visible.has(a)) g.rows.push(a);
    else if (a.by) g.folded.set(a.by, (g.folded.get(a.by) ?? 0) + 1);
  }
  for (const g of groups.values()) g.marks = harnessMarks(g.rows);
  const unassigned = groups.get(null)!;
  return { unassigned: unassigned.rows.length || unassigned.folded.size ? unassigned : null, tracks: cockpit.tracks.map(t => groups.get(t)!), all };
}

/** Whether a click on this part of a published action is offered: it still stands, the panel knows its stamp, and the service has not said that its text would be refused. */
export function clickable(a: CockpitAction, part: 'say' | 'options' | 'url' | 'command' | 'ask'): boolean {
  if (a.derived || !a.by || !a.updated) return false;
  if (part === 'ask') return true;
  if ((part === 'say' || part === 'options') && !stillAwaits(a)) return false;
  // The session asks at a prompt: the service refuses to place a line there, so no button offers it
  if ((part === 'say' || part === 'options') && a.live?.prompt) return false;
  return !a.unclickable?.includes(part);
}

/**
 * How a track's state reads: the published word, unless the harness knows
 * that the operator has answered in its lead's terminal since. `old`: not
 * updated for `STALE_AFTER_MS` while it was not resting; the panel says that
 * once and quietly (a dimmed state and age), never as a word on the state (MCR-127).
 */
export function trackStateShown(t: CockpitTrack, now = Date.now()): { text: string; tone: CockpitTrack['state'] | 'answered'; old: boolean } {
  const old = isOld(t, now) && t.state !== 'done' && t.state !== 'parked';
  if (t.state === 'waiting_human' && t.ownerTyped) return { text: `you typed ${formatAge(t.ownerTyped, now)}`, tone: 'answered', old };
  return { text: TRACK_STATE[t.state], tone: t.state, old };
}

/** A published entry not updated for `STALE_AFTER_MS`: its text may be behind. */
export function isOld(entry: { updated?: number }, now = Date.now()): boolean {
  return !!entry.updated && now - entry.updated > STALE_AFTER_MS;
}

/** What the age of a published entry says in its tooltip. */
export function ageTitle(entry: { updated?: number }, now = Date.now()): string | undefined {
  if (!entry.updated) return undefined;
  const when = `Published ${formatAge(entry.updated, now)}`;
  return isOld(entry, now) ? `${when}. Not updated for more than ${STALE_AFTER_MS / 3600_000} h: the published text may be behind` : when;
}

/**
 * Who published a track, when it is worth saying: only when the publisher is
 * not its lead and not the Supervisor, whose panel this is and who publishes
 * most tracks led by others (MCR-127: "by Supervisor" stood on every row).
 */
export function trackPublisher(t: CockpitTrack): string | null {
  return t.by && t.by !== t.lead && t.by !== ROOT_PART ? t.by : null;
}

export const ACTION_KIND: Record<CockpitAction['kind'], string> = {
  typed_word: 'your word', decision: 'decision', secret_step: 'step only you can do', live_check: 'live check',
  external: 'outside', question: 'question', answer_prompt: 'prompt', report: 'report', held_line: 'unsent line', human_wait: 'waits for you',
};

/** How long a line has stood, in plain words: "45 s", "12 min", "2 h 5 min". */
export function heldFor(since: number, now = Date.now()): string {
  const s = Math.max(0, Math.floor((now - since) / 1000));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ''}`;
}

/**
 * What the harness knows of a row's session, as chips: on a merged row each
 * fact it took in, on a derived unsent line how long it has stood. The
 * session's own text (what a wait is for, a report) is not a chip.
 */
export function harnessChips(a: CockpitAction, now = Date.now()): string[] {
  if (a.derived === 'held' && a.since) return [`unsent for ${heldFor(a.since, now)}`];
  const l = a.live;
  if (!l || a.derived) return [];
  return [
    l.prompt ? `at a prompt · ${formatAge(l.prompt, now)}` : '',
    // Never Ctrl+C: in a working agent it stops the turn (MCR-122)
    l.held ? `held for a line you have not sent there, ${heldFor(l.held, now)}: if its box is empty, press Enter there` : '',
    l.report ? `reported: needs you · ${formatAge(l.report.since, now)}` : '',
    ...(l.waits ?? []).map(w => `waits for you, late · since ${formatAge(w.since, now)}`),
  ].filter(Boolean);
}

export const TRACK_STATE: Record<CockpitTrack['state'], string> = {
  moving: 'moving', waiting_human: 'waits for you', blocked: 'blocked', parked: 'parked', done: 'done',
};

/** The session a cockpit entry names, as the harness has it now. */
export interface Named {
  id: string; name: string;
  /** In the session list now and running: its row and its terminal can be opened */
  hosted?: Hosted;
  /**
   * `gone`: the harness has no such session any more. `running` without
   * `hosted`: the service says it runs and the list has not shown it yet; it is
   * not called ended for that
   */
  standing: 'running' | 'ended' | 'gone';
}

/**
 * Join a session id from the cockpit with the live list. The list is the
 * newer word; the cockpit's own dictionary names sessions that ended or were
 * forgotten since.
 */
export function named(id: string, cockpit: Cockpit, hosted: Hosted[], label: (h: Hosted) => string): Named {
  if (id === ROOT_PART) {
    const root = hosted.find(h => !h.exit && isSupervisor(h));
    // Ended only when the list shows that: a list that has not caught up proves nothing
    return { id, name: 'Supervisor', hosted: root, standing: root || !hosted.some(h => h.exit && isSupervisor(h)) ? 'running' : 'ended' };
  }
  const h = hosted.find(x => x.id === id);
  const known = cockpit.sessions[id];
  if (h) return { id, name: label(h), hosted: h.exit ? undefined : h, standing: h.exit ? 'ended' : 'running' };
  if (!known || known.gone) return { id, name: known?.name || id, standing: 'gone' };
  return { id, name: known.name || id, standing: known.ended ? 'ended' : 'running' };
}

/** What the harness says of a session now, in words: state first, then only what is there. */
export function liveFacts(h: Hosted): string[] {
  const state = hostedState(h);
  return [
    STATE_LABEL[state],
    h.openTasks ? `${h.openTasks} open task${h.openTasks > 1 ? 's' : ''}` : '',
    h.unread ? `${h.unread} unread` : '',
    h.harness?.unsent?.unsure ? 'held: text was being typed there, and nobody knows whether it was sent' : h.harness?.unsent ? 'held: text was typed there but not sent, a prompt opened or a key was pressed there' : h.harness?.draft && (h.unread || h.openTasks) ? 'held: you have an unsent line there' : '',
    ...(h.waits ?? []).map(w => `waits for ${w.on}${w.overdue ? ' (late)' : ''}`),
  ].filter(Boolean);
}

/**
 * Why a published entry may not be true any more, besides its age (which the
 * row shows once, dimmed when old: `isOld`); empty when nothing says so.
 */
export function staleMarks(entry: { by?: string }, cockpit: Cockpit, hosted: Hosted[], label: (h: Hosted) => string): string[] {
  const marks: string[] = [];
  if (entry.by) {
    const by = named(entry.by, cockpit, hosted, label);
    if (by.standing !== 'running') marks.push(by.standing === 'gone' ? 'its publisher is gone' : `its publisher ${by.name} ended`);
  }
  return marks;
}

/** Whom or what a track waits on, from its items: each once, the person first. */
export function trackWaits(track: CockpitTrack, name: (id: string) => string): string[] {
  const out: string[] = [];
  for (const item of track.items ?? []) {
    const w = item.waitsOn;
    if (!w || item.state === 'done') continue;
    // The operator has typed in the lead's terminal since: "waits on you" is no longer the harness's to repeat
    if (w.kind === 'human' && track.ownerTyped) continue;
    const on = w.kind === 'human' ? 'you' : w.kind === 'session' && w.who ? name(w.who) : w.what || w.kind;
    if (!out.includes(on)) out.push(on);
  }
  return out.sort((a, b) => Number(b === 'you') - Number(a === 'you'));
}

/** The line under an action that says whose words it is: "published by X · 12 min ago", or that the harness saw it, and how often it was asked. */
export function actionSource(a: CockpitAction, by: string, now = Date.now()): string {
  const again = a.repeats ? ` · asked ${a.repeats + 1} times` : '';
  if (a.derived) return `seen by the harness${actionSince(a) ? ` · ${formatAge(actionSince(a), now)}` : ''}${again}`;
  return `published by ${by}${a.updated ? ` · ${formatAge(a.updated, now)}` : ''}${again}${again && a.since ? `, first ${formatAge(a.since, now)}` : ''}`;
}

/**
 * A session's board as its own pane shows it: without the harness's rows of
 * a prompt or an unsent line in that very session, whose terminal is right
 * under the board (as the service leaves out the Supervisor's own unsent line).
 * An open report and a late wait stay.
 */
export function ownBoard(cockpit: Cockpit, session: string): Cockpit {
  const actions = cockpit.actions.filter(a => !((a.derived === 'prompt' || a.derived === 'held') && a.where?.session === session));
  return actions.length === cockpit.actions.length ? cockpit : { ...cockpit, actions };
}

/** Whether a board holds anything to show: a session with none gets no board. */
export const hasEntries = (cockpit: Cockpit | null) => !!cockpit && (cockpit.tracks.length > 0 || cockpit.actions.length > 0);

/** How many running sessions work below `session`, by the Live list's `supervisor` relation. */
export function belowCount(session: string, hosted: Hosted[]): number {
  const byId = new Map(hosted.map(h => [h.id, h]));
  return hosted.filter(h => {
    if (h.exit || h.id === session) return false;
    const seen = new Set<string>();
    for (let up = h.harness?.supervisor; up && !seen.has(up); up = byId.get(up)?.harness?.supervisor) {
      if (up === session) return true;
      seen.add(up);
    }
    return false;
  }).length;
}

/** What a session's board holds, for the mark on its row in the Live list. */
export interface BoardCount {
  /** Tracks and actions together */
  entries: number;
  /** Actions that still wait for the person */
  needs: number;
}

/**
 * How much each session's board holds, counted from the one whole read of the
 * cockpit (no read per row). A session's board is its own part and those of
 * the sessions below it, so an entry counts for its publisher and for every
 * session above that one by the Live list's `supervisor` relation; a row the
 * harness derived counts for the session it is about, and a need also for the
 * session it names. The root Supervisor's part is on no session's board, and
 * a session's own prompt and unsent line are left out as `ownBoard` does.
 * The board itself is read from the service, which decides what it shows:
 * this count follows the same rule but is not that read.
 */
export function boardCounts(cockpit: Cockpit | null, hosted: Hosted[]): Map<string, BoardCount> {
  const counts = new Map<string, BoardCount>();
  if (!cockpit) return counts;
  const byId = new Map(hosted.map(h => [h.id, h]));
  /** The session and every session above it */
  const upFrom = (id: string) => {
    const chain = new Set<string>();
    for (let at: string | undefined = id; at && !chain.has(at); at = byId.get(at)?.harness?.supervisor ?? undefined) chain.add(at);
    return chain;
  };
  const add = (id: string, need: boolean) => {
    const held = counts.get(id) ?? { entries: 0, needs: 0 };
    counts.set(id, { entries: held.entries + 1, needs: held.needs + (need ? 1 : 0) });
  };
  for (const t of cockpit.tracks) if (t.by && t.by !== ROOT_PART) for (const id of upFrom(t.by)) add(id, false);
  for (const a of cockpit.actions) {
    const about = a.where?.session;
    const part = a.derived ? about : a.by;
    if (!part || part === ROOT_PART) continue;
    const readers = upFrom(part);
    if (a.need && about) readers.add(about);
    if ((a.derived === 'prompt' || a.derived === 'held') && about) readers.delete(about);
    for (const id of readers) add(id, stillAwaits(a));
  }
  return counts;
}
