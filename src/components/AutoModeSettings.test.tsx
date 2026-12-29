// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import AutoModeSettings from './AutoModeSettings';
import { harnessApi, type AutoRoot, type AutoRoots } from '../utils/harness';
import { useFeatures, type FeaturesStatus } from '../utils/features';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { autoRoots: { list: vi.fn(), add: vi.fn(), remove: vi.fn(), accept: vi.fn(), offerSeen: vi.fn() } } }));

const api = harnessApi.autoRoots;
let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const entry = (over: Partial<AutoRoot> = {}): AutoRoot => ({ entry: '~/work', shown: '~/work', state: 'used', why: null, ...over });
const read = (over: Partial<AutoRoots> = {}): AutoRoots => ({ canAdd: true, file: '/c/auto-mode.json', roots: [entry()], allowedMcpServers: [], outside: { changed: false }, ...over });
const button = (t: string) => [...host.querySelectorAll('button')].find(b => b.textContent === t || b.getAttribute('aria-label') === t) as HTMLButtonElement;
const click = async (t: string) => { await act(async () => button(t).click()); await flush(); };
const flag = (on: boolean) => useFeatures.setState({ status: { preset: 'stable', chosen: true, features: [{ id: 'auto-mode-roots', label: 'Adding auto-mode roots', summary: 'S.', channel: 'alpha', on, fromPreset: false }] } as unknown as FeaturesStatus });
const show = async (r: AutoRoots) => { vi.mocked(api.list).mockResolvedValue(r); await act(async () => root.render(<AutoModeSettings/>)); await flush(); };

beforeEach(() => {
  vi.resetAllMocks(); flag(true);
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(() => { act(() => root.unmount()); host.remove(); });

it('lists every root, the missing and the ignored too, each with a button that names its exact entry', async () => {
  await show(read({ roots: [
    entry(), entry({ entry: '~/gone', shown: '~/gone', state: 'missing' }), entry({ entry: '~', shown: '~', state: 'ignored', why: 'it is your home folder' }),
    entry({ entry: '~/a\u202eb', shown: '~/a\\u{202e}b', state: 'unresolved' }), entry({ entry: '~/f', shown: '~/f', state: 'notAFolder' }),
  ] }));
  expect([...host.querySelectorAll('.auto-roots li')].map(li => `${li.querySelector('code')!.textContent}: ${li.querySelector('small')!.textContent}`)).toEqual([
    '~/work: In use', '~/gone: Not there now. It counts again as soon as the folder is back.', '~: Not used: it is your home folder.',
    "~/a\\u{202e}b: Not known: this folder can't be read now.", '~/f: Not used: this is not a folder.',
  ]);
  vi.mocked(api.remove).mockResolvedValue({ notNoted: null });
  await click('Remove ~/a\\u{202e}b');
  expect(api.remove).toHaveBeenCalledWith('~/a\u202eb');
  expect(api.list).toHaveBeenCalledTimes(2);
  expect(host.querySelector('[role="status"]')!.textContent).toBe('Removed ~/a\\u{202e}b.');
});

it('shows the operator the network grant across roots', async () => {
  await show(read({ codexAllowedDomains: ['api.github.com', 'github.com'] }));
  expect(host.querySelector('strong')?.textContent).toBe('api.github.com, github.com');
  expect(host.textContent).toContain('codexAllowedDomains');
});

it('says what a removal does not end', async () => {
  await show(read({ allowedMcpServers: ['jira', 'docs'] }));
  const text = host.querySelector('.auto-roots-after')!.textContent!;
  for (const said of ['keep their mode until they end or restart', 'Another root may still cover the folder', 'hasTrustDialogAccepted', '~/.claude.json', 'CLAUDE_CONFIG_DIR', 'shared build caches stays', 'stay in the file: jira, docs.']) expect(text).toContain(said);
});

it('asks for an add with nothing in hand, and says what came of it', async () => {
  await show(read());
  vi.mocked(api.add).mockResolvedValueOnce({ cancelled: true });
  await click('Add a folder…');
  expect(vi.mocked(api.add).mock.calls).toEqual([[]]);
  expect(host.querySelector('[role="status"]')).toBeNull();
  vi.mocked(api.add).mockResolvedValueOnce({ covered: '~/work/x', by: '~/work' });
  await click('Add a folder…');
  expect(host.querySelector('[role="status"]')!.textContent).toBe('~/work/x is below the root ~/work already. Nothing was written.');
  vi.mocked(api.add).mockResolvedValueOnce({ added: '/w/new', notNoted: 'the keychain is locked' });
  await click('Add a folder…');
  expect(host.querySelector('[role="status"]')!.textContent).toBe('Added /w/new. Sessions you start or restart there from now on use it. This change may be shown as made outside Agent MCR: the keychain is locked.');
  vi.mocked(api.add).mockRejectedValueOnce('A question is open already');
  await click('Add a folder…');
  expect(host.querySelector('[role="alert"]')!.textContent).toContain('A question is open already');
});

it('has no add button where the system cannot show the question safely, or while the feature is off; list and removal stay', async () => {
  await show(read({ canAdd: false }));
  expect(button('Add a folder…')).toBeUndefined();
  expect(host.textContent).toContain('on macOS only for now');
  expect(button('Remove ~/work')).toBeDefined();
  await act(async () => flag(false));
  await show(read());
  expect(button('Add a folder…')).toBeUndefined();
  expect(button('Remove ~/work')).toBeDefined();
});

it('changes nothing in a file it cannot read, and names the file', async () => {
  await show(read({ roots: [], error: 'auto-mode.json is not valid JSON.' }));
  expect(host.querySelector('[role="alert"]')!.textContent).toContain('/c/auto-mode.json');
  expect(button('Add a folder…').disabled).toBe(true);
  expect(host.textContent).not.toContain('No roots:');
});

it('tells of a change made outside until the person takes it as theirs', async () => {
  await show(read({ outside: { changed: true } }));
  expect(host.querySelector('.roles-outside')!.textContent).toContain('another program, or an agent, may have written it');
  vi.mocked(api.accept).mockResolvedValue(undefined);
  vi.mocked(api.list).mockResolvedValue(read());
  await click('I read it; it is mine');
  expect(api.accept).toHaveBeenCalledTimes(1);
  expect(host.querySelector('.roles-outside')).toBeNull();
  await show(read());
  act(() => root.unmount()); root = createRoot(host);
  await show(read({ outside: { changed: true, first: true } }));
  expect(host.querySelector('.roles-outside')!.textContent).not.toContain('an agent');
  act(() => root.unmount()); root = createRoot(host);
  await show(read({ outside: { unknown: 'the keychain is locked' } }));
  expect(host.querySelector('.roles-outside')).toBeNull();
  expect(host.textContent).toContain('is not known: the keychain is locked.');
});
