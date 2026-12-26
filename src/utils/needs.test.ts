import { describe, expect, it } from 'vitest';
import { actionWord, attentionLevel, marksKey, markText, needGroup, needGroups, needsCount, needsList } from './needs';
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

  it('gives a repeated report its first time and its count, and an ended one still the time a click names', () => {
    const mark: Mark = { ...asks, since: 40, first: 3, repeats: 2, answerFrom: 'someone_else' };
    // Published in between: the item asked first keeps its place before it
    const list = needsList(cockpit(), [session('b', { ...asks, since: 10 }), session('a', mark)]);
    expect(list.needs.map(n => [n.action.id, n.action.since, n.action.repeats, n.action.answerFrom, n.word])).toEqual([['mark:a', 3, 2, 'someone_else', 'Unblock'], ['mark:b', 10, undefined, undefined, 'Decide']]);
    const past = needsList(cockpit(), [session('a', mark, { exit })]).needs[0];
    expect([past.action.id, past.action.since, past.ended?.harness?.attention?.since]).toEqual(['report:a:40', 3, 40]);
    // Asked again: the cockpit is read again at once
    expect(marksKey([session('a', mark)])).not.toBe(marksKey([session('a', { ...mark, since: 50, repeats: 3 })]));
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
    expect(ids(cockpit(prompt, decision('q', 'a', { live: { reportOpen: true } })), [session('p', permission), session('a', asks)])).toEqual(['prompt:p', 'q']);
    expect(ids(cockpit(), [session('u', { kind: 'assessment', text: 'A notice was not taken', since: 3 } as Mark)])).toEqual(['mark:u']);
  });

  // The rule the number rests on: every session whose mark is at `act` has at least one counted row
  describe('whatever the cockpit says of it, counts every session that waits', () => {
    const askers = ['runs', 'supervisor', 'ended'] as const;
    const targets = ['itself', 'runs', 'ended', 'typed in'] as const;
    /** `cited`: the card names the report, so the service gives the report no row of its own; `withdrawn`: there was one */
    const cards = ['none', 'same words, cited', 'other words, cited', 'other words', 'withdrawn'] as const;
    /** `older`: the cockpit was read before the report was made; the session list is newer */
    const reads = ['fresh', 'older'] as const;
    type Case = { asker: typeof askers[number]; target: typeof targets[number]; card: typeof cards[number]; read: typeof reads[number] };
    const cases: Case[] = askers.flatMap(asker => targets.flatMap(target => cards.flatMap(card => reads.map(read => ({ asker, target, card, read })))));
    /** One asker with an open report, as the service would tell it, and how many rows its matters make */
    const build = (c: Case, n: number, supervisor?: string) => {
      const asker = `asker${n}`; const worker = `worker${n}`;
      const gone = c.asker === 'ended';
      const hosted = [session(asker, { ...asks, text: `Needs you: Which way ${n}?` }, { exit: gone ? exit : null, ...(c.asker === 'supervisor' ? { meta: { profile: 'claude', role: 'supervisor' } } : {}) })];
      if (supervisor) hosted[0].harness!.supervisor = supervisor;
      if (c.target !== 'itself') hosted.push(session(worker, null, { exit: c.target === 'ended' ? exit : null }));
      const cited = c.card.endsWith('cited');
      const stamps = (c.target === 'itself' ? gone : c.target === 'ended') ? { sessionEnded: true } : c.target === 'typed in' ? { ownerTyped: 9 } : {};
      const actions: CockpitAction[] = [];
      if (c.card !== 'none' && c.card !== 'withdrawn') actions.push(decision(`q${n}`, c.asker === 'supervisor' ? 'supervisor' : asker, {
        title: c.card.startsWith('same') ? `Which way ${n}?` : `Which host ${n}?`, where: { session: c.target === 'itself' ? asker : worker }, ...stamps,
        ...(cited ? { source: [`r${n}`], live: { reportOpen: c.read === 'fresh' } } : {}),
      }));
      if (!gone && !cited && c.read === 'fresh') actions.push({ id: `report:r${n}`, title: 'needs you', kind: 'report', derived: 'report', where: { session: asker }, since: 4, source: [`r${n}`] });
      // A standing card in other words is a matter of its own, unless it is what a running session's open report became
      const other = c.card.startsWith('other') && !Object.keys(stamps).length && !(cited && !gone && c.read === 'fresh');
      return { hosted, actions, rows: other ? 2 : 1 };
    };
    const name = (c: Case) => Object.values(c).join(' / ');

    it.each(cases.map(c => [name(c), c] as const))('%s: each matter once', (_, c) => {
      const { hosted, actions, rows } = build(c, 1);
      const list = needsList(cockpit(...actions), hosted);
      expect(list.needs).toHaveLength(rows);
      expect(list.needs.length + list.behind.length).toBeGreaterThanOrEqual(actions.length);
      // A row leads to the session that waits: it is about it, or asked by it, or says whose report it holds
      expect(list.needs.some(n => n.action.where?.session === 'asker1' || n.action.by === 'asker1' || n.action.by === 'supervisor')).toBe(true);
      // Behind, with the report open: the row says whose it is, and "Mark as seen" (`ended`) is for an ended one alone
      for (const n of list.needs) expect(!!(n.asker || n.ended)).toBe(c.asker === 'ended' ? !!n.action.derived || n.action.title === 'Which way 1?' : !n.action.derived && (!!n.action.ownerTyped || !!n.action.sessionEnded));
      expect(list.needs.some(n => n.asker?.exit || (n.ended && !n.ended.exit))).toBe(false);
    });

    it('also beside any other session that waits, whichever of the two is above', () => {
      for (const a of cases) for (const b of cases.filter(x => x.asker !== 'supervisor')) for (const [up, down] of [[undefined, undefined], ['asker2', undefined], [undefined, 'asker1']]) {
        const one = build(a, 1, up); const two = build(b, 2, down);
        const list = needsList(cockpit(...one.actions, ...two.actions), [...one.hosted, ...two.hosted]);
        const where = `${name(a)} + ${name(b)}, above: ${up ?? down ?? 'none'}`;
        expect(list.needs.length, where).toBeGreaterThanOrEqual(one.rows + two.rows);
        if (!up && !down && a.asker !== 'supervisor') expect(list.needs.length, where).toBe(one.rows + two.rows);
      }
    });

    it('once when a lead puts its worker\'s question to the person in its own words', () => {
      const lead = session('lead'); const worker = session('worker', asks); worker.harness!.supervisor = 'lead';
      const relay = (over: Partial<CockpitAction> = {}) => cockpit(decision('q', 'lead', { title: 'The worker asks which way', where: { session: 'worker' }, source: ['r1', 'MCR-95'], live: { reportOpen: true }, ...over }));
      expect(ids(relay(), [lead, worker])).toEqual(['q']);
      expect(ids(relay({ ownerTyped: 9 }), [lead, worker])).toEqual(['mark:worker']);
      // The lead asked with a report too, and its question cites both
      const asking = session('lead', { ...asks, text: 'Needs you: The worker asks which way' });
      expect(ids(relay({ source: ['r1', 'r2'] }), [asking, worker])).toEqual(['q']);
      // It cites one report and two could be meant: one row too many, never one too few
      const second = session('second', asks); second.harness!.supervisor = 'lead';
      expect(ids(relay(), [lead, worker, second]).sort()).toEqual(['mark:second', 'mark:worker', 'q']);
    });

    it('for a prompt, a late wait and a notice that was not taken too', () => {
      const plain: Mark = { kind: 'assessment', text: 'It waits past its time', since: 3 };
      const merged = (live: CockpitAction['live'], over: Partial<CockpitAction> = {}) => cockpit(decision('q', 'a', { where: { session: 'a' }, live, ...over }));
      expect(ids(merged({ prompt: 5 }), [session('a', permission)])).toEqual(['q']);
      expect(ids(merged({ held: 5 }), [session('a', permission)])).toEqual(['mark:a', 'q']);
      expect(ids(merged({ prompt: 5 }, { ownerTyped: 9 }), [session('a', permission)])).toEqual(['mark:a']);
      expect(ids(merged({ held: 5 }), [session('a', plain)])).toEqual(['q']);
      expect(ids(merged({ held: 5 }, { ownerTyped: 9 }), [session('a', plain)])).toEqual(['mark:a']);
      expect(ids(merged({ reportOpen: true }), [session('a', plain)])).toEqual(['mark:a', 'q']);
    });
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
