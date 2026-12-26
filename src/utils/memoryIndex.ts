import { parseMarkdown, resolveLinkPath } from '@lambda-house/reader';
import { isMemoryIndex, memoryFolder, noteLinks, type SessionDoc } from './sessionDocs';

// The index of a memory folder against its notes (MCR-471). Claude Code reads
// a note only when a line of `MEMORY.md` leads it there, so a note without a
// line is as good as lost, and a line without a file sends it nowhere.
// Known limit: the scan stops at 2,000 documents (MAX_ENTRIES in agent.rs). A
// file past that is not listed, so a line to it is called missing here.
// Known limit: only the lines of the folder's own index count. A session is
// given that one alone, so a note that only `archive/MEMORY.md` names is
// marked, also when a line names that index: the session finds the note only
// if it chooses to read on (MCR-735).

export interface IndexCheck {
  /** The paths of the notes no line of the index points to. */
  unlisted: ReadonlySet<string>;
  /** The lines whose file is not there: what the line calls it, and the file as the memory folder has it. */
  missing: { title: string; file: string }[];
}

/** One file under two spellings (macOS and Windows open either) is one file. */
const same = (path: string) => path.replace(/\\/g, '/').normalize('NFC').toLowerCase();

/** The home folder a memory folder lies in, as a link writes it: `~/` in a line starts there. '' when it lies in no agent's folder. */
const homeOf = (dir: string) => (/^(.*)[\\/]\.[^\\/]+[\\/]projects[\\/][^\\/]+[\\/]memory$/.exec(dir)?.[1] ?? '').replace(/\\/g, '/').replace(/[%#?]/g, encodeURIComponent);

/** What the backend's scan would list below a memory folder (`markdown_files` in agent.rs): Markdown, at most two folders down, nothing hidden. */
const LISTABLE = /^(?!\.)([^/]+\/(?!\.)){0,2}[^/]+\.(md|markdown)$/;

/**
 * Compares the index's text with the notes listed beside it. A line's link is
 * what the reader shows as one, and leads where a click on it leads, so code
 * is none and `[[name]]` is one; but an agent reads the line itself, so a name
 * with a raw `#` or `?`, which a click cuts there, counts whole when a listed
 * file has it, or when what is before the mark names no file by itself (known
 * limit: that is told by an extension, so `Makefile#x.md` is reported as a note
 * that is gone, since nothing sets it apart from `c#-rules.md`); and
 * `~/` is the home folder, where a click finds nothing. A link out of the
 * memory folder, or to a file the scan would not list, is neither right nor
 * wrong here. The index of a folder below (`archive/MEMORY.md`) is there for a
 * line that names it, and is no note that needs one.
 */
export function checkIndex(content: string, index: SessionDoc, entries: SessionDoc[]): IndexCheck {
  const dir = memoryFolder(index.path);
  const files = entries.filter((e) => e.kind === 'memory' && memoryFolder(e.path) === dir);
  // An inert document: nothing in it loads or runs
  const page = new DOMParser().parseFromString(parseMarkdown(noteLinks(content, index, files)), 'text/html');
  const there = new Set([same(index.path), ...files.map((e) => same(e.path))]);
  const pointed = new Set<string>();
  const missing = new Map<string, { title: string; file: string }>();
  const home = homeOf(dir);
  const listable = (path: string) => same(path).startsWith(`${same(dir)}/`) && LISTABLE.test(same(path).slice(same(dir).length + 1));
  for (const link of page.querySelectorAll('a[href]')) {
    const written = link.getAttribute('href') ?? '';
    const href = home && written.startsWith('~/') ? home + written.slice(1) : written;
    if (href.startsWith('~/') || (/^[a-z][a-z0-9+.-]+:/i.test(href) && !/^file:/i.test(href))) continue;
    const whole = resolveLinkPath(href.replace(/[#?]/g, encodeURIComponent), index.path);
    if (there.has(same(whole))) { pointed.add(same(whole)); continue; }
    const cut = resolveLinkPath(href, index.path);
    pointed.add(same(cut));
    if (there.has(same(cut))) continue;
    // The whole name, unless what is before the `#` or `?` is nothing or names a file by itself (`data.json#part`)
    const path = /^[#?]|\.\w+[#?]/.test(href) ? cut : whole;
    const key = same(path);
    if (missing.has(key) || !listable(path)) continue;
    const file = path.slice(dir.length + 1);
    missing.set(key, { title: link.textContent?.trim() || file, file });
  }
  return { unlisted: new Set(files.filter((e) => !isMemoryIndex(e) && !pointed.has(same(e.path))).map((e) => e.path)), missing: [...missing.values()] };
}
