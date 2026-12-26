import { incident, useIncidentState } from '../utils/incidents';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { Button, ConfirmDialog, keepSame } from '@lambda-house/ui';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { HostedRow } from './SessionRow';
import { formatAge } from '../utils/agent';
import { ACTION_KIND, ROOT_PART, actionSource, ageTitle, belowCount, clickable, hasEntries, ownBoard, harnessChips, harnessSaw, isOld, liveFacts, named, oneView, shownUrgency, staleMarks, stillAwaits, trackPublisher, trackStateShown, trackWaits, type Named, type NeedGroup } from '../utils/cockpit';
import { harnessApi, isSupervisor, type Cockpit, type CockpitAct, type CockpitAction, type CockpitLink, type CockpitRefOn, type CockpitRow, type CockpitTrack, type Hosted } from '../utils/harness';
import { markText, type ActionWord } from '../utils/needs';
import { useReferenceResolver } from '../utils/referenceLinks';
import { cockpitOpens } from '../utils/terminalLinks';

/**
 * The cockpit above the Supervisor's terminal (MCR-96): every session's
 * tracks. What needs the person is in the "N need you" list (NeedsList,
 * MCR-568), and on a session's own board under the track it belongs to, with
 * what belongs to no track first, as Unassigned (MCR-131). Both draw a need
 * with the one `ActionRow` here. It only reads. What a session
 * published is shown as its text with who said it and when; what the harness
 * knows of a session is drawn as a chip (`ck-live`) and comes from the session
 * list at every display.
 *
 * Clicks (MCR-97) name an action by ids and the stamp on screen; the service
 * acts on its own stored text after checking it again. A click never sends:
 * a line is placed in an input box unsent and the person presses Enter. The
 * page gives no text, session, link or command to the backend.
 */

const HEIGHT_KEY = 'hs-cockpit-height';
const CLOSED_KEY = 'hs-cockpit-closed';
/** A session's board keeps its own height and collapse, one for every session's board */
const BOARD_HEIGHT_KEY = 'hs-board-height';
const BOARD_CLOSED_KEY = 'hs-board-closed';
const DEFAULT_HEIGHT = 260;
const MIN_HEIGHT = 90;
/** The terminal under it keeps at least this much */
const TERMINAL_MIN = 140;

const stored = (key: string) => { try { return localStorage.getItem(key); } catch { return null; } };
const store = (key: string, value: string) => { try { localStorage.setItem(key, value); } catch { /* the height is a convenience */ } };

/** A session's name as a link to it; plain text when it cannot be opened any more. */
function SessionLink({ who, onSession }: { who: Named; onSession: (id: string) => void }) {
  // Running by the service's word, not in the list yet: named, and not called ended
  if (!who.hosted && who.standing === 'running') return <span className="ck-session you" title={`${who.name}: not in the session list yet`}>{who.name}</span>;
  // A gone session the cockpit kept no name of is said in words, its id only in the tooltip (MCR-127)
  if (!who.hosted && who.standing === 'gone' && who.name === who.id) return <span className="ck-session gone" title={`mcr:${who.id}: the harness has no such session any more`}>a gone session</span>;
  if (!who.hosted) return <span className="ck-session gone" title={`${who.name}: ${who.standing === 'gone' ? 'the harness has no such session any more' : 'this session ended'}`}>{who.name}{who.standing === 'gone' ? ' (gone)' : ' (ended)'}</span>;
  const h = who.hosted;
  return <button type="button" className="ck-session" title={`Open ${who.name}`} onClick={() => onSession(h.id)}>{who.name}</button>;
}

/** What the harness says of a session now. */
function Live({ h }: { h: Hosted }) {
  return <>{liveFacts(h).map(f => <span key={f} className="ck-live" title="From the harness, now">{f}</span>)}</>;
}

function Stale({ marks }: { marks: string[] }) {
  return marks.length ? <span className="ck-stale" title="Published text is not checked by the harness">{marks.join(' · ')}</span> : null;
}

/**
 * The question before a link opens (MCR-97): host, path and query as the
 * service's parser read them. In the page's body, not in the row: a column of
 * the panel is a container (MCR-105), and a container boxes in what is fixed
 * inside it, so the question could land out of sight.
 *
 * The warning and the host come first: a long path scrolls, and must not push
 * them out of view. An address the agent wrote is never shown as it wrote it,
 * as a look-alike host (a Cyrillic letter in `github.com`) would be read for
 * the real one; only a short form is (at most 40 plain characters), below the
 * parser's parts.
 */
function LinkQuestion({ link, from, reference, written, onCancel, onOpen }: { link: CockpitLink; from: string; reference?: string; written?: boolean; onCancel: () => void; onOpen: () => void }) {
  const short = reference !== undefined && !written;
  return createPortal(
    <ConfirmDialog title="Open this link in your browser?" confirmLabel="Open link" cancelIsDefault onCancel={onCancel} onConfirm={onOpen}>
      {!link.known && <p className="ck-link-warn" role="alert">Look twice: this is neither GitHub nor the page of one issue on a Jira site you named in Settings → Links, or the path is one where you sign in, grant an app access or change an account, or is written in an unusual way{reference !== undefined ? ', or it names a project Settings → Links does not name' : ''}. Open it only if you know this address and expected it.</p>}
      <dl className="ck-link">
        <dt>Host</dt><dd>{link.host}</dd>
        <dt>Path</dt><dd>{link.path || '/'}</dd>
        <dt>Query</dt><dd>{link.query || '(none)'}</dd>
        {short && <><dt>Reference</dt><dd>{reference}</dd></>}
      </dl>
      {short
        ? <p>{from ? `Published ${from}.` : ''} An agent wrote this reference; the address is what Settings → Links names for it in that session's folder. It acts with what your browser is signed in to.</p>
        : <p>{from ? `Published ${from}.` : ''} An agent wrote this address. A link can carry data out in its path or query, and it acts with what your browser is signed in to.</p>}
    </ConfirmDialog>,
    document.body,
  );
}

/** A list shows this many references before "N more": many buttons would wear the question down (review c19520, P3-2) */
export const MAX_SHOWN_REFS = 6;

/** The folder a part's references resolve in: its publisher's, the Supervisor session's for the root part (MCR-457). */
export function publisherFolder(by: string | undefined, hosted: Hosted[]): string | undefined {
  if (!by) return undefined;
  const h = by === ROOT_PART ? hosted.find(x => !x.exit && isSupervisor(x)) : hosted.find(x => x.id === by);
  return h?.cwd || undefined;
}

/**
 * References a session published (MCR-457): each one that resolves under the
 * setting of its publisher's folder, and that the cockpit would open, is a
 * button; the rest stay text. A click names the reference by its place (part,
 * track or need, stamp and index); the service resolves it again from its
 * stored text, the question shows where it goes, and only then it opens.
 */
function RefList({ refs, by, id, updated, on, hosted, from, label }: { refs: { text: string; index: number }[]; by?: string; id: string; updated?: number; on: CockpitRefOn; hosted: Hosted[]; from: string; label?: string }) {
  const resolve = useReferenceResolver();
  const [link, setLink] = useState<{ link: CockpitLink; index: number; text: string; written: boolean; question?: number } | null>(null);
  const [said, setSaid] = useState<{ text: string; bad: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const [all, setAll] = useState(false);
  const alive = useRef(true);
  // Set again on mount: StrictMode runs the cleanup and the setup once more (review of c712990)
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  // The publisher's folder: no folder (a publisher gone, no Supervisor for the root part), no button, as the service refuses
  const cwd = publisherFolder(by, hosted);
  const act = (what: 'ref_link' | 'ref_open', index: number, text: string, question?: number) => {
    if (!by || !updated || busy) return;
    setBusy(true); setSaid(null);
    Promise.resolve().then(() => harnessApi.cockpitAct(by, id, updated, what, index, on, question))
      .then(done => {
        if (!alive.current) return;
        if (done.link) setLink({ link: done.link, index, text, written: !!done.written, question: done.question });
        if (done.opened) setSaid({ text: `Opened ${done.opened} in your browser.`, bad: false });
      })
      .catch(e => { if (alive.current) setSaid({ text: incident('cockpit.action.failed', String(e)), bad: true }); })
      .finally(() => { if (alive.current) setBusy(false); });
  };
  return (
    <span className="ck-refs" aria-label={label}>
      {(all ? refs : refs.slice(0, MAX_SHOWN_REFS)).map(({ text, index }, i) => {
        const address = !cwd ? null : text.startsWith('https://') ? text : resolve(text, cwd);
        const opens = !!address && !!by && !!updated && cockpitOpens(address);
        return (
          <span key={index}>
            {i > 0 && ', '}
            {opens
              ? <button type="button" className="ck-ref" title={`${address}: you are shown where it goes first`} disabled={busy} onClick={() => act('ref_link', index, text)}>{text}</button>
              : text}
          </span>
        );
      })}
      {refs.length > MAX_SHOWN_REFS && !all && <>{', '}<button type="button" className="ck-ref ck-ref-more" onClick={() => setAll(true)}>{refs.length - MAX_SHOWN_REFS} more</button></>}
      {said && <span className={said.bad ? 'ck-said bad' : 'ck-said'} role={said.bad ? 'alert' : 'status'}> {said.text}</span>}
      {link && <LinkQuestion link={link.link} from={from} reference={link.text} written={link.written} onCancel={() => setLink(null)} onOpen={() => { const { index, text, question } = link; setLink(null); act('ref_open', index, text, question); }}/>}
    </span>
  );
}

/**
 * Enter is still down after a key press placed a line: the repeats of that
 * one press must not send it from the terminal that takes the keyboard next.
 * Until the key comes up, or another press.
 */
export function holdRepeatedEnter() {
  const stop = () => { window.removeEventListener('keydown', down, true); window.removeEventListener('keyup', stop, true); };
  const down = (e: KeyboardEvent) => {
    if (!e.repeat) { stop(); return; }
    if (e.key === 'Enter') { e.preventDefault(); e.stopImmediatePropagation(); }
  };
  window.addEventListener('keydown', down, true);
  window.addEventListener('keyup', stop, true);
}

/** How the "N need you" list draws a row (MCR-568): its word first, and the session with the title as one button. */
export interface InList {
  word: ActionWord;
  /** The ended session whose report this row holds. On a row of its own a click shows the text instead of opening a session; a need's card says it under its title */
  ended?: Hosted;
}

/**
 * One need. `onPlaced`: a click here placed a line in that session's box
 * (`shown` is false when the row was gone by then); without it the session
 * opens, as on a board.
 */
export function ActionRow({ action: a, cockpit, hosted, label, onSession, onPlaced, target, inList, children }: { action: CockpitAction; cockpit: Cockpit; hosted: Hosted[]; label: (h: Hosted) => string; onSession: (id: string) => void; onPlaced?: (id: string, shown: boolean) => void; target?: string | null; inList?: InList; children?: ReactNode }) {
  const who = (id: string) => named(id, cockpit, hosted, label);
  const at = a.where?.session ? who(a.where.session) : null;
  const publisher = a.by ? who(a.by) : null;
  // An action the harness knows to be behind keeps its text and loses its urgency
  const awaits = stillAwaits(a);
  const urgency = shownUrgency(a);
  // What the harness knows of the session, on this row: merged into a published one, or how long a line stood (MCR-118)
  const chips = harnessChips(a);
  const heldSince = a.derived === 'held' ? a.since : a.live?.held;
  // What a click did, or why the service refused it: said on the row, in the service's words
  const [said, setSaid] = useState<{ text: string; bad: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const [explain, setExplain] = useState(false);
  const [link, setLink] = useState<{ link: CockpitLink; question?: number } | null>(null);
  const alive = useRef(true);
  // Set again on mount, as RefList does: StrictMode runs the cleanup once more
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  // A click names the action by ids and the stamp that is on screen; nothing of its text leaves the page
  const act = (what: CockpitAct, option?: number, ...asked: [on?: undefined, question?: number]) => {
    if (!a.by || !a.updated || busy) return;
    setBusy(true); setSaid(null);
    Promise.resolve().then(() => harnessApi.cockpitAct(a.by!, a.id, a.updated!, what, option, ...asked))
      .then(done => {
        if (done.placed) { holdRepeatedEnter(); onPlaced?.(done.placed, alive.current); }
        if (!alive.current) return;
        if (done.link) setLink({ link: done.link, question: done.question });
        if (done.placed) {
          setSaid({ text: `Placed in the input box of ${who(done.placed).name}, not sent. Press Enter there to send it, or delete it there.`, bad: false });
          if (!onPlaced) onSession(done.placed);
        }
        if (done.opened) setSaid({ text: `Opened ${done.opened} in your browser.`, bad: false });
        if (done.copied) setSaid({ text: 'Copied. Nothing was run.', bad: false });
      })
      .catch(e => { if (alive.current) setSaid({ text: incident('cockpit.action.failed', String(e)), bad: true }); })
      .finally(() => { if (alive.current) setBusy(false); });
  };
  const clearHold = () => {
    if (!a.where?.session || !heldSince || busy) return;
    setBusy(true); setSaid(null);
    harnessApi.clearDraft(a.where.session, heldSince)
      .then(() => { if (alive.current) setSaid({ text: 'Hold cleared.', bad: false }); })
      .catch(e => { if (alive.current) setSaid({ text: incident('cockpit.action.failed', String(e)), bad: true }); })
      .finally(() => { if (alive.current) setBusy(false); });
  };
  // A risk the publisher declared adds caution. "reversible" is its claim and is not repeated as a comfort
  const caution = a.risk === 'irreversible' ? 'irreversible' : a.risk === 'spend' ? `spends ${a.amount ?? ''}`.trim() : '';
  // Where a choice lands: the session the action names, else its publisher's own box
  const choiceBox = at ?? publisher;
  const from = publisher ? `from ${publisher.name}` : '';
  // A need's card, as a link in a terminal names it (MCR-219)
  const needKey = a.need && a.by ? `${a.by}/${a.id}` : undefined;
  // In the list a row opens the session it is about: where the answer goes, else who asked
  const opens = (at ?? publisher)?.hosted;
  const ended = a.derived ? inList?.ended : undefined;
  const left = a.derived ? undefined : inList?.ended;
  // What waits at that session's input box too, whatever this row asks (MCR-693)
  const work = (a as CockpitRow).work;
  const name = ended ? label(ended) : (at ?? publisher)?.name;
  // The harness already names the session in prompt and hold titles. Keep the
  // original sentence intact, and fall back to both labels after a rename.
  const prefix = a.derived === 'prompt' ? '' : a.derived === 'held' ? a.title.match(/^.*? for /)?.[0] : undefined;
  const heading = name && prefix !== undefined && a.title.startsWith(prefix + name + ' ')
    ? <strong>{prefix}<span className="nl-session">{name}</span>{a.title.slice(prefix.length + name.length)}</strong>
    : <>{name && <span className="nl-session">{name}</span>} <strong>{a.title}</strong></>;
  const kind = <span className="ck-kind">{ACTION_KIND[a.kind]}</span>;
  return (
    <li className={`ck-action${a.derived ? ' derived' : ''}${!a.derived && harnessSaw(a) ? ' merged' : ''}${awaits ? '' : ' behind'}${needKey && needKey === target ? ' ck-target' : ''}`} data-action={a.id}
      data-need={needKey} tabIndex={needKey ? -1 : undefined}>
      <div className="ck-action-head">
        {inList && <span className={`nl-word ${inList.word.toLowerCase()}`}>{inList.word}</span>}
        {urgency && <span className={`ck-urgency ${urgency}`}>{urgency}</span>}
        {inList && kind}
        {a.ownerTyped && !a.sessionEnded && <span className="ck-live answered" title="From the harness: you pressed Enter in that session's terminal after this was published. Its publisher was told to update it">you typed there {formatAge(a.ownerTyped)}</span>}
        {a.sessionEnded && <span className="ck-live answered" title="From the harness: the session this points you at has ended or is gone. Its publisher was told">its session ended</span>}
        {!inList ? <strong>{a.title}</strong>
          : ended ? <button type="button" className="nl-open" aria-expanded={explain} title="Show what it reported" onClick={() => setExplain(x => !x)}>{heading}</button>
          : opens ? <button type="button" className="nl-open" title={`Open ${name}`} onClick={() => onSession(opens.id)}>{heading}</button>
          : <span className="nl-open">{heading}</span>}
        {ended && <span className="ck-live answered" title="From the harness: the session ended with this report open. It stays here until you mark it as seen">ended</span>}
        {!inList && kind}
        {!inList && at && <SessionLink who={at} onSession={onSession}/>}
        {at?.hosted && <Live h={at.hosted}/>}
        {chips.map(c => <span key={c} className="ck-live harness" title="From the harness, now">{c}</span>)}
        {caution && <span className="ck-risk caution">{caution}</span>}
      </div>
      {a.derived && a.detail && <p className={ended && !explain ? 'ck-fact nl-cut' : 'ck-fact'}>{a.derived === 'wait' ? 'It registered: ' : ''}{a.detail}</p>}
      {a.where?.session && heldSince && <p className="ck-buttons"><Button variant="ghost" size="xs" wrap className="ck-do quiet" disabled={busy} onClick={clearHold}>Clear hold for empty input</Button></p>}
      {left && <p className="ck-fact">{label(left)} ended with this report open: {markText(left.harness?.attention?.text ?? '')}</p>}
      {!a.derived && a.live?.report && <p className="ck-fact">{at ? at.name : 'The session'} reported: {a.live.report.text}</p>}
      {!a.derived && a.live?.waits?.map(w => <p key={w.id} className="ck-fact">{at ? at.name : 'The session'} waits for you, past its time. It registered: {w.on}</p>)}
      {work && <p className="ck-fact">{work}</p>}
      {a.why && <p>{a.why}</p>}
      {/* The whole line, never cut: what is read here is what a click places */}
      {a.say && (
        <div className="ck-click">
          <p className="ck-say"><span>Line for {at ? at.name : 'that session'}:</span> <code>{a.say}</code></p>
          {clickable(a, 'say') && at?.hosted && (
            <p className="ck-buttons">
              <Button variant="secondary" size="xs" wrap className="ck-do" disabled={busy} onClick={() => act('place')}>Place in {at.name}, unsent{caution ? ` (${caution})` : ''}</Button>
              <span className="ck-from">{from}. Nothing is sent: you press Enter there.</span>
            </p>
          )}
          {a.unclickable?.includes('say') && <p className="ck-source">No button: this line holds characters that are not placed by a click. Type it yourself if it is right.</p>}
          {!a.unclickable?.includes('say') && a.live?.prompt && stillAwaits(a) && <p className="ck-source">No button while {at ? at.name : 'that session'} asks at a prompt: answer it there first.</p>}
        </div>
      )}
      {a.options && (
        <div className="ck-click">
          {clickable(a, 'options') && choiceBox?.hosted ? (
            <>
              <p className="ck-buttons ck-choices">
                {a.options.map((o, i) => <Button key={o} variant="secondary" size="xs" wrap className="ck-do" disabled={busy} onClick={() => act('choose', i)}>{o}{o === a.recommended ? ' (recommended by its publisher)' : ''}</Button>)}
              </p>
              <p className="ck-from">{from}. A click places <code>Decision {a.id}: …</code> with your choice in the input box of {choiceBox.name}, unsent{caution ? ` (${caution})` : ''}: you press Enter there.</p>
            </>
          ) : (
            <>
              <ul className="ck-options" aria-label="Options">{a.options.map(o => <li key={o}>{o}{o === a.recommended ? ' (recommended by its publisher)' : ''}</li>)}</ul>
              <p className="ck-source">{a.unclickable?.includes('options') ? 'No buttons: an option holds characters that are not placed by a click.' : a.sessionEnded ? 'No buttons: the session to answer in has ended.' : !awaits ? 'No buttons: this is behind what happened since.' : a.live?.prompt ? `No buttons while ${at ? at.name : 'that session'} asks at a prompt: answer it there first.` : 'No buttons: the session to answer in does not run.'}{!a.sessionEnded && ` Answer in ${choiceBox ? choiceBox.name : 'the publishing session'} yourself.`}</p>
            </>
          )}
        </div>
      )}
      {a.where?.command && (
        <div className="ck-click">
          <p className="ck-say"><span>Command, for you to run yourself:</span> <code>{a.where.command}</code></p>
          {clickable(a, 'command') && <p className="ck-buttons"><Button variant="secondary" size="xs" wrap className="ck-do" disabled={busy} onClick={() => act('copy')}>Copy</Button><span className="ck-from">{from}. It is copied, never run.</span></p>}
        </div>
      )}
      {a.where?.url && (
        <div className="ck-click">
          <p className="ck-say"><span>Link:</span> <code>{a.where.url}</code></p>
          {clickable(a, 'url')
            ? <p className="ck-buttons"><Button variant="secondary" size="xs" wrap className="ck-do" disabled={busy} onClick={() => act('link')}>Open link…</Button><span className="ck-from">{from}. You are shown where it goes first.</span></p>
            : <p className="ck-source">No button: this is not a link a click opens (https, a public host name, no port).</p>}
        </div>
      )}
      {!a.derived && (a.detail || clickable(a, 'ask')) && (
        <div className="ck-click">
          <p className="ck-buttons">
            {a.detail && <Button variant="ghost" size="xs" wrap className="ck-do quiet" aria-expanded={explain} onClick={() => setExplain(x => !x)}>{explain ? 'Hide the explanation' : 'Explain'}</Button>}
            {clickable(a, 'ask') && publisher?.hosted && <Button variant="ghost" size="xs" wrap className="ck-do quiet" disabled={busy} onClick={() => act('ask')}>Ask {publisher.name} more</Button>}
          </p>
          {explain && a.detail && <p className="ck-detail">{a.detail}</p>}
        </div>
      )}
      {said && <p className={said.bad ? 'ck-said bad' : 'ck-said'} role={said.bad ? 'alert' : 'status'}>{said.text}</p>}
      {children}
      <p className="ck-source">
        <span className={!a.derived && isOld(a) ? 'ck-old' : undefined} title={a.derived ? undefined : ageTitle(a)}>{actionSource(a, publisher ? publisher.name : 'a session')}</span>
        {a.trackMissing && <span className="ck-stale">its track was removed</span>}
        {a.blocks?.length ? <span>blocks: {a.blocks.join(', ')}</span> : null}
        {a.source?.length ? <span>source: {a.source.join(', ')}</span> : null}
        {a.need && a.refs?.length ? <span>refs: <RefList refs={a.refs.map((text, index) => ({ text, index }))} by={a.by} id={a.id} updated={a.updated} on="need" hosted={hosted} from={from}/></span> : null}
        {a.live?.reportOpen === false && <span className="ck-stale">the report it names is closed</span>}
        {!a.derived && <Stale marks={staleMarks(a, cockpit, hosted, label)}/>}
      </p>
      {link && <LinkQuestion link={link.link} from={from} onCancel={() => setLink(null)} onOpen={() => { const { question } = link; setLink(null); act('open', undefined, undefined, question); }}/>}
    </li>
  );
}

type Shared = { cockpit: Cockpit; hosted: Hosted[]; label: (h: Hosted) => string; onSession: (id: string) => void; target: string | null };

/** The Supervisor's cockpit shows no needs (MCR-568): its tracks' groups are empty. */
const NO_NEEDS: NeedGroup = { track: null, rows: [], folded: new Map(), marks: [] };

/** What the harness itself saw among a group's needs, on its header row (MCR-131): a mark, the group stays where it is. */
function Marks({ marks }: { marks: string[] }) {
  return marks.length ? <span className="ck-live harness ck-mark" title="From the harness, now: among this track's needs">{marks.join(' · ')}</span> : null;
}

/** A group's needs, under its line and items, with the publishers folded beyond the first few. */
function Needs({ group, onUnfold, ...shared }: Shared & { group: NeedGroup; onUnfold: (by: string) => void }) {
  if (!group.rows.length && !group.folded.size) return null;
  return (
    <div className="ck-track-needs">
      <ul className="ck-actions">{group.rows.map(a => <ActionRow key={`${a.by ?? ''}:${a.id}:${a.updated ?? 0}`} action={a} {...shared}/>)}</ul>
      {[...group.folded].map(([by, n]) => <Button key={by} variant="ghost" size="xs" wrap className="ck-do quiet ck-more" onClick={() => onUnfold(by)}>{n} more from {named(by, shared.cockpit, shared.hosted, shared.label).name}</Button>)}
    </div>
  );
}

/** What belongs to no track: first in the view, and only when it holds a need. */
function UnassignedRow({ group, onUnfold, ...shared }: Shared & { group: NeedGroup; onUnfold: (by: string) => void }) {
  return (
    <li className="ck-track ck-unassigned" data-group="unassigned">
      <div className="ck-track-line">
        <span className="ck-expand" aria-hidden/>
        <strong className="ck-track-title">Unassigned</strong>
        <span className="ck-track-meta">
          <Marks marks={group.marks}/>
          <span className="ck-role" title="Needs that name no track, and whose session no track leads or is below the lead of">no track</span>
        </span>
      </div>
      <Needs group={group} onUnfold={onUnfold} {...shared}/>
    </li>
  );
}

function TrackRow({ track: t, group, onUnfold, cockpit, hosted, label, onSession, target }: Shared & { track: CockpitTrack; group: NeedGroup; onUnfold: (by: string) => void }) {
  const [open, setOpen] = useState(false);
  const who = (id: string) => named(id, cockpit, hosted, label);
  const lead = who(t.lead);
  const waits = trackWaits(t, id => who(id).name);
  const items = t.items ?? [];
  const state = trackStateShown(t);
  // Who wrote the text, when it is neither the lead nor the Supervisor whose panel this is (MCR-127)
  const publisher = trackPublisher(t);
  const refFrom = `from ${who(t.by).name}`;
  return (
    <li className={`ck-track ${t.state}${state.old ? ' old' : ''}`} data-track={t.id}>
      <div className="ck-track-line">
        <button type="button" className="ck-expand" aria-expanded={open} aria-label={`${open ? 'Hide' : 'Show'} the items of ${t.title}`} disabled={!items.length && !t.refs?.length} onClick={() => setOpen(o => !o)}>
          {open ? <ChevronDown size={12}/> : <ChevronRight size={12}/>}
        </button>
        <span className={`ck-state ${state.tone}`} title={state.tone === 'answered' ? 'From the harness: you pressed Enter in the lead session\'s terminal after this track was published as waiting for you. Its publisher was told to update it' : undefined}>{state.text}</span>
        <strong className="ck-track-title">{t.title}</strong>
        {/* Who leads and when, never cut: beside the title when both fit, else on the next line (MCR-127) */}
        <span className="ck-track-meta">
          <Marks marks={group.marks}/>
          {publisher && <span className="ck-role">lead</span>}
          <SessionLink who={lead} onSession={onSession}/>
          {publisher && <span className="ck-role">by {who(publisher).name}</span>}
          <Stale marks={staleMarks(t, cockpit, hosted, label)}/>
          {t.updated ? <span className={state.old ? 'ck-age ck-old' : 'ck-age'} title={ageTitle(t)}>{formatAge(t.updated)}</span> : null}
        </span>
      </div>
      {t.line && <p className="ck-track-text">{t.line}</p>}
      {waits.length > 0 && <p className="ck-track-text ck-track-waits">waits on {waits.join(', ')}</p>}
      {open && (
        <div className="ck-track-body">
          {lead.hosted && (() => {
            const h = lead.hosted;
            return <button type="button" className="ck-lead" title={`Open ${lead.name}`} onClick={() => onSession(h.id)}><HostedRow hosted={h} label={lead.name}/></button>;
          })()}
          {t.refs?.length ? <p className="ck-source">refs: <RefList refs={t.refs.map((text, index) => ({ text, index }))} by={t.by} id={t.id} updated={t.updated} on="track" hosted={hosted} from={refFrom}/></p> : null}
          <ul>
            {items.map((item, index) => {
              const owner = item.owner === 'human' ? null : who(item.owner);
              const w = item.waitsOn;
              return (
                <li key={item.id} className={`ck-item ${item.state}`}>
                  <span className={`ck-state ${item.state}`}>{item.state}</span>
                  <span className="ck-item-title">{item.ref ? <><RefList refs={[{ text: item.ref, index }]} by={t.by} id={t.id} updated={t.updated} on="item" hosted={hosted} from={refFrom}/>{' '}</> : null}{item.title}</span>
                  {owner ? <SessionLink who={owner} onSession={onSession}/> : <span className="ck-session you">you</span>}
                  {w && (w.derived
                    ? <span className={`ck-live${w.overdue ? ' late' : ''}`} title="A wait the session registered with the harness">waits for {w.what}{w.overdue ? ' (late)' : ''}{w.since ? ` · ${formatAge(w.since)}` : ''}</span>
                    : <span className="ck-waits">waits on {w.kind === 'human' ? 'you' : w.kind === 'session' && w.who ? who(w.who).name : w.what || w.kind}{(w.kind === 'human' || w.kind === 'session') && w.what ? `: ${w.what}` : ''}{w.since ? ` · ${formatAge(w.since)}` : ''}</span>)}
                  {item.next && <span className="ck-line" title={`next: ${item.next}`}>next: {item.next}</span>}
                </li>
              );
            })}
          </ul>
        </div>
      )}
      <Needs group={group} onUnfold={onUnfold} cockpit={cockpit} hosted={hosted} label={label} onSession={onSession} target={target}/>
    </li>
  );
}

/** How long a read of the cockpit may take before the panel says it could not be read (MCR-118). */
export const READ_TIMEOUT_MS = 5000;
export const CLOSED_POLL_MS = 15_000;
export const OPEN_POLL_MS = 2000;
/** A read asked for by a change in the session list comes at least this long after the start of the last one */
export const EXTRA_READ_GAP_MS = 1000;

/** The cockpit as read for the Live view, and whether its panel is collapsed. */
export interface CockpitRead {
  cockpit: Cockpit | null; error: string; closed: boolean;
  toggle: () => void;
}

/**
 * The one read of the cockpit (MCR-219, no second poller: MCR-207). The panel
 * over the Supervisor's terminal, the "N need you" button and its list
 * (MCR-568) and the need links in every terminal take it from here, and the
 * rows of the Live list count their boards from it.
 * `active`: read at all (the Live view is shown). Every two seconds while the panel is open and `shown` (its pane is
 * in the layout), every fifteen seconds otherwise, and not while the window
 * is hidden; at once when the window comes back or the panel opens.
 *
 * `session`: the board of that session instead (its part and those of the
 * sessions below it), with its own collapse; `quickWhen` says whether it has
 * anything to show, else it is read as a closed one is.
 *
 * `also.quick`: something else that shows it is on screen (the list), whatever
 * the panel's collapse. `also.marks`: what of the session list its rows follow
 * from; a change is read without waiting for the slow turn. Never beside a
 * read in flight, and at most one such read in EXTRA_READ_GAP_MS, however
 * many sessions changed.
 */
export function useCockpit(active: boolean, shown = true, session?: string, quickWhen: (c: Cockpit | null) => boolean = () => true, also: { quick?: boolean; marks?: string } = {}): CockpitRead & { reload: () => void } {
  const closedKey = session ? BOARD_CLOSED_KEY : CLOSED_KEY;
  const [cockpit, setCockpit] = useState<Cockpit | null>(null);
  const [error, setError] = useIncidentState('cockpit.read.failed', '');
  const [closed, setClosed] = useState(() => stored(closedKey) === '1');
  const quick = !!also.quick || (shown && !closed && quickWhen(cockpit));
  const reader = useRef<{ load: () => void; changed: () => void } | null>(null);
  useEffect(() => {
    if (!active) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let extra: ReturnType<typeof setTimeout> | undefined;
    // A change came while a read was under way: what that read brings may be older
    let again = false;
    let last = 0;
    const load = () => {
      if (document.hidden || timer !== undefined) return;
      last = Date.now();
      // A read that hangs is said, never covered by the last good one: "nothing needs you" is a claim
      const late = new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error(`no answer from the harness service in ${READ_TIMEOUT_MS / 1000} s`)), READ_TIMEOUT_MS); });
      Promise.race([Promise.resolve().then(() => (session ? harnessApi.cockpit(session) : harnessApi.cockpit())), late])
        .then(c => { if (live) { const next = c && Array.isArray(c.tracks) && Array.isArray(c.actions) ? { ...c, sessions: c.sessions ?? {} } : null; setCockpit(held => keepSame(held, next)); setError(''); } })
        .catch(e => { if (live) setError(String(e instanceof Error ? e.message : e)); })
        .finally(() => { clearTimeout(timer); timer = undefined; if (live && again) { again = false; changed(); } });
    };
    const changed = () => {
      if (timer !== undefined) { again = true; return; }
      extra ??= setTimeout(() => { extra = undefined; if (timer !== undefined) again = true; else load(); }, Math.max(0, last + EXTRA_READ_GAP_MS - Date.now()));
    };
    reader.current = { load, changed };
    document.addEventListener('visibilitychange', load);
    return () => { live = false; reader.current = null; clearTimeout(timer); clearTimeout(extra); document.removeEventListener('visibilitychange', load); };
  }, [active, session]);
  // The turn changes with what is on screen; a read in flight goes on, so there is never a second one beside it
  useEffect(() => {
    if (!active) return;
    reader.current?.load();
    const interval = setInterval(() => reader.current?.load(), quick ? OPEN_POLL_MS : CLOSED_POLL_MS);
    return () => clearInterval(interval);
  }, [active, quick, session]);
  const marks = also.marks ?? '';
  const read = useRef(marks);
  useEffect(() => { if (read.current !== marks) { read.current = marks; reader.current?.changed(); } }, [marks]);
  // Another session's board starts empty: the last one's text is never shown under this name
  useEffect(() => { setCockpit(null); setError(''); }, [session]);
  const toggle = useCallback(() => setClosed(c => { store(closedKey, c ? '0' : '1'); return !c; }), [closedKey]);
  const reload = useCallback(() => reader.current?.changed(), []);
  return { cockpit, error, closed, toggle, reload };
}

/**
 * `read` is the shared read (`useCockpit`); `hosted` is the Live list as it
 * is now; `label` names a session as the list does; `onSession` opens one.
 * `scope`: this is the board of one session (`below`: how many run below it),
 * over that session's own terminal; `read` is then its scoped read. Only a
 * board shows needs; the Supervisor's cockpit shows the tracks (MCR-568).
 */
export default function CockpitPanel({ read, hosted, label, onSession, scope }: { read: CockpitRead; hosted: Hosted[]; label: (h: Hosted) => string; onSession: (id: string) => void; scope?: { session: string; below: number } }) {
  const { cockpit, error, closed, toggle } = read;
  const heightKey = scope ? BOARD_HEIGHT_KEY : HEIGHT_KEY;
  const [height, setHeight] = useState(() => { const n = Number(stored(heightKey)); return Number.isFinite(n) && n >= MIN_HEIGHT ? n : DEFAULT_HEIGHT; });
  const box = useRef<HTMLElement>(null);

  const resize = useCallback((clientY: number) => {
    const el = box.current;
    const room = el?.parentElement?.getBoundingClientRect().height ?? 0;
    if (!el) return;
    const next = Math.round(Math.max(MIN_HEIGHT, Math.min(clientY - el.getBoundingClientRect().top, Math.max(MIN_HEIGHT, room - TERMINAL_MIN))));
    setHeight(next); store(heightKey, String(next));
  }, [heightKey]);

  // Publishers whose rows beyond the first few were unfolded
  const [unfolded, setUnfolded] = useState<ReadonlySet<string>>(new Set());
  const unfold = (by: string) => setUnfolded(u => new Set([...u, by]));

  const view = cockpit && scope ? oneView(cockpit, hosted, unfolded) : null;
  const actions = view?.all ?? [];
  const tracks = cockpit?.tracks ?? [];
  const shared = { cockpit: cockpit!, hosted, label, onSession, target: null };
  // "Nothing needs you" is a claim: made only on a cockpit that was read, and read without an error just now
  // Counted: what still stands, over every track and Unassigned. An action you already typed for is shown, and not counted
  const open = actions.filter(stillAwaits).length;
  const count = error ? 'could not be read' : !cockpit ? 'reading…' : !scope ? '' : open ? `${open} need${open === 1 ? 's' : ''} you` : actions.length ? 'nothing new needs you' : 'nothing needs you';
  return (
    <>
      <section ref={box} className={`ck-panel${closed ? ' closed' : ''}${scope ? ' ck-board' : ''}`} aria-label={scope ? 'Session cockpit' : 'Cockpit'} style={closed ? undefined : { height }}>
        <header className="ck-head">
          <button type="button" className="ck-expand" aria-expanded={!closed} aria-label={closed ? 'Show the cockpit' : 'Hide the cockpit'} onClick={toggle}>
            {closed ? <ChevronRight size={12}/> : <ChevronDown size={12}/>}
          </button>
          <strong>Cockpit</strong>
          {scope && <span className="ck-scope" title="What this session published, and the sessions below it; the Supervisor's cockpit shows every session's">{scope.below ? `this session and ${scope.below} below it` : 'this session'}</span>}
          {count && <span className={error || open ? 'ck-count needs' : 'ck-count'} role={error ? 'alert' : undefined}>{count}</span>}
          {cockpit && <span className="ck-count">{error ? 'last read: ' : ''}{error && actions.length ? `${actions.length} needed you, ` : ''}{tracks.length} track{tracks.length === 1 ? '' : 's'}</span>}
          {cockpit?.updated ? <span className="ck-age" title="When a session last published">published {formatAge(cockpit.updated)}</span> : null}
        </header>
        {!closed && (
          <div className="ck-body">
            {error && <p className="ck-empty" role="alert">The cockpit could not be read: {error}</p>}
            {cockpit && !scope && !tracks.length && <p className="ck-empty">No track is published yet. A session publishes its track with cockpit_publish. What needs you is behind the “need you” button above the sessions.</p>}
            {/* One list (MCR-131): on a board each track with its needs under it, what belongs to no track first */}
            {(view?.unassigned || tracks.length > 0) && <div className="ck-col">
              <h3>{scope ? 'Tracks and needs' : 'Tracks'}</h3>
              <ul className="ck-tracks">
                {view?.unassigned && <UnassignedRow group={view.unassigned} onUnfold={unfold} {...shared}/>}
                {tracks.map((t, i) => <TrackRow key={`${t.by}:${t.id}`} track={t} group={view?.tracks[i] ?? NO_NEEDS} onUnfold={unfold} {...shared}/>)}
              </ul>
            </div>}
          </div>
        )}
      </section>
      {!closed && <div className="ck-resizer" role="separator" aria-orientation="horizontal" aria-label="Resize the cockpit" title="Drag to resize the cockpit"
        onPointerDown={e => { if (e.button === 0) { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); } }}
        onPointerMove={e => { if (e.currentTarget.hasPointerCapture(e.pointerId)) resize(e.clientY); }}/>}
    </>
  );
}

/**
 * A session's board over its own terminal: what that session published for
 * the person, and what the sessions below it published, the same rows and
 * clicks as on the Supervisor's cockpit, which shows every session's. Read only
 * while `shown` (its pane is on screen); drawn only when it holds anything.
 */
export function SessionBoard({ session, shown, hosted, label, onSession }: { session: string; shown: boolean; hosted: Hosted[]; label: (h: Hosted) => string; onSession: (id: string) => void }) {
  const raw = useCockpit(shown, shown, session, c => hasEntries(c && ownBoard(c, session)));
  const cockpit = useMemo(() => raw.cockpit && ownBoard(raw.cockpit, session), [raw.cockpit, session]);
  const read = { ...raw, cockpit };
  if (!hasEntries(cockpit)) return null;
  return <CockpitPanel read={read} hosted={hosted} label={label} onSession={onSession} scope={{ session, below: belowCount(session, hosted) }}/>;
}
