import { describe, expect, it } from 'vitest';
import { actionWord, attentionLevel, marksKey, markText, needGroup, needGroups, needsCount, needsList } from './needs';
import type { Cockpit, CockpitAction, CockpitRow, Hosted } from './harness';

type Mark = NonNullable<NonNullable<Hosted['harness']>['attention']>;
const session = (id: string, attention: Mark | null = null, over: Partial<Hosted> = {}): Hosted => ({
  id, pid: 1, argv: [], cwd: '/w', started: 1, cols: 80, rows: 24, title: '', lastOutput: 1, exit: null, meta: { profile: 'claude' },
  harness: { name: id, named: true, profile: 'claude', state: 'idle', attention } as Hosted['harness'], ...over,
});
const exit = { code: 0, signal: null, at: 9 };
const cockpit = (...actions: CockpitAction[]): Cockpit => ({ schema: 2, version: 1, updated: 1, sessions: {}, tracks: [], actions });
const decision = (id: string, by: string, over: Partial<CockpitAction> = {}): CockpitAction => ({ id, title: id, kind: 'decision', by, options: ['A', 'B'], risk: 'reversible', need: true, updated: 5, ...over });
const permission: Mark = { kind: 'permission', text: 'May I use Bash?', since: 5 };
const asks: Mark = { kind: 'assessment', report: 'needs_human', text: 'Needs you: Which way?', since: 4 };
const doneReport: Mark = { kind: 'notification', report: 'done', text: 'Done: built', since: 6 };
const ids = (c: Cockpit | null, hosted: Hosted[]) => needsList(c, hosted).needs.map(n => n.action.id);

describe('attentionLevel', () => {
  it('says whether a session waits for the person or only has something to look at', () => {
    expect(attentionLevel(session('a'))).toBeNull();
    expect(attentionLevel(session('a', permission))).toBe('act');
    expect(attentionLevel(session('a', asks))).toBe('act');
    expect(attentionLevel(session('a', doneReport))).toBe('notice');
    expect(attentionLevel(session('a', { kind: 'notification', text: 'Waiting', since: 1 }))).toBe('notice');
  });
  it('counts an ended session by its open report only: its prompt went with it', () => {
    expect(attentionLevel(session('a', permission, { exit }))).toBeNull();
    expect(attentionLevel(session('a', asks, { exit }))).toBe('act');
    expect(attentionLevel(session('a', doneReport, { exit }))).toBe('notice');
  });
});

it('names what a row asks of the person in one word', () => {
  const word = (over: Partial<CockpitAction>) => actionWord({ id: 'x', title: 'x', kind: 'decision', ...over });
  expect(word({ kind: 'answer_prompt' })).toBe('Approve');
  expect(word({ kind: 'typed_word' })).toBe('Approve');
  expect(word({})).toBe('Decide');
  expect(word({ kind: 'question' })).toBe('Decide');
  expect(word({ kind: 'report' })).toBe('Decide');
  expect(word({ kind: 'human_wait', derived: 'held' })).toBe('Unblock');
  // A prompt in the way of a published decision comes first
  expect(word({ live: { prompt: 5 } as CockpitAction['live'] })).toBe('Approve');
  // Someone else has the answer: the person is to get it, not to decide
  expect(word({ kind: 'report', answerFrom: 'someone_else' })).toBe('Unblock');
});

describe('the groups of "Needs you" (MCR-702)', () => {
  const act = (id: string, over: Partial<CockpitAction> = {}): CockpitAction => ({ id, title: id, kind: 'decision', ...over });

  it('come from the kind of the row and from fixed words only', () => {
    const kinds: [CockpitAction['kind'], string][] = [
      ['answer_prompt', 'prompt'], ['typed_word', 'decide'], ['decision', 'decide'], ['question', 'decide'], ['report', 'decide'],
      ['secret_step', 'yours'], ['live_check', 'yours'], ['external', 'yours'], ['held_line', 'yours'], ['human_wait', 'yours'],
    ];
    for (const [kind, group] of kinds) expect([kind, needGroup(act('a', { kind }))]).toEqual([kind, group]);
    expect(needGroup(act('a', { kind: 'secret_step', live: { prompt: 5 } }))).toBe('prompt');
    for (const kind of ['decision', 'question', 'report', 'typed_word', 'external'] as const) expect(needGroup(act('a', { kind, answerFrom: 'someone_else' }))).toBe('approval');
    // What stands in the way comes before whose answer it is, and a word that is none of the two changes nothing
    expect(needGroup(act('a', { kind: 'answer_prompt', answerFrom: 'someone_else' }))).toBe('prompt');
    expect(needGroup(act('a', { answerFrom: 'legal' as CockpitAction['answerFrom'] }))).toBe('decide');
    // An agent's own words say nothing
    expect(needGroup(act('a', { title: 'Get approval of Ann', detail: 'someone_else' }))).toBe('decide');
  });

  it('hold every row once, in the order it had, and the first row stays first', () => {
    const rows = [act('d1'), act('p1', { kind: 'answer_prompt' }), act('s1', { answerFrom: 'someone_else' }), act('d2'), act('y1', { kind: 'live_check' }), act('p2', { kind: 'answer_prompt' })].map(action => ({ action, word: actionWord(action) }));
    const groups = needGroups(rows);
    expect(groups.map(g => [g.title, g.needs.map(n => n.action.id)])).toEqual([
      ['Decide', ['d1', 'd2']], ['Answer a prompt', ['p1', 'p2']], ["Get someone's approval", ['s1']], ['Do it yourself', ['y1']],
    ]);
    expect(groups.flatMap(g => g.needs)).toHaveLength(rows.length);
    expect(needGroups([])).toEqual([]);
  });
});

describe('needsList', () => {
  const held: CockpitAction = { id: 'held:h', title: 'unsent', kind: 'human_wait', derived: 'held', where: { session: 'h' }, since: 1 };
  const prompt: CockpitAction = { id: 'prompt:p', title: 'asks', kind: 'answer_prompt', derived: 'prompt', where: { session: 'p' }, since: 5 };
  const wait: CockpitAction = { id: 'wait:w', title: 'waits for you', kind: 'human_wait', derived: 'wait', where: { session: 'w' }, since: 2, detail: 'the key' };

  it('ranks a prompt, an unsent line and a late wait over what a session published, and a done report under Done', () => {
    const list = needsList(cockpit(decision('q', 'a', { live: { reportOpen: true } }), wait, held, prompt), [session('a', asks), session('h'), session('p', permission), session('w'), session('d', doneReport)]);
    expect(list.needs.map(n => n.action.id)).toEqual(['prompt:p', 'held:h', 'wait:w', 'q']);
    expect(list.needs[0].action.detail).toBe('May I use Bash?');
    expect(list.done.map(h => h.id)).toEqual(['d']);
    expect(list.behind).toEqual([]);
  });

  it('takes the rows and what counts from the service, whatever the marks say (MCR-724)', () => {
    const rows: CockpitRow[] = [
      { ...decision('old', 'a', { ownerTyped: 9 }), waits: false },
      { ...decision('card', 'b', { ownerTyped: 9 }), waits: true, asker: 'b' },
      { id: 'report:gone:4', title: 'It ended with an open report for you', kind: 'report', derived: 'report', where: { session: 'gone' }, since: 4, waits: true, endedReport: 'gone' },
      { ...prompt, waits: true, work: 'A message waits' },
    ];
    const list = needsList({ ...cockpit(decision('not a row', 'a')), rows }, [session('a', asks), session('b', asks), session('gone', asks, { exit }), session('p', permission)]);
    expect(list.needs.map(n => [n.action.id, n.ended?.id, n.asker?.id])).toEqual([['prompt:p', undefined, undefined], ['report:gone:4', 'gone', undefined], ['card', undefined, 'b']]);
    expect(list.needs[0].action.detail).toBe('May I use Bash?');
    expect(list.behind.map(a => a.id)).toEqual(['old']);
    expect(needsCount(list)).toBe(3);
  });

  it('rests on the sessions\' own marks while the cockpit is not read', () => {
    expect(ids(null, [session('p', permission), session('a', asks), session('d', doneReport)]).sort()).toEqual(['mark:a', 'mark:p']);
  });
});

it('counts the offer of an auto-mode root as one more, and only while its setting is on (MCR-703)', () => {
  const offered: Cockpit = { ...cockpit(decision('d', 'a')), rootOffer: { session: 'a', at: 3 } };
  const on = needsList(offered, [session('a')], true);
  expect(on.offer).toEqual({ session: 'a', at: 3 });
  expect(on.needs.map(n => n.action.id)).toEqual(['d']);
  expect(needsCount(on)).toBe(2);
  const off = needsList(offered, [session('a')]);
  expect(off.offer).toBeNull();
  expect(needsCount(off)).toBe(1);
  expect(needsList({ ...offered, rootOffer: null }, [], true).offer).toBeNull();
  expect(needsList(null, [], true).offer).toBeNull();
});

it('counts each prepared work manifest as one more, and none from an earlier service (MCR-822)', () => {
  const drafts = [{ id: 'u1', by: 'Lead', session: 'a', reference: 'MCR-1', at: 3 }, { id: 'u2', by: 'Lead', session: null, reference: 'MCR-2', at: 4 }];
  const list = needsList({ ...cockpit(decision('d', 'a')), drafts }, [session('a')]);
  expect(list.drafts).toEqual(drafts);
  expect(needsCount(list)).toBe(3);
  expect(needsList(cockpit(), []).drafts).toEqual([]);
  expect(needsList(null, []).drafts).toEqual([]);
});

it('changes the key of the extra read with a mark, its time or the session\'s end, and with nothing else', () => {
  const key = marksKey([session('a', asks), session('b')]);
  expect(marksKey([session('a', asks, { title: 'new', lastOutput: 9 }), session('b'), session('c')])).toBe(key);
  expect(marksKey([session('a', { ...asks, since: 8 }), session('b')])).not.toBe(key);
  expect(marksKey([session('a', asks, { exit }), session('b')])).not.toBe(key);
  expect(marksKey([session('a'), session('b')])).not.toBe(key);
});

it('drops the words the list\'s heading says already', () => {
  expect(markText('Needs you: Which way?')).toBe('Which way?');
  expect(markText('Done: built')).toBe('built');
  expect(markText('Claude is waiting')).toBe('Claude is waiting');
});
