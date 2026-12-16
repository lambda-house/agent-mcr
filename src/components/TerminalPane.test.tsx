// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import TerminalPane, { keep, RESIZE_SETTLE_MS } from './TerminalPane';
import { harnessApi } from '../utils/harness';
import { openExternal } from '../utils/tauri';
import { referenceMatcher } from '../utils/terminalLinks';
import { TERMINAL_FONT_FALLBACK, useTerminalFont } from '../utils/terminalFont';

type Link = { range: { start: { x: number; y: number }; end: { x: number; y: number } }; text: string; activate: (e: MouseEvent, text: string) => void; hover?: (e: MouseEvent, text: string) => void; leave?: (e: MouseEvent, text: string) => void };
type Provider = { provideLinks: (y: number, done: (links: Link[] | undefined) => void) => void };

// A stand-in for xterm: the screen is the lines the test sets, one cell per column
type Marker = { line: number; disposed: boolean; dispose: () => void; onDispose: (f: () => void) => void };
type Decoration = { marker: Marker; x: number; width: number; options: Record<string, unknown>; element: HTMLElement; disposed: boolean };
const screen = vi.hoisted(() => ({
  lines: [] as string[][], wrapped: new Set<number>(), provider: null as unknown, focused: 0, providers: 0,
  decorations: [] as Decoration[], render: (() => {}) as (start: number, end: number) => void, switchBuffer: () => {},
  resized: [] as ((size: { cols: number; rows: number }) => void)[], cellReads: 0, alternate: false, selected: false,
  // What the pane set on the terminal: the handler of OSC 8 hyperlinks
  options: {} as { linkHandler?: { activate: (e: MouseEvent, uri: string, range: Link['range']) => void }; fontFamily?: string; fontSize?: number },
  // What each terminal was made with, and how often a terminal was fitted
  created: [] as Record<string, unknown>[], fits: 0,
  // The font size each fit saw; whether a fit that changes the size tells the terminal's resize listeners
  fitFonts: [] as (number | undefined)[], fitResizes: false,
  setRevealOnScroll: vi.fn(),
  keyHandler: null as ((e: KeyboardEvent) => boolean) | null, inputs: [] as [string, boolean | undefined][],
  // MCR-139: terminals made, what each was written and how often it started over; the size a laid-out pane fits to
  made: 0, written: [] as string[][], resets: [] as number[], fitted: null as { cols: number; rows: number } | null,
}));
vi.mock('@xterm/xterm', () => ({
  Terminal: class {
    cols = 80; rows = 24; unicode = { activeVersion: '' }; options = screen.options;
    _core = { _viewport: { _scrollableElement: { setRevealOnScroll: screen.setRevealOnScroll } } };
    buffer = { active: { viewportY: 0, baseY: 0, cursorY: 0, get type() { return screen.alternate ? 'alternate' : 'normal'; }, getLine: (y: number) => {
      const cells = screen.lines[y];
      return cells && { length: cells.length, isWrapped: screen.wrapped.has(y), translateToString: (_trim?: boolean, start = 0, end = cells.length) => cells.slice(start, end).map(c => c || ' ').join(''),
        getCell: (x: number) => { screen.cellReads++; return { getChars: () => cells[x], getWidth: () => (cells[x] === '' && x > 0 && cells[x - 1].charCodeAt(0) > 0x2e80 ? 0 : 1) }; } };
    } }, onBufferChange: (f: () => void) => { screen.switchBuffer = f; return { dispose() {} }; } };
    onRender(f: (e: { start: number; end: number }) => void) { screen.render = (start, end) => f({ start, end }); return { dispose() {} }; }
    registerMarker(offset: number) {
      const done: (() => void)[] = [];
      const marker: Marker = { line: offset, disposed: false, dispose() { if (!marker.disposed) { marker.disposed = true; done.forEach(f => f()); } }, onDispose(f) { done.push(f); } };
      return marker;
    }
    registerDecoration(options: { marker: Marker; x: number; width: number }) {
      const element = document.createElement('div');
      element.className = 'xterm-decoration';
      const d: Decoration = { marker: options.marker, x: options.x, width: options.width, options, element, disposed: false };
      screen.decorations.push(d);
      return { onRender(f: (e: HTMLElement) => void) { f(element); }, dispose() { d.disposed = true; } };
    }
    made = screen.made++;
    constructor(options?: Record<string, unknown>) { screen.written[this.made] = []; screen.resets[this.made] = 0; screen.created[this.made] = options ?? {}; }
    loadAddon(addon: { activate?: (t: unknown) => void }) { addon.activate?.(this); }
    open() {} paste() {} dispose() {} refresh() {}
    write(data: Uint8Array | string, parsed?: () => void) { const text = typeof data === 'string' ? data : new TextDecoder().decode(data); if (text) screen.written[this.made].push(text); parsed?.(); }
    reset() { screen.resets[this.made]++; screen.written[this.made] = []; }
    resize(cols: number, rows: number) { this.cols = cols; this.rows = rows; }
    attachCustomKeyEventHandler(f: (e: KeyboardEvent) => boolean) { screen.keyHandler = f; } attachCustomWheelEventHandler() {}
    input(data: string, user?: boolean) { screen.inputs.push([data, user]); }
    focus() { screen.focused++; }
    hasSelection() { return screen.selected; }
    onKey() { return { dispose() {} }; } onData() { return { dispose() {} }; } onResize(f: (size: { cols: number; rows: number }) => void) { screen.resized.push(f); return { dispose() {} }; }
    registerLinkProvider(provider: unknown) { screen.provider = provider; screen.providers++; return { dispose() { screen.providers--; } }; }
  },
}));
vi.mock('@xterm/addon-fit', () => ({ FitAddon: class {
  t: { cols: number; rows: number } | null = null;
  activate(t: { cols: number; rows: number }) { this.t = t; }
  // A pane that is laid out gives its size; a hidden one none (the fit fails and the terminal keeps 80×24)
  fit() {
    screen.fits++; screen.fitFonts.push(screen.options.fontSize);
    if (!this.t || !screen.fitted) return;
    const changed = this.t.cols !== screen.fitted.cols || this.t.rows !== screen.fitted.rows;
    Object.assign(this.t, screen.fitted);
    if (changed && screen.fitResizes) screen.resized.forEach(f => f({ ...screen.fitted! }));
  }
} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/xterm/css/xterm.css', () => ({}));
vi.mock('../utils/tauri', async importOriginal => ({ ...await importOriginal<object>(), openExternal: vi.fn(() => Promise.resolve()) }));
vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { attach: vi.fn(() => new Promise(() => {})), detach: vi.fn(), resize: vi.fn(() => Promise.resolve()), input: vi.fn(), saveImage: vi.fn() } }));

/** A line as cells: a wide character takes two, the second one empty. */
const cells = (text: string) => [...text].flatMap(c => c.charCodeAt(0) > 0x2e80 ? [c, ''] : [c]);
const linksAt = (y: number) => { let got: Link[] | undefined; (screen.provider as Provider).provideLinks(y, links => { got = links; }); return got; };
const frame = async () => { await act(async () => { await new Promise(resolve => requestAnimationFrame(() => resolve(null))); }); };

let root: Root; let host: HTMLDivElement;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  if (!('ResizeObserver' in globalThis)) Object.assign(globalThis, { ResizeObserver: class { observe() {} disconnect() {} } });
  keep.retain(new Set()); screen.fitted = null;
  screen.lines = []; screen.wrapped = new Set(); screen.provider = null; screen.focused = 0; screen.providers = 0; screen.decorations = []; screen.resized = []; screen.cellReads = 0; screen.alternate = false; screen.selected = false; screen.options = {}; screen.fitFonts = []; screen.fitResizes = false;
  vi.mocked(openExternal).mockClear();
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(() => { act(() => root.unmount()); host.remove(); });

it('disables output-driven scrollbar reveals on a fresh xterm', async () => {
  screen.setRevealOnScroll.mockClear();
  await act(async () => root.render(<TerminalPane id="scrollbar" active/>));
  expect(screen.setRevealOnScroll.mock.calls).toEqual([[false]]);
});

describe('web addresses in a terminal', () => {
  const click = (button = 0) => new MouseEvent('mouseup', { button });
  const opened = () => vi.mocked(openExternal).mock.calls.map(c => c[0]);
  const question = () => document.querySelector('[role="alertdialog"], [role="dialog"]');
  const press = (label: string) => act(async () => { [...document.querySelectorAll('button')].find(b => b.textContent === label)!.click(); });

  it('links an http(s) address at its columns, with no session named, and a click opens it in the browser', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false}/>));
    screen.lines = [cells('Local: http://localhost:1420/ ready'), cells('日本 (https://example.com/docs).'), cells('plain text')];
    const first = linksAt(1)!;
    expect(first.map(l => [l.text, l.range.start, l.range.end])).toEqual([['http://localhost:1420/', { x: 8, y: 1 }, { x: 29, y: 1 }]]);
    // Two wide characters before it; the bracket and the full stop are not the address
    expect(linksAt(2)!.map(l => [l.text, l.range.start.x, l.range.end.x])).toEqual([['https://example.com/docs', 7, 30]]);
    expect(linksAt(3)).toBeUndefined();
    first[0].activate(click(), first[0].text);
    expect(opened()).toEqual(['http://localhost:1420/']);
    expect(question()).toBeNull();
  });

  it('treats an address cut by the line wrap as one link over both rows', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false}/>));
    screen.lines = [cells('go to https://exam'), cells('ple.com/a now'), cells('next line')];
    screen.wrapped = new Set([1]);
    for (const y of [1, 2]) expect(linksAt(y)!.map(l => [l.text, l.range.start, l.range.end])).toEqual([['https://example.com/a', { x: 7, y: 1 }, { x: 9, y: 2 }]]);
    expect(linksAt(3)).toBeUndefined();
  });

  it('links an address and a session pointer on the same line, each to its own', async () => {
    const followed: string[] = [];
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={id => id === 'a27f56d8749b'} onSession={id => followed.push(id)}/>));
    screen.lines = [cells('mcr:a27f56d8749b opened https://example.com/pr/7')];
    const links = linksAt(1)!;
    expect(links.map(l => l.text)).toEqual(['mcr:a27f56d8749b', 'https://example.com/pr/7']);
    links[0].activate(click(), '');
    links[1].activate(click(), '');
    expect(followed).toEqual(['a27f56d8749b']);
    expect(opened()).toEqual(['https://example.com/pr/7']);
  });

  it('opens nothing at the end of a drag that selected text, nor for the right button', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false}/>));
    screen.lines = [cells('https://example.com/a')];
    const link = linksAt(1)![0];
    screen.selected = true;
    link.activate(click(), link.text);
    screen.selected = false;
    link.activate(click(2), link.text);
    expect(opened()).toEqual([]);
  });

  it('asks before it opens an address that names a user before the host, with Cancel as the default', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false}/>));
    screen.lines = [cells('https://github.com@evil.example/login')];
    await act(async () => linksAt(1)![0].activate(click(), ''));
    expect(opened()).toEqual([]);
    expect(question()!.textContent).toContain('evil.example');
    await press('Cancel');
    expect(question()).toBeNull();
    expect(opened()).toEqual([]);
    await act(async () => linksAt(1)![0].activate(click(), ''));
    await press('Open link');
    expect(opened()).toEqual(['https://github.com@evil.example/login']);
    expect(question()).toBeNull();
  });

  it('opens an OSC 8 hyperlink whose text is its address, and asks for one that shows other text', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false}/>));
    screen.lines = [cells('see https://example.com/a'), cells('the docs at https://example.com')];
    const osc = screen.options.linkHandler!;
    await act(async () => osc.activate(click(), 'https://example.com/a', { start: { x: 5, y: 1 }, end: { x: 25, y: 1 } }));
    expect(opened()).toEqual(['https://example.com/a']);
    // The text on screen names another address than the one the link holds
    await act(async () => osc.activate(click(), 'https://evil.example/', { start: { x: 13, y: 2 }, end: { x: 31, y: 2 } }));
    expect(opened()).toEqual(['https://example.com/a']);
    expect(question()!.textContent).toContain('https://evil.example/');
    await press('Open link');
    expect(opened()).toEqual(['https://example.com/a', 'https://evil.example/']);
  });

  it('says so in the pane when the browser could not be opened', async () => {
    vi.mocked(openExternal).mockRejectedValueOnce(new Error('Failed to open link'));
    await act(async () => root.render(<TerminalPane id="t1" active={false}/>));
    screen.lines = [cells('https://example.com/a')];
    await act(async () => linksAt(1)![0].activate(click(), ''));
    expect(host.querySelector('.hs-terminal-notice')!.textContent).toBe('Failed to open link');
  });
});

describe('session pointers in a terminal', () => {
  const live = (id: string) => id === 'a27f56d8749b';

  it('links mcr:<id> of a known session at its columns, and the click names that session', async () => {
    const followed: string[] = [];
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={live} onSession={id => followed.push(id)}/>));
    screen.lines = [cells('type this in mcr:a27f56d8749b now'), cells('日本 mcr:a27f56d8749b'), cells('plain text')];
    const first = linksAt(1)!;
    // Columns are 1-based and the end is the last cell of the link
    expect(first.map(l => [l.text, l.range.start, l.range.end])).toEqual([['mcr:a27f56d8749b', { x: 14, y: 1 }, { x: 29, y: 1 }]]);
    // Two wide characters before it: two columns more than characters
    expect(linksAt(2)!.map(l => [l.range.start.x, l.range.end.x])).toEqual([[6, 21]]);
    expect(linksAt(3)).toBeUndefined();
    expect(linksAt(9)).toBeUndefined();
    first[0].activate(new MouseEvent('click'), first[0].text);
    expect(followed).toEqual(['a27f56d8749b']);
  });

  it('links an unknown id as ended, which offers Past (MCR-403); a bare id never; nothing when the app names no sessions', async () => {
    const ended: string[] = [];
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={live} onEnded={id => ended.push(id)}/>));
    screen.lines = [cells('mcr:000000000000 and a27f56d8749b'), cells('mcr:a27f56d8749b')];
    const gone = linksAt(1)!;
    expect(gone.map(l => [l.text, l.range.start.x, l.range.end.x])).toEqual([['mcr:000000000000', 1, 16]]);
    // Under the mouse it says what it is
    gone[0].hover?.(new MouseEvent('mouseover'), gone[0].text);
    expect(host.querySelector('[title]')?.getAttribute('title')).toContain('Session 000000000000 has ended');
    gone[0].leave?.(new MouseEvent('mouseout'), gone[0].text);
    expect(host.querySelector('[title]')?.getAttribute('title') ?? '').toBe('');
    gone[0].activate(new MouseEvent('click'), '');
    expect(ended).toEqual(['000000000000']);
    // Known, but nobody listens: the click is harmless
    linksAt(2)![0].activate(new MouseEvent('click'), '');
    await act(async () => root.render(<TerminalPane id="t1" active={false}/>));
    expect(linksAt(2)).toBeUndefined();
  });

  // The underlines standing now: row, first column, columns
  const underlined = () => screen.decorations.filter(d => !d.disposed).map(d => [d.marker.line, d.x, d.width]);

  it('underlines a pointer of a known session all the time, not only under the mouse (MCR-106)', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={live}/>));
    screen.lines = [cells('type this in mcr:a27f56d8749b now'), cells('日本 mcr:a27f56d8749b'), cells('mcr:000000000000 and a27f56d8749b'), cells('plain text')];
    screen.render(0, 3);
    // The unknown id is marked too, as ended (MCR-403)
    expect(underlined()).toEqual([[0, 13, 16], [1, 5, 16], [2, 0, 16]]);
    expect(screen.decorations.map(d => d.element.classList.contains('hs-pointer-ended'))).toEqual([false, false, true]);
    // A line over its cells and nothing else: no colour of its own, no text, and the mouse goes through it (the style sheet)
    for (const d of screen.decorations) {
      expect(d.element.classList.contains('hs-pointer')).toBe(true);
      expect(d.element.textContent).toBe('');
      expect(Object.keys(d.options).sort()).toEqual(['layer', 'marker', 'width', 'x']);
    }
    // Drawn again: nothing is added twice
    screen.render(0, 3);
    expect(underlined()).toHaveLength(3);
  });

  it('takes the underline away when the line is rewritten, the session ends, or the screen switches', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={live}/>));
    screen.lines = [cells('mcr:a27f56d8749b'), cells('see mcr:a27f56d8749b')];
    screen.render(0, 1);
    expect(underlined()).toEqual([[0, 0, 16], [1, 4, 16]]);
    // The agent redrew the first row with other text
    screen.lines[0] = cells('something else');
    screen.render(0, 0);
    expect(underlined()).toEqual([[1, 4, 16]]);
    // The session is no longer one the app knows: looked at again without
    // waiting for a repaint, and marked as ended instead (MCR-403)
    const endedMarks = () => screen.decorations.filter(d => !d.disposed && d.element.classList.contains('hs-pointer-ended')).map(d => [d.marker.line, d.x, d.width]);
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={() => false}/>));
    expect(underlined()).toEqual([[1, 4, 16]]);
    expect(endedMarks()).toEqual([[1, 4, 16]]);
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={live}/>));
    expect(underlined()).toEqual([[1, 4, 16]]);
    expect(endedMarks()).toEqual([]);
    // The other screen buffer starts clean, and is looked at in its turn
    screen.lines = [cells('plain')];
    screen.switchBuffer();
    expect(underlined()).toEqual([]);
  });

  it('treats a pointer cut by the line wrap as one: one link over both rows, underlined on each', async () => {
    const followed: string[] = [];
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={live} onSession={id => followed.push(id)}/>));
    // A row of 20 columns full to its end, and the rest of the line on the next row
    screen.lines = [cells('see this: mcr:a27f56'), cells('d8749b and more'), cells('next line')];
    screen.wrapped = new Set([1]);
    for (const y of [1, 2]) {
      const links = linksAt(y)!;
      expect(links.map(l => [l.text, l.range.start, l.range.end])).toEqual([['mcr:a27f56d8749b', { x: 11, y: 1 }, { x: 6, y: 2 }]]);
    }
    expect(linksAt(3)).toBeUndefined();
    linksAt(2)![0].activate(new MouseEvent('click'), '');
    expect(followed).toEqual(['a27f56d8749b']);
    screen.render(1, 1);
    expect(underlined()).toEqual([[0, 10, 10], [1, 0, 6]]);
  });

  it('reads no line cell by cell that holds no pointer, also across a wrap', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={live}/>));
    screen.lines = [cells('plain output with nothing in it'), cells('more plain text, a hex a27f56d8749b'), cells('see: mc'), cells('r:a27f56d8749b')];
    screen.wrapped = new Set([3]);
    screen.render(0, 1);
    expect(linksAt(1)).toBeUndefined();
    expect(screen.cellReads).toBe(0);
    // A pointer cut by the wrap: "mcr:" is only in the joined text, and that line is read
    screen.render(2, 3);
    expect(screen.cellReads).toBeGreaterThan(0);
    expect(underlined()).toEqual([[2, 5, 2], [3, 0, 14]]);
  });

  it('makes no marks on the other screen buffer, where xterm shows none, and still links there', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={live}/>));
    screen.alternate = true;
    screen.lines = [cells('full screen: mcr:a27f56d8749b')];
    screen.render(0, 0);
    expect(underlined()).toEqual([]);
    expect(linksAt(1)!.map(l => l.text)).toEqual(['mcr:a27f56d8749b']);
  });

  it('drops every mark after a resize and marks the rows in view again', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} isSession={live}/>));
    screen.lines = [cells('see mcr:a27f56d8749b')];
    screen.render(0, 0);
    const before = screen.decorations.filter(d => !d.disposed);
    expect(before).toHaveLength(1);
    // The new width moved the pointer to another column
    screen.lines = [cells('  see mcr:a27f56d8749b')];
    screen.resized.forEach(f => f({ cols: 80, rows: 24 }));
    expect(before[0].disposed).toBe(true);
    expect(underlined()).toEqual([[0, 6, 16]]);
  });

  it('takes the keyboard when asked to, once per request, and gives its provider back', async () => {
    let served = 0;
    const pane = (focusAt?: number) => <TerminalPane id="t1" active={false} isSession={live} focusAt={focusAt} onFocused={() => { served++; }}/>;
    await act(async () => root.render(pane())); await frame();
    expect([screen.focused, served]).toEqual([0, 0]);
    await act(async () => root.render(pane(5))); await frame();
    expect([screen.focused, served]).toEqual([1, 1]);
    await act(async () => root.render(pane(5))); await frame();
    expect([screen.focused, served]).toEqual([1, 1]);
    await act(async () => root.render(pane(6))); await frame();
    expect([screen.focused, served]).toEqual([2, 2]);
    // The request taken back, as the app does once it is served: nothing more
    await act(async () => root.render(pane())); await frame();
    expect([screen.focused, served]).toEqual([2, 2]);
    expect(screen.providers).toBe(1);
    await act(async () => root.render(<div/>));
    expect(screen.providers).toBe(0);
  });
});

describe('need pointers in a terminal (MCR-219)', () => {
  // Open: the Supervisor's mcr205-design and pr18-q2, and t1's own fix-2 and merge
  const openNeeds = new Set(['supervisor/mcr205-design', 'supervisor/pr18-q2', 't1/fix-2', 't1/merge']);
  const open = (part: string, id: string) => openNeeds.has(`${part}/${id}`);
  const underlined = () => screen.decorations.filter(d => !d.disposed).map(d => [d.marker.line, d.x, d.width]);

  it('links need:<part>/<id> and this session\'s own bare ids, and the click names the need', async () => {
    const opened: string[] = [];
    const needs = { open, own: 't1' };
    await act(async () => root.render(<TerminalPane id="t1" active={false} needs={needs} onNeed={(part, id) => opened.push(`${part}/${id}`)}/>));
    screen.lines = [cells('- need:supervisor/mcr205-design: accept it'), cells('- fix-2'), cells('- merge, mcr205-design'), cells('- need:supervisor/closed-1')];
    expect(linksAt(1)!.map(l => [l.text, l.range.start.x, l.range.end.x])).toEqual([['need:supervisor/mcr205-design', 3, 31]]);
    // Its own bare id; a bare id of another part, and an id that is a plain word, stay text
    expect(linksAt(2)!.map(l => l.text)).toEqual(['fix-2']);
    expect(linksAt(3)).toBeUndefined();
    // A need that is not open is no link
    expect(linksAt(4)).toBeUndefined();
    linksAt(1)![0].activate(new MouseEvent('click'), '');
    linksAt(2)![0].activate(new MouseEvent('click'), '');
    expect(opened).toEqual(['supervisor/mcr205-design', 't1/fix-2']);
    screen.render(0, 3);
    expect(underlined()).toEqual([[0, 2, 29], [1, 2, 5]]);
  });

  it('keeps a need pointer cut by the wrap one link, underlined on both rows', async () => {
    const opened: string[] = [];
    await act(async () => root.render(<TerminalPane id="t1" active={false} needs={{ open }} onNeed={(part, id) => opened.push(`${part}/${id}`)}/>));
    screen.lines = [cells('see need:supervi'), cells('sor/pr18-q2 now')];
    screen.wrapped = new Set([1]);
    for (const y of [1, 2]) expect(linksAt(y)!.map(l => [l.text, l.range.start, l.range.end])).toEqual([['need:supervisor/pr18-q2', { x: 5, y: 1 }, { x: 11, y: 2 }]]);
    linksAt(2)![0].activate(new MouseEvent('click'), '');
    expect(opened).toEqual(['supervisor/pr18-q2']);
    screen.render(0, 1);
    expect(underlined()).toEqual([[0, 4, 12], [1, 0, 11]]);
  });

  it('drops the link and its underline when the need closes or no needs are known', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} needs={{ open, own: 't1' }}/>));
    screen.lines = [cells('fix-2 and need:supervisor/pr18-q2')];
    screen.render(0, 0);
    expect(underlined()).toHaveLength(2);
    await act(async () => root.render(<TerminalPane id="t1" active={false} needs={{ open: (part, id) => part === 'supervisor' && id === 'pr18-q2', own: 't1' }}/>));
    expect(underlined()).toEqual([[0, 10, 23]]);
    await act(async () => root.render(<TerminalPane id="t1" active={false}/>));
    expect(underlined()).toEqual([]);
    expect(linksAt(1)).toBeUndefined();
  });
});

describe('a terminal is the view of one shown session (MCR-139)', () => {
  type On = { start: (from: number | null) => void; data: (bytes: Uint8Array) => void };
  const bytes = (text: string) => new TextEncoder().encode(text);
  let views: { id: string; since: number | null; on: On }[] = [];
  let handle = 0;
  const runner = () => {
    views = []; handle = 0;
    vi.mocked(harnessApi.attach).mockImplementation((id, since, on) => { views.push({ id, since, on }); return Promise.resolve(++handle); });
    vi.mocked(harnessApi.detach).mockClear(); vi.mocked(harnessApi.resize).mockClear();
  };
  const sizes = () => vi.mocked(harnessApi.resize).mock.calls.map(([id, cols, rows]) => `${id} ${cols}x${rows}`);
  const show = async () => { await act(async () => root.render(<TerminalPane id="t1" active/>)); await frame(); };
  const hide = async () => { await act(async () => root.render(<div/>)); };
  afterEach(() => { vi.mocked(harnessApi.attach).mockImplementation(() => new Promise(() => {})); });

  it('shows that the session ended when the output stream finishes', async () => {
    runner();
    await show();
    await act(async () => views[0].on.data(new Uint8Array(0)));
    expect(host.querySelector('.hs-terminal-notice')?.textContent).toBe('The session ended.');
  });

  it('keeps every line it showed: hidden, it detaches; shown again, it takes only the bytes it missed, on the same terminal', async () => {
    runner(); screen.fitted = { cols: 132, rows: 40 };
    const before = screen.made;
    await show();
    // A new terminal: the runner's scrollback from where it starts, then live output
    expect(views.map(v => [v.id, v.since])).toEqual([['t1', null]]);
    act(() => { views[0].on.start(0); views[0].on.data(bytes('scrollback\r\n')); views[0].on.data(bytes('live 1\r\n')); });
    await hide();
    expect(vi.mocked(harnessApi.detach).mock.calls).toEqual([[1]]);
    expect(host.querySelector('.hs-terminal')).toBeNull();
    // Shown again: the same terminal, asking from the offset it reached (20 bytes)
    await show();
    expect(screen.made).toBe(before + 1);
    expect(views[1].since).toBe(20);
    act(() => { views[1].on.start(20); views[1].on.data(bytes('missed\r\n')); });
    // Nothing written twice, nothing started over
    expect(screen.written[before]).toEqual(['scrollback\r\n', 'live 1\r\n', 'missed\r\n']);
    expect(screen.resets[before]).toBe(0);
    // The agent is told the pane's size when it is shown, and only that size: never 80×24 from a hidden pane
    expect(sizes().length).toBeGreaterThanOrEqual(2);
    expect(new Set(sizes())).toEqual(new Set(['t1 132x40']));
    const told = sizes().length;
    await hide();
    expect(sizes().length).toBe(told);
  });

  it('drops frames of a view that arrive after it was let go: no byte twice, no reset of a kept terminal (review 17084)', async () => {
    runner(); screen.fitted = { cols: 120, rows: 30 };
    const before = screen.made;
    await show();
    act(() => { views[0].on.start(0); views[0].on.data(bytes('seen\r\n')); });
    await hide();
    // The old view's frames were on their way: they reach the kept terminal after the hide
    act(() => { views[0].on.data(bytes('late\r\n')); views[0].on.start(0); });
    expect(screen.written[before]).toEqual(['seen\r\n']);
    expect(screen.resets[before]).toBe(0);
    // Shown again: asked from where it really was, and the runner sends what it missed, once
    await show();
    expect(views[1].since).toBe(6);
    act(() => { views[1].on.start(6); views[1].on.data(bytes('late\r\n')); });
    // More late frames of the first view, now that the second one runs: dropped too
    act(() => { views[0].on.data(bytes('late\r\n')); views[0].on.start(0); views[0].on.data(new Uint8Array(0)); });
    expect(screen.written[before]).toEqual(['seen\r\n', 'late\r\n']);
    expect(screen.resets[before]).toBe(0);
    expect(host.querySelector('.hs-terminal-notice')).toBeNull();
  });

  it('starts over in a new terminal when the runner cannot go on from the offset, or does not say where it starts (review 17088)', async () => {
    runner(); screen.fitted = { cols: 100, rows: 30 };
    const before = screen.made;
    await show();
    act(() => { views[0].on.start(0); views[0].on.data(bytes('old\r\n')); });
    await hide(); await show();
    // The runner holds 4 MiB and no longer has offset 5: the kept terminal is let go, never reset and reused
    await act(async () => { views[1].on.start(7000); views[1].on.data(bytes('held\r\n')); }); await frame();
    expect(screen.resets[before]).toBe(0);
    expect(screen.written[before]).toEqual(['old\r\n']);
    // A new terminal consumes the existing view's replay and live data.
    expect(screen.made).toBe(before + 2);
    expect(views).toHaveLength(2);
    act(() => views[1].on.data(bytes('live\r\n')));
    expect(screen.written[before + 1]).toEqual(['held\r\n', 'live\r\n']);
    await hide(); await show();
    expect(views[2].since).toBe(7012);
    // A runner before MCR-139 does not say: a new terminal again, and next time ask for everything
    await act(async () => { views[2].on.start(null); views[2].on.data(bytes('all\r\n')); }); await frame();
    expect(screen.made).toBe(before + 3);
    expect(views).toHaveLength(3);
    expect(screen.written[before + 2]).toEqual(['all\r\n']);
    await hide(); await show();
    expect(views[3].since).toBeNull();
  });

  it('keeps no more than MAX_KEPT hidden terminals; one pushed out comes back with the runner replay (review 17086)', async () => {
    runner(); screen.fitted = { cols: 80, rows: 24 };
    const before = screen.made;
    for (const id of ['a', 'b', 'c', 'd', 'e']) {
      await act(async () => root.render(<TerminalPane id={id} active/>)); await frame();
      await act(async () => root.render(<div/>));
    }
    expect(keep.ids).toEqual(['b', 'c', 'd', 'e']);
    // 'a' was dropped: showing it makes a new terminal that asks for everything
    await act(async () => root.render(<TerminalPane id="a" active/>)); await frame();
    expect(screen.made).toBe(before + 6);
    expect(views[views.length - 1].since).toBeNull();
  });
});

describe('Shift+Enter in an agent chat', () => {
  const key = (type: string, init: KeyboardEventInit) => new KeyboardEvent(type, { key: 'Enter', ...init });
  const show = async (newLine: boolean) => {
    screen.keyHandler = null; screen.inputs = [];
    await act(async () => root.render(<TerminalPane id="t1" active newLineOnShiftEnter={newLine}/>)); await frame();
    return screen.keyHandler!;
  };

  it('types a new line (LF) instead of sending, once per press', async () => {
    const handle = await show(true);
    expect(handle(key('keydown', { shiftKey: true }))).toBe(false);
    expect(handle(key('keypress', { shiftKey: true }))).toBe(false);
    expect(handle(key('keyup', { shiftKey: true }))).toBe(false);
    expect(screen.inputs).toEqual([['\n', true]]);
  });

  it('leaves Enter, and Shift+Enter with another modifier, to the terminal', async () => {
    const handle = await show(true);
    expect(handle(key('keydown', {}))).toBe(true);
    expect(handle(key('keydown', { shiftKey: true, altKey: true }))).toBe(true);
    expect(handle(key('keydown', { shiftKey: true, ctrlKey: true }))).toBe(true);
    expect(handle(key('keydown', { shiftKey: true, metaKey: true }))).toBe(true);
    expect(screen.inputs).toEqual([]);
  });

  it('is Enter in a terminal that is not an agent chat', async () => {
    const handle = await show(false);
    expect(handle(key('keydown', { shiftKey: true }))).toBe(true);
    expect(screen.inputs).toEqual([]);
  });
});

describe('references in a terminal (MCR-455)', () => {
  const click = (button = 0) => new MouseEvent('mouseup', { button });
  const opened = () => vi.mocked(openExternal).mock.calls.map(c => c[0]);
  const references = referenceMatcher({ jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR'] }], repo: { kind: 'github', url: 'https://github.com/lambda-house/agent-mcr' } });
  const shown = (y: number) => linksAt(y)?.map(l => [l.text, l.range.start.x, l.range.end.x]);

  it('links a ticket key, a request number and a commit hash at their columns, and a click opens the address of the setting', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} references={references}/>));
    screen.lines = [cells('日本 MCR-417 (#88) at be6884b.'), cells('UTF-8 mcr-407-ladder 30f51279a31a plain')];
    // Two wide characters before them; the brackets and the full stop are no part of a reference
    expect(shown(1)).toEqual([['MCR-417', 6, 12], ['#88', 15, 17], ['be6884b', 23, 29]]);
    expect(linksAt(2)).toBeUndefined();
    const links = linksAt(1)!;
    // Under the mouse it says where it goes
    links[0].hover?.(new MouseEvent('mouseover'), links[0].text);
    expect(host.querySelector('[title]')?.getAttribute('title')).toBe('Open https://teob.atlassian.net/browse/MCR-417');
    links[0].leave?.(new MouseEvent('mouseout'), links[0].text);
    expect(host.querySelector('[title]')?.getAttribute('title') ?? '').toBe('');
    for (const l of links) l.activate(click(), l.text);
    expect(opened()).toEqual(['https://teob.atlassian.net/browse/MCR-417', 'https://github.com/lambda-house/agent-mcr/issues/88', 'https://github.com/lambda-house/agent-mcr/commit/be6884b']);
    // The address is the setting's: nothing is asked
    expect(document.querySelector('[role="alertdialog"], [role="dialog"]')).toBeNull();
  });

  it('treats a reference cut by the line wrap as one link over both rows', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} references={references}/>));
    screen.lines = [cells('merged in MCR-4'), cells('17 today'), cells('next line')];
    screen.wrapped = new Set([1]);
    for (const y of [1, 2]) expect(linksAt(y)!.map(l => [l.text, l.range.start, l.range.end])).toEqual([['MCR-417', { x: 11, y: 1 }, { x: 2, y: 2 }]]);
    expect(linksAt(3)).toBeUndefined();
  });

  it('leaves a reference inside an address or a session pointer to that link, and links the others on the line', async () => {
    const followed: string[] = [];
    await act(async () => root.render(<TerminalPane id="t1" active={false} references={references} isSession={id => id === 'a27f56d8749b'} onSession={id => followed.push(id)}/>));
    screen.lines = [cells('mcr:a27f56d8749b https://example.com/a,MCR-417 and MCR-5')];
    const links = linksAt(1)!;
    expect(links.map(l => l.text)).toEqual(['mcr:a27f56d8749b', 'https://example.com/a,MCR-417', 'MCR-5']);
    for (const l of links) l.activate(click(), l.text);
    expect(followed).toEqual(['a27f56d8749b']);
    expect(opened()).toEqual(['https://example.com/a,MCR-417', 'https://teob.atlassian.net/browse/MCR-5']);
  });

  it('opens nothing at the end of a drag that selected text, nor for the right button', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} references={references}/>));
    screen.lines = [cells('MCR-417')];
    const link = linksAt(1)![0];
    screen.selected = true;
    link.activate(click(), link.text);
    screen.selected = false;
    link.activate(click(2), link.text);
    expect(opened()).toEqual([]);
  });

  it('links nothing without the setting, and follows the setting of the moment on the same terminal', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false}/>));
    screen.lines = [cells('MCR-417 #88 OPS-1')];
    expect(linksAt(1)).toBeUndefined();
    await act(async () => root.render(<TerminalPane id="t1" active={false} references={references}/>));
    expect(shown(1)).toEqual([['MCR-417', 1, 7], ['#88', 9, 11]]);
    const other = referenceMatcher({ jira: [{ site: 'https://jira.example.com', projects: ['OPS'] }], repo: null });
    await act(async () => root.render(<TerminalPane id="t1" active={false} references={other}/>));
    expect(shown(1)).toEqual([['OPS-1', 13, 17]]);
    await act(async () => root.render(<TerminalPane id="t1" active={false} references={null}/>));
    expect(linksAt(1)).toBeUndefined();
  });

  it('never underlines a reference all the time: only pointers are marked (MCR-106)', async () => {
    await act(async () => root.render(<TerminalPane id="t1" active={false} references={references}/>));
    screen.lines = [cells('MCR-417 #88 be6884b')];
    act(() => screen.render(0, 0));
    expect(screen.decorations.filter(d => !d.disposed)).toEqual([]);
  });
});

describe('the terminal font (Settings → Terminal)', () => {
  beforeEach(() => { useTerminalFont.getState().reset(); });
  afterEach(() => { vi.useRealTimers(); useTerminalFont.getState().reset(); });

  it('makes a terminal in the font of the setting', async () => {
    useTerminalFont.getState().setFont({ family: 'Fira Code', size: 16 });
    const made = screen.made;
    await act(async () => root.render(<TerminalPane id="font-new" active/>));
    expect(screen.created[made]).toMatchObject({ fontFamily: `"Fira Code", ${TERMINAL_FONT_FALLBACK}`, fontSize: 16 });
  });

  it('gives a shown terminal each change at once, and fits it once when the setting has settled', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    await act(async () => root.render(<TerminalPane id="font-live" active={false}/>));
    const fits = screen.fits;
    act(() => {
      useTerminalFont.getState().setFont({ size: 14 });
      useTerminalFont.getState().setFont({ size: 15 });
      useTerminalFont.getState().setFont({ family: 'Hack' });
    });
    expect(screen.options).toMatchObject({ fontFamily: `"Hack", ${TERMINAL_FONT_FALLBACK}`, fontSize: 15 });
    act(() => { vi.advanceTimersByTime(RESIZE_SETTLE_MS - 1); });
    expect(screen.fits).toBe(fits);
    act(() => { vi.advanceTimersByTime(1); });
    expect(screen.fits).toBe(fits + 1);
    // The same setting again changes nothing and fits nothing
    act(() => { useTerminalFont.getState().setFont({ size: 15 }); vi.advanceTimersByTime(RESIZE_SETTLE_MS); });
    expect(screen.fits).toBe(fits + 1);
  });

  it('gives a kept terminal the font set while it was hidden, before it is fitted', async () => {
    const made = screen.made;
    await act(async () => root.render(<TerminalPane id="font-kept" active/>));
    await act(async () => root.render(<div/>));
    useTerminalFont.getState().setFont({ family: 'Fira Code', size: 20 });
    expect(screen.options.fontSize).toBeUndefined();
    const fitted = screen.fitFonts.length;
    await act(async () => root.render(<TerminalPane id="font-kept" active/>));
    expect(screen.made).toBe(made + 1);
    expect(screen.options).toMatchObject({ fontFamily: `"Fira Code", ${TERMINAL_FONT_FALLBACK}`, fontSize: 20 });
    // The fit that comes with the mount already measures in the new font
    expect(screen.fitFonts[fitted]).toBe(20);
  });

  it('tells the agent the size the new font gives, once the setting has settled', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    await act(async () => root.render(<TerminalPane id="font-size" active={false}/>));
    vi.mocked(harnessApi.resize).mockClear();
    screen.fitResizes = true; screen.fitted = { cols: 100, rows: 30 };
    act(() => { useTerminalFont.getState().setFont({ size: 11 }); });
    expect(vi.mocked(harnessApi.resize)).not.toHaveBeenCalled();
    act(() => { vi.advanceTimersByTime(RESIZE_SETTLE_MS); });
    expect(vi.mocked(harnessApi.resize).mock.calls).toEqual([['font-size', 100, 30]]);
  });

  it('stops following the setting when it unmounts', async () => {
    const subscribe = useTerminalFont.subscribe;
    const unsubscribed = vi.fn();
    const spy = vi.spyOn(useTerminalFont, 'subscribe').mockImplementation(listener => { const off = subscribe(listener); return () => { unsubscribed(); off(); }; });
    try {
      await act(async () => root.render(<TerminalPane id="font-gone" active={false}/>));
      expect(unsubscribed).not.toHaveBeenCalled();
      await act(async () => root.render(<div/>));
      expect(unsubscribed).toHaveBeenCalledTimes(1);
    } finally { spy.mockRestore(); }
  });

  describe('a web font the app bundles (JetBrains Mono)', () => {
    let loaded: () => void = () => {};
    let writes: unknown[] = [];
    beforeEach(() => {
      const face = { family: 'JetBrains Mono', status: 'unloaded' };
      Object.defineProperty(document, 'fonts', { configurable: true, value: {
        forEach: (f: (face: { family: string; status: string }) => void) => f(face),
        check: () => true,
        // Only the regular face is asked to load here; the bold one never comes
        load: (font: string) => new Promise(resolve => { if (!font.startsWith('bold')) loaded = () => { face.status = 'loaded'; resolve([face]); }; }),
      } });
      // Every family set on the terminal, in order
      writes = [];
      screen.options = new Proxy({}, { set(o: Record<string, unknown>, key: string, value: unknown) { if (key === 'fontFamily') writes.push(value); o[key] = value; return true; } });
      useTerminalFont.getState().setFont({ family: 'JetBrains Mono' });
      vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    });
    afterEach(() => { Reflect.deleteProperty(document, 'fonts'); });
    const list = `"JetBrains Mono", ${TERMINAL_FONT_FALLBACK}`;

    it('measures a shown terminal again when the font has loaded, and fits it', async () => {
      await act(async () => root.render(<TerminalPane id="font-web" active={false}/>));
      const fits = screen.fits;
      expect(writes).toEqual([]);
      await act(async () => { loaded(); });
      expect(writes).toEqual([TERMINAL_FONT_FALLBACK, list]);
      act(() => { vi.advanceTimersByTime(RESIZE_SETTLE_MS); });
      expect(screen.fits).toBe(fits + 1);
    });

    it('measures a terminal kept while the font loaded when it is shown again', async () => {
      await act(async () => root.render(<TerminalPane id="font-web-kept" active={false}/>));
      await act(async () => root.render(<div/>));
      await act(async () => { loaded(); });
      expect(writes).toEqual([]);
      await act(async () => root.render(<TerminalPane id="font-web-kept" active={false}/>));
      expect(writes).toEqual([TERMINAL_FONT_FALLBACK, list]);
    });

    it('measures a kept terminal on its next mount though the setting moved away and back while the font loaded', async () => {
      await act(async () => root.render(<TerminalPane id="font-web-back" active={false}/>));
      await act(async () => root.render(<div/>));
      useTerminalFont.getState().setFont({ family: 'Menlo' });
      await act(async () => { loaded(); });
      useTerminalFont.getState().setFont({ family: 'JetBrains Mono' });
      await act(async () => root.render(<TerminalPane id="font-web-back" active={false}/>));
      expect(writes).toEqual([TERMINAL_FONT_FALLBACK, list]);
    });

    it('does nothing when the font loads after the setting moved on', async () => {
      await act(async () => root.render(<TerminalPane id="font-web-moved" active={false}/>));
      act(() => { useTerminalFont.getState().setFont({ family: 'Menlo' }); });
      writes = [];
      await act(async () => { loaded(); });
      expect(writes).toEqual([]);
    });
  });
});
