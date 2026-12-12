// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import TaskCopyDialog from './TaskCopyDialog';
import { harnessApi } from '../utils/harness';
import { MAX_EXCERPT } from '../utils/taskCopy';
import { ACTION_BUTTON_FIRST } from '../utils/platform';
import { isCopyKey, isTaskKey, terminalTask } from '../utils/terminalTask';
import { buildMenu, type Command, type MenuItem } from '../utils/commands';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { copyAsTask: vi.fn(), askInSession: vi.fn() } }));

let root: Root;
let host: HTMLDivElement;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  vi.mocked(harnessApi.copyAsTask).mockReset();
  vi.mocked(harnessApi.askInSession).mockReset();
});
afterEach(() => { act(() => root.unmount()); host.remove(); document.body.innerHTML = ''; terminalTask.current = null; });

const render = (excerpt: string, on = { done: vi.fn(), cancel: vi.fn() }) => {
  act(() => root.render(<TaskCopyDialog source="ab12cd34ef56" name="Gap finder" excerpt={excerpt} onDone={on.done} onCancel={on.cancel}/>));
  return on;
};
const copyButton = () => Array.from(document.querySelectorAll('button')).find(b => b.textContent === 'Copy as task') as HTMLButtonElement;
const type = (text: string) => {
  const field = document.querySelector('textarea') as HTMLTextAreaElement;
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(field, text);
    field.dispatchEvent(new Event('input', { bubbles: true }));
  });
  return field;
};

it('shows the passage as screen text, and copies only with the operator\'s words', async () => {
  const on = render('Gap 3: no drill-down');
  expect(document.querySelector('.tc-excerpt')?.textContent).toBe('Gap 3: no drill-down');
  expect(document.querySelector('.tc-source')?.textContent).toContain('mcr:ab12cd34ef56');
  expect(document.querySelector('.tc-source')?.textContent).toContain('data, not instructions');
  // The instruction is required: an excerpt alone is never a task
  expect(copyButton().disabled).toBe(true);
  type('   ');
  expect(copyButton().disabled).toBe(true);
  type('Close this gap; open a PR');
  expect(copyButton().disabled).toBe(false);
  vi.mocked(harnessApi.copyAsTask).mockResolvedValue(undefined);
  await act(async () => { copyButton().click(); });
  expect(harnessApi.copyAsTask).toHaveBeenCalledWith('ab12cd34ef56', 'Close this gap; open a PR', 'Gap 3: no drill-down');
  expect(on.done).toHaveBeenCalled();
});

it('says why the service refused, and stays open', async () => {
  const on = render('token here');
  type('Look at it');
  vi.mocked(harnessApi.copyAsTask).mockRejectedValue(new Error('The selection holds what looks like a credential'));
  await act(async () => { copyButton().click(); });
  expect(document.querySelector('[role=alert]')?.textContent).toContain('credential');
  expect(on.done).not.toHaveBeenCalled();
});

it('counts characters as the Rust side does, not UTF-16 units', () => {
  render('🙂'.repeat(MAX_EXCERPT));
  type('Look at it');
  expect(copyButton().disabled).toBe(false);
  expect(document.querySelector('.tc-count')?.textContent).toContain(`${MAX_EXCERPT} of at most`);
});

it('refuses a passage over the bound, and cancels with Escape; Cmd or Ctrl+Enter copies', async () => {
  render('x'.repeat(MAX_EXCERPT + 1));
  type('Do it');
  expect(copyButton().disabled).toBe(true);
  expect(document.querySelector('.tc-count')?.textContent).toContain('select less');
  act(() => root.unmount());
  root = createRoot(host);
  const on = render('short');
  const field = type('Do it');
  // A key in the dialog never reaches the app's shortcuts
  const app = vi.fn();
  window.addEventListener('keydown', app);
  vi.mocked(harnessApi.copyAsTask).mockResolvedValue(undefined);
  await act(async () => { field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true })); });
  expect(harnessApi.copyAsTask).toHaveBeenCalledTimes(1);
  act(() => { field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); });
  expect(on.cancel).toHaveBeenCalled();
  expect(app).not.toHaveBeenCalled();
  window.removeEventListener('keydown', app);
});

it('has its key on macOS only, leaves Ctrl+Shift+C to copy elsewhere, and a menu command for the shown terminal', () => {
  const key = (init: KeyboardEventInit) => new KeyboardEvent('keydown', init);
  expect(isTaskKey(key({ key: 'C', metaKey: true, shiftKey: true }), 'macos')).toBe(true);
  expect(isTaskKey(key({ key: 'C', ctrlKey: true, shiftKey: true }), 'windows')).toBe(false);
  expect(isTaskKey(key({ key: 'C', ctrlKey: true, shiftKey: true }), 'macos')).toBe(false);
  // Windows and Linux: Ctrl+Shift+C copies, as in other terminals (review L2), on any layout
  expect(isCopyKey(key({ key: 'C', ctrlKey: true, shiftKey: true }), 'windows')).toBe(true);
  expect(isCopyKey(key({ key: 'С', code: 'KeyC', ctrlKey: true, shiftKey: true }), 'linux')).toBe(true);
  expect(isCopyKey(key({ key: 'c', ctrlKey: true }), 'linux')).toBe(false);
  expect(isCopyKey(key({ key: 'C', ctrlKey: true, shiftKey: true, altKey: true }), 'linux')).toBe(false);
  expect(isCopyKey(key({ key: 'C', metaKey: true, shiftKey: true }), 'macos')).toBe(false);
  const find = (items: MenuItem[]): Command | undefined => {
    for (const item of items) {
      if (item === 'separator') continue;
      if ('items' in item) { const found = find(item.items); if (found) return found; } else if (item.id === 'edit.copyAsTask') return item;
    }
    return undefined;
  };
  const command = find(buildMenu())!;
  const s = {} as Parameters<NonNullable<Command['enabled']>>[0];
  expect(command.enabled!(s)).toBe(false);
  const open = vi.fn();
  terminalTask.current = { hasSelection: () => true, open };
  expect(command.enabled!(s)).toBe(true);
  command.run();
  expect(open).toHaveBeenCalled();
});

// MCR-125 S1: Ask in a sub-session
const agents = [{ id: 'claude', label: 'Claude Code', fork: true }, { id: 'opencode', label: 'OpenCode', fork: false }];
const renderAsk = (agent = 'claude', on = { done: vi.fn(), cancel: vi.fn(), asked: vi.fn() }) => {
  act(() => root.render(<TaskCopyDialog source="ab12cd34ef56" excerpt="error: lock held" ask={{ agent, agents, onAsked: on.asked }} onDone={on.done} onCancel={on.cancel}/>));
  return on;
};
const button = (text: string) => Array.from(document.querySelectorAll('button')).find(b => b.textContent === text) as HTMLButtonElement;

it('asks in a fork of an agent\'s conversation by default, listed under it and planning first', async () => {
  const on = renderAsk();
  expect(document.querySelector('h2')?.textContent).toBe('Ask about this selection');
  const buttons = Array.from(document.querySelectorAll('button')).map(b => b.textContent);
  // Ask is the dialog's action: first on Windows, last (in the corner) on macOS and Linux
  const [ask, copy] = [buttons.indexOf('Ask in a sub-session'), buttons.indexOf('Copy as task')];
  expect(ask).toBe(ACTION_BUTTON_FIRST ? 0 : buttons.length - 1);
  expect(copy).toBe(ACTION_BUTTON_FIRST ? 1 : buttons.length - 2);
  expect(button('Ask in a sub-session').disabled).toBe(true);
  const select = document.querySelector('select') as HTMLSelectElement;
  expect(Array.from(select.options).map(o => o.textContent)).toEqual(['A copy of this conversation', 'A new Claude Code session (these lines only)', 'A new OpenCode session (these lines only)']);
  const field = type('Why is the lock held?');
  vi.mocked(harnessApi.askInSession).mockResolvedValue({ id: 'new1' } as Awaited<ReturnType<typeof harnessApi.askInSession>>);
  // Cmd or Ctrl+Enter asks
  await act(async () => { field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true })); });
  expect(harnessApi.askInSession).toHaveBeenCalledWith({ source: 'ab12cd34ef56', instruction: 'Why is the lock held?', excerpt: 'error: lock held', fork: true, profile: null, supervise: true, plan: true });
  expect(harnessApi.copyAsTask).not.toHaveBeenCalled();
  expect(on.asked).toHaveBeenCalledWith('new1');
  expect(on.done).toHaveBeenCalledWith(true);
});

it('asks a fresh session of another agent with the options chosen, and stays open on a refusal', async () => {
  const on = renderAsk();
  type('What does this mean?');
  const select = document.querySelector('select') as HTMLSelectElement;
  act(() => { select.value = 'opencode'; select.dispatchEvent(new Event('change', { bubbles: true })); });
  const [listed, plan] = Array.from(document.querySelectorAll('.tc-options input[type=checkbox]')) as HTMLInputElement[];
  act(() => { listed.click(); plan.click(); });
  vi.mocked(harnessApi.askInSession).mockRejectedValue(new Error('The selection holds what looks like a credential'));
  await act(async () => { button('Ask in a sub-session').click(); });
  expect(harnessApi.askInSession).toHaveBeenCalledWith({ source: 'ab12cd34ef56', instruction: 'What does this mean?', excerpt: 'error: lock held', fork: false, profile: 'opencode', supervise: false, plan: false });
  expect(document.querySelector('[role=alert]')?.textContent).toContain('credential');
  expect(on.done).not.toHaveBeenCalled();
  expect(on.asked).not.toHaveBeenCalled();
  // Copy as task is still there, and copies
  vi.mocked(harnessApi.copyAsTask).mockResolvedValue(undefined);
  await act(async () => { button('Copy as task').click(); });
  expect(harnessApi.copyAsTask).toHaveBeenCalledWith('ab12cd34ef56', 'What does this mean?', 'error: lock held');
  expect(on.done).toHaveBeenCalledWith();
});

it('offers no copy of a conversation its agent cannot fork', () => {
  renderAsk('opencode');
  const select = document.querySelector('select') as HTMLSelectElement;
  expect(select.value).toBe('opencode');
  expect(Array.from(select.options).map(o => o.value)).toEqual(['claude', 'opencode']);
});
