import { useIncidentState } from '../utils/incidents';
import { useEffect, useRef, useState } from 'react';
import { Pencil, Plus } from 'lucide-react';
import { Button } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import { harnessApi, type Hosted } from '../utils/harness';
import { homePath } from '../utils/paths';
import { referenceLinksApi, type ReferenceRead } from '../utils/referenceLinks';
import { applied, conflicts, entries, GROUPS, NOT_TAKEN, placeOf, refOf, removed, restored, type LinkDraft, type LinkEntry, type LinkForm, type LinkMark, type LinkRef } from '../utils/linkTable';
import type { ReferenceSettings } from '../utils/terminalLinks';
import ReferenceLinkDialog from './ReferenceLinkDialog';

export const LINKS_DESCRIPTION = 'Name your Jira site and the repositories in each folder, and what agents write in short (MCR-417, #88, a commit hash) is a link in a session\'s terminal.';
export const LINKS_MORE = 'A click opens the address in your browser. In the cockpit and the list of what needs you a link asks first. On a Jira site named here only the page of one issue, such as /browse/MCR-417, asks without the stronger warning: a board, a filter, a project and any other page there keep it. For an unlisted owner/repo#88, all projects in the folder must share a host and provider. Agent MCR sends nothing to these sites and keeps no key for them. Agents see the forms with whoami. Up to 16 Jira sites and 64 repositories. A folder can have several projects: name one by its project name or alias (frontend !42). With a second project and no default, bare numbers and commit hashes in that folder are no longer links.';

const NOTHING: ReferenceSettings = { jira: [], repos: [] };
const WORST = { error: 2, warn: 1, note: 0 };
const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
/** A row for an entry with nothing to write (a site whose keys were taken out of the file by hand) */
const NO_FORM: LinkForm = { writes: [], opens: null };

/**
 * Settings → Links (MCR-455, as one table since MCR-675): what an agent
 * writes and what it opens, by Jira, GitHub and GitLab, with one dialog to
 * add, change or remove an entry. Each change is saved at once, whole: the
 * setting is read again first, so a change made elsewhere is not written
 * over. A setting that could not be read is never written over. One that was
 * read and is not valid is shown as the file holds it, with what stands in
 * what's way marked; changes are then kept here until the service takes them,
 * and only while the file still is the one the page shows.
 */
/** The service's reason as a sentence: it comes without the full stop */
const sentence = (text: string) => /[.!?]$/.test(text) ? text : `${text}.`;
/** The service's answer as one text: two that are equal show the same file */
const answer = (r: ReferenceRead) => JSON.stringify([r.error ?? '', r.found ?? null, r.settings]);
const GONE = 'That entry was changed or removed meanwhile: the table shows it as it is now, and nothing was saved.';

export default function ReferenceLinksSettings() {
  // What the table shows: the setting, or what a file that is not valid holds
  const [held, setHeld] = useState<ReferenceSettings>(NOTHING);
  const [loaded, setLoaded] = useState(false);
  // A setting the page could not read is never written over
  const [unread, setUnread] = useState(false);
  // reference-links.json is there but not valid: shown until a save replaces it
  const [broken, setBroken] = useIncidentState('settings.links.invalid', '');
  // Why the service refused the last change to a file that is not valid: the change is kept in the table
  const [pending, setPending] = useIncidentState('settings.links.failed', '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useIncidentState('settings.links.failed', '');
  const [note, setNote] = useState<{ text: string; undo?: LinkRef } | null>(null);
  const [more, setMore] = useState(false);
  // The open dialog; `n` makes a new one of each opening, so no field of the last is left in it
  const [dialog, setDialog] = useState<{ editing: LinkRef | null; n: number } | null>(null);
  // The running sessions whose folder may be added: asked once, when the page opens
  const [sessions, setSessions] = useState<Hosted[]>([]);

  // The service's last answer, as the page shows it: a file that is not valid is mended only while it still gives this one
  const seen = useRef('');
  const said = useRef<HTMLParagraphElement>(null);
  const show = (r: ReferenceRead) => {
    seen.current = answer(r);
    setBroken(r.error ?? '');
    setPending('');
    setHeld(r.error ? r.found ?? NOTHING : r.settings);
  };
  useEffect(() => {
    let active = true;
    referenceLinksApi.read().then(r => { if (active) { show(r); setLoaded(true); } })
      .catch(e => { if (active) { setError(String(e)); setUnread(true); setLoaded(true); } });
    harnessApi.list().then(list => { if (active) setSessions(list.filter(h => !h.exit && h.cwd)); }).catch(() => {});
    return () => { active = false; };
  }, []);

  /**
   * One change, saved whole. `saved`: the service took it. `why`: it did
   * not, and nothing changed; unless the file was not valid already, where
   * the change is kept in the table (`kept`) for the next one to complete.
   */
  const change = async (make: (now: ReferenceSettings) => ReferenceSettings | null): Promise<{ saved: boolean; kept: boolean; why: string }> => {
    setBusy(true); setError(''); setNote(null);
    try {
      // As it is now, not as this page read it: another window, or a hand in the file, may have changed it
      const now = await referenceLinksApi.read();
      let base = held;
      if (broken) {
        // Mended from the rows shown here, which may hold changes the service has not taken yet: not over another file
        if (answer(now) !== seen.current) { show(now); return { saved: false, kept: false, why: 'The links file changed meanwhile: the table shows it as it is now, and nothing was saved.' }; }
      } else {
        show(now);
        if (now.error) return { saved: false, kept: false, why: 'The saved links changed meanwhile and are not valid now: look at the table again.' };
        base = now.settings;
      }
      const next = make(base);
      if (!next) return { saved: false, kept: false, why: GONE };
      try {
        show(await referenceLinksApi.save(next));
        return { saved: true, kept: false, why: '' };
      } catch (e) {
        if (!broken) return { saved: false, kept: false, why: String(e) };
        setHeld(next); setPending(String(e));
        return { saved: false, kept: true, why: String(e) };
      }
    } catch (e) { return { saved: false, kept: false, why: String(e) }; }
    finally { setBusy(false); }
  };

  const submit = async (draft: LinkDraft, editing: LinkRef | null) => {
    // An entry another window changed is not the one this dialog shows: nothing is merged into what it became
    let gone = false;
    const done = await change(now => { gone = !!editing && placeOf(now, editing) < 0; return gone ? null : applied(now, draft, editing).settings; });
    if (gone) { setDialog(null); setError(done.why); return null; }
    if (!done.saved && !done.kept) return done.why;
    setDialog(null);
    if (done.saved) setNote({ text: `${editing ? 'Saved' : 'Added'}. Terminals link it from now on.` });
    return null;
  };
  const remove = async (ref: LinkRef) => {
    setDialog(null);
    const got: { taken?: LinkRef } = {};
    const done = await change(now => { const r = removed(now, ref); got.taken = r?.taken; return r?.settings ?? null; });
    if (!done.saved && !done.kept) { setError(done.why); return; }
    const name = ref.list === 'jira' ? ref.entry.site : ref.entry.folder;
    setNote({ text: `Removed ${name}.`, undo: got.taken });
  };
  const undo = async (taken: LinkRef) => {
    const was = note;
    const done = await change(now => restored(now, taken));
    // Not put back: the entry is still on offer
    if (!done.saved && !done.kept) { setError(done.why); setNote(was); }
    else setNote({ text: 'Put back.' });
  };
  /** The rows as they stand, sent once more: the service may not have answered */
  const again = async () => {
    const done = await change(now => now);
    if (done.saved) setNote({ text: 'Saved. Terminals link it from now on.' });
    else if (!done.kept) setError(done.why);
  };
  // The row that had the focus is gone after Remove: Undo takes it
  const offered = note?.undo;
  useEffect(() => { if (offered) said.current?.querySelector('button')?.focus(); }, [offered]);

  if (!loaded) return null;
  const list = entries(held);
  const marks = conflicts(held);
  const marksOf = (e: LinkEntry) => marks.filter(m => m.list === e.list && m.index === e.index);
  const doubtful = new Set(marks.filter(m => m.level === 'warn').map(m => `${m.list} ${m.index}`)).size;
  const open = (e: LinkEntry | null) => { if (!busy && !unread) setDialog(d => ({ editing: e && refOf(held, e.list, e.index), n: (d?.n ?? 0) + 1 })); };
  const level = (of: LinkMark[]) => of.map(m => m.level).sort((a, b) => WORST[b] - WORST[a])[0] ?? '';

  return <SettingsSection title="Links"
    badge={<Button className="hs-links-add" variant="primary" size="sm" icon={<Plus size={14}/>} disabled={busy || unread} onClick={() => open(null)}>Add a link</Button>}
    description={<>{LINKS_DESCRIPTION}{more ? ` ${LINKS_MORE}` : ''} <Button variant="ghost" size="xs" aria-expanded={more} onClick={() => setMore(!more)}>{more ? 'Less' : 'More'}</Button></>}>
    {unread && <p role="alert" className="hs-links-say hs-links-say--error">{`The saved links could not be read, so nothing can be saved over them: ${error}`}</p>}
    {broken && <p role="alert" className="hs-links-say hs-links-say--error">
      {`${sentence(broken)} Nothing is a link until then. `}
      {list.length ? 'What the file holds is below. Rows that stand in each other\'s way are marked; a row refused for its own value is named here only. The file is replaced as soon as all of it is right.' : 'Add a link to replace the file.'}
      {pending && <>{` Not saved yet: ${pending} `}<Button size="xs" disabled={busy} onClick={() => void again()}>Try again</Button></>}
    </p>}
    {doubtful > 0 && <p role="status" className="hs-links-say hs-links-say--warn">{`${count(doubtful, 'row', 'rows')} may not be what you meant: see the note under ${doubtful === 1 ? 'it' : 'each'}.`}</p>}
    {list.length === 0 && !unread && !broken && <p className="hs-links-say">Nothing is set: no ticket, request or commit is a link.</p>}
    {list.length > 0 && <table className="hs-links">
      <colgroup><col className="hs-links-col-writes"/><col/><col className="hs-links-col-in"/><col className="hs-links-col-edit"/></colgroup>
      <thead><tr><th scope="col">An agent writes</th><th scope="col">It opens</th><th scope="col">In</th><th scope="col"><span className="hs-links-hidden">Edit</span></th></tr></thead>
      {GROUPS.map(({ group, label }) => {
        const mine = list.filter(e => e.group === group);
        if (!mine.length) return null;
        return [
          <tbody key={group} className="hs-links-group">
            <tr><th colSpan={4} scope="rowgroup">{label} <span>{group === 'jira' ? count(mine.length, 'site', 'sites') : count(mine.length, 'repository', 'repositories')}</span></th></tr>
          </tbody>,
          ...mine.map(e => {
            const of = marksOf(e), forms = e.forms.length ? e.forms : [NO_FORM];
            return <tbody key={`${e.list} ${e.index}`} className={`hs-links-entry${level(of) ? ` hs-links-entry--${level(of)}` : ''}`} aria-label={e.name} onClick={() => open(e)}>
              {forms.map((f, i) => <tr key={i}>
                <td>{f.writes.length ? f.writes.map((w, n) => <code key={n} className="hs-links-token">{w}</code>) : '—'}</td>
                <td>{f.opens ? <code className="hs-links-address" title={f.opens}>{f.opens.replace(/^https?:\/\//i, '')}</code> : <span className="hs-local-error">{f.writes.length ? `Not a link: ${f.why ?? NOT_TAKEN}` : 'Nothing: the site has no project key'}</span>}</td>
                {i === 0 && <td rowSpan={forms.length} className="hs-links-in" title={e.folder}>{e.folder === undefined ? 'every session' : homePath(e.folder)}</td>}
                {i === 0 && <td rowSpan={forms.length}><Button variant="ghost" size="xs" icon={<Pencil size={13}/>} aria-label={`Edit ${e.name}`} disabled={busy || unread} onClick={ev => { ev.stopPropagation(); open(e); }}/></td>}
              </tr>)}
              {of.length > 0 && <tr className="hs-links-marks"><td colSpan={4}>
                {of.map((m, i) => <p key={i + m.text} className={`hs-links-say hs-links-say--${m.level}`}>{m.text}</p>)}
              </td></tr>}
            </tbody>;
          }),
        ];
      })}
    </table>}
    {!unread && error && <p role="alert" className="hs-links-say hs-links-say--error">{error}</p>}
    {note && <p ref={said} role="status" className="hs-links-say">{note.text}{note.undo && <> <Button size="xs" disabled={busy} onClick={() => void undo(note.undo!)}>Undo</Button></>}</p>}
    {dialog && <ReferenceLinkDialog key={dialog.n} settings={held} editing={dialog.editing} sessions={sessions}
      onSubmit={submit} onRemove={ref => void remove(ref)} onEdit={ref => setDialog(d => ({ editing: ref, n: (d?.n ?? 0) + 1 }))} onClose={() => setDialog(null)}/>}
  </SettingsSection>;
}
