// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { addressEnd, MAX_ROW_REFERENCES, RowReferences, rowReferences, TicketKeys } from './RowReferences';
import { HostedRow } from './SessionRow';
import type { Hosted } from '../utils/harness';
import { useReferenceLinks } from '../utils/referenceLinks';
import { openExternal } from '../utils/tauri';
import { rulesFor, type ReferenceSettings } from '../utils/terminalLinks';

vi.mock('../utils/tauri', async importOriginal => ({ ...await importOriginal<object>(), openExternal: vi.fn(async () => {}) }));

const settings: ReferenceSettings = {
  jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR'] }, { site: 'https://xn--tob-dma.example', projects: ['IDN'] }],
  repos: [{ folder: '/work/mcr', kind: 'github', url: 'https://github.com/lambda-house/agent-mcr' }, { folder: '/work/other', kind: 'github', url: 'https://github.com/lambda-house/other' }],
};
const session = (over: Partial<Hosted> = {}, harness: Partial<NonNullable<Hosted['harness']>> = {}): Hosted => ({
  id: 's1', pid: 1, argv: ['claude'], cwd: '/work/mcr/wt/lane', started: 1, cols: 80, rows: 24, title: '', lastOutput: 1, exit: null,
  meta: { label: 'Claude Code', profile: 'claude' },
  harness: { name: 'Builder', named: true, profile: 'claude', state: 'waiting', ...harness } as Hosted['harness'], ...over,
});
const asking = session({ waits: [{ id: 'w1', kind: 'pipeline', on: 'CI of #88', ref: 'be6884b', since: 1, expectBy: 2, overdue: false, escalated: null }] },
  { attention: { kind: 'assessment', report: 'needs_human', text: 'MCR-457 waits for you; see https://example.com/MCR-1, https://example.com/search?MCR-459, https://example.com/it\'s?MCR-460 and mcr-407-ladder; |<https://example.com>|MCR-461|; |https://a.example/p|https://b.example/q?MCR-462|; |https://a.example/p|[x](https://b.example/q?MCR-1)MCR-463|; |[x](https://a.example/?q=a\\|MCR-2)|', since: 1 }, refs: ['jira:MCR-458', 'agent-mcr/w-3', 'jira:MCR-457'] } as Partial<NonNullable<Hosted['harness']>>);

let root: Root; let host: HTMLDivElement;
beforeEach(() => {
  vi.mocked(openExternal).mockClear();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
  useReferenceLinks.getState().loaded({ settings });
});
afterEach(() => { act(() => root.unmount()); host.remove(); useReferenceLinks.getState().loaded({ settings: { jira: [], repos: [] } }); });

it('ends an address where text closes it, not where the terminal stops reading it (reviews of 63e70f2 to 9c96e8a)', () => {
  const rest = (text: string) => text.slice(addressEnd(text, text.search(/http/i)));
  expect(rest("see https://example.com/it's?MCR-1 and")).toBe(' and');
  expect(rest('|<https://example.com>|MCR-2|')).toBe('>|MCR-2|');
  expect(rest('|https://b.example/q?MCR-1|MCR-2|')).toBe('|MCR-2|');
  expect(rest('[x](https://b.example/q?MCR-1)MCR-2')).toBe(')MCR-2');
  expect(rest('(see https://en.wikipedia.org/wiki/A_(b)?MCR-1) MCR-2')).toBe(') MCR-2');
  expect(rest('|[x](https://a.example/?q=a\\|MCR-1)|MCR-2|')).toBe(')|MCR-2|');
  expect(rest('`HTTPS://a.example/MCR-1`MCR-2')).toBe('`MCR-2');
});

it('finds the references of a row in its own folder: what it asks, its waits and its work, each address once', () => {
  expect(rowReferences(asking, rulesFor(asking.cwd, settings))).toEqual([
    { text: 'MCR-457', url: 'https://teob.atlassian.net/browse/MCR-457' },
    // A table cell after an autolink: the address ends at its `>` (review of efec9c5)
    { text: 'MCR-461', url: 'https://teob.atlassian.net/browse/MCR-461' },
    // A key right after a Markdown link's `)` is its own (review of 9c96e8a)
    { text: 'MCR-463', url: 'https://teob.atlassian.net/browse/MCR-463' },
    { text: '#88', url: 'https://github.com/lambda-house/agent-mcr/issues/88' },
    { text: 'be6884b', url: 'https://github.com/lambda-house/agent-mcr/commit/be6884b' },
    { text: 'MCR-458', url: 'https://teob.atlassian.net/browse/MCR-458' },
  ]);
  // Another folder, another repository; above every repository, Jira keys only
  expect(rowReferences({ ...asking, cwd: '/work/other' }, rulesFor('/work/other', settings)).map(r => r.url)).toContain('https://github.com/lambda-house/other/issues/88');
  expect(rowReferences({ ...asking, cwd: '/tmp' }, rulesFor('/tmp', settings)).map(r => r.text)).toEqual(['MCR-457', 'MCR-461', 'MCR-463', 'MCR-458']);
  // An ended session shows only an open report's text; nothing with no setting
  expect(rowReferences({ ...asking, exit: { code: 0 } } as Hosted, rulesFor(asking.cwd, settings)).map(r => r.text)).toEqual(['MCR-457', 'MCR-461', 'MCR-463']);
  expect(rowReferences(asking, rulesFor(asking.cwd, { jira: [], repos: [] }))).toEqual([]);
  const many = session({}, { refs: Array.from({ length: 10 }, (_, i) => `jira:MCR-${i + 1}`) } as Partial<NonNullable<Hosted['harness']>>);
  expect(rowReferences(many, rulesFor(many.cwd, settings))).toHaveLength(MAX_ROW_REFERENCES);
});

it('draws them outside the row\'s button, each its own link, and opens the browser without selecting the row (MCR-457)', async () => {
  const selected: string[] = [];
  await act(async () => root.render(<ul className="hs-list"><li className="hs-row">
    <button className="hs-item" onClick={() => selected.push('s1')}><HostedRow hosted={asking} label="Builder"/></button>
    <RowReferences hosted={asking} label="Builder"/>
  </li></ul>));
  // The row's text stays text: HostedRow is also the lead row in the cockpit, the Journal and the palette
  expect(host.querySelector('.hs-item')!.textContent).toContain('MCR-457 waits for you');
  expect(host.querySelectorAll('.hs-item button, .hs-item a')).toHaveLength(0);
  const links = [...host.querySelectorAll('p.hs-row-refs > button.hs-row-ref')] as HTMLButtonElement[];
  expect(links.map(b => [b.textContent, b.title])).toEqual([
    ['MCR-457', 'https://teob.atlassian.net/browse/MCR-457'],
    ['MCR-461', 'https://teob.atlassian.net/browse/MCR-461'],
    ['MCR-463', 'https://teob.atlassian.net/browse/MCR-463'],
    ['#88', 'https://github.com/lambda-house/agent-mcr/issues/88'],
    ['be6884b', 'https://github.com/lambda-house/agent-mcr/commit/be6884b'],
    ['MCR-458', 'https://teob.atlassian.net/browse/MCR-458'],
  ]);
  expect(links[0].closest('.hs-item')).toBeNull();
  await act(async () => links[3].click());
  expect(vi.mocked(openExternal).mock.calls).toEqual([['https://github.com/lambda-house/agent-mcr/issues/88']]);
  expect(selected).toEqual([]);
});

it('asks first where the terminal would, and draws nothing for a row with no reference', async () => {
  await act(async () => root.render(<TicketKeys keys={['IDN-4', 'MCR-12', 'OTHER-2']} cwd="/tmp"/>));
  expect([...host.querySelectorAll('button.hs-row-ref')].map(b => b.textContent)).toEqual(['IDN-4', 'MCR-12']);
  expect(host.textContent).toBe('IDN-4, MCR-12, OTHER-2');
  // A host written outside ASCII is asked about, as in the terminal
  await act(async () => (host.querySelector('button.hs-row-ref') as HTMLButtonElement).click());
  expect(openExternal).not.toHaveBeenCalled();
  const dialog = document.querySelector('[role="alertdialog"]')!;
  expect(dialog.textContent).toContain('outside ASCII');
  // In the body, not in the details list whose width and ellipsis would hide the host (review of efec9c5)
  expect(host.contains(dialog)).toBe(false);
  await act(async () => ([...dialog.querySelectorAll('button')].find(b => b.textContent === 'Open link') as HTMLButtonElement).click());
  expect(vi.mocked(openExternal).mock.calls).toEqual([['https://xn--tob-dma.example/browse/IDN-4']]);
  await act(async () => root.render(<RowReferences hosted={session()} label="Builder"/>));
  expect(host.innerHTML).toBe('');
});

it('links qualified work only through matching folder settings, once per destination', () => {
  const h = session({}, { refs: ['jira:MCR-609', 'github:lambda-house/agent-mcr#169'], selfLinks: [
    { key: 'jira:MCR-609' }, { key: 'gitlab:group/project!42' }, { key: 'demo/w-1' },
    { key: 'github:evil.example/a#1' }, { key: 'github:owner/../a#1' }, { key: 'gitlab:group/project!42?x' },
  ] });
  expect(rowReferences(h, rulesFor(h.cwd, settings)).map(r => r.url)).toEqual([
    'https://teob.atlassian.net/browse/MCR-609', 'https://github.com/lambda-house/agent-mcr/issues/169',
  ]);
  expect(rowReferences(h, { jira: [], repo: { kind: 'gitlab', url: 'https://git.example/group/app' } }))
    .toEqual([{ text: 'gitlab:group/project!42', url: 'https://git.example/group/project/-/merge_requests/42' }]);
  expect(rowReferences(h, { jira: [], repo: null })).toEqual([]);
});

it('shows each Live ticket once and keeps unlinked and overflow work readable', async () => {
  const select = vi.fn();
  const draw = async (h: Hosted) => act(async () => root.render(<ul className="hs-list"><li>
    <button className="hs-item" onClick={select}><HostedRow workOutside hosted={h} label="MCR live validation"/></button>
    <RowReferences hosted={h} label="MCR live validation"/>
  </li></ul>));
  const pair = ['jira:MCR-417', 'jira:MCR-539'];
  await draw(session({}, { refs: pair, selfLinks: [{ key: pair[0] }] }));
  const buttons = () => [...host.querySelectorAll<HTMLButtonElement>('.hs-row-refs button')];
  expect(buttons().map(b => b.textContent)).toEqual(['MCR-417', 'MCR-539']);
  expect(host.querySelector('.hs-work-refs')).toBeNull();
  expect(host.textContent?.match(/MCR-417|MCR-539/g)).toHaveLength(2);
  expect(buttons()[0].tabIndex).toBe(0);
  await act(async () => buttons()[0].click());
  expect(openExternal).toHaveBeenCalledTimes(1);
  expect(select).not.toHaveBeenCalled();

  const changes = ['github:owner/one#42', 'github:owner/two#42'];
  await draw(session({}, { refs: [...changes, ...pair, 'jira:MCR-1', 'jira:MCR-2', 'jira:MCR-3', 'demo/w-1'], selfLinks: [{ key: 'jira:OTHER-9' }] }));
  expect(buttons().slice(0, 2).map(b => b.title)).toEqual(['https://github.com/owner/one/issues/42', 'https://github.com/owner/two/issues/42']);
  expect(buttons()).toHaveLength(MAX_ROW_REFERENCES);
  const plain = () => [...host.querySelectorAll('.hs-row-refs > span')].map(e => e.textContent);
  expect(plain()).toEqual(['MCR-3', 'demo/w-1', 'OTHER-9']);
  await act(async () => useReferenceLinks.getState().loaded({ settings: { jira: [], repos: [] } }));
  await draw(session({}, { refs: pair }));
  expect(buttons()).toHaveLength(0);
  expect(plain()).toEqual(['MCR-417', 'MCR-539']);
});
