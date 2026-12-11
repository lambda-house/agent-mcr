import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { referenceFor, referenceMatcher, rulesFor, webLinks, webTarget, type ReferenceRules, type ReferenceSettings } from './terminalLinks';

const urls = (text: string) => webLinks(text).map(l => l.url);

describe('web addresses in terminal text', () => {
  it('finds http and https addresses with their place in the text', () => {
    const text = 'see https://example.com/a?b=1#c and HTTP://localhost:1420/x';
    expect(webLinks(text)).toEqual([
      { start: 4, end: 31, url: 'https://example.com/a?b=1#c' },
      { start: 36, end: 59, url: 'HTTP://localhost:1420/x' },
    ]);
    expect(text.slice(4, 31)).toBe('https://example.com/a?b=1#c');
  });

  it('leaves the punctuation after an address out of it', () => {
    expect(urls('Open https://example.com/docs.')).toEqual(['https://example.com/docs']);
    expect(urls('(see https://example.com/a), then **https://example.com/b**:')).toEqual(['https://example.com/a', 'https://example.com/b']);
    expect(urls('[docs](https://example.com/c) "https://example.com/d" <https://example.com/e>')).toEqual(['https://example.com/c', 'https://example.com/d', 'https://example.com/e']);
    expect(urls('cut short: https://example.com/very/lo…')).toEqual(['https://example.com/very/lo']);
  });

  it('keeps a bracket the address opened itself', () => {
    expect(urls('https://en.wikipedia.org/wiki/Rust_(programming_language)')).toEqual(['https://en.wikipedia.org/wiki/Rust_(programming_language)']);
    expect(urls('(https://en.wikipedia.org/wiki/Rust_(programming_language))')).toEqual(['https://en.wikipedia.org/wiki/Rust_(programming_language)']);
  });

  it('ends an address at the frame an agent draws', () => {
    expect(urls('│ https://example.com/a│')).toEqual(['https://example.com/a']);
  });

  it('links no other scheme, no bare host and no address without a host', () => {
    expect(urls('file:///etc/passwd javascript:alert(1) ftp://example.com example.com mailto:a@example.com')).toEqual([]);
    expect(urls('https:// http://. xhttps://example.com')).toEqual([]);
  });
});

describe('what a web link opens', () => {
  it('opens a plain address as the parser reads it, without a question', () => {
    expect(webTarget('https://Example.com:8443/a?b=1')).toEqual({ href: 'https://example.com:8443/a?b=1', host: 'example.com:8443', why: null });
    expect(webTarget('http://localhost:1420')).toEqual({ href: 'http://localhost:1420/', host: 'localhost:1420', why: null });
  });

  it('is nothing for another scheme or for text that is no address', () => {
    expect(webTarget('file:///etc/passwd')).toBeNull();
    expect(webTarget('javascript:alert(1)')).toBeNull();
    expect(webTarget('not an address')).toBeNull();
  });

  it('asks first when the address names a user before the host', () => {
    const target = webTarget('https://github.com@evil.example/login')!;
    expect(target.host).toBe('evil.example');
    expect(target.why).toMatch(/names a user/);
  });

  it('asks first when the host is written outside ASCII, and shows it as the browser reads it', () => {
    // A Cyrillic "а" in place of the Latin one
    const target = webTarget('https://exаmple.com/')!;
    expect(target.host).toMatch(/^xn--/);
    expect(target.why).toMatch(/outside ASCII/);
  });

  it('asks first when a hyperlink shows other text than its address', () => {
    expect(webTarget('https://example.com/a', 'https://example.com/a')!.why).toBeNull();
    expect(webTarget('https://example.com/a', ' https://example.com/a ')!.why).toBeNull();
    expect(webTarget('https://evil.example/', 'https://example.com')!.why).toMatch(/other text/);
    expect(webTarget('https://example.com/a', 'the docs')!.why).toMatch(/other text/);
  });
});

// The shared table (reference_cases.json): the Rust resolver runs the same tokens
interface Cases {
  rules: Record<string, ReferenceRules>;
  tokens: { rules: string; token: string; url: string | null }[];
  lines: { rules: string; text: string; links: string[] }[];
}
const cases = JSON.parse(readFileSync(new URL('../../src-tauri/src/reference_cases.json', import.meta.url), 'utf8')) as Cases;

describe('references in terminal text (MCR-455)', () => {
  it('opens for a whole token what the shared table says', () => {
    expect(cases.tokens.length).toBeGreaterThan(40);
    for (const c of cases.tokens) expect([c.rules, c.token, referenceFor(c.token, cases.rules[c.rules])]).toEqual([c.rules, c.token, c.url]);
  });

  it('finds a token in a line exactly when it stands alone, and opens the same address', () => {
    for (const c of cases.tokens) {
      const rules = cases.rules[c.rules];
      // A token with a blank or a sign that ends it inside is no whole token of a line
      if (!c.token || /[\s/?]/.test(c.token.replace(/^[^#!]*[#!]/, ''))) continue;
      for (const [before, after] of [['', ''], ['see ', ' now'], ['(', ').'], ['**', '**,'], ['│ ', ' │']]) {
        const found = referenceMatcher(rules)?.(`${before}${c.token}${after}`) ?? [];
        const want = c.url ? [{ start: before.length, end: before.length + c.token.length, url: c.url }] : [];
        // A token that is no reference may still hold one (`MCR-12345678` does not; `a/b/c#7` does not): none is found at all
        expect([c.rules, before, c.token, found]).toEqual([c.rules, before, c.token, want]);
      }
    }
  });

  it('finds the references of each line of the shared table, and no other', () => {
    expect(cases.lines.length).toBeGreaterThan(15);
    for (const c of cases.lines) {
      const found = referenceMatcher(cases.rules[c.rules])?.(c.text) ?? [];
      expect([c.text, found.map(l => c.text.slice(l.start, l.end))]).toEqual([c.text, c.links]);
      for (const l of found) expect(l.url).toBe(referenceFor(c.text.slice(l.start, l.end), cases.rules[c.rules]));
    }
  });

  it('reads a long line of path-like text in linear time (reviews of 608c032 and 302b2de)', () => {
    // An unbounded path part made the pattern try every split of such a
    // line: 32,000 characters took 570 ms in V8 and 15 s in JavaScriptCore
    const match = referenceMatcher(cases.rules.gitlab)!;
    // Runs of 100-character parts joined by `/`: a try from every `_` or `a`
    // after a `.` read up to 20 parts, 1.8 s for 64k characters in
    // JavaScriptCore at 302b2de (review of 302b2de)
    const paths = (unit: string) => (Array(25).fill(unit.repeat(100).slice(0, 100)).join('/') + '/');
    // Lengths at which the old patterns took over a second in node too
    const lines: [string, number][] = [['_.a', 64_000], ['a/', 64_000], ['a-', 64_000], ['a.b/', 64_000], [paths('_.'), 512_000], [paths('_.a'), 512_000], [paths('_..'), 512_000]];
    for (const [unit, length] of lines) {
      const line = unit.repeat(Math.ceil(length / unit.length));
      const start = performance.now();
      expect(match(line)).toEqual([]);
      expect([unit.slice(0, 8), performance.now() - start < 250]).toEqual([unit.slice(0, 8), true]);
    }
  });

  it('looks for nothing when nothing is set, and for tickets alone without a repository', () => {
    expect(referenceMatcher({ jira: [], repo: null })).toBeNull();
    expect(referenceMatcher({ jira: [{ site: 'https://j.example', projects: [] }], repo: null })).toBeNull();
    // A key the service would not have kept is no part of the pattern
    expect(referenceMatcher({ jira: [{ site: 'https://j.example', projects: ['A|.*', 'x'] }], repo: null })).toBeNull();
    expect(referenceMatcher({ jira: [{ site: 'https://j.example', projects: ['OK', '.*'] }], repo: null })?.('OK-1 ZZ-2 #3').map(l => l.url)).toEqual(['https://j.example/browse/OK-1']);
  });

  it('never lets the text choose the host: every address starts with the setting', () => {
    const rules = cases.rules.github;
    for (const text of ['evil.example/x#1', 'https://evil.example/a/b#1', '//evil.example/a#1', 'a/b#1@evil.example', 'MCR-1@evil.example', 'evil.example:a/b#1', '..%2f..%2f#1', 'a/..#1', '%2e%2e/x#1']) {
      for (const l of referenceMatcher(rules)?.(text) ?? []) expect(l.url.startsWith('https://github.com/') || l.url.startsWith('https://teob.atlassian.net/browse/')).toBe(true);
    }
    expect(referenceFor('https://evil.example/a/b#1', rules)).toBeNull();
    expect(referenceFor('a/..#1', rules)).toBeNull();
  });

  it('a link is the text of one line as written: a wide or combined character before it moves it by its code units', () => {
    const found = referenceMatcher(cases.rules.github)?.('✅ 日本 MCR-417') ?? [];
    expect(found).toEqual([{ start: 5, end: 12, url: 'https://teob.atlassian.net/browse/MCR-417' }]);
  });
});

describe('the rules of a folder', () => {
  const settings: ReferenceSettings = {
    jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR'] }],
    repos: [
      { folder: '/work/agent-mcr', kind: 'github', url: 'https://github.com/lambda-house/agent-mcr' },
      { folder: '/work/agent-mcr/packages/', kind: 'gitlab', url: 'https://gitlab.com/group/shared' },
      { folder: 'C:\\work\\app', kind: 'github', url: 'https://github.com/o/app' },
    ],
  };
  const repo = (cwd: string) => rulesFor(cwd, settings).repo?.url ?? null;

  it('takes the repository of the longest folder that is the session’s or above it', () => {
    expect(repo('/work/agent-mcr')).toBe('https://github.com/lambda-house/agent-mcr');
    expect(repo('/work/agent-mcr/')).toBe('https://github.com/lambda-house/agent-mcr');
    expect(repo('/work/agent-mcr/.claude/tracks/x/wt/y')).toBe('https://github.com/lambda-house/agent-mcr');
    expect(repo('/work/agent-mcr/packages/journal')).toBe('https://gitlab.com/group/shared');
    expect(repo('/work/agent-mcr/packages')).toBe('https://gitlab.com/group/shared');
    expect(repo('C:\\work\\app\\src')).toBe('https://github.com/o/app');
  });

  it('counts parts as Rust’s Path::components does', () => {
    expect(repo('/work//agent-mcr/./src')).toBe('https://github.com/lambda-house/agent-mcr');
    expect(repo('/work/agent-mcr/./packages')).toBe('https://gitlab.com/group/shared');
    expect(repo('c:\\work\\app')).toBe('https://github.com/o/app');
    expect(repo('C:/work/app/src')).toBe('https://github.com/o/app');
    const root: ReferenceSettings = { jira: [], repos: [{ folder: '/', kind: 'github', url: 'https://github.com/o/r' }] };
    expect(rulesFor('', root).repo).toBeNull();
    expect(rulesFor('/anywhere', root).repo?.url).toBe('https://github.com/o/r');
  });

  it('compares whole parts, and keeps the Jira sites everywhere', () => {
    expect(repo('/work/agent-mcr-old')).toBeNull();
    expect(repo('/work')).toBeNull();
    expect(repo('')).toBeNull();
    expect(rulesFor('/elsewhere', settings).jira).toEqual(settings.jira);
  });
});
