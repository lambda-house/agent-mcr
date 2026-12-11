// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import ReferenceLinksSettings, { fromDrafts, parseKeys } from './ReferenceLinksSettings';
import { harnessApi, type Hosted } from '../utils/harness';
import { referenceLinksApi, type ReferenceRead } from '../utils/referenceLinks';
import type { ReferenceSettings } from '../utils/terminalLinks';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { list: vi.fn() } }));
vi.mock('../utils/referenceLinks', async importOriginal => ({ ...await importOriginal<object>(), referenceLinksApi: { read: vi.fn(), save: vi.fn(), suggest: vi.fn() } }));

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const fields = <T extends Element>(label: string) => [...host.querySelectorAll(`[aria-label="${label}"]`)] as unknown as T[];
const field = <T extends Element>(label: string) => fields<T>(label)[0];
const buttons = (text: string) => [...host.querySelectorAll('button')].filter(b => b.textContent === text) as HTMLButtonElement[];
const button = (text: string) => buttons(text)[0] as HTMLButtonElement | undefined;
/** React tracks the value it set; the native setter makes the change visible to it */
const type = async (el: HTMLInputElement, value: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value')!.set!.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
};
const choose = async (el: HTMLSelectElement, value: string) => {
  await act(async () => { el.value = value; el.dispatchEvent(new Event('change', { bubbles: true })); });
};
const read = (settings: ReferenceSettings, error?: string): ReferenceRead => ({ settings, ...(error ? { error } : {}) });
const NOTHING: ReferenceSettings = { jira: [], repos: [] };
const SET: ReferenceSettings = {
  jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MEM'] }],
  repos: [{ folder: '/work/agent-mcr', kind: 'github', url: 'https://github.com/lambda-house/agent-mcr' }],
};
const session = (id: string, cwd: string, exit?: Hosted['exit']) => ({ id, cwd, name: id, exit }) as unknown as Hosted;

beforeEach(() => {
  vi.resetAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(NOTHING));
  vi.mocked(referenceLinksApi.save).mockImplementation(async s => read(s));
  vi.mocked(harnessApi.list).mockResolvedValue([]);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it('reads project keys with spaces or commas between them, in capitals, without repeats', () => {
  expect(parseKeys(' mcr, MEM\nmcr  A1_B ')).toEqual(['MCR', 'MEM', 'A1_B']);
  expect(fromDrafts([{ key: 0, site: ' https://j.example ', keys: 'ops' }], [{ key: 0, repo: { folder: ' /a ', kind: 'gitlab', url: ' https://gitlab.com/g/p ' }, offered: [] }]))
    .toEqual({ jira: [{ site: 'https://j.example', projects: ['OPS'] }], repos: [{ folder: '/a', kind: 'gitlab', url: 'https://gitlab.com/g/p' }] });
});

it('adds a Jira site and a folder\'s repository, says what each opens, and saves the whole setting', async () => {
  await act(async () => root.render(<ReferenceLinksSettings/>)); await flush();
  expect(host.querySelector('h3')?.textContent).toBe('Links');
  expect(host.textContent).toContain('Nothing is set');
  expect(button('Save')!.disabled).toBe(true);
  await act(async () => buttons('Add')[0].click());
  expect(host.textContent).toContain('Give every Jira site its address.');
  await type(field('Jira site address'), 'https://teob.atlassian.net');
  expect(host.textContent).toContain('Add at least one project key to https://teob.atlassian.net.');
  expect(button('Save')!.disabled).toBe(true);
  await type(field('Jira project keys'), 'mcr mem');
  expect(host.textContent).toContain('MCR-123 opens https://teob.atlassian.net/browse/MCR-123');
  await act(async () => buttons('Add')[1].click());
  expect(host.textContent).toContain('Give every repository its folder.');
  await type(field('Repository folder'), '/work/agent-mcr');
  await type(field('Repository address'), 'https://github.com/lambda-house/agent-mcr');
  expect(host.textContent).toContain('#123 opens https://github.com/lambda-house/agent-mcr/issues/123, and a commit hash https://github.com/lambda-house/agent-mcr/commit/…');
  await choose(field('Repository kind'), 'gitlab');
  expect(host.textContent).toContain('!123 opens https://github.com/lambda-house/agent-mcr/-/merge_requests/123');
  await choose(field('Repository kind'), 'github');
  await act(async () => button('Save')!.click()); await flush();
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith(SET);
  expect(host.textContent).toContain('Saved. Terminals link them from now on.');
  expect(button('Save')!.disabled).toBe(true);
});

it('shows what is saved, removes a row, and shows the service\'s refusal without losing the draft', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await act(async () => root.render(<ReferenceLinksSettings/>)); await flush();
  expect(field<HTMLInputElement>('Jira project keys').value).toBe('MCR MEM');
  expect(field<HTMLInputElement>('Repository address').value).toBe('https://github.com/lambda-house/agent-mcr');
  expect(host.textContent).toContain('Saved.');
  await type(field('Jira site address'), 'https://user@teob.atlassian.net');
  vi.mocked(referenceLinksApi.save).mockRejectedValueOnce('Jira site "https://user@teob.atlassian.net": no user name or password');
  await act(async () => button('Save')!.click()); await flush();
  expect(host.querySelector('[role="alert"]')?.textContent).toContain('no user name or password');
  expect(field<HTMLInputElement>('Jira site address').value).toBe('https://user@teob.atlassian.net');
  // An edit takes the refusal away
  await type(field('Jira site address'), 'https://teob.atlassian.net');
  expect(host.querySelector('[role="alert"]')).toBeNull();
  await act(async () => buttons('Remove')[1].click());
  await act(async () => button('Save')!.click()); await flush();
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: SET.jira, repos: [] });
});

it('offers the folders of running sessions once each, and takes the folder and the remotes from the app, by session id', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  vi.mocked(harnessApi.list).mockResolvedValue([session('a', '/work/agent-mcr'), session('b', '/work/other'), session('c', '/work/other'), session('d', '/work/gone', { code: 0, signal: null, at: 1 }), session('e', '/work/bare')]);
  vi.mocked(referenceLinksApi.suggest).mockResolvedValueOnce({ folder: '/work/other', remotes: [{ name: 'origin', kind: 'gitlab', url: 'https://gitlab.com/group/other' }, { name: 'upstream', kind: 'github', url: 'https://github.com/up/other' }] });
  await act(async () => root.render(<ReferenceLinksSettings/>)); await flush();
  const from = () => field<HTMLSelectElement>('Add from a running session');
  // Not the folder that has a repository already, not an ended session's, and a folder once
  expect([...from().options].map(o => o.value)).toEqual(['', 'b', 'e']);
  await choose(from(), 'b'); await flush();
  expect(referenceLinksApi.suggest).toHaveBeenCalledWith('b');
  expect(fields<HTMLInputElement>('Repository folder').map(f => f.value)).toEqual(['/work/agent-mcr', '/work/other']);
  expect(fields<HTMLInputElement>('Repository address')[1].value).toBe('https://gitlab.com/group/other');
  expect(fields<HTMLSelectElement>('Repository kind')[1].value).toBe('gitlab');
  // The other remote is one pick away, with its kind
  await choose(field('Repository remote'), 'https://github.com/up/other');
  expect(fields<HTMLInputElement>('Repository address')[1].value).toBe('https://github.com/up/other');
  expect(fields<HTMLSelectElement>('Repository kind')[1].value).toBe('github');
  expect([...from().options].map(o => o.value)).toEqual(['', 'e']);
  // Nothing is saved by the offer
  expect(referenceLinksApi.save).not.toHaveBeenCalled();
  // A folder with no remote that names a page: the row comes empty, and says so
  vi.mocked(referenceLinksApi.suggest).mockResolvedValueOnce({ folder: '/work/bare', remotes: [] });
  await choose(from(), 'e'); await flush();
  expect(fields<HTMLInputElement>('Repository address')[2].value).toBe('');
  expect(host.textContent).toContain('no git remote that names a project page');
});

it('never saves over a setting it could not read, and replaces one that is not valid', async () => {
  vi.mocked(referenceLinksApi.read).mockRejectedValueOnce('Cannot read the links setting reference-links.json: it is not a regular file');
  await act(async () => root.render(<ReferenceLinksSettings/>)); await flush();
  expect(host.querySelector('[role="alert"]')?.textContent).toContain('could not be read, so nothing can be saved over them');
  expect(buttons('Add').every(b => b.disabled)).toBe(true);
  expect(button('Save')!.disabled).toBe(true);
  await act(async () => root.unmount());
  root = createRoot(host);
  vi.mocked(referenceLinksApi.read).mockResolvedValueOnce(read(NOTHING, 'The links setting reference-links.json is not valid (expected value)'));
  await act(async () => root.render(<ReferenceLinksSettings/>)); await flush();
  expect(host.querySelector('[role="alert"]')?.textContent).toContain('not valid, so nothing is linked until they are fixed');
  // Saving nothing replaces the broken file
  expect(button('Save')!.disabled).toBe(false);
  await act(async () => button('Save')!.click()); await flush();
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith(NOTHING);
  expect(host.querySelector('[role="alert"]')).toBeNull();
});
