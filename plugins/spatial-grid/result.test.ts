// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import type { Hosted } from '@agent-mcr/host';
import { advance, readRecords, resultLines, resultOf } from './result';
import { flattenActiveSessions } from './projects';

const session = (harness: object, extra: object = {}): Hosted =>
  ({ id: 'a', cwd: '/p', argv: [], started: 0, meta: { profile: 'claude' }, harness: { profile: 'claude', since: 10, ...harness }, ...extra }) as unknown as Hosted;
const done = { kind: 'notification', report: 'done', since: 20, text: 'Done: Totals include tax.' };

describe('the lines a finished card shows', () => {
  it('skips headings, code, tables, "Done:" and lines that only lead in', () => {
    const text = '# Report\n\nUnderstood:\n\nHere is what changed:\n\n```sh\nnpm test\n```\n| a | b |\n|---|---|\nDone: **Totals** now include [tax](x).\n- All 40 tests pass.';
    expect(resultLines(text)).toBe('Totals now include tax. All 40 tests pass.');
  });
  it('falls back to the first line, and cuts a long one', () => {
    expect(resultLines('## Summary\n')).toBe('Summary');
    expect(resultLines('word '.repeat(100))).toHaveLength(200);
  });
});

describe('a finished agent', () => {
  it('drops a kept record of another shape instead of throwing', () => {
    localStorage.setItem('spatial-grid.results', JSON.stringify({ a: null, b: { report: {} }, c: 'x', d: { seen: 'y' }, e: { seen: 3 } }));
    expect(readRecords()).toEqual({ e: { seen: 3 } });
    localStorage.setItem('spatial-grid.results', 'null');
    expect(readRecords()).toEqual({});
  });

  it('is done only with a done report, which is remembered once its mark is gone, until a new turn', () => {
    const reported = session({ state: 'idle', lastMessageAt: 30, lastMessage: 'Bye.', attention: done });
    let records = advance({}, [reported]);
    const seen = session({ state: 'idle', lastMessageAt: 30, lastMessage: 'Bye.' });
    records = advance(records, [seen]);
    expect(resultOf(seen, records.a)).toMatchObject({ outcome: 'done', short: 'Totals include tax.', fresh: true });
    expect(resultOf(seen, records.a)!.full).toBe('Totals include tax.\n\n---\n\n**Last message**\n\nBye.');
    expect(resultOf(seen, JSON.parse(JSON.stringify({ ...records.a, seen: 30 })))!.fresh).toBe(false);

    records = advance(records, [session({ state: 'working', since: 40 })]);
    const next = session({ state: 'idle', lastMessageAt: 50, lastMessage: 'Waiting on CI.' });
    expect(resultOf(next, advance(records, [next]).a)).toMatchObject({ outcome: 'stopped', fresh: true });
  });

  it('that crashed stays on the grid; a clean exit and a hangup do not', () => {
    const exit = (code: number, signal: string | null = null) => session({ state: 'idle' }, { exit: { code, signal, at: 1 } });
    expect(flattenActiveSessions([exit(1)], [])).toHaveLength(1);
    // A terminal goes whatever its code, unless its close was refused and its card still says why
    const terminal = { ...exit(1), harness: undefined, meta: { profile: 'shell' } };
    expect(flattenActiveSessions([terminal], [])).toHaveLength(0);
    expect(flattenActiveSessions([terminal], [], new Set(['a']))).toHaveLength(1);
    expect(flattenActiveSessions([exit(0)], [])).toHaveLength(0);
    expect(flattenActiveSessions([exit(129)], [])).toHaveLength(0);
  });
});
