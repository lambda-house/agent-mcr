import { ROOT_PART, harnessSaw, needsYouRows, stillAwaits } from './cockpit';
import { isSupervisor, type Cockpit, type CockpitAction, type Hosted, type RootOffer } from './harness';

/**
 * What needs the operator (MCR-568): the one source for the number on the
 * "N need you" button and for the list it opens, so the two cannot disagree.
 * Pure: the cockpit's one read and the session list go in. Nothing here
 * decides what a click may do; the service does (cockpit.rs).
 */

/** `act`: the session waits for the operator. `notice`: something to look at, nothing waits. */
export type AttentionLevel = 'act' | 'notice';

/** How much a session's own mark asks of the operator; null without one. An ended session counts only by its open report. */
export function attentionLevel(h: Hosted): AttentionLevel | null {
  const mark = h.harness?.attention;
  if (!mark || (h.exit && !mark.report)) return null;
  return mark.kind === 'notification' ? 'notice' : 'act';
}

export type ActionWord = 'Approve' | 'Decide' | 'Unblock';

/** What a row asks of the operator, in one word: a go, a choice, or to clear what stands in the way. */
export function actionWord(a: CockpitAction): ActionWord {
  if (a.kind === 'answer_prompt' || a.live?.prompt || a.kind === 'typed_word') return 'Approve';
  if (a.answerFrom === 'someone_else') return 'Unblock';
  return a.kind === 'decision' || a.kind === 'question' || a.kind === 'report' ? 'Decide' : 'Unblock';
}

/** A row of "Needs you": a cockpit action, or one made from a session's own mark that no cockpit row speaks of. */
export interface Need {
  action: CockpitAction;
  word: ActionWord;
  /** The ended session whose open report this row holds: a row of its own, or the card of the need that asks the same */
  ended?: Hosted;
  /** The running session whose report is still open though its card is behind: the answer is its own to take, so the row leads back to it */
  asker?: Hosted;
}

export interface NeedsList {
  /** Waits for the operator, in the order of `needsYouRows`. The button counts exactly these. */
  needs: Need[];
  /** The one offer to add an auto-mode root (MCR-703). It counts as one more */
  offer: RootOffer | null;
  /** Published, but behind what happened since (`stillAwaits`), and without an unseen report: shown apart, never counted */
  behind: CockpitAction[];
  /** Sessions with a done report or a plain notice, newest first */
  done: Hosted[];
}

export type NeedGroup = 'prompt' | 'decide' | 'approval' | 'yours';
const GROUP_TITLE: Record<NeedGroup, string> = { prompt: 'Answer a prompt', decide: 'Decide', approval: "Get someone's approval", yours: 'Do it yourself' };

/**
 * What the operator does with a row (MCR-702), from its kind and the fixed
 * words on it, never from an agent's own text. `approval` is only what a
 * report says of itself with `answerFrom`; one that says nothing is the
 * operator's to decide.
 */
export function needGroup(a: CockpitAction): NeedGroup {
  if (a.kind === 'answer_prompt' || a.live?.prompt) return 'prompt';
  if (a.answerFrom === 'someone_else') return 'approval';
  return ['decision', 'question', 'typed_word', 'report'].includes(a.kind) ? 'decide' : 'yours';
}

/** The rows by what the operator does with them. Each keeps its order, and the group of the first row comes first, so what is on top stays on top. */
export function needGroups(needs: Need[]): { key: NeedGroup; title: string; needs: Need[] }[] {
  const groups = new Map<NeedGroup, Need[]>();
  for (const n of needs) {
    const key = needGroup(n.action);
    groups.set(key, [...groups.get(key) ?? [], n]);
  }
  return [...groups].map(([key, rows]) => ({ key, title: GROUP_TITLE[key], needs: rows }));
}

/** The report's own words: the mark carries "Needs you: " before them, which the list's heading says already. */
export const markText = (text: string) => text.replace(/^(Needs you|Done): /, '');

/**
 * The published card that asks what a session's open report asks, or
 * none. Its own, and in the same words: a need asked with a report carries the
 * report's text as its question. Any other card is another question, and its
 * report keeps a row of its own, or one of the two would go unread.
 */
function cardOf(h: Hosted, published: CockpitAction[]): CockpitAction | undefined {
  const text = markText(h.harness!.attention!.text).trim();
  const same = published.filter(a => (a.by === h.id || (a.by === ROOT_PART && isSupervisor(h))) && !a.derived && a.title.trim() === text);
  return same.find(a => a.live?.reportOpen) ?? same[0];
}

/**
 * Running sessions whose open report a counted card of another kind stands for:
 * one that cites it (`reportOpen`), by the session itself or by one above it,
 * in words of its own. The page is not told whose report a card cites, so a
 * card speaks only where no other session could be meant; in doubt each report
 * gets a row, as one row too many is seen and one too few is not.
 */
function spokenFor(counted: CockpitAction[], open: Hosted[], byWords: ReadonlySet<CockpitAction>, byId: ReadonlyMap<string, Hosted>): Set<Hosted> {
  const above = (h: Hosted) => {
    const up = new Set<string>();
    for (let id = h.harness?.supervisor; id && !up.has(id); id = byId.get(id)?.harness?.supervisor) up.add(id);
    return up;
  };
  const spoken = new Set<Hosted>();
  for (const a of counted) {
    if (a.derived || !a.live?.reportOpen) continue;
    const could = open.filter(h => !spoken.has(h) && (a.by === ROOT_PART || a.by === h.id || above(h).has(a.by ?? '')));
    const cites = Math.max(1, a.source?.filter(s => /^r[0-9a-z]+$/.test(s)).length ?? 0) - (byWords.has(a) ? 1 : 0);
    if (could.length <= cites) could.forEach(h => spoken.add(h));
  }
  return spoken;
}

/**
 * What counts follows from the sessions' own marks: every session whose mark
 * is at `act` has at least one counted row. The cockpit's rows are taken first;
 * a mark none of them speaks for brings its card back, or gets a row of its own.
 * `offers`: the setting an offer leads to is on.
 */
export function needsList(cockpit: Cockpit | null, hosted: Hosted[], offers = false): NeedsList {
  const root = hosted.find(h => !h.exit && isSupervisor(h))?.id;
  const about = (a: CockpitAction) => { const id = a.where?.session || a.by; return id === ROOT_PART ? root : id; };
  const byId = new Map(hosted.map(h => [h.id, h]));
  const published = cockpit?.actions ?? [];
  const counted = published.filter(stillAwaits);
  // Whose state the harness has put into a counted row already: that session's own mark says the same once more
  const seen = new Set(counted.filter(harnessSaw).map(about));
  const prompted = new Set(counted.filter(a => a.derived === 'prompt' || a.live?.prompt).map(about));
  const reported = new Set(counted.filter(a => a.derived === 'report' || a.live?.report).map(about));

  // The card that holds a session's open report: one session each, also for two that published under the Supervisor's key
  const holds = new Map<CockpitAction, Hosted>();
  // A report's own row and the card that asks the same and no longer ranks by itself: one row, at the place of the first of the two
  const card = new Map<CockpitAction, CockpitAction>();
  const marks: CockpitAction[] = [];
  const row = (h: Hosted, over: Pick<CockpitAction, 'title' | 'kind' | 'derived'>): CockpitAction => {
    const { since, first, repeats, answerFrom, text } = h.harness!.attention!;
    return { id: `mark:${h.id}`, where: { session: h.id }, since: first ?? since, detail: markText(text), ...(repeats && { repeats }), ...(answerFrom && { answerFrom }), ...over };
  };
  const needsYou = (h: Hosted) => row(h, { title: 'It needs you', kind: 'report', derived: 'report' });
  const open: Hosted[] = [];
  for (const h of hosted) {
    if (attentionLevel(h) !== 'act') continue;
    const { kind, report, since, text, untaken } = h.harness!.attention!;
    if (h.exit) {
      const own = { ...row(h, { title: 'It ended with an open report for you', kind: 'report', derived: 'report' }), id: `report:${h.id}:${since}` };
      const same = cardOf(h, published.filter(a => !holds.has(a)));
      if (same) card.set(own, same); else open.push(h);
      holds.set(same ?? own, h);
      marks.push(own);
    } else if (kind === 'permission') {
      if (!prompted.has(h.id)) marks.push({ ...row(h, { title: 'It asks for your answer in its terminal', kind: 'answer_prompt', derived: 'prompt' }), detail: text });
    } else if (report) {
      if (reported.has(h.id)) continue;
      const free = published.filter(a => !holds.has(a));
      const same = cardOf(h, free.filter(stillAwaits)) ?? cardOf(h, free);
      if (!same) { open.push(h); continue; }
      holds.set(same, h);
      if (!stillAwaits(same)) { const own = needsYou(h); card.set(own, same); marks.push(own); }
    // A notice that was not taken and a foreign conversation have no row in the cockpit; the other marks have theirs
    } else if (!seen.has(h.id) || untaken || h.harness!.foreign) {
      marks.push(row(h, { title: 'It needs a look in its terminal', kind: 'human_wait', derived: 'report' }));
    }
  }
  const spoken = spokenFor(counted, open, new Set(holds.keys()), byId);
  for (const h of open) if (!h.exit && !spoken.has(h)) marks.push(needsYou(h));

  // A prompt's row names no reason of its own: what the agent asks is on the session's mark
  const reason = (a: CockpitAction): CockpitAction => {
    const mark = a.derived === 'prompt' && !a.detail ? byId.get(about(a) ?? '')?.harness?.attention : null;
    return mark?.kind === 'permission' ? { ...a, detail: mark.text } : a;
  };
  const ranked = [...new Set(needsYouRows({ actions: [...published, ...marks] } as Cockpit).map(a => card.get(a) ?? a))];
  // A card that is behind still waits for the operator while it holds an open report
  const waits = (a: CockpitAction) => stillAwaits(a) || holds.has(a);
  const held = (a: CockpitAction): Pick<Need, 'ended' | 'asker'> => {
    const h = holds.get(a);
    return !h ? {} : h.exit ? { ended: h } : stillAwaits(a) ? {} : { asker: h };
  };
  return {
    needs: ranked.filter(waits).map(a => ({ action: reason(a), word: actionWord(a), ...held(a) })),
    offer: (offers && cockpit?.rootOffer) || null,
    behind: ranked.filter(a => !waits(a)),
    done: hosted.filter(h => attentionLevel(h) === 'notice').sort((a, b) => b.harness!.attention!.since - a.harness!.attention!.since || a.id.localeCompare(b.id)),
  };
}

/** The number on the button and over the rows. */
export const needsCount = (list: NeedsList) => list.needs.length + (list.offer ? 1 : 0);

/** What of the session list the cockpit's rows follow from: when it changes, the cockpit is read again at once, not at its slow turn. */
export const marksKey = (hosted: Hosted[]) => hosted.filter(attentionLevel).map(h => `${h.id}:${h.harness!.attention!.kind}:${h.harness!.attention!.since}:${h.exit ? 1 : 0}`).join(' ');
