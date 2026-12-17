// @vitest-environment happy-dom
import { act, useRef } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import NeedsList, { NeedsButton, SETTLE_MS, TARGET_MARK_MS } from './NeedsList';
import { CLOSED_POLL_MS, OPEN_POLL_MS, EXTRA_READ_GAP_MS, READ_TIMEOUT_MS, useCockpit } from './CockpitPanel';
import { needsList } from '../utils/needs';
import { harnessApi, type Cockpit, type CockpitAction, type Hosted } from '../utils/harness';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { cockpit: vi.fn(), cockpitAct: vi.fn(), clearDraft: vi.fn() } }));
vi.mock('../utils/agent', () => ({ formatAge: () => 'a while ago' }));

type Mark = NonNullable<NonNullable<Hosted['harness']>['attention']>;
const session = (id: string, name: string, attention: Mark | null = null, over: Partial<Hosted> = {}): Hosted => ({ id, pid: 1, argv: ['claude'], cwd: '/work', started: 1, cols: 80, rows: 24, title: '', lastOutput: 1, exit: null, meta: { label: 'Claude Code', profile: 'claude' }, harness: { name, named: true, profile: 'claude', state: 'idle', attention } as Hosted['harness'], ...over });
const label = (h: Hosted) => h.harness?.name ?? h.id;
const need = (id: string, by: string, over: Partial<CockpitAction> = {}): CockpitAction => ({ id, title: `About ${id}`, kind: 'decision', by, where: { session: by }, options: ['Yes', 'No'], risk: 'reversible', need: true, updated: 5, ...over });
const cockpit = (...actions: CockpitAction[]): Cockpit => ({ schema: 2, version: 1, updated: 1, sessions: {}, tracks: [], actions });
const builder = session('b1', 'Builder');
const reviewer = session('r1', 'Reviewer');
const gone = session('g1', 'Old lead', { kind: 'assessment', report: 'needs_human', text: 'Needs you: the key is gone, and nobody can deploy', since: 7 } as Mark, { exit: { code: 0, signal: null, at: 9 } });
const built = session('d1', 'Packer', { kind: 'notification', report: 'done', text: 'Done: the build', since: 6 } as Mark);

type Props = Parameters<typeof NeedsList>[0];
const calls = { open: [] as string[], placed: [] as [string, boolean][], seen: [] as { id: string; since: number }[][], closed: 0 };
let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const box = () => document.querySelector<HTMLElement>('.nl-list')!;
const opener = () => host.querySelector<HTMLButtonElement>('.nl-button')!;
const text = (t: string, inside: ParentNode = box()) => [...inside.querySelectorAll('button')].find(b => b.textContent === t) as HTMLButtonElement;
/** A click of a mouse, as a browser counts it; `button.click()` is the keyboard's */
const mouse = async (el: Element) => { await act(async () => { el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 })); }); await flush(); };
const key = async (el: Element, k: string, over: KeyboardEventInit = {}) => { await act(async () => { el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...over })); }); };

// Button and list from one `needsList`, as Live draws them
function View({ read, hosted, open = true, ...rest }: { read: Props['read']; hosted: Hosted[]; open?: boolean } & Partial<Props>) {
  const anchor = useRef<HTMLButtonElement>(null);
  const list = needsList(read.cockpit, hosted);
  return <>
    <NeedsButton list={list} read={read} open={open} anchor={anchor} onToggle={() => {}}/>
    {open && <NeedsList list={list} read={read} hosted={hosted} label={label} anchor={anchor} focus={null} onOpen={id => calls.open.push(id)} onPlaced={(id, shown) => calls.placed.push([id, shown])} onSeen={async marks => { calls.seen.push(marks); }} onClose={() => { calls.closed++; }} {...rest}/>}
  </>;
}
const show = async (c: Cockpit | null, hosted: Hosted[], rest: Partial<Parameters<typeof View>[0]> = {}) => { await act(async () => root.render(<View read={{ cockpit: c, error: '' }} hosted={hosted} {...rest}/>)); await flush(); };

beforeEach(() => {
  vi.resetAllMocks();
  calls.open = []; calls.placed = []; calls.seen = []; calls.closed = 0;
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
});

describe('a row', () => {
  it('says what is asked in a word, the session and the reason, and opens that session', async () => {
    await show(cockpit(need('q1', 'b1', { why: 'Two reviews disagree.' })), [builder]);
    const row = box().querySelector('[data-action="q1"]')!;
    expect(row.querySelector('.nl-word')!.textContent).toBe('Decide');
    expect(row.querySelector('.nl-open')!.textContent).toBe('Builder About q1');
    expect(row.textContent).toContain('Two reviews disagree.');
    await mouse(row.querySelector('.nl-open')!);
    expect(calls.open).toEqual(['b1']);
    expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
  });

  it('of an ended session says so, shows its report on a click and has nothing to answer, only "Mark as seen"', async () => {
    await show(cockpit(), [gone]);
    const row = box().querySelector('[data-action="report:g1:7"]')!;
    expect(row.textContent).toContain('ended');
    expect(row.querySelector('.ck-fact')!.classList.contains('nl-cut')).toBe(true);
    await mouse(row.querySelector('.nl-open')!);
    expect(row.querySelector('.ck-fact')!.classList.contains('nl-cut')).toBe(false);
    expect(row.querySelector('.ck-fact')!.textContent).toBe('the key is gone, and nobody can deploy');
    expect(calls.open).toEqual([]);
    expect([...row.querySelectorAll('.ck-buttons button')].map(b => b.textContent)).toEqual(['Mark as seen']);
    await mouse(text('Mark as seen', row));
    expect(calls.seen).toEqual([[{ id: 'g1', since: 7 }]]);
  });

  it('of a question an ended session left holds its report too, and "Mark as seen" takes the report alone', async () => {
    const title = 'the key is gone, and nobody can deploy';
    await show(cockpit(need('q1', 'g1', { title, sessionEnded: true, updated: 5 })), [gone]);
    expect(opener().textContent).toBe('1 needs you');
    const rows = box().querySelectorAll('[data-action]');
    expect([...rows].map(r => r.getAttribute('data-action'))).toEqual(['q1']);
    expect(rows[0].textContent).toContain(`Old lead ended with this report open: ${title}`);
    expect(rows[0].textContent).toContain('No buttons: the session to answer in has ended.');
    expect([...rows[0].querySelectorAll('button')].map(b => b.textContent)).toEqual(['Mark as seen']);
    await mouse(text('Mark as seen', rows[0]));
    expect(calls.seen).toEqual([[{ id: 'g1', since: 7 }]]);
    expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
    // Seen: the question itself is still there, apart and not counted
    await show(cockpit(need('q1', 'g1', { title, sessionEnded: true, updated: 5 })), [{ ...gone, harness: { ...gone.harness!, attention: null } }]);
    expect(opener().textContent).toBe('0 need you');
    expect(box().querySelector('[aria-label="Answered or ended since"] [data-action="q1"]')!.textContent).not.toContain('Mark as seen');
  });

  it('of such a question keeps its choices and opens the session that answers, and never folds away', async () => {
    vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
    const left = Array.from({ length: 5 }, (_, i) => need(`q${i}`, 'g1', { where: { session: 'b1' } }));
    await show(cockpit(...left, need('z', 'g1', { title: 'the key is gone, and nobody can deploy', where: { session: 'b1' } })), [builder, gone]);
    expect(opener().textContent).toBe('6 need you');
    const row = box().querySelector('[data-action="z"]')!;
    expect(text('2 more from Old lead')).toBeTruthy();
    await mouse(row.querySelector('.nl-open')!);
    expect(calls.open).toEqual(['b1']);
    await mouse(text('No', row));
    expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['g1', 'z', 5, 'choose', 1]]);
  });

  it('places a choice by ids only, opens nothing by itself, and tells where the line stands', async () => {
    vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
    await show(cockpit(need('q1', 'b1')), [builder]);
    await mouse(text('No'));
    expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['b1', 'q1', 5, 'choose', 1]]);
    expect(calls.placed).toEqual([['b1', true]]);
    expect(calls.open).toEqual([]);
  });

  it('says why the service refused a choice, and places nothing', async () => {
    vi.mocked(harnessApi.cockpitAct).mockRejectedValue('That changed since it was shown');
    await show(cockpit(need('q1', 'b1')), [builder]);
    await mouse(text('Yes'));
    expect(box().querySelector('.ck-said.bad')!.textContent).toBe('That changed since it was shown');
    expect(calls.placed).toEqual([]);
  });

  // The session opens after a placement and its terminal takes the keyboard: Enter still held would send the line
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
});

// The lead's point 4: a click lands on the card it was aimed at, or nowhere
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
});
