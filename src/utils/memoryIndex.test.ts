// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { checkIndex } from './memoryIndex';
import type { SessionDoc } from './sessionDocs';

const dir = '/home/me/.claude/projects/-work-repo/memory';
const at = (path: string, extra: Partial<SessionDoc> = {}): SessionDoc => ({
  path, kind: 'memory', title: path.split(/[\\/]/).pop()!.replace(/\.md$/, ''), description: null, group: '~/work/repo', scope: 'user',
  modified: 1, unread: false, isNew: false, folder: '/work/repo', ...extra,
});
const note = (name: string) => at(`${dir}/${name}.md`);
const index = note('MEMORY');
const check = (content: string, ...notes: SessionDoc[]) => {
  const { unlisted, missing } = checkIndex(content, index, [index, ...notes]);
  return { unlisted: [...unlisted].map((p) => p.slice(dir.length + 1)), missing };
};

describe('a memory’s index against its notes', () => {
  it('tells the notes no line points to and the lines whose file is not there', () => {
    expect(check('- [Kept](kept.md) — hook\n- [Gone away](gone.md) — hook\n', note('kept'), note('lost')))
      .toEqual({ unlisted: ['lost.md'], missing: [{ title: 'Gone away', file: 'gone.md' }] });
    expect(check('', note('lost'))).toEqual({ unlisted: ['lost.md'], missing: [] });
    // One file named by two lines is told once
    expect(check('- [A](gone.md)\n- [B](./gone.md)\n').missing).toEqual([{ title: 'A', file: 'gone.md' }]);
  });

  it('takes a link as the reader does: nested, with marks in its title, encoded, in brackets, with a title, by reference or by [[name]]', () => {
    const lines = [
      '- [The `code` [one]](a.md) — hook', '    - [Nested](sub/b.md)', '- [Encoded](two%20words.md)', '- [Bracketed](<c# rules.md>)',
      '- [Titled](d.md "why")', '- [Part](e.md#why)', '- [By name][f]', '- [[g]]', '', '[f]: f.md',
    ].join('\n');
    expect(check(lines, ...['a', 'sub/b', 'two words', 'c# rules', 'd', 'e', 'f', 'g'].map(note))).toEqual({ unlisted: [], missing: [] });
  });

  it('takes a name written with a raw # or ? whole when a note has it, else as the file before the anchor', () => {
    expect(check('- [C#](c#-rules.md)\n- [Why](why?.md)\n- [One](#1.md)\n', note('c#-rules'), note('why?'), note('#1'))).toEqual({ unlisted: [], missing: [] });
    expect(check('- [Part](note.md#section)\n- [Query](other.md?x=1)\n- [Lost](gone.md#section)\n', note('note'), note('other')))
      .toEqual({ unlisted: [], missing: [{ title: 'Lost', file: 'gone.md' }] });
    // Neither way of reading it names a file outside the memory folder
    expect(check('- [x](../c#-rules.md)\n- [y](../gone.md#part)\n- [z](?q=gone.md)\n').missing).toEqual([]);
  });

  it('finds an index of a folder below, and leaves one no line points to alone', () => {
    const nested = note('archive/MEMORY');
    expect(check('- [Archive](archive/MEMORY.md)\n- [Gone](old/MEMORY.md)\n', nested)).toEqual({ unlisted: [], missing: [{ title: 'Gone', file: 'old/MEMORY.md' }] });
    expect(check('', nested)).toEqual({ unlisted: [], missing: [] });
  });

  it('counts no code, and judges no link that leads elsewhere or to what the scan does not list', () => {
    expect(check('`[Kept](kept.md)`\n\n```\n[Gone](gone.md)\n```\n', note('kept'))).toEqual({ unlisted: ['kept.md'], missing: [] });
    const elsewhere = ['https://example.com/x.md', 'mailto:a@example.com', '#part', '../other.md', '/work/repo/CLAUDE.md', '~/notes/plan.md', 'data.json', 'a/b/c/deep.md', '.hidden.md', 'MEMORY.md'];
    expect(check(elsewhere.map((to) => `- [x](${to})`).join('\n'))).toEqual({ unlisted: [], missing: [] });
  });

  it('knows a file under another spelling, and a folder written with backslashes', () => {
    expect(check('- [Kept](Kept.md)\n- [Café](cafe\u0301.md)\n', note('kept'), note('caf\u00e9'))).toEqual({ unlisted: [], missing: [] });
    const win = 'C:\\Users\\me\\.claude\\projects\\p\\memory';
    const found = checkIndex('- [Kept](kept.md)\n- [Gone](gone.md)\n', at(`${win}\\MEMORY.md`), [at(`${win}\\kept.md`), at(`${win}\\lost.md`)]);
    expect([...found.unlisted]).toEqual([`${win}\\lost.md`]);
    expect(found.missing).toEqual([{ title: 'Gone', file: 'gone.md' }]);
  });
});
