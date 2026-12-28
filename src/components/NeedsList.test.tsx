// @vitest-environment happy-dom
import { act, useRef } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import NeedsList, { NeedsButton, TARGET_MARK_MS, TARGET_WAIT_MS } from './NeedsList';
import { SETTLE_MS } from './useSettleGuard';
import CockpitPanel, { CLOSED_POLL_MS, OPEN_POLL_MS, EXTRA_READ_GAP_MS, READ_TIMEOUT_MS, useCockpit } from './CockpitPanel';
import { needsList } from '../utils/needs';
import { harnessApi, type Cockpit, type CockpitAction, type CockpitLink, type CockpitRow, type Hosted } from '../utils/harness';
import { useReferenceLinks } from '../utils/referenceLinks';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { cockpit: vi.fn(), cockpitAct: vi.fn(), clearDraft: vi.fn() } }));
const openUnitDraft = vi.hoisted(() => vi.fn());
vi.mock('./units/UnitStart', () => ({ openUnitDraft }));
const age = vi.hoisted(() => ({ text: 'a while ago' }));
vi.mock('../utils/agent', () => ({ formatAge: () => age.text }));

type Mark = NonNullable<NonNullable<Hosted['harness']>['attention']>;
const session = (id: string, name: string, attention: Mark | null = null, over: Partial<Hosted> = {}): Hosted => ({ id, pid: 1, argv: ['claude'], cwd: '/work', started: 1, cols: 80, rows: 24, title: '', lastOutput: 1, exit: null, meta: { label: 'Claude Code', profile: 'claude' }, harness: { name, named: true, profile: 'claude', state: 'idle', attention } as Hosted['harness'], ...over });
const label = (h: Hosted) => h.harness?.name ?? h.id;
const need = (id: string, by: string, over: Partial<CockpitAction> = {}): CockpitAction => ({ id, title: `About ${id}`, kind: 'decision', by, where: { session: by }, options: ['Yes', 'No'], risk: 'reversible', need: true, updated: 5, ...over });
const cockpit = (...actions: CockpitAction[]): Cockpit => ({ schema: 2, version: 1, updated: 1, sessions: {}, tracks: [], actions });
/** The same with the service's own rows (`needs.rs`), which alone say what counts */
const served = (...rows: CockpitRow[]): Cockpit => ({ ...cockpit(...rows), rows });
const counts = (a: CockpitAction, over: Partial<CockpitRow> = {}): CockpitRow => ({ ...a, waits: true, ...over });
const goneReport: CockpitRow = { id: 'report:g1:7', title: 'It ended with an open report for you', kind: 'report', derived: 'report', where: { session: 'g1' }, since: 7, detail: 'the key is gone, and nobody can deploy', waits: true, endedReport: 'g1' };
const builder = session('b1', 'Builder');
const reviewer = session('r1', 'Reviewer');
const gone = session('g1', 'Old lead', { kind: 'assessment', report: 'needs_human', text: 'Needs you: the key is gone, and nobody can deploy', since: 7 } as Mark, { exit: { code: 0, signal: null, at: 9 } });
const built = session('d1', 'Packer', { kind: 'notification', report: 'done', text: 'Done: the build', since: 6 } as Mark);

type Props = Parameters<typeof NeedsList>[0];
const calls = { open: [] as string[], placed: [] as [string, boolean][], seen: [] as { id: string; since: number }[][], closed: 0, roots: 0, offersSeen: 0 };
let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const box = () => document.querySelector<HTMLElement>('.nl-list')!;
const opener = () => host.querySelector<HTMLButtonElement>('.nl-button')!;
const text = (t: string, inside: ParentNode = box()) => [...inside.querySelectorAll('button')].find(b => b.textContent === t) as HTMLButtonElement;
/** A click of a mouse, as a browser counts it; `button.click()` is the keyboard's */
const mouse = async (el: Element) => { await act(async () => { el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 })); }); await flush(); };
/** A mouse click on a list that has stood still since it opened; needs the fake Date */
const settled = async (el: Element) => { vi.setSystemTime(Date.now() + SETTLE_MS); await mouse(el); };
const pointerDown = async (el: Element) => { await act(async () => { el.dispatchEvent(new Event('pointerdown', { bubbles: true })); }); };
const key = async (el: Element, k: string, over: KeyboardEventInit = {}) => { await act(async () => { el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...over })); }); };

// Button and list from one `needsList`, as Live draws them
function View({ read, hosted, open = true, ...rest }: { read: Props['read']; hosted: Hosted[]; open?: boolean } & Partial<Props>) {
  const anchor = useRef<HTMLButtonElement>(null);
  const list = needsList(read.cockpit, hosted, true);
  return <>
    <NeedsButton list={list} read={read} open={open} anchor={anchor} onToggle={() => {}}/>
    {open && <NeedsList list={list} read={read} hosted={hosted} label={label} anchor={anchor} focus={null} onOpen={id => calls.open.push(id)} onPlaced={(id, shown) => calls.placed.push([id, shown])} onSeen={async marks => { calls.seen.push(marks); }} onRoots={() => { calls.roots++; }} onOfferSeen={async () => { calls.offersSeen++; }} onClose={() => { calls.closed++; }} {...rest}/>}
  </>;
}
const show = async (c: Cockpit | null, hosted: Hosted[], rest: Partial<Parameters<typeof View>[0]> = {}) => { await act(async () => root.render(<View read={{ cockpit: c, error: '' }} hosted={hosted} {...rest}/>)); await flush(); };

beforeEach(() => {
  vi.resetAllMocks();
  calls.open = []; calls.placed = []; calls.seen = []; calls.closed = 0; calls.roots = 0; calls.offersSeen = 0;
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(() => { act(() => root.unmount()); host.remove(); vi.restoreAllMocks(); });

describe('the number and the rows', () => {
  it('are the same, folded rows included, and an ended session\'s report alone counts as one', async () => {
    const many = Array.from({ length: 5 }, (_, i) => need(`q${i}`, 'b1'));
    await show(cockpit(...many, need('old', 'r1', { ownerTyped: 9 })), [builder, reviewer, gone, built]);
    expect(opener().textContent).toBe('6 need you');
    expect(opener().getAttribute('aria-label')).toBe('6 need you, 1 done to look at');
    expect(box().querySelector('h3')!.textContent).toBe('Needs you · 6');
    await act(async () => text('2 more from Builder').click());
    expect(box().querySelectorAll('[aria-label="Needs you"] [data-action]')).toHaveLength(6);
    expect(box().querySelector('[aria-label="Answered or ended since"]')!.querySelectorAll('[data-action]')).toHaveLength(1);
    await show(cockpit(), [gone]);
    expect(opener().textContent).toBe('1 needs you');
    expect(box().querySelectorAll('[aria-label="Needs you"] [data-action]')).toHaveLength(1);
  });

  it('hold a row that is of no session: it says all of it and has no button (MCR-724)', async () => {
    await show(served({ id: 'journal', kind: 'external', derived: 'report', title: 'The history of your sessions is not being recorded', detail: 'See if the disk is full.', waits: true }), [builder]);
    expect(opener().textContent).toBe('1 needs you');
    const row = box().querySelector('[data-action="journal"]')!;
    expect(row.textContent).toContain('See if the disk is full.');
    expect(row.querySelectorAll('button')).toHaveLength(0);
  });

  it('stand under what the person does with them, and the number stays the number of rows', async () => {
    const asks = (over = {}) => session('w1', 'Writer', { kind: 'assessment', report: 'needs_human', text: 'Needs you: a review by Ann', since: 9, ...over } as Mark);
    const all = cockpit(need('q1', 'b1'), need('view', 'r1', { kind: 'live_check', options: undefined }), { id: 'prompt:r1', title: 'Reviewer asks', kind: 'answer_prompt', derived: 'prompt', where: { session: 'r1' }, since: 5 });
    const groups = () => [...box().querySelectorAll('[aria-label="Needs you"] h4')].map(h => [h.textContent, h.nextElementSibling!.getAttribute('aria-label'), [...h.nextElementSibling!.querySelectorAll('[data-action]')].map(r => r.getAttribute('data-action'))]);
    await show(all, [builder, reviewer, asks({ answerFrom: 'someone_else' })]);
    expect(groups()).toEqual([
      ['Answer a prompt', 'Answer a prompt', ['prompt:r1']],
      ["Get someone's approval", "Get someone's approval", ['mark:w1']],
      ['Decide', 'Decide', ['q1']],
      ['Do it yourself', 'Do it yourself', ['view']],
    ]);
    expect([opener().textContent, box().querySelector('h3')!.textContent]).toEqual(['4 need you', 'Needs you · 4']);
    // A report that does not say whose answer it is, as every one made before: the person's own
    await show(all, [builder, reviewer, asks()]);
    expect(groups().map(g => g[2])).toEqual([['prompt:r1'], ['mark:w1', 'q1'], ['view']]);
    expect(opener().textContent).toBe('4 need you');
  });

  it('are quiet at zero, with a dot while Done holds something', async () => {
    await show(cockpit(), [builder]);
    expect(opener().textContent).toBe('0 need you');
    expect(opener().querySelector('.nl-dot')).toBeNull();
    expect(box().textContent).toContain('Nothing needs you.');
    await show(cockpit(), [builder, built]);
    expect(opener().classList.contains('needs')).toBe(false);
    expect(opener().querySelector('.nl-dot')).not.toBeNull();
    expect(box().querySelector('[data-done="d1"]')!.textContent).toContain('the build');
  });

  it('make no claim before the first good read or after a failed one', async () => {
    await show(null, [builder]);
    expect(opener().textContent).toBe('reading…');
    expect(box().textContent).not.toContain('Nothing needs you');
    await show(cockpit(), [builder], { read: { cockpit: cockpit(), error: 'no answer from the harness service in 10 s' } });
    expect(opener().textContent).toBe('could not be read');
    expect(box().querySelector('[role="alert"]')!.textContent).toContain('could not be read');
    expect(box().textContent).not.toContain('Nothing needs you');
  });

  it('say after a failed read that the rows are old, also when only those behind or under Done are left', async () => {
    const old = 'The rows here are from the last good read.';
    const failed = (c: Cockpit | null) => ({ read: { cockpit: c, error: 'no answer' } });
    const asks = cockpit(need('q1', 'b1')); const behind = cockpit(need('q1', 'b1', { ownerTyped: 9 }));
    await show(asks, [builder], failed(asks));
    expect(box().textContent).toContain(old);
    await show(behind, [builder], failed(behind));
    expect(box().textContent).toContain(old);
    await show(cockpit(), [built], failed(cockpit()));
    expect(box().textContent).toContain(old);
    await show(cockpit(), [builder], failed(cockpit()));
    expect(box().textContent).not.toContain(old);
  });
});

describe('a row', () => {
  beforeEach(() => { vi.useFakeTimers({ toFake: ['Date'] }); });
  afterEach(() => { vi.useRealTimers(); });

  it('says what is asked in a word, the session and the reason, and opens that session', async () => {
    await show(cockpit(need('q1', 'b1', { why: 'Two reviews disagree.' })), [builder]);
    const row = box().querySelector('[data-action="q1"]')!;
    expect(row.querySelector('.nl-word')!.textContent).toBe('Decide');
    expect(row.querySelector('.nl-open')!.textContent).toBe('Builder About q1');
    expect(row.textContent).toContain('Two reviews disagree.');
    await settled(row.querySelector('.nl-open')!);
    expect(calls.open).toEqual(['b1']);
    expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
  });

  it.each([
    ['prompt', 'answer_prompt', 'Delivery lead', 'Delivery lead asks for your answer in its terminal'],
    ['held', 'held_line', 'Mail agent', 'Messages and tasks for Mail agent wait for a line you have not sent there'],
  ] as const)('keeps the %s title as one clickable sentence with the session named once', async (derived, kind, name, title) => {
    await show(cockpit(need(derived + ':b1', 'b1', { derived, kind, title, options: undefined })), [session('b1', name)]);
    const button = box().querySelector('button.nl-open')!;
    expect(button.textContent).toBe(title);
    expect(button.querySelector('.nl-session')!.textContent).toBe(name);
    await settled(button);
    expect(calls.open).toEqual(['b1']);
  });

  it('of an ended session says so, shows its report on a click and has nothing to answer: "Mark as seen", and the way to its terminal', async () => {
    await show(served(goneReport), [gone]);
    const row = box().querySelector('[data-action="report:g1:7"]')!;
    expect(row.textContent).toContain('ended');
    expect(row.querySelector('.ck-fact')!.classList.contains('nl-cut')).toBe(true);
    await settled(row.querySelector('.nl-open')!);
    expect(row.querySelector('.ck-fact')!.classList.contains('nl-cut')).toBe(false);
    expect(row.querySelector('.ck-fact')!.textContent).toBe('the key is gone, and nobody can deploy');
    expect(calls.open).toEqual([]);
    expect([...row.querySelectorAll('.ck-buttons button')].map(b => b.textContent)).toEqual(['Mark as seen', 'Open its terminal']);
    await settled(text('Mark as seen', row));
    expect(calls.seen).toEqual([[{ id: 'g1', since: 7 }]]);
  });

  it('of an ended session whose mark went before the row did takes no click, and the list still works', async () => {
    await show(served(goneReport), [{ ...gone, harness: { ...gone.harness!, attention: null } }]);
    const button = [...box().querySelectorAll('button')].find(b => b.textContent === 'Mark as seen') as HTMLButtonElement;
    await settled(button);
    expect(calls.seen).toEqual([]);
    expect(button.disabled).toBe(false);
  });

  it('of a question an ended session left holds its report too, and "Mark as seen" takes the report alone', async () => {
    const title = 'the key is gone, and nobody can deploy';
    await show(served(counts(need('q1', 'g1', { title, sessionEnded: true, updated: 5 }), { endedReport: 'g1' })), [gone]);
    expect(opener().textContent).toBe('1 needs you');
    const rows = box().querySelectorAll('[data-action]');
    expect([...rows].map(r => r.getAttribute('data-action'))).toEqual(['q1']);
    expect(rows[0].textContent).toContain(`Old lead ended with this report open: ${title}`);
    expect(rows[0].textContent).toContain('No buttons: the session to answer in has ended.');
    expect([...rows[0].querySelectorAll('button')].map(b => b.textContent)).toEqual(['Mark as seen', 'Open its terminal']);
    await settled(text('Mark as seen', rows[0]));
    expect(calls.seen).toEqual([[{ id: 'g1', since: 7 }]]);
    expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
    // Seen: the question itself is still there, apart and not counted
    await show(served({ ...need('q1', 'g1', { title, sessionEnded: true, updated: 5 }), waits: false }), [{ ...gone, harness: { ...gone.harness!, attention: null } }]);
    expect(opener().textContent).toBe('0 need you');
    expect(box().querySelector('[aria-label="Answered or ended since"] [data-action="q1"]')!.textContent).not.toContain('Mark as seen');
  });

  it('of such a question keeps its choices and opens the session that answers, and never folds away', async () => {
    vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
    const left = Array.from({ length: 5 }, (_, i) => need(`q${i}`, 'g1', { where: { session: 'b1' } }));
    await show(served(...left.map(a => counts(a)), counts(need('z', 'g1', { title: 'the key is gone, and nobody can deploy', where: { session: 'b1' } }), { endedReport: 'g1' })), [builder, gone]);
    expect(opener().textContent).toBe('6 need you');
    const row = box().querySelector('[data-action="z"]')!;
    expect(text('2 more from Old lead')).toBeTruthy();
    await settled(row.querySelector('.nl-open')!);
    expect(calls.open).toEqual(['b1']);
    await settled(text('No', row));
    expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['g1', 'z', 5, 'choose', 1]]);
  });

  it('places a choice by ids only, opens nothing by itself, and tells where the line stands', async () => {
    vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
    await show(cockpit(need('q1', 'b1')), [builder]);
    await settled(text('No'));
    expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['b1', 'q1', 5, 'choose', 1]]);
    expect(calls.placed).toEqual([['b1', true]]);
    expect(calls.open).toEqual([]);
  });

  it('says why the service refused a choice, and places nothing', async () => {
    vi.mocked(harnessApi.cockpitAct).mockRejectedValue('That changed since it was shown');
    await show(cockpit(need('q1', 'b1')), [builder]);
    await settled(text('Yes'));
    expect(box().querySelector('.ck-said.bad')!.textContent).toBe('That changed since it was shown');
    expect(calls.placed).toEqual([]);
  });

  // The session opens after a placement and its terminal takes the keyboard: Enter still held would send the line
  it('says what waits at that session\'s input box too, whatever the row asks (MCR-693)', async () => {
    await show(served(counts(need('q1', 'b1'), { work: 'A message waits: the input box holds text' })), [builder]);
    expect(box().querySelector('[data-action="q1"]')!.textContent).toContain('A message waits: the input box holds text');
    expect(opener().textContent).toBe('1 needs you');
  });

  it('swallows the repeats of an Enter that is still held after it placed a choice', async () => {
    vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
    await show(cockpit(need('q1', 'b1')), [builder]);
    await act(async () => text('Yes').click()); await flush();
    const terminal = document.createElement('textarea'); document.body.appendChild(terminal);
    const got: boolean[] = [];
    terminal.addEventListener('keydown', e => got.push(e.repeat));
    await key(terminal, 'Enter', { repeat: true });
    expect(got).toEqual([]);
    // Let go, and pressed again: that Enter is the person's
    await act(async () => { terminal.dispatchEvent(new KeyboardEvent('keyup', { key: 'Enter', bubbles: true })); });
    await key(terminal, 'Enter');
    expect(got).toEqual([false]);
    terminal.remove();
  });

  // The old bell opened the pane of an ended session too, and its screen often says more than the report
  it('of an ended session opens its terminal, under Needs you, on a question it left and under Done', async () => {
    await show(cockpit(), [gone]);
    await settled(text('Open its terminal'));
    await show(served(counts(need('q1', 'g1', { title: 'the key is gone, and nobody can deploy', sessionEnded: true }), { endedReport: 'g1' })), [gone]);
    await settled(text('Open its terminal', box().querySelector('[data-action="q1"]')!));
    await show(cockpit(), [{ ...built, exit: { code: 0, signal: null, at: 9 } }]);
    await settled(text('Open its terminal', box().querySelector('[data-done="d1"]')!));
    expect(calls.open).toEqual(['g1', 'g1', 'd1']);
    // One that runs opens by its title
    await show(cockpit(), [built]);
    expect(text('Open its terminal')).toBeUndefined();
  });

  it('of a question that is behind while its asker still has the report open is counted, says so, opens the asker and never folds', async () => {
    const title = 'Which of the two reviews holds?';
    const lead = session('l1', 'Lead', { kind: 'assessment', report: 'needs_human', text: `Needs you: ${title}`, since: 7 } as Mark);
    const others = Array.from({ length: 5 }, (_, i) => need(`q${i}`, 'l1', { where: { session: 'b1' } }));
    await show(served(...others.map(a => counts(a)), counts(need('z', 'l1', { title, where: { session: 'b1' }, ownerTyped: 9, live: { reportOpen: true } as CockpitAction['live'] }), { asker: 'l1' })), [builder, lead]);
    expect(opener().textContent).toBe('6 need you');
    expect(text('2 more from Lead')).toBeTruthy();
    const row = box().querySelector('[aria-label="Needs you"] [data-action="z"]')!;
    expect(row.textContent).toContain('Lead still has this report open');
    await settled(text('Open Lead', row));
    expect(calls.open).toEqual(['l1']);
  });

  it('opened by a key leaves the repeats of that Enter out of the terminal, and a repeat opens nothing', async () => {
    await show(cockpit(need('q1', 'b1')), [builder]);
    const title = box().querySelector<HTMLButtonElement>('.nl-open')!;
    // No hold left from an earlier click
    window.dispatchEvent(new KeyboardEvent('keyup', { key: 'Enter' }));
    const repeat = new KeyboardEvent('keydown', { key: 'Enter', repeat: true, bubbles: true, cancelable: true });
    await act(async () => { title.dispatchEvent(repeat); });
    expect(repeat.defaultPrevented).toBe(true);
    const first = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    await act(async () => { title.dispatchEvent(first); title.click(); }); await flush();
    expect(first.defaultPrevented).toBe(false);
    expect(calls.open).toEqual(['b1']);
    const terminal = document.createElement('textarea'); document.body.appendChild(terminal);
    const got: boolean[] = [];
    terminal.addEventListener('keydown', e => got.push(e.repeat));
    await key(terminal, 'Enter', { repeat: true });
    expect(got).toEqual([]);
    await key(terminal, 'Enter');
    expect(got).toEqual([false]);
    terminal.remove();
  });
});

// The lead's point 4: a click lands on the card it was aimed at, or nowhere
// MCR-25: a link opens only as its question showed it, and the question is the cockpit's own
describe('a link in the list', () => {
  const at = (path: string, host: string, known: boolean): CockpitLink => ({ href: `https://${host}${path}`, host, path, query: '', known });
  const trusted = at('/browse/AC-1', 'acme.atlassian.net', true);
  // An action's own link, a need's own link, and a need's reference
  const actions = [
    need('look', 'b1', { need: undefined, kind: 'external', options: undefined, where: { session: 'b1', url: trusted.href } }),
    need('own', 'b1', { kind: 'external', options: undefined, where: { session: 'b1', url: trusted.href } }),
    need('ref', 'b1', { refs: ['AC-1'] }),
  ];
  const ways = [['look', 'Open link…', 'link', 'open', undefined, undefined], ['own', 'Open link…', 'link', 'open', undefined, undefined], ['ref', 'AC-1', 'ref_link', 'ref_open', 0, 'need']] as const;
  const dialog = () => document.querySelector<HTMLElement>('[role="alertdialog"]');
  const press = async (el: HTMLElement) => { await act(async () => el.click()); await flush(); };
  const card = (id: string, inside: ParentNode = box()) => inside.querySelector<HTMLElement>(`[data-action="${id}"]`)!;

  /** The app's side (`link_question`, `link_to_open`): each question has a number, answers once, and only while the link is what it showed */
  let now: CockpitLink;
  const asked = new Map<number, string>();
  const opened: string[] = [];
  beforeEach(() => {
    now = trusted; asked.clear(); opened.length = 0;
    let next = 0;
    vi.mocked(harnessApi.cockpitAct).mockImplementation(async (_by, _id, _updated, what, _option, _on, question) => {
      if (what === 'link' || what === 'ref_link') { asked.set(++next, JSON.stringify(now)); return { link: now, question: next }; }
      const shown = asked.get(question!);
      asked.delete(question!);
      if (!shown) throw 'Click the link again: its question is no longer known here';
      if (shown !== JSON.stringify(now)) throw 'The address changed, or Settings → Links did, since you were asked: click the link again';
      opened.push(now.href);
      return { opened: now.host };
    });
    useReferenceLinks.getState().loaded({ settings: { jira: [{ site: 'https://acme.atlassian.net', projects: ['AC'] }], repos: [] } });
  });
  afterEach(() => useReferenceLinks.getState().loaded({ settings: { jira: [], repos: [] } }));

  it.each(ways)('of %s opens by its question\'s number, and not once the link or its warning changed', async (id, button, ask, open, option, on) => {
    await show(cockpit(...actions), [builder]);
    await press(text(button, card(id)));
    await press(text('Open link', dialog()!));
    expect(vi.mocked(harnessApi.cockpitAct).mock.calls.map(c => [c[1], c[3], c[4], c[5], c[6]])).toEqual([[id, ask, option, on, undefined], [id, open, option, on, 1]]);
    expect(opened).toEqual([trusted.href]);
    expect(card(id).querySelector('.ck-said')!.textContent).toContain('Opened acme.atlassian.net');
    // The site left Settings → Links while the question stood; then another address
    for (const changed of [{ ...trusted, known: false }, at('/browse/AC-1', 'other.example.com', true)]) {
      now = trusted;
      await press(text(button, card(id)));
      now = changed;
      await press(text('Open link', dialog()!));
      expect(opened).toEqual([trusted.href]);
      expect(card(id).querySelector('.ck-said.bad')!.textContent).toContain('click the link again');
    }
  });

  it.each([['an issue page of a trusted site', trusted, false], ['a site nobody named', at('/browse/AC-1', 'other.example.com', false), true], ['a board of a trusted site', at('/jira/software/projects/AC/boards/1', 'acme.atlassian.net', false), true], ['a guarded path', at('/login', 'acme.atlassian.net', false), true]] as const)('to %s asks the same as in the cockpit', async (_name, link, warns) => {
    now = link;
    const questions = async (draw: () => Promise<void>, inside: () => ParentNode) => {
      vi.mocked(harnessApi.cockpitAct).mockClear();
      await draw();
      const seen: string[] = [];
      for (const [id, button] of ways) {
        await press(text(button, card(id, inside())));
        expect(!!dialog()!.querySelector('.ck-link-warn')).toBe(warns);
        seen.push(dialog()!.querySelector('.ui-dialog__body')!.innerHTML);
        await press(text('Cancel', dialog()!));
      }
      return { seen, calls: vi.mocked(harnessApi.cockpitAct).mock.calls.map(c => [...c]) };
    };
    const list = await questions(() => show(cockpit(...actions), [builder]), box);
    const board = await questions(async () => { await act(async () => root.render(<CockpitPanel read={{ cockpit: cockpit(...actions), error: '', closed: false, toggle: () => {} }} scope={{ session: 'b1', below: 0 }} hosted={[builder]} label={label} onSession={() => {}}/>)); await flush(); }, () => host);
    expect(list.seen).toHaveLength(3);
    expect(list).toEqual(board);
  });
});

describe('when the list is sorted again under the pointer', () => {
  it('drops a mouse click that comes just after the rows moved, and takes the next', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
      const b = need('q1', 'b1', { updated: 5 }); const r = need('q2', 'r1', { updated: 6 });
      await show(cockpit(b, r), [builder, reviewer]);
      const aimed = text('Yes', box().querySelector('[data-action="q1"]')!);
      // Another row comes in above it, so something else stands under the pointer now
      await show(cockpit(b, { ...r, urgency: 'now', updated: 7 }), [builder, reviewer]);
      expect([...box().querySelectorAll('[data-action]')].map(x => x.getAttribute('data-action'))).toEqual(['q2', 'q1']);
      await mouse(text('Yes', box().querySelector('[data-action="q2"]')!));
      expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
      vi.setSystemTime(Date.now() + SETTLE_MS);
      // The button that was aimed at is still its own row's, with its own ids
      expect(aimed.isConnected).toBe(true);
      await mouse(aimed);
      expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['b1', 'q1', 5, 'choose', 0]]);
    } finally { vi.useRealTimers(); }
  });

  it('drops a mouse click just after a report came onto a card: its button moved what stands below', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      const c = cockpit(need('q1', 'g1', { title: 'the key is gone, and nobody can deploy', where: { session: 'b1' } }), need('q2', 'b1'));
      await show(c, [builder, { ...gone, harness: { ...gone.harness!, attention: null } }]);
      vi.setSystemTime(Date.now() + SETTLE_MS);
      await show(c, [builder, gone]);
      await mouse(text('Yes', box().querySelector('[data-action="q2"]')!));
      expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
    } finally { vi.useRealTimers(); }
  });

  it('draws a need that was asked anew as a new row: a button kept from before answers nothing', async () => {
    await show(cockpit(need('q1', 'b1')), [builder]);
    const before = text('Yes');
    await show(cockpit(need('q1', 'b1', { title: 'Delete the branch?', updated: 9 })), [builder]);
    expect(before.isConnected).toBe(false);
    await mouse(before);
    expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
  });

  it('takes the keyboard\'s click at once: the focus is on a button, not on a place', async () => {
    vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
    await show(cockpit(need('q1', 'b1')), [builder]);
    await show(cockpit(need('q1', 'b1'), need('q2', 'r1', { urgency: 'now' })), [builder, reviewer]);
    await act(async () => text('No', box().querySelector('[data-action="q1"]')!).click()); await flush();
    expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['b1', 'q1', 5, 'choose', 1]]);
  });
});

// What a move is follows from what is drawn. happy-dom lays nothing out, so this model does: an element is as high as
// what it holds (spans count, so a chip makes its row grow), and stands below its earlier siblings
describe('the click guard', () => {
  let scale = 10;
  let rounding = 0;
  const height = (el: Element) => scale * (1 + el.querySelectorAll('*').length);
  const changedSize = new Set<() => void>();
  beforeEach(() => {
    scale = 10; rounding = 0; changedSize.clear();
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
    vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(function (this: HTMLElement) { return height(this); });
    // A title gets what the age beside it leaves
    vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockImplementation(function (this: HTMLElement) { return 300 - 6 * (this.parentElement?.querySelector('.ck-age')?.textContent?.length ?? 0); });
    // happy-dom has none
    Object.defineProperty(HTMLElement.prototype, 'offsetParent', { configurable: true, get(this: HTMLElement) { return this.parentElement; } });
    vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockImplementation(function (this: HTMLElement) {
      let top = this.tagName === 'SECTION' ? rounding : 0;
      for (let el = this.previousElementSibling; el; el = el.previousElementSibling) top += height(el);
      return top;
    });
    // As a browser: a place on screen follows the scroll
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) { return new DOMRect(0, this.offsetTop - (this.closest('.nl-list')?.scrollTop ?? 0), 100, height(this)); });
    vi.stubGlobal('ResizeObserver', class {
      constructor(private told: () => void) {}
      observe() { changedSize.add(this.told); }
      disconnect() { changedSize.delete(this.told); }
    });
  });
  afterEach(() => { age.text = 'a while ago'; vi.useRealTimers(); vi.unstubAllGlobals(); Reflect.deleteProperty(HTMLElement.prototype, 'offsetParent'); });
  const still = () => vi.setSystemTime(Date.now() + SETTLE_MS);
  const yes = (id: string) => text('Yes', box().querySelector(`[data-action="${id}"]`)!);
  const placed = () => vi.mocked(harnessApi.cockpitAct).mock.calls.map(([, id]) => id);

  const first = need('q1', 'b1', { updated: 6 }); const second = need('q2', 'r1', { updated: 5 });
  const live = (over: object) => ({ ...first, live: over as CockpitAction['live'] });
  const cases: [string, Cockpit, Hosted[]?][] = [
    ['a line that stands unsent comes onto the card above', cockpit(live({ held: 3 }), second)],
    ['a wait past its time comes onto the card above', cockpit(live({ waits: [{ id: 'w1', on: 'the key' }] }), second)],
    ['a report comes onto the card above', cockpit(live({ report: { text: 'It is built', since: 3 } }), second)],
    ['a prompt comes onto the card above', cockpit(live({ prompt: 3 }), second)],
    ['the card above falls under "Answered or ended since"', cockpit({ ...first, ownerTyped: 9 }, second)],
    ['the card above is withdrawn', cockpit(second)],
    ['another need of the same size takes the place of the card above', cockpit({ ...first, id: 'q3' }, second)],
    ['only a chip on the card above comes, so nothing but its height changes', cockpit({ ...first, risk: 'irreversible' }, second)],
  ];
  for (const [name, next, hosted = [builder, reviewer]] of cases) it(`drops a click just after ${name}, and takes the next`, async () => {
    await show(cockpit(first, second), [builder, reviewer]);
    still();
    await show(next, hosted);
    await pointerDown(yes('q2')); await mouse(yes('q2'));
    expect(placed()).toEqual([]);
    still();
    await pointerDown(yes('q2')); await mouse(yes('q2'));
    expect(placed()).toEqual(['q2']);
  });

  it('drops a click just after a fold opened above it', async () => {
    await show(cockpit(...Array.from({ length: 5 }, (_, i) => need(`q${i}`, 'b1'))), [builder, { ...built }]);
    still();
    await mouse(text('2 more from Builder'));
    await mouse(yes('q4'));
    expect(placed()).toEqual([]);
    still();
    await mouse(yes('q4'));
    expect(placed()).toEqual(['q4']);
  });

  // The second click of a double click on a need link lands on what the first one opened
  it('is armed when the list opens', async () => {
    await show(cockpit(first), [builder], { open: false });
    await show(cockpit(first), [builder]);
    await pointerDown(yes('q1')); await mouse(yes('q1'));
    expect(placed()).toEqual([]);
    still();
    await pointerDown(yes('q1')); await mouse(yes('q1'));
    expect(placed()).toEqual(['q1']);
  });

  it('is armed when the app scrolls to a linked card', async () => {
    vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(() => {});
    await show(cockpit(first, second), [builder, reviewer]);
    still();
    await show(cockpit(first, second), [builder, reviewer], { focus: { key: 'r1/q2', at: 1 } });
    await mouse(yes('q2'));
    expect(placed()).toEqual([]);
  });

  it('drops a click that was pressed before the last move, however long the button was held', async () => {
    await show(cockpit(first, second), [builder, reviewer]);
    still();
    await pointerDown(yes('q2'));
    await show(cockpit(second), [builder, reviewer]);
    still();
    await mouse(yes('q2'));
    expect(placed()).toEqual([]);
    await pointerDown(yes('q2')); await mouse(yes('q2'));
    expect(placed()).toEqual(['q2']);
  });

  it('sees a move that no render made, and counts from when it happened', async () => {
    await show(cockpit(first, second), [builder, reviewer]);
    still();
    // The text grew: every row stands elsewhere, and React drew nothing
    scale = 20;
    changedSize.forEach(tell => tell());
    still();
    await pointerDown(yes('q2')); await mouse(yes('q2'));
    expect(placed()).toEqual(['q2']);
    // Not told yet: the click itself looks
    still();
    scale = 30;
    await pointerDown(yes('q1')); await mouse(yes('q1'));
    expect(placed()).toEqual(['q2']);
  });

  // It must not block for good: reads come every two seconds, times tick and the layout rounds
  it('takes every click on a list that only ticks', async () => {
    age.text = '9m ago';
    const wait = { id: 'wait:w1', title: 'It waits for you', kind: 'human_wait', derived: 'wait', where: { session: 'b1' }, since: 1 } as CockpitAction;
    const draw = () => show(cockpit({ ...wait }, { ...second }), [{ ...builder }, { ...reviewer }, { ...built }]);
    await draw();
    const ages = box().querySelectorAll('.ck-age');
    expect(ages.length).toBeGreaterThan(0);
    still();
    const times = 10;
    for (let i = 0; i < times; i++) {
      age.text = `${9 + i}m ago`; rounding = i % 2;
      await draw();
      changedSize.forEach(tell => tell());
      const title = box().querySelector('[data-action="q2"] .nl-open')!;
      await pointerDown(title); await mouse(title);
    }
    expect(ages[0].textContent).toBe('18m ago');
    expect(calls.open).toEqual(Array(times).fill('r1'));
  });

  it('drops a click after small shifts that together are a move', async () => {
    await show(cockpit(first, second), [builder, reviewer]);
    still();
    for (rounding = 1; rounding <= 2; rounding++) await show(cockpit({ ...first }, { ...second }), [builder, reviewer]);
    await pointerDown(yes('q2')); await mouse(yes('q2'));
    expect(placed()).toEqual([]);
  });

  it('drops a click on a button that just got other words', async () => {
    await show(cockpit({ ...first, options: ['Keep', 'No'] }), [builder]);
    still();
    await show(cockpit(first), [builder]);
    await pointerDown(yes('q1')); await mouse(yes('q1'));
    expect(placed()).toEqual([]);
  });

  it('is not armed by the person\'s own scroll, nor by a read that changed nothing', async () => {
    await show(cockpit(first, second), [builder, reviewer]);
    still();
    box().scrollTop = 40;
    await act(async () => { box().dispatchEvent(new Event('scroll')); });
    await show(cockpit({ ...first }, { ...second }), [builder, reviewer]);
    await pointerDown(yes('q2')); await mouse(yes('q2'));
    expect(placed()).toEqual(['q2']);
  });
});

describe('"Mark all seen"', () => {
  it('names exactly the rows under Done as they are shown, whatever arrived under Needs you', async () => {
    const asking = session('b1', 'Builder', { kind: 'permission', text: 'Bash?', since: 8 } as Mark);
    const prompt: CockpitAction = { id: 'prompt:b1', title: 'Asks', kind: 'answer_prompt', derived: 'prompt', where: { session: 'b1' }, since: 8 };
    await show(cockpit(), [builder, built]);
    // The session with the done report now asks something, and another is done
    await show(cockpit(prompt), [asking, gone, built, session('d2', 'Docs', { kind: 'notification', text: 'Waiting', since: 9 } as Mark)]);
    await act(async () => text('Mark all seen').click()); await flush();
    expect(calls.seen).toEqual([[{ id: 'd2', since: 9 }, { id: 'd1', since: 6 }]]);
  });

  it('is not there without a Done part, and a refusal is said in the list', async () => {
    await show(cockpit(need('q1', 'b1')), [builder, gone]);
    expect(text('Mark all seen')).toBeUndefined();
    await show(cockpit(), [built], { onSeen: async () => { throw 'Held: you came back by a notification'; } });
    await act(async () => text('Mark all seen').click()); await flush();
    expect(box().querySelector('[role="alert"]')!.textContent).toContain('Held: you came back by a notification');
  });
});

describe('the keyboard', () => {
  it('comes to the list, stays in it with Tab, and goes back to the button on Escape', async () => {
    await show(cockpit(need('q1', 'b1')), [builder, built]);
    expect(document.activeElement).toBe(box());
    expect(box().getAttribute('role')).toBe('dialog');
    const stops = [...box().querySelectorAll('button')];
    stops[stops.length - 1].focus();
    await key(stops[stops.length - 1], 'Tab');
    expect(document.activeElement).toBe(stops[0]);
    await key(stops[0], 'Tab', { shiftKey: true });
    expect(document.activeElement).toBe(stops[stops.length - 1]);
    await key(stops[0], 'Escape');
    expect(calls.closed).toBe(1);
    expect(document.activeElement).toBe(opener());
  });

  it('is not lost when the row that had it goes', async () => {
    await show(cockpit(need('q1', 'b1')), [builder]);
    text('Yes').focus();
    await act(async () => { root.render(<View read={{ cockpit: cockpit(need('q1', 'b1')), error: '' }} hosted={[builder]}/>); });
    await show(cockpit(), [builder]);
    expect(document.activeElement).toBe(box());
  });

  it('closes by a press outside, not by one in the list', async () => {
    await show(cockpit(need('q1', 'b1')), [builder]);
    await act(async () => { box().querySelector('h3')!.dispatchEvent(new Event('pointerdown', { bubbles: true })); });
    expect(calls.closed).toBe(0);
    await act(async () => { host.dispatchEvent(new Event('pointerdown', { bubbles: true })); });
    expect(calls.closed).toBe(1);
  });
});

// MCR-219: a need link in a terminal asks for that need's card
describe('a need link', () => {
  it('unfolds the publisher, scrolls to the card, focuses and marks it for a moment, and answers nothing', async () => {
    const scrolled: string[] = [];
    vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(function (this: HTMLElement) { scrolled.push(this.dataset.need ?? ''); });
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      const focus = { key: 'b1/q4', at: 1 };
      const draw = () => act(async () => root.render(<View read={{ cockpit: cockpit(...Array.from({ length: 5 }, (_, i) => need(`q${i}`, 'b1'))), error: '' }} hosted={[builder]} focus={focus}/>));
      await draw();
      const card = box().querySelector<HTMLElement>('[data-need="b1/q4"]')!;
      expect(scrolled).toEqual(['b1/q4']);
      expect(document.activeElement).toBe(card);
      expect(card.classList.contains('ck-target')).toBe(true);
      await act(async () => { await vi.advanceTimersByTimeAsync(TARGET_MARK_MS); });
      expect(card.classList.contains('ck-target')).toBe(false);
    } finally { vi.useRealTimers(); }
    expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
    expect(calls.open).toEqual([]);
  });

  it('waits for a need that the next read brings', async () => {
    const scroll = vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(() => {});
    const focus = { key: 'b1/q1', at: 1 };
    await show(cockpit(), [builder], { focus });
    expect(scroll).not.toHaveBeenCalled();
    await show(cockpit(need('q1', 'b1')), [builder], { focus });
    expect(document.activeElement).toBe(box().querySelector('[data-need="b1/q1"]'));
  });

  it('stops waiting for one that does not come: a later card takes no keyboard and scrolls nothing', async () => {
    const scroll = vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(() => {});
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      const focus = { key: 'b1/q1', at: 1 };
      const draw = (c: Cockpit) => act(async () => root.render(<View read={{ cockpit: c, error: '' }} hosted={[builder]} focus={focus}/>));
      await draw(cockpit());
      await act(async () => { await vi.advanceTimersByTimeAsync(TARGET_WAIT_MS); });
      await draw(cockpit(need('q1', 'b1')));
      expect(scroll).not.toHaveBeenCalled();
      expect(document.activeElement).toBe(box());
    } finally { vi.useRealTimers(); }
  });
});

// One read for the button, the list, the need links and the cockpit (MCR-139, MCR-568)
describe('the one read', () => {
  function Reader({ open, marks, shown = false }: { open: boolean; marks: string; shown?: boolean }) {
    useCockpit(true, shown, undefined, undefined, { quick: open, marks });
    return null;
  }
  const reads = () => vi.mocked(harnessApi.cockpit).mock.calls.length;
  const pass = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  beforeEach(() => { vi.useFakeTimers(); vi.mocked(harnessApi.cockpit).mockResolvedValue(cockpit()); });
  afterEach(() => { vi.useRealTimers(); });

  it('is slow while the list is closed and quick while it is open', async () => {
    await act(async () => root.render(<Reader open={false} marks=""/>));
    expect(reads()).toBe(1);
    await pass(CLOSED_POLL_MS - 1); expect(reads()).toBe(1);
    await pass(1); expect(reads()).toBe(2);
    await act(async () => root.render(<Reader open marks=""/>));
    expect(reads()).toBe(3);
    await pass(OPEN_POLL_MS * 3); expect(reads()).toBe(6);
    await act(async () => root.render(<Reader open={false} marks=""/>));
    await pass(0);
    const closed = reads();
    await pass(CLOSED_POLL_MS - 1); expect(reads()).toBe(closed);
  });

  it('answers a burst of changed marks with one extra read', async () => {
    await act(async () => root.render(<Reader open={false} marks=""/>));
    for (let i = 1; i <= 25; i++) await act(async () => root.render(<Reader open={false} marks={`m${i}`}/>));
    expect(reads()).toBe(1);
    await pass(EXTRA_READ_GAP_MS); expect(reads()).toBe(2);
    await pass(EXTRA_READ_GAP_MS * 3); expect(reads()).toBe(2);
  });

  it('never starts one beside a read in flight, and reads once more after it', async () => {
    let answer: (c: Cockpit) => void = () => {};
    vi.mocked(harnessApi.cockpit).mockImplementation(() => new Promise(resolve => { answer = resolve; }));
    await act(async () => root.render(<Reader open={false} marks=""/>));
    for (let i = 1; i <= 25; i++) await act(async () => root.render(<Reader open={i % 2 === 0} marks={`m${i}`}/>));
    await pass(EXTRA_READ_GAP_MS * 4);
    expect(EXTRA_READ_GAP_MS * 4).toBeLessThan(READ_TIMEOUT_MS);
    expect(reads()).toBe(1);
    vi.mocked(harnessApi.cockpit).mockResolvedValue(cockpit());
    await act(async () => { answer(cockpit()); await vi.advanceTimersByTimeAsync(0); });
    await pass(EXTRA_READ_GAP_MS);
    expect(reads()).toBe(2);
  });

  it('keeps the gap between two extra reads, however soon the marks change again', async () => {
    await act(async () => root.render(<Reader open={false} marks=""/>));
    await pass(EXTRA_READ_GAP_MS * 3);
    // Long after the last read: at once
    await act(async () => root.render(<Reader open={false} marks="m1"/>));
    await pass(0); expect(reads()).toBe(2);
    await act(async () => root.render(<Reader open={false} marks="m2"/>));
    await pass(EXTRA_READ_GAP_MS - 1); expect(reads()).toBe(2);
    await pass(1); expect(reads()).toBe(3);
  });

  it('reads once more after one that failed while the marks changed', async () => {
    let fail: (e: Error) => void = () => {};
    vi.mocked(harnessApi.cockpit).mockImplementation(() => new Promise((_, reject) => { fail = reject; }));
    await act(async () => root.render(<Reader open={false} marks=""/>));
    await act(async () => root.render(<Reader open={false} marks="m1"/>));
    vi.mocked(harnessApi.cockpit).mockResolvedValue(cockpit());
    await act(async () => { fail(new Error('Harness service unavailable')); await vi.advanceTimersByTimeAsync(0); });
    expect(reads()).toBe(1);
    await pass(EXTRA_READ_GAP_MS); expect(reads()).toBe(2);
  });
});

describe('the offer of an auto-mode root (MCR-703)', () => {
  const offered = (id: string): Cockpit => ({ ...cockpit(), rootOffer: { session: id, at: 5 } });
  const row = () => box().querySelector<HTMLElement>('[data-offer="auto-mode-root"]');
  beforeEach(() => { vi.useFakeTimers({ toFake: ['Date'] }); });
  afterEach(() => { vi.useRealTimers(); });

  it('is one row in fixed words, and leads to the setting, never to the write', async () => {
    await show(offered('b1'), [builder]);
    expect(opener().textContent).toContain('1');
    expect(row()!.textContent).toContain('sessions there ask you for each command');
    expect(row()!.textContent).not.toContain('/work');
    expect([...row()!.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Open Settings → Auto mode', 'Open the session', 'Don’t offer again']);
    await settled(text('Open Settings → Auto mode'));
    expect(calls.roots).toBe(1);
    expect(calls.offersSeen).toBe(0);
  });

  it('goes for good on the click that says so', async () => {
    await show(offered('b1'), [builder]);
    await settled(text('Don’t offer again'));
    expect(calls.offersSeen).toBe(1);
    expect(calls.roots).toBe(0);
  });

  it('names no session that is not in the list any more, and shows no row without an offer', async () => {
    await show(offered('nowhere'), [builder]);
    expect(text('Open the session')).toBeUndefined();
    await show(cockpit(), [builder]);
    expect(row()).toBeNull();
  });
});

describe('a prepared work manifest (MCR-822)', () => {
  const draft = { id: 'u1', by: 'Backlog <b>lead</b>', session: 'b1', reference: 'jira:MCR-1', at: 5 };
  const row = () => box().querySelector<HTMLElement>('[data-draft="u1"]');
  beforeEach(() => { vi.useFakeTimers({ toFake: ['Date'] }); });
  afterEach(() => { vi.useRealTimers(); });

  it('is one row whose button closes the list and opens the form, and does nothing else', async () => {
    await show({ ...cockpit(), drafts: [draft] }, [builder]);
    expect(opener().textContent).toContain('1');
    expect(row()!.textContent).toContain('Start a unit for MCR-1?');
    expect(row()!.textContent).toContain('“Backlog <b>lead</b>” prepared its work manifest');
    expect([...row()!.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Open the form…', 'Open the session']);
    await settled(text('Open the form…'));
    expect(openUnitDraft.mock.calls).toEqual([['u1']]);
    expect(calls).toEqual({ open: [], placed: [], seen: [], closed: 1, roots: 0, offersSeen: 0 });
  });

  it('leads to its session only while that is in the list', async () => {
    await show({ ...cockpit(), drafts: [{ ...draft, session: null }] }, [builder]);
    expect(text('Open the session')).toBeUndefined();
    await show({ ...cockpit(), drafts: [draft] }, [builder]);
    await settled(text('Open the session'));
    expect(calls.open).toEqual(['b1']);
  });
});
