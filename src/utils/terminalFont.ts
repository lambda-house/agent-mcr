import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';

/** What hosted terminals draw their text in (Settings → Terminal). */
export interface TerminalFont {
  /** One font family's name; empty for the default list. */
  family: string;
  /** In CSS pixels. */
  size: number;
}

export const TERMINAL_FONT_SIZE = { min: 8, max: 32 } as const;
export const DEFAULT_TERMINAL_FONT: TerminalFont = { family: '', size: 13 };
/** What a terminal falls back on, and all it had before the setting. */
export const TERMINAL_FONT_FALLBACK = '"SF Mono", Menlo, Monaco, monospace';
const MAX_FAMILY = 64;

/**
 * A family name as one CSS name. Everything but letters, digits, spaces and
 * `._+-` goes: a quote, comma or backslash would end the name the terminal
 * quotes, or add another family after it.
 */
export function cleanFamily(raw: unknown): string {
  if (typeof raw !== 'string') return '';
  return raw.replace(/\s+/gu, ' ').replace(/[^\p{L}\p{N} ._+-]/gu, '').replace(/ +/g, ' ').trim().slice(0, MAX_FAMILY).trim();
}

/** A whole number of pixels inside the allowed range; the default for anything that is not a number. */
export function cleanSize(raw: unknown): number {
  const n = typeof raw === 'number' ? raw : typeof raw === 'string' && raw.trim() ? Number(raw) : NaN;
  if (!Number.isFinite(n)) return DEFAULT_TERMINAL_FONT.size;
  return Math.min(TERMINAL_FONT_SIZE.max, Math.max(TERMINAL_FONT_SIZE.min, Math.round(n)));
}

/** The setting as it was stored, with anything out of shape replaced by the default. */
export function normalizeTerminalFont(stored: unknown): TerminalFont {
  const v = (stored ?? {}) as Partial<Record<keyof TerminalFont, unknown>>;
  return { family: cleanFamily(v.family), size: cleanSize(v.size) };
}

/** The CSS font list a terminal is given: the chosen family first, then the fallback. */
export function terminalFontFamily(family: string): string {
  const name = cleanFamily(family);
  return name ? `"${name}", ${TERMINAL_FONT_FALLBACK}` : TERMINAL_FONT_FALLBACK;
}

/** The page's web font faces of a family, such as the JetBrains Mono the app bundles. */
function webFaces(name: string): FontFace[] {
  const fonts = typeof document === 'undefined' ? undefined : document.fonts;
  const faces: FontFace[] = [];
  if (!name || !fonts || typeof fonts.forEach !== 'function') return faces;
  const wanted = name.toLowerCase();
  fonts.forEach((face) => { if (face.family.replace(/^["']|["']$/g, '').toLowerCase() === wanted) faces.push(face); });
  return faces;
}

/** Runs `measure` with a hidden span whose text width it reads; null without layout. */
function withProbe<T>(measure: (width: (text: string, font: string) => number) => T): T | null {
  if (typeof document === 'undefined' || !document.body) return null;
  const probe = document.createElement('span');
  probe.setAttribute('aria-hidden', 'true');
  Object.assign(probe.style, { position: 'absolute', left: '-9999px', top: '0', visibility: 'hidden', whiteSpace: 'pre', fontSize: '72px' });
  document.body.appendChild(probe);
  try {
    return measure((text, font) => {
      probe.textContent = text;
      probe.style.fontFamily = font;
      return probe.getBoundingClientRect().width;
    });
  } finally {
    probe.remove();
  }
}

/** Whether narrow and wide letters in `font` are as wide; null without layout. */
function evenWidths(width: (text: string, font: string) => number, font: string): boolean | null {
  const narrow = width('iiiiiiiiii', font);
  return narrow > 0 ? narrow === width('WWWWWWWWWW', font) : null;
}

/**
 * Whether this window can draw `family`, or null when it cannot tell (no
 * layout). Text in a missing family falls back to the generic one, so its
 * width matches that of the generic family alone for each of three.
 *
 * Measured as page text, never on a canvas: WebKit's canvas does not draw a
 * user-installed font (~/Library/Fonts) even where the page does.
 */
export function fontAvailable(family: string): boolean | null {
  const name = cleanFamily(family);
  if (!name || webFaces(name).length) return true;
  return withProbe((width) => {
    const sample = 'mmmmmmmmmmlli10OQ@#';
    const generics = ['monospace', 'serif', 'sans-serif'];
    const alone = generics.map((generic) => width(sample, generic));
    if (alone.every((w) => !w)) return null;
    return generics.some((generic, i) => width(sample, `"${name}", ${generic}`) !== alone[i]);
  });
}

/**
 * Whether a terminal given `family` draws monospaced letters, or null when it
 * cannot tell. A family that is missing falls back to the default list, which
 * does: `fontAvailable` speaks for that one.
 */
export function fontMonospaced(family: string): boolean | null {
  const name = cleanFamily(family);
  if (!name) return true;
  return withProbe((width) => evenWidths(width, terminalFontFamily(name)));
}

/**
 * The page's web font families that draw monospaced text, such as the
 * JetBrains Mono the app bundles: each is loaded, then its narrow and wide
 * letters are measured.
 */
export async function webMonospaceFamilies(): Promise<string[]> {
  const fonts = typeof document === 'undefined' ? undefined : document.fonts;
  if (!fonts || typeof fonts.forEach !== 'function') return [];
  const names = new Set<string>();
  fonts.forEach((face) => { names.add(face.family.replace(/^["']|["']$/g, '')); });
  const found: string[] = [];
  for (const name of names) {
    if (!name || cleanFamily(name) !== name) continue;
    try { await fonts.load(`16px "${name}"`); } catch { continue; }
    // A face that did not load falls back to serif, which is not monospaced
    if (withProbe((width) => evenWidths(width, `"${name}", serif`))) found.push(name);
  }
  return found;
}

/** The names Settings offers: each a name `cleanFamily` keeps as it is, once whatever its case, sorted. */
export function offeredFamilies(names: readonly string[]): string[] {
  const offered: string[] = [];
  for (const name of names) {
    if (name && cleanFamily(name) === name && !offered.some((known) => known.toLowerCase() === name.toLowerCase())) offered.push(name);
  }
  return offered.sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }));
}

/**
 * Calls `then` each time a web font of `family` finishes loading a face that
 * was not loaded yet, regular or bold. xterm measures its cells when the font
 * is set, so a web font that loads later would leave it with the fallback's
 * cells.
 *
 * Asks each face's status, not `document.fonts.check`: WebKit answers true
 * for a web font that has not loaded.
 */
export function whenFontLoads(family: string, size: number, then: () => void): void {
  const name = cleanFamily(family);
  const pending = new Set(webFaces(name).filter((face) => face.status !== 'loaded'));
  if (!pending.size) return;
  for (const weight of ['', 'bold ']) {
    document.fonts.load(`${weight}${size}px "${name}"`).then((loaded) => { if (loaded.some((face) => pending.has(face))) then(); }, () => {});
  }
}

interface TerminalFontState extends TerminalFont {
  /** Change the family, the size or both; each is cleaned first. */
  setFont: (change: Partial<TerminalFont>) => void;
  reset: () => void;
}

export const useTerminalFont = create<TerminalFontState>()(
  persist(
    (set) => ({
      ...DEFAULT_TERMINAL_FONT,
      setFont: (change) => set((state) => normalizeTerminalFont({ family: state.family, size: state.size, ...change })),
      reset: () => set({ ...DEFAULT_TERMINAL_FONT }),
    }),
    {
      name: 'agent-mcr-terminal-font',
      version: 1,
      storage: createJSONStorage(() => localStorage),
      partialize: (state) => ({ family: state.family, size: state.size }),
      merge: (persisted, current) => ({ ...current, ...normalizeTerminalFont(persisted) }),
    },
  ),
);
