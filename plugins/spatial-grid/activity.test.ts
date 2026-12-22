import { describe, expect, it } from 'vitest';
import { describeAction, recentActions } from './activity';

const tool = (name: string, input: unknown) => ({ kind: 'tool', tool: name, text: JSON.stringify(input) });

describe('agent actions from its transcript', () => {
  it.each([
    ['Bash', { command: 'npx vitest run\n  plugins' }, 'Running tests'],
    ['Bash', { command: 'npm test' }, 'Running tests'],
    ['Bash', { command: 'cd src-tauri && cargo test' }, 'Running tests'],
    ['Bash', { command: 'python3 -m pytest -q' }, 'Running tests'],
    ['Bash', { command: 'npm run build' }, 'Building'],
    ['Bash', { command: 'git status' }, 'Running a command'],
    ['Edit', { file_path: '/w/spatial-grid/gridParts.tsx', old_string: 'a' }, 'Editing gridParts.tsx'],
    ['apply_patch', { input: '*** Begin Patch\n*** Update File: src/a.rs\n' }, 'Editing a.rs'],
    ['Read', { file_path: '/w/harness.rs' }, 'Reading harness.rs'],
    ['Grep', { pattern: 'needsYou', path: 'src' }, 'Searching the code'],
    ['WebSearch', { query: 'x' }, 'Searching the web'],
    ['WebFetch', { url: 'https://x' }, 'Reading a web page'],
    ['mcp__mcr__report', { kind: 'done' }, 'Working with an agent'],
    ['mcp__agent-mcr-supervisor__task_assign', {}, 'Working with an agent'],
    ['mcp__supervisor__task_assign', {}, 'Working with an agent'],
    ['mcp__mcr-memory__recall', {}, 'Using its memory'],
    ['mcp__teob-memory__remember', {}, 'Using its memory'],
    ['mcp__figma__use_figma', {}, 'Using Figma'],
    ['mcp__claude_ai_Atlassian_MCP__getJiraIssue', {}, 'Using Atlassian'],
    ['SomethingElse', {}, null],
  ])('says %s %j in plain words', (name, input, words) => {
    expect(describeAction(tool(name, input))).toBe(words);
  });

  it('reads Codex, whose arguments are a JSON string and command a list', () => {
    expect(describeAction({ kind: 'tool', tool: 'shell', text: JSON.stringify(JSON.stringify({ command: ['bash', '-lc', 'npm test'] })) })).toBe('Running tests');
    expect(describeAction({ kind: 'result', tool: null, text: 'ok' })).toBeNull();
  });

  it('keeps the latest calls, newest first', () => {
    const events = [tool('Read', { file_path: '/a.ts' }), { kind: 'result', tool: null, text: '' }, tool('Edit', { file_path: '/b.ts' }), tool('Bash', { command: 'npm test' })];
    expect(recentActions(events, 2)).toEqual(['Running tests', 'Editing b.ts']);
  });

  it('keeps to the turn that runs now: nothing from before the newest user message', () => {
    const push = tool('Bash', { command: 'git push origin main' });
    const user = { kind: 'user', tool: null, text: 'Now the docs' };
    expect(recentActions([push, user])).toEqual([]);
    expect(recentActions([push, user, { kind: 'assistant', tool: null, text: 'Reading' }, tool('Read', { file_path: '/a.md' })])).toEqual(['Reading a.md']);
  });

  it('leaves out what is not newer than the end of the last turn, while the index has no new message yet', () => {
    const at = (iso: string, file: string) => ({ ...tool('Read', { file_path: file }), at: iso });
    const events = [at('2026-12-22T10:00:00Z', 'old'), at('2026-12-22T10:00:09Z', 'new')];
    expect(recentActions(events, 4, Date.parse('2026-12-22T10:00:05Z'))).toEqual(['Reading new']);
    expect(recentActions(events, 4, Date.parse('2026-12-22T10:00:10Z'))).toEqual([]);
  });
});
