import { useIncidentState } from '../utils/incidents';
import { createContext, memo, useContext, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type SyntheticEvent } from 'react';
import { createPortal } from 'react-dom';
import { MessagesSquare, SquareTerminal, TriangleAlert } from 'lucide-react';
import { Button } from '@lambda-house/ui';
import MarkdownIt from 'markdown-it';
import { parseMarkdown } from '@lambda-house/reader';
import { ConversationComposer, type ConversationDrafts } from './ConversationComposer';
import type { Hosted } from '../utils/harness';
import { conversationOf, failed, readPage, summary, timeline, type Conversation, type LiveEvent, type Page } from '../utils/liveConversation';
import '../styles/conversation.css';
import { ActivityDetail, ActivityHint } from './ActivityDetail';
import { literal } from '../utils/activity';
import { openExternal } from '../utils/tauri';
import { webLinks, type ReferenceMatcher } from '../utils/terminalLinks';

const parsed = (address: string) => { try { return new URL(address); } catch { return null; } };

// A web or mail link with no `href` (MCR-506): with none, the web view has
// nothing to navigate to, preview, resolve or drag, whatever the gesture.
// Its title is the address it opens, as the parser reads it. Null: plain text.
function linkTo(address: string): HTMLElement | null {
  const url = parsed(address);
  if (!url || !['http:', 'https:', 'mailto:'].includes(url.protocol)) return null;
  const link = document.createElement('a');
  link.setAttribute('role', 'link');
  link.tabIndex = 0;
  link.title = url.href;
  return link;
}

// The reader also links bare text that only looks like a host, such as README.md
// or example.com/a, and its HTML does not tell that from a link someone wrote.
// The tokens do: the same parser gives the same links in the same order. True: a
// guess, whose text does not name the http address it got. In a message the service
// cut, any link made of bare text: what is gone can change where that text ends.
const parser = new MarkdownIt({ linkify: true });
const guesses = (text: string, truncated: boolean) => parser.parse(text, {}).flatMap(t => t.children ?? []).flatMap((t, i, all) =>
  t.type !== 'link_open' ? [] : [t.markup === 'linkify' && (truncated || /^http:/.test(t.attrGet('href') ?? '') && !/^https?:/i.test(all[i + 1].content))]);

// The last line of a message the service cut, as plain text: in the code block
// still open there (a letter in its place would be in it), else a paragraph
function appendRest(content: DocumentFragment, kept: string, rest: string) {
  const open = parser.parse(kept + /^\s*/.exec(rest)![0] + 'x', {}).filter(t => t.nesting >= 0).pop()?.type === 'fence';
  const pre = open ? [...content.querySelectorAll('pre')].pop() : null;
  const end = pre ? pre.querySelector('code') ?? pre : document.createElement('p');
  if (!pre) {
    end.className = 'hs-rest';
    content.append(end);
  }
  // As markdown-it does: the HTML parser would drop a NUL
  end.append(rest.replace(/\0/g, '\uFFFD'));
}

// A ticket key as the whole label of a link (MCR-505), whatever the setting names
const TICKET = /^[A-Z][A-Z0-9_]{1,11}-[1-9][0-9]{0,6}$/;

function messageLink(source: Element, guessed: boolean): HTMLElement | null {
  const link = guessed ? null : linkTo(source.getAttribute('href') ?? '');
  const label = source.textContent?.trim();
  if (!link || !label) return null;
  if (TICKET.test(label)) link.className = 'hs-reference';
  link.append(...source.childNodes);
  return link;
}

// The short forms a terminal links (MCR-455), in text and inline code. A
// block's text is matched whole, so a form cut by bold or code is not taken
// for a shorter one: only a form inside one text node becomes a link.
function linkReferences(content: DocumentFragment, references: ReferenceMatcher) {
  const blocks = new Map<Element | null, Text[]>();
  const walker = document.createTreeWalker(content, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    if (node.parentElement?.closest('pre, .code-block-wrapper')) continue;
    const block = node.parentElement?.closest('p, li, td, th, h1, h2, h3, h4, h5, h6') ?? null;
    const nodes = blocks.get(block);
    if (nodes) nodes.push(node); else blocks.set(block, [node]);
  }
  for (const nodes of blocks.values()) {
    const text = nodes.map(node => node.data).join('');
    const found = references(text);
    if (!found.length) continue;
    // Both lists are in the order of the text
    const taken = webLinks(text);
    let next = 0;
    const free = found.filter(r => {
      while (next < taken.length && taken[next].end <= r.start) next++;
      return next === taken.length || taken[next].start >= r.end;
    });
    // From the last, so that the offsets before it hold
    let start = text.length;
    for (const node of nodes.reverse()) {
      const end = start;
      start -= node.length;
      const linked = node.parentElement?.closest('a');
      while (free.length && free[free.length - 1].start >= start) {
        const r = free.pop()!;
        if (linked || r.end > end) continue;
        const link = linkTo(r.url);
        if (!link) continue;
        const form = node.splitText(r.start - start);
        form.splitText(r.end - r.start);
        link.className = 'hs-reference';
        form.replaceWith(link);
        link.append(form);
      }
    }
  }
}

// How far, in CSS pixels, the pointer may move in a click that is no drag
const JITTER = 3;

// The last press of the primary button in a message, one for all messages: where it was, whether the
// pointer has left that place, and whether the click after it ends a drag
const press = { body: null as Element | null, x: 0, y: 0, moved: false, drag: false };

// Follow the pointer over the whole document until the button is up: it may leave
// the message and come back. `buttons` is not asked: WebKit fills it with the
// mouse's state of now, so it can be 0 in a drag that is handled late.
function track(e: MouseEvent) {
  if (Math.hypot(e.clientX - press.x, e.clientY - press.y) > JITTER) press.moved = true;
  if (e.type !== 'mouseup' || e.button) return;
  untrack();
  // Released outside, the press has no click here and holds no later one back
  press.drag = press.moved && !!press.body?.contains(e.target as Node);
}
function untrack() {
  document.removeEventListener('mousemove', track, true);
  document.removeEventListener('mouseup', track, true);
  document.removeEventListener('dragend', untrack, true);
}
// The same function at every render, so React runs the cleanup at unmount only
const untrackAtUnmount = (body: Element | null) => () => {
  if (press.body !== body) return;
  untrack();
  press.body = null;
};

// A failed open is dropped, as in WorkPane: the title still has the address.
function follow(e: SyntheticEvent) {
  const link = (e.target as Element).closest('a');
  if (!link) return;
  // A click that ends a selection in this link only selects. One elsewhere does
  // not count: a click from assistive technology leaves it standing.
  const selection = document.getSelection();
  if (e.type === 'click' && selection?.isCollapsed === false && selection.getRangeAt(0).intersectsNode(link)) return;
  e.preventDefault();
  void openExternal(link.title).catch(() => {});
}

// Render the reader's HTML-disabled Markdown in an inert template. No document
// navigation, remote or local assets, diagram scripts or reader controls. Web
// and mail links and the short forms of the person's setting open outside the app.
const Message = memo(function Message({ text, truncated, references }: { text: string; truncated: boolean; references: ReferenceMatcher | null }) {
  const html = useMemo(() => {
    // The cut may be inside a link or a definition, so the last line has no links
    const kept = truncated ? text.slice(0, Math.max(text.lastIndexOf('\n'), text.lastIndexOf('\r')) + 1) : text;
    const template = document.createElement('template');
    template.innerHTML = parseMarkdown(kept);
    const content = template.content;
    // The reader puts all the text after a fence's ``` into these classes: no
    // selector or style of the app may meet them. Nothing here needs the language.
    content.querySelectorAll('pre, code').forEach(el => el.removeAttribute('class'));
    content.querySelectorAll('img, span.remote-image[data-src]').forEach(el => el.replaceWith(el.getAttribute('alt') || el.textContent || 'Image'));
    content.querySelectorAll('button, input').forEach(el => el.remove());
    const links = [...content.querySelectorAll('a')];
    const guessed = links.length ? guesses(kept, truncated) : [];
    const refused = links.filter((el, i) => {
      const link = messageLink(el, guessed[i]);
      if (link) el.replaceWith(link);
      return !link;
    });
    content.querySelectorAll('[data-mermaid]').forEach(el => {
      const pre = document.createElement('pre');
      pre.textContent = el.getAttribute('data-mermaid');
      el.replaceWith(pre);
    });
    content.querySelectorAll('[id]').forEach(el => el.removeAttribute('id'));
    if (references && !truncated) linkReferences(content, references);
    refused.forEach(el => el.replaceWith(...el.childNodes));
    if (kept.length < text.length) appendRest(content, kept, text.slice(kept.length));
    return template.innerHTML;
  }, [text, truncated, references]);
  return <div className="markdown-body" ref={untrackAtUnmount} dangerouslySetInnerHTML={{ __html: html }}
    onMouseDown={e => {
      if (e.button) return;
      Object.assign(press, { body: e.currentTarget, x: e.clientX, y: e.clientY, moved: false, drag: false });
      // The same listeners again after a press whose end was not seen: no second pair
      document.addEventListener('mousemove', track, true);
      document.addEventListener('mouseup', track, true);
      // A drag of selected text ends with this, and no mouseup or click
      document.addEventListener('dragend', untrack, true);
    }}
    onClick={e => {
      // The browser may leave nothing selected after a drag (Chromium, from just
      // inside a bold link). A click without a press (detail 0) is no drag's end.
      if (e.detail && press.drag) press.drag = false;
      else follow(e);
    }}
    onKeyDown={e => { if (e.key === 'Enter' && !e.repeat) follow(e); }}/>;
});

function Preview({ event, references }: { event: LiveEvent; references: ReferenceMatcher | null }) {
  return <>
    {event.kind === 'user' || event.kind === 'assistant' ? <Message text={event.text} truncated={event.truncated} references={references}/> : <pre>{event.text}</pre>}
    {event.truncated && <small>Preview truncated</small>}
  </>;
}

type Row = ReturnType<typeof timeline>[number];

// A prepend can merge the first group with older calls, pair an orphan or
// show that a call is a copy of an earlier record.
// Keep its expansion and scroll anchor attached to the original event.
function includes(row: Row, seq: number) {
  return row.seq === seq || ('calls' in row && row.calls.some(c => c.event.seq === seq || c.result?.seq === seq || c.copies.includes(seq)));
}

function Entry({ row, open, toggle, provider, latest, references }: {
  provider: Conversation['provider']; row: Row; open: boolean; toggle: () => void; latest: boolean; references: ReferenceMatcher | null;
}) {
  if ('kind' in row) return <article data-seq={row.seq} className={row.kind}>
    {row.kind === 'error' ? <strong>Error</strong> : <span className="hs-speaker">{row.kind === 'user' ? 'You' : 'Assistant'}</span>}
    <Preview event={row} references={references}/>
  </article>;
  const failures = row.calls.filter(({ event, result }) => failed(event) || (result && failed(result)));
  return <article data-seq={row.seq}>
    <button type="button" aria-expanded={open} onClick={toggle}>{open ? '▾' : '▸'} {literal(summary(row, provider))}</button>
    {latest && !open && row.calls.map(({ event, result }) =>
      event.kind === 'tool' && !result && !failed(event) && <ActivityHint key={event.seq} provider={provider} event={event}/>)}
    {failures.map(({ event, result }) => {
      const error = result && failed(result) ? result : event;
      return <div className="error" key={event.seq}>{literal(event.tool || 'Tool')} failed{error.fact?.exitCode ? ` (exit ${error.fact.exitCode})` : ''}
        {error.text && <> · {literal(error.text.slice(0, 160))}{error.text.length > 160 || error.truncated ? '… (truncated)' : ''}</>}
      </div>;
    })}
    {open && row.calls.map(({ event, result }) =>
      <ActivityDetail key={event.seq} provider={provider} event={event} result={result}/>)}
  </article>;
}

type Anchor = { seq: number; offset: number };
type Bookmark = Anchor & { revision: string; expanded: number[] };
export type ReadingPlaces = Map<string, Bookmark>;
type Direction = 'recent' | 'older' | 'newer' | 'poll';
const LIMIT = 150;

function anchor(el: HTMLElement): Anchor | null {
  const top = el.getBoundingClientRect().top;
  for (const row of el.querySelectorAll<HTMLElement>('[data-seq]')) {
    const rect = row.getBoundingClientRect();
    if (rect.bottom > top) return { seq: Number(row.dataset.seq), offset: rect.top - top };
  }
  return null;
}

// Own the read loop for the whole binding, including Terminal review. The
// visual feed can disappear while a grant or identity check is in flight.
function ConversationBinding({ identity, places, reading, references, validated, unavailable }: {
  reading: boolean; references: ReferenceMatcher | null; validated: () => void;
  identity: Conversation; places: ReadingPlaces; unavailable: () => void;
}) {
  const key = JSON.stringify(identity);
  const [saved] = useState(() => places.get(key));
  const view = useRef<HTMLDivElement>(null);
  const [page, setPage] = useState<Page>();
  const [expanded, setExpanded] = useState(() => new Set(saved?.expanded));
  const expandedRef = useRef(expanded);
  expandedRef.current = expanded;
  const [following, setFollowing] = useState(!saved);
  const follow = useRef(!saved);
  const restore = useRef<Anchor | null>(saved ?? null);
  const position = useRef<Anchor | null>(saved ?? null);
  const request = useRef<(direction: Direction) => void>(() => {});
  const rows = useMemo(() => timeline(page?.events ?? []), [page]);

  function track(bottom: boolean) {
    follow.current = bottom;
    setFollowing(bottom);
  }

  // This component is keyed by the complete binding. One request at a time,
  // even when an operator asks for history during a poll.
  useLayoutEffect(() => {
    let live = true;
    let current: Page | undefined;
    let busy = false;
    let queued: Direction | undefined;
    let timer: ReturnType<typeof setTimeout>;
    let probe = 0;
    async function load(direction: Direction) {
      if (busy) { queued = direction; return; }
      clearTimeout(timer);
      busy = true;
      const older = direction === 'older';
      const recent = direction === 'recent';
      const last = current?.events[current.events.length - 1]?.seq ?? 0;
      const paused = direction === 'poll' && current && !follow.current && current.hasNewer;
      try {
        const next = await readPage(identity, recent ? null : current?.revision ?? saved?.revision ?? null,
          older ? current?.events[0]?.seq ?? null : null,
          recent || older ? null : paused ? Math.max(last, probe) : current ? last : (saved?.seq ?? 1) - 1);
        if (!live) return;
        if (!current) validated();
        if (next.reset || recent) {
          probe = 0;
          track(true);
          setExpanded(new Set());
          current = next;
        } else if (!current) {
          current = next;
        } else if (direction === 'poll' && !follow.current && (paused || current.events.length + next.events.length > LIMIT)) {
          probe = next.events[next.events.length - 1]?.seq ?? probe;
          if (!current.hasNewer && next.events.length) current = { ...current, hasNewer: true };
        } else if (next.events.length) {
          const merged = older ? [...next.events, ...current.events] : [...current.events, ...next.events];
          const overflow = merged.length > LIMIT;
          current = {
            ...next,
            events: older ? merged.slice(0, LIMIT) : merged.slice(-LIMIT),
            hasOlder: older ? next.hasOlder : overflow || current.hasOlder,
            hasNewer: older ? overflow || current.hasNewer : next.hasNewer,
          };
          if (overflow) {
            const kept = new Set(current.events.map(e => e.seq));
            setExpanded(old => new Set([...old].filter(seq => kept.has(seq))));
          }
        } else if (!older && current.hasNewer !== next.hasNewer) {
          // The index can finish a pending read without another visible event.
          current = { ...current, hasNewer: next.hasNewer };
        }
        if ((older || direction === 'newer') && !next.reset) track(false);
        if (!follow.current && view.current) restore.current = anchor(view.current) ?? restore.current;
        setPage(current);
        busy = false;
        if (queued) {
          const action = queued;
          queued = undefined;
          void load(action);
        } else {
          timer = setTimeout(() => void load('poll'), current.hasNewer && follow.current && next.events.length ? 0 : 1000);
        }
      } catch {
        if (live) { current = undefined; places.delete(key); unavailable(); }
      }
    }
    request.current = load;
    void load(saved ? 'poll' : 'recent');
    return () => {
      live = false;
      clearTimeout(timer);
      if (!current) return;
      const point = !follow.current && ((view.current && anchor(view.current)) ?? position.current);
      if (point) {
        places.set(key, { ...point, expanded: [...expandedRef.current], revision: current.revision });
      } else places.delete(key);
    };
  }, [key]);

  useLayoutEffect(() => {
    const el = view.current!;
    if (!page || !reading) return;
    if (follow.current) el.scrollTop = el.scrollHeight;
    else if (restore.current) {
      const { seq, offset } = restore.current;
      const target = rows.find(row => includes(row, seq));
      const row = target && el.querySelector<HTMLElement>(`[data-seq="${target.seq}"]`);
      if (row) el.scrollTop += row.getBoundingClientRect().top - el.getBoundingClientRect().top - offset;
    }
    position.current = follow.current ? null : anchor(el);
    restore.current = null;
  }, [page, expanded, reading]);

  useLayoutEffect(() => {
    if (!reading) restore.current = position.current;
  }, [reading]);

  if (!reading) return null;
  return <div className="hs-conversation"><div className="hs-feed">
    <div className="hs-feed-scroll" ref={view} role="region" aria-label="Conversation" tabIndex={0}
      onScroll={e => {
        const el = e.currentTarget;
        const bottom = el.scrollHeight - el.scrollTop - el.clientHeight < 12;
        if (!bottom || !page?.hasNewer) track(bottom);
        if (!follow.current) position.current = anchor(el) ?? position.current;
      }}>
      {!page ? 'Loading conversation…' : !rows.length ? 'No recorded messages yet.' : null}
      {page?.hasOlder && <button type="button" onClick={() => request.current('older')}>Load earlier</button>}
      {rows.map(row => <Entry provider={identity.provider} key={row.seq} row={row} references={references}
        latest={!page?.hasNewer && row === rows[rows.length - 1]} open={[...expanded].some(seq => includes(row, seq))} toggle={() => {
        track(false);
        restore.current = anchor(view.current!);
        const next = new Set(expanded);
        for (const seq of expanded) if (includes(row, seq)) next.delete(seq);
        if (next.size === expanded.size) next.add(row.seq);
        setExpanded(next);
      }}/>)}
      {page?.hasNewer && <button type="button" onClick={() => request.current('newer')}>Load newer</button>}
    </div>
    {!following && <button type="button" className="hs-latest" onClick={() => request.current('recent')}>Jump to latest ↓</button>}
  </div></div>;
}

// The place in a pane's title for its session's view switch. The session is
// mounted only while its pane is on screen, so the switch is the session's and
// is drawn from there into the title.
const SwitchPlace = createContext<{ place: HTMLElement | null; setPlace: (el: HTMLElement | null) => void }>({ place: null, setPlace: () => {} });

/** Around a pane's title and its LiveSession */
export function ViewSwitchScope({ children }: { children: ReactNode }) {
  const [place, setPlace] = useState<HTMLElement | null>(null);
  const value = useMemo(() => ({ place, setPlace }), [place]);
  return <SwitchPlace.Provider value={value}>{children}</SwitchPlace.Provider>;
}

/** Where the title shows the switch. A title without one (a plugin's own) leaves it above the terminal */
export function ViewSwitchPlace() {
  return <div className="hs-view-switch-place" ref={useContext(SwitchPlace).setPlace}/>;
}

export function LiveSession({ session, granted, offered = true, enableConversation, linked, places, references = null, drafts, focusTerminal, children }: {
  session: Hosted; granted: boolean; linked: boolean; places: ReadingPlaces; drafts?: ConversationDrafts;
  /** The Beta opt-in can show the switch while transcript reads remain gated. */
  enableConversation?: () => Promise<boolean>;
  offered?: boolean;
  /** The short forms of the session's folder that are links (MCR-455), the same as its terminal gets */
  references?: ReferenceMatcher | null;
  focusTerminal: () => void; children: (reading: boolean) => ReactNode;
}) {
  const localDrafts = useRef<ConversationDrafts>(new Map());
  const known = session.exit || session.harness?.state === 'exited' ? null : conversationOf(session, granted);
  const identity = offered || enableConversation ? known : null;
  // The draft stays in the map for when the view comes back; with the view off nothing else would say so
  const draftKept = !offered && !!known && !!drafts?.has(JSON.stringify(known));
  const [reviewing, review] = useState(false);
  const [verified, verify] = useState(false);
  const switchButton = useRef<HTMLButtonElement>(null);
  const { place } = useContext(SwitchPlace);
  const key = identity && JSON.stringify(identity);
  const terminalHost = useRef<HTMLDivElement>(null);
  const [selected, select] = useState<string | null>(null);
  const [error, setError] = useIncidentState('conversation.read.failed', false, session.id);
  const [hidden, setHidden] = useState(document.hidden);
  useLayoutEffect(() => {
    const visibility = () => setHidden(document.hidden);
    document.addEventListener('visibilitychange', visibility);
    return () => document.removeEventListener('visibilitychange', visibility);
  }, []);
  const composing = offered && !!identity && !!key && selected === key && !linked;
  const attention = session.harness?.attention;
  const prompt = attention?.text || (attention || session.harness?.state === 'waiting' ? 'Check Terminal' : '');
  // The editor only mounts after validation. A terminal draft or prompt
  // must reveal Terminal even while that first read is still pending.
  const needsTerminal = !!prompt || !!session.harness?.draft;
  const reading = composing && !reviewing && !needsTerminal;
  useLayoutEffect(() => {
    if (!composing || hidden) verify(false);
  }, [composing, hidden]);
  useLayoutEffect(() => {
    if (composing && needsTerminal) review(true);
  }, [composing, needsTerminal]);
  useLayoutEffect(() => {
    if (!offered || linked || selected !== key) select(null);
    setError(false);
  }, [key, linked, offered]);
  useLayoutEffect(() => {
    const focused = document.activeElement;
    if (reading && focused instanceof HTMLElement && terminalHost.current?.contains(focused)) focused.blur();
  }, [reading]);
  function terminal() {
    select(null);
    focusTerminal();
  }

  const viewSwitch = identity && <div className="hs-view-switch" role="group" aria-label="Session view">
    {/* In the title only its icon shows (conversation.css): the words would push the name and the ⋯ menu out */}
    {error && <span role="status" title="Transcript unavailable"><TriangleAlert size={14} aria-hidden="true"/><span>Transcript unavailable</span></span>}
    <Button variant="ghost" size="xs" icon={<SquareTerminal size={14}/>} aria-label="Terminal" title="Terminal" aria-pressed={!reading} onClick={terminal}/>
    <Button ref={switchButton} variant="ghost" size="xs" icon={<MessagesSquare size={14}/>} aria-label="Conversation" title={enableConversation ? 'Enable Conversation (Beta) for all sessions and open it here' : "Conversation (Beta): the session's messages, to read"} aria-pressed={reading} onClick={async e => {
      e.currentTarget.focus();
      if (enableConversation && !await enableConversation()) return;
      setError(false);
      review(needsTerminal);
      select(key);
    }}/>
  </div>;

  return <div className="hs-live-session">
    {place ? createPortal(viewSwitch, place) : viewSwitch}
    <div className="hs-live-content">
      <div className="hs-live-terminal" ref={terminalHost} inert={reading}>{children(reading)}</div>
      {composing && !hidden && <ConversationBinding key={key} identity={identity} places={places} reading={reading} references={references}
        validated={() => verify(true)} unavailable={() => { select(null); setError(true); }}/>}
    </div>
    {draftKept && <p className="hs-draft-kept" role="status">The Conversation view is off. Your draft is kept while this window is open: switch the view on in Settings → Features to see it.</p>}
    {composing && prompt && <button type="button" className="hs-handoff" onClick={terminal} title={prompt}>
      <strong>{attention?.kind === 'permission' ? 'Permission requested' : 'Needs attention'} · Open Terminal</strong>
      <span>{prompt}</span>
    </button>}
    {composing && !hidden && verified && <ConversationComposer key={key} binding={key} drafts={drafts ?? localDrafts.current}
      reviewing={!reading} review={() => review(true)} opener={switchButton.current}
      warning={prompt ? 'Resolve the prompt in Terminal before pasting.' : session.harness?.draft ? 'Terminal already has unsent input.' : ''}/>}
  </div>;
}
