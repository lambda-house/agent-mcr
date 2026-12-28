// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import ReferenceLinksSettings from './ReferenceLinksSettings';
import { harnessApi, type Hosted } from '../utils/harness';
import { referenceLinksApi, type ReferenceRead } from '../utils/referenceLinks';
import type { ReferenceSettings } from '../utils/terminalLinks';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { list: vi.fn() } }));
vi.mock('../utils/referenceLinks', async importOriginal => ({ ...await importOriginal<object>(), referenceLinksApi: { read: vi.fn(), save: vi.fn(), suggest: vi.fn() } }));

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
// The dialog is drawn on the body, outside the page's own element
const page = () => document.body;
const dialog = () => page().querySelector<HTMLElement>('[role="dialog"]');
const field = <T extends Element>(label: string) => page().querySelector(`[aria-label="${label}"]`) as unknown as T;
const button = (text: string, within: ParentNode = page()) => [...within.querySelectorAll('button')].find(b => b.textContent === text) as HTMLButtonElement | undefined;
const click = async (el: Element | undefined | null) => { await act(async () => (el as HTMLElement).click()); await flush(); };
/** React tracks the value it set; the native setter makes the change visible to it */
const type = async (el: HTMLInputElement, value: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value')!.set!.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
};
const choose = async (el: HTMLSelectElement, value: string) => {
  await act(async () => { el.value = value; el.dispatchEvent(new Event('change', { bubbles: true })); });
  await flush();
};
const read = (settings: ReferenceSettings, error?: string, found?: ReferenceSettings): ReferenceRead => ({ settings, ...(error ? { error } : {}), ...(found ? { found } : {}) });
const NOTHING: ReferenceSettings = { jira: [], repos: [] };
const SET: ReferenceSettings = {
  jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MEM'] }],
  repos: [{ folder: '/Users/me/work/agent-mcr', kind: 'github', url: 'https://github.com/lambda-house/agent-mcr' }],
};
const session = (id: string, cwd: string, exit?: Hosted['exit']) => ({ id, cwd, name: id, exit }) as unknown as Hosted;
/** The table as text: a line per row, its cells apart */
const rows = () => [...host.querySelectorAll('table.hs-links tbody tr')].map(tr => [...tr.children].map(td => td.textContent).join(' | '));
const alerts = () => [...page().querySelectorAll('[role="alert"]')].map(a => a.textContent);
const open = async () => { await act(async () => root.render(<ReferenceLinksSettings/>)); await flush(); };

beforeEach(() => {
  vi.resetAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(NOTHING));
  vi.mocked(referenceLinksApi.save).mockImplementation(async s => read(s));
  vi.mocked(harnessApi.list).mockResolvedValue([]);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it('adds a Jira site in the one dialog, says what it will open, and saves the whole setting at once', async () => {
  await open();
  expect(host.querySelector('h3')?.textContent).toBe('Links');
  expect(host.textContent).toContain('Nothing is set');
  expect(host.querySelector('table')).toBeNull();
  // The long explanation is one click away, not on the page
  expect(host.textContent).not.toContain('keeps no key for them');
  await click(button('More'));
  expect(host.textContent).toContain('keeps no key for them');

  await click(button('Add a link'));
  expect(dialog()!.textContent).toContain('Add a link');
  expect(document.activeElement).toBe(field('Jira site address'));
  expect(button('Add', dialog()!)!.disabled).toBe(true);
  await type(field('Jira site address'), 'https://teob.atlassian.net');
  expect(button('Add', dialog()!)!.disabled).toBe(true);
  await type(field('Jira project keys'), 'mcr, mem');
  expect(field<HTMLElement>('What it will open').textContent).toBe('MCR-<n>MEM-<n> opens https://teob.atlassian.net/browse/<key>-<n>');
  await click(button('Add', dialog()!));
  expect(referenceLinksApi.save).toHaveBeenCalledWith({ jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MEM'] }], repos: [] });
  expect(dialog()).toBeNull();
  expect(rows()).toEqual(['Jira 1 site', 'MCR-<n>MEM-<n> | teob.atlassian.net/browse/<key>-<n> | every session | ']);
  expect(host.textContent).toContain('Added. Terminals link it from now on.');
});

it('shows what is set as one table by kind, and changes an entry from its row', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await open();
  expect(rows()).toEqual([
    'Jira 1 site',
    'MCR-<n>MEM-<n> | teob.atlassian.net/browse/<key>-<n> | every session | ',
    'GitHub 1 repository',
    '#<n> | github.com/lambda-house/agent-mcr/issues/<n> | ~/work/agent-mcr | ',
    '<hash> | github.com/lambda-house/agent-mcr/commit/<hash>',
  ]);
  expect(host.querySelector('.hs-links-in[title="/Users/me/work/agent-mcr"]')).not.toBeNull();
  // Nothing in the table is a link to click: it says what a link will be
  expect(host.querySelector('table a')).toBeNull();

  await click(host.querySelector('tbody[aria-label="lambda-house/agent-mcr"] td'));
  expect(dialog()!.textContent).toContain('Edit the GitHub repository');
  expect(field<HTMLInputElement>('Repository folder').value).toBe('/Users/me/work/agent-mcr');
  // A repository stays one: only its host kind may change
  expect([...dialog()!.querySelectorAll('[role="radio"]')].map(r => r.textContent)).toEqual(['GitHub', 'GitLab']);
  await click(button('GitLab', dialog()!));
  expect(field<HTMLElement>('What it will open').textContent).toContain('!<n> opens https://github.com/lambda-house/agent-mcr/-/merge_requests/<n>');
  // The service's refusal is said in the dialog, and nothing changes
  vi.mocked(referenceLinksApi.save).mockRejectedValueOnce('repos[0].url: the project\'s page');
  await click(button('Save', dialog()!));
  expect(alerts()).toEqual(['repos[0].url: the project\'s page']);
  expect(rows()).toContain('GitHub 1 repository');
  await type(field('Repository address'), 'https://gitlab.com/group/app');
  expect(alerts()).toEqual([]);
  await click(button('Save', dialog()!));
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: SET.jira, repos: [{ folder: '/Users/me/work/agent-mcr', kind: 'gitlab', url: 'https://gitlab.com/group/app' }] });
  expect(dialog()).toBeNull();
  expect(rows().slice(2)).toEqual([
    'GitLab 1 repository',
    '#<n> | gitlab.com/group/app/-/issues/<n> | ~/work/agent-mcr | ',
    '!<n> | gitlab.com/group/app/-/merge_requests/<n>',
    '<hash> | gitlab.com/group/app/-/commit/<hash>',
  ]);

  // The pencil opens the same dialog; a Jira site has no kind to switch
  await click(field('Edit teob.atlassian.net'));
  expect(dialog()!.textContent).toContain('Edit the Jira site');
  expect(dialog()!.querySelector('[role="radio"]')).toBeNull();
  expect(field<HTMLInputElement>('Jira project keys').value).toBe('MCR MEM');
});

it('removes an entry from its dialog and puts it back on Undo', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await open();
  await click(field('Edit lambda-house/agent-mcr'));
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await click(button('Remove', dialog()!));
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: SET.jira, repos: [] });
  expect(dialog()).toBeNull();
  expect(rows()).toHaveLength(2);
  expect(host.textContent).toContain('Removed /Users/me/work/agent-mcr.');
  // The row that had the focus is gone: Undo has it
  expect(document.activeElement).toBe(button('Undo'));
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read({ jira: SET.jira, repos: [] }));
  // An Undo the service refuses once is still on offer
  vi.mocked(referenceLinksApi.save).mockRejectedValueOnce('The harness service did not answer');
  await click(button('Undo'));
  expect(alerts()).toEqual(['The harness service did not answer']);
  expect(rows()).toHaveLength(2);
  expect(document.activeElement).toBe(button('Undo'));
  await click(button('Undo'));
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith(SET);
  expect(rows()).toHaveLength(5);
  expect(host.textContent).toContain('Put back.');
  expect(button('Undo')).toBeUndefined();
});

it('says while one types that a key or a folder is another entry\'s, and offers that entry', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await open();
  await click(button('Add a link'));
  await type(field('Jira site address'), 'https://other.example');
  await type(field('Jira project keys'), 'OPS mcr');
  expect(alerts()).toEqual(['MCR also opens teob.atlassian.net: a key opens one site. Edit that one']);
  expect(button('Add', dialog()!)!.disabled).toBe(true);
  await type(field('Jira project keys'), 'OPS');
  expect(alerts()).toEqual([]);
  expect(button('Add', dialog()!)!.disabled).toBe(false);

  // The site that is already there gets the keys: it never has two rows
  await type(field('Jira site address'), 'https://teob.atlassian.net/');
  expect(dialog()!.textContent).toContain('This site is already here: the keys are added to its row.');
  await click(button('Add', dialog()!));
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MEM', 'OPS'] }], repos: SET.repos });

  // A folder written another way is the same folder
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await click(button('Add a link'));
  await click(button('GitLab', dialog()!));
  await type(field('Repository folder'), '/Users/me/work/./agent-mcr/');
  await type(field('Repository address'), 'https://gitlab.com/g/p');
  expect(button('Add', dialog()!)!.disabled).toBe(false);
  await type(field('Repository address'), 'https://github.com/lambda-house/agent-mcr');
  expect(alerts()).toEqual(['This repository is already listed in this folder. Edit that one']);
  expect(button('Add', dialog()!)!.disabled).toBe(true);
  await click(button('Edit that one', dialog()!));
  expect(dialog()!.textContent).toContain('Edit the GitHub repository');
  expect(field<HTMLInputElement>('Repository address').value).toBe('https://github.com/lambda-house/agent-mcr');

  // A folder below another's is fine, and said
  await click(button('Cancel', dialog()!));
  await click(button('Add a link'));
  await click(button('GitHub', dialog()!));
  await type(field('Repository folder'), '/Users/me/work/agent-mcr/docs');
  await type(field('Repository address'), 'https://github.com/lambda-house/docs');
  expect(dialog()!.textContent).toContain('Holds here and below, in place of lambda-house/agent-mcr of /Users/me/work/agent-mcr.');
  expect(button('Add', dialog()!)!.disabled).toBe(false);
});

it('saves over the setting as it is now, not as the page read it', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await open();
  // Another window added a site meanwhile
  const now: ReferenceSettings = { jira: [...SET.jira, { site: 'https://jira.example.com', projects: ['OPS'] }], repos: SET.repos };
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(now));
  await click(button('Add a link'));
  await click(button('GitHub', dialog()!));
  await type(field('Repository folder'), '/work/x');
  await type(field('Repository address'), 'https://github.com/o/x');
  await click(button('Add', dialog()!));
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: now.jira, repos: [...SET.repos, { folder: '/work/x', kind: 'github', url: 'https://github.com/o/x' }] });
  expect(rows()).toContain('Jira 2 sites');
});

it('offers the folders of running sessions once each, and takes the folder and the remotes from the app, by session id', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  vi.mocked(harnessApi.list).mockResolvedValue([session('a', '/work/x'), session('b', '/work/x'), session('c', '/Users/me/work/agent-mcr'), session('d', '/work/gone', { code: 0 } as Hosted['exit']), session('e', '/work/bare')]);
  vi.mocked(referenceLinksApi.suggest).mockResolvedValue({ folder: '/work/x', remotes: [
    { name: 'origin', kind: 'gitlab', url: 'https://gitlab.com/group/x' },
    { name: 'upstream', kind: 'github', url: 'https://github.com/o/x' },
  ] });
  await open();
  await click(button('Add a link'));
  // A Jira site has no folder
  expect(field('Take the folder of a running session')).toBeNull();
  await click(button('GitHub', dialog()!));
  const from = field<HTMLSelectElement>('Take the folder of a running session');
  // One per folder, including a folder with a repository, excluding ended sessions
  expect([...from.options].map(o => o.value)).toEqual(['', 'a', 'c', 'e']);
  await choose(from, 'a');
  expect(referenceLinksApi.suggest).toHaveBeenCalledWith('a');
  expect(field<HTMLInputElement>('Repository folder').value).toBe('/work/x');
  expect(field<HTMLInputElement>('Repository address').value).toBe('https://gitlab.com/group/x');
  expect(dialog()!.querySelector('[role="radio"][aria-checked="true"]')!.textContent).toBe('GitLab');
  vi.mocked(referenceLinksApi.suggest).mockResolvedValueOnce({ folder: '/work/bare', remotes: [] });
  await choose(from, 'e');
  expect(field<HTMLInputElement>('Repository address').value).toBe('');
  expect(button('Add', dialog()!)!.disabled).toBe(true);
  await choose(from, 'a');
  await choose(field<HTMLSelectElement>('Repository remote'), 'https://github.com/o/x');
  expect(dialog()!.querySelector('[role="radio"][aria-checked="true"]')!.textContent).toBe('GitHub');
  await click(button('Add', dialog()!));
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: SET.jira, repos: [...SET.repos, { folder: '/work/x', kind: 'github', url: 'https://github.com/o/x' }] });

  vi.mocked(referenceLinksApi.suggest).mockResolvedValue({ folder: '/work/bare', remotes: [] });
  await click(button('Add a link'));
  await click(button('GitHub', dialog()!));
  await choose(field<HTMLSelectElement>('Take the folder of a running session'), 'e');
  expect(dialog()!.textContent).toContain('That folder has no git remote that names a project page');
  expect(field<HTMLInputElement>('Repository folder').value).toBe('/work/bare');
  expect(button('Add', dialog()!)!.disabled).toBe(true);
});

it('never saves over a setting it could not read, and replaces a file that does not read as one', async () => {
  vi.mocked(referenceLinksApi.read).mockRejectedValue('Cannot read the links setting reference-links.json: not a regular file');
  await open();
  expect(alerts()).toEqual(['The saved links could not be read, so nothing can be saved over them: Cannot read the links setting reference-links.json: not a regular file']);
  expect(button('Add a link')!.disabled).toBe(true);
  await click(button('Add a link'));
  expect(dialog()).toBeNull();
  expect(referenceLinksApi.save).not.toHaveBeenCalled();
  await act(async () => root.unmount());

  root = createRoot(host);
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(NOTHING, 'The links setting reference-links.json is not valid (expected value at line 1): fix it, or save Settings → Links to replace it'));
  await open();
  expect(alerts()).toEqual(['The links setting reference-links.json is not valid (expected value at line 1): fix it, or save Settings → Links to replace it. Nothing is a link until then. Add a link to replace the file.']);
  await click(button('Add a link'));
  await type(field('Jira site address'), 'https://teob.atlassian.net');
  await type(field('Jira project keys'), 'MCR');
  await click(button('Add', dialog()!));
  expect(referenceLinksApi.save).toHaveBeenCalledWith({ jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR'] }], repos: [] });
  expect(alerts()).toEqual([]);
  expect(rows()).toHaveLength(2);
});

it('shows what a file that is not valid holds, marks what stands in what\'s way, and keeps each mend until all of it is right', async () => {
  const found: ReferenceSettings = {
    jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR'] }, { site: 'https://other.example', projects: ['MCR', 'OPS'] }],
    repos: [{ folder: '/work/a', kind: 'github', isDefault: true, url: 'https://github.com/o/a' }, { folder: '/work/a/', kind: 'github', isDefault: true, url: 'https://github.com/o/b' }],
  };
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(NOTHING, 'The links setting reference-links.json is not valid (jira[1].projects[0]: this project key is named twice: a key opens one site).', found));
  await open();
  expect(alerts()[0]).toContain('a key opens one site). Nothing is a link until then. What the file holds is below. Rows that stand in each other\'s way are marked; a row refused for its own value is named here only.');
  expect(rows()).toEqual([
    'Jira 2 sites',
    'MCR-<n> | teob.atlassian.net/browse/MCR-<n> | every session | ',
    'MCR also opens other.example: a key opens one site.',
    'MCR-<n>OPS-<n> | other.example/browse/<key>-<n> | every session | ',
    'MCR also opens teob.atlassian.net: a key opens one site.',
    'GitHub 2 repositories',
    'a #<n> | github.com/o/a/issues/<n> | /work/a | ',
    'o/b is also the default. Choose one default per folder.',
    'b #<n> | github.com/o/b/issues/<n> | /work/a/ | ',
    'o/a is also the default. Choose one default per folder.',
  ]);
  expect(host.querySelectorAll('.hs-links-entry--error')).toHaveLength(4);

  // The first mend is right, and the file is still refused for the other: it is kept here, not lost
  vi.mocked(referenceLinksApi.save).mockRejectedValueOnce('repos[1].isDefault: only one default per folder');
  await click(field('Edit other.example'));
  await type(field('Jira project keys'), 'OPS');
  await click(button('Save', dialog()!));
  expect(dialog()).toBeNull();
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: [found.jira[0], { site: 'https://other.example', projects: ['OPS'] }], repos: found.repos });
  expect(alerts()[0]).toContain('Not saved yet: repos[1].isDefault: only one default per folder');
  expect(host.querySelectorAll('.hs-links-entry--error')).toHaveLength(2);
  expect(host.textContent).not.toContain('Terminals link it from now on');

  // The service did not answer: the rows as they stand can be sent once more, and the refusal stays said
  vi.mocked(referenceLinksApi.save).mockRejectedValueOnce('The harness service did not answer');
  await click(button('Try again'));
  expect(alerts()[0]).toContain('Not saved yet: The harness service did not answer');
  expect(host.querySelectorAll('.hs-links-entry--error')).toHaveLength(2);

  // The second completes it: saved from what the table holds, the file being the one the page was shown
  const reads = vi.mocked(referenceLinksApi.read).mock.calls.length;
  await click(field('Edit o/b'));
  await click(button('Remove', dialog()!));
  expect(vi.mocked(referenceLinksApi.read).mock.calls.length).toBe(reads + 1);
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: [found.jira[0], { site: 'https://other.example', projects: ['OPS'] }], repos: [found.repos[0]] });
  expect(alerts()).toEqual([]);
  expect(host.querySelectorAll('.hs-links-entry--error')).toHaveLength(0);
  expect(host.textContent).toContain('Removed /work/a/.');
});

it('does not put a mended table over a file that was changed by hand meanwhile', async () => {
  const error = 'The links setting reference-links.json is not valid (jira[0].projects[1]: this project key is named twice: a key opens one site)';
  const found: ReferenceSettings = { jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MCR'] }], repos: [] };
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(NOTHING, error, found));
  await open();
  expect(rows()).toHaveLength(3);
  // The same key twice in one row: drawn without two rows of one React key
  expect(host.querySelectorAll('tbody.hs-links-entry code.hs-links-token')).toHaveLength(2);

  // The person mended the file in an editor, and added a repository there
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await click(button('Add a link'));
  await type(field('Jira site address'), 'https://jira.example.com');
  await type(field('Jira project keys'), 'OPS');
  await click(button('Add', dialog()!));
  expect(referenceLinksApi.save).not.toHaveBeenCalled();
  expect(alerts()).toEqual(['The links file changed meanwhile: the table shows it as it is now, and nothing was saved.']);
  expect(rows()).toContain('GitHub 1 repository');
  // Asked again, it is added to what the file holds now
  await click(button('Add', dialog()!));
  expect(referenceLinksApi.save).toHaveBeenCalledTimes(1);
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: [...SET.jira, { site: 'https://jira.example.com', projects: ['OPS'] }], repos: SET.repos });
  expect(dialog()).toBeNull();

  // A file that is still not valid, but another one, is shown and not written over either
  await act(async () => root.unmount());
  root = createRoot(host);
  vi.mocked(referenceLinksApi.save).mockClear();
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(NOTHING, error, found));
  await open();
  const other: ReferenceSettings = { jira: found.jira, repos: SET.repos };
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(NOTHING, error, other));
  await click(field('Edit teob.atlassian.net'));
  await click(button('Remove', dialog()!));
  expect(referenceLinksApi.save).not.toHaveBeenCalled();
  expect(alerts().slice(-1)[0]).toBe('The links file changed meanwhile: the table shows it as it is now, and nothing was saved.');
  expect(rows()).toContain('GitHub 1 repository');
});

it('saves nothing over an entry another window changed while its dialog was open', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await open();
  await click(field('Edit teob.atlassian.net'));
  await type(field('Jira project keys'), 'MCR');
  // Meanwhile the site got a key elsewhere: what this dialog shows is not that row any more
  const now: ReferenceSettings = { jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MEM', 'OPS'] }], repos: SET.repos };
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(now));
  await click(button('Save', dialog()!));
  expect(referenceLinksApi.save).not.toHaveBeenCalled();
  expect(dialog()).toBeNull();
  expect(alerts()).toEqual(['That entry was changed or removed meanwhile: the table shows it as it is now, and nothing was saved.']);
  expect(rows()[1]).toBe('MCR-<n>MEM-<n>OPS-<n> | teob.atlassian.net/browse/<key>-<n> | every session | ');
  expect(host.textContent).not.toContain('Saved.');

  // A repository removed elsewhere is not added again by its open dialog
  await click(field('Edit lambda-house/agent-mcr'));
  await type(field('Repository address'), 'https://github.com/lambda-house/other');
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read({ jira: now.jira, repos: [] }));
  await click(button('Save', dialog()!));
  expect(referenceLinksApi.save).not.toHaveBeenCalled();
  expect(dialog()).toBeNull();
  expect(rows()).toHaveLength(2);
});

it('takes no address without its scheme, and says so before the service would refuse it', async () => {
  await open();
  await click(button('Add a link'));
  await type(field('Jira site address'), 'teob.atlassian.net');
  await type(field('Jira project keys'), 'MCR');
  expect(field('What it will open')).toBeNull();
  expect(dialog()!.textContent).toContain('An address starts with https:// or http://.');
  expect(button('Add', dialog()!)!.disabled).toBe(true);
  await type(field('Jira site address'), 'https://teob.atlassian.net');
  expect(dialog()!.textContent).not.toContain('An address starts with');
  expect(button('Add', dialog()!)!.disabled).toBe(false);
  // The page's own check is the only one: the browser's would stop the form without a word
  expect(dialog()!.querySelector('form')!.noValidate).toBe(true);
});

it('stays open while a save is on its way, so its answer is said', async () => {
  await open();
  await click(button('Add a link'));
  await type(field('Jira site address'), 'https://teob.atlassian.net');
  await type(field('Jira project keys'), 'MCR');
  let refuse = (_why: string) => {};
  vi.mocked(referenceLinksApi.save).mockReturnValueOnce(new Promise((_, reject) => { refuse = reject; }));
  await click(button('Add', dialog()!));
  await act(async () => { field<HTMLElement>('Jira site address').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); });
  expect(dialog()).not.toBeNull();
  expect(button('Cancel', dialog()!)!.disabled).toBe(true);
  await act(async () => refuse('jira[0].site: names no host'));
  await flush();
  expect(alerts()).toEqual(['jira[0].site: names no host']);
  // Answered: Escape closes it again
  await act(async () => { field<HTMLElement>('Jira site address').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); });
  expect(dialog()).toBeNull();
});

it('counts the rows that are saved but may not be what was meant', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read({ jira: [], repos: [
    { folder: '/work/app', kind: 'github', url: 'https://github.com/o/r' },
    { folder: '/work/App', kind: 'github', url: 'https://github.com/o/r' },
    { folder: '/work/app/docs', kind: 'github', url: 'https://github.com/o/docs' },
  ] }));
  await open();
  expect(host.querySelector('[role="status"]')!.textContent).toBe('2 rows may not be what you meant: see the note under each.');
  expect(host.querySelectorAll('.hs-links-entry--warn')).toHaveLength(2);
  // A folder inside another is explained, not counted
  expect(host.textContent).toContain('Holds here and below, in place of o/r of /work/app.');
  expect(host.querySelectorAll('.hs-links-entry--note')).toHaveLength(1);
});

it('closes on Escape without the key reaching Settings, which would close as well', async () => {
  await open();
  await click(button('Add a link'));
  const reached = vi.fn();
  window.addEventListener('keydown', reached);
  await act(async () => { field<HTMLElement>('Jira site address').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); });
  window.removeEventListener('keydown', reached);
  expect(dialog()).toBeNull();
  expect(reached).not.toHaveBeenCalled();
});

it('adds an aliased default alongside an existing project and previews only its bare links', async () => {
  vi.mocked(referenceLinksApi.read).mockResolvedValue(read(SET));
  await open();
  await click(button('Add a link'));
  await click(button('GitLab', dialog()!));
  const folder = SET.repos[0].folder;
  await type(field('Repository folder'), folder);
  await type(field('Repository address'), 'https://gitlab.com/group/frontend');
  await type(field('Project alias'), 'ui');
  await click(field('Default repository'));
  await click(button('Add', dialog()!));
  expect(referenceLinksApi.save).toHaveBeenLastCalledWith({ jira: SET.jira, repos: [
    ...SET.repos, { folder, kind: 'gitlab', url: 'https://gitlab.com/group/frontend', alias: 'ui', isDefault: true },
  ] });
  expect(rows().some(row => row.startsWith('ui !<n> | gitlab.com/group/frontend/-/merge_requests/<n>'))).toBe(true);
  expect(rows().filter(row => row.startsWith('#<n> |'))).toHaveLength(1);
  await click(field('Edit group/frontend'));
  expect(field<HTMLInputElement>('Project alias').value).toBe('ui');
  expect(field<HTMLInputElement>('Default repository').checked).toBe(true);
});
