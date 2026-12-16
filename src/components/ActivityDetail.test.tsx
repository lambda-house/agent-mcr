// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import type { Hosted } from '../utils/harness';
import { summary, timeline, type LiveEvent } from '../utils/liveConversation';
import { commandOutput, detail } from '../utils/activity';
import { LiveSession } from './LiveConversation';

vi.mock('@tauri-apps/api/core', async original => ({ ...await original<object>(), invoke: vi.fn() }));

function call(seq: number, tool: string | null, text: string, callId: string): LiveEvent {
  return { seq, tool, text, at: '', kind: tool ? 'tool' : 'result', truncated: false,
    fact: { callId, turnId: 't', explicitError: null, exitCode: null } };
}

const hostile = '<img src="file:///secret"><script>bad()</script>\u202e';
const patch = ['*** Begin Patch', '*** Update File: ../a', '@@', '-before', '+' + hostile, '*** End Patch'].join('\n');
const edit = JSON.stringify({ file_path: '../a', old_string: 'before', new_string: hostile });

it.each(['claude', 'codex'] as const)('expands inert %s activity with independent progress and a failed edit', async provider => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement('div');
  const root = createRoot(host);
  const claude = provider === 'claude';
  const cmd = (seq: number, id: string) => call(seq, claude ? 'Bash' : 'exec_command',
    JSON.stringify(claude ? { command: id } : { cmd: id }), id);
  const denied = call(5, null, 'denied', 'change');
  denied.fact!.explicitError = true;
  vi.mocked(invoke).mockReset().mockResolvedValue({
    sessionId: 'pty', id: 'a', provider, revision: 'r', reset: true, events: [
      cmd(1, 'one'), cmd(2, 'two'), call(3, claude ? 'Edit' : 'apply_patch', claude ? edit : patch, 'change'),
      call(4, null, '2%\r\x1b[2Kdone\r\n' + hostile, 'two'), denied,
      { ...call(6, null, 'first\nold\rnew', 'one'), truncated: true }, cmd(7, 'inspect'),
    ],
  });
  const session = { id: 'pty', harness: { profile: provider, agentSession: 'a' } } as Hosted;
  const click = async (label: string) => {
    await act(async () => host.querySelectorAll('button').forEach(b => {
      if (b.textContent?.includes(label) || b.getAttribute('aria-label') === label) b.click();
    }));
  };
  try {
    act(() => root.render(<LiveSession session={session} granted linked={false} places={new Map()} focusTerminal={vi.fn()}>
      {() => null}
    </LiveSession>));
    await click('Conversation');
    expect(host.textContent).toContain('failed · denied');
    expect(host.querySelector('section')).toBeNull();
    expect(host.textContent).toContain('No result shown · inspect');
    expect(host.textContent).toContain('1 command requested');
    await click('2 commands with a result');
    const sections = host.querySelectorAll('section');
    expect(sections[0].textContent).toContain('oneOutputfirst\nnew');
    expect(sections[0].textContent).toContain('Preview truncated');
    expect(sections[1].textContent).toContain('twoOutputdone\n<img');
    expect(sections[1].querySelector('pre')?.textContent).not.toContain('2%');
    sections[0].querySelector('summary')!.click();
    expect(sections[0].querySelector('details')!.open).toBe(false);
    expect(sections[1].querySelector('details')!.open).toBe(true);
    expect(sections[3].textContent).toContain('No matching result');
    expect(sections[2].textContent).toContain('Requested change');
    expect(sections[2].querySelector('.removed')?.textContent).toContain('-before');
    expect(sections[2].querySelector('.added')?.textContent).toContain('+<img');
    expect(host.textContent).toContain('\\u202e');
    expect(host.querySelector('img, a, script, iframe')).toBeNull();
    expect(invoke).toHaveBeenCalledTimes(1);
    await click('2 commands with a result');
    expect(host.querySelector('section')).toBeNull();
    expect(host.textContent).toContain('denied');
  } finally { act(() => root.unmount()); }
});

it('does not infer edits from tool output, shell scripts, namespaced calls or incomplete input', () => {
  const change = call(1, 'apply_patch', patch, 'p');
  expect(detail('codex', call(2, null, patch, 'p'))).toBeNull();
  expect(detail('claude', change)).toBeNull();
  expect(detail('codex', { ...change, fact: { ...change.fact!, namespace: 'other' } })).toBeNull();
  expect(detail('codex', call(1, 'exec_command', JSON.stringify({ cmd: patch }), 'p'))?.kind).toBe('command');
  expect(detail('codex', { ...change, truncated: true })?.kind).toBe('fallback');
  expect(detail('codex', { ...change, text: patch.slice(0, -1) })?.kind).toBe('fallback');
  expect(detail('claude', call(1, 'Write', edit, 'p'))?.kind).toBe('fallback');
  expect(detail('claude', call(1, 'Edit', '{}', 'p'))?.kind).toBe('fallback');
  expect(detail('claude', call(1, 'Edit', edit.replace('before', '\\n'.repeat(301)), 'p'))).toMatchObject({ reason: 'Diff exceeds 300 lines' });
});

it('limits redraws to one line, keeps Unicode and strips terminal links and styles', () => {
  expect(commandOutput('a\r\nb\r10%\r100%\r')).toBe('a\n100%');
  expect(commandOutput('🌱x\b\x1b[31mred\x1b[0m\x1b]8;;file:///x\x07link\x1b]8;;\x07')).toBe('🌱redlink');
});

it('uses the same provider, namespace and complete arguments for command summaries and details', () => {
  const cmd = call(1, 'exec_command', '{"cmd":"anything"}', '1');
  const label = (event: LiveEvent, provider: 'claude' | 'codex' = 'codex') => {
    const row = timeline([event])[0];
    if ('kind' in row) throw new Error('Expected activity');
    return summary(row, provider);
  };
  const foreign = { ...cmd, fact: { ...cmd.fact!, namespace: 'other' } };
  expect(detail('codex', foreign)).toBeNull();
  expect(label(foreign)).toBe('other.exec_command requested');
  expect(label(cmd, 'claude')).toBe('exec_command requested');
  expect(label({ ...cmd, fact: { ...cmd.fact!, namespace: 'functions' } })).toBe('1 command requested');
  for (const event of [{ ...cmd, fact: null }, { ...cmd, truncated: true }, { ...cmd, text: '{}' }]) {
    expect(label(event)).toBe('exec_command requested');
  }
  expect(label(call(1, 'Read', '{}', '1'), 'claude')).toBe('Read requested');
});

it.each(['A', 'B'])('shows every unmatched command when %s returns first and preserves redrawn evidence', async first => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement('div');
  const root = createRoot(host);
  const other = first === 'A' ? 'B' : 'A';
  const reply = call(3, null, 'Exit code: 1\rOK\x1b[0m<img>', first);
  const events = [call(1, 'exec_command', '{"cmd":"A"}', 'A'), call(2, 'exec_command', '{"cmd":"B"}', 'B'), reply];
  const session = { id: 'pty', harness: { profile: 'codex', agentSession: 'a' } } as Hosted;
  vi.mocked(invoke).mockReset().mockResolvedValue({
    sessionId: 'pty', id: 'a', provider: 'codex', revision: 'r', reset: true, events,
  });
  try {
    act(() => root.render(<LiveSession session={session} granted linked={false} places={new Map()} focusTerminal={vi.fn()}>
      {() => null}
    </LiveSession>));
    await act(async () => host.querySelectorAll('button').forEach(b => {
      if (b.getAttribute('aria-label') === 'Conversation') b.click();
    }));
    expect(host.textContent).toContain('1 command requested');
    expect(host.textContent).toContain('1 command with a result');
    expect(host.querySelector('.hs-activity-hint')?.textContent).toBe('No result shown · ' + other);
    act(() => host.querySelector<HTMLButtonElement>('article button')!.click());
    const raw = host.querySelector('details details pre');
    expect(raw?.textContent).toBe('Exit code: 1\\u000dOK\\u001b[0m<img>');
    expect(host.querySelector('img')).toBeNull();

    const second = call(4, null, 'denied', other);
    second.fact!.explicitError = true;
    reply.fact!.exitCode = 0;
    const row = timeline([...events, second])[0];
    if ('kind' in row) throw new Error('Expected activity');
    expect(summary(row, 'codex')).toContain('1 command completed');
    expect(summary(row, 'codex')).toContain('1 command failed');
  } finally { act(() => root.unmount()); }
});

it('rejects a stale zero exit on a running Codex reply even when stdout prints an exit header', () => {
  const cmd = call(1, 'exec_command', '{"cmd":"watch"}', 'a');
  const label = (text: string, exitCode: number | null, explicitError = false) => {
    const reply = call(2, null, text, 'a');
    Object.assign(reply.fact!, { exitCode, explicitError });
    const row = timeline([cmd, reply])[0];
    if ('kind' in row) throw new Error('Expected activity');
    return summary(row, 'codex');
  };
  const running = 'Process running with session ID 41\nOutput:\nExit code: 0\nstill working';
  expect(label(running, 0)).toBe('1 command with a result');
  expect(label('Chunk ID: a\r\nWall time: 0.1 seconds\r\n' + running, 0)).toBe('1 command with a result');
  expect(label('Process exited with code 0', null)).toBe('1 command with a result');
  expect(label('Process exited with code 0\nOutput:\n' + running, 0)).toBe('1 command completed');
  expect(label('Process exited with code 1\nOutput:\nExit code: 0', 1)).toBe('1 command failed');
  expect(label('denied', 0, true)).toBe('1 command failed');
});
