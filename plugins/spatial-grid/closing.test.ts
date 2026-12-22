// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import type { Hosted } from '@agent-mcr/host';
import { asksFirst, stakes } from './closing';

const idle = (harness: object = {}, extra: object = {}): Hosted =>
  ({ id: 'a', cwd: '/p', argv: [], started: 0, meta: { profile: 'claude' }, harness: { profile: 'claude', state: 'idle', since: 1, ...harness }, ...extra }) as unknown as Hosted;

describe('what closing would lose', () => {
  it('is nothing for an idle or ended session with nothing in flight', () => {
    expect(asksFirst(idle())).toBe(false);
    expect(asksFirst(idle({ attention: { kind: 'notification', report: 'done', since: 1, text: 'Done: x' } }))).toBe(false);
    expect(asksFirst(idle({ draft: true }, { exit: { code: 0, at: 1 }, openTasks: 1 }), 2)).toBe(false);
  });

  it.each([
    ['running executors', idle(), 3, '3 of its agents are still running.'],
    ['an open needs_human', idle({ attention: { kind: 'assessment', report: 'needs_human', since: 1, text: 'x' } }), 0, 'It is waiting for your answer.'],
    ['an active subagent', idle({}, { subagents: [{ id: 's' }] }), 0, '1 subagent is still running.'],
    ['an open task', idle({}, { openTasks: 1 }), 0, 'It has 1 open task.'],
    ['a registered wait', idle({}, { waits: [{ on: 'CI' }] }), 0, 'It waits for CI.'],
    ['an unsent line', idle({ draft: true }), 0, 'You have an unsent line in it.'],
  ])('asks about %s', (_, h, executors, said) => {
    expect(stakes(h, executors)[0]).toBe(said);
    expect(asksFirst(h, executors)).toBe(true);
  });
});
