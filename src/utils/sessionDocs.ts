import { AGENT_SECTIONS, type AgentEntry, type AgentKind } from '@lambda-house/agents';
import { pathBelow } from './harness';

// A session's agent documents (its Memory pane, SessionDocuments.tsx): the
// instructions, rules, memory, plans, skills, agents and commands of the
// folder the session works in and the folders below it, then the agents' own
// (the instructions, rules, plans, skills, agents and commands kept in
// ~/.claude, ~/.codex, ~/.gemini and ~/.qwen). Other folders' are left out,
// and so is every memory not about this folder. All of them come from the
// backend's one scan, which its allowlist decides (agent.rs).

const norm = (x: string) => x.replace(/\\/g, '/').replace(/(?<=[^/:])\/+$/, '');

/** Whether `path` is `folder` or lies below it, by whole folder names. */
export function inFolder(path: string, folder: string): boolean {
  return !!folder && !!path && (norm(path) === norm(folder) || !!pathBelow(path, folder));
}

/**
 * An agent document as Agent MCR's backend lists it (agent.rs): a memory
 * note's type, and the session folders that read a memory about another
 * folder (`share_memory`: Claude Code keeps one memory per repository, so a
 * work tree or a subfolder reads the main work tree's). Typed here until the
 * shared `AgentEntry` has them (MCR-462).
 */
export type SessionDoc = AgentEntry & { memoryType?: string | null; sharedWith?: string[] };

/** Whether the backend says a session in `folder` reads this memory, which is about another folder. */
export const sharedWith = (e: SessionDoc, folder: string) => e.kind === 'memory' && !!e.sharedWith?.some((f) => norm(f) === norm(folder));

/** Found by the scan of the agents' own folders (scope `user` or `plugin`), not of a project's. */
const fromAgentsFolders = (e: AgentEntry) => e.scope !== 'project';

/**
 * The agents' own files: found in their folders, about no session folder,
 * and not a memory. A Claude memory is always about one project, also when
 * the backend could not tell which (`folder` null): then it is shown nowhere.
 */
export const agentsOwn = (e: AgentEntry) => fromAgentsFolders(e) && e.folder == null && e.kind !== 'memory';

/** An agent's own folder, as a part of a path below a folder. */
const AGENT_HOME = /(^|\/)\.(claude|codex|gemini|qwen)\//;

/**
 * Whether `folder` holds the agents' own folders: it is the home folder or
 * above it. Every project lies below it, so only what is about this very
 * folder is its own (a Claude memory of the home folder). Told by the home
 * folder when it is known, else by an agents' own file found below `folder`.
 */
export function holdsAgentFolders(entries: AgentEntry[], folder: string, home?: string | null): boolean {
  if (home) return inFolder(home, folder);
  return entries.some((e) => fromAgentsFolders(e) && AGENT_HOME.test(pathBelow(e.path, folder)));
}

export interface SessionDocuments {
  /** The folder's documents: those the backend says belong to it or a folder below it, a project's files inside it, and the memory shared with it. */
  folder: SessionDoc[];
  /** The agents' own documents, kept in their own folders. */
  own: AgentEntry[];
  /** The folder is the home folder or above it: the folders below it are other projects', left out. */
  home: boolean;
}

/**
 * What a session in `folder` reads: its folder's documents, then the agents'
 * own. A file from the agents' folders counts for a session folder only by
 * the folder the backend names for it, never by where it lies, so a session
 * inside `~/.claude` lists no project's memory as its own. The one document
 * of a folder above that it lists is the memory the backend says it reads
 * (`sharedWith`): the memory of its repository's main work tree.
 */
export function documentsOf(entries: SessionDoc[], folder: string, homeFolder?: string | null): SessionDocuments {
  if (!folder) return { folder: [], own: [], home: false };
  const home = holdsAgentFolders(entries, folder, homeFolder);
  const mine = entries.filter((e) => sharedWith(e, folder) || (home
    ? e.folder != null && norm(e.folder) === norm(folder)
    : (e.folder != null && inFolder(e.folder, folder)) || (!fromAgentsFolders(e) && inFolder(e.path, folder))));
  const listed = new Set(mine);
  return { folder: mine, own: entries.filter((e) => agentsOwn(e) && !listed.has(e)), home };
}

/** The documents that belong to `folder` (documentsOf's first group). */
export function sessionDocuments(entries: AgentEntry[], folder: string): AgentEntry[] {
  return documentsOf(entries, folder).folder;
}

/** The documents by kind, in the order the lists show them; kinds with none are left out. */
export function byKind(entries: AgentEntry[]): { kind: AgentKind; label: string; entries: AgentEntry[] }[] {
  return AGENT_SECTIONS
    .map(({ kind, label }) => ({ kind, label, entries: entries.filter((e) => e.kind === kind) }))
    .filter((s) => s.entries.length > 0);
}

/** Where a document lies, said from the session's folder when it is inside it (a memory lies elsewhere). */
export function placeOf(path: string, folder: string): string {
  return pathBelow(path, folder) || path;
}

// ---- Memory notes (MCR-462) ----
//
// Claude Code (and Qwen Code) keep a project's memory as Markdown files in
// `~/.claude/projects/<project>/memory`: `MEMORY.md`, the index every session
// of the project is given, and one note per fact, whose frontmatter says its
// `name`, `description` and type, and whose text names other notes as
// `[[name]]`.

/** The types Claude Code gives a note, in the order they are listed, and what each is for. */
export const MEMORY_TYPES: { type: string; label: string; about: string }[] = [
  { type: 'feedback', label: 'Feedback', about: 'How you want the agent to work: corrections and approaches you confirmed.' },
  { type: 'project', label: 'Project', about: 'Ongoing work, goals and constraints that the code does not record.' },
  { type: 'reference', label: 'Reference', about: 'Pointers to outside resources: dashboards, tickets, addresses.' },
  { type: 'user', label: 'User', about: 'Who you are: role, expertise, preferences.' },
];
/** Notes that say no type, or one that is not Claude Code's. */
const UNTYPED = { type: '', label: 'Other notes', about: 'Notes that say no type.' };

/** A note's type as the list names it; '' for a note that says none. */
export const memoryTypeLabel = (e: SessionDoc) => MEMORY_TYPES.find((t) => t.type === e.memoryType)?.label ?? '';

const fileName = (path: string) => path.split(/[\\/]/).pop() ?? '';
/** The memory folder a note lies in: `…/projects/<project>/memory`; the file's own folder when it is not below one. */
export const memoryFolder = (path: string) => /^(.*[\\/]projects[\\/][^\\/]+[\\/]memory)[\\/]/.exec(path)?.[1] ?? path.replace(/[\\/][^\\/]*$/, '');
const AGENT_NAMES: Record<string, string> = { claude: 'Claude Code', codex: 'Codex', gemini: 'Gemini CLI', qwen: 'Qwen Code' };
const agentOf = (path: string) => AGENT_NAMES[AGENT_HOME.exec(norm(path))?.[2] ?? ''] ?? '';

/** Whether a memory file is an index, not a note: its folder's own, or one of a folder below it. */
export const isMemoryIndex = (e: AgentEntry) => e.kind === 'memory' && fileName(e.path) === 'MEMORY.md';
/** Whether it is the memory folder's own index, the one every session of the project is given. */
export const isFolderIndex = (e: AgentEntry) => isMemoryIndex(e) && e.path.length === memoryFolder(e.path).length + '/MEMORY.md'.length;

export interface MemoryStore {
  /** The memory folder its files lie in. */
  dir: string;
  /** The agent that keeps it. */
  agent: string;
  /** The folder it is about, as the backend shows it (`~/work/app`). */
  about: string;
  /** How a session in the folder asked for comes to read it: it is about that folder, shared with it, or about a folder below it. */
  reads: 'own' | 'shared' | 'below';
  /** Every file listed in it, an index of a folder below it included. */
  files: SessionDoc[];
  /** Its own `MEMORY.md`, when it has one: not that of a folder below it. */
  index: SessionDoc | null;
  /** The indexes of folders below it (`archive/MEMORY.md`): no session is given one, and none is a note. */
  below: SessionDoc[];
  /** The notes by type, each newest first; types with none are left out. */
  groups: { type: string; label: string; about: string; entries: SessionDoc[] }[];
  /** How many notes, no index counted. */
  count: number;
}

/**
 * The memory among a session's documents, by the memory folder it lies in:
 * the session folder's own first, then the one shared with it, then those of
 * folders below it. Each with its index apart and its notes by type.
 */
export function memoryOf(entries: SessionDoc[], folder: string): MemoryStore[] {
  const byDir = new Map<string, SessionDoc[]>();
  for (const e of entries) {
    if (e.kind !== 'memory') continue;
    const dir = memoryFolder(e.path);
    const files = byDir.get(dir);
    if (files) files.push(e);
    else byDir.set(dir, [e]);
  }
  const order = { own: 0, shared: 1, below: 2 };
  const known = new Set(MEMORY_TYPES.map((t) => t.type));
  const typeOf = (e: SessionDoc) => (e.memoryType && known.has(e.memoryType) ? e.memoryType : '');
  return [...byDir.entries()].map(([dir, files]): MemoryStore => {
    const first = files[0];
    const notes = files.filter((e) => !isMemoryIndex(e)).sort((a, b) => b.modified - a.modified);
    return {
      dir,
      agent: agentOf(first.path),
      about: first.group,
      reads: first.folder != null && norm(first.folder) === norm(folder) ? 'own' : sharedWith(first, folder) ? 'shared' : 'below',
      files,
      index: files.find(isFolderIndex) ?? null,
      below: files.filter((e) => isMemoryIndex(e) && !isFolderIndex(e)),
      groups: [...MEMORY_TYPES, UNTYPED].map((t) => ({ ...t, entries: notes.filter((e) => typeOf(e) === t.type) })).filter((g) => g.entries.length > 0),
      count: notes.length,
    };
  }).sort((a, b) => order[a.reads] - order[b.reads]);
}

/** The session that wrote a note, from its frontmatter (`metadata.originSessionId`); '' when it says none. */
export function noteSession(content: string): string {
  const header = /^\uFEFF?---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(\r?\n|$)/.exec(content)?.[1] ?? '';
  return /^[ \t]+originSessionId:[ \t]*["']?([A-Za-z0-9-]+)["']?[ \t]*\r?$/m.exec(header)?.[1] ?? '';
}

/**
 * The way from one file to another in the same memory folder, as a link
 * writes it: `#`, `?` and `%` encoded, or the reader would cut the name there
 * or decode it into another.
 */
function wayTo(from: string, to: string): string {
  const a = norm(from).split('/'), b = norm(to).split('/');
  a.pop();
  let same = 0;
  while (same < a.length && same < b.length - 1 && a[same] === b[same]) same++;
  return [...a.slice(same).map(() => '..'), ...b.slice(same)].join('/').replace(/[%#?]/g, encodeURIComponent);
}

/**
 * A note's text with each `[[name]]` as a Markdown link to the note of that
 * name in the same memory folder: the one whose `name` it is (the list's
 * title), else the file of that name. Text in code is left as written, and
 * so is a name no note has: a note may point at one not written yet.
 */
export function noteLinks(content: string, from: AgentEntry, entries: AgentEntry[]): string {
  if (!content.includes('[[')) return content;
  const dir = memoryFolder(from.path);
  const notes = entries.filter((e) => e.kind === 'memory' && memoryFolder(e.path) === dir);
  const find = (name: string) => notes.find((e) => e.title === name) ?? notes.find((e) => fileName(e.path).replace(/\.(md|markdown)$/i, '') === name);
  const link = (whole: string, name: string) => {
    const note = find(name.trim());
    const way = note ? wayTo(from.path, note.path) : '';
    // `<…>` takes spaces; a path it cannot hold stays text. The label is the name as written: each mark
    // that would change it (emphasis, code, an escape, an entity, a bracket) escaped
    return note && !/[<>\n]/.test(way) ? `[${name.trim().replace(/[\\`*_~&<>[\]!]/g, '\\$&')}](<${way}>)` : whole;
  };
  const names = (text: string) => text.replace(/\[\[([^[\]|\n]+)\]\]/g, link);
  // A fence ends at a line of the same character, at least as long, with nothing after it (CommonMark)
  let fence: { char: string; length: number } | null = null;
  return content.split('\n').map((line) => {
    const mark = /^ {0,3}(`{3,}|~{3,})(.*?)\r?$/.exec(line);
    if (fence) {
      if (mark && mark[1][0] === fence.char && mark[1].length >= fence.length && !mark[2].trim()) fence = null;
      return line;
    }
    if (mark && !(mark[1][0] === '`' && mark[2].includes('`'))) {
      fence = { char: mark[1][0], length: mark[1].length };
      return line;
    }
    if (/^( {4}|\t)/.test(line)) return line;
    return outsideCodeSpans(line, names);
  }).join('\n');
}

/** `line` with `change` applied to its text outside code spans: a run of backticks opens one that the next run of the same length closes. */
function outsideCodeSpans(line: string, change: (text: string) => string): string {
  const runs = [...line.matchAll(/`+/g)].map((r) => ({ start: r.index ?? 0, length: r[0].length }));
  // The next run of the same length after each, found in one pass from the end
  const next: number[] = [];
  const last = new Map<number, number>();
  for (let i = runs.length - 1; i >= 0; i--) {
    next[i] = last.get(runs[i].length) ?? -1;
    last.set(runs[i].length, i);
  }
  let out = '', at = 0;
  for (let i = 0; i < runs.length; i++) {
    const j = next[i];
    if (j < 0) continue; // no run closes it: its backticks are text
    const after = runs[j].start + runs[j].length;
    out += change(line.slice(at, runs[i].start)) + line.slice(runs[i].start, after);
    at = after;
    i = j;
  }
  return out + change(line.slice(at));
}
