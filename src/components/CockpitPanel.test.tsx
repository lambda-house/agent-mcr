// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import CockpitPanel, { CLOSED_POLL_MS, OPEN_POLL_MS, READ_TIMEOUT_MS, SessionBoard, TARGET_MARK_MS, useCockpit } from './CockpitPanel';
import { harnessApi, type Cockpit, type Hosted } from '../utils/harness';
import { readFileSync } from 'node:fs';
import { useReferenceLinks } from '../utils/referenceLinks';

// Vitest hands CSS imports over empty: the stylesheet is read from disk
const css = readFileSync(`${process.cwd()}/src/styles/harness.css`, 'utf8');

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { cockpit: vi.fn(), cockpitAct: vi.fn(), clearDraft: vi.fn() } }));
vi.mock('../utils/agent', () => ({ formatAge: () => 'a while ago' }));

const session = (id: string, name: string, over: Partial<Hosted> = {}): Hosted => ({ id, pid: 1, argv: ['claude'], cwd: '/work', started: 1, cols: 80, rows: 24, title: '', lastOutput: 1, exit: null, meta: { label: 'Claude Code', profile: 'claude' }, harness: { name, named: true, profile: 'claude', state: 'working' } as Hosted['harness'], ...over });
const hosted = [session('b1', 'Builder', { openTasks: 1, harness: { name: 'Builder', named: true, profile: 'claude', state: 'waiting' } as Hosted['harness'] }), session('r1', 'Reviewer')];
const label = (h: Hosted) => h.harness?.name ?? h.id;
const doc: Cockpit = {
  schema: 1, version: 3, updated: Date.now(),
  sessions: { b1: { name: 'Builder' }, r1: { name: 'Reviewer' }, old: { name: 'Old lead', ended: true } },
  tracks: [
    { id: 'store', title: 'Store load', lead: 'b1', by: 'b1', state: 'waiting_human', line: 'review done, merge waits', updated: Date.now(), refs: ['MCR-99'], items: [
      { id: 'i1', title: 'merge', ref: 'MCR-99', owner: 'human', state: 'waiting', waitsOn: { kind: 'human', what: 'your word' } },
      { id: 'i2', title: 'second review', owner: 'r1', state: 'review', waitsOn: { kind: 'ci', what: 'CI run 7', derived: 'wait', overdue: true } },
    ] },
    { id: 'gone', title: 'Old track', lead: 'old', by: 'old', state: 'parked', updated: 1 },
  ],
  actions: [
    { id: 'word', title: 'Say the merge word', kind: 'typed_word', by: 'b1', track: 'store', where: { session: 'b1' }, say: 'merge MCR-99', risk: 'irreversible', urgency: 'today', updated: Date.now(), why: 'Review is done.' },
    { id: 'prompt:r1', title: 'Reviewer asks for your answer in its terminal', kind: 'answer_prompt', derived: 'prompt', where: { session: 'r1' }, since: Date.now() },
  ],
};

// The panel as Live draws it: with the one shared read (MCR-219)
function Panel({ active, ...rest }: Omit<Parameters<typeof CockpitPanel>[0], 'read'> & { active: boolean }) {
  return <CockpitPanel read={useCockpit(active)} {...rest}/>;
}

let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const opened: string[] = [];
const show = async () => { await act(async () => root.render(<Panel active hosted={hosted} label={label} onSession={id => opened.push(id)}/>)); await flush(); };

beforeEach(() => {
  vi.resetAllMocks(); opened.length = 0;
  localStorage.removeItem('hs-cockpit-closed'); localStorage.removeItem('hs-cockpit-height'); localStorage.removeItem('hs-board-closed');
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
  vi.mocked(harnessApi.cockpit).mockResolvedValue(doc);
});
afterEach(() => { act(() => root.unmount()); host.remove(); });

it('shows one list: Unassigned first with what belongs to no track, then each track with its needs under it (MCR-131)', async () => {
  await show();
  expect([...host.querySelectorAll('.ck-body h3')].map(h => h.textContent)).toEqual(['Tracks and needs']);
  expect(host.textContent).not.toContain('Needs you');
  expect([...host.querySelectorAll('.ck-action')].map(a => a.getAttribute('data-action'))).toEqual(['prompt:r1', 'word']);
  expect([...host.querySelectorAll('.ck-tracks > .ck-track')].map(t => t.getAttribute('data-track') ?? t.getAttribute('data-group'))).toEqual(['unassigned', 'store', 'gone']);
  // The prompt of a session no track leads is Unassigned, and marked there; the typed word sits in its track
  const unassigned = host.querySelector('[data-group="unassigned"]')!;
  expect(unassigned.querySelector('.ck-track-title')!.textContent).toBe('Unassigned');
  expect(unassigned.querySelector('.ck-mark')!.textContent).toBe('at a prompt');
  expect(host.querySelector('[data-track="store"] .ck-track-needs [data-action="word"]')).not.toBeNull();
  expect(host.querySelector('[data-track="store"] .ck-mark')).toBeNull();
  expect(host.querySelector('[data-track="gone"] .ck-track-needs')).toBeNull();
  // One total at the top, over every track and Unassigned
  expect(host.querySelector('.ck-head')!.textContent).toContain('2 need you');
  const track = host.querySelector('[data-track="store"]')!;
  expect(track.textContent).toContain('waits for you');
  expect(track.textContent).toContain('review done, merge waits');
  expect(track.textContent).toContain('waits on you, CI run 7');
});

it('draws what the harness knows apart from what a session published', async () => {
  await show();
  const word = host.querySelector('[data-action="word"]')!;
  // Live: Builder waits for the person and has a task, although the published action says nothing of it
  expect([...word.querySelectorAll('.ck-live')].map(c => c.textContent)).toEqual(['waiting for you', '1 open task']);
  expect(word.querySelector('.ck-source')!.textContent).toContain('published by Builder');
  expect(word.querySelector('.ck-say code')!.textContent).toBe('merge MCR-99');
  expect(host.querySelector('[data-action="prompt:r1"] .ck-source')!.textContent).toContain('seen by the harness');
});

it('places the line of a typed word by ids only, says that nothing was sent, and opens that session', async () => {
  vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
  await show();
  const word = host.querySelector('[data-action="word"]')!;
  // The whole line is on the row, and the publisher's name stands next to the button
  expect(word.querySelector('.ck-say code')!.textContent).toBe('merge MCR-99');
  const place = [...word.querySelectorAll('button.ck-do')].find(b => b.textContent!.startsWith('Place in Builder'))! as HTMLButtonElement;
  expect(place.textContent).toBe('Place in Builder, unsent (irreversible)');
  expect(place.parentElement!.textContent).toContain('from Builder');
  await act(async () => place.click()); await flush();
  // Ids and the stamp on screen: no text, no session
  expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['b1', 'word', doc.actions[0].updated, 'place', undefined]]);
  expect(word.querySelector('.ck-said')!.textContent).toContain('not sent. Press Enter there');
  expect(opened).toEqual(['b1']);
  // A row the harness made has no button but the session's name
  expect(host.querySelectorAll('[data-action="prompt:r1"] button.ck-do')).toHaveLength(0);
});

it('shows the service\'s refusal on the row and opens nothing', async () => {
  vi.mocked(harnessApi.cockpitAct).mockRejectedValue('Refused: that session asks you something in its terminal.');
  await show();
  const word = host.querySelector('[data-action="word"]')!;
  await act(async () => ([...word.querySelectorAll('button.ck-do')].find(b => b.textContent!.startsWith('Place'))! as HTMLButtonElement).click()); await flush();
  expect(word.querySelector('.ck-said.bad[role="alert"]')!.textContent).toContain('asks you something');
  expect(opened).toEqual([]);
});

it('offers one button per option of a decision, by its place in the list, with no default among them', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [{ id: 'pick', title: 'Pick one', kind: 'decision', by: 'supervisor', options: ['MCR-102 launchd labels', 'MCR-97 click actions'], recommended: 'MCR-102 launchd labels', risk: 'reversible', urgency: 'today', updated: 77 }] });
  vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'sup1' });
  const withRoot = [...hosted, session('sup1', 'Root', { meta: { label: 'Claude Code', profile: 'claude', role: 'supervisor' } })];
  await act(async () => root.render(<Panel active hosted={withRoot} label={label} onSession={id => opened.push(id)}/>)); await flush();
  const pick = host.querySelector('[data-action="pick"]')!;
  const options = [...pick.querySelectorAll('.ck-choices button.ck-do')] as HTMLButtonElement[];
  expect(options.map(o => o.textContent)).toEqual(['MCR-102 launchd labels (recommended by its publisher)', 'MCR-97 click actions']);
  // The same look for each: what its publisher recommends, or calls reversible, makes no button the easy one
  expect(new Set(options.map(o => o.className)).size).toBe(1);
  expect(pick.textContent).not.toContain('reversible');
  expect(pick.textContent).toContain('Decision pick: …');
  expect(pick.textContent).toContain('input box of Supervisor, unsent');
  await act(async () => options[1].click()); await flush();
  expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['supervisor', 'pick', 77, 'choose', 1]]);
  expect(opened).toEqual(['sup1']);
});

it('has no button for what is behind, for a text the service would refuse, or when the session to answer in does not run', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [
    { ...doc.actions[0], id: 'typed', ownerTyped: Date.now() },
    { ...doc.actions[0], id: 'old-text', unclickable: ['say'] },
    { ...doc.actions[0], id: 'no-stamp', updated: undefined },
    { id: 'pick', title: 'Pick', kind: 'decision', by: 'gone-publisher', options: ['a', 'b'], updated: 5 },
    { id: 'pr', title: 'Read', kind: 'external', by: 'b1', where: { url: 'http://10.0.0.1/x' }, unclickable: ['url'], updated: 5 },
  ] });
  await show();
  const buttons = (id: string) => [...host.querySelectorAll(`[data-action="${id}"] button.ck-do`)].map(b => b.textContent).filter(t => !t!.startsWith('Ask') && t !== 'Explain');
  expect([buttons('typed'), buttons('old-text'), buttons('no-stamp'), buttons('pick'), buttons('pr')]).toEqual([[], [], [], [], []]);
  expect(host.querySelector('[data-action="old-text"]')!.textContent).toContain('No button');
  expect(host.querySelector('[data-action="pick"] ul.ck-options')).not.toBeNull();
  expect(host.querySelector('[data-action="pr"]')!.textContent).toContain('not a link a click opens');
});

it('asks before a link is opened, with Cancel as the default, and shows where it goes as the service read it', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [{ id: 'pr', title: 'Read the PR', kind: 'external', by: 'b1', where: { url: 'https://example.com/a?token=abc' }, updated: 9 }] });
  vi.mocked(harnessApi.cockpitAct).mockImplementation(async (_by, _id, _updated, what) => what === 'link' ? { link: { href: 'https://example.com/a?token=abc', host: 'example.com', path: '/a', query: 'token=abc', known: false }, question: 7 } : { opened: 'example.com' });
  await show();
  const pr = host.querySelector('[data-action="pr"]')!;
  await act(async () => ([...pr.querySelectorAll('button.ck-do')].find(b => b.textContent === 'Open link…')! as HTMLButtonElement).click()); await flush();
  const dialog = document.querySelector('[role="alertdialog"]')!;
  // Over the whole window: outside the panel, whose columns are containers that would box it in (MCR-105)
  expect(dialog.closest('.ui-dialog__backdrop')!.parentElement).toBe(document.body);
  expect(host.contains(dialog)).toBe(false);
  expect([...dialog.querySelectorAll('.ck-link dd')].map(d => d.textContent)).toEqual(['example.com', '/a', 'token=abc']);
  expect(dialog.querySelector('.ck-link-warn')!.textContent).toContain('neither GitHub nor a Jira site you named in Settings → Links');
  // Cancel has the focus: Enter cancels, and only the link's parts were asked for
  expect((document.activeElement as HTMLElement).textContent).toBe('Cancel');
  await act(async () => { window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); }); await flush();
  expect(document.querySelector('[role="alertdialog"]')).toBeNull();
  expect(vi.mocked(harnessApi.cockpitAct).mock.calls.map(c => c[3])).toEqual(['link']);
  // Asked again and answered with a click on the action: the service is asked to open, by ids and the question's number (MCR-25)
  await act(async () => ([...pr.querySelectorAll('button.ck-do')].find(b => b.textContent === 'Open link…')! as HTMLButtonElement).click()); await flush();
  await act(async () => ([...document.querySelectorAll('[role="alertdialog"] button')].find(b => b.textContent === 'Open link')! as HTMLButtonElement).click()); await flush();
  expect(vi.mocked(harnessApi.cockpitAct).mock.calls.map(c => [c[0], c[1], c[2], c[3], c[6]])).toEqual([['b1', 'pr', 9, 'link', undefined], ['b1', 'pr', 9, 'link', undefined], ['b1', 'pr', 9, 'open', 7]]);
  expect(pr.querySelector('.ck-said')!.textContent).toBe('Opened example.com in your browser.');
});

it('copies a command by ids, explains from the stored text, and asks the publisher more with a click', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [{ id: 'look', title: 'Look', kind: 'live_check', by: 'b1', detail: '1. restart\n2. look', where: { command: 'cargo test -- --test-threads=1' }, updated: 4 }] });
  vi.mocked(harnessApi.cockpitAct).mockImplementation(async (_by, _id, _updated, what) => what === 'copy' ? { copied: true } : { placed: 'b1' });
  await show();
  const look = host.querySelector('[data-action="look"]')!;
  const button = (text: string) => [...look.querySelectorAll('button.ck-do')].find(b => b.textContent === text)! as HTMLButtonElement;
  expect(look.querySelector('.ck-say code')!.textContent).toBe('cargo test -- --test-threads=1');
  await act(async () => button('Copy').click()); await flush();
  expect(look.querySelector('.ck-said')!.textContent).toBe('Copied. Nothing was run.');
  expect(look.querySelector('.ck-detail')).toBeNull();
  await act(async () => button('Explain').click());
  expect(look.querySelector('.ck-detail')!.textContent).toBe('1. restart\n2. look');
  await act(async () => button('Ask Builder more').click()); await flush();
  expect(vi.mocked(harnessApi.cockpitAct).mock.calls.map(c => [c[0], c[1], c[2], c[3], c[4]])).toEqual([['b1', 'look', 4, 'copy', undefined], ['b1', 'look', 4, 'ask', undefined]]);
  expect(opened).toEqual(['b1']);
});

it('folds the rows of a publisher that has many, and keeps the harness\'s own rows on top', async () => {
  const many = Array.from({ length: 5 }, (_, i) => ({ id: `n${i}`, title: `Noise ${i}`, kind: 'live_check' as const, by: 'b1', urgency: 'now' as const, detail: 'x', updated: i + 1 }));
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [...many, doc.actions[1]] });
  await show();
  expect([...host.querySelectorAll('.ck-action')].map(a => a.getAttribute('data-action'))).toEqual(['prompt:r1', 'n0', 'n1', 'n2']);
  const more = host.querySelector('.ck-more') as HTMLButtonElement;
  expect(more.textContent).toBe('2 more from Builder');
  await act(async () => more.click());
  expect(host.querySelectorAll('.ck-action')).toHaveLength(6);
});

it('has no Unassigned group when every need has a track, and marks a track whose needs the harness saw', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [doc.actions[0], { ...doc.actions[1], id: 'prompt:b1', where: { session: 'b1' } }] });
  await show();
  expect(host.querySelector('[data-group="unassigned"]')).toBeNull();
  const store = host.querySelector('[data-track="store"]')!;
  expect([...store.querySelectorAll('.ck-action')].map(a => a.getAttribute('data-action'))).toEqual(['prompt:b1', 'word']);
  expect(store.querySelector('.ck-track-line .ck-mark')!.textContent).toBe('at a prompt');
  // The needs stand under the line, whether the items are open or not
  await act(async () => (store.querySelector('.ck-expand') as HTMLButtonElement).click());
  expect(store.querySelector('.ck-track-body + .ck-track-needs')).not.toBeNull();
});

it('dims a parked track and not the needs under it', () => {
  expect(css).toContain('.ck-track.done > :not(.ck-track-needs), .ck-track.parked > :not(.ck-track-needs), .ck-item.done { opacity: .6; }');
  expect(css).not.toContain('.ck-track.done, .ck-track.parked');
});

it('keeps the need choices of S1 clickable inside a track, with the recommended one said', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [
    { id: 'branch', title: 'Which branch?', kind: 'decision', by: 'b1', track: 'store', where: { session: 'b1' }, options: ['Use main', 'Use a branch'], recommended: 'Use a branch', risk: 'reversible', need: true, updated: 11 },
  ] });
  vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
  await show();
  const row = host.querySelector('[data-track="store"] [data-action="branch"]')!;
  const buttons = [...row.querySelectorAll('.ck-choices button.ck-do')] as HTMLButtonElement[];
  expect(buttons.map(b => b.textContent)).toEqual(['Use main', 'Use a branch (recommended by its publisher)']);
  await act(async () => buttons[1].click()); await flush();
  expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['b1', 'branch', 11, 'choose', 1]]);
});

it('opens a track to its items, with the lead as its row in the list', async () => {
  await show();
  expect(host.querySelector('.ck-track-body')).toBeNull();
  await act(async () => (host.querySelector('[data-track="store"] .ck-expand') as HTMLButtonElement).click());
  const body = host.querySelector('[data-track="store"] .ck-track-body')!;
  expect(body.querySelector('.ck-lead .hs-dot.waiting')).not.toBeNull();
  expect([...body.querySelectorAll('.ck-item')].map(i => i.querySelector('.ck-item-title')!.textContent)).toEqual(['MCR-99 merge', 'second review']);
  expect(body.querySelector('.ck-item .ck-live.late')!.textContent).toContain('waits for CI run 7 (late)');
  await act(async () => (body.querySelector('.ck-lead') as HTMLButtonElement).click());
  expect(opened).toEqual(['b1']);
});

it('marks a track whose publisher ended and names its lead without a link', async () => {
  await show();
  const old = host.querySelector('[data-track="gone"]')!;
  expect(old.querySelector('.ck-stale')!.textContent).toContain('its publisher Old lead ended');
  expect(old.querySelector('button.ck-session')).toBeNull();
  expect(old.querySelector('.ck-session.gone')!.textContent).toBe('Old lead (ended)');
});

it('says so when nothing is published, and when the cockpit cannot be read', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, tracks: [], actions: [] });
  await show();
  expect(host.querySelector('.ck-empty')!.textContent).toContain('Nothing is published yet');
  expect(host.querySelector('.ck-head')!.textContent).toContain('nothing needs you');
  act(() => root.unmount()); root = createRoot(host);
  vi.mocked(harnessApi.cockpit).mockRejectedValue('Unknown op cockpit');
  await show();
  expect(host.querySelector('[role="alert"]')!.textContent).toContain('could not be read');
});

it('does not say that nothing needs the person before it has read the cockpit, or when it cannot read it', async () => {
  localStorage.setItem('hs-cockpit-closed', '1');
  vi.mocked(harnessApi.cockpit).mockReturnValue(new Promise(() => {}));
  await show();
  expect(host.querySelector('.ck-head')!.textContent).toContain('reading');
  expect(host.querySelector('.ck-head')!.textContent).not.toContain('nothing needs you');
  act(() => root.unmount()); root = createRoot(host);
  vi.mocked(harnessApi.cockpit).mockRejectedValue('Harness service unavailable');
  await show();
  expect(host.querySelector('.ck-head [role="alert"]')!.textContent).toBe('could not be read');
  expect(host.querySelector('.ck-head')!.textContent).not.toContain('nothing needs you');
});

it('reads a collapsed cockpit less often and refreshes immediately on opening', async () => {
  vi.useFakeTimers();
  try {
    localStorage.setItem('hs-cockpit-closed', '1');
    await act(async () => root.render(<Panel active hosted={hosted} label={label} onSession={() => {}}/>));
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(1);
    await act(async () => vi.advanceTimersByTimeAsync(CLOSED_POLL_MS - 1));
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(1);
    await act(async () => vi.advanceTimersByTimeAsync(1));
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(2);
    await act(async () => host.querySelector<HTMLButtonElement>('[aria-label="Show the cockpit"]')!.click());
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(3);
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(4);
    await act(async () => root.render(<Panel active={false} hosted={hosted} label={label} onSession={() => {}}/>));
    await act(async () => vi.advanceTimersByTimeAsync(CLOSED_POLL_MS));
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(4);
  } finally { vi.useRealTimers(); }
});

// Review 17589: Live stays shown while the window is hidden, so only the window's own state stops the reads
it('reads nothing while the window is hidden though Live is shown, and reads at once when it is back', async () => {
  let hidden = false;
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
  vi.useFakeTimers();
  try {
    await act(async () => root.render(<Panel active hosted={hosted} label={label} onSession={() => {}}/>));
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(1);
    await act(async () => vi.advanceTimersByTimeAsync(OPEN_POLL_MS));
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(2);
    // Hidden: neither the timer nor the visibility event reads
    hidden = true;
    await act(async () => { document.dispatchEvent(new Event('visibilitychange')); await vi.advanceTimersByTimeAsync(CLOSED_POLL_MS * 2); });
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(2);
    // Back: at once, then at the open pace
    hidden = false;
    await act(async () => { document.dispatchEvent(new Event('visibilitychange')); await vi.advanceTimersByTimeAsync(0); });
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(3);
    await act(async () => vi.advanceTimersByTimeAsync(OPEN_POLL_MS));
    expect(harnessApi.cockpit).toHaveBeenCalledTimes(4);
  } finally { vi.useRealTimers(); delete (document as unknown as { hidden?: boolean }).hidden; }
});

// Review 17589: the caller holds the terminals back while a link's card has the keyboard
it('says when the card of a link no longer keeps the keyboard: it lost it, it went with its need, or it never came', async () => {
  const need = { id: 'pr18-q2', title: 'Which way?', kind: 'decision' as const, by: 'supervisor', where: { session: 'b1' }, options: ['A', 'B'], risk: 'reversible' as const, need: true, updated: 3 };
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [need] });
  const scroll = vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(() => {});
  let left = 0;
  const ask = async (at: number, key = 'supervisor/pr18-q2') => { await act(async () => root.render(<Panel active hosted={hosted} label={label} onSession={() => {}} focus={{ key, at }} onCardLeft={() => { left++; }}/>)); await flush(); };
  try {
    await show();
    await ask(1);
    const card = host.querySelector<HTMLElement>('[data-need="supervisor/pr18-q2"]')!;
    expect(document.activeElement).toBe(card);
    expect(left).toBe(0);
    // It lost the keyboard
    await act(async () => { card.blur(); });
    expect(left).toBe(1);
    // It went with its need while it had the keyboard
    await ask(2);
    expect(document.activeElement).toBe(host.querySelector('[data-need="supervisor/pr18-q2"]'));
    expect(left).toBe(1);
    vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [] });
    await act(async () => { document.dispatchEvent(new Event('visibilitychange')); }); await flush();
    expect(host.querySelector('[data-need="supervisor/pr18-q2"]')).toBeNull();
    expect(left).toBe(2);
    // It never came: the wait lapses
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      await act(async () => root.render(<Panel active hosted={hosted} label={label} onSession={() => {}} focus={{ key: 'supervisor/gone-1', at: 3 }} onCardLeft={() => { left++; }}/>));
      expect(left).toBe(2);
      await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
      expect(left).toBe(3);
    } finally { vi.useRealTimers(); }
  } finally { scroll.mockRestore(); }
});

it('names a session the service says runs, and the list has not shown yet, without calling it ended', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, sessions: { ...doc.sessions, late: { name: 'Late one', state: 'working' } }, tracks: [{ id: 'l', title: 'Late track', lead: 'late', by: 'late', state: 'moving', updated: Date.now() }], actions: [] });
  await show();
  const track = host.querySelector('[data-track="l"]')!;
  expect(track.querySelector('.ck-session')!.textContent).toBe('Late one');
  expect(track.querySelector('.ck-stale')).toBeNull();
});

it('shows that the owner typed in a session instead of repeating that it waits for them (MCR-103)', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({
    ...doc,
    tracks: [{ ...doc.tracks[0], ownerTyped: Date.now() - 60000 }],
    actions: [{ ...doc.actions[0], ownerTyped: Date.now() - 60000 }, { id: 'other', title: 'Another thing', kind: 'live_check', by: 'r1', urgency: 'whenever', updated: Date.now() }],
  });
  await show();
  // The action stays in sight, after what still stands, without its urgency and not counted
  expect([...host.querySelectorAll('.ck-action')].map(a => a.getAttribute('data-action'))).toEqual(['other', 'word']);
  const word = host.querySelector('[data-action="word"]')!;
  expect(word.classList.contains('behind')).toBe(true);
  expect(word.querySelector('.ck-urgency')).toBeNull();
  expect(word.querySelector('.ck-live.answered')!.textContent).toContain('you typed there');
  expect(host.querySelector('.ck-head')!.textContent).toContain('1 needs you');
  // The track loses the red state and the "waits on you"
  const track = host.querySelector('[data-track="store"]')!;
  expect(track.querySelector('.ck-state.answered')!.textContent).toContain('you typed');
  expect(track.querySelector('.ck-state.waiting_human')).toBeNull();
  expect(track.textContent).not.toContain('waits on you');
});

it('says nothing new needs the owner when every action is one they already typed for', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [{ ...doc.actions[0], ownerTyped: Date.now() }] });
  await show();
  expect(host.querySelector('.ck-head .ck-count')!.textContent).toBe('nothing new needs you');
  expect(host.querySelector('.ck-head .ck-count')!.classList.contains('needs')).toBe(false);
});

it('says that the session of an action has ended', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [{ ...doc.actions[0], where: { session: 'old' }, sessionEnded: true }] });
  await show();
  const word = host.querySelector('[data-action="word"]')!;
  expect(word.querySelector('.ck-live.answered')!.textContent).toBe('its session ended');
  expect(word.querySelector('.ck-urgency')).toBeNull();
});

it('does not name the Supervisor as the publisher of a track another session leads, nor a lead that published its own (MCR-127)', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, tracks: [{ ...doc.tracks[0], by: 'supervisor' }, { ...doc.tracks[0], id: 'own' }], actions: [] });
  await show();
  for (const id of ['store', 'own']) {
    const row = host.querySelector(`[data-track="${id}"]`)!;
    expect(row.querySelector('.ck-role'), id).toBeNull();
    expect(row.querySelector('.ck-track-meta')!.textContent, id).toBe('Buildera while ago');
  }
});

it('shows a track row\'s lead whole, its age once, and the summary and "waits on" each on a line of its own (MCR-127)', async () => {
  const long = 'Vadim plugin Windows branches merge status';
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, sessions: { ...doc.sessions, b1: { name: long } }, tracks: [{ ...doc.tracks[0], by: 'supervisor' }], actions: [] });
  await act(async () => root.render(<Panel active hosted={[session('b1', long), session('r1', 'Reviewer')]} label={label} onSession={() => {}}/>)); await flush();
  const row = host.querySelector('[data-track="store"]')!;
  const line = row.querySelector('.ck-track-line')!;
  expect([...line.children].map(c => c.className.split(' ')[0])).toEqual(['ck-expand', 'ck-state', 'ck-track-title', 'ck-track-meta']);
  // The Supervisor published it: its panel does not say "by Supervisor" on every row
  const meta = line.querySelector('.ck-track-meta')!;
  expect([...meta.children].map(c => c.className.split(' ')[0])).toEqual(['ck-session', 'ck-age']);
  expect(meta.textContent).not.toContain('Supervisor');
  expect(meta.querySelector('.ck-session')!.textContent).toBe(long);
  // The age, once, with what it means in the tooltip
  expect(row.textContent!.match(/a while ago/g)).toHaveLength(1);
  expect(meta.querySelector('.ck-age')!.getAttribute('title')).toBe('Published a while ago');
  // The summary and whom it waits on: each a line of its own, nothing in a tooltip because nothing is cut
  const lines = [...row.querySelectorAll(':scope > .ck-track-text')];
  expect(lines.map(l => l.textContent)).toEqual(['review done, merge waits', 'waits on you, CI run 7']);
  expect(lines[1].classList.contains('ck-track-waits')).toBe(true);
});

it('names a publisher who is neither the lead nor the Supervisor, and an old track once and quietly (MCR-127)', async () => {
  const old = Date.now() - 2 * 86400_000;
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, tracks: [{ ...doc.tracks[0], by: 'r1', updated: old }, { id: 'lost', title: 'Lost lead', lead: '2bf718883cd7', by: 'supervisor', state: 'moving', updated: old }], actions: [] });
  await show();
  const row = host.querySelector('[data-track="store"]')!;
  const meta = row.querySelector('.ck-track-meta')!;
  expect([...meta.children].map(c => c.textContent)).toEqual(['lead', 'Builder', 'by Reviewer', 'a while ago']);
  // Old: no "stale:" on the state, no second age; the age is dimmed and says why in its tooltip
  expect(row.querySelector('.ck-state')!.textContent).toBe('waits for you');
  expect(row.textContent).not.toMatch(/stale|not updated since/);
  expect(row.classList.contains('old')).toBe(true);
  const age = meta.querySelector('.ck-age')!;
  expect(age.classList.contains('ck-old')).toBe(true);
  expect(age.getAttribute('title')).toContain('the published text may be behind');
  // A gone lead the cockpit kept no name of: words, with its pointer in the tooltip only
  const lost = host.querySelector('[data-track="lost"] .ck-session.gone')!;
  expect(lost.textContent).toBe('a gone session');
  expect(lost.getAttribute('title')).toBe('mcr:2bf718883cd7: the harness has no such session any more');
});

it('never cuts a track row: no ellipsis, the title breaks only a word wider than itself (MCR-105, MCR-127)', () => {
  // The declarations of the first rule whose selector list is exactly this
  const rule = (selector: string) => { const at = css.indexOf(`\n${selector} {`); return at < 0 ? '' : css.slice(at, css.indexOf('}', at)); };
  // "anywhere" made the title's smallest width one letter: the row then ran down the page letter by letter
  expect(css).not.toMatch(/\.ck-track[^{]*\{[^}]*overflow-wrap: anywhere/);
  expect(rule('.ck-track-title')).toContain('min-width: min(10em, 100%)');
  // Who leads and when wrap to the next line instead of being cut
  expect(rule('.ck-track-line')).toContain('flex-wrap: wrap');
  expect(rule('.ck-track-meta')).toContain('flex-wrap: wrap');
  for (const selector of ['.ck-track-line', '.ck-track-title', '.ck-track-meta', '.ck-track > p.ck-track-text']) {
    expect(rule(selector), selector).not.toMatch(/text-overflow: ellipsis|white-space: nowrap|overflow: hidden/);
  }
  expect(css).toMatch(/@container ck-col \(max-width: 460px\) \{[^@]*\.ck-track-meta \{ flex: 1 1 100%/);
});

it('can be collapsed, and stays so', async () => {
  await show();
  await act(async () => (host.querySelector('.ck-head .ck-expand') as HTMLButtonElement).click());
  expect(host.querySelector('.ck-body')).toBeNull();
  expect(host.querySelector('.ck-resizer')).toBeNull();
  expect(host.querySelector('.ck-head')!.textContent).toContain('2 need you');
  act(() => root.unmount()); root = createRoot(host);
  await show();
  expect(host.querySelector('.ck-body')).toBeNull();
});

it.each(['derived', 'merged'])('clears an empty-box hold from a %s row using its timestamp', async kind => {
  const since = Date.now() - 60_000;
  const action = kind === 'derived'
    ? { id: 'held:r1', title: 'Unsent line', kind: 'held_line' as const, derived: 'held' as const, where: { session: 'r1' }, since }
    : { ...doc.actions[0], where: { session: 'r1' }, live: { held: since } };
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [action] });
  vi.mocked(harnessApi.clearDraft).mockResolvedValue(undefined);
  await show();
  const clear = [...host.querySelectorAll('button')].find(button => button.textContent === 'Clear hold for empty input');
  expect(clear).toBeDefined();
  await act(async () => { clear?.click(); });
  expect(harnessApi.clearDraft).toHaveBeenCalledExactlyOnceWith('r1', since);
  expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
});

it('shows a session at a prompt with nothing published, at the first read, and drops it when the prompt is answered (MCR-118)', async () => {
  const empty: Cockpit = { schema: 1, version: 0, updated: 0, sessions: { r1: { name: 'Reviewer' } }, tracks: [], actions: [] };
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...empty, actions: [{ id: 'prompt:r1', title: 'Reviewer asks for your answer in its terminal', kind: 'answer_prompt', derived: 'prompt', where: { session: 'r1' }, since: Date.now() }] });
  await show();
  const row = host.querySelector('[data-action="prompt:r1"]')!;
  expect(row.textContent).toContain('Reviewer asks for your answer in its terminal');
  expect(row.querySelector('.ck-urgency')!.textContent).toBe('now');
  expect(row.classList.contains('derived')).toBe(true);
  expect(host.querySelector('.ck-head')!.textContent).toContain('1 needs you');
  // The row opens its session
  await act(async () => (row.querySelector('.ck-session') as HTMLElement).click());
  expect(opened).toEqual(['r1']);
  // Answered: the next read has no row, and the panel says so
  vi.mocked(harnessApi.cockpit).mockResolvedValue(empty);
  await act(async () => { await new Promise(resolve => setTimeout(resolve, 2100)); });
  expect(host.querySelector('[data-action="prompt:r1"]')).toBeNull();
  expect(host.querySelector('.ck-head')!.textContent).toContain('nothing needs you');
});

it('shows how long an unsent line has stood, and an overdue human wait with what the session registered (MCR-118)', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ schema: 1, version: 0, updated: 0, sessions: { b1: { name: 'Builder' }, r1: { name: 'Reviewer' } }, tracks: [], actions: [
    { id: 'held:b1', title: 'Messages and tasks for Builder wait for a line you have not sent there', kind: 'held_line', derived: 'held', where: { session: 'b1' }, since: Date.now() - 12 * 60_000, detail: 'If its input box is empty, press Enter there: nothing is sent and the hold ends. If it holds text, send it, or delete it.' },
    { id: 'wait:w1', title: 'Reviewer waits for you, past the time it expected', kind: 'human_wait', derived: 'wait', where: { session: 'r1' }, since: Date.now() - 3600_000, detail: 'a go for the fault run' },
  ] });
  await show();
  const held = host.querySelector('[data-action="held:b1"]')!;
  expect(held.textContent).toContain('unsent for 12 min');
  expect(held.textContent).toContain('If its input box is empty, press Enter there: nothing is sent and the hold ends.');
  // Never Ctrl+C: in a working agent it stops the turn (MCR-122)
  expect(host.textContent).not.toContain('Ctrl+C');
  expect(held.querySelector('.ck-urgency')!.textContent).toBe('today');
  const wait = host.querySelector('[data-action="wait:w1"]')!;
  expect(wait.textContent).toContain('It registered: a go for the fault run');
  expect(wait.querySelector('.ck-kind')!.textContent).toBe('waits for you');
  const controls = [...host.querySelectorAll('.ck-action button')].filter(b => !b.classList.contains('ck-session'));
  expect(controls.map(button => button.textContent)).toEqual(['Clear hold for empty input']);
  expect(held.contains(controls[0])).toBe(true);
});

it('merges what the harness knows into the published action for the same session: one row, its chips, the harness urgency (MCR-118)', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [
    { ...doc.actions[0], urgency: 'whenever', live: { prompt: Date.now() - 60_000, report: { id: 'r9', since: Date.now(), text: 'Which branch?' } } },
  ] });
  await show();
  const rows = [...host.querySelectorAll('.ck-action')];
  expect(rows.map(r => r.getAttribute('data-action'))).toEqual(['word']);
  const row = rows[0];
  expect(row.classList.contains('merged')).toBe(true);
  expect(row.querySelector('.ck-urgency')!.textContent).toBe('now');
  expect([...row.querySelectorAll('.ck-live.harness')].map(c => c.textContent)).toEqual(['at a prompt · a while ago', 'reported: needs you · a while ago']);
  expect(row.textContent).toContain('Builder reported: Which branch?');
  // No Place while the session asks at a prompt (the service would refuse it): the reason instead
  expect(row.textContent).not.toContain('Place in Builder, unsent');
  expect(row.textContent).toContain('No button while Builder asks at a prompt: answer it there first.');
  expect(row.textContent).not.toContain('the report it names is closed');
  // Once the prompt is answered, the published row has its click again
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [{ ...doc.actions[0], live: { report: { id: 'r9', since: Date.now(), text: 'Which branch?' } } }] });
  await act(async () => { await new Promise(resolve => setTimeout(resolve, 2100)); });
  expect(host.querySelector('[data-action="word"]')!.textContent).toContain('Place in Builder, unsent');
});

it('says that the cockpit could not be read when a read hangs, instead of showing the last one as now (MCR-118)', async () => {
  vi.useFakeTimers();
  try {
    await act(async () => root.render(<Panel active hosted={hosted} label={label} onSession={id => opened.push(id)}/>));
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(host.querySelector('.ck-head')!.textContent).toContain('2 need you');
    // The service stops answering
    vi.mocked(harnessApi.cockpit).mockReturnValue(new Promise(() => {}));
    await act(async () => { await vi.advanceTimersByTimeAsync(2000 + READ_TIMEOUT_MS + 10); });
    expect(host.querySelector('.ck-head')!.textContent).toContain('could not be read');
    expect(host.querySelector('p.ck-empty[role="alert"]')!.textContent).toContain('no answer from the harness service in 5 s');
    // It answers again: the error goes
    vi.mocked(harnessApi.cockpit).mockResolvedValue(doc);
    await act(async () => { await vi.advanceTimersByTimeAsync(2010); });
    expect(host.querySelector('.ck-head')!.textContent).toContain('2 need you');
  } finally {
    vi.useRealTimers();
  }
});

// MCR-124 S1 (M5): needs asked with `report` reach today's panel in their older form. A need
// that is guarded (an owner word, or a choice that cannot simply be undone) comes as
// `unclickable` and gets no button; a plain one gets the buttons of a decision, by ids
it('shows the action form of needs: buttons for a plain one, none for a guarded one, a question as text', async () => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, tracks: [], actions: [
    { id: 'branch', title: 'Which branch?', kind: 'decision', by: 'b1', where: { session: 'b1' }, options: ['Use main', 'Use a branch'], recommended: 'Use a branch', risk: 'reversible', need: true, source: ['r7'], updated: 11 },
    { id: 'go-on', title: 'Go on?', kind: 'decision', by: 'b1', where: { session: 'b1' }, options: ['go on'], risk: 'reversible', need: true, updated: 12 },
    { id: 'paid', title: 'Run the paid step?', kind: 'decision', by: 'b1', where: { session: 'b1' }, options: ['Run it', 'Wait'], risk: 'spend', amount: '40 EUR', need: true, unclickable: ['options'], updated: 13 },
    { id: 'why', title: 'Why did the build break?', kind: 'question', by: 'r1', where: {}, risk: 'reversible', need: true, updated: 14 },
  ] });
  vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ placed: 'b1' });
  await show();
  const buttons = (id: string) => [...host.querySelectorAll(`[data-action="${id}"] .ck-choices button.ck-do`)].map(b => b.textContent);
  expect(buttons('branch')).toEqual(['Use main', 'Use a branch (recommended by its publisher)']);
  expect(buttons('go-on')).toEqual(['go on']);
  // Guarded: the choices as text, no button, and why
  expect(buttons('paid')).toEqual([]);
  const paid = host.querySelector('[data-action="paid"]')!;
  expect([...paid.querySelectorAll('.ck-options li')].map(li => li.textContent)).toEqual(['Run it', 'Wait']);
  expect(paid.textContent).toContain('No buttons');
  // A question has nothing to place: its title is shown, and the row renders
  expect(host.querySelector('[data-action="why"]')!.textContent).toContain('Why did the build break?');
  expect(host.querySelectorAll('[data-action="why"] .ck-choices button.ck-do')).toHaveLength(0);
  // A click names the need by its ids and stamp, as for an action
  await act(async () => ([...host.querySelectorAll('[data-action="branch"] .ck-choices button.ck-do')][1] as HTMLButtonElement).click()); await flush();
  expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([['b1', 'branch', 11, 'choose', 1]]);
});

// MCR-219: a need link in a terminal asks the panel for that need's card
it('opens a need\'s card from a link: unfolds its publisher, scrolls to it, focuses and marks it, and answers nothing', async () => {
  const many = Array.from({ length: 5 }, (_, i) => ({ id: `fix-${i}`, title: `Fix ${i}`, kind: 'decision' as const, by: 'b1', where: { session: 'b1' }, options: ['Yes', 'No'], risk: 'reversible' as const, need: true, updated: i + 1 }));
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: many });
  await show();
  // Folded: the fifth is not drawn
  expect(host.querySelector('[data-need="b1/fix-4"]')).toBeNull();
  const scrolled: string[] = [];
  const scroll = vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(function (this: HTMLElement) { scrolled.push(this.dataset.need ?? ''); });
  let served = 0;
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  try {
    await act(async () => root.render(<Panel active hosted={hosted} label={label} onSession={id => opened.push(id)} focus={{ key: 'b1/fix-4', at: 1 }} onFocused={() => { served++; }}/>));
    const card = host.querySelector<HTMLElement>('[data-need="b1/fix-4"]')!;
    expect(card).not.toBeNull();
    expect(scrolled).toEqual(['b1/fix-4']);
    expect(document.activeElement).toBe(card);
    expect(card.classList.contains('ck-target')).toBe(true);
    expect(served).toBe(1);
    // Marked for a moment only
    await act(async () => { await vi.advanceTimersByTimeAsync(TARGET_MARK_MS); });
    expect(card.classList.contains('ck-target')).toBe(false);
  } finally { vi.useRealTimers(); scroll.mockRestore(); }
  // Nothing was answered, placed or opened for it
  expect(harnessApi.cockpitAct).not.toHaveBeenCalled();
  expect(opened).toEqual([]);
});

it('waits for the card while the cockpit is collapsed and the need is not read yet', async () => {
  const need = { id: 'pr18-q2', title: 'Which way?', kind: 'decision' as const, by: 'supervisor', where: { session: 'b1' }, options: ['A', 'B'], risk: 'reversible' as const, need: true, updated: 3 };
  localStorage.setItem('hs-cockpit-closed', '1');
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [] });
  const scroll = vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(() => {});
  // A Live view that uncollapses the panel when asked for a card, as LiveWorkspace does
  function Opening({ focus }: { focus: { key: string; at: number } | null }) {
    const read = useCockpit(true);
    return <><button aria-label="open it" onClick={read.open}/><CockpitPanel read={read} hosted={hosted} label={label} onSession={() => {}} focus={focus}/></>;
  }
  try {
    await act(async () => root.render(<Opening focus={{ key: 'supervisor/pr18-q2', at: 1 }}/>)); await flush();
    expect(scroll).not.toHaveBeenCalled();
    // Opened, and the next read brings the need: the card is scrolled to then
    vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [need] });
    await act(async () => (host.querySelector('button[aria-label="open it"]') as HTMLButtonElement).click()); await flush();
    expect(host.querySelector('[data-need="supervisor/pr18-q2"]')!.classList.contains('ck-target')).toBe(true);
    expect(scroll).toHaveBeenCalledTimes(1);
  } finally { scroll.mockRestore(); }
});

it('draws a session\'s board from its own read, without the prompt in that session, and nothing when it holds nothing else', async () => {
  const board = (session: string, shown = true) => act(async () => root.render(<SessionBoard session={session} shown={shown} hosted={hosted} label={label} onSession={id => opened.push(id)}/>));
  // Off screen: not read
  await board('b1', false); await flush();
  expect(harnessApi.cockpit).not.toHaveBeenCalled();
  await board('b1'); await flush();
  expect(harnessApi.cockpit).toHaveBeenCalledWith('b1');
  const panel = host.querySelector('.ck-panel.ck-board')!;
  expect(panel.getAttribute('aria-label')).toBe('Session board');
  expect(panel.querySelector('.ck-scope')!.textContent).toBe('this session');
  expect([...panel.querySelectorAll('.ck-action')].map(a => a.getAttribute('data-action'))).toEqual(['prompt:r1', 'word']);
  // Its own collapse: the Supervisor's cockpit stays as it was
  await act(async () => panel.querySelector<HTMLButtonElement>('.ck-head .ck-expand')!.click());
  expect(localStorage.getItem('hs-board-closed')).toBe('1');
  expect(localStorage.getItem('hs-cockpit-closed')).toBeNull();
  // r1's board would hold only r1's own prompt: its terminal is right under it, so there is no board
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, tracks: [], actions: doc.actions.filter(a => a.id === 'prompt:r1') });
  await board('r1'); await flush();
  expect(harnessApi.cockpit).toHaveBeenLastCalledWith('r1');
  expect(host.querySelector('.ck-panel')).toBeNull();
});

it('draws a published reference as a button only when its publisher\'s folder resolves it, and asks before it opens (MCR-457)', async () => {
  useReferenceLinks.getState().loaded({ settings: {
    jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR'] }],
    repos: [{ folder: '/work', kind: 'github', url: 'https://github.com/lambda-house/agent-mcr' }, { folder: '/home', kind: 'gitlab', url: 'http://gitlab.lan:8080/team/app' }],
  } });
  const stamp = Date.now();
  const withLead = [...hosted, session('h1', 'Home', { cwd: '/home/app', harness: { name: 'Home', named: true, profile: 'claude', state: 'waiting', attention: { kind: 'assessment', report: 'needs_human', text: 'look at MCR-99', since: 1 } } as Hosted['harness'] })];
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, tracks: [
    { ...doc.tracks[0], refs: ['MCR-99', '#88', 'OTHER-1', 'https://example.com/x', 'http://example.com/y'], updated: stamp },
    // Published in a folder whose repository the cockpit does not open (http, a port, a local host): text
    { id: 'home', title: 'Home', lead: 'h1', by: 'h1', state: 'moving', refs: ['#3', 'MCR-5'], updated: stamp, items: [{ id: 'x', title: 'x', ref: '#4', owner: 'h1', state: 'doing' }] },
    // A publisher the list does not hold: no folder, no button, for a written address too (the service refuses it)
    { ...doc.tracks[1], refs: ['MCR-1', 'https://github.com/lambda-house/agent-mcr/pull/1'] },
    // References and no items: the track still unfolds; past six they fold (review c19520, P3-2)
    { id: 'many', title: 'Many', lead: 'b1', by: 'b1', state: 'moving', refs: ['MCR-1', 'MCR-2', 'MCR-3', 'MCR-4', 'MCR-5', 'MCR-6', 'MCR-7', 'MCR-8'], updated: stamp },
  ], actions: [{ id: 'n1', title: 'Which?', kind: 'decision', by: 'b1', need: true, options: ['a', 'b'], refs: ['#7'], risk: 'reversible', updated: 12 }] });
  vi.mocked(harnessApi.cockpitAct).mockImplementation(async (_by, _id, _updated, what, option) => what !== 'ref_link' ? { opened: 'github.com' } : option === 3
    ? { link: { href: 'https://example.com/x', host: 'example.com', path: '/x', query: '', known: false }, written: true, question: 8 }
    : { link: { href: 'https://github.com/lambda-house/agent-mcr/issues/88', host: 'github.com', path: '/lambda-house/agent-mcr/issues/88', query: '', known: true }, written: false, question: 7 });
  await act(async () => root.render(<Panel active hosted={withLead} label={label} onSession={() => {}}/>)); await flush();
  for (const id of ['store', 'home', 'gone', 'many']) await act(async () => (host.querySelector(`[data-track="${id}"] .ck-expand`) as HTMLButtonElement).click());
  const refs = (track: string) => [...host.querySelectorAll(`[data-track="${track}"] .ck-track-body .ck-ref`)].map(b => [b.textContent, b.getAttribute('title')]);
  expect(refs('store')).toEqual([
    ['MCR-99', 'https://teob.atlassian.net/browse/MCR-99: you are shown where it goes first'],
    ['#88', 'https://github.com/lambda-house/agent-mcr/issues/88: you are shown where it goes first'],
    ['https://example.com/x', 'https://example.com/x: you are shown where it goes first'],
    // The item's ref
    ['MCR-99', 'https://teob.atlassian.net/browse/MCR-99: you are shown where it goes first'],
  ]);
  expect(host.querySelector('[data-track="store"] .ck-track-body > .ck-source')!.textContent).toBe('refs: MCR-99, #88, OTHER-1, https://example.com/x, http://example.com/y');
  expect(refs('home').map(r => r[0])).toEqual(['MCR-5']);
  expect(refs('gone')).toEqual([]);
  expect(host.querySelector('[data-track="gone"] .ck-source')!.textContent).toBe('refs: MCR-1, https://github.com/lambda-house/agent-mcr/pull/1');
  expect(refs('many').map(r => r[0])).toEqual(['MCR-1', 'MCR-2', 'MCR-3', 'MCR-4', 'MCR-5', 'MCR-6', '2 more']);
  await act(async () => (host.querySelector('[data-track="many"] .ck-ref-more') as HTMLButtonElement).click());
  expect(refs('many').map(r => r[0])).toEqual(['MCR-1', 'MCR-2', 'MCR-3', 'MCR-4', 'MCR-5', 'MCR-6', 'MCR-7', 'MCR-8']);
  // The lead row in the cockpit stays the session's button: no link inside it (review 19520, P1-1)
  expect(host.querySelector('[data-track="home"] .ck-lead')!.textContent).toContain('look at MCR-99');
  expect(host.querySelectorAll('.ck-lead .ck-ref, .ck-lead .hs-row-ref, .ck-lead a')).toHaveLength(0);
  // A need's refs
  expect([...host.querySelectorAll('[data-action="n1"] .ck-ref')].map(b => b.textContent)).toEqual(['#7']);
  // A click names the place, the stamp and the index; the question shows the reference with what the service read
  await act(async () => ([...host.querySelectorAll('[data-track="store"] .ck-track-body .ck-ref')].find(b => b.textContent === '#88') as HTMLButtonElement).click()); await flush();
  const dialog = document.querySelector('[role="alertdialog"]')!;
  expect([...dialog.querySelectorAll('.ck-link dd')].map(d => d.textContent)).toEqual(['github.com', '/lambda-house/agent-mcr/issues/88', '(none)', '#88']);
  expect(dialog.querySelector('.ck-link-warn')).toBeNull();
  expect((document.activeElement as HTMLElement).textContent).toBe('Cancel');
  expect(dialog.textContent).toContain('the address is what Settings → Links names for it');
  await act(async () => ([...dialog.querySelectorAll('button')].find(b => b.textContent === 'Open link')! as HTMLButtonElement).click()); await flush();
  expect(host.querySelector('[data-track="store"] .ck-track-body .ck-said')!.textContent).toContain('Opened github.com in your browser.');
  // An address the agent wrote is said to be the agent's, with the stronger warning off the setting's projects
  await act(async () => ([...host.querySelectorAll('[data-track="store"] .ck-track-body .ck-ref')].find(b => b.textContent === 'https://example.com/x') as HTMLButtonElement).click()); await flush();
  const written = document.querySelector('[role="alertdialog"]')!;
  expect(written.textContent).toContain('An agent wrote this address.');
  expect(written.textContent).not.toContain('Settings → Links names for it');
  expect(written.querySelector('.ck-link-warn')).not.toBeNull();
  await act(async () => ([...written.querySelectorAll('button')].find(b => b.textContent === 'Cancel')! as HTMLButtonElement).click()); await flush();
  await act(async () => (host.querySelector('[data-action="n1"] .ck-ref') as HTMLButtonElement).click()); await flush();
  // Each Open sends back the number of the question it answers
  expect(vi.mocked(harnessApi.cockpitAct).mock.calls).toEqual([
    ['b1', 'store', stamp, 'ref_link', 1, 'track', undefined], ['b1', 'store', stamp, 'ref_open', 1, 'track', 7],
    ['b1', 'store', stamp, 'ref_link', 3, 'track', undefined], ['b1', 'n1', 12, 'ref_link', 0, 'need', undefined],
  ]);
  useReferenceLinks.getState().loaded({ settings: { jira: [], repos: [] } });
});

/** What the link question holds, from top to bottom */
const questionOrder = (dialog: Element) => [...dialog.querySelectorAll('.ui-dialog__body *')].flatMap(e =>
  e.matches('.ck-link-warn') ? ['warning'] : e.matches('dt') ? [e.textContent] : e.matches('p') ? ['explanation'] : []);

/** Clicks the one reference of a need and gives the question back */
const askReference = async (text: string, link: { href: string; host: string; path: string; query: string; known: boolean }, written: boolean) => {
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, tracks: [], actions: [{ id: 'n1', title: 'Which?', kind: 'decision', by: 'b1', need: true, options: ['a', 'b'], refs: [text], risk: 'reversible', updated: 12 }] });
  vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ link, written, question: 1 });
  await show();
  await act(async () => (host.querySelector('[data-action="n1"] .ck-ref') as HTMLButtonElement).click()); await flush();
  return document.querySelector('[role="alertdialog"]')!;
};

it('never shows an address an agent wrote as it wrote it: a look-alike host is read as the parser reads it, under the warning (MCR-457)', async () => {
  // A Cyrillic letter for the i, then wide characters to the limit, which would fill the question
  const start = 'https://g\u0456thub.com/lambda-house/agent-mcr/pull/135';
  const raw = start + '宽'.repeat(500 - start.length);
  const url = new URL(raw);
  expect(url.hostname).toMatch(/^xn--/);
  const dialog = await askReference(raw, { href: url.href, host: url.hostname, path: url.pathname, query: '', known: false }, true);
  expect(questionOrder(dialog)).toEqual(['warning', 'Host', 'Path', 'Query', 'explanation']);
  expect([...dialog.querySelectorAll('.ck-link dd')].map(d => d.textContent)).toEqual([url.hostname, url.pathname, '(none)']);
  // Not as text, nor in an attribute
  for (const agents of [raw, start, 'g\u0456thub', '宽']) expect(dialog.outerHTML).not.toContain(agents);
  expect(dialog.querySelector('.ck-link-warn')!.textContent).toContain('or it names a project Settings → Links does not name');
  expect(dialog.textContent).toContain('An agent wrote this address.');
});

it('shows a short form below where it goes, and the warning above both (MCR-457)', async () => {
  useReferenceLinks.getState().loaded({ settings: { jira: [], repos: [{ folder: '/work', kind: 'github', url: 'https://github.com/lambda-house/agent-mcr' }] } });
  const dialog = await askReference('other/repo#7', { href: 'https://github.com/other/repo/issues/7', host: 'github.com', path: '/other/repo/issues/7', query: '', known: false }, false);
  expect(questionOrder(dialog)).toEqual(['warning', 'Host', 'Path', 'Query', 'Reference', 'explanation']);
  expect([...dialog.querySelectorAll('.ck-link dd')].map(d => d.textContent)).toEqual(['github.com', '/other/repo/issues/7', '(none)', 'other/repo#7']);
  useReferenceLinks.getState().loaded({ settings: { jira: [], repos: [] } });
});

it('puts the warning above the host for an action\'s link too, where a long path cannot push it away (MCR-457)', async () => {
  const path = `/${'a'.repeat(400)}`;
  vi.mocked(harnessApi.cockpit).mockResolvedValue({ ...doc, actions: [{ id: 'pr', title: 'Read the PR', kind: 'external', by: 'b1', where: { url: `https://example.com${path}` }, updated: 9 }] });
  vi.mocked(harnessApi.cockpitAct).mockResolvedValue({ link: { href: `https://example.com${path}`, host: 'example.com', path, query: '', known: false } });
  await show();
  await act(async () => ([...host.querySelectorAll('[data-action="pr"] button.ck-do')].find(b => b.textContent === 'Open link…') as HTMLButtonElement).click()); await flush();
  expect(questionOrder(document.querySelector('[role="alertdialog"]')!)).toEqual(['warning', 'Host', 'Path', 'Query', 'explanation']);
});
