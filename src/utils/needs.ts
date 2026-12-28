import { needsYouRows, stillAwaits } from './cockpit';
import type { Cockpit, CockpitAction, CockpitRow, DraftWaiting, Hosted, RootOffer } from './harness';

/**
 * What needs the operator (MCR-568): the one source for the number on the
 * "N need you" button and for the list it opens, so the two cannot disagree.
 * What is in the list and what counts the service says, in the cockpit's one
 * read (`needs.rs`, MCR-724); this file puts it in order and in words. What a
 * click may do the service decides too (cockpit.rs).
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

/** A row of "Needs you": a cockpit action, or one the service made for a session that no action speaks of. */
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
  /** Prepared work manifests (MCR-822). Each counts as one more */
  drafts: DraftWaiting[];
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
 * Without the service's rows (the cockpit was not read, or the service is of an
 * earlier build): its actions, and a plain row for each session whose mark
 * waits and that no counted action is about. It can say too much, never nothing.
 */
function rowsOf(cockpit: Cockpit | null, hosted: Hosted[]): CockpitRow[] {
  const rows: CockpitRow[] = (cockpit?.actions ?? []).map(a => ({ ...a, waits: stillAwaits(a) }));
  const about = new Set(rows.filter(a => a.waits).map(a => a.where?.session || a.by));
  return rows.concat(hosted.filter(h => attentionLevel(h) === 'act' && !about.has(h.id)).map(h => {
    const { kind, text, since, first, repeats, answerFrom } = h.harness!.attention!;
    return {
      id: `mark:${h.id}`, where: { session: h.id }, since: first ?? since, detail: markText(text), repeats, answerFrom, waits: true, ...(h.exit && { endedReport: h.id }),
      ...(kind === 'permission' ? { title: 'It asks for your answer in its terminal', kind: 'answer_prompt' as const, derived: 'prompt' as const } : { title: 'It needs you', kind: 'report' as const, derived: 'report' as const }),
    };
  }));
}

/** The service's rows in the order they are shown. */
export function needsList(cockpit: Cockpit | null, hosted: Hosted[], offers = false): NeedsList {
  const byId = new Map(hosted.map(h => [h.id, h]));
  const rows = cockpit?.rows ?? rowsOf(cockpit, hosted);
  // What may hold a command line is on the session's mark only, not in the rows
  const reason = (a: CockpitRow): CockpitRow => {
    const mark = a.derived === 'prompt' && !a.detail ? byId.get(a.where?.session ?? '')?.harness?.attention : null;
    return mark?.kind === 'permission' ? { ...a, detail: mark.text } : a;
  };
  const ranked = needsYouRows({ actions: rows }) as CockpitRow[];
  const need = (a: CockpitRow): Need => {
    const ended = byId.get(a.endedReport ?? ''), asker = byId.get(a.asker ?? '');
    return { action: reason(a), word: actionWord(a), ...(ended && { ended }), ...(asker && { asker }) };
  };
  return {
    needs: ranked.filter(a => a.waits).map(need),
    offer: (offers && cockpit?.rootOffer) || null,
    drafts: cockpit?.drafts ?? [],
    behind: ranked.filter(a => !a.waits),
    done: hosted.filter(h => attentionLevel(h) === 'notice').sort((a, b) => b.harness!.attention!.since - a.harness!.attention!.since || a.id.localeCompare(b.id)),
  };
}

/** The number on the button and over the rows. */
export const needsCount = (list: NeedsList) => list.needs.length + list.drafts.length + (list.offer ? 1 : 0);

/** What of the session list the cockpit's rows follow from: when it changes, the cockpit is read again at once, not at its slow turn. */
export const marksKey = (hosted: Hosted[]) => hosted.filter(attentionLevel).map(h => `${h.id}:${h.harness!.attention!.kind}:${h.harness!.attention!.since}:${h.exit ? 1 : 0}`).join(' ');
