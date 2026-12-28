import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { applied, conflicts, entries, parseKeys, placeOf, refOf, removed, restored, type LinkMark } from './linkTable';
import { referenceFor, rulesFor, type ReferenceSettings } from './terminalLinks';

const SET: ReferenceSettings = {
  jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MEM'] }],
  repos: [
    { folder: '/work/agent-mcr', kind: 'github', url: 'https://github.com/lambda-house/agent-mcr' },
    { folder: '/work/ops', kind: 'gitlab', url: 'https://gitlab.example.com/group/sub/project/' },
  ],
};
const texts = (marks: LinkMark[], list: string, index: number) => marks.filter(m => m.list === list && m.index === index).map(m => `${m.level}: ${m.text}`);

describe('the table of Settings → Links (MCR-675)', () => {
  it('reads project keys with spaces or commas between them, in capitals, without repeats', () => {
    expect(parseKeys(' mcr, MEM\nmcr  A1_B ')).toEqual(['MCR', 'MEM', 'A1_B']);
  });

  it('lists what an agent writes and what it opens, entry by entry', () => {
    expect(entries(SET)).toEqual([
      { group: 'jira', list: 'jira', index: 0, name: 'teob.atlassian.net', forms: [{ writes: ['MCR-<n>', 'MEM-<n>'], opens: 'https://teob.atlassian.net/browse/<key>-<n>' }] },
      { group: 'github', list: 'repos', index: 0, name: 'lambda-house/agent-mcr', folder: '/work/agent-mcr', forms: [
        { writes: ['#<n>'], opens: 'https://github.com/lambda-house/agent-mcr/issues/<n>' },
        { writes: ['<hash>'], opens: 'https://github.com/lambda-house/agent-mcr/commit/<hash>' },
      ] },
      { group: 'gitlab', list: 'repos', index: 1, name: 'sub/project', folder: '/work/ops', forms: [
        { writes: ['#<n>'], opens: 'https://gitlab.example.com/group/sub/project/-/issues/<n>' },
        { writes: ['!<n>'], opens: 'https://gitlab.example.com/group/sub/project/-/merge_requests/<n>' },
        { writes: ['<hash>'], opens: 'https://gitlab.example.com/group/sub/project/-/commit/<hash>' },
      ] },
    ]);
    expect(entries({ jira: [{ site: 'https://jira.example.com/jira/', projects: ['OPS'] }], repos: [] })[0].forms)
      .toEqual([{ writes: ['OPS-<n>'], opens: 'https://jira.example.com/jira/browse/OPS-<n>' }]);
  });

  it('shows for each form the address the terminal opens for it in the entry\'s folder', () => {
    const filled = (text: string, key: string) => text.replace('<key>', key).replace('<n>', '88').replace('<hash>', 'be6884b');
    let checked = 0;
    for (const e of entries(SET)) {
      const rules = rulesFor(e.folder ?? '/elsewhere', SET);
      for (const form of e.forms) for (const written of form.writes) {
        const token = filled(written, '');
        expect([token, referenceFor(token, rules)]).toEqual([token, filled(form.opens!, token.split('-')[0])]);
        checked++;
      }
    }
    expect(checked).toBe(7);
  });

  it('says of a key or an address the terminal does not take that it is no link', () => {
    const odd = entries({ jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'mcr'] }, { site: '', projects: [] }], repos: [] });
    expect(odd[0].forms).toEqual([{ writes: ['MCR-<n>'], opens: 'https://teob.atlassian.net/browse/MCR-<n>' }, { writes: ['mcr-<n>'], opens: null }]);
    expect(odd[1]).toMatchObject({ name: 'A site with no address', forms: [] });
  });

  // The shared table (reference_cases.json): `Settings::validate` runs the same rows
  it('marks an error exactly where the service refuses duplicate keys, repositories or defaults', () => {
    const cases = JSON.parse(readFileSync(new URL('../../src-tauri/src/reference_cases.json', import.meta.url), 'utf8')) as { conflicts: { os?: string; settings: ReferenceSettings; refused: boolean }[] };
    expect(cases.conflicts.filter(c => c.refused).length).toBeGreaterThan(5);
    expect(cases.conflicts.filter(c => !c.refused).length).toBeGreaterThan(5);
    for (const c of cases.conflicts) expect([c.settings, conflicts(c.settings).some(m => m.level === 'error')]).toEqual([c.settings, c.refused]);
  });

  it('reports repeated keys and permits distinct repositories in the same folder', () => {
    const keys = conflicts({ jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MEM'] }, { site: 'https://other.example/', projects: ['OPS', 'MCR'] }], repos: [] });
    expect(texts(keys, 'jira', 0)).toEqual(['error: MCR also opens other.example: a key opens one site.']);
    expect(texts(keys, 'jira', 1)).toEqual(['error: MCR also opens teob.atlassian.net: a key opens one site.']);
    expect(keys.map(m => m.other)).toEqual([1, 0]);
    expect(texts(conflicts({ jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MCR'] }], repos: [] }), 'jira', 0)).toEqual(['error: MCR is named twice here.']);
    const folders = conflicts({ jira: [], repos: [{ folder: '/work/a', kind: 'github', url: 'https://github.com/o/r' }, { folder: '/work/a/', kind: 'github', url: 'https://github.com/o/other' }] });
    // Allowed, with the note that bare numbers need a default
    expect(folders.map(m => [m.index, m.level])).toEqual([[1, 'note']]);
  });

  it('explains folders inside each other, and notes what is saved but may not be meant', () => {
    const nested = conflicts({ jira: [], repos: [
      { folder: '/work', kind: 'github', url: 'https://github.com/o/all' },
      { folder: '/work/a', kind: 'github', url: 'https://github.com/o/a' },
      { folder: '/work/a/b', kind: 'github', url: 'https://github.com/o/a/' },
      { folder: '/work/a-old', kind: 'github', url: 'https://github.com/o/old' },
    ] });
    expect(texts(nested, 'repos', 0)).toEqual(['note: Not in /work/a, which has o/a.', 'note: Not in /work/a-old, which has o/old.']);
    // The nearest folder above is the one it stands in for
    expect(texts(nested, 'repos', 1)).toEqual(['note: Holds here and below, in place of o/all of /work.']);
    expect(texts(nested, 'repos', 2)).toEqual(['note: Already covered by /work/a, which has the same repository.']);
    expect(nested.some(m => m.level !== 'note')).toBe(false);

    const doubtful = conflicts({ jira: [{ site: 'https://teob.atlassian.net', projects: ['MCR'] }, { site: 'https://TEOB.atlassian.net/', projects: ['MEM'] }], repos: [
      { folder: '/work/app', kind: 'github', url: 'https://git.example.com/o/r' },
      { folder: '/work/App', kind: 'github', url: 'https://github.com/o/r' },
      { folder: '/work/b', kind: 'gitlab', url: 'https://git.example.com/o/r/' },
    ] });
    expect(texts(doubtful, 'jira', 1)).toEqual(['note: teob.atlassian.net has a row above: one row can hold all its keys.']);
    expect(texts(doubtful, 'repos', 0)).toEqual([
      'warn: Differs from /work/App only in capital letters: a session\'s folder must match letter for letter.',
      'warn: The same address is GitLab in /work/b.',
    ]);
    expect(texts(doubtful, 'repos', 1)).toEqual(['warn: Differs from /work/app only in capital letters: a session\'s folder must match letter for letter.']);
    expect(texts(doubtful, 'repos', 2)).toEqual(['warn: The same address is GitHub in /work/app.']);
    expect(conflicts(SET)).toEqual([]);
  });

  it('adds an entry, gives a site that is already there the keys, and changes one in its place', () => {
    const added = applied(SET, { kind: 'jira', site: ' https://jira.example.com ', keys: 'ops, a1_b' });
    expect(added).toMatchObject({ list: 'jira', index: 1, merged: false });
    expect(added.settings.jira[1]).toEqual({ site: 'https://jira.example.com', projects: ['OPS', 'A1_B'] });
    // The same site, written with a slash or other capitals, is one row
    const merged = applied(SET, { kind: 'jira', site: 'https://TEOB.atlassian.net/', keys: 'mem ops' });
    expect(merged).toMatchObject({ list: 'jira', index: 0, merged: true });
    expect(merged.settings.jira).toEqual([{ site: 'https://teob.atlassian.net', projects: ['MCR', 'MEM', 'OPS'] }]);

    const repo = applied(SET, { kind: 'gitlab', folder: ' /work/new ', url: ' https://gitlab.com/g/p ' });
    expect(repo).toMatchObject({ list: 'repos', index: 2 });
    expect(repo.settings.repos[2]).toEqual({ folder: '/work/new', kind: 'gitlab', url: 'https://gitlab.com/g/p' });
    const edited = applied(SET, { kind: 'gitlab', folder: '/work/agent-mcr', url: 'https://gitlab.com/g/p' }, refOf(SET, 'repos', 0));
    expect(edited.index).toBe(0);
    expect(edited.settings.repos.map(r => r.kind)).toEqual(['gitlab', 'gitlab']);
    const keys = applied(SET, { kind: 'jira', site: 'https://teob.atlassian.net', keys: 'MCR' }, refOf(SET, 'jira', 0));
    expect(keys.settings.jira).toEqual([{ site: 'https://teob.atlassian.net', projects: ['MCR'] }]);
    // One site is one host in any case; below it a path is another site when a letter's case differs
    const paths: ReferenceSettings = { jira: [{ site: 'https://jira.example.com/Team', projects: ['MCR'] }], repos: [] };
    expect(applied(paths, { kind: 'jira', site: 'https://JIRA.example.com/Team/', keys: 'OPS' }).merged).toBe(true);
    const apart = applied(paths, { kind: 'jira', site: 'https://jira.example.com/team', keys: 'OPS' });
    expect([apart.merged, apart.settings.jira.length]).toEqual([false, 2]);
    expect(conflicts(apart.settings)).toEqual([]);
    // An entry that went away meanwhile is added, not put over another
    const gone = applied(SET, { kind: 'github', folder: '/work/x', url: 'https://github.com/o/x' }, { list: 'repos', index: 0, entry: { folder: '/work/gone', kind: 'github', url: 'https://github.com/o/gone' } });
    expect(gone.settings.repos.map(r => r.folder)).toEqual(['/work/agent-mcr', '/work/ops', '/work/x']);
    expect(SET.repos).toHaveLength(2);
  });

  it('takes an entry out by what it holds and puts it back where it stood', () => {
    const ref = refOf(SET, 'repos', 0)!;
    expect(ref).toEqual({ list: 'repos', index: 0, entry: SET.repos[0] });
    expect(placeOf(SET, ref)).toBe(0);
    // It moved since the table was drawn: found where it is now
    expect(placeOf({ jira: [], repos: [SET.repos[1], SET.repos[0]] }, ref)).toBe(1);
    // It was changed since: no longer there, and no other entry is taken for it
    expect(placeOf({ jira: [], repos: [{ ...SET.repos[0], kind: 'gitlab' }] }, ref)).toBe(-1);
    // An alias or a default set on another page is a change too
    const plain = { jira: [], repos: [SET.repos[0]] }, named = { jira: [], repos: [{ ...SET.repos[0], alias: 'app', isDefault: true }] };
    for (const now of [{ ...SET.repos[0], alias: 'app' }, { ...SET.repos[0], isDefault: true }]) expect(placeOf({ jira: [], repos: [now] }, refOf(plain, 'repos', 0)!)).toBe(-1);
    for (const now of [{ ...named.repos[0], alias: 'web' }, { ...named.repos[0], isDefault: false }]) expect(placeOf({ jira: [], repos: [now] }, refOf(named, 'repos', 0)!)).toBe(-1);
    expect(placeOf(named, refOf(named, 'repos', 0)!)).toBe(0);
    const out = removed(SET, ref)!;
    expect(out.settings.repos.map(r => r.folder)).toEqual(['/work/ops']);
    expect(restored(out.settings, out.taken)).toEqual(SET);
    expect(restored({ jira: [], repos: [] }, out.taken).repos).toEqual([SET.repos[0]]);
    expect(removed(out.settings, ref)).toBeNull();
    const site = removed(SET, refOf(SET, 'jira', 0)!)!;
    expect(site.settings.jira).toEqual([]);
    expect(restored(site.settings, site.taken)).toEqual(SET);
    expect(refOf(SET, 'jira', 3)).toBeNull();
  });

  it('tells apart two rows of a file made by hand that name the same site or folder', () => {
    const twice: ReferenceSettings = {
      jira: [{ site: 'https://a.example', projects: ['A'] }, { site: 'https://a.example', projects: ['B'] }],
      repos: [{ folder: '/work/a', kind: 'github', url: 'https://github.com/o/a' }, { folder: '/work/a', kind: 'github', url: 'https://github.com/o/a' }],
    };
    expect(placeOf(twice, refOf(twice, 'jira', 1)!)).toBe(1);
    // Two rows that hold the same, letter for letter: the one that was clicked
    expect(placeOf(twice, refOf(twice, 'repos', 1)!)).toBe(1);
    expect(removed(twice, refOf(twice, 'repos', 1)!)!.taken.index).toBe(1);
    expect(applied(twice, { kind: 'jira', site: 'https://b.example', keys: 'B' }, refOf(twice, 'jira', 1)).settings.jira).toEqual([twice.jira[0], { site: 'https://b.example', projects: ['B'] }]);
  });
});

it('warns when an alias collides with a project and shows only unambiguous destinations', () => {
  const settings: ReferenceSettings = { jira: [], repos: [
    { folder: '/work', kind: 'gitlab', url: 'https://gitlab.com/group/api', alias: 'ui' },
    { folder: '/work', kind: 'gitlab', url: 'https://gitlab.com/group/ui', isDefault: true },
  ] };
  expect(conflicts(settings).map(m => m.level)).toEqual(['warn', 'warn']);
  const forms = entries(settings).flatMap(e => e.forms);
  expect(forms.filter(f => f.writes.includes('ui !<n>')).map(f => f.opens)).toEqual([null, null]);
  expect(forms.find(f => f.writes.includes('group/ui!<n>'))?.opens).toBe('https://gitlab.com/group/ui/-/merge_requests/<n>');
});

it('asks for a unique alias only where a project has none, and gives the shared name as the reason', () => {
  const at = (url: string, alias?: string) => ({ folder: '/work', kind: 'gitlab' as const, url, ...(alias ? { alias } : {}) });
  const warned = (...repos: ReferenceSettings['repos']) => conflicts({ jira: [], repos }).filter(m => m.level === 'warn').map(m => m.index);
  const a = 'https://gitlab.com/a/frontend', b = 'https://gitlab.com/b/frontend';
  expect(warned(at(a), at(b))).toEqual([0, 1]);
  expect(warned(at(a, 'one'), at(b))).toEqual([1]);
  expect(warned(at(a, 'one'), at(b, 'two'))).toEqual([]);
  // An alias that repeats the name, or that both have, is not unique
  expect(warned(at(a, 'frontend'), at(b, 'two'))).toEqual([0]);
  expect(new Set(warned(at(a, 'one'), at(b, 'one')))).toEqual(new Set([0, 1]));
  const forms = entries({ jira: [], repos: [at(a, 'one'), at(b, 'two')] }).flatMap(e => e.forms);
  expect(forms.filter(f => !f.opens).map(f => [f.writes[0], f.why])).toEqual(['#', '!', '#', '!'].map(mark => [`frontend ${mark}<n>`, 'several projects in this folder have this name']));
  expect(entries({ jira: [], repos: [{ folder: '/work', kind: 'github', url: 'not an address' }] })[0].forms.every(f => f.why === undefined)).toBe(true);
});

it('says once that a folder with several projects and no default has no bare links (MCR-829)', () => {
  const repo = (name: string, isDefault = false) => ({ folder: '/work', kind: 'gitlab' as const, url: `https://gitlab.com/g/${name}`, ...(isDefault ? { isDefault } : {}) });
  const said = (...repos: ReferenceSettings['repos']) => conflicts({ jira: [], repos }).filter(m => m.text.includes('no default')).map(m => [m.index, m.level]);
  expect(said(repo('a'))).toEqual([]);
  expect(said(repo('a'), { ...repo('b'), folder: '/other' })).toEqual([]);
  expect(said(repo('a'), repo('b'), repo('c'))).toEqual([[2, 'note']]);
  expect(said(repo('a', true), repo('b'))).toEqual([]);
});
