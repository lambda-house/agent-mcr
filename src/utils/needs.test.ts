import { describe, expect, it } from 'vitest';
import { actionWord, attentionLevel, marksKey, markText, needsList } from './needs';
import type { Cockpit, CockpitAction, Hosted } from './harness';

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
});

describe('needsList', () => {
  const held: CockpitAction = { id: 'held:h', title: 'unsent', kind: 'human_wait', derived: 'held', where: { session: 'h' }, since: 1 };
  const prompt: CockpitAction = { id: 'prompt:p', title: 'asks', kind: 'answer_prompt', derived: 'prompt', where: { session: 'p' }, since: 5 };
  const wait: CockpitAction = { id: 'wait:w', title: 'waits for you', kind: 'human_wait', derived: 'wait', where: { session: 'w' }, since: 2, detail: 'the key' };

  it('ranks a prompt, an unsent line and a late wait over what a session published, and a done report under Done', () => {
    const list = needsList(cockpit(decision('q', 'a'), wait, held, prompt), [session('a', asks), session('h'), session('p', permission), session('w'), session('d', doneReport)]);
    expect(list.needs.map(n => n.action.id)).toEqual(['prompt:p', 'held:h', 'wait:w', 'q']);
    expect(list.needs[0].action.detail).toBe('May I use Bash?');
    expect(list.done.map(h => h.id)).toEqual(['d']);
    expect(list.behind).toEqual([]);
  });

  it('holds the open report of an ended session, also as the only item, and says which session it was', () => {
    const gone = session('gone', { ...asks, text: 'Needs you: the key is gone' }, { exit });
    const { needs, done } = needsList(cockpit(), [gone]);
    expect(needs).toHaveLength(1);
    expect(needs[0]).toMatchObject({ word: 'Decide', ended: gone, action: { id: 'report:gone:4', derived: 'report', detail: 'the key is gone' } });
    expect(done).toEqual([]);
    // Nothing in it can be clicked into a placement: no publisher, no options, no line
    expect(needs[0].action.by).toBeUndefined();
    expect(needs[0].action.options).toBeUndefined();
  });

  describe('with an ended session that left a question and its report', () => {
    const gone = session('gone', asks, { exit });
    const rows = (c: Cockpit, hosted: Hosted[]) => needsList(c, hosted).needs.map(n => [n.action.id, n.ended?.id]);
    const asked = (id: string, over: Partial<CockpitAction> = {}) => decision(id, 'gone', { title: 'Which way?', ...over });

    it('has one row, the question\'s card, also when its answer goes to a session that runs', () => {
      const list = needsList(cockpit(asked('q', { sessionEnded: true })), [gone]);
      expect(list.needs).toEqual([{ action: asked('q', { sessionEnded: true }), word: 'Decide', ended: gone }]);
      expect(list.behind).toEqual([]);
      expect(rows(cockpit(asked('q', { where: { session: 'b' } })), [gone, session('b')])).toEqual([['q', 'gone']]);
      expect(rows(cockpit(asked('q', { where: { session: 'b' }, ownerTyped: 9 })), [gone, session('b')])).toEqual([['q', 'gone']]);
    });

    it('keeps the question once the report was seen: counted while it still awaits, else apart', () => {
      const seen = session('gone', null, { exit });
      const past = needsList(cockpit(asked('q', { sessionEnded: true })), [seen]);
      expect([past.needs, past.behind.map(a => a.id)]).toEqual([[], ['q']]);
      expect(rows(cockpit(asked('q', { where: { session: 'b' } })), [seen, session('b')])).toEqual([['q', undefined]]);
    });

    it('has two rows when they ask different things, or when another session asked the question', () => {
      expect(rows(cockpit(asked('q', { title: 'Which host?', where: { session: 'b' }, live: { reportOpen: true } })), [gone, session('b')])).toEqual([['report:gone:4', 'gone'], ['q', undefined]]);
      expect(rows(cockpit(decision('q', 'b', { title: 'Which way?' })), [gone, session('b')])).toEqual([['report:gone:4', 'gone'], ['q', undefined]]);
    });

    it('puts a report on one card only, the one that names it, at the rank a report has', () => {
      const other = decision('first', 'b', { urgency: 'now', since: 1 });
      const c = cockpit(other, asked('q1', { where: { session: 'b' }, live: { reportOpen: false } }), asked('q2', { where: { session: 'b' }, live: { reportOpen: true } }));
      expect(rows(c, [gone, session('b')])).toEqual([['q2', 'gone'], ['first', undefined], ['q1', undefined]]);
    });

    it('never puts two reports on one card of the Supervisor\'s part', () => {
      const past = (id: string) => session(id, asks, { exit, meta: { profile: 'claude', role: 'supervisor' } });
      expect(rows(cockpit(decision('q', 'supervisor', { title: 'Which way?' })), [past('s1'), past('s2')]).sort()).toEqual([['q', 's1'], ['report:s2:4', 's2']]);
    });
  });

  it('keeps what the person typed for already apart, and never counts it', () => {
    const list = needsList(cockpit(decision('old', 'a', { ownerTyped: 9 }), decision('open', 'a')), [session('a')]);
    expect(list.needs.map(n => n.action.id)).toEqual(['open']);
    expect(list.behind.map(a => a.id)).toEqual(['old']);
  });

  it('shows each thing once: a mark the cockpit has a row for adds none, one it has no row for does', () => {
    expect(ids(cockpit(prompt, decision('q', 'a')), [session('p', permission), session('a', asks)])).toEqual(['prompt:p', 'q']);
    expect(ids(cockpit(), [session('u', { kind: 'assessment', text: 'A notice was not taken', since: 3 } as Mark)])).toEqual(['mark:u']);
  });

  it('rests on the sessions\' own marks while the cockpit is not read', () => {
    expect(ids(null, [session('p', permission), session('a', asks), session('d', doneReport)]).sort()).toEqual(['mark:a', 'mark:p']);
  });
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
