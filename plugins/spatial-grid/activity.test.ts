import { describe, expect, it } from 'vitest';
import { describeAction, recentActions } from './activity';

const tool = (name: string, input: unknown) => ({ kind: 'tool', tool: name, text: JSON.stringify(input) });

describe('agent actions from its transcript', () => {
  it('reads one tool call as a short line', () => {
    expect(describeAction(tool('Edit', { file_path: '/w/plugins/spatial-grid/gridParts.tsx', old_string: 'a' }))).toBe('Edit gridParts.tsx');
    expect(describeAction(tool('Bash', { command: 'npx vitest run\n  plugins/spatial-grid' }))).toBe('Bash npx vitest run plugins/spatial-grid');
    expect(describeAction(tool('Grep', { pattern: 'needsYou', path: 'src' }))).toBe('Grep needsYou');
    expect(describeAction(tool('mcp__mcr__report', { kind: 'done' }))).toBe('mcr · report');
    // Codex: its arguments are a JSON string, its command a list
    expect(describeAction({ kind: 'tool', tool: 'shell', text: JSON.stringify(JSON.stringify({ command: ['git', 'status'] })) })).toBe('shell git status');
    expect(describeAction({ kind: 'result', tool: null, text: 'ok' })).toBeNull();
    expect(describeAction(tool('Bash', { command: 'x'.repeat(200) }))!.length).toBe(80);
  });

  it('keeps the latest calls, newest first', () => {
    const events = [tool('Read', { file_path: '/a.ts' }), { kind: 'result', tool: null, text: '' }, tool('Edit', { file_path: '/b.ts' }), tool('Bash', { command: 'npm test' })];
    expect(recentActions(events, 2)).toEqual(['Bash npm test', 'Edit b.ts']);
  });

  it('keeps to the turn that runs now: nothing from before the newest user message', () => {
    const push = tool('Bash', { command: 'git push origin main' });
    const user = { kind: 'user', tool: null, text: 'Now the docs' };
    expect(recentActions([push, user])).toEqual([]);
    expect(recentActions([push, user, { kind: 'assistant', tool: null, text: 'Reading' }, tool('Read', { file_path: '/a.md' })])).toEqual(['Read a.md']);
  });

  it('leaves out what is not newer than the end of the last turn, while the index has no new message yet', () => {
    const at = (iso: string, command: string) => ({ ...tool('Bash', { command }), at: iso });
    const events = [at('2026-12-22T10:00:00Z', 'old'), at('2026-12-22T10:00:09Z', 'new')];
    expect(recentActions(events, 4, Date.parse('2026-12-22T10:00:05Z'))).toEqual(['Bash new']);
    expect(recentActions(events, 4, Date.parse('2026-12-22T10:00:10Z'))).toEqual([]);
  });
});
