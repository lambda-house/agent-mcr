// @vitest-environment node
import { readdirSync, readFileSync } from 'node:fs';
import { Window } from 'happy-dom';
import { expect, it } from 'vitest';

/**
 * The plain buttons of the app against the Journal's button rule (MCR-557). It reads the stylesheets and weighs
 * selectors; it renders nothing, so what it proves is this: no rule of the app that sets the box of a button loses
 * to `.session-cockpit button:where(…)` of packages/journal/journal.css. That rule weighs (0,1,1) and comes later
 * in the built sheet than most of the app's, so an app rule must weigh more, not as much.
 */
const root = process.cwd();
const JOURNAL = 'packages/journal/journal.css';

type Rule = { selector: string; sets: Set<string>; body: [prop: string, value: string][] };
/** The rules of a sheet, those inside an at-rule included; a declaration by its short name (`border-top` is `border`) */
function rules(css: string): Rule[] {
  return [...css.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/([^{}]+)\{([^{}]*)\}/g)].flatMap(([, head, body]) => {
    const pairs = body.split(';').filter(d => d.trim()).map((d): [string, string] => [d.split(':')[0].trim(), d.slice(d.indexOf(':') + 1).trim()]);
    const sets = new Set(pairs.map(([p]) => p === 'border-radius' ? p : p.split('-')[0]));
    return split(head.trim()).map(selector => ({ selector, sets, body: pairs }));
  });
}
/** Split at the commas outside brackets */
function split(list: string): string[] {
  const out = ['']; let depth = 0;
  for (const ch of list) {
    if ('(['.includes(ch)) depth++; else if (')]'.includes(ch)) depth--;
    if (ch === ',' && !depth) out.push(''); else out[out.length - 1] += ch;
  }
  return out.map(s => s.trim());
}
type Weight = [ids: number, classes: number, elements: number];
const compare = (a: Weight, b: Weight) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2];
/** The weight of a selector: `:where()` counts nothing, `:is()`, `:not()` and `:has()` as the heaviest in them */
function weigh(selector: string): Weight {
  const w: Weight = [0, 0, 0];
  const add = (b: Weight) => { w[0] += b[0]; w[1] += b[1]; w[2] += b[2]; };
  let rest = selector;
  for (let at; (at = /:(where|is|not|has)\(/.exec(rest));) {
    let end = at.index + at[0].length;
    for (let depth = 1; depth; end++) depth += rest[end] === '(' ? 1 : rest[end] === ')' ? -1 : 0;
    if (at[1] !== 'where') add(split(rest.slice(at.index + at[0].length, end - 1)).map(weigh).sort(compare).pop()!);
    rest = rest.slice(0, at.index) + rest.slice(end);
  }
  const take = (pattern: RegExp, place: 0 | 1 | 2) => { rest = rest.replace(pattern, () => { w[place]++; return ''; }); };
  take(/::[\w-]+(\([^)]*\))?/g, 2); take(/\[[^\]]*\]/g, 1); take(/#[\w-]+/g, 0); take(/\.[\w-]+/g, 1); take(/:[\w-]+(\([^)]*\))?/g, 1); take(/[a-z][\w-]*/gi, 2);
  return w;
}

const journal = rules(readFileSync(`${root}/${JOURNAL}`, 'utf8'));
const boxed = journal.find(r => r.selector.startsWith('.session-cockpit button:where(') && r.sets.has('border'))!;

/** Classes a `<button>` of the app carries, and those its components hand to one */
const onButtons = new Set(['hs-row-ref']);
for (const file of readdirSync(`${root}/src/components`)) {
  if (!file.endsWith('.tsx') || file.includes('.test.')) continue;
  for (const [, , name] of readFileSync(`${root}/src/components/${file}`, 'utf8').matchAll(/<button\b([^<]*?)\bclassName=("[^"]*"|\{`[^`]*`|\{[^}]*\})/g))
    for (const c of name.match(/[a-z]+-[\w-]+/g) ?? []) onButtons.add(c);
}

/** Known, each with why it may stay: a rule that loses today, or that never meets the Journal's */
const ALLOWED: Record<string, string> = {
  '.hs-conversation button': 'conversation.css comes after the Journal in the built sheet',
  '.hs-composer button': 'conversationComposer.css comes after the Journal in the built sheet',
  '.hs-pill': 'in a dialog, outside .session-cockpit',
  '.hs-folder-opt': 'in a dialog, outside .session-cockpit',
  '.hs-session-pick': 'in a dialog, outside .session-cockpit',
  '.cmd-trigger-btn': 'a box on purpose; harness.css has a heavier rule for its place in the list',
  '.cmd-pill': 'in the command palette, outside .session-cockpit',
  '.cmd-dir-badge button': 'in the command palette, outside .session-cockpit',
  '.roles-seg button': 'in Settings, outside .session-cockpit',
  '.roles-row': 'in Settings, outside .session-cockpit',
};

it('weighs a selector as a browser does', () => {
  expect(weigh('.hs-stats-toggle')).toEqual([0, 1, 0]);
  expect(weigh('.session-cockpit .hs-stats-toggle')).toEqual([0, 2, 0]);
  expect(weigh('.a:where(.b, #c) > li:not(.d, .e.f)::before')).toEqual([0, 3, 2]);
  expect(weigh('.a button:hover')).toEqual([0, 2, 1]);
  expect(weigh(boxed.selector)).toEqual([0, 1, 1]);
});

it('gives every plain button a rule that beats the Journal\'s, so none gets its border and padding', () => {
  const app = readdirSync(`${root}/src/styles`).filter(f => f.endsWith('.css')).flatMap(f => rules(readFileSync(`${root}/src/styles/${f}`, 'utf8')));
  /** What a selector points at, without the states of it */
  const subject = (selector: string) => selector.replace(/:(where|is|not|has)\((?:[^()]|\([^()]*\))*\)/g, '').split(/[\s>+~]+/).pop()!;
  const isButton = (s: string) => /^button\b/.test(s) || (s.match(/\.[\w-]+/g) ?? []).some(c => onButtons.has(c.slice(1)));
  const buttons = app.filter(r => r.sets.has('border') || r.sets.has('padding')).map(r => ({ ...r, subject: subject(r.selector) }))
    .filter(r => isButton(r.subject) && !/[:[]/.test(r.subject));
  const wins = (r: Rule) => compare(weigh(r.selector), weigh(boxed.selector)) > 0;
  // A class alone may stand beside a heavier rule for the same buttons that sets the same things
  const covered = (r: typeof buttons[number]) => [...r.sets].filter(p => ['border', 'padding'].includes(p))
    .every(p => buttons.some(b => wins(b) && b.sets.has(p) && b.subject === r.subject && b.subject !== 'button'));
  const loses = [...new Set(buttons.filter(r => !wins(r) && !covered(r)).map(r => r.selector))];
  expect(loses.filter(s => !(s in ALLOWED)).map(s => `${s} (${weigh(s)}) loses to ${boxed.selector.slice(0, 31)}…) (${weigh(boxed.selector)}) of ${JOURNAL}`)).toEqual([]);
  // The list names no rule that is gone or was mended
  expect(Object.keys(ALLOWED).filter(s => !loses.includes(s))).toEqual([]);
  // It sees the buttons it is about
  for (const s of ['.hs-work-toggle', '.hs-row-ref', '.ck-ref', '.hs-tile-colours button']) expect(buttons.map(b => b.selector)).toContain(`.session-cockpit ${s}`);
  for (const s of ['.hs-stats-toggle', '.hs-row-ref', '.hs-changes-files button', '.hs-docs-fold', '.hs-changes-refresh']) expect(buttons.map(b => b.selector)).toContain(`.hs-stats ${s}`);
});

it('styles the buttons of Changes, Memory and Profile by the panes\' own root, as Spatial Grid draws them outside .session-cockpit', () => {
  const own = rules(readFileSync(`${root}/src/styles/harness.css`, 'utf8')).map(r => r.selector).filter(s => /\.hs-(changes-files|docs-list|docs-fold|changes-refresh|stats-toggle)\b/.test(s));
  expect(own.filter(s => s.includes('.session-cockpit'))).toEqual([]);
  for (const s of ['.hs-stats .hs-changes-files button', '.hs-stats .hs-docs-list button', '.hs-stats .hs-docs-fold', '.hs-stats .hs-changes-refresh', '.hs-stats .hs-stats-toggle', '.hs-stats .hs-stats-toggle:hover']) expect(own).toContain(s);
  // The columns of Memory's rows weigh as much as the general row's, so they must come after them, wide and narrow
  expect(weigh('.hs-stats .hs-docs-list button')).toEqual(weigh('.hs-stats .hs-changes-files button'));
  expect(own.filter(s => /^\.hs-stats \.hs-(changes-files|docs-list) button$/.test(s))).toEqual(['.hs-stats .hs-changes-files button', '.hs-stats .hs-docs-list button', '.hs-stats .hs-docs-list button']);
});

it('styles the links of the Profile pane by its own root as below .session-cockpit, where the Live rows have them too', () => {
  const links = rules(readFileSync(`${root}/src/styles/harness.css`, 'utf8')).filter(r => /^\.(session-cockpit|hs-stats) \.hs-row-ref$/.test(r.selector));
  expect(links.map(r => r.selector)).toEqual(['.session-cockpit .hs-row-ref', '.hs-stats .hs-row-ref']);
  expect(links[1].body).toEqual(links[0].body);
});

/** The value an element gets from harness.css and the Journal for the first of `props` that wins: the heaviest rule that
    matches it, the later one of two that weigh the same. The built sheet has the Journal after harness.css */
const sheets = [...rules(readFileSync(`${root}/src/styles/harness.css`, 'utf8')), ...journal];
function cascaded(el: { matches(selector: string): boolean }, props: string[], hover = false): string | undefined {
  return sheets.filter(r => !r.selector.includes('::') && (hover || !r.selector.includes(':hover')) && r.body.some(([p]) => props.includes(p)))
    .filter(r => /^[.:a-z[*]/i.test(r.selector) && el.matches(r.selector.replace(/:hover/g, '')))
    .sort((a, b) => compare(weigh(a.selector), weigh(b.selector))).pop()?.body.filter(([p]) => props.includes(p)).pop()?.[1];
}
/** A pane as the default view draws it */
function drawn(html: string) {
  const { document } = new Window();
  document.body.innerHTML = `<section class="session-cockpit">${html}</section>`;
  return (selector: string) => document.querySelector(selector)!;
}

it('keeps a gap above the second memory folder of the Memory pane', () => {
  const find = drawn('<aside class="hs-stats hs-changes hs-documents"><div class="hs-docs-group hs-docs-memory"><section class="hs-docs-store"></section><section class="hs-docs-store" id="second"></section></div></aside>');
  const padding = ['padding', 'padding-top'];
  expect(cascaded(find('.hs-docs-store'), padding)).toBe('0 0 4px');
  expect(cascaded(find('#second'), padding)).toBe('6px');
});

it('lights up the refresh button of Changes on hover only while it can be used', () => {
  const find = drawn('<aside class="hs-stats hs-changes"><button class="hs-changes-refresh" id="on"></button><button class="hs-changes-refresh" id="off" disabled></button></aside>'
    + '<aside class="hs-stats hs-changes hs-documents"><button class="hs-changes-refresh" id="memory" disabled></button></aside>');
  const border = (id: string, hover: boolean) => cascaded(find(id), ['border', 'border-color'], hover)?.split(' ').pop();
  expect([border('#on', false), border('#on', true)]).toEqual(['var(--line)', 'var(--accent)']);
  expect([border('#off', false), border('#off', true)]).toEqual(['var(--line)', 'var(--line)']);
  // Memory's has no border in any state
  expect([border('#memory', false), border('#memory', true)]).toEqual(['transparent', 'transparent']);
});
