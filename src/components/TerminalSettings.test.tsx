// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import TerminalSettings, { oneKeyApart } from './TerminalSettings';
import { DEFAULT_TERMINAL_FONT, useTerminalFont } from '../utils/terminalFont';
import { installedMonospaceFonts } from '../utils/tauri';

// What the system's font folders have, as the app's command would answer
vi.mock('../utils/tauri', async importOriginal => ({ ...await importOriginal<object>(), installedMonospaceFonts: vi.fn() }));
const INSTALLED = ['Monaco', 'Hack Nerd Font Mono', 'Menlo', 'Hack', 'Fira Code', 'Bad, Font'];

let root: Root; let host: HTMLDivElement;
const field = (label: string) => host.querySelector(`[aria-label="${label}"]`) as HTMLInputElement;
const type = async (el: HTMLInputElement, value: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
};
const enter = async (el: HTMLInputElement) => { await act(async () => { el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); }); };
const leave = async (el: HTMLInputElement) => { await act(async () => { el.dispatchEvent(new FocusEvent('focusout', { bubbles: true })); }); };
const font = () => ({ family: useTerminalFont.getState().family, size: useTerminalFont.getState().size });
const reset = () => [...host.querySelectorAll('button')].find(b => b.textContent === 'Reset') as HTMLButtonElement;

beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useTerminalFont.getState().reset();
  vi.mocked(installedMonospaceFonts).mockResolvedValue(INSTALLED);
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
  await act(async () => root.render(<TerminalSettings/>));
  // The list comes when the command answers
  await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); });
});
afterEach(() => { act(() => root.unmount()); host.remove(); vi.restoreAllMocks(); });

it('takes a typed family on Enter or when the field is left, not while it is typed', async () => {
  await type(field('Terminal font'), 'My');
  expect(font().family).toBe('');
  await type(field('Terminal font'), 'My Mono');
  expect(font().family).toBe('');
  await enter(field('Terminal font'));
  expect(font().family).toBe('My Mono');
  await type(field('Terminal font'), ' Hack, serif ');
  await leave(field('Terminal font'));
  expect(font().family).toBe('Hack serif');
  expect(field('Terminal font').value).toBe('Hack serif');
});

it('offers the installed monospaced fonts, sorted, and only names that survive as typed', () => {
  const options = [...host.querySelectorAll('#hs-terminal-fonts option')].map(o => o.getAttribute('value'));
  expect(options).toEqual(['Fira Code', 'Hack', 'Hack Nerd Font Mono', 'Menlo', 'Monaco']);
});

it("offers the installed fonts though the page's web fonts never finish loading", async () => {
  act(() => root.unmount());
  Object.defineProperty(document, 'fonts', { configurable: true, value: { forEach: (f: (face: { family: string }) => void) => f({ family: 'Slow Mono' }), load: () => new Promise(() => {}) } });
  try {
    root = createRoot(host);
    await act(async () => root.render(<TerminalSettings/>));
    await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); });
    expect([...host.querySelectorAll('#hs-terminal-fonts option')].map(o => o.getAttribute('value'))).toEqual(['Fira Code', 'Hack', 'Hack Nerd Font Mono', 'Menlo', 'Monaco']);
  } finally { Reflect.deleteProperty(document, 'fonts'); }
});

it('offers nothing, and still takes a typed name, when the fonts cannot be listed', async () => {
  act(() => root.unmount());
  vi.mocked(installedMonospaceFonts).mockRejectedValue(new Error('no command'));
  root = createRoot(host);
  await act(async () => root.render(<TerminalSettings/>));
  await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); });
  expect(host.querySelectorAll('#hs-terminal-fonts option')).toHaveLength(0);
  await type(field('Terminal font'), 'Menlo');
  await enter(field('Terminal font'));
  expect(font().family).toBe('Menlo');
});

it('takes a family picked from the list at once', async () => {
  await type(field('Terminal font'), 'Menlo');
  expect(font().family).toBe('Menlo');
  // From one name in the list to another of the same length but one: still a pick
  await type(field('Terminal font'), 'Monaco');
  expect(font().family).toBe('Monaco');
});

it('takes no name in the list that is passed while typing a longer one', async () => {
  for (const typed of ['H', 'Ha', 'Hac', 'Hack', 'Hack ', 'Hack N']) await type(field('Terminal font'), typed);
  expect(font().family).toBe('');
  // Deleting back down to a listed name is typing too
  for (const typed of ['Hack ', 'Hack']) await type(field('Terminal font'), typed);
  expect(font().family).toBe('');
  await leave(field('Terminal font'));
  expect(font().family).toBe('Hack');
});

it('tells one typed or deleted character from a replaced text', () => {
  expect(oneKeyApart('Hac', 'Hack')).toBe(true);
  expect(oneKeyApart('Hack', 'Hac')).toBe(true);
  expect(oneKeyApart('Hck', 'Hack')).toBe(true);
  expect(oneKeyApart('', 'M')).toBe(true);
  expect(oneKeyApart('', 'Menlo')).toBe(false);
  expect(oneKeyApart('Menlo', 'Monaco')).toBe(false);
  expect(oneKeyApart('Hack', 'Hack')).toBe(false);
  expect(oneKeyApart('Hacx', 'Hack')).toBe(false);
});

it('takes a size in range as it is typed, and puts one out of range inside it when the field is left', async () => {
  await type(field('Terminal font size'), '1');
  expect(font().size).toBe(DEFAULT_TERMINAL_FONT.size);
  await type(field('Terminal font size'), '15');
  expect(font().size).toBe(15);
  await type(field('Terminal font size'), '99');
  expect(font().size).toBe(15);
  await leave(field('Terminal font size'));
  expect(font().size).toBe(32);
  expect(field('Terminal font size').value).toBe('32');
  await type(field('Terminal font size'), '');
  await enter(field('Terminal font size'));
  expect(field('Terminal font size').value).toBe('32');
});

it('shows the preview in the chosen font, and Reset brings back the default', async () => {
  expect(reset().disabled).toBe(true);
  await act(async () => useTerminalFont.getState().setFont({ family: 'Fira Code', size: 18 }));
  const preview = host.querySelector('[aria-label="Terminal font preview"]') as HTMLElement;
  expect(preview.style.fontFamily).toContain('Fira Code');
  expect(preview.style.fontSize).toBe('18px');
  await act(async () => reset().click());
  expect(font()).toEqual(DEFAULT_TERMINAL_FONT);
  expect(field('Terminal font').value).toBe('');
  expect(field('Terminal font size').value).toBe(String(DEFAULT_TERMINAL_FONT.size));
});

it('says when the chosen family cannot be drawn here, and nothing when it cannot tell', async () => {
  await act(async () => useTerminalFont.getState().setFont({ family: 'Nope Mono' }));
  expect(host.querySelector('[role="status"]')).toBeNull();
  // No family is installed: text is as wide as the generic family that ends its list
  const widths: Record<string, number> = { monospace: 600, serif: 520, 'sans-serif': 540 };
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    return { width: widths[this.style.fontFamily.split(',').pop()!.trim()] ?? 0 } as DOMRect;
  });
  await act(async () => useTerminalFont.getState().setFont({ family: 'Nope Sans' }));
  expect(host.querySelector('[role="status"]')?.textContent).toContain('"Nope Sans" is not installed');
});

it('warns of a family that is installed but not monospaced, and of none that is', async () => {
  // Arial draws i and l narrower than W, Fira Code every letter alike; anything else falls back to the generic family
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    const first = this.style.fontFamily.split(',')[0].trim().replace(/^"|"$/g, '');
    const each = first === 'Arial' ? (c: string) => ('il'.includes(c) ? 3 : 9) : first === 'Fira Code' ? () => 7 : () => 6;
    return { width: [...this.textContent ?? ''].reduce((sum, c) => sum + each(c), 0) } as DOMRect;
  });
  const notes = () => [...host.querySelectorAll('[role="status"]')].map(s => s.textContent);
  await act(async () => useTerminalFont.getState().setFont({ family: 'Arial' }));
  expect(notes()).toEqual(['"Arial" is not monospaced: terminals fit each letter to a column, so text looks uneven.']);
  expect(font().family).toBe('Arial');
  await act(async () => useTerminalFont.getState().setFont({ family: 'Fira Code' }));
  expect(notes()).toEqual([]);
  await act(async () => useTerminalFont.getState().setFont({ family: 'Nope Sans' }));
  expect(notes()).toEqual(['"Nope Sans" is not installed, or this window cannot draw it: terminals use the default.']);
});

it('names the default in words that hold on every platform', () => {
  expect(host.textContent).toContain("Empty for the default: the system's monospaced font.");
  expect(host.textContent).toContain(`${DEFAULT_TERMINAL_FONT.size} pixels in the system's monospaced font.`);
  expect(host.textContent).not.toMatch(/SF Mono|Menlo/);
});
