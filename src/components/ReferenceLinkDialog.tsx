import { useEffect, useId, useRef, useState } from 'react';
import { Button, Dialog, Segmented } from '@lambda-house/ui';
import { shortPath, type Hosted } from '../utils/harness';
import { useIncidentState } from '../utils/incidents';
import { ACTION_BUTTON_FIRST } from '../utils/platform';
import { referenceLinksApi, type RemoteSuggestion } from '../utils/referenceLinks';
import { applied, conflicts, entries, GROUPS, groupLabel, NOT_TAKEN, parseKeys, placeOf, refOf, type LinkDraft, type LinkForm, type LinkGroup, type LinkRef } from '../utils/linkTable';
import type { ReferenceSettings } from '../utils/terminalLinks';

/** A form as the dialog says it: what is written, then what it opens */
function FormLine({ form }: { form: LinkForm }) {
  return <>
    {form.writes.map((w, n) => <code key={n} className="hs-links-token">{w}</code>)}
    {form.opens ? <> opens <code className="hs-links-address">{form.opens}</code></> : <span className="hs-local-error"> is not a link: {form.why ?? NOT_TAKEN}</span>}
  </>;
}

/**
 * The one form of Settings → Links (MCR-675): a Jira site with its project
 * keys, or one of a folder's projects on GitHub or GitLab; to add one, or to
 * change or remove the entry `editing` names. It says while one types what
 * the entry will open, and whether another entry has its key or repository
 * or is the default too, which the service would refuse. It saves nothing itself:
 * `onSubmit` does, and gives the service's reason when it refused.
 */
export default function ReferenceLinkDialog({ settings, editing, sessions, onSubmit, onRemove, onEdit, onClose }: {
  /** What is set now: the draft is checked against it */
  settings: ReferenceSettings;
  editing: LinkRef | null;
  /** Running sessions whose folder may be taken */
  sessions: Hosted[];
  /** Saves. The reason when the service refused: the dialog stays open and says it */
  onSubmit: (draft: LinkDraft, editing: LinkRef | null) => Promise<string | null>;
  onRemove: (ref: LinkRef) => void;
  /** Edit the entry that stands in this one's way instead */
  onEdit: (ref: LinkRef) => void;
  onClose: () => void;
}) {
  const at = editing ? placeOf(settings, editing) : -1;
  const site = editing?.list === 'jira' ? settings.jira[at] : undefined;
  const repo = editing?.list === 'repos' ? settings.repos[at] : undefined;
  const [group, setGroup] = useState<LinkGroup>(repo?.kind ?? 'jira');
  const [address, setAddress] = useState(site?.site ?? '');
  const [keys, setKeys] = useState(site?.projects.join(' ') ?? '');
  const [folder, setFolder] = useState(repo?.folder ?? '');
  const [alias, setAlias] = useState(repo?.alias ?? '');
  const [isDefault, setDefault] = useState(repo?.isDefault ?? false);
  const [url, setUrl] = useState(repo?.url ?? '');
  const [offered, setOffered] = useState<RemoteSuggestion['remotes']>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useIncidentState('settings.links.failed', '');
  const [hint, setHint] = useState('');
  const form = useRef<HTMLFormElement>(null);
  const formId = useId();

  // The first field, not the dialog's close button, takes the focus (this effect runs after Dialog's own)
  useEffect(() => { form.current?.querySelector<HTMLElement>('input')?.focus(); }, []);
  // Escape closes this dialog only: Settings listens for it on the window and would close as well
  // Not while a save is on its way: its answer, a refusal too, is said here
  const shut = () => { if (!busy) onClose(); };
  const close = useRef(shut);
  close.current = shut;
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); close.current(); } };
    document.addEventListener('keydown', onKeyDown, true);
    return () => document.removeEventListener('keydown', onKeyDown, true);
  }, []);

  const draft: LinkDraft = group === 'jira' ? { kind: 'jira', site: address, keys } : { kind: group, folder, url, alias, isDefault };
  // Check the scheme before preview. The service validates the full address on save.
  const web = (text: string) => /^https?:\/\/[^\s/]/i.test(text.trim());
  const typed = group === 'jira' ? address : url;
  const ready = group === 'jira' ? web(address) && parseKeys(keys).length > 0 : !!folder.trim() && web(url);
  const started = group === 'jira' ? !!address.trim() || parseKeys(keys).length > 0 : !!folder.trim();
  // The setting as it would be saved: what stands in the draft's way is asked of the same function as the table's marks
  const next = applied(settings, draft, editing);
  const marks = started ? conflicts(next.settings).filter(m => m.list === next.list && m.index === next.index) : [];
  const blocked = marks.some(m => m.level === 'error');
  const forms = ready ? entries(next.settings).find(e => e.list === next.list && e.index === next.index)?.forms ?? [] : [];
  const touched = () => { setError(''); setHint(''); };

  const submit = async () => {
    if (!ready || blocked || busy) return;
    setBusy(true); setError('');
    const why = await onSubmit(draft, editing);
    // Saved: the page closes the dialog
    if (why) { setError(why); setBusy(false); }
  };
  // The folder of a running session, with the project page of its first remote; the others are offered below
  const from = async (id: string) => {
    setBusy(true); touched();
    try {
      const found = await referenceLinksApi.suggest(id);
      const first = found.remotes[0];
      setFolder(found.folder); setOffered(found.remotes);
      setUrl(first?.url ?? '');
      if (first) setGroup(first.kind);
      else setHint('That folder has no git remote that names a project page: type the repository\'s address.');
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  // One row per folder: sessions of the same folder would offer the same thing
  const folders = editing ? [] : sessions.filter((h, i) => sessions.findIndex(o => o.cwd === h.cwd) === i);
  const kinds = GROUPS.filter(g => !repo || g.group !== 'jira').map(g => ({ value: g.group, label: g.label }));
  const actions = [
    <Button key="cancel" disabled={busy} onClick={shut}>Cancel</Button>,
    <Button key="go" variant="primary" type="submit" form={formId} disabled={!ready || blocked || busy}>{editing ? 'Save' : 'Add'}</Button>,
  ];
  return <Dialog open onClose={shut} size="lg" footerLayout="spread"
    title={site ? 'Edit the Jira site' : repo ? `Edit the ${groupLabel(repo.kind)} repository` : 'Add a link'}
    footer={<>
      {editing ? <Button variant="destructive" disabled={busy} onClick={() => onRemove(editing)}>Remove</Button> : <span/>}
      <span className="hs-local-actions">{ACTION_BUTTON_FIRST ? [...actions].reverse() : actions}</span>
    </>}>
    <form id={formId} ref={form} className="hs-links-form" noValidate onSubmit={ev => { ev.preventDefault(); void submit(); }}>
      {/* A Jira site stays one: its keys are no repository */}
      {!site && <Segmented kind="choice" fill label="Kind of link" options={kinds} value={group} onChange={g => { setGroup(g); touched(); }}/>}
      {group === 'jira' ? <>
        <label className="hs-links-field">
          <span>Site</span>
          <input type="url" className="hs-local-field hs-local-url" aria-label="Jira site address" value={address} maxLength={512} placeholder="https://example.atlassian.net" spellCheck={false} disabled={busy} onChange={ev => { setAddress(ev.target.value); touched(); }}/>
          <small>The address before /browse/, as the browser shows it.</small>
        </label>
        <label className="hs-links-field">
          <span>Project keys</span>
          <input type="text" className="hs-local-field hs-local-url" aria-label="Jira project keys" value={keys} placeholder="MCR MEM" spellCheck={false} disabled={busy} onChange={ev => { setKeys(ev.target.value); touched(); }}/>
          <small>The part before the number, as in MCR-417, with spaces between them. Only these keys are links, so UTF-8 never is.</small>
        </label>
      </> : <>
        <div className="hs-links-field">
          <label htmlFor={`${formId}-folder`}>Folder</label>
          <span className="hs-links-pair">
            <input id={`${formId}-folder`} type="text" className="hs-local-field hs-local-url" aria-label="Repository folder" value={folder} maxLength={1024} placeholder="/Users/you/work/project" spellCheck={false} disabled={busy} onChange={ev => { setFolder(ev.target.value); touched(); }}/>
            {folders.length > 0 && <select aria-label="Take the folder of a running session" value="" disabled={busy} onChange={ev => { if (ev.target.value) void from(ev.target.value); }}>
              <option value="">From a session…</option>
              {folders.map(h => <option key={h.id} value={h.id}>{shortPath(h.cwd)}</option>)}
            </select>}
          </span>
          <small>Sessions in this folder and below it, its worktrees too. Where two folders hold, the longer one wins.</small>
        </div>
        <label className="hs-links-field">
          <span>Repository</span>
          <input type="url" className="hs-local-field hs-local-url" aria-label="Repository address" value={url} maxLength={512} placeholder={group === 'gitlab' ? 'https://gitlab.com/group/project' : 'https://github.com/owner/repo'} spellCheck={false} disabled={busy} onChange={ev => { setUrl(ev.target.value); touched(); }}/>
          <small>The project's page, without .git.</small>
        </label>
        <label className="hs-links-field">
          <span>Project alias (optional)</span>
          <input className="hs-local-field hs-local-url" aria-label="Project alias" maxLength={100} value={alias} disabled={busy} placeholder="frontend" onChange={ev => { setAlias(ev.target.value); touched(); }}/>
          <small>Use the project name or a unique alias, as in {group === 'gitlab' ? 'frontend !123' : 'frontend #123'}.</small>
        </label>
        <label>
          <input type="checkbox" aria-label="Default repository" checked={isDefault} disabled={busy} onChange={ev => { setDefault(ev.target.checked); touched(); }}/>
          Default for bare numbers and commit hashes when several projects share this folder
        </label>
        {offered.length > 1 && <label className="hs-links-field">
          <span>Its git remotes</span>
          <select aria-label="Repository remote" value={offered.some(o => o.url === url.trim()) ? url.trim() : ''} disabled={busy} onChange={ev => { const o = offered.find(o => o.url === ev.target.value); if (o) { setUrl(o.url); setGroup(o.kind); touched(); } }}>
            <option value="">Another address</option>
            {offered.map(o => <option key={o.url} value={o.url}>{o.name}: {o.url}</option>)}
          </select>
          <small>This folder has more than one remote. Pick the one whose pull requests and commits your agents mean.</small>
        </label>}
      </>}
      {forms.length > 0 && <ul className="hs-links-preview" aria-label="What it will open">
        {forms.map((f, i) => <li key={i}><FormLine form={f}/></li>)}
      </ul>}
      {!!typed.trim() && !web(typed) && <p role="status" className="hs-links-say hs-links-say--warn">An address starts with https:// or http://.</p>}
      {next.merged && ready && !blocked && <p role="status" className="hs-links-say">This site is already here: the keys are added to its row.</p>}
      {marks.map((m, i) => <p key={i + m.text} role={m.level === 'error' ? 'alert' : 'status'} className={`hs-links-say hs-links-say--${m.level}`}>
        {m.text}
        {m.level === 'error' && m.other !== undefined && refOf(next.settings, m.list, m.other) && <> <Button size="xs" disabled={busy} onClick={() => onEdit(refOf(next.settings, m.list, m.other!)!)}>Edit that one</Button></>}
      </p>)}
      {hint && <p role="status" className="hs-links-say">{hint}</p>}
      {error && <p role="alert" className="hs-links-say hs-links-say--error">{error}</p>}
    </form>
  </Dialog>;
}
