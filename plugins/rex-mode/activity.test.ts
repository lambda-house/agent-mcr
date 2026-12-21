import { describe, expect, it } from 'vitest';
import { describeAction, recentActions } from './activity';

const tool = (name: string, input: unknown) => ({ kind: 'tool', tool: name, text: JSON.stringify(input) });

describe('agent actions from its transcript', () => {
  it('reads one tool call as a short line', () => {
    expect(describeAction(tool('Edit', { file_path: '/w/plugins/rex-mode/gridParts.tsx', old_string: 'a' }))).toBe('Edit gridParts.tsx');
    expect(describeAction(tool('Bash', { command: 'npx vitest run\n  plugins/rex-mode' }))).toBe('Bash npx vitest run plugins/rex-mode');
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
});
