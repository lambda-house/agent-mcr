import { useIncidentState } from '../utils/incidents';
import { explicitWork, workUrl } from '../utils/work';
import { useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import { ConfirmDialog } from '@lambda-house/ui';
import type { Hosted } from '../utils/harness';
import { useReferenceRules } from '../utils/referenceLinks';
import { openExternal } from '../utils/tauri';
import { referenceFor, referenceMatcher, webTarget, type ReferenceRules, type WebTarget } from '../utils/terminalLinks';
import { needsYou } from './SessionRow';

/** A reference on a Live row and the address it opens */
export interface RowReference { text: string; url: string }

/** At most this many on a row: the rest stay where they are written */
export const MAX_ROW_REFERENCES = 6;

// Where a web address starts, as `webLinks` finds one: it ends at `addressEnd`
const SCHEME = /(?<![A-Za-z0-9])https?:\/\//gi;
const OPENERS: Record<string, string> = { ')': '(', ']': '[', '}': '{' };

/**
 * Where the address that starts at `start` ends, for what a Live row leaves out
 * as part of it. From each scheme, not each `webLinks` match (one match may run
 * over two table cells, review of 5415193), to the next blank, or a sign that
 * closes an address in text: `<…>`, a table cell's `|` (not an escaped `\|`),
 * quotes, a backtick, or a bracket it did not open (a Markdown link's `)`,
 * review of 9c96e8a). An apostrophe the terminal's address stops at does not
 * end it: what follows is still the address (review of 63e70f2).
 */
export function addressEnd(text: string, start: number): number {
  const open: string[] = [];
  for (let i = start; i < text.length; i++) {
    const c = text[i];
    if (/[\s<>"`]/.test(c) || (c === '|' && text[i - 1] !== '\\')) return i;
    if (c === '(' || c === '[' || c === '{') open.push(c);
    else if (OPENERS[c]) { if (open[open.length - 1] !== OPENERS[c]) return i; open.pop(); }
  }
  return text.length;
}

/**
 * The references a Live row shows as links (MCR-457), under the rules of the
 * session's own folder: those in the text it asks you with, in the waits it
 * registered (what it waits for, and its ref), and its work refs (`jira:KEY`
 * as the key). A whole short form only, built by the terminal's resolver:
 * an address written out stays text, as everywhere outside a terminal, and a
 * form inside one is no reference. Each
 * address once, in that order.
 */
export function rowReferences(h: Hosted, rules: ReferenceRules): RowReference[] {
  const matcher = referenceMatcher(rules);
  if (!matcher) return [];
  const found: RowReference[] = [];
  const add = (text: string, url: string | null) => { if (url && !found.some(f => f.url === url)) found.push({ text, url }); };
  // A reference inside a web address is part of that address, as in the terminal: not one of its own (review of c712990)
  const within = (text: string | undefined) => {
    if (!text) return;
    const web = [...text.matchAll(SCHEME)].map(m => ({ start: m.index, end: addressEnd(text, m.index) }));
    for (const l of matcher(text)) if (!web.some(w => l.start < w.end && w.start < l.end)) add(text.slice(l.start, l.end), l.url);
  };
  if (needsYou(h)) within(h.harness?.attention?.text);
  if (!h.exit) {
    for (const w of h.waits ?? []) {
      within(w.on);
      const ref = w.ref?.trim();
      if (ref) add(ref, referenceFor(ref, rules));
    }
    for (const r of explicitWork(h)) add(r.text, workUrl(r.key, rules));
  }
  return found.slice(0, MAX_ROW_REFERENCES);
}

/**
 * One reference as a link outside a terminal (MCR-457): its own hit area, its
 * address in its title. A click opens the browser as a link in the terminal
 * does (`webTarget`, `openExternal`), and asks first where the terminal would.
 */
export function ReferenceLink({ text, url, className = 'hs-row-ref' }: { text: string; url: string; className?: string }) {
  const [ask, setAsk] = useState<WebTarget | null>(null);
  const [failed, setFailed] = useIncidentState('links.open.failed', '');
  const browse = (href: string) => { setFailed(''); openExternal(href).catch(e => setFailed(String(e))); };
  return <>
    <button type="button" className={className} title={url} onClick={e => {
      e.stopPropagation();
      const target = webTarget(url);
      if (target?.why) setAsk(target);
      else if (target) browse(target.href);
    }}>{text}</button>
    {failed && <small className="hs-row-ref-failed" role="alert">{failed}</small>}
    {/* In the body, as the cockpit's question: inside a details list it would take that list's width and ellipsis, and hide the host (review of efec9c5) */}
    {ask && createPortal(<ConfirmDialog title="Open this link in your browser?" confirmLabel="Open link" cancelIsDefault
      onCancel={() => setAsk(null)} onConfirm={() => { const href = ask.href; setAsk(null); browse(href); }}>
      <dl className="ck-link">
        <dt>Host</dt><dd>{ask.host}</dd>
        <dt>Address</dt><dd>{ask.href}</dd>
      </dl>
      <p>{ask.why}</p>
    </ConfirmDialog>, document.body)}
  </>;
}

/**
 * The row's references as links, on a line of their own in the row's `<li>`,
 * after its button: a link inside the button would select the session as well
 * (review 19520, P2-1). `HostedRow` draws none: it is also the lead row in the
 * cockpit, the Journal and the palette, where a reference stays text (P1-1).
 */
export function RowReferences({ hosted: h, label }: { hosted: Hosted; label: string }) {
  const rules = useReferenceRules(h.cwd);
  const refs = useMemo(() => (rules ? rowReferences(h, rules) : []), [h, rules]);
  // Compare final destinations after the cap. A wait can already have
  // supplied a link, and two projects can have the same change number.
  const plain = h.exit ? [] : explicitWork(h).filter(r => {
    const url = workUrl(r.key, rules);
    return !url || !refs.some(link => link.url === url);
  });
  if (!refs.length && !plain.length) return null;
  return (
    <p className="hs-row-refs" aria-label={`References of ${label}`}>
      {refs.map(r => <ReferenceLink key={r.url} text={r.text} url={r.url}/>)}
      {plain.map(r => <span key={r.key}>{r.text}</span>)}
    </p>
  );
}

/** A session's ticket keys (Session usage, Tickets): a key the setting of its folder names is a link, the rest text. */
export function TicketKeys({ keys, cwd }: { keys: string[]; cwd: string }) {
  const rules = useReferenceRules(cwd);
  return <>{keys.map((key, i) => {
    const url = rules && referenceFor(key, rules);
    return <span key={key} className="hs-ticket">{url ? <ReferenceLink text={key} url={url}/> : key}{i < keys.length - 1 && ', '}</span>;
  })}</>;
}
