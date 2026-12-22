// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import type { Hosted } from '@agent-mcr/host';
import { asksOperator, canMarkSeen, noticeText } from './liveRow';

const session = (harness: Record<string, unknown>, extra: Partial<Hosted> = {}): Hosted =>
  ({ id: 's', cwd: '/p', argv: [], started: 0, meta: {}, exit: null, ...extra, harness: { state: 'working', ...harness } }) as unknown as Hosted;

describe('asksOperator: what Spatial Grid Mode counts as "need you"', () => {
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
    // The harness's own mark: a task or message notice waits at the input box, nobody asked a question
    const queued = session({ state: 'idle', attention: { kind: 'permission', text: 'A task or a message notice waits for it', since: 1, own: true } });
    expect(asksOperator(queued)).toBe(false);
    expect(noticeText(queued)).toBe('A task or a message notice waits for it');
    // A waiting state with no prompt on record asks nothing
    expect(asksOperator(session({ state: 'waiting' }))).toBe(false);
  });

  it('counts an ended session only while it holds an open needs_human report', () => {
    const exit = { code: 0, signal: null, at: 1 };
    expect(asksOperator(session({ state: 'exited', attention: { kind: 'assessment', report: 'needs_human', text: 'Decide', since: 1 } }, { exit } as Partial<Hosted>))).toBe(true);
    expect(asksOperator(session({ state: 'exited', attention: { kind: 'assessment', report: 'done', text: 'Done', since: 1 } }, { exit } as Partial<Hosted>))).toBe(false);
    expect(asksOperator(session({ state: 'exited', attention: { kind: 'permission', text: 'Allow?', since: 1 } }, { exit } as Partial<Hosted>))).toBe(false);
  });

  it('counts an open plan approval and drops each need once it is answered or the agent moves on', () => {
    const plan = session({ state: 'waiting', attention: { kind: 'permission', text: 'It asks you to approve its plan', since: 1, plan: true, ahead: true } });
    expect(asksOperator(plan)).toBe(true);
    // Answered: the harness takes the mark away and the agent works again
    expect(asksOperator(session({ state: 'working', attention: null }))).toBe(false);
    // A needs_human ask stands while the agent stays stopped for it
    const asked = { kind: 'assessment', report: 'needs_human', text: 'Pick one', since: 1 };
    expect(asksOperator(session({ state: 'idle', attention: asked }))).toBe(true);
    expect(asksOperator(session({ state: 'waiting', attention: asked }))).toBe(true);
    // A message or task notice the harness typed set it working again: the mark outlives that prompt, the need does not
    expect(asksOperator(session({ state: 'working', attention: asked }, { unread: 1 }))).toBe(false);
    // Closed by the agent, or answered by the operator typing: no mark, no need
    expect(asksOperator(session({ state: 'idle', attention: null }))).toBe(false);
  });

  it('never counts a session for unread agent messages or a done report alone', () => {
    expect(asksOperator(session({ state: 'idle', attention: null }, { unread: 4 }))).toBe(false);
    expect(asksOperator(session({ state: 'waiting', attention: null }, { unread: 1, openTasks: 1 }))).toBe(false);
    expect(asksOperator(session({ state: 'idle', attention: { kind: 'notification', report: 'done', text: 'Merged', since: 1 } }, { unread: 2 }))).toBe(false);
    expect(asksOperator(session({ state: 'idle', attention: { kind: 'assessment', report: 'status', text: 'Halfway', since: 1 } }))).toBe(false);
    expect(asksOperator(session({ state: 'idle', attention: { kind: 'assessment', untaken: 'notice', text: 'A notice was not taken', since: 1 } }))).toBe(false);
  });

  it('offers "Mark seen" only for an ended session\'s open ask, never for a live prompt, ask or plan', () => {
    const exit = { code: 0, signal: null, at: 1 };
    const ask = { kind: 'assessment', report: 'needs_human', text: 'Pick one', since: 7 };
    expect(canMarkSeen(session({ state: 'waiting', attention: { kind: 'permission', text: 'Allow?', since: 1 } }))).toBe(false);
    expect(canMarkSeen(session({ state: 'waiting', attention: { kind: 'permission', text: 'Plan', since: 1, plan: true, ahead: true } }))).toBe(false);
    expect(canMarkSeen(session({ state: 'idle', attention: ask }))).toBe(false);
    expect(canMarkSeen(session({ state: 'exited', attention: ask }, { exit } as Partial<Hosted>))).toBe(true);
    expect(canMarkSeen(session({ state: 'exited', attention: { kind: 'assessment', report: 'done', text: 'Done', since: 1 } }, { exit } as Partial<Hosted>))).toBe(false);
  });
});
