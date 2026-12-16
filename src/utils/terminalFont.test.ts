// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_TERMINAL_FONT, TERMINAL_FONT_FALLBACK, cleanFamily, cleanSize, fontAvailable, fontMonospaced, normalizeTerminalFont, offeredFamilies, terminalFontFamily, useTerminalFont, webMonospaceFamilies, whenFontLoads } from './terminalFont';

describe('the terminal font setting', () => {
  beforeEach(() => { useTerminalFont.getState().reset(); });

  it('keeps a family one CSS name: no quote, comma, backslash or brace that would end it or add another', () => {
    expect(cleanFamily('JetBrains Mono')).toBe('JetBrains Mono');
    expect(cleanFamily('  Hack   Nerd Font Mono ')).toBe('Hack Nerd Font Mono');
    expect(cleanFamily('Evil", serif; } body { color: red')).toBe('Evil serif body color red');
    expect(cleanFamily('a\\b,c\'d')).toBe('abcd');
    expect(cleanFamily('Font+One_2.0-x')).toBe('Font+One_2.0-x');
    expect(cleanFamily('Fira\u00a0Code')).toBe('Fira Code');
    expect(cleanFamily('Fira\tCode\n')).toBe('Fira Code');
    expect(cleanFamily('Fira "Code"')).toBe('Fira Code');
    expect(cleanFamily('x'.repeat(80))).toHaveLength(64);
    expect(cleanFamily(42)).toBe('');
    expect(cleanFamily(undefined)).toBe('');
  });

  it('takes a whole size inside 8 to 32, and the default for anything that is not a number', () => {
    expect(cleanSize(14)).toBe(14);
    expect(cleanSize(14.6)).toBe(15);
    expect(cleanSize('16')).toBe(16);
    expect(cleanSize(2)).toBe(8);
    expect(cleanSize(100)).toBe(32);
    expect(cleanSize('')).toBe(DEFAULT_TERMINAL_FONT.size);
    expect(cleanSize('big')).toBe(DEFAULT_TERMINAL_FONT.size);
    expect(cleanSize(Number.NaN)).toBe(DEFAULT_TERMINAL_FONT.size);
    expect(cleanSize(null)).toBe(DEFAULT_TERMINAL_FONT.size);
  });

  it('reads a stored setting of any shape as a valid one', () => {
    expect(normalizeTerminalFont(undefined)).toEqual(DEFAULT_TERMINAL_FONT);
    expect(normalizeTerminalFont({ family: 'Fira Code', size: 15 })).toEqual({ family: 'Fira Code', size: 15 });
    expect(normalizeTerminalFont({ family: ['x'], size: '40' })).toEqual({ family: '', size: 32 });
  });

  it('gives a terminal the chosen family first, quoted, then the fallback it always had', () => {
    expect(terminalFontFamily('')).toBe(TERMINAL_FONT_FALLBACK);
    expect(terminalFontFamily('Fira Code')).toBe(`"Fira Code", ${TERMINAL_FONT_FALLBACK}`);
    expect(terminalFontFamily('"; color: red')).toBe(`"color red", ${TERMINAL_FONT_FALLBACK}`);
  });

  it('cleans what is set, keeps the other part, resets to the default, and stores only the family and size', () => {
    useTerminalFont.getState().setFont({ family: ' Fira  Code ' });
    useTerminalFont.getState().setFont({ size: 99 });
    expect(useTerminalFont.getState()).toMatchObject({ family: 'Fira Code', size: 32 });
    expect(JSON.parse(localStorage.getItem('agent-mcr-terminal-font') ?? '{}').state).toEqual({ family: 'Fira Code', size: 32 });
    useTerminalFont.getState().reset();
    expect(useTerminalFont.getState()).toMatchObject(DEFAULT_TERMINAL_FONT);
  });
});

describe('whether a font can be drawn', () => {
  afterEach(() => { vi.restoreAllMocks(); });

  /** Text is as wide as its first family this window has; generic families differ from each other. */
  const layout = (installed: string[]) => {
    const widths: Record<string, number> = { monospace: 600, serif: 520, 'sans-serif': 540 };
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      const first = this.style.fontFamily.split(',').map(f => f.trim().replace(/^"|"$/g, '')).find(f => installed.includes(f) || f in widths) ?? 'serif';
      return { width: installed.includes(first) ? 610 : widths[first] } as DOMRect;
    });
  };

  it('says yes for a family the page draws in and no for one that falls back, and leaves no probe behind', () => {
    layout(['Fira Code']);
    expect(fontAvailable('Fira Code')).toBe(true);
    expect(fontAvailable('Nope Mono')).toBe(false);
    expect(document.body.querySelector('[aria-hidden="true"]')).toBeNull();
  });

  it('cannot tell without layout, and the default list is always there', () => {
    expect(fontAvailable('Fira Code')).toBeNull();
    expect(fontAvailable('')).toBe(true);
  });

});

describe('whether a terminal draws a family monospaced', () => {
  afterEach(() => { vi.restoreAllMocks(); });

  it('says no for an installed proportional family, yes for a monospaced or missing one, and cannot tell without layout', () => {
    expect(fontMonospaced('Arial')).toBeNull();
    // Arial draws i narrower than W, Fira Code every letter alike; a missing family falls back to the default list
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      const first = this.style.fontFamily.split(',')[0].trim().replace(/^"|"$/g, '');
      const each = first === 'Arial' ? (c: string) => (c === 'i' ? 3 : 9) : first === 'Fira Code' ? () => 7 : () => 6;
      return { width: [...this.textContent ?? ''].reduce((sum, c) => sum + each(c), 0) } as DOMRect;
    });
    expect(fontMonospaced('Arial')).toBe(false);
    expect(fontMonospaced('Fira Code')).toBe(true);
    expect(fontMonospaced('Nope Sans')).toBe(true);
    expect(fontMonospaced('')).toBe(true);
    expect(document.body.querySelector('[aria-hidden="true"]')).toBeNull();
  });
});

describe('the names Settings offers', () => {
  it('keeps each name once whatever its case, sorted, and none that would not survive as typed', () => {
    expect(offeredFamilies(['Menlo', 'fira code', 'Fira Code', 'Andale Mono', 'Bad, Font', '"Quoted"', '', 'Hack Nerd Font Mono', 'menlo']))
      .toEqual(['Andale Mono', 'fira code', 'Hack Nerd Font Mono', 'Menlo']);
  });
});

describe("the page's monospaced web fonts", () => {
  afterEach(() => { Reflect.deleteProperty(document, 'fonts'); vi.restoreAllMocks(); });

  it('offers a web font whose narrow and wide letters are as wide, once it has loaded, and no other', async () => {
    const loaded = new Set<string>();
    const families = ['"JetBrains Mono"', 'JetBrains Mono', 'Inter', 'Broken'];
    Object.defineProperty(document, 'fonts', { configurable: true, value: {
      forEach: (f: (face: { family: string }) => void) => families.forEach(family => f({ family })),
      load: (font: string) => font.includes('Broken') ? Promise.reject(new Error('no')) : (loaded.add(font), Promise.resolve([])),
    } });
    // JetBrains Mono draws every letter 6 wide; Inter draws i narrower than W
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      const text = this.textContent ?? '';
      const each = this.style.fontFamily.includes('JetBrains Mono') ? 6 : text.startsWith('i') ? 3 : 9;
      return { width: text.length * each } as DOMRect;
    });
    expect(await webMonospaceFamilies()).toEqual(['JetBrains Mono']);
    expect([...loaded]).toEqual(['16px "JetBrains Mono"', '16px "Inter"']);
  });

  it('offers none without web fonts or without layout', async () => {
    expect(await webMonospaceFamilies()).toEqual([]);
    Object.defineProperty(document, 'fonts', { configurable: true, value: { forEach: (f: (face: { family: string }) => void) => f({ family: 'JetBrains Mono' }), load: () => Promise.resolve([]) } });
    expect(await webMonospaceFamilies()).toEqual([]);
  });
});

describe('a web font of the page', () => {
  // Two faces of the family; a load of the regular one resolves with the faces it loaded
  type Face = { family: string; weight: string; status: string };
  let faces: Face[] = [];
  const resolvers = new Map<string, (faces: Face[]) => void>();
  const resolve = (font: string, loaded: Face[]) => resolvers.get(font)!(loaded);
  const load = vi.fn((font: string) => new Promise<Face[]>(r => { resolvers.set(font, r); }));
  beforeEach(() => {
    faces = [{ family: '"JetBrains Mono"', weight: '400', status: 'unloaded' }, { family: '"JetBrains Mono"', weight: '600', status: 'unloaded' }];
    load.mockClear(); resolvers.clear();
    // check() says true before a load, as WebKit does: it must not be what decides
    Object.defineProperty(document, 'fonts', { configurable: true, value: { forEach: (f: (face: Face) => void) => faces.forEach(f), check: () => true, load } });
  });
  afterEach(() => { Reflect.deleteProperty(document, 'fonts'); });

  it('counts as available before it has loaded, in any case of letters, as CSS matches it', () => {
    expect(fontAvailable('JetBrains Mono')).toBe(true);
    expect(fontAvailable('jetbrains mono')).toBe(true);
  });

  it('calls back once a face that was not loaded has loaded', async () => {
    const then = vi.fn();
    whenFontLoads('jetbrains mono', 14, then);
    expect(load.mock.calls.map(([font]) => font)).toEqual(['14px "jetbrains mono"', 'bold 14px "jetbrains mono"']);
    faces[0].status = 'loaded';
    resolve('14px "jetbrains mono"', [faces[0]]);
    await Promise.resolve();
    expect(then).toHaveBeenCalledTimes(1);
    // The bold face, which xterm's bold text uses, loads later: measured again
    faces[1].status = 'loaded';
    resolve('bold 14px "jetbrains mono"', [faces[1]]);
    await Promise.resolve();
    expect(then).toHaveBeenCalledTimes(2);
  });

  it('calls nothing when the face asked for was loaded already, though another face is not', async () => {
    faces[0].status = 'loaded';
    const then = vi.fn();
    whenFontLoads('JetBrains Mono', 14, then);
    resolve('14px "JetBrains Mono"', [faces[0]]);
    await Promise.resolve();
    expect(then).not.toHaveBeenCalled();
  });

  it('asks nothing for a family whose faces have all loaded, or that is no web font', () => {
    faces.forEach(face => { face.status = 'loaded'; });
    const then = vi.fn();
    whenFontLoads('JetBrains Mono', 14, then);
    whenFontLoads('Fira Code', 14, then);
    whenFontLoads('', 14, then);
    expect(load).not.toHaveBeenCalled();
  });
});
