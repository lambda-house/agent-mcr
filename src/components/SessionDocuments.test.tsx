// @vitest-environment happy-dom
import { act, startTransition, Suspense, use } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createReaderStore, ReaderProvider, type Reader } from '@lambda-house/reader';
import type { AgentEntry } from '@lambda-house/agents';
import SessionDocuments, { DocumentsPane } from './SessionDocuments';
import type { SessionDoc } from '../utils/sessionDocs';
import { agents, useAgentsShown } from '../agents';
import { changesApi } from '../utils/changes';
import { enableAgentWorkspace } from '../utils/tauri';

vi.mock('../utils/tauri', () => ({
  isTauri: () => true,
  getAgentWorkspace: vi.fn(), enableAgentWorkspace: vi.fn(), disableAgentWorkspace: vi.fn(),
  markRead: vi.fn(async () => {}), readSnapshot: vi.fn(async () => null), onAgentFilesChanged: vi.fn(async () => () => {}),
  homeFolder: vi.fn(async () => '/home/me'),
}));
vi.mock('../utils/agent', () => ({ formatAge: () => 'just now' }));
vi.mock('../utils/changes', async importOriginal => ({ ...await importOriginal<object>(), changesApi: { read: vi.fn() } }));

const entry = (path: string, extra: Partial<AgentEntry> = {}): AgentEntry => ({
  path, kind: 'instructions', title: path.split('/').pop()!, description: null, group: 'Claude Code', scope: 'project',
  modified: 1, unread: false, isNew: false, folder: '/work/repo', ...extra,
});
const ENTRIES = [
  entry('/home/me/.claude/CLAUDE.md', { title: 'My CLAUDE.md', scope: 'user', folder: null }),
  entry('/work/other/CLAUDE.md', { title: 'Other CLAUDE.md', folder: '/work/other' }),
  entry('/work/repo/CLAUDE.md', { title: 'CLAUDE.md' }),
  entry('/work/repo/docs/PLAN.md', { kind: 'plan', title: 'Plan', unread: true }),
  entry('/work/repo/.claude/skills/ship/SKILL.md', { kind: 'skill', title: 'ship', description: 'Ship a change', isNew: true, unread: true }),
];
const FILES: Record<string, string> = {
  '/work/repo/CLAUDE.md': '# Repo rules\n\nSee [the plan](docs/PLAN.md), [elsewhere](../other/CLAUDE.md) and [the site](https://example.com/x).\n',
  '/work/repo/docs/PLAN.md': '# The plan\n\nStep one.\n',
};

function fakeReader(): Reader {
  return {
    store: createReaderStore({ storage: null, name: 'test' }),
    host: {
      readFile: vi.fn(async (path: string) => FILES[path] ?? `# ${path}`),
      writeFile: vi.fn(async () => {}), saveAs: vi.fn(async () => {}), openPath: vi.fn(async () => {}),
      followLocalLink: vi.fn(async () => 'open' as const), openExternal: vi.fn(async () => {}),
    },
  };
}

let root: Root; let host: HTMLDivElement; let reader: Reader;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const render = (node: React.ReactNode) => act(async () => root.render(<ReaderProvider reader={reader}>{node}</ReaderProvider>));
/** The titles listed, in `group` ('This folder', 'The agents’ own') or in the whole tab */
const titles = (group?: string) => [...(group ? host.querySelector(`[role="group"][aria-label="${group}"]`)?.querySelectorAll('.hs-docs-list .hs-stats-name') ?? [] : host.querySelectorAll('.hs-docs-list .hs-stats-name'))].map(n => n.textContent);
const open = async (title: string) => { await act(async () => [...host.querySelectorAll<HTMLButtonElement>('.hs-docs-list button')].find(b => b.textContent?.includes(title))!.click()); await flush(); };
const click = async (text: string) => { await act(async () => [...host.querySelectorAll<HTMLAnchorElement>('.markdown-body a')].find(a => a.textContent === text)!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }))); await flush(); };

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  agents.store.setState({ enabled: true, entries: ENTRIES, folders: ['/work/repo', '/work/other'], watching: true });
  reader = fakeReader();
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

describe('A session’s agent documents', () => {
  it('lists its folder’s documents, by kind, with what changed since they were read, then the agents’ own, and no other folder’s', async () => {
    await render(<SessionDocuments folder="/work/repo" active/>); await flush();
    const folder = host.querySelector('[role="group"][aria-label="This folder"]')!;
    expect([...folder.querySelectorAll('section h4')].map(h => h.textContent)).toEqual(['Instructions · 1', 'Plans · 1 new · 1', 'Skills · 1 new · 1']);
    expect(titles('This folder')).toEqual(['CLAUDE.md', 'Plan', 'ship']);
    expect(titles('The agents’ own')).toEqual(['My CLAUDE.md']);
    expect(titles()).not.toContain('Other CLAUDE.md');
    expect(host.textContent).toContain('Ship a change');
    expect([...host.querySelectorAll('.hs-docs-status')].map(s => s.textContent)).toEqual(['Changed', 'New']);
    expect(host.querySelector<HTMLButtonElement>('.hs-docs-list button')!.title).toBe('CLAUDE.md');
    // Where reading them is turned off
    expect(host.textContent).toContain('stop in Settings → Session access');
    expect(host.textContent).toContain('Kept in the agents’ own folders');
    expect(host.textContent).not.toContain('Read by every session');
  });

  it('in the home folder lists the agents’ own as theirs, and no project below it as the folder’s', async () => {
    agents.store.setState({ entries: [...ENTRIES, entry('/home/me/.claude/projects/-home-me/memory/MEMORY.md', { kind: 'memory', title: 'Home memory', scope: 'user', folder: '/home/me' })] });
    await render(<SessionDocuments folder="/home/me" active/>); await flush();
    expect(titles('Memory')).toEqual(['Index (MEMORY.md)']);
    expect(titles('This folder')).toEqual([]);
    expect(titles('The agents’ own')).toEqual(['My CLAUDE.md']);
    expect(host.textContent).toContain('This folder holds your home folder');
  });

  it('has them watched while it is on screen, and only then', async () => {
    await render(<SessionDocuments folder="/work/repo" active={false}/>); await flush();
    expect(useAgentsShown.getState().shown).toBe(0);
    await render(<SessionDocuments folder="/work/repo" active/>); await flush();
    expect(useAgentsShown.getState().shown).toBe(1);
    await act(async () => root.render(<ReaderProvider reader={reader}>{null}</ReaderProvider>));
    expect(useAgentsShown.getState().shown).toBe(0);
  });

  it('says so when the folder has none', async () => {
    await render(<SessionDocuments folder="/work/empty" active/>); await flush();
    expect(titles('This folder')).toEqual([]);
    expect(host.textContent).toContain('No agent documents in this folder');
    expect(titles('Memory')).toEqual([]);
    expect(host.querySelector('[role="group"][aria-label="Memory"]')?.textContent).toContain('No memory notes for this folder yet');
  });

  it('asks before reading them, through the backend’s own question, and says where it is turned off', async () => {
    agents.store.setState({ enabled: false, entries: [] });
    vi.mocked(enableAgentWorkspace).mockResolvedValue(false);
    await render(<SessionDocuments folder="/work/repo" active/>); await flush();
    expect(titles()).toEqual([]);
    expect(host.textContent).toContain('turn it off again in Settings → Session access');
    await act(async () => [...host.querySelectorAll('button')].find(b => b.textContent === 'Show agent documents')!.click()); await flush();
    expect(enableAgentWorkspace).toHaveBeenCalledTimes(1);
  });

  it('shows one, follows its links to the folder’s other documents and the web, and goes back to the list', async () => {
    await render(<SessionDocuments folder="/work/repo" active/>); await flush();
    await open('CLAUDE.md');
    expect(reader.host.readFile).toHaveBeenCalledWith('/work/repo/CLAUDE.md');
    expect(host.querySelector('.markdown-body h1')?.textContent).toContain('Repo rules');
    // Another folder's document is not opened here
    await click('elsewhere');
    expect(host.textContent).toContain('is not one of these agent documents');
    expect(host.querySelector('.markdown-body h1')?.textContent).toContain('Repo rules');
    // The browser opens web links; the window never navigates
    await click('the site');
    expect(reader.host.openExternal).toHaveBeenCalledWith('https://example.com/x');
    // One of the folder's own opens in its place
    await click('the plan');
    expect(host.querySelector('.markdown-body h1')?.textContent).toContain('The plan');
    expect(host.querySelector('.hs-docs-place')?.textContent).toBe('docs/PLAN.md');
    await act(async () => host.querySelector<HTMLButtonElement>('[aria-label="Back to the agent documents"]')!.click()); await flush();
    expect(titles('This folder')).toEqual(['CLAUDE.md', 'Plan', 'ship']);
  });

  it('goes back to the list when the shown document leaves the scan, and stays there when it comes back', async () => {
    await render(<SessionDocuments folder="/work/repo" active/>); await flush();
    await open('Plan');
    expect(host.querySelector('.markdown-body h1')?.textContent).toContain('The plan');
    await act(async () => agents.store.setState({ entries: ENTRIES.filter(e => e.title !== 'Plan') })); await flush();
    expect(host.querySelector('.markdown-body')).toBeNull();
    await act(async () => agents.store.setState({ entries: ENTRIES })); await flush();
    expect(host.querySelector('.markdown-body')).toBeNull();
    expect(titles('This folder')).toEqual(['CLAUDE.md', 'Plan', 'ship']);
  });

  it('opens an agents’ own document and follows a link from the folder’s to it', async () => {
    FILES['/work/repo/docs/PLAN.md'] = '# The plan\n\nAs [my rules](/home/me/.claude/CLAUDE.md) say.\n';
    await render(<SessionDocuments folder="/work/repo" active/>); await flush();
    await open('Plan');
    await click('my rules');
    expect(reader.host.readFile).toHaveBeenCalledWith('/home/me/.claude/CLAUDE.md');
    expect(host.querySelector('.hs-docs-view strong')?.textContent).toBe('My CLAUDE.md');
    FILES['/work/repo/docs/PLAN.md'] = '# The plan\n\nStep one.\n';
  });

  // MCR-462: memory first, as Claude Code keeps it
  describe('memory', () => {
    const dir = '/home/me/.claude/projects/-work-repo/memory';
    const note = (name: string, extra: Partial<SessionDoc> = {}): SessionDoc => entry(`${dir}/${name}.md`, { kind: 'memory', title: name, scope: 'user', group: '~/work/repo', ...extra });
    const NOTES = [
      note('links-not-hashes', { memoryType: 'feedback', description: 'Write keys as links', modified: 3, unread: true }),
      note('MEMORY', { modified: 9 }),
      note('one-list', { memoryType: 'reference', description: 'Jira "To Do" often means built', modified: 5 }),
      note('fresh-validator', { memoryType: 'feedback', description: 'A new validator each round', modified: 7 }),
    ];
    const text = (body: string, type = 'feedback') => `---\nname: n\ndescription: "d"\nmetadata:\n  type: ${type}\n  originSessionId: c23eeac3-eb29-4bc9-a9ae-efe95dde4229\n---\n\n${body}\n`;
    beforeEach(() => {
      Object.assign(FILES, {
        [`${dir}/MEMORY.md`]: '- [Links, not hashes](links-not-hashes.md) — keys as links\n- [One list](one-list.md) — the one list\n- [Fresh validator](fresh-validator.md) — each round\n',
        [`${dir}/links-not-hashes.md`]: text('Write links. See [[one-list]] and [[not-written-yet]], not `[[one-list]]`.'),
        [`${dir}/one-list.md`]: text('MCR-417 holds every check.', 'reference'),
      });
      agents.store.setState({ entries: [...ENTRIES, ...NOTES] });
    });
    const memory = () => host.querySelector('[role="group"][aria-label="Memory"]')!;
    const folds = () => [...memory().querySelectorAll<HTMLButtonElement>('.hs-docs-fold')];
    const fold = (label: string) => act(async () => folds().find(f => f.textContent?.includes(label))!.click());

    it('comes first: the index, then the new and changed notes, then the read ones folded by type; the folder’s other documents follow', async () => {
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      expect([...host.querySelectorAll('[role="group"]')].map(g => g.getAttribute('aria-label'))).toEqual(['Memory', 'This folder', 'The agents’ own']);
      expect(titles('Memory')).toEqual(['Index (MEMORY.md)', 'links-not-hashes']);
      expect([...memory().querySelectorAll('section h4')].map(h => h.textContent)).toEqual(['New or changed · 1', 'Read before · 2']);
      expect(folds().map(f => [f.textContent, f.getAttribute('aria-expanded')])).toEqual([['Feedback1', 'false'], ['Reference1', 'false']]);
      expect(folds()[0].title).toContain('How you want the agent to work');
      expect([...memory().querySelectorAll('.hs-docs-description')].map(p => p.textContent)).toEqual(['Given to every session of this project: one line per note.', 'Write keys as links']);
      // The row cuts it off where it does not fit, so the tooltip has it whole
      expect([...memory().querySelectorAll<HTMLButtonElement>('.hs-docs-list button')][1].title).toMatch(/^Write keys as links\nChanged · /);
      // The header names the memory
      expect(host.querySelector('.hs-docs-whose')?.textContent).toBe('Claude Code · ~/work/repo');
      // One memory folder, the session's own: nothing to say about whose it is
      expect(memory().querySelector('.hs-stats-note')).toBeNull();
      // Memory is not listed a second time among the folder's documents
      expect(titles('This folder')).toEqual(['CLAUDE.md', 'Plan', 'ship']);
      expect([...host.querySelectorAll('[aria-label="This folder"] section h4')].map(h => h.textContent)).toEqual(['Instructions · 1', 'Plans · 1 new · 1', 'Skills · 1 new · 1']);
    });

    it('lists new and changed notes of every type together, newest first, and says which is which', async () => {
      agents.store.setState({ entries: [...ENTRIES, ...NOTES, note('just-written', { memoryType: 'project', modified: 8, isNew: true, unread: true })] });
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      expect(titles('Memory')).toEqual(['Index (MEMORY.md)', 'just-written', 'links-not-hashes']);
      expect([...memory().querySelectorAll('.hs-docs-status')].map(s => s.textContent)).toEqual(['New', 'Changed']);
      expect([...memory().querySelectorAll('.hs-docs-list button.unread')].map(b => b.classList.contains('changed'))).toEqual([false, true]);
    });

    it('unfolds the read notes of a type, and finds them unfolded after one was opened', async () => {
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      await fold('Reference');
      expect(titles('Memory')).toEqual(['Index (MEMORY.md)', 'links-not-hashes', 'one-list']);
      await open('one-list');
      await act(async () => host.querySelector<HTMLButtonElement>('[aria-label="Back to the agent documents"]')!.click()); await flush();
      expect(titles('Memory')).toEqual(['Index (MEMORY.md)', 'links-not-hashes', 'one-list']);
      await fold('Reference');
      expect(titles('Memory')).toEqual(['Index (MEMORY.md)', 'links-not-hashes']);
    });

    it('with nothing unread has the folds alone, with nothing read no folds', async () => {
      agents.store.setState({ entries: NOTES.map(n => ({ ...n, unread: false })) });
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      expect([...memory().querySelectorAll('section h4')].map(h => h.textContent)).toEqual(['Read before · 3']);
      await act(async () => agents.store.setState({ entries: NOTES.map(n => ({ ...n, unread: true })) })); await flush();
      expect([...memory().querySelectorAll('section h4')].map(h => h.textContent)).toEqual(['New or changed · 3']);
    });

    it('of the main work tree is listed in a work tree the backend names, and says whose it is', async () => {
      agents.store.setState({ entries: [...ENTRIES, ...NOTES.map(n => ({ ...n, sharedWith: ['/work/repo/wt/fix'] }))] });
      await render(<SessionDocuments folder="/work/repo/wt/fix" active/>); await flush();
      expect(titles('Memory')).toEqual(['Index (MEMORY.md)', 'links-not-hashes']);
      expect(host.querySelector('.hs-docs-whose')).toBeNull();
      expect(memory().querySelector('.hs-stats-note')?.textContent).toBe('Claude Code keeps one memory for a repository: these are the notes of its main work tree, ~/work/repo.');
      expect(titles('This folder')).toEqual([]);
      // A work tree the backend did not name lists none
      await render(<SessionDocuments folder="/work/repo/wt/other" active/>); await flush();
      expect(titles('Memory')).toEqual([]);
    });

    it('shows a note with its type, what it is about and the session that wrote it, and opens the notes it names', async () => {
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      await open('links-not-hashes');
      const about = host.querySelector('.hs-docs-about')!;
      expect(about.querySelector('.hs-docs-type')?.textContent).toBe('Feedback');
      expect(about.textContent).toContain('Write keys as links');
      expect(about.textContent).toContain('written by session c23eeac3');
      expect(about.querySelector('code')?.getAttribute('title')).toBe('c23eeac3-eb29-4bc9-a9ae-efe95dde4229');
      // The frontmatter is not text; a name with no note and a name in code stay as written
      const body = host.querySelector('.markdown-body')!;
      expect(body.textContent).not.toContain('originSessionId');
      expect([...body.querySelectorAll('a')].map(a => a.textContent)).toEqual(['one-list']);
      expect(body.textContent).toContain('[[not-written-yet]]');
      expect(body.querySelector('code')?.textContent).toBe('[[one-list]]');
      await click('one-list');
      expect(reader.host.readFile).toHaveBeenCalledWith(`${dir}/one-list.md`);
      expect(host.querySelector('.hs-docs-view strong')?.textContent).toBe('one-list');
      expect(host.querySelector('.hs-docs-type')?.textContent).toBe('Reference');
      expect(host.querySelector('.markdown-body')?.textContent).toContain('MCR-417 holds every check.');
    });

    it('a note whose file did not change since it was read shows no change, though its names became links', async () => {
      // The copy saved at the last read is the file as it was on disk
      const saved: Record<string, string> = { ...FILES };
      const markRead = vi.fn(async () => {});
      reader.host.changes = { useIsTracked: () => true, readSnapshot: vi.fn(async (path: string) => ({ content: saved[path], readAt: 1 })), markRead };
      const notice = () => host.querySelector('.changes-notice');
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      await open('links-not-hashes'); await flush();
      expect([...host.querySelectorAll('.markdown-body a')].map(a => a.textContent)).toEqual(['one-list']);
      expect(notice()).toBeNull();
      expect(markRead).not.toHaveBeenCalled();
      // A line the agent changed since then still shows
      saved[`${dir}/links-not-hashes.md`] = text('Write links. See [[one-list]].');
      await act(async () => host.querySelector<HTMLButtonElement>('[aria-label="Back to the agent documents"]')!.click());
      await open('links-not-hashes'); await flush();
      expect(notice()?.textContent).toContain('1 place changed since you');
    });

    // Review 19499 (P1): a new list from the store made a new changes host, and the reader
    // took each one as leaving the note: it marked the open note read and lost its marks
    it('an open note stays unread and keeps its change marks while the list is updated', async () => {
      const saved: Record<string, string> = { ...FILES, [`${dir}/links-not-hashes.md`]: text('Write links. See [[one-list]].') };
      const markRead = vi.fn(async () => {});
      reader.host.changes = { useIsTracked: () => true, readSnapshot: vi.fn(async (path: string) => ({ content: saved[path], readAt: 1 })), markRead };
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      await open('links-not-hashes'); await flush();
      expect(host.querySelector('.changes-notice')?.textContent).toContain('1 place changed since you');
      // The watcher lists again: new entry objects, the same files
      for (const modified of [4, 5, 6]) {
        await act(async () => agents.store.setState({ entries: [...ENTRIES, ...NOTES.map(n => ({ ...n, modified: n.path.endsWith('one-list.md') ? modified : n.modified }))] }));
        await flush();
      }
      expect(markRead).not.toHaveBeenCalled();
      expect(host.querySelector('.changes-notice')?.textContent).toContain('1 place changed since you');
      // Leaving it still counts as reading it, once
      await act(async () => host.querySelector<HTMLButtonElement>('[aria-label="Back to the agent documents"]')!.click());
      expect(markRead).toHaveBeenCalledTimes(1);
      expect(markRead).toHaveBeenCalledWith([`${dir}/links-not-hashes.md`]);
    });

    // MCR-492: React may render with a new list and drop that render; what it was given never showed
    it('compares with the last read by the list on screen, not by one of a render React dropped', async () => {
      let answer = () => {};
      const kept = new Promise<void>(resolve => { answer = resolve; });
      reader.host.changes = { useIsTracked: () => true, readSnapshot: vi.fn(async (path: string) => { await kept; return { content: FILES[path], readAt: 1 }; }), markRead: vi.fn(async () => {}) };
      // In the other folder the same note is listed without the note it names
      agents.store.setState({ entries: NOTES.map(n => n.title === 'links-not-hashes' ? { ...n, sharedWith: ['/work/other'] } : n) });
      const never = new Promise<void>(() => {});
      const Wait = ({ on }: { on: boolean }) => { if (on) use(never); return null; };
      const page = (folder: string, wait: boolean) => <ReaderProvider reader={reader}><Suspense fallback="waiting"><SessionDocuments folder={folder} active/><Wait on={wait}/></Suspense></ReaderProvider>;
      await act(async () => root.render(page('/work/repo', false))); await flush();
      await open('links-not-hashes'); await flush();
      await act(async () => startTransition(() => root.render(page('/work/other', true)))); await flush();
      expect(host.textContent).not.toContain('waiting');
      await act(async () => answer()); await flush();
      expect([...host.querySelectorAll('.markdown-body a')].map(a => a.textContent)).toEqual(['one-list']);
      expect(host.querySelector('.changes-notice')).toBeNull();
    });

    it('shows the index as what it is, and its lines open their notes', async () => {
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      await open('Index (MEMORY.md)');
      expect(host.querySelector('.hs-docs-view strong')?.textContent).toBe('Index (MEMORY.md)');
      expect(host.querySelector('.hs-docs-about')?.textContent).toBe('Given to every session of this project: one line per note.');
      expect(host.querySelector('.hs-docs-type')).toBeNull();
      await click('Links, not hashes');
      expect(host.querySelector('.hs-docs-view strong')?.textContent).toBe('links-not-hashes');
    });

    // MCR-735: an index of a folder below is given to no session
    it('lists an index of a folder below by its place, and never as the memory’s own', async () => {
      const archive = note('archive/MEMORY', { title: 'MEMORY', description: 'Older notes' });
      FILES[archive.path] = '- [Gone](gone.md) — older\n';
      agents.store.setState({ entries: [archive] });
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      expect(titles('Memory')).toEqual(['archive/MEMORY.md']);
      expect(memory().textContent).not.toContain('only the index');
      await open('archive/MEMORY.md');
      expect(host.querySelector('.hs-docs-view strong')?.textContent).toBe('archive/MEMORY.md');
      expect(host.querySelector('.hs-docs-about')?.textContent).toContain('An index of a folder below: no session is given it by itself.');
      expect(host.querySelector('.hs-docs-about')?.textContent).not.toContain('Given to every session');
      expect(host.querySelector('.hs-docs-missing')).toBeNull();
      await act(async () => agents.store.setState({ entries: [archive, ...NOTES] })); await flush();
      await act(async () => host.querySelector<HTMLButtonElement>('.hs-docs-view button')!.click()); await flush();
      expect(titles('Memory').slice(0, 2)).toEqual(['Index (MEMORY.md)', 'archive/MEMORY.md']);
    });

    it('says that there is only the index when that is all there is', async () => {
      agents.store.setState({ entries: [note('MEMORY')] });
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      expect(titles('Memory')).toEqual(['Index (MEMORY.md)']);
      expect(memory().textContent).toContain('No notes yet: only the index.');
    });

    // MCR-471: a session finds a note only through the index
    describe('against its index', () => {
      const marked = () => [...memory().querySelectorAll('.hs-docs-list button')].filter(b => b.textContent?.includes('not in the index')).map(b => b.querySelector('.hs-stats-name')?.textContent);
      const missing = () => host.querySelector('.hs-docs-missing')?.textContent;

      it('marks the notes no line points to, and says so on a fold that holds one', async () => {
        FILES[`${dir}/MEMORY.md`] = '- [One list](one-list.md) — the one list\n';
        await render(<SessionDocuments folder="/work/repo" active/>); await flush();
        expect(marked()).toEqual(['links-not-hashes']);
        expect([...memory().querySelectorAll<HTMLButtonElement>('.hs-docs-list button')][1].title).toContain('No line of MEMORY.md points to this note');
        expect(folds().map(f => f.textContent)).toEqual(['Feedback1 · 1 not in the index', 'Reference1']);
        await fold('Feedback'); await fold('Reference');
        expect(marked()).toEqual(['links-not-hashes', 'fresh-validator']);
        expect(missing()).toBeUndefined();
      });

      it('names the lines whose file is not there, under the index and above its text', async () => {
        FILES[`${dir}/MEMORY.md`] += '- [Old one](old-one.md) — gone\n';
        await render(<SessionDocuments folder="/work/repo" active/>); await flush();
        expect(missing()).toBe('In the index, but the file is not there: Old one (old-one.md)');
        expect(marked()).toEqual([]);
        await open('Index (MEMORY.md)');
        expect(missing()).toBe('In the index, but the file is not there: Old one (old-one.md)');
      });

      it('does not call an index of a folder below missing', async () => {
        FILES[`${dir}/MEMORY.md`] += '- [Archive](archive/MEMORY.md) — older notes\n';
        agents.store.setState({ entries: [...NOTES, note('archive/MEMORY')] });
        await render(<SessionDocuments folder="/work/repo" active/>); await flush();
        expect(marked()).toEqual([]);
        expect(missing()).toBeUndefined();
      });

      it('reads the index again when it changed', async () => {
        await render(<SessionDocuments folder="/work/repo" active/>); await flush();
        expect(marked()).toEqual([]);
        FILES[`${dir}/MEMORY.md`] = '- [One list](one-list.md) — the one list\n';
        await act(async () => agents.store.setState({ entries: NOTES.map(n => n.title === 'MEMORY' ? { ...n, modified: 10 } : n) })); await flush();
        expect(marked()).toEqual(['links-not-hashes']);
      });

      it('marks nothing without an index, nor while it is not read or cannot be', async () => {
        const none = async () => { await fold('Feedback'); expect(marked()).toEqual([]); expect(folds()[0].textContent).toBe('Feedback1'); expect(missing()).toBeUndefined(); await fold('Feedback'); };
        FILES[`${dir}/MEMORY.md`] = '- [Old one](old-one.md)\n';
        let answer = (_: string) => {};
        vi.mocked(reader.host.readFile).mockImplementationOnce(() => new Promise(resolve => { answer = resolve; }));
        await render(<SessionDocuments folder="/work/repo" active/>); await flush();
        await none();
        // The answer for an index that changed since is not used
        vi.mocked(reader.host.readFile).mockRejectedValueOnce(new Error('no'));
        await act(async () => agents.store.setState({ entries: NOTES.map(n => n.title === 'MEMORY' ? { ...n, modified: 10 } : n) })); await flush();
        await act(async () => answer(FILES[`${dir}/MEMORY.md`])); await flush();
        await none();
        await act(async () => agents.store.setState({ entries: NOTES.filter(n => n.title !== 'MEMORY') })); await flush();
        await none();
      });
    });

    it('a document that is no memory says nothing above its text', async () => {
      await render(<SessionDocuments folder="/work/repo" active/>); await flush();
      await open('CLAUDE.md');
      expect(host.querySelector('.hs-docs-about')).toBeNull();
    });
  });

  it('is a pane of its own beside Changes, which reads no git', async () => {
    await render(<DocumentsPane folder="/work/repo" active/>); await flush();
    expect(host.querySelector('aside')?.getAttribute('aria-label')).toBe('Session memory and documents');
    expect(host.querySelector('.hs-changes-head strong')?.textContent).toBe('Memory');
    expect(titles('This folder')).toEqual(['CLAUDE.md', 'Plan', 'ship']);
    // No Git/Documents switch: the pane is the documents alone
    expect([...host.querySelectorAll('button')].map(b => b.textContent)).not.toContain('Git');
    await act(async () => { window.dispatchEvent(new Event('focus')); }); await flush();
    expect(changesApi.read).not.toHaveBeenCalled();
  });
});
