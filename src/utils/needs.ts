import { ROOT_PART, harnessSaw, needsYouRows, stillAwaits } from './cockpit';
import { isSupervisor, type Cockpit, type CockpitAction, type Hosted } from './harness';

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
  return a.kind === 'decision' || a.kind === 'question' || a.kind === 'report' ? 'Decide' : 'Unblock';
}

/** A row of "Needs you": a cockpit action, or one made from a session's own mark that no cockpit row speaks of. */
export interface Need {
  action: CockpitAction;
  word: ActionWord;
  /** The ended session whose open report this is: its text is shown, and nothing can be answered there */
  ended?: Hosted;
}

export interface NeedsList {
  /** Waits for the operator, in the order of `needsYouRows`. The button counts exactly these. */
  needs: Need[];
  /** Published, but behind what happened since (`stillAwaits`): shown apart, never counted */
  behind: CockpitAction[];
  /** Sessions with a done report or a plain notice, newest first */
  done: Hosted[];
}

/** The report's own words: the mark carries "Needs you: " before them, which the list's heading says already. */
export const markText = (text: string) => text.replace(/^(Needs you|Done): /, '');

export function needsList(cockpit: Cockpit | null, hosted: Hosted[]): NeedsList {
  const root = hosted.find(h => !h.exit && isSupervisor(h))?.id;
  const about = (a: CockpitAction) => { const id = a.where?.session || a.by; return id === ROOT_PART ? root : id; };
  const byId = new Map(hosted.map(h => [h.id, h]));
  const published = cockpit?.actions ?? [];
  // Whose state the harness has put into a row already: that session's own mark says the same once more
  const seen = new Set(published.filter(a => harnessSaw(a) && stillAwaits(a)).map(about));

  const ended = new Map<string, Hosted>();
  const marks: CockpitAction[] = [];
  for (const h of hosted) {
    if (attentionLevel(h) !== 'act') continue;
    const { kind, report, since, text, untaken } = h.harness!.attention!;
    if (h.exit) {
      const id = `report:${h.id}:${since}`;
      ended.set(id, h);
      marks.push({ id, title: 'It ended with an open report for you', kind: 'report', derived: 'report', where: { session: h.id }, since, detail: markText(text) });
      continue;
    }
    // The cockpit has a running session's prompt and report, also cited by what it published. Without a read the mark is all there is
    if (cockpit && (kind === 'permission' || report)) continue;
    // Nothing in the cockpit stands for a notice that was not taken or a foreign conversation; the other marks have their row
    if (seen.has(h.id) && !untaken && !h.harness!.foreign) continue;
    marks.push(kind === 'permission'
      ? { id: `mark:${h.id}`, title: 'It asks for your answer in its terminal', kind: 'answer_prompt', derived: 'prompt', where: { session: h.id }, since, detail: text }
      : { id: `mark:${h.id}`, title: report ? 'It needs you' : 'It needs a look in its terminal', kind: report ? 'report' : 'human_wait', derived: 'report', where: { session: h.id }, since, detail: markText(text) });
  }
  // A prompt's row names no reason of its own: what the agent asks is on the session's mark
  const reason = (a: CockpitAction): CockpitAction => {
    const mark = a.derived === 'prompt' && !a.detail ? byId.get(about(a) ?? '')?.harness?.attention : null;
    return mark?.kind === 'permission' ? { ...a, detail: mark.text } : a;
  };
  const ranked = needsYouRows({ actions: [...published, ...marks] } as Cockpit);
  return {
    needs: ranked.filter(stillAwaits).map(a => ({ action: reason(a), word: actionWord(a), ...(ended.has(a.id) ? { ended: ended.get(a.id) } : {}) })),
    behind: ranked.filter(a => !stillAwaits(a)),
    done: hosted.filter(h => attentionLevel(h) === 'notice').sort((a, b) => b.harness!.attention!.since - a.harness!.attention!.since || a.id.localeCompare(b.id)),
  };
}

/** What of the session list the cockpit's rows follow from: when it changes, the cockpit is read again at once, not at its slow turn. */
export const marksKey = (hosted: Hosted[]) => hosted.filter(attentionLevel).map(h => `${h.id}:${h.harness!.attention!.kind}:${h.harness!.attention!.since}:${h.exit ? 1 : 0}`).join(' ');
