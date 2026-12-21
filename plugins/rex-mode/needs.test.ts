// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import type { Hosted } from '@agent-mcr/host';
import { asksOperator, noticeText } from './liveRow';

const session = (harness: Record<string, unknown>, extra: Partial<Hosted> = {}): Hosted =>
  ({ id: 's', cwd: '/p', argv: [], started: 0, meta: {}, exit: null, ...extra, harness: { state: 'working', ...harness } }) as unknown as Hosted;

describe('asksOperator: what rex-mode counts as "need you"', () => {
  it('counts a prompt in the terminal, its own or a subagent of it, and a needs_human ask', () => {
    expect(asksOperator(session({ state: 'waiting', attention: { kind: 'permission', text: 'Allow Bash?', since: 1 } }))).toBe(true);
    // A Claude subagent's prompt waits in this same terminal: the harness marks it `child`, and only here can it be answered
    expect(asksOperator(session({ state: 'waiting', attention: { kind: 'permission', text: 'A subagent asks', since: 1, child: true } }))).toBe(true);
    expect(asksOperator(session({ state: 'idle', attention: { kind: 'assessment', report: 'needs_human', text: 'Pick one', since: 1 } }))).toBe(true);
  });

  it('does not count notices, done reports or traffic between agents', () => {
    const notice = session({ state: 'idle', attention: { kind: 'assessment', text: 'A notice was not taken', since: 1 } });
    expect(asksOperator(notice)).toBe(false);
    expect(noticeText(notice)).toBe('A notice was not taken');
    expect(asksOperator(session({ state: 'idle', attention: { kind: 'assessment', report: 'done', text: 'Shipped', since: 1 } }))).toBe(false);
    expect(asksOperator(session({ state: 'idle', attention: { kind: 'notification', text: 'Turn ended', since: 1 } }))).toBe(false);
    expect(asksOperator(session({ state: 'working' }, { unread: 3, openTasks: 2 }))).toBe(false);
  });

  it('counts an ended session only while it holds an open needs_human report', () => {
    const exit = { code: 0, signal: null, at: 1 };
    expect(asksOperator(session({ state: 'exited', attention: { kind: 'assessment', report: 'needs_human', text: 'Decide', since: 1 } }, { exit } as Partial<Hosted>))).toBe(true);
    expect(asksOperator(session({ state: 'exited', attention: { kind: 'assessment', report: 'done', text: 'Done', since: 1 } }, { exit } as Partial<Hosted>))).toBe(false);
    expect(asksOperator(session({ state: 'exited', attention: { kind: 'permission', text: 'Allow?', since: 1 } }, { exit } as Partial<Hosted>))).toBe(false);
  });
});
