// @vitest-environment happy-dom
import { readFileSync } from 'node:fs';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import type { Hosted, Tracked } from '../utils/harness';
import { openExternal } from '../utils/tauri';
import { referenceMatcher, rulesFor, type ReferenceMatcher, type ReferenceSettings } from '../utils/terminalLinks';
import { timeline, type LiveEvent, type Page } from '../utils/liveConversation';
import { LiveSession, type ReadingPlaces } from './LiveConversation';

vi.mock('@tauri-apps/api/core', async original => ({ ...await original<object>(), invoke: vi.fn() }));
vi.mock('../utils/tauri', async original => ({ ...await original<object>(), openExternal: vi.fn() }));
const read = vi.mocked(invoke);
const open = vi.mocked(openExternal);
const identity = { provider: 'claude' as const, id: 'a', sessionId: 'live' };
const event = (seq: number, kind: LiveEvent['kind'] = 'assistant', text = 'Answer ' + seq): LiveEvent =>
  ({ seq, at: '', kind, text, tool: null, truncated: false, fact: null });
const page = (events: LiveEvent[], changes?: Partial<Page>): Page =>
  ({ ...identity, events, revision: 'r', reset: true, hasOlder: false, hasNewer: false, ...changes });
const fact = (callId: string, turnId = '') => ({ callId, turnId, explicitError: null, exitCode: null });
const focus = vi.fn();
let host: HTMLElement;
let root: Root;
let places: ReadingPlaces;
let references: ReferenceMatcher | null;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  read.mockReset();
  open.mockReset().mockResolvedValue(undefined);
  focus.mockClear();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  places = new Map();
  references = null;
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function show(changes: Partial<Tracked> = {}, granted = true, linked = false) {
  const session = { id: 'live', harness: { profile: 'claude', agentSession: 'a', ...changes } } as Hosted;
  act(() => root.render(<LiveSession session={session} granted={granted} linked={linked} focusTerminal={focus} places={places} references={references}>
    {reading => <textarea disabled={reading}/>}
  </LiveSession>));
}
const click = async (label: string) => {
  const button = [...host.querySelectorAll('button')].find(el => el.textContent?.includes(label) || el.getAttribute('aria-label') === label);
  expect(button, label).toBeDefined();
  await act(async () => button!.click());
};
const tick = async (ms = 1000) => { await act(async () => vi.advanceTimersByTimeAsync(ms)); };

it('pairs parallel results across pages, keeps orphan and standalone errors visible and respects turns', async () => {
  const call = (seq: number, id: string, turn = 'one') => ({ ...event(seq, 'tool', id), tool: 'Read', fact: fact(id, turn) });
  const result = { ...event(3, 'result', 'denied'), fact: { ...fact('b'), explicitError: true } };
  read.mockResolvedValueOnce(page([result, { ...event(4, 'result', 'success'), fact: fact('a') }, event(5, 'error', 'agent failed')], { hasOlder: true }))
    .mockResolvedValueOnce(page([call(1, 'a'), call(2, 'b')], { reset: false, hasNewer: true }));
  show();
  await click('Conversation');
  expect(host.textContent).toContain('denied');
  await click('Load earlier');
  expect(read).toHaveBeenLastCalledWith('live_conversation', { ...identity, before: 3, after: null, revision: 'r' });
  expect(host.textContent).toContain('Read failed');
  expect(host.textContent).toContain('agent failed');
  expect(host.textContent).not.toContain('success');
  await click('Read × 2');
  expect([...host.querySelectorAll('section')].map(e => e.textContent)).toEqual(['ReadaResultsuccess', 'ReadbResultdenied']);
  expect(timeline([call(1, 'a'), call(2, 'b', 'two')])).toHaveLength(2);
});

it('shows one outcome for a call recorded on both sides of a page edge, also after a reopen', async () => {
  const call = (seq: number, command = 'ls', id = 'c') =>
    ({ ...event(seq, 'tool', JSON.stringify({ command })), tool: 'Bash', fact: fact(id, 'one') });
  const denied = { ...event(4, 'result', 'denied'), fact: { ...fact('c'), explicitError: true } };
  const all = [call(1), event(2), call(3), denied, call(5, 'ls', 'd')];
  const once = () => {
    expect(host.textContent).toContain('1 command failed');
    expect(host.querySelectorAll('.error')).toHaveLength(1);
    expect(host.textContent!.match(/requested/g)).toHaveLength(1);
  };
  const details = () => [...host.querySelectorAll('section')].map(e => e.textContent);
  read.mockResolvedValueOnce(page(all.slice(2), { hasOlder: true }))
    .mockResolvedValueOnce(page(all.slice(0, 2), { reset: false, hasNewer: true }))
    .mockResolvedValueOnce(page(all));
  show();
  await click('Conversation');
  once();
  await click('1 command failed');
  expect(details()).toEqual(['BashlsOutputdenied', 'BashlsNo matching result in this view']);
  await click('Load earlier');
  once();
  // The entry the reader opened is now the earlier record of the same call.
  expect(details()).toEqual(['BashlsOutputdenied']);
  await click('1 command failed');
  expect(details()).toEqual([]);
  await click('Terminal');
  places.clear();
  await click('Conversation');
  once();
  await click('1 command failed');
  await click('1 command requested');
  expect(details()).toEqual(['BashlsOutputdenied', 'BashlsNo matching result in this view']);
});

it.each([[true, false], [true, true], [false, false], [false, true]])(
  'shows a result of another namespace beside a command recorded twice, not under it (isError %s, it comes first %s)', async (explicitError, first) => {
    const named = (namespace: string) => ({ ...fact('x', 'one'), namespace });
    const call = (seq: number) => ({ ...event(seq, 'tool', '{"cmd":"ls"}'), tool: 'exec_command', fact: named('functions') });
    const result = (seq: number, namespace: string) =>
      ({ ...event(seq, 'result', 'from ' + namespace), fact: { ...named(namespace), explicitError } });
    const late = first ? [result(3, 'other'), result(4, 'functions')] : [result(3, 'functions'), result(4, 'other')];
    const codex = { provider: 'codex' as const };
    read.mockResolvedValueOnce(page([call(2), ...late], { ...codex, hasOlder: true }))
      .mockResolvedValueOnce(page([call(1)], { ...codex, reset: false, hasNewer: true }));
    show({ profile: 'codex' });
    await click('Conversation');
    const state = explicitError ? 'failed' : 'with a result';
    const errors = () => [...host.querySelectorAll('.error')].map(e => e.textContent);
    const details = () => [...host.querySelectorAll('section')].map(e => e.textContent);
    const [own, further] = late.map(e => e.text);
    // One record: the further result is a row of its own, whichever it is.
    expect(host.textContent).toContain(`1 command ${state} · Result`);
    expect(errors()).toEqual(explicitError ? ['exec_command failed · ' + own, 'Tool failed · ' + further] : []);
    await click('Load earlier');
    // The second record takes a further result of its own namespace only.
    expect(host.textContent).toContain(first ? `2 commands ${state}` : `1 command ${state} · Result`);
    expect(errors()).toEqual(explicitError ? ['exec_command failed · ' + own, (first ? 'exec_command' : 'Tool') + ' failed · ' + further] : []);
    if (!details().length) await click('command');
    expect(details()).toHaveLength(2);
    expect(details()[0]).toContain('ls');
    expect(details()[0]).toContain(own);
    expect(details()[1]).toContain(further);
    expect(details()[1]!.includes('ls')).toBe(first);
  });

it('drops a pending copy of a call when its result arrives on a later page', async () => {
  const call = (seq: number) => ({ ...event(seq, 'tool', '{"command":"ls"}'), tool: 'Bash', fact: fact('c', 'one') });
  const denied = { ...event(3, 'result', 'denied'), fact: { ...fact('c'), explicitError: true } };
  read.mockResolvedValueOnce(page([call(1), call(2)]))
    .mockResolvedValueOnce(page([denied, call(4)], { reset: false, hasOlder: true }))
    .mockResolvedValue(page([], { reset: false, hasOlder: true }));
  show();
  await click('Conversation');
  expect(host.querySelector('article')!.textContent).toBe('▸ 1 command requestedNo result shown · ls');
  await tick();
  expect(host.querySelector('article')!.textContent).toBe('▸ 1 command failedBash failed · denied');
  await click('1 command failed');
  expect(host.querySelectorAll('section')).toHaveLength(1);
});

it('renders reader Markdown without document navigation, active HTML or image loads and labels clipped previews', async () => {
  read.mockResolvedValue(page([{ ...event(1, 'user', '**hello** <script>x()</script> ![x](//example.test/x) [link](file:///a)\nthe cu'), truncated: true },
    event(2, 'assistant', '# Hi\n\n![y](https://example.test/) [web](https://example.test/)\n\n```mermaid\n<img src=x>\n```')]));
  show();
  await click('Conversation');
  expect(host.querySelector('.markdown-body strong')?.textContent).toBe('hello');
  expect(host.querySelector('h1')?.textContent).toBe('Hi');
  expect(host.querySelector('img, script, [href], [data-src], [data-mermaid]')).toBeNull();
  expect([...host.querySelectorAll('a')].map(a => a.textContent)).toEqual(['web']);
  expect(host.textContent).toContain('Preview truncated');
});

it('shows no speaker label but Error, and names the speaker for a screen reader (MCR-507)', async () => {
  read.mockResolvedValue(page([event(1, 'user', 'question'), event(2, 'assistant', 'answer'), event(3, 'error', 'agent failed')]));
  show();
  await click('Conversation');
  const articles = [...host.querySelectorAll('article')];
  // What a person sees: everything but the text the stylesheet hides by this class
  expect(articles.map(a => [...a.children].filter(c => !c.matches('.hs-speaker')).map(c => c.textContent!.trim()))).toEqual([['question'], ['answer'], ['Error', 'agent failed']]);
  // First in its article, and in no way taken from assistive technology
  expect(articles.map(a => a.firstElementChild!.textContent)).toEqual(['You', 'Assistant', 'Error']);
  expect(host.querySelectorAll('.hs-speaker')).toHaveLength(2);
  expect(host.querySelector('article [aria-hidden], article [hidden]')).toBeNull();
});

async function message(text: string, kind: LiveEvent['kind'] = 'assistant', truncated = false) {
  read.mockResolvedValue(page([{ ...event(1, kind, text), truncated }]));
  show();
  await click('Conversation');
  return [...host.querySelectorAll<HTMLElement>('.markdown-body a')];
}
/** Dispatches the event; true when its default action was prevented */
const fire = (el: Element, e: Event) => { act(() => { el.dispatchEvent(e); }); return e.defaultPrevented; };
const press = (key: string, init: KeyboardEventInit = {}) => new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
const mouse = (type: string, init: MouseEventInit = {}) => new MouseEvent(type, { bubbles: true, cancelable: true, ...init });

it.each([
  ['[web](http://example.test/a?b=1&c=2#d)', 'http://example.test/a?b=1&c=2#d'],
  ['[**web**](https://example.test/a)', 'https://example.test/a'],
  ['see https://example.test/bare.', 'https://example.test/bare'],
  ['[mail](mailto:a@example.test?subject=hi)', 'mailto:a@example.test?subject=hi'],
  ['[upper](HTTPS://Example.TEST/A)', 'https://example.test/A'],
  ['[padded](<&#32;https://example.test/>)', 'https://example.test/'],
  ['[label](https://known.test@other.test/)', 'https://known.test@other.test/'],
  ['[example.com](http://example.com/)', 'http://example.com/'],
  ['[example.com](http://example.com)', 'http://example.com/'],
  ['[README.md][1]\n\n[1]: http://README.md', 'http://readme.md/'],
  ['[localhost:8000](http://localhost:8000)', 'http://localhost:8000/'],
  ['<http://example.com>', 'http://example.com/'],
  ['http://example.com/%41', 'http://example.com/%41'],
])('opens the address of %s once, on a click or Enter', async (text, address) => {
  for (const kind of ['user', 'assistant'] as const) {
    const [link, ...more] = await message(text, kind);
    expect(more).toEqual([]);
    expect(link.title).toBe(address);
    expect(link.tabIndex).toBe(0);
    for (const e of [mouse('click'), mouse('click', { metaKey: true }), mouse('click', { ctrlKey: true }), mouse('click', { shiftKey: true }), press('Enter')]) {
      open.mockClear();
      expect(fire(link.firstElementChild ?? link, e)).toBe(true);
      expect(open.mock.calls).toEqual([[address]]);
    }
    open.mockClear();
    fire(link, press('Enter', { repeat: true }));
    fire(link, press('a'));
    fire(link, mouse('auxclick', { button: 1 }));
    fire(link, mouse('contextmenu', { button: 2 }));
    fire(link.closest('p')!, mouse('click'));
    expect(open).not.toHaveBeenCalled();
    await click('Terminal');
  }
});

it.each([
  ['file', '[label](file:///etc/hosts)'],
  ['relative', '[label](docs/a.md)'],
  ['absolute path', '[label](/etc/hosts)'],
  ['protocol-relative', '[label](//example.test/)'],
  ['bare protocol-relative', '//example.com/label'],
  ['fragment', '[label](#part)'],
  ['javascript', '[label](javascript:alert(1))'],
  ['data', '[label](data:text/html,x)'],
  ['data image', '[label](data:image/png;base64,AAAA)'],
  ['mixed-case javascript', '[label](JaVaScRiPt:alert(1))'],
  ['mixed-case file', '[label](FiLe:///etc/hosts)'],
  ['padded javascript', '[label](<  javascript:alert(1)>)'],
  ['padded file', '[label](<&#32;file:///etc/hosts>)'],
  ['another scheme', '[label](vscode://file/a)'],
  ['tel', '[label](tel:123)'],
  ['not an address', '[label](https://)'],
  ['a file name the reader takes for a host', 'label README.md and main.rs'],
  ['a guessed host with a path', 'label example.com/%41 example.com/a%20b example.com/a?b=c'],
  ['a guessed host in a heading, a list, a quote and a table', '# label README.md\n\n- **example.com/a**\n\n> example.com/a\n\n| a |\n|---|\n| example.com/a |'],
  ['an empty label', 'label [](https://example.test/)'],
])('keeps a link as plain text: %s', async (_, text) => {
  expect(await message(text)).toEqual([]);
  const body = host.querySelector('.markdown-body')!;
  expect(body.textContent).toContain('label');
  expect(body.querySelector('[href], [role], [tabindex], [title]')).toBeNull();
  fire(body.querySelector('p')!, mouse('click'));
  fire(body.querySelector('p')!, press('Enter'));
  expect(open).not.toHaveBeenCalled();
});

it('shows the real address, not the label or the title of the Markdown, and leaves the web view nothing to navigate to', async () => {
  const [link, pictured] = await message('[https://known.test](https://other.test/x "https://known.test")\n\n[![shot](https://example.test/i.png "t")](https://example.test/page)');
  expect(link.textContent).toBe('https://known.test');
  expect(pictured.textContent).toBe('shot');
  for (const [el, title] of [[link, 'https://other.test/x'], [pictured, 'https://example.test/page']] as const) {
    expect(Object.fromEntries([...el.attributes].map(a => [a.name, a.value]))).toEqual({ role: 'link', tabindex: '0', title });
  }
  expect(host.querySelector('img, .remote-image, [href], [target], [data-src]')).toBeNull();
  fire(pictured, mouse('click'));
  expect(open.mock.calls).toEqual([['https://example.test/page']]);
});

it('tells a written link from a guessed one beside it, whatever stands between them', async () => {
  const links = await message('example.com [example.com](http://example.com) ![example.com](http://example.com/i) `example.com`\n\n'
    + '```\nexample.com\n```\n\n| [x](docs/a) | example.com/a |\n|---|---|\n| <http://example.com/b> | a@example.com |\n\n[![example.com](i.png)](http://example.com/c) example.com/d');
  expect(links.map(a => a.title)).toEqual(['http://example.com/', 'http://example.com/b', 'mailto:a@example.com', 'http://example.com/c']);
});

it('only selects when a click ends a selection, and drops a failed open', async () => {
  const [link] = await message('[web](https://example.test/) and text');
  const selection = document.getSelection()!;
  selection.selectAllChildren(link);
  fire(link, mouse('click'));
  expect(open).not.toHaveBeenCalled();
  selection.removeAllRanges();
  open.mockRejectedValueOnce(new Error('no browser'));
  await act(async () => { link.click(); });
  expect(open).toHaveBeenCalledOnce();
  expect(host.querySelector('.markdown-body')?.textContent).toContain('web and text');
});

it('holds a click back only for a selection that touches its link', async () => {
  read.mockResolvedValue(page([event(1, 'user', 'other message'), event(2, 'assistant', 'before [**web**](https://example.test/) after')]));
  show();
  await click('Conversation');
  const [other, body] = host.querySelectorAll('.markdown-body p');
  const link = host.querySelector('a')!;
  const label = link.querySelector('strong')!.firstChild!;
  const selection = document.getSelection()!;
  // Assistive technology clicks without clearing the selection first
  for (const [from, start, to, end, opens] of [
    [other.firstChild!, 0, other.firstChild!, 5, 1],
    [body.firstChild!, 0, body.firstChild!, 4, 1],
    [body.lastChild!, 1, body.lastChild!, 4, 1],
    [label, 1, label, 2, 0],
    [other.firstChild!, 0, label, 2, 0],
    [label, 2, body.lastChild!, 4, 0],
    [other.firstChild!, 0, body.lastChild!, 4, 0],
    [label, 1, label, 1, 1],
  ] as const) {
    open.mockClear();
    selection.setBaseAndExtent(from, start, to, end);
    act(() => link.click());
    expect(open, `${start}-${end} ${selection}`).toHaveBeenCalledTimes(opens);
  }
  selection.removeAllRanges();
});

// The service cuts a message at 12,000 characters, wherever that falls
it.each([
  // [the text, the addresses it links whole, those it links cut]
  ['a definition used above', '[notes][r]\n\n[r]: https://docs.example.com', ['https://docs.example.com/'], []],
  ['a definition on two lines', '[notes][r]\n\n[r]:\nhttps://docs.example.com', ['https://docs.example.com/'], []],
  ['an address', 'see https://docs.example.com', ['https://docs.example.com/'], []],
  ['an address in brackets', '[web](<https://a.test/a b', ['https://a.test/a'], []],
  ['a mail address', 'mail support@example.com', ['mailto:support@example.com'], []],
  ['a ticket key', 'see MCR-41', ['https://jira.test/browse/MCR-41'], []],
  ['an issue', 'see #8', ['https://github.test/o/r/issues/8'], []],
  // The label alone would be a link to another definition
  ['a label', '[docs]: https://old.test/\n\n[docs][new na', ['https://old.test/'], []],
  ['an id that goes over the line', '[#88][new\nna', ['https://github.test/o/r/issues/88'], []],
  ['links on earlier lines', '[web][r] MCR-417\n\n[r]: https://a.test/\n\nhttps://b.test/\nMCR-4',
    ['https://a.test/', 'https://jira.test/browse/MCR-417', 'https://b.test/', 'https://jira.test/browse/MCR-4'],
    ['https://a.test/']],
] as const)('links nothing on the last line of a cut message: %s', async (_, text, whole, cut) => {
  references = rules('/hub');
  for (const [truncated, titles] of [[false, whole], [true, cut]] as const) {
    expect((await message(text, 'assistant', truncated)).map(a => a.title), String(truncated)).toEqual(titles);
    await click('Terminal');
  }
});

// What is gone can change what bare text means (MCR-506): where an address ends, whose issue '#88' is
const VENDOR = 'https://github.test/vendor/lib/issues/88', OWN = 'https://github.test/o/r/issues/';
it.each([
  // [the text to the cut, the text after it, the addresses linked whole, those linked cut]
  ['a table header and a mail address', 'https://docs.example.com|ops@example.org\n---|--', '-\nyes|yes', ['https://docs.example.com/', 'mailto:ops@example.org'], []],
  ['a table header and a path', 'https://docs.example.com/path|Name\n---|--', '-\nyes|yes', ['https://docs.example.com/path'], []],
  ['a table header with spaces', '| https://docs.example.com | #7 |\n|---|--', '-|\n| yes | yes |', ['https://docs.example.com/', OWN + 7], []],
  ['a label whose definition is cut', '[#88][r]\n\n[r]: ' + VENDOR.slice(0, -3), VENDOR.slice(-3), [VENDOR], []],
  ['a label whose definition is gone', '[#88][r]\n\nthe la', 'st line\n\n[r]: ' + VENDOR, [VENDOR], []],
  ['a label that is its own id', '[#88]\n\nthe la', 'st line\n\n[#88]: ' + VENDOR, [VENDOR], []],
  ['an ordinary paragraph', 'see https://docs.example.com, a@example.com, #7 and `#8`\n\nthe la', 'st line',
    ['https://docs.example.com/', 'mailto:a@example.com', OWN + 7, OWN + 8], []],
  ['links someone wrote', '[#88](https://a.test/) [web][w] [w] <https://b.test/> <a@example.com> https://c.test/ #7\n\n| [x](https://d.test/) | #7 |\n|---|---|\n\n[w]: https://w.test/\n\nthe la', 'st line',
    ['https://a.test/', 'https://w.test/', 'https://w.test/', 'https://b.test/', 'mailto:a@example.com', 'https://c.test/', OWN + 7, 'https://d.test/', OWN + 7],
    ['https://a.test/', 'https://w.test/', 'https://w.test/', 'https://b.test/', 'mailto:a@example.com', 'https://d.test/']],
] as const)('links only what someone wrote as a link in a cut message: %s', async (_, sent, gone, whole, cut) => {
  for (const setting of [null, rules('/hub')]) {
    references = setting;
    const complete = whole.filter(address => setting || !address.startsWith(OWN));
    for (const [text, truncated, titles] of [[sent + gone, false, complete], [sent, true, cut]] as const) {
      expect((await message(text, 'assistant', truncated)).map(a => a.title), `${!!setting} ${truncated}`).toEqual(titles);
      await click('Terminal');
    }
  }
});

it('keeps the spaces of the last line of a cut message', async () => {
  const last = '        print("a  b")';
  await message(`x\n\n    if ready:\n${last}`, 'assistant', true);
  const rest = host.querySelector('.markdown-body > :last-child')!;
  expect([rest.className, rest.textContent]).toEqual(['hs-rest', last]);
  // happy-dom lays nothing out, so the rule itself
  expect(readFileSync(`${process.cwd()}/src/styles/conversation.css`, 'utf8')).toMatch(/\.hs-rest \{ white-space: pre-wrap; \}/);
});

it('shows a NUL on the last line of a cut message as the rest of it does', async () => {
  for (const fence of ['', '```\n']) {
    await message(`${fence}a\0b\n\nleft\0right`, 'assistant', true);
    expect(host.querySelector('.markdown-body')!.textContent).toMatch(/a\uFFFDb\s+left\uFFFDright/);
    await click('Terminal');
  }
});

it('shows all the text of a cut message, its last line as plain text', async () => {
  for (const [text, shown, code] of [
    ['长'.repeat(12000), '长'.repeat(12000)],
    ['**one**\r\n- two\n<b>**th', 'one two <b>**th'],
    ['https://a.test/x|a@b.test, `c.test`\nla', 'https://a.test/x|a@b.test, c.test la'],
    // In the code block still open there, also in a list; not in one that ended
    ['```\nlet a = 1\n\n  let b', 'text let a = 1 let b', 'let a = 1\n\n  let b'],
    ['```\nlet a', 'text let a', 'let a'],
    ['- ```\n  let a\n  let b', 'text let a let b', 'let a\n  let b'],
    ['```\nlet a\n```\nlet b', 'text let a let b', 'let a\n'],
    ['```\nlet a\n```\n```mermaid\ngraph TD\nA --', 'text let a graph TD A --', 'let a\n'],
  ]) {
    expect(await message(text, 'user', true)).toEqual([]);
    const body = host.querySelector('.markdown-body')!;
    expect(body.textContent!.replace(/\s+/g, ' ').trim()).toBe(shown);
    expect(body.querySelector('b')).toBeNull();
    expect(body.querySelector('pre code')?.textContent).toBe(code);
    await click('Terminal');
  }
});

it('opens nothing on the click that ends a drag which selected nothing, and holds no later click back', async () => {
  const [link] = await message('before [**web**](https://example.test/) after');
  const label = link.querySelector('strong')!;
  const at = (type: string, x: number, y = 5, init: MouseEventInit = {}) => fire(label, mouse(type, { clientX: x, clientY: y, detail: 1, ...init }));
  const opens = (times: number) => { expect(open).toHaveBeenCalledTimes(times); open.mockClear(); };
  document.getSelection()!.removeAllRanges();
  // Chromium leaves the selection collapsed when a drag starts just inside a bold link
  for (const moves of [[60, 112], [112], [60, 10], []]) {
    at('mousedown', 10);
    moves.forEach(x => at('mousemove', x, 5, { buttons: 1 }));
    at('mouseup', moves[1] ?? 62);
    expect(at('click', moves[1] ?? 62)).toBe(false);
    opens(0);
  }
  // Jitter is no drag, and a press starts anew
  at('mousedown', 10);
  at('mousemove', 12, 7, { buttons: 1 });
  at('mouseup', 11, 6);
  expect(at('click', 11, 6)).toBe(true);
  opens(1);
  // A press that ended elsewhere: assistive technology, the keyboard and the next press still open
  at('mousedown', 10);
  at('mousemove', 60, 5, { buttons: 1 });
  fire(document.body, mouse('mouseup', { clientX: 400, clientY: 400 }));
  act(() => link.click());
  opens(1);
  fire(link, press('Enter'));
  opens(1);
  at('mousedown', 80);
  at('mouseup', 80);
  at('click', 80);
  opens(1);
});

it('follows a press over the whole document, and leaves no listener behind', async () => {
  // The mouse listeners on the document; adding the same one twice is one
  const listeners: Record<string, Set<unknown>> = { mousemove: new Set(), mouseup: new Set(), dragend: new Set() };
  const listening = () => Object.values(listeners).map(set => set.size);
  for (const [name, change] of [['addEventListener', 'add'], ['removeEventListener', 'delete']] as const) {
    const real = document[name].bind(document) as (...args: unknown[]) => void;
    vi.spyOn(document, name).mockImplementation((...args: unknown[]) => {
      listeners[args[0] as string]?.[change](args[1]);
      real(...args);
    });
  }
  const text = 'before [**web**](https://example.test/) after';
  read.mockResolvedValue(page([event(1, 'assistant', text), event(2, 'user', text)]));
  show();
  await click('Conversation');
  const [link, other] = host.querySelectorAll('.markdown-body a');
  const label = link.querySelector('strong')!, body = link.closest('.markdown-body')!, outside = body.parentElement!;
  const at = (el: Element | Document, type: string, y: number, init: MouseEventInit = {}) =>
    fire(el as Element, mouse(type, { clientX: 100, clientY: y, detail: 1, ...init }));
  const opens = (times: number) => { expect(open).toHaveBeenCalledTimes(times); open.mockClear(); };
  document.getSelection()!.removeAllRanges();
  // Out of the message within 3 px of the press, and back to the same place. WebKit
  // may give no button in a drag it handles late.
  for (const [el, buttons] of [[outside, 1], [document, 1], [outside, 0]] as const) {
    at(label, 'mousedown', 30);
    // The message may render again while the button is down
    references = rules('/hub');
    show();
    [29, 28, 27, 26, 16, 26, 28].forEach(y => at(el, 'mousemove', y, { buttons }));
    at(label, 'mousemove', 30, { buttons });
    at(label, 'mouseup', 30);
    expect(listening()).toEqual([0, 0, 0]);
    expect(at(label, 'click', 30)).toBe(false);
    opens(0);
  }
  // Another button changes nothing: pressed in this message or another one, released before the primary one or after it
  for (const [el, y] of [[label, 30], [other, 80]] as const) for (const first of [0, 1]) {
    at(label, 'mousedown', 30);
    at(outside, 'mousemove', 10, { buttons: 1 });
    at(el, 'mousemove', y, { buttons: 1 });
    at(el, 'mousedown', y, { button: 1, buttons: 5 });
    at(label, 'mousemove', 30, { buttons: 5 });
    if (first === 1) at(label, 'mouseup', 30, { button: 1, buttons: 1 });
    at(label, 'mouseup', 30, { buttons: first ? 0 : 4 });
    expect(at(label, 'click', 30), `${y} ${first}`).toBe(false);
    if (first === 0) at(label, 'mouseup', 30, { button: 1 });
    expect(listening()).toEqual([0, 0, 0]);
    ['mousedown', 'mouseup', 'click'].forEach(type => at(label, type, 30));
    expect(open, `${y} ${first}`).toHaveBeenCalledOnce();
    open.mockClear();
  }
  at(label, 'mousedown', 30, { button: 1, buttons: 4 });
  expect(listening()).toEqual([0, 0, 0]);
  at(label, 'mouseup', 30, { button: 1 });
  // The press ends outside, or as a drag of selected text (no mouseup): a later click opens, also one that no press began
  for (const [el, end] of [[outside, 'mouseup'], [label, 'dragend']] as const) for (const presses of [true, false]) {
    at(label, 'mousedown', 30);
    at(outside, 'mousemove', 10, { buttons: 1 });
    at(el, end, 10);
    expect(listening()).toEqual([0, 0, 0]);
    if (presses) ['mousedown', 'mouseup'].forEach(type => at(label, type, 30));
    expect(at(label, 'click', 30)).toBe(true);
    opens(1);
  }
  // No more does a move without a button, with no press or after one whose end the page never saw
  for (const lost of [false, true]) {
    if (lost) at(label, 'mousedown', 30);
    at(label, 'mousemove', 60);
    at(label, 'click', 60);
    opens(1);
  }
  // A press whose end was not seen adds no second pair, also in another message, and none is left when they go
  at(other, 'mousedown', 30);
  expect(listening()).toEqual([1, 1, 1]);
  act(() => root.render(null));
  expect(body.isConnected).toBe(false);
  expect(listening()).toEqual([0, 0, 0]);
});

const SETTINGS: ReferenceSettings = {
  jira: [{ site: 'https://jira.test', projects: ['MCR'] }],
  repos: [{ folder: '/hub', kind: 'github', url: 'https://github.test/o/r' }, { folder: '/lab', kind: 'gitlab', url: 'https://gitlab.test/g/p' }],
};
const rules = (folder: string, settings = SETTINGS) => referenceMatcher(rulesFor(folder, settings));
const HASH = 'be6884b', LONG = 'be6884b0123456789abcdef0123456789abcdef0';

it('links the short forms to the addresses the terminal\'s matcher gives, in text and inline code', async () => {
  for (const [folder, forms] of [['/hub/wt', ['MCR-417', '#88', 'a/b#7', HASH, LONG]], ['/lab', ['MCR-417', '#88', '!42', 'a/b/c!7', HASH]]] as const) {
    references = rules(folder);
    for (const kind of ['user', 'assistant'] as const) {
      // At the start and the end, several in one text node, next to punctuation, and in a heading, a list and a table
      const text = forms.join(' ');
      const around = forms.map(f => `(${f}), ${f}: "${f}".`).join(' ');
      const links = await message([text, around, forms.map(f => '`' + f + '`').join(' '), `# On ${forms[0]}`, `- item ${forms[1]}`, `| a |\n|---|\n| ${forms[0]} |`].join('\n\n'), kind);
      const said = [...forms, ...forms.flatMap(f => [f, f, f]), ...forms, forms[0], forms[1], forms[0]];
      expect(links.map(a => [a.textContent, a.title])).toEqual(said.map(f => [f, references!(f)[0].url]));
      expect(links.filter(a => a.parentElement!.tagName === 'CODE').map(a => a.textContent)).toEqual(forms);
      expect(Object.fromEntries([...links[0].attributes].map(a => [a.name, a.value]))).toEqual({ role: 'link', tabindex: '0', title: links[0].title, class: 'hs-reference' });
      // Nothing is added to the text, for copying
      expect(host.querySelector('.markdown-body p')!.textContent).toBe(text);
      open.mockClear();
      expect(fire(links[1], mouse('click'))).toBe(true);
      expect(fire(links[0], press('Enter'))).toBe(true);
      expect(open.mock.calls).toEqual([[links[1].title], [links[0].title]]);
      await click('Terminal');
    }
  }
});

it('keeps a project and its number together over a line break or a no-break space (MCR-829)', async () => {
  const app = { folder: '/hub', kind: 'gitlab', url: 'https://gitlab.test/g/backend', isDefault: true } as const;
  const ui = { folder: '/hub', kind: 'gitlab', url: 'https://gitlab.test/g/frontend' } as const;
  const text = 'See frontend\n!123 and frontend\u00a0!124, then !5';
  references = rules('/hub', { jira: [], repos: [app, ui] });
  expect((await message(text)).map(a => a.title)).toEqual([
    'https://gitlab.test/g/frontend/-/merge_requests/123', 'https://gitlab.test/g/frontend/-/merge_requests/124', 'https://gitlab.test/g/backend/-/merge_requests/5']);
  await click('Terminal');
  // Two projects of that name: none is meant, and never the default
  references = rules('/hub', { jira: [], repos: [app, ui, { ...ui, url: 'https://gitlab.test/other/frontend' }] });
  expect((await message(text)).map(a => [a.textContent, a.title])).toEqual([['!5', 'https://gitlab.test/g/backend/-/merge_requests/5']]);
});

it('keeps as text a form the setting does not name, one in a code block or a refused link, and one cut by markup', async () => {
  const text = `MCR-1 #2 !3 ${HASH}`;
  expect(await message(text)).toEqual([]);
  expect(host.querySelector('.markdown-body')!.textContent).toContain(text);
  await click('Terminal');
  references = rules('/elsewhere');
  expect((await message(text + ' OTHER-1')).map(a => a.textContent)).toEqual(['MCR-1']);
  await click('Terminal');
  references = rules('/hub');
  for (const plain of [
    '```be6884b\nMCR-1 #2\n```', '    MCR-1 #2', '```mermaid\nMCR-1 #2\n```',
    '[MCR-1 `#2`](docs/a.md)', `[${HASH}](tel:1)`, `${HASH}.rs`,
    'MCR-41**7**', '**MCR**-417', 'MCR-4`17`', 'x`MCR-417`', '`MCR-417`-ladder', '#8*8*', '**#8**8',
    'mcr-417-ladder PR#88 docs/MCR-1 !3',
  ]) {
    expect(await message(plain), plain).toEqual([]);
    expect(host.querySelector('.markdown-body [title], .markdown-body [role]'), plain).toBeNull();
    await click('Terminal');
  }
  // A link keeps its own address; the form beside it has its own
  const links = await message('[see MCR-1](https://example.test/) https://example.test/MCR-2 MCR-3');
  expect(links.map(a => a.title)).toEqual(['https://example.test/', 'https://example.test/MCR-2', 'https://jira.test/browse/MCR-3']);
});

it('links a short form in a link the Markdown parser refuses, whose text stays as written (MCR-506)', async () => {
  references = rules('/hub');
  for (const address of ['file:///tmp/test', 'javascript:alert(1)', 'data:text/html,x', 'data:image/svg+xml,x', 'data:image/avif;base64,aa']) {
    const links = await message(`[MCR-1](${address})`);
    expect(links.map(a => [a.textContent, a.title])).toEqual([['MCR-1', 'https://jira.test/browse/MCR-1']]);
    expect(host.querySelector('.markdown-body')!.textContent!.trim()).toBe(`[MCR-1](${address})`);
    await click('Terminal');
  }
});

it('ends a refused link where another link stands in its label, and links a short form after that', async () => {
  references = rules('/hub');
  const links = await message('[MCR-1 <https://a.test> MCR-2](tel:1)\n\n[MCR-3](data:image/png;base64,aa)');
  expect(links.map(a => a.title)).toEqual(['https://a.test/', 'https://jira.test/browse/MCR-2']);
});

it('takes no class, id or data attribute from the text of a message', async () => {
  references = rules('/hub');
  const names = 'hs-speaker remote-image error hs-reference markdown-body code-block-header code-block-wrapper mermaid-container';
  const body = 'MCR-417 #88 https://example.test/';
  for (const info of [names, `js ${names}`, 'remote-image', 'js" data-mermaid="x" id="y', 'mermaid remote-image']) {
    const links = await message(`~~~${info}\n${body}\n~~~\n\n- > ~~~${info}\n  > ${body}\n  > ~~~\n\n# hs-speaker {.error #id}\n\n![a](https://example.test/i "remote-image")`);
    expect(links, info).toEqual([]);
    const root = host.querySelector('.markdown-body')!;
    expect([...root.querySelectorAll('pre > code')].map(code => code.textContent)).toEqual([body + '\n', body + '\n']);
    const attributes = [...root.querySelectorAll('*')].flatMap(el => [...el.attributes].map(a => a.name === 'data-line' ? a.name : `${a.name}=${a.value}`));
    expect([...new Set(attributes)].sort()).toEqual(['class=code-block-header', 'class=code-block-language', 'class=code-block-wrapper', 'data-line']);
    await click('Terminal');
  }
});

it('does not look for short forms in a code block', async () => {
  const matcher = vi.fn(rules('/hub')!);
  references = matcher;
  await message('MCR-1\n\n```MCR-2\nMCR-3 https://example.test/))))\n```\n\n    MCR-4\n\n```mermaid\nMCR-5\n```');
  expect(matcher.mock.calls.map(([text]) => text.trim()).filter(Boolean)).toEqual(['MCR-1']);
});

it('keeps a ticket key on one line as a short form and as a link in full, and lets a longer label wrap (MCR-505)', async () => {
  references = rules('/hub');
  const key = (label: string) => `[${label}](https://jira.test/browse/MCR-502)`;
  const links = await message(`| a | b |\n|---|---|\n| ${key('MCR-502')} | MCR-502 |\n| ${key('`INFRA-285`')} | ${key('MCR-502 and more')} |\n| ${key('a-long-label')} | https://jira.test/browse/MCR-502 |`);
  expect(links.map(a => [a.textContent, a.className])).toEqual([['MCR-502', 'hs-reference'], ['MCR-502', 'hs-reference'],
    ['INFRA-285', 'hs-reference'], ['MCR-502 and more', ''], ['a-long-label', ''], ['https://jira.test/browse/MCR-502', '']]);
});

it('leaves the short forms of tool detail and errors as text', async () => {
  references = rules('/hub');
  read.mockResolvedValue(page([{ ...event(1, 'tool', 'MCR-1'), tool: 'Read', fact: fact('a') },
    { ...event(2, 'result', 'MCR-2 #3'), fact: { ...fact('a'), explicitError: true } }, event(3, 'error', 'MCR-4')]));
  show();
  await click('Conversation');
  await click('Read');
  for (const form of ['MCR-1', 'MCR-2 #3', 'MCR-4']) expect(host.textContent).toContain(form);
  expect(host.querySelector('a')).toBeNull();
});

it('follows a changed setting with the session open, and reads a message once until then', async () => {
  const matcher = vi.fn(rules('/hub')!);
  references = matcher;
  expect((await message('MCR-1 and NEW-2')).map(a => a.title)).toEqual(['https://jira.test/browse/MCR-1']);
  matcher.mockClear();
  await tick(3000);
  show();
  expect(read.mock.calls.length).toBeGreaterThan(3);
  expect(matcher).not.toHaveBeenCalled();
  references = rules('/hub', { jira: [{ site: 'https://new.test', projects: ['NEW'] }], repos: [] });
  show();
  expect([...host.querySelectorAll('a')].map(a => a.title)).toEqual(['https://new.test/browse/NEW-2']);
  references = null;
  show();
  expect(host.querySelector('a')).toBeNull();
});

it('discards late A replies across A → B → A, revocation and foreign identity under a permission notice', async () => {
  let resolve!: (p: Page) => void;
  read.mockReturnValueOnce(new Promise(done => { resolve = done; })).mockResolvedValue(page([event(1, 'assistant', 'fresh')]));
  show();
  await click('Conversation');
  await tick(3000);
  expect(read).toHaveBeenCalledTimes(1);
  show({ agentSession: 'b' });
  expect(host.querySelector('.hs-feed')).toBeNull();
  show();
  await click('Conversation');
  await act(async () => resolve(page([event(1, 'assistant', 'stale')])));
  expect(host.textContent).toContain('fresh');
  expect(host.textContent).not.toContain('stale');
  show({ foreign: '', attention: { kind: 'permission', text: 'Allow?', since: 1 } });
  expect(host.textContent).not.toContain('fresh');
  expect(host.querySelector('.hs-view-switch')).toBeNull();
  show();
  await click('Conversation');
  show({}, false);
  expect(host.textContent).not.toContain('fresh');
  show({ profile: 'shell' });
  expect(host.querySelector('.hs-view-switch')).toBeNull();
  show({ agentSession: null });
  expect(host.querySelector('.hs-view-switch')).toBeNull();
  await tick();
  expect(read).toHaveBeenCalledTimes(3);
});

it('hands off a Codex prompt immediately even during a read and reveals the terminal for peer links', async () => {
  read.mockReturnValue(new Promise(() => {}));
  show({ profile: 'codex' });
  const input = host.querySelector('textarea')!;
  input.value = 'draft';
  await click('Conversation');
  expect(input.closest('[inert]')).toBeTruthy();
  show({ profile: 'codex', attention: { kind: 'permission', text: 'Allow?', since: 1 } });
  expect(host.textContent).toContain('Allow?');
  await click('Open Terminal');
  expect(focus).toHaveBeenCalledOnce();
  expect(host.querySelector('textarea')).toBe(input);
  expect(input.value).toBe('draft');
  expect(input.closest('[inert]')).toBeNull();
  await click('Conversation');
  show({ profile: 'codex' }, true, true);
  expect(input.closest('[inert]')).toBeNull();
});

it('follows from empty, drains bursts within a bounded window, resets reused sequences and rejects wrong providers', async () => {
  const batch = (n: number) => page(Array.from({ length: 50 }, (_, i) => event(n + i)), { reset: false, hasNewer: n < 301 });
  read.mockResolvedValueOnce(page([]));
  for (let i = 1; i <= 301; i += 50) read.mockResolvedValueOnce(batch(i));
  read.mockResolvedValueOnce(page([event(1, 'assistant', 'replacement')], { revision: 'next' }))
    .mockResolvedValueOnce(page([event(2, 'assistant', 'wrong')], { provider: 'codex' }));
  show();
  await click('Conversation');
  await tick(1050);
  expect(read.mock.calls[1][1]).toEqual({ ...identity, revision: 'r', after: 0, before: null });
  expect(host.querySelectorAll('article')).toHaveLength(150);
  expect(host.textContent).toContain('Answer 350');
  await tick();
  expect(host.textContent).toContain('replacement');
  expect(host.textContent).not.toContain('Answer 350');
  await tick();
  expect(host.textContent).toContain('Transcript unavailable');
  expect(host.querySelector('article')).toBeNull();
});

it('keeps a scrolled anchor on prepend and reloads that place without caching text', async () => {
  read.mockResolvedValueOnce(page([event(3), event(4)], { hasOlder: true }))
    .mockResolvedValueOnce(page([event(1), event(2)], { reset: false, hasNewer: true }))
    .mockResolvedValueOnce(page([event(3), event(4)], { reset: false, hasOlder: true }));
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function(this: HTMLElement) {
    const rows = [...host.querySelectorAll('article')];
    const top = this.tagName === 'ARTICLE' ? rows.indexOf(this) * 100 - this.parentElement!.scrollTop : 0;
    return new DOMRect(0, top, 400, 100);
  });
  show();
  await click('Conversation');
  const el = host.querySelector<HTMLElement>('.hs-feed-scroll')!;
  Object.defineProperties(el, { scrollHeight: { value: 200 }, clientHeight: { value: 100 } });
  el.scrollTop = 25;
  act(() => el.dispatchEvent(new Event('scroll')));
  await click('Load earlier');
  expect(el.scrollTop).toBe(225);
  await click('Terminal');
  expect(JSON.stringify([...places])).not.toContain('Answer');
  await click('Conversation');
  expect(read).toHaveBeenLastCalledWith('live_conversation', { ...identity, revision: 'r', after: 2, before: null });
  expect(host.querySelector('.hs-feed-scroll')!.scrollTop).toBe(25);
});

it('preserves an expanded orphan on prepend, shows nonzero exits and bounds a long preview', async () => {
  const result = { ...event(2, 'result', '界'.repeat(12000)), fact: { ...fact('cmd'), exitCode: 7 }, truncated: true };
  read.mockResolvedValueOnce(page([result], { hasOlder: true }))
    .mockResolvedValueOnce(page([{ ...event(1, 'tool', '{"command":"ls"}'), tool: 'Bash', fact: fact('cmd') }], { reset: false, hasNewer: true }));
  show();
  await click('Conversation');
  expect(host.textContent).toContain('exit 7');
  expect(host.textContent!.length).toBeLessThan(500);
  await click('Result');
  await click('Load earlier');
  expect(host.textContent).toContain('1 command failed');
  expect(host.textContent).toContain('界'.repeat(12000));
  expect(host.textContent).toContain('Preview truncated');
  await click('1 command failed');
  expect(host.textContent).toContain('Bash failed (exit 7)');
  expect(host.querySelector('section')).toBeNull();
});

it('ignores a delayed poll after revocation and fails closed on a denied read after regrant', async () => {
  let resolve!: (p: Page) => void;
  read.mockResolvedValueOnce(page([event(1)])).mockReturnValueOnce(new Promise(done => { resolve = done; }))
    .mockRejectedValueOnce(new Error('grant missing'));
  show();
  await click('Conversation');
  await tick();
  show({}, false);
  show();
  await click('Conversation');
  await act(async () => resolve(page([event(2)], { reset: false })));
  expect(host.textContent).toContain('Transcript unavailable');
  expect(host.querySelector('article')).toBeNull();
  expect(host.querySelector('[inert]')).toBeNull();
  await tick();
  expect(read).toHaveBeenCalledTimes(3);
});

it('suspends transcript reads while hidden and requests a fresh binding on return', async () => {
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  read.mockResolvedValueOnce(page([event(1)])).mockResolvedValueOnce(page([event(2)]));
  show();
  await click('Conversation');
  hidden.mockReturnValue(true);
  act(() => document.dispatchEvent(new Event('visibilitychange')));
  await tick(5000);
  expect(read).toHaveBeenCalledTimes(1);
  expect(host.textContent).not.toContain('Answer 1');
  hidden.mockReturnValue(false);
  await act(async () => { document.dispatchEvent(new Event('visibilitychange')); });
  expect(host.textContent).toContain('Answer 2');
});

it('waits between empty index catch-up pages and stops draining when the index finishes', async () => {
  read.mockResolvedValueOnce(page([], { hasNewer: true }))
    .mockResolvedValueOnce(page([], { reset: false, hasNewer: true }))
    .mockResolvedValue(page([], { reset: false }));
  show();
  await click('Conversation');
  await tick(2100);
  expect(read).toHaveBeenCalledTimes(3);
  expect(host.textContent).not.toContain('Load newer');
});
