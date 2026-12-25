import { describe, expect, it } from 'vitest';
import type { AgentEntry } from '@lambda-house/agents';
import { parseMarkdown, resolveLinkPath } from '@lambda-house/reader';
import { byKind, documentsOf, inFolder, isFolderIndex, isMemoryIndex, memoryOf, memoryTypeLabel, noteLinks, noteSession, placeOf, sessionDocuments, type SessionDoc } from './sessionDocs';

const entry = (path: string, extra: Partial<AgentEntry> = {}): AgentEntry => ({
  path, kind: 'instructions', title: path.split(/[\\/]/).pop()!, description: null, group: 'Claude Code', scope: 'project',
  modified: 1, unread: false, isNew: false, folder: null, ...extra,
});

describe('a session’s agent documents', () => {
  const folder = '/work/repo';
  const mine = [
    entry('/work/repo/CLAUDE.md', { folder: '/work/repo' }),
    entry('/work/repo/wt/x/AGENTS.md', { folder: '/work/repo/wt/x' }),
    // A Claude memory lies under ~/.claude but is about the project
    entry('/home/me/.claude/projects/-work-repo/memory/MEMORY.md', { kind: 'memory', scope: 'user', folder: '/work/repo' }),
    // A file inside the folder, whatever the backend put in its folder (its own .claude is not an agent's home)
    entry('/work/repo/.claude/skills/ship/SKILL.md', { kind: 'skill', folder: null }),
  ];
  const others = [
    entry('/home/me/.claude/CLAUDE.md', { scope: 'user' }),
    entry('/work/repo2/CLAUDE.md', { folder: '/work/repo2' }),
    entry('/work/CLAUDE.md', { folder: '/work' }),
  ];

  it('are those of its folder and the folders below it, never the agents’ own, a folder above or one that only starts the same', () => {
    expect(sessionDocuments([...others, ...mine], folder)).toEqual(mine);
    expect(sessionDocuments(mine, '')).toEqual([]);
  });

  it('are followed by the agents’ own, which every session reads, and no other project’s', () => {
    const plugin = entry('/home/me/.claude/plugins/x/skills/y/SKILL.md', { kind: 'skill', scope: 'plugin' });
    const docs = documentsOf([...others, plugin, ...mine], folder);
    expect(docs.folder).toEqual(mine);
    expect(docs.own).toEqual([others[0], plugin]);
    expect(docs.home).toBe(false);
  });

  it('in the home folder, or above it, are only what is about that folder: the agents’ own stay theirs, the projects below it others’', () => {
    const homeMemory = entry('/home/me/.claude/projects/-home-me/memory/MEMORY.md', { kind: 'memory', scope: 'user', folder: '/home/me' });
    const codex = entry('/home/me/.codex/AGENTS.md', { group: 'Codex', scope: 'user' });
    const all = [...others, ...mine, homeMemory, codex];
    for (const home of ['/home/me', '/home/me/', '/home']) {
      const docs = documentsOf(all, home);
      expect(docs.home).toBe(true);
      expect(docs.folder).toEqual(home === '/home' ? [] : [homeMemory]);
      expect(docs.own).toEqual([others[0], codex]);
    }
    // A project below home is not home
    expect(documentsOf(all, '/home/me/work').home).toBe(false);
  });

  it('never take in a memory whose project the backend could not tell, as the folder’s or as the agents’ own', () => {
    const unknown = entry('/home/me/.claude/projects/-home-me-Documents-gone/memory/MEMORY.md', { kind: 'memory', scope: 'user', folder: null });
    for (const at of [folder, '/home/me', '/home/me/.claude']) {
      const docs = documentsOf([...others, ...mine, unknown], at, '/home/me');
      expect(docs.folder).not.toContain(unknown);
      expect(docs.own).not.toContain(unknown);
    }
  });

  it('inside ~/.claude list no project’s memory as the folder’s: the agents’ files count only by the folder the backend names', () => {
    const other = entry('/home/me/.claude/projects/-work-other/memory/MEMORY.md', { kind: 'memory', scope: 'user', folder: '/work/other' });
    const skill = entry('/home/me/.claude/skills/ship/SKILL.md', { kind: 'skill', scope: 'user' });
    for (const at of ['/home/me/.claude', '/home/me/.claude/projects']) {
      const docs = documentsOf([...others, ...mine, other, skill], at, '/home/me');
      expect(docs.home).toBe(false);
      expect(docs.folder).toEqual([]);
      expect(docs.own).toEqual([others[0], skill]);
    }
  });

  it('tell the home folder by itself when it is known, also with no agents’ file found in it', () => {
    const below = entry('/home/me/work/x/CLAUDE.md', { folder: '/home/me/work/x' });
    const belowMemory = entry('/home/me/.claude/projects/-home-me-work-x/memory/MEMORY.md', { kind: 'memory', scope: 'user', folder: '/home/me/work/x' });
    // Codex only, with nothing in ~/.codex: no file tells it apart, the home folder does
    expect(documentsOf([below], '/home/me').home).toBe(false);
    for (const at of ['/home/me', '/home']) {
      expect(documentsOf([below], at, '/home/me')).toEqual({ folder: [], own: [], home: true });
      expect(documentsOf([below, belowMemory], at, '/home/me')).toEqual({ folder: [], own: [], home: true });
    }
    expect(documentsOf([below, belowMemory], '/home/me/work', '/home/me')).toEqual({ folder: [below, belowMemory], own: [], home: false });
  });

  it('are told by whole folder names, with either separator', () => {
    expect(inFolder('C:\\work\\repo\\CLAUDE.md', 'C:\\work\\repo')).toBe(true);
    expect(inFolder('C:\\work\\repo', 'C:/work/repo/')).toBe(true);
    expect(inFolder('/work/repository/CLAUDE.md', '/work/repo')).toBe(false);
  });

  it('are listed by kind in the agents’ order, and named from the folder when they lie in it', () => {
    expect(byKind(mine).map(s => [s.label, s.entries.length])).toEqual([['Instructions', 2], ['Memory', 1], ['Skills', 1]]);
    expect(placeOf('/work/repo/wt/x/AGENTS.md', folder)).toBe('wt/x/AGENTS.md');
    expect(placeOf('/home/me/.claude/projects/-work-repo/memory/MEMORY.md', folder)).toBe('/home/me/.claude/projects/-work-repo/memory/MEMORY.md');
  });

  // Qwen Code (MCR-287): the same rules, its own places
  it('a Qwen memory is about the project the backend names, and one it could not tell is shown nowhere', () => {
    const qwenMemory = entry('/home/me/.qwen/projects/-work-repo/memory/MEMORY.md', { kind: 'memory', scope: 'user', group: '~/work/repo', folder: '/work/repo' });
    const otherProject = entry('/home/me/.qwen/projects/-work-other/memory/project/note.md', { kind: 'memory', scope: 'user', group: '~/work/other', folder: '/work/other' });
    const unknown = entry('/home/me/.qwen/projects/-home-me-Documents-gone/memory/MEMORY.md', { kind: 'memory', scope: 'user', folder: null });
    const docs = documentsOf([...others, ...mine, qwenMemory, otherProject, unknown], folder, '/home/me');
    expect(docs.folder).toContain(qwenMemory);
    expect(docs.folder).not.toContain(otherProject);
    expect(docs.folder).not.toContain(unknown);
    expect(docs.own).not.toContain(unknown);
    // Another project's session never sees this project's memory
    const elsewhere = documentsOf([qwenMemory, otherProject], '/work/other', '/home/me');
    expect(elsewhere.folder).toEqual([otherProject]);
  });

  it('Qwen Code’s own instructions and skills are the agents’ own, and a session inside ~/.qwen lists no project’s memory', () => {
    const qwenOwn = entry('/home/me/.qwen/QWEN.md', { scope: 'user', group: 'Qwen Code' });
    const qwenSkill = entry('/home/me/.qwen/skills/ship/SKILL.md', { kind: 'skill', scope: 'user', group: 'Qwen Code' });
    const projectMemory = entry('/home/me/.qwen/projects/-work-repo/memory/MEMORY.md', { kind: 'memory', scope: 'user', folder: '/work/repo' });
    const docs = documentsOf([...others, ...mine, qwenOwn, qwenSkill, projectMemory], folder, '/home/me');
    expect(docs.own).toEqual([others[0], qwenOwn, qwenSkill]);
    for (const at of ['/home/me/.qwen', '/home/me/.qwen/projects']) {
      const inside = documentsOf([qwenOwn, qwenSkill, projectMemory], at, '/home/me');
      expect(inside.folder).toEqual([]);
      expect(inside.own).toEqual([qwenOwn, qwenSkill]);
    }
    // With no home folder known, a Qwen file tells the home folder apart too
    expect(documentsOf([qwenOwn], '/home/me').home).toBe(true);
  });
});

// MCR-462: Claude Code's memory notes
describe('a session’s memory', () => {
  const dir = '/home/me/.claude/projects/-work-repo/memory';
  const note = (name: string, extra: Partial<SessionDoc> = {}): SessionDoc => ({
    path: `${dir}/${name}.md`, kind: 'memory', title: name, description: null, group: '~/work/repo', scope: 'user',
    modified: 1, unread: false, isNew: false, folder: '/work/repo', ...extra,
  });
  const index = note('MEMORY', { modified: 9 });
  const notes = [
    note('old-feedback', { memoryType: 'feedback', modified: 2 }),
    index,
    note('a-reference', { memoryType: 'reference', modified: 5 }),
    note('new-feedback', { memoryType: 'feedback', modified: 7 }),
    note('who', { memoryType: 'user', modified: 3 }),
    note('plain', { modified: 4 }),
    note('odd', { memoryType: 'diary', modified: 6 }),
  ];

  it('of the repository’s main work tree is listed in a work tree and a subfolder the backend names, and nowhere else', () => {
    const tree = '/work/repo/.claude/wt/fix';
    const shared = notes.map(n => ({ ...n, sharedWith: [tree, '/work/repo/src'] }));
    const claudeMd = { ...note('x'), path: `${tree}/CLAUDE.md`, kind: 'instructions' as const, scope: 'project' as const, folder: tree };
    // Not a memory: naming a folder shares nothing
    const plan = { ...note('plan'), path: '/work/repo/docs/PLAN.md', kind: 'plan' as const, scope: 'project' as const, sharedWith: [tree] };
    for (const at of [tree, `${tree}/`, '/work/repo/src']) expect(documentsOf([...shared, claudeMd, plan], at, '/home/me').folder).toEqual(at === '/work/repo/src' ? shared : [...shared, claudeMd]);
    // Without the backend's word a folder above stays out, as before; so does a work tree it did not name
    expect(documentsOf([...notes, claudeMd], tree, '/home/me').folder).toEqual([claudeMd]);
    expect(documentsOf(shared, '/work/repo/.claude/wt/other', '/home/me').folder).toEqual([]);
    expect(documentsOf(shared, '/work/repository', '/home/me').folder).toEqual([]);
    expect(memoryOf(shared, tree).map(s => s.reads)).toEqual(['shared']);
  });

  it('has its index apart and its notes by type, newest first, the ones that say no type last', () => {
    const [store, ...rest] = memoryOf(notes, '/work/repo');
    expect(rest).toEqual([]);
    expect(store).toMatchObject({ dir, agent: 'Claude Code', about: '~/work/repo', reads: 'own', index, count: 6 });
    expect(store.groups.map(g => [g.label, g.entries.map(e => e.title)])).toEqual([
      ['Feedback', ['new-feedback', 'old-feedback']], ['Reference', ['a-reference']], ['User', ['who']], ['Other notes', ['odd', 'plain']],
    ]);
    expect(isMemoryIndex(index)).toBe(true);
    expect(isMemoryIndex(notes[0])).toBe(false);
    expect(isMemoryIndex({ ...index, kind: 'instructions' })).toBe(false);
    expect([memoryTypeLabel(notes[0]), memoryTypeLabel(notes[5]), memoryTypeLabel(notes[6])]).toEqual(['Feedback', '', '']);
  });

  it('is one list for each memory folder: the folder’s own, then those of folders below it, each agent’s apart', () => {
    const below = note('n', { path: '/home/me/.claude/projects/-work-repo-sub/memory/deep/n.md', group: '~/work/repo/sub', folder: '/work/repo/sub', memoryType: 'project' });
    const qwen = note('q', { path: 'C:\\Users\\me\\.qwen\\projects\\c--work-repo\\memory\\q.md', folder: '/work/repo' });
    const stores = memoryOf([below, qwen, ...notes, entryOf('/work/repo/CLAUDE.md')], '/work/repo');
    expect(stores.map(s => [s.agent, s.about, s.reads, s.count])).toEqual([['Qwen Code', '~/work/repo', 'own', 1], ['Claude Code', '~/work/repo', 'own', 6], ['Claude Code', '~/work/repo/sub', 'below', 1]]);
    expect(stores[2].dir).toBe('/home/me/.claude/projects/-work-repo-sub/memory');
    expect(memoryOf([], '/work/repo')).toEqual([]);
  });

  it('names other notes as [[name]]: links to the note of that name or file, text where there is none or in code', () => {
    const titled = note('fresh-validator', { title: 'Fresh validator per round' });
    const spaced = note('two words');
    const deep = note('x', { path: `${dir}/sub/deep.md`, title: 'deep' });
    const elsewhere = note('a-reference', { path: '/home/me/.claude/projects/-work-other/memory/elsewhere.md', title: 'elsewhere' });
    const all = [...notes, titled, spaced, deep, elsewhere];
    const from = notes[0];
    expect(noteLinks('See [[a-reference]] and [[ who ]].', from, all)).toBe('See [a-reference](<a-reference.md>) and [who](<who.md>).');
    // By the note's name first, then by its file's; a name with a space; a note in a folder below, and back from it
    expect(noteLinks('[[Fresh validator per round]] [[fresh-validator]] [[two words]] [[deep]]', from, all))
      .toBe('[Fresh validator per round](<fresh-validator.md>) [fresh-validator](<fresh-validator.md>) [two words](<two words.md>) [deep](<sub/deep.md>)');
    expect(noteLinks('Up: [[who]]', deep, all)).toBe('Up: [who](<../who.md>)');
    // A note not written yet, another project's, the index's own lines and plain brackets stay as written
    for (const text of ['[[not-written-yet]]', '[[elsewhere]]', '- [Title](who.md) — hook', '[[]] [[a|b]] [a-reference]', 'no links at all']) expect(noteLinks(text, from, all)).toBe(text);
    // Code is not prose
    const code = 'Run `echo [[who]]` then [[who]]\n\n```sh\n[[ -f who ]] && echo [[who]]\n```\n\n    [[who]]\n\n~~~\n[[who]]\n```\n[[who]]\n~~~\n[[who]]';
    expect(noteLinks(code, from, all)).toBe('Run `echo [[who]]` then [who](<who.md>)\n\n```sh\n[[ -f who ]] && echo [[who]]\n```\n\n    [[who]]\n\n~~~\n[[who]]\n```\n[[who]]\n~~~\n[who](<who.md>)');
    // A fence closes at a line of its character no shorter than it, with nothing after it
    for (const text of ['````\n```\n[[who]]\n````', '```\n``` not a close\n[[who]]\n```', '~~~~\n~~~\n[[who]]\n~~~~', '```\r\n[[who]]\r\n```\r'])
      expect(noteLinks(text, from, all)).toBe(text);
    expect(noteLinks('```\n[[who]]\n````\n[[who]]', from, all)).toBe('```\n[[who]]\n````\n[who](<who.md>)');
    // A run of backticks in its info string makes no fence
    expect(noteLinks('``` a ` b\n[[who]]', from, all)).toBe('``` a ` b\n[who](<who.md>)');
    // A code span ends at a run of the same length; a run nothing closes is text
    for (const text of ['``a`[[who]]``', '`` [[who]] ` ``', '```x``[[who]]```']) expect(noteLinks(text, from, all)).toBe(text);
    expect(noteLinks('`a` [[who]] ``b`` [[who]]', from, all)).toBe('`a` [who](<who.md>) ``b`` [who](<who.md>)');
    expect(noteLinks('`` [[who]]', from, all)).toBe('`` [who](<who.md>)');
    // The label is the name as written, its punctuation escaped: a trailing backslash or bracket cannot break the link
    expect(noteLinks('[[a_b*]] [[odd\\]]', from, [...all, note('a_b*'), note('odd', { title: 'odd\\' })])).toBe('[a\\_b\\*](<a_b*.md>) [odd\\\\](<odd.md>)');
    expect(noteLinks('[[CLAUDE]]', from, [...all, entryOf('/work/repo/CLAUDE.md')])).toBe('[[CLAUDE]]');
  });

  // MCR-471: the scan lists `Archive/` before `MEMORY.md`
  it('has the index of the folder itself, not one of a folder below it', () => {
    const below = note('Archive/MEMORY');
    expect(memoryOf([below, index, note('who')], '/work/repo')[0]).toMatchObject({ dir, index, below: [below], count: 1 });
    expect(memoryOf([below], '/work/repo')[0]).toMatchObject({ dir, index: null, below: [below], count: 0 });
    expect([index, below, note('who'), { ...index, kind: 'instructions' as const }].map(isFolderIndex)).toEqual([true, false, false, false]);
  });

  // MCR-492: a link's `#` starts a fragment and its `?` a query, and `%23` is read as `#`
  it('a name with #, ? or % leads to its own note, not to one with the name cut short', () => {
    const from = note('a-note');
    for (const name of ['c# rules', 'why?', '100%', 'a%23b', 'a#b']) {
      const all = [from, note(name), note('c'), note('why'), note('a')];
      const href = /href="([^"]*)"/.exec(parseMarkdown(noteLinks(`[[${name}]]`, from, all)))?.[1] ?? '';
      expect(resolveLinkPath(href, from.path)).toBe(note(name).path);
    }
  });

  it('says which session wrote a note, from its frontmatter alone', () => {
    const text = '---\nname: n\ndescription: "d"\nmetadata:\n  node_type: memory\n  type: feedback\n  originSessionId: 5eaddc54-1ac0-4bd1-a600-6dc361236314\n  modified: 2026-12-06T20:48:57.264Z\n---\n\nBody\n';
    expect(noteSession(text)).toBe('5eaddc54-1ac0-4bd1-a600-6dc361236314');
    expect(noteSession(text.replace(/\n/g, '\r\n'))).toBe('5eaddc54-1ac0-4bd1-a600-6dc361236314');
    expect(noteSession('---\nname: n\n---\n\n  originSessionId: in-the-text\n')).toBe('');
    expect(noteSession('  originSessionId: no-frontmatter\n')).toBe('');
    expect(noteSession('---\nmetadata:\n  originSessionId: <script>\n---\n')).toBe('');
  });
});

function entryOf(path: string): SessionDoc {
  return { path, kind: 'instructions', title: path.split('/').pop()!, description: null, group: 'Claude Code', scope: 'project', modified: 1, unread: false, isNew: false, folder: '/work/repo' };
}
