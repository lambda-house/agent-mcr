import { incident, useIncidentState, useVisibleIncident } from '../utils/incidents';
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { AlertCircle, ArrowLeft, Bot, Brain, ChevronRight, RotateCw } from 'lucide-react';
import { Button } from '@lambda-house/ui';
import { enableAgents, refreshAgents, useAgents, type AgentEntry, type AgentKind } from '@lambda-house/agents';
import { ErrorBoundary, MarkdownViewer, ReaderProvider, resolveLinkPath, useReaderContext, type Reader } from '@lambda-house/reader';
import { agents, useWatchAgents } from '../agents';
import { homeFolder } from '../utils/tauri';
import { formatAge } from '../utils/agent';
import { MEMORY_TYPES, byKind, documentsOf, isFolderIndex, isMemoryIndex, memoryFolder, memoryOf, memoryTypeLabel, noteLinks, noteSession, placeOf, type MemoryStore, type SessionDoc } from '../utils/sessionDocs';
import { checkIndex, type IndexCheck } from '../utils/memoryIndex';
import { AGENT_DOCUMENTS_SETTING } from './AgentDocumentsAccess';

// The memory and the agent documents of a session's folder, in its Memory
// pane beside its terminal (next to Changes and Usage; the pane's id is still
// `documents`): what was the Documents surface, limited to the folder the
// session works in, then the agents' own (utils/sessionDocs.ts). Memory comes
// first (MCR-462): each memory folder's index, then the notes that are new or
// changed since they were read, newest first, then the read ones folded by
// type; a note no line of the index points to is marked, and a line whose
// file is not there is named (MCR-471); then the folder's other documents by
// kind. One document at a time in the reader's rendering (Shiki, Mermaid,
// "changed since you read it"); a note says its type, what it is about and
// the session that wrote it, and its `[[name]]` links open the note of that
// name. Read only: nothing here edits.
// Reading them is turned off in Settings (AgentDocumentsAccess.tsx).

/** Kinds whose entries show their description (a skill is what it says it does), as in the agents' own list. */
const DESCRIBED: AgentKind[] = ['rule', 'memory', 'skill', 'agent', 'command'];

/**
 * The reader group a shown document's zoom and headings go to. The main
 * window draws no group of the reader's, so none is this one, and the
 * reader falls back to its focused group, which nothing shows either.
 */
export const SESSION_DOCS_GROUP = 'session-docs';

const err = (e: unknown) => e instanceof Error ? e.message : String(e);

/** The home folder, asked once per window; null until it is known (sessionDocs.ts then guesses it from the scan). */
let knownHome: string | null = null;
function useHomeFolder(): string | null {
  const [home, setHome] = useState(knownHome);
  useEffect(() => {
    if (home !== null) return;
    let live = true;
    homeFolder().then(h => { if (h) { knownHome = h; if (live) setHome(h); } }).catch(() => {});
    return () => { live = false; };
  }, [home]);
  return home;
}

/** What the list and the view call a document: the memory's index by what it is, one of a folder below it by its place there, the others by their title. */
const INDEX_TITLE = 'Index (MEMORY.md)';
const INDEX_ABOUT = 'Given to every session of this project: one line per note.';
const BELOW_ABOUT = 'An index of a folder below: no session is given it by itself.';
const isUnread = (e: AgentEntry) => e.isNew || e.unread;
const titleOf = (e: AgentEntry) => isFolderIndex(e) ? INDEX_TITLE : isMemoryIndex(e) ? placeOf(e.path, memoryFolder(e.path)) : e.title;

const NONE: ReadonlySet<string> = new Set();

/** The Memory pane beside a session's terminal: the memory and the agent documents of its folder. */
export function DocumentsPane({ folder, active }: { folder: string; active: boolean }) {
  return <aside className="hs-stats hs-changes hs-documents" aria-label="Session memory and documents">
    <SessionDocuments folder={folder} active={active}/>
  </aside>;
}

export default function SessionDocuments({ folder, active }: { folder: string; active: boolean }) {
  const reader = useReaderContext();
  // Scanned while this list is on screen: now, on every change and when the window gets the focus
  useWatchAgents(active);
  const enabled = useAgents(agents, s => s.enabled);
  const all = useAgents(agents, s => s.entries);
  const home = useHomeFolder();
  const docs = useMemo(() => documentsOf(all, folder, home), [all, folder, home]);
  const listed = useMemo(() => [...docs.folder, ...docs.own], [docs]);
  // Memory has its own place, first; the folder's other documents follow by kind
  const memory = useMemo(() => memoryOf(docs.folder, folder), [docs, folder]);
  const groups = useMemo(() => ({ folder: byKind(docs.folder.filter(e => e.kind !== 'memory')), own: byKind(docs.own) }), [docs]);
  const [chosen, setChosen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => setChosen(null), [folder]);
  // Kept here, not in the list: opening a note takes the list away, and going back must find it as it was
  const [unfolded, setUnfolded] = useState<ReadonlySet<string>>(NONE);
  const toggle = useCallback((key: string) => setUnfolded(was => {
    const next = new Set(was);
    if (!next.delete(key)) next.add(key);
    return next;
  }), []);
  const shown = chosen ? listed.find(e => e.path === chosen) ?? null : null;
  // A document that left the scan goes back to the list, and stays there if it comes back
  useEffect(() => { if (chosen && enabled && !shown) setChosen(null); }, [chosen, enabled, shown]);

  const refresh = useCallback(() => {
    setBusy(true);
    refreshAgents(agents, reader).catch(e => console.error('Failed to list agent files:', e)).finally(() => setBusy(false));
  }, [reader]);

  if (!agents.host.available) return <p className="hs-stats-note">The desktop app reads a session's agent documents.</p>;
  if (enabled === false) {
    return <div className="hs-docs-intro">
      <Bot size={28} aria-hidden/>
      <p>See what the agents in this folder read and write: <code>CLAUDE.md</code>, <code>AGENTS.md</code> and <code>QWEN.md</code>, rules, memory, plans, skills and commands, with what changed since you last looked.</p>
      <p className="hs-stats-note">Covers the agents' own folders and the folders your sessions work in. Settings, keys and transcripts are never read. You can turn it off again in {AGENT_DOCUMENTS_SETTING}.</p>
      <Button variant="primary" size="sm" onClick={() => enableAgents(agents, reader).catch(e => console.error('Failed to turn on the agent workspace:', e))}>Show agent documents</Button>
    </div>;
  }
  if (enabled === null) return <p className="hs-stats-note">Reading agent documents…</p>;
  if (shown) return <DocumentView key={shown.path} entry={shown} folder={folder} listed={listed} open={setChosen} back={() => setChosen(null)}/>;

  // The header says whose memory comes first when it is this folder's own; any other says so above its notes
  const own = memory[0]?.reads === 'own' ? memory[0] : null;
  return <>
    <header className="hs-changes-head">
      <Brain size={13} aria-hidden/>
      <strong title={folder}>Memory</strong>
      {own && <span className="hs-docs-whose" title={own.dir}>{whoseOf(own)}</span>}
      <button type="button" className="hs-changes-refresh" onClick={refresh} disabled={busy} title="Look for memory notes and agent documents again" aria-label="Refresh agent documents">
        <RotateCw size={12}/>
      </button>
    </header>
    <div className="hs-docs-group hs-docs-memory" role="group" aria-label="Memory">
      {memory.length === 0
        ? <p className="hs-stats-note">No memory notes for this folder yet. Claude Code writes them as it learns how you work, under <code>~/.claude/projects</code>: one memory for each repository.</p>
        : memory.map(store => <MemoryNotes key={store.dir} store={store} named={memory.length > 1 && store !== own} folder={folder} open={setChosen} unfolded={unfolded} toggle={toggle}/>)}
    </div>
    <div className="hs-docs-group" role="group" aria-label="This folder">
      <h3>This folder</h3>
      {docs.home && <p className="hs-stats-note">This folder holds your home folder: the folders below it are other projects, and their documents are not listed here.</p>}
      {groups.folder.length === 0
        ? <p className="hs-stats-note">No agent documents in this folder: no <code>CLAUDE.md</code>, <code>AGENTS.md</code>, <code>QWEN.md</code>, rules, plans or skills.</p>
        : groups.folder.map(section => <DocumentList key={section.kind} label={section.label} kind={section.kind} entries={section.entries} folder={folder} open={setChosen}/>)}
    </div>
    {groups.own.length > 0 && <div className="hs-docs-group" role="group" aria-label="The agents’ own">
      <h3>The agents’ own</h3>
      <p className="hs-stats-note">Kept in the agents’ own folders: what Claude Code, Codex, Gemini CLI and Qwen Code keep in your home folder.</p>
      {groups.own.map(section => <DocumentList key={section.kind} label={section.label} kind={section.kind} entries={section.entries} folder={folder} open={setChosen}/>)}
    </div>}
    <p className="hs-stats-note hs-docs-off">Agent MCR reads these while you allow it: stop in {AGENT_DOCUMENTS_SETTING}.</p>
  </>;
}

/** One document on one line: its name, what it says it is about as far as it fits (whole in the tooltip), its age. */
function DocumentRow({ entry, description, unlisted, folder, open }: { entry: AgentEntry; description?: string | null; unlisted?: boolean; folder: string; open: (path: string) => void }) {
  const status = entry.isNew ? 'New' : entry.unread ? 'Changed' : null;
  const place = placeOf(entry.path, folder);
  return <li>
    <button type="button" onClick={() => open(entry.path)} title={[description, status ? `${status} · ${place}` : place, unlisted && 'No line of MEMORY.md points to this note: a session is not told of it.'].filter(Boolean).join('\n')}
      className={[status && 'unread', status === 'Changed' && 'changed', !description && 'bare'].filter(Boolean).join(' ') || undefined}>
      <span className="hs-docs-dot" aria-hidden/>
      <span className="hs-stats-name">{titleOf(entry)}</span>
      {status && <span className="hs-docs-status">{status}</span>}
      {description && <span className="hs-docs-description">{description}</span>}
      <span className="hs-changes-counts">{unlisted && <><span className="hs-docs-unlisted">not in the index</span> · </>}{formatAge(entry.modified)}</span>
    </button>
  </li>;
}

const DocumentList = memo(function DocumentList({ label, kind, entries, folder, open }: {
  label: string; kind: AgentKind; entries: AgentEntry[]; folder: string; open: (path: string) => void;
}) {
  const changed = entries.filter(isUnread).length;
  return <section aria-label={label}>
    <h4>{label} · {changed > 0 ? `${changed} new · ` : ''}{entries.length}</h4>
    <ul className="hs-changes-files hs-docs-list">
      {entries.map(e => <DocumentRow key={e.path} entry={e} description={DESCRIBED.includes(kind) ? e.description : null} folder={folder} open={open}/>)}
    </ul>
  </section>;
});

/**
 * A memory's index against its notes, read as any document of the list is.
 * Null while there is no index, or its text as the scan last saw it is not
 * read or cannot be (opening it says why): then nothing is marked.
 */
function useIndexCheck({ index, files }: MemoryStore): IndexCheck | null {
  const reader = useReaderContext();
  const path = index?.path, modified = index?.modified;
  const [read, setRead] = useState<{ path: string; modified?: number; text: string } | null>(null);
  useEffect(() => {
    if (path === undefined) return;
    let live = true;
    reader.host.readFile(path).then(text => { if (live) setRead({ path, modified, text }); }).catch(() => {});
    return () => { live = false; };
  }, [reader, path, modified]);
  return useMemo(() => index && read && read.path === index.path && read.modified === index.modified
    ? checkIndex(read.text, index, files) : null, [index, files, read]);
}

function MissingNotes({ check }: { check: IndexCheck | null }) {
  if (!check?.missing.length) return null;
  return <p className="hs-stats-note hs-docs-missing">In the index, but the file is not there: {check.missing.map(m => `${m.title} (${m.file})`).join(', ')}</p>;
}

const whoseOf = (store: MemoryStore) => [store.agent, store.about].filter(Boolean).join(' · ');

/**
 * One memory folder: whose it is when that is not plain (another folder's, or
 * one of several), its index, the notes not read as they are now, newest
 * first, then the read ones by type, each type folded until it is clicked.
 */
const MemoryNotes = memo(function MemoryNotes({ store, named, folder, open, unfolded, toggle }: {
  store: MemoryStore; named: boolean; folder: string; open: (path: string) => void; unfolded: ReadonlySet<string>; toggle: (key: string) => void;
}) {
  const unread = store.groups.flatMap(g => g.entries.filter(isUnread)).sort((a, b) => b.modified - a.modified);
  const read = store.groups.map(g => ({ ...g, entries: g.entries.filter(e => !isUnread(e)) })).filter(g => g.entries.length > 0);
  const check = useIndexCheck(store);
  const unlisted = (e: AgentEntry) => !!check?.unlisted.has(e.path);
  const whose = store.reads === 'shared'
    ? `${store.agent || 'The agent'} keeps one memory for a repository: these are the notes of its main work tree, ${store.about}.`
    : named || store.reads === 'below' ? whoseOf(store) : '';
  return <section aria-label={`Memory of ${store.about}`} className="hs-docs-store">
    {whose && <p className="hs-stats-note" title={store.dir}>{whose}</p>}
    {store.index && <ul className="hs-changes-files hs-docs-list">
      <DocumentRow entry={store.index} description={INDEX_ABOUT} folder={folder} open={open}/>
    </ul>}
    <MissingNotes check={check}/>
    {store.below.length > 0 && <ul className="hs-changes-files hs-docs-list">
      {store.below.map(e => <DocumentRow key={e.path} entry={e} description={BELOW_ABOUT} folder={folder} open={open}/>)}
    </ul>}
    {unread.length > 0 && <section aria-label="New or changed">
      <h4>New or changed · {unread.length}</h4>
      <ul className="hs-changes-files hs-docs-list">
        {unread.map(e => <DocumentRow key={e.path} entry={e} description={e.description} unlisted={unlisted(e)} folder={folder} open={open}/>)}
      </ul>
    </section>}
    {read.length > 0 && <section aria-label="Read before">
      <h4>Read before · {read.reduce((n, g) => n + g.entries.length, 0)}</h4>
      {read.map(group => {
        const key = `${store.dir}\n${group.type}`;
        const shown = unfolded.has(key);
        const lost = group.entries.filter(unlisted).length;
        return <div key={group.type}>
          <button type="button" className="hs-docs-fold" aria-expanded={shown} title={group.about} onClick={() => toggle(key)}>
            <ChevronRight size={12} aria-hidden/>
            <span>{group.label}</span>
            <span className="hs-changes-counts">{group.entries.length}{lost > 0 && <> · <span className="hs-docs-unlisted">{lost} not in the index</span></>}</span>
          </button>
          {shown && <ul className="hs-changes-files hs-docs-list">
            {group.entries.map(e => <DocumentRow key={e.path} entry={e} description={e.description} unlisted={unlisted(e)} folder={folder} open={open}/>)}
          </ul>}
        </div>;
      })}
    </section>}
    {store.index && store.below.length === 0 && store.count === 0 && <p className="hs-stats-note">No notes yet: only the index.</p>}
  </section>;
});

/** Above a memory's text: for a note its type, what it is about and where it comes from; for the index what it is and which of its lines lead nowhere. */
function MemoryAbout({ entry, content, listed }: { entry: SessionDoc; content: string | null; listed: AgentEntry[] }) {
  const check = useMemo(() => isFolderIndex(entry) && content !== null ? checkIndex(content, entry, listed) : null, [entry, content, listed]);
  if (isMemoryIndex(entry)) return <div className="hs-docs-about"><p>{isFolderIndex(entry) ? INDEX_ABOUT : BELOW_ABOUT}</p><MissingNotes check={check}/></div>;
  const type = memoryTypeLabel(entry);
  const session = content ? noteSession(content) : '';
  return <div className="hs-docs-about">
    <p>
      {type && <span className="hs-docs-type" title={MEMORY_TYPES.find(t => t.type === entry.memoryType)?.about}>{type}</span>}
      {entry.description}
    </p>
    <p className="hs-stats-note">Changed {formatAge(entry.modified)}{session && <> · written by session <code title={session}>{session.slice(0, 8)}</code></>}</p>
  </div>;
}

/** One document, rendered as the reader renders it; its links to the folder's other documents open here. */
function RenderFailure() {
  useVisibleIncident('documents.render.failed', true);
  return <div className="render-error"><AlertCircle size={24}/><p>This document could not be rendered.</p></div>;
}

/** One document in a list: what it is, whether it changed since it was read, its age, and what it says it is about. */
function DocumentView({ entry, folder, listed, open, back }: {
  entry: SessionDoc; folder: string; listed: AgentEntry[]; open: (path: string) => void; back: () => void;
}) {
  const reader = useReaderContext();
  const [content, setContent] = useState<string | null>(null);
  const [error, setError] = useIncidentState('documents.read.failed', '');
  const [note, setNote] = useState('');

  // Read again when the scan says it changed on disk (an agent just wrote it)
  useEffect(() => {
    let live = true;
    reader.host.readFile(entry.path)
      .then(text => { if (live) { setContent(text); setError(''); } })
      .catch(e => { if (live) setError(err(e)); });
    return () => { live = false; };
  }, [reader, entry.path, entry.modified]);

  // The window never navigates: anchors scroll here, web and mail links open in the browser
  // (Rust checks them again), and a link to another of this folder's documents shows it here
  const follow = useCallback(async (e: React.MouseEvent) => {
    if (e.defaultPrevented || e.button !== 0) return;
    const link = (e.target as HTMLElement).closest?.('.markdown-body a[href]');
    if (!link) return;
    const href = link.getAttribute('href') ?? '';
    e.preventDefault();
    setNote('');
    if (href.startsWith('#')) {
      let id = href.slice(1);
      try { id = decodeURIComponent(id); } catch { /* as written */ }
      link.closest('.markdown-body')?.querySelector(`[id="${CSS.escape(id)}"]`)?.scrollIntoView({ behavior: 'smooth' });
      return;
    }
    if (/^(https?|mailto):/i.test(href)) {
      try { await reader.host.openExternal(href); } catch (error) { setNote(`Could not open ${href}: ${incident('documents.open.failed', err(error))}`); }
      return;
    }
    if (/^[a-z][a-z0-9+.-]*:/i.test(href) && !/^file:/i.test(href) && !/^[A-Za-z]:[\\/]/.test(href)) return;
    const path = resolveLinkPath(href, entry.path);
    if (listed.some(x => x.path === path)) open(path);
    else setNote(`${href} is not one of these agent documents: open it in your editor.`);
  }, [reader, entry.path, listed, open]);

  // A note names other notes as `[[name]]`: links to them, which `follow` opens here
  const text = useMemo(() => content !== null && entry.kind === 'memory' ? noteLinks(content, entry, listed) : content, [content, entry, listed]);
  // The reader shows what changed since the last read by comparing its text with the copy saved
  // then, which is the file as it was: that copy gets the same links, so only the file's changes show
  // The viewer keeps one `changes` host for as long as the same note is open: the reader counts
  // a new host as leaving the document and marks it read, so a host made anew at each store
  // update (a new `entry` or `listed`) marked an open note read over and over and lost its
  // change marks. The links use the entry and list on screen when the copy is
  // read, set once a render is kept (React may drop one) and before the reader's own effects.
  const latest = useRef({ entry, listed });
  useLayoutEffect(() => { latest.current = { entry, listed }; }, [entry, listed]);
  const memory = entry.kind === 'memory';
  const viewer = useMemo((): Reader => {
    const changes = reader.host.changes;
    if (!memory || !changes) return reader;
    const readSnapshot = async (path: string) => {
      const snapshot = await changes.readSnapshot(path);
      const { entry: shown, listed: notes } = latest.current;
      return snapshot && path === shown.path ? { ...snapshot, content: noteLinks(snapshot.content, shown, notes) } : snapshot;
    };
    return { ...reader, host: { ...reader.host, changes: { ...changes, readSnapshot } } };
  }, [reader, memory, entry.path]);

  return <div className="hs-docs-view">
    <header className="hs-changes-head">
      <Button variant="ghost" size="xs" icon={<ArrowLeft size={13}/>} onClick={back} title="Back to the agent documents" aria-label="Back to the agent documents"/>
      <strong title={entry.path}>{titleOf(entry)}</strong>
      <span className="hs-docs-place" title={entry.path}>{placeOf(entry.path, folder)}</span>
    </header>
    {entry.kind === 'memory' && <MemoryAbout entry={entry} content={content} listed={listed}/>}
    {note && <p className="hs-stats-note" role="status">{note}</p>}
    {error
      ? <p className="hs-stats-note hs-changes-error">{error}</p>
      : text === null
        ? <p className="hs-stats-note">Reading {titleOf(entry)}…</p>
        : <div className="document-content hs-docs-content" onClick={follow}>
          <div className="document-content-inner">
            <ErrorBoundary fallback={<RenderFailure/>}>
              <ReaderProvider reader={viewer}>
                <MarkdownViewer group={SESSION_DOCS_GROUP} content={text} documentPath={entry.path}/>
              </ReaderProvider>
            </ErrorBoundary>
          </div>
        </div>}
  </div>;
}
