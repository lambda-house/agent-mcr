import { parseMarkdown, resolveLinkPath } from '@lambda-house/reader';
import { isMemoryIndex, memoryFolder, noteLinks, type SessionDoc } from './sessionDocs';

// The index of a memory folder against its notes (MCR-471). Claude Code reads
// a note only when a line of `MEMORY.md` leads it there, so a note without a
// line is as good as lost, and a line without a file sends it nowhere.
// Known limit: the scan stops at 2,000 documents (MAX_ENTRIES in agent.rs). A
// file past that is not listed, so a line to it is called missing here.

export interface IndexCheck {
  /** The paths of the notes no line of the index points to. */
  unlisted: ReadonlySet<string>;
  /** The lines whose file is not there: what the line calls it, and the file as the memory folder has it. */
  missing: { title: string; file: string }[];
}

/** One file under two spellings (macOS and Windows open either) is one file. */
const same = (path: string) => path.replace(/\\/g, '/').normalize('NFC').toLowerCase();

/** What the backend's scan would list below a memory folder (`markdown_files` in agent.rs): Markdown, at most two folders down, nothing hidden. */
const LISTABLE = /^(?!\.)([^/]+\/(?!\.)){0,2}[^/]+\.(md|markdown)$/;

/**
 * Compares the index's text with the notes listed beside it. A line's link is
 * what the reader shows as one, and leads where a click on it leads, so code
 * is none and `[[name]]` is one; but an agent reads the line itself, so a name
 * with a raw `#` or `?`, which a click cuts there, counts whole when a listed
 * file has it. A link out of the memory folder, or to a file the scan would
 * not list, is neither right nor wrong here. The index of a folder below
 * (`archive/MEMORY.md`) is there for a line that names it, and is no note that
 * needs one.
 */
export function checkIndex(content: string, index: SessionDoc, entries: SessionDoc[]): IndexCheck {
  const dir = memoryFolder(index.path);
  const files = entries.filter((e) => e.kind === 'memory' && memoryFolder(e.path) === dir);
  // An inert document: nothing in it loads or runs
  const page = new DOMParser().parseFromString(parseMarkdown(noteLinks(content, index, files)), 'text/html');
  const there = new Set([same(index.path), ...files.map((e) => same(e.path))]);
  const pointed = new Set<string>();
  const missing = new Map<string, { title: string; file: string }>();
  for (const link of page.querySelectorAll('a[href]')) {
    const href = link.getAttribute('href') ?? '';
    if (href.startsWith('~/') || (/^[a-z][a-z0-9+.-]+:/i.test(href) && !/^file:/i.test(href))) continue;
    const whole = same(resolveLinkPath(href.replace(/[#?]/g, encodeURIComponent), index.path));
    if (there.has(whole)) { pointed.add(whole); continue; }
    const path = resolveLinkPath(href, index.path);
    const key = same(path);
    pointed.add(key);
    if (there.has(key) || missing.has(key) || !key.startsWith(`${same(dir)}/`)) continue;
    if (!LISTABLE.test(key.slice(same(dir).length + 1))) continue;
    const file = path.slice(dir.length + 1);
    missing.set(key, { title: link.textContent?.trim() || file, file });
  }
  return { unlisted: new Set(files.filter((e) => !isMemoryIndex(e) && !pointed.has(same(e.path))).map((e) => e.path)), missing: [...missing.values()] };
}
