import { useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { Button, Notice } from '@lambda-house/ui';
import { ActionRow } from './CockpitPanel';
import { formatAge } from '../utils/agent';
import { foldRows, named } from '../utils/cockpit';
import { markText, type Need, type NeedsList as Needs } from '../utils/needs';
import type { Cockpit, CockpitAction, Hosted } from '../utils/harness';

/**
 * The "N need you" button over the session list and the list it opens
 * (MCR-568). Both are drawn from one `needsList`, so the number is always the
 * number of rows under "Needs you". The rows are the cockpit's own
 * (`ActionRow`): a choice goes by ids to the service, which places it unsent.
 * Nothing here needs a Supervisor or the supervision flag.
 */

/** The shared read as the button and the list tell it: "nothing needs you" is a claim, made only after a good read. */
export interface NeedsRead { cockpit: Cockpit | null; error: string }

/** How long a card opened from a link stays marked (MCR-219) */
export const TARGET_MARK_MS = 2500;
/** How long a click on a link waits for its card to be drawn */
const TARGET_WAIT_MS = 5000;
/** A mouse click this soon after rows came, went or moved is dropped: it was aimed at what stood there before */
export const SETTLE_MS = 500;

const count = (n: number) => `${n} need${n === 1 ? 's' : ''} you`;

export function NeedsButton({ list, read, open, anchor, onToggle }: { list: Needs; read: NeedsRead; open: boolean; anchor: RefObject<HTMLButtonElement | null>; onToggle: () => void }) {
  const needs = list.needs.length;
  const text = read.error ? 'could not be read' : !read.cockpit ? 'reading…' : count(needs);
  const done = list.done.length ? `${list.done.length} done to look at` : '';
  const name = [read.error ? 'What needs you could not be read' : !read.cockpit ? 'Reading what needs you' : text, done].filter(Boolean).join(', ');
  return (
    <Button ref={anchor} variant="ghost" size="xs" className={`nl-button${read.error || needs ? ' needs' : ''}`} aria-haspopup="dialog" aria-expanded={open} aria-label={name} title={name} onClick={onToggle}>
      {text}{!needs && done && <span className="nl-dot" aria-hidden/>}
    </Button>
  );
}

const NOT_READ: Cockpit = { schema: 1, version: 0, updated: 0, tracks: [], actions: [], sessions: {} } as Cockpit;

const keyOf = (a: CockpitAction) => `${a.by ?? ''}:${a.id}:${a.updated ?? 0}`;

function DoneRow({ h, name, onOpen }: { h: Hosted; name: string; onOpen: (id: string) => void }) {
  const [whole, setWhole] = useState(false);
  const { text, since, report } = h.harness!.attention!;
  return (
    <li className="ck-action behind" data-done={h.id}>
      <div className="ck-action-head">
        <button type="button" className="nl-open" aria-expanded={h.exit ? whole : undefined} title={h.exit ? 'Show what it reported' : `Open ${name}`} onClick={() => (h.exit ? setWhole(w => !w) : onOpen(h.id))}>
          <span className="nl-session">{name}</span> <strong>{report ? 'Done' : 'Notice'}</strong>
        </button>
        {h.exit && <span className="ck-live answered">ended</span>}
        <span className="ck-age">{formatAge(since)}</span>
      </div>
      <p className={whole ? 'ck-fact' : 'ck-fact nl-cut'}>{markText(text)}</p>
    </li>
  );
}

/**
 * `focus` asks for a need's card (`<part>/<id>`, from a link in a terminal,
 * MCR-219): its publisher's rows unfold, and the card is scrolled to, gets
 * the keyboard and is marked for a moment. Nothing is answered or placed for
 * it. `onOpen` opens a session as its row does; `onPlaced` says in which
 * session's box a click here placed a line; `onSeen` takes exactly the marks
 * it is given (id and `since`) off, by the gated `acknowledge`.
 */
export default function NeedsList({ list, read, hosted, label, anchor, focus, onOpen, onPlaced, onSeen, onClose }: {
  list: Needs; read: NeedsRead; hosted: Hosted[]; label: (h: Hosted) => string; anchor: RefObject<HTMLButtonElement | null>; focus: { key: string; at: number } | null;
  onOpen: (id: string) => void; onPlaced: (id: string, shown: boolean) => void; onSeen: (marks: { id: string; since: number }[]) => Promise<void>; onClose: () => void;
}) {
  const { needs, behind, done } = list;
  const cockpit = read.cockpit ?? NOT_READ;
  const box = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;

  // In the page's body and placed by the button: the list's pane boxes in and cuts what stands inside it (MCR-105)
  const [at, setAt] = useState({ left: 8, top: 48 });
  useLayoutEffect(() => {
    const place = () => {
      const button = anchor.current?.getBoundingClientRect();
      const width = box.current?.getBoundingClientRect().width ?? 0;
      // No button on screen (the list's pane is folded away, or a plugin draws it): the window's top left
      if (button?.height) setAt({ left: Math.max(4, Math.min(button.left, window.innerWidth - width - 4)), top: button.bottom + 4 });
    };
    place();
    window.addEventListener('resize', place);
    return () => window.removeEventListener('resize', place);
  }, [anchor]);

  // The keyboard comes here at once, also from the terminal a link was clicked in, and goes back on Escape
  const before = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (document.activeElement instanceof HTMLElement && document.activeElement !== document.body && !box.current?.contains(document.activeElement)) before.current = document.activeElement;
    box.current?.focus();
  }, []);
  useEffect(() => {
    const inside = (node: EventTarget | null) => node instanceof Node && (!!box.current?.contains(node) || !!anchor.current?.contains(node));
    // The question before a link opens is a dialog of its own over the list: its clicks and keys are not the list's
    const asked = () => !!document.querySelector('[aria-modal="true"]');
    const press = (e: PointerEvent) => { if (!inside(e.target) && !asked()) close.current(); };
    const key = (e: KeyboardEvent) => {
      if (e.defaultPrevented || asked() || !(inside(e.target) || e.target === document.body)) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        const back = focus ? before.current : anchor.current ?? before.current;
        close.current();
        (back?.isConnected ? back : anchor.current)?.focus();
      }
      if (e.key === 'Tab') {
        const stops = [...box.current?.querySelectorAll<HTMLElement>('button:not([disabled])') ?? []];
        const here = document.activeElement;
        const end = e.shiftKey ? stops[0] : stops[stops.length - 1];
        if (!stops.length || here === end || (e.shiftKey && here === box.current)) { e.preventDefault(); (e.shiftKey ? stops[stops.length - 1] : stops[0])?.focus(); }
      }
    };
    document.addEventListener('pointerdown', press, true);
    document.addEventListener('keydown', key);
    return () => { document.removeEventListener('pointerdown', press, true); document.removeEventListener('keydown', key); };
  }, [anchor, focus]);
  // A row that went with the keyboard on it leaves it here, not nowhere
  const had = useRef(false);
  useEffect(() => {
    if (had.current && document.activeElement === document.body) box.current?.focus({ preventScroll: true });
    had.current = !!box.current?.contains(document.activeElement);
  });

  const [unfolded, setUnfolded] = useState<ReadonlySet<string>>(new Set());
  const unfold = (by: string) => setUnfolded(u => (u.has(by) ? u : new Set([...u, by])));
  const [pending, setPending] = useState<{ key: string; at: number } | null>(null);
  const [target, setTarget] = useState<{ key: string; at: number } | null>(null);
  useEffect(() => {
    if (!focus) return;
    unfold(focus.key.slice(0, focus.key.indexOf('/')));
    setPending(focus);
  }, [focus]);
  useEffect(() => {
    if (!pending) return;
    const lapse = setTimeout(() => setPending(p => (p === pending ? null : p)), TARGET_WAIT_MS);
    return () => clearTimeout(lapse);
  }, [pending]);
  useEffect(() => {
    if (!pending) return;
    const card = [...(box.current?.querySelectorAll<HTMLElement>('[data-need]') ?? [])].find(el => el.dataset.need === pending.key);
    if (!card) return;
    setPending(null);
    setTarget(pending);
    card.scrollIntoView?.({ block: 'nearest' });
    card.focus({ preventScroll: true });
  });
  useEffect(() => {
    if (!target) return;
    const clear = setTimeout(() => setTarget(null), TARGET_MARK_MS);
    return () => clearTimeout(clear);
  }, [target]);

  // What stands where. A button names its own row's action, so a click cannot reach another's text; but a read may
  // put another row under the pointer just before the press, and that press was not meant for it
  const standing = useMemo(() => [read.error ? '!' : '', ...[...needs, ...behind.map((action): Pick<Need, 'action' | 'ended'> => ({ action }))].map(({ action: a, ended }) => `${keyOf(a)}:${a.live?.prompt ? 1 : 0}:${ended ? 1 : 0}`), ...done.map(h => `${h.id}:${h.harness!.attention!.since}`)].join(' '), [read.error, needs, behind, done]);
  const stood = useRef(standing);
  const moved = useRef(0);
  useLayoutEffect(() => { if (stood.current !== standing) { stood.current = standing; moved.current = Date.now(); } }, [standing]);

  const [said, setSaid] = useState('');
  const [busy, setBusy] = useState(false);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  const seen = (rows: Hosted[]) => {
    if (busy) return;
    setBusy(true); setSaid('');
    onSeen(rows.map(h => ({ id: h.id, since: h.harness!.attention!.since })))
      .catch(e => { if (alive.current) setSaid(e instanceof Error ? e.message : String(e)); })
      .finally(() => { if (alive.current) setBusy(false); });
  };

  // A card that holds an ended session's report never folds away, as no row of the harness's own does
  const { shown, folded } = foldRows(needs.filter(n => !n.ended).map(n => n.action), unfolded);
  const open = new Set(shown);
  const row = (a: CockpitAction, n?: Need) => (
    <ActionRow key={keyOf(a)} action={a} cockpit={cockpit} hosted={hosted} label={label} onSession={onOpen} onPlaced={onPlaced} target={target?.key ?? null} inList={n}>
      {n?.ended && <p className="ck-buttons"><Button variant="ghost" size="xs" wrap className="ck-do quiet" disabled={busy} onClick={() => seen([n.ended!])}>Mark as seen</Button></p>}
    </ActionRow>
  );
  return createPortal(
    <div ref={box} className="nl-list session-cockpit" role="dialog" aria-label="What needs you" tabIndex={-1} style={{ left: at.left, top: at.top, maxHeight: `calc(100vh - ${at.top + 8}px)` }}
      onClickCapture={e => { if (e.detail > 0 && e.currentTarget.contains(e.target as Node) && Date.now() - moved.current < SETTLE_MS) { e.preventDefault(); e.stopPropagation(); } }}>
      {read.error && <div className="nl-notice"><Notice tone="danger" title="What needs you could not be read">{read.error}{read.cockpit && needs.length > 0 ? '. The rows here are from the last good read.' : ''}</Notice></div>}
      {said && <div className="nl-notice"><Notice tone="danger" title="Not marked as seen">{said}</Notice></div>}
      <section aria-label="Needs you">
        <h3>Needs you{needs.length > 0 && ` · ${needs.length}`}</h3>
        {!needs.length && !read.error && <p className="ck-empty">{read.cockpit ? 'Nothing needs you.' : 'Reading…'}</p>}
        <ul className="ck-actions">{needs.filter(n => n.ended || open.has(n.action)).map(n => row(n.action, n))}</ul>
        {[...folded].map(([by, n]) => <Button key={by} variant="ghost" size="xs" wrap className="ck-do quiet ck-more" onClick={() => unfold(by)}>{n} more from {named(by, cockpit, hosted, label).name}</Button>)}
      </section>
      {behind.length > 0 && <section aria-label="Answered or ended since">
        <h3 title="You typed in that session after this was published, or the session ended. Its publisher was told; not counted">Answered or ended since</h3>
        <ul className="ck-actions">{behind.map(a => row(a))}</ul>
      </section>}
      {done.length > 0 && <section aria-label="Done">
        <h3 className="nl-done">Done · {done.length}<Button variant="ghost" size="xs" disabled={busy} onClick={() => seen(done)}>Mark all seen</Button></h3>
        <ul className="ck-actions">{done.map(h => <DoneRow key={`${h.id}:${h.harness!.attention!.since}`} h={h} name={label(h)} onOpen={onOpen}/>)}</ul>
      </section>}
    </div>,
    document.body,
  );
}
